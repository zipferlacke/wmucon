//! WMucon im Browser: dieselbe Erkennung wie in der App, als WebAssembly. Die Oberfläche der App
//! (src/) ruft statt der Tauri-Befehle diese Funktionen auf (über einen Web Worker, siehe
//! src/js/worker.js). Alles bleibt im Browser – keine Datei verlässt den Rechner.
//!
//! ```js
//! import init, { Session } from './pkg/omr_web.js';
//! await init();
//! const s = new Session(bytes, 'lied.pdf');
//! for (let i = 0; i < s.pageCount(); i++) s.analyze(i);
//! const result = JSON.parse(s.result());   // Bericht wie AnalysisResult der App
//! ```
use image::GrayImage;
use omr_engine::input::{load_bytes, PageSource};
use omr_engine::ocr::{Ocr, TextLang};

#[wasm_bindgen]
extern "C" {
    /// Im Worker definiert: meldet Schritt und fertigen Anteil (0..1) einer Seite an die Oberfläche.
    #[wasm_bindgen(js_name = wmuconStep)]
    fn wmucon_step(page: usize, step: &str, frac: f64);
}
use omr_engine::ai::{SegModel, SegPlan};
use omr_engine::page::{analyze_page, PageAnalysis};
use omr_engine::session::{self, PageState};
use omr_engine::{Hint, Region};
use serde::Serialize;
use std::io::Cursor;
use wasm_bindgen::prelude::*;

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResultJson {
    job_id: String,
    input_name: String,
    report: omr_core::report::Report,
    has_musicxml: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecheckJson {
    report: omr_core::report::Report,
    added: usize,
    removed: usize,
    page: usize,
    can_undo: bool,
    can_redo: bool,
}

/// KI-Modell allein, für die Hilfs-Worker (js/ai-worker.js): rechnet einzelne Fenster einer Seite.
#[wasm_bindgen]
pub struct AiModel(SegModel);

#[wasm_bindgen]
impl AiModel {
    #[wasm_bindgen(constructor)]
    pub fn new(model: Vec<u8>) -> Result<AiModel, JsError> {
        SegModel::from_bytes(model).map(AiModel).map_err(js_err)
    }

    pub fn infer(&self, window: &[u8]) -> Result<Vec<f32>, JsError> {
        self.0.infer(window).map_err(js_err)
    }
}

#[wasm_bindgen]
pub struct Session {
    name: String,
    sources: Vec<PageSource>,
    images: Vec<Option<GrayImage>>,
    pages: Vec<Option<PageState>>,
    ocr: Option<Ocr>,
    ai: Option<SegModel>,
    /// KI läuft in eigenen Workern (siehe `prepare`)
    ai_pool: bool,
    /// vorbereitete Seite zwischen `prepare` und `finish`
    current: Option<(usize, PageAnalysis, Option<SegPlan>)>,
    lang: TextLang,
    /// Rückgängig/Wiederholen: (Seite, früherer Stand)
    undo: Vec<(usize, PageState)>,
    redo: Vec<(usize, PageState)>,
}

#[wasm_bindgen]
impl Session {
    /// PDF oder Bild (PNG, JPEG, TIFF, WebP …) als Bytes, dazu der Dateiname.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>, name: String) -> Result<Session, JsError> {
        let sources = load_bytes(bytes).map_err(js_err)?;
        let n = sources.len();
        Ok(Session { name, sources, images: vec![None; n], pages: vec![None; n], ocr: None, ai: None, ai_pool: false, current: None, lang: TextLang::Auto, undo: vec![], redo: vec![] })
    }

    #[wasm_bindgen(js_name = pageCount)]
    pub fn page_count(&self) -> usize {
        self.sources.len()
    }

    /// Sprache der Meldungen: `de`, `en` oder `auto` (mit Browsersprache).
    #[wasm_bindgen(js_name = setUiLanguage)]
    pub fn set_ui_language(&self, lang: &str, browser: &str) {
        omr_core::i18n::set(lang, browser);
    }

    /// Texterkennung aktivieren (ONNX-Modelle, per `fetch` geladen). Kyrillisch optional.
    #[wasm_bindgen(js_name = loadOcr)]
    pub fn load_ocr(&mut self, det: Vec<u8>, latin: Vec<u8>, cyrillic: Option<Vec<u8>>, dict: Option<String>) -> Result<(), JsError> {
        self.ocr = Some(Ocr::from_bytes(det, latin, cyrillic.map(|m| (m, dict))).map_err(js_err)?);
        Ok(())
    }

    /// KI-Notenerkennung aktivieren (ONNX-Modell, per `fetch` geladen).
    #[wasm_bindgen(js_name = loadAi)]
    pub fn load_ai(&mut self, model: Vec<u8>) -> Result<(), JsError> {
        self.ai = Some(SegModel::from_bytes(model).map_err(js_err)?);
        Ok(())
    }

    /// Sprache der Liedtexte: `auto`, `de`, `en`, `fr`, `pl`, `uk`.
    #[wasm_bindgen(js_name = setTextLanguage)]
    pub fn set_text_language(&mut self, lang: &str) {
        self.lang = TextLang::parse(lang);
    }

    /// Eine Seite erkennen. Liefert eine Zeile fürs Protokoll.
    pub fn analyze(&mut self, index: usize) -> Result<String, JsError> {
        self.analyze_with(index, &|_, _| {})
    }

    /// Wie `analyze`, meldet jeden Schritt (`staves`, `ai`, `ocr`, `symbols`, `done`) an die
    /// globale Funktion `wmuconStep(seite, schritt, anteil)` des Workers.
    #[wasm_bindgen(js_name = analyzeWithSteps)]
    pub fn analyze_with_steps(&mut self, index: usize) -> Result<String, JsError> {
        self.analyze_with(index, &|step, f| wmucon_step(index, step, f))
    }

    /// KI in eigenen Workern rechnen lassen: statt `analyzeWithSteps` dann je Seite `prepare`,
    /// für jedes Fenster `aiInput` → `AiModel.infer` → `aiOutput`, zum Schluss `finish`.
    #[wasm_bindgen(js_name = useAiPool)]
    pub fn use_ai_pool(&mut self, on: bool) {
        self.ai_pool = on;
    }

    /// Seite aufbereiten, Notenlinien suchen. Liefert die Zahl der KI-Fenster.
    pub fn prepare(&mut self, index: usize) -> Result<usize, JsError> {
        let src = self.sources.get(index).ok_or_else(|| js_err("Seite gibt es nicht"))?;
        wmucon_step(index, "staves", 0.0);
        let a = analyze_page(src).map_err(js_err)?;
        let plan = if self.ai_pool && omr_engine::recognize::needs_ai(&a) { omr_engine::recognize::segment_plan(&a) } else { None };
        let n = plan.as_ref().map_or(0, |p| p.len());
        self.current = Some((index, a, plan));
        Ok(n)
    }

    /// Bildausschnitt eines KI-Fensters
    #[wasm_bindgen(js_name = aiInput)]
    pub fn ai_input(&self, window: usize) -> Result<Vec<u8>, JsError> {
        let plan = self.current.as_ref().and_then(|c| c.2.as_ref()).filter(|p| window < p.len());
        Ok(plan.ok_or_else(|| js_err("KI-Fenster gibt es nicht"))?.input(window))
    }

    /// Ergebnis eines KI-Fensters eintragen
    #[wasm_bindgen(js_name = aiOutput)]
    pub fn ai_output(&mut self, window: usize, prob: &[f32]) -> Result<(), JsError> {
        let plan = self.current.as_mut().and_then(|c| c.2.as_mut());
        plan.ok_or_else(|| js_err("KI-Fenster gibt es nicht"))?.add(window, prob).map_err(js_err)
    }

    /// Vorbereitete Seite fertig erkennen (Texte, Zeichen, Noten). Liefert eine Zeile fürs Protokoll.
    pub fn finish(&mut self) -> Result<String, JsError> {
        let (index, a, plan) = self.current.take().ok_or_else(|| js_err("keine Seite vorbereitet"))?;
        let map = plan.map(|p| p.finish());
        let st = session::recognize_page_with_map(&a, self.ocr.as_ref(), self.lang, map, &|stage, _, f| wmucon_step(index, stage, f));
        Ok(self.store(index, a, st))
    }

    /// Schritte, die `analyze` je Seite durchläuft (für die Fortschrittsanzeige).
    pub fn steps(&self) -> Vec<String> {
        let mut out = vec!["staves".to_string()];
        if self.ai.is_some() || self.ai_pool {
            out.push("ai".into());
        }
        if self.ocr.is_some() {
            out.push("ocr".into());
        }
        out.push("symbols".into());
        out
    }

    fn analyze_with(&mut self, index: usize, step: &dyn Fn(&str, f64)) -> Result<String, JsError> {
        let src = self.sources.get(index).ok_or_else(|| js_err("Seite gibt es nicht"))?;
        step("staves", 0.0);
        let a = analyze_page(src).map_err(js_err)?;
        let st = session::recognize_page_progress(&a, self.ocr.as_ref(), self.lang, self.ai.as_ref(), &|stage, _, f| step(stage, f));
        Ok(self.store(index, a, st))
    }

    /// Erkannte Seite ablegen, Protokollzeile bauen
    fn store(&mut self, index: usize, a: PageAnalysis, st: PageState) -> String {
        let heads = st.symbols.iter().filter(|s| s.kind == "head").count();
        let log = omr_core::i18n::t2(
            "Seite {}: {} Notenzeile(n), {} Noten, {} Textzeile(n){}",
            "Page {}: {} staves, {} notes, {} text line(s){}",
            &[
                &(index + 1).to_string(),
                &st.staves.len().to_string(),
                &heads.to_string(),
                &st.texts.len().to_string(),
                &if st.notes.is_empty() { String::new() } else { format!(" – {}", st.notes.join(" ")) },
            ],
        );
        self.images[index] = Some(a.image);
        self.pages[index] = Some(st);
        log
    }

    fn done(&self) -> Vec<PageState> {
        self.pages.iter().flatten().cloned().collect()
    }

    fn title(&self) -> String {
        session::title_of(&self.done()).unwrap_or_else(|| self.name.rsplit_once('.').map(|p| p.0.to_string()).unwrap_or(self.name.clone()))
    }

    /// Ergebnis wie in der App (`AnalysisResult` ohne Seitenbilder) als JSON.
    pub fn result(&self) -> Result<String, JsError> {
        let pages = self.done();
        let r = ResultJson {
            job_id: "web".into(),
            input_name: self.name.clone(),
            has_musicxml: pages.iter().any(|p| !p.music.systems.is_empty()),
            report: session::make_report(&pages),
        };
        serde_json::to_string(&r).map_err(js_err)
    }

    /// Aufbereitetes Seitenbild (PNG) – alle Koordinaten im Bericht beziehen sich darauf.
    #[wasm_bindgen(js_name = pagePng)]
    pub fn page_png(&self, index: usize) -> Option<Vec<u8>> {
        let img = self.images.get(index)?.as_ref()?;
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        Some(png)
    }

    /// „Bereich prüfen“: `hint` = `staff` (hier ist eine Notenzeile) oder `nothing` (hier ist nichts).
    pub fn recheck(&mut self, page: usize, x: f64, y: f64, w: f64, h: f64, hint: &str) -> Result<String, JsError> {
        let st = self.pages.get(page).and_then(|p| p.clone()).ok_or_else(|| js_err("Seite gibt es nicht"))?;
        let img = self.images[page].clone().ok_or_else(|| js_err("Seitenbild fehlt"))?;
        let hint: Hint = serde_json::from_str(&format!("\"{hint}\"")).map_err(js_err)?;
        let (new_state, added, removed) = session::recheck_page(&st, img, Region { x, y, w, h }, hint, self.ocr.as_ref(), self.lang);
        if let Some(old) = self.pages[page].replace(new_state) {
            self.undo.push((page, old));
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        let r = RecheckJson { report: session::make_report(&self.done()), added, removed, page, can_undo: !self.undo.is_empty(), can_redo: false };
        serde_json::to_string(&r).map_err(js_err)
    }

    /// „Was ist in diesem Rechteck?“ – JSON-Liste [Klasse, Wahrscheinlichkeit].
    #[wasm_bindgen(js_name = classifyRegion)]
    pub fn classify_region(&self, page: usize, x: f64, y: f64, w: f64, h: f64) -> Result<String, JsError> {
        let st = self.pages.get(page).and_then(|p| p.as_ref()).ok_or_else(|| js_err("Seite gibt es nicht"))?;
        let img = self.images[page].as_ref().ok_or_else(|| js_err("Seitenbild fehlt"))?;
        serde_json::to_string(&session::classify_region(st, img, Region { x, y, w, h })).map_err(js_err)
    }

    /// Letzte Korrektur zurücknehmen (`redo = false`) bzw. wiederholen; leer, wenn nichts da ist.
    #[wasm_bindgen(js_name = undoRedo)]
    pub fn undo_redo(&mut self, redo: bool) -> Result<String, JsError> {
        let Some((page, state)) = (if redo { self.redo.pop() } else { self.undo.pop() }) else { return Ok("null".into()) };
        if let Some(current) = self.pages[page].replace(state) {
            if redo { self.undo.push((page, current)) } else { self.redo.push((page, current)) }
        }
        let r = RecheckJson { report: session::make_report(&self.done()), added: 0, removed: 0, page, can_undo: !self.undo.is_empty(), can_redo: !self.redo.is_empty() };
        serde_json::to_string(&r).map_err(js_err)
    }

    /// MusicXML aller erkannten Seiten.
    /// `verses`: `auto` (wie im Original), `notes` (alle Strophen unter die Noten), `block`
    /// (weitere Strophen als Textblock am Ende)
    pub fn musicxml(&self, verses: Option<String>) -> Option<String> {
        session::musicxml(&self.title(), &self.done(), session::VerseLayout::parse(verses.as_deref().unwrap_or("auto")))
    }
}
