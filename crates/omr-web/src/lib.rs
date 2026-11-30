//! WMucon im Browser. Dieselbe Erkennung wie in der App, nur ohne Dateisystem:
//! Datei als Bytes rein, Overlay-Daten (JSON), Seitenbild (PNG) und MusicXML raus.
//!
//! ```js
//! import init, { Session } from './pkg/omr_web.js';
//! await init();
//! const s = new Session(new Uint8Array(await file.arrayBuffer()));
//! for (let i = 0; i < s.pageCount(); i++) { const page = JSON.parse(s.analyze(i)); … }
//! const xml = s.musicxml('Titel');
//! ```
use std::io::Cursor;

use omr_core::omr::{Staff, Symbol};
use omr_engine::input::{load_bytes, PageSource};
use omr_engine::music::{to_musicxml, PageLayout, PageMusic, ScoreMeta};
use omr_engine::ocr::{Ocr, TextBox, TextLang};
use omr_engine::page::analyze_page;
use omr_engine::recognize::recognize_with_text;
use serde::Serialize;
use wasm_bindgen::prelude::*;

struct Page {
    width: u32,
    height: u32,
    interline: f64,
    png: Vec<u8>,
    staves: Vec<Staff>,
    texts: Vec<TextBox>,
    music: PageMusic,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageJson<'a> {
    width: u32,
    height: u32,
    interline: f64,
    staves: &'a [Staff],
    symbols: &'a [Symbol],
    texts: Vec<TextJson<'a>>,
    notes: &'a [String],
}

#[derive(Serialize)]
struct TextJson<'a> {
    text: &'a str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    role: String,
}

#[wasm_bindgen]
pub struct Session {
    sources: Vec<PageSource>,
    pages: Vec<Option<Page>>,
    ocr: Option<Ocr>,
    lang: TextLang,
}

#[wasm_bindgen]
impl Session {
    /// PDF oder Bild (PNG, JPEG, TIFF, WebP …) als Bytes.
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Result<Session, JsError> {
        let sources = load_bytes(bytes).map_err(|e| JsError::new(&e.to_string()))?;
        let pages = sources.iter().map(|_| None).collect();
        Ok(Session { sources, pages, ocr: None, lang: TextLang::Auto })
    }

    #[wasm_bindgen(js_name = pageCount)]
    pub fn page_count(&self) -> usize {
        self.sources.len()
    }

    /// Texterkennung aktivieren (ONNX-Modelle per `fetch` geladen). `cyrillic`/`dict` optional.
    #[wasm_bindgen(js_name = loadOcr)]
    pub fn load_ocr(&mut self, det: Vec<u8>, latin: Vec<u8>, cyrillic: Option<Vec<u8>>, dict: Option<String>) -> Result<(), JsError> {
        let ocr = Ocr::from_bytes(det, latin, cyrillic.map(|m| (m, dict))).map_err(|e| JsError::new(&e.to_string()))?;
        self.ocr = Some(ocr);
        Ok(())
    }

    /// Sprache der Liedtexte: `auto`, `de`, `en`, `fr`, `pl`, `uk`.
    #[wasm_bindgen(js_name = setTextLanguage)]
    pub fn set_text_language(&mut self, lang: &str) {
        self.lang = TextLang::parse(lang);
    }

    /// Seite erkennen → JSON mit Notenzeilen, Symbolen (Overlay) und Texten.
    pub fn analyze(&mut self, index: usize) -> Result<String, JsError> {
        let src = self.sources.get(index).ok_or_else(|| JsError::new("Seite gibt es nicht"))?;
        let a = analyze_page(src).map_err(|e| JsError::new(&e.to_string()))?;
        let texts = self.ocr.as_ref().map(|o| o.read_lang(&a.image, &a.staves, self.lang)).unwrap_or_default();
        let rec = recognize_with_text(&a, &texts);
        let mut png = Vec::new();
        a.image
            .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| JsError::new(&e.to_string()))?;
        let symbols = rec.as_ref().map(|r| r.symbols.overlay.clone()).unwrap_or_default();
        let page = Page {
            width: a.image.width(),
            height: a.image.height(),
            interline: a.scale.map(|s| s.interline as f64).unwrap_or(20.0),
            png,
            staves: a.staves.clone(),
            texts,
            music: rec.map(|r| r.music).unwrap_or_default(),
        };
        let json = serde_json::to_string(&PageJson {
            width: page.width,
            height: page.height,
            interline: page.interline,
            staves: &page.staves,
            symbols: &symbols,
            texts: page
                .texts
                .iter()
                .map(|t| TextJson { text: &t.text, x: t.x, y: t.y, w: t.w, h: t.h, role: format!("{:?}", t.role) })
                .collect(),
            notes: &a.notes,
        })?;
        self.pages[index] = Some(page);
        Ok(json)
    }

    /// Aufbereitetes Seitenbild (PNG) – alle Koordinaten aus `analyze` beziehen sich darauf.
    #[wasm_bindgen(js_name = pagePng)]
    pub fn page_png(&self, index: usize) -> Option<Vec<u8>> {
        self.pages.get(index)?.as_ref().map(|p| p.png.clone())
    }

    /// MusicXML aller bisher erkannten Seiten.
    pub fn musicxml(&self, title: &str) -> Option<String> {
        let done: Vec<&Page> = self.pages.iter().flatten().collect();
        if done.iter().all(|p| p.music.systems.is_empty()) {
            return None;
        }
        let music: Vec<PageMusic> = done.iter().map(|p| p.music.clone()).collect();
        let layout = done
            .iter()
            .map(|p| PageLayout {
                width: p.width as f64,
                height: p.height as f64,
                interline: p.interline,
                staves: &p.staves,
                texts: &p.texts,
            })
            .collect();
        Some(to_musicxml(&music, &ScoreMeta { title, layout }))
    }
}
