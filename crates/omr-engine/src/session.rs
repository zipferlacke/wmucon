//! Gemeinsamer Ablauf für App und Browser: Seite erkennen, Bereich neu prüfen, Bericht für die
//! Oberfläche bauen, MusicXML schreiben. Ohne Dateisystem – Bilder und Texte liegen im Speicher.

use crate::music::{infer_time, measure_status, to_musicxml, PageLayout, PageMusic, ScoreMeta};
use crate::ocr::{Ocr, TextBox, TextLang};
use crate::page::{rebuild, recheck_region, Hint, PageAnalysis, Region};
use crate::ai::{SegMap, SegModel};
use crate::recognize::{recognize_corrected, segment};
use crate::scale::Scale;
use image::GrayImage;
use omr_core::i18n::t2;
use omr_core::omr::{OmrBook, OmrSheet, Stack, Staff, Symbol, System};
use omr_core::report::{build_report, Report};

/// Zustand einer erkannten Seite (wird bei „Bereich prüfen“ ersetzt).
#[derive(Clone)]
pub struct PageState {
    pub width: u32,
    pub height: u32,
    pub scale: Option<Scale>,
    pub staves: Vec<Staff>,
    /// Hinweise aus der Seitenanalyse (Drehung, Auflösung …)
    pub notes: Vec<String>,
    pub texts: Vec<TextBox>,
    /// Overlay-Symbole
    pub symbols: Vec<Symbol>,
    pub music: PageMusic,
    /// KI-Karte (einmal gerechnet, bei „Bereich prüfen“ wiederverwendet)
    pub ai: Option<std::sync::Arc<SegMap>>,
    /// Korrekturen des Nutzers (bleiben bei jeder neuen Erkennung der Seite erhalten)
    pub corrections: Vec<(Region, Hint)>,
}

/// Texte lesen, Symbole und Musik erkennen.
pub fn recognize_page(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang) -> PageState {
    recognize_page_ai(a, ocr, lang, None)
}

/// Wie [`recognize_page`], mit KI-Modell für die Notenköpfe (langsamer, genauer bei Scans).
pub fn recognize_page_ai(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang, ai: Option<&SegModel>) -> PageState {
    let map = ai.and_then(|m| segment(a, m)).map(std::sync::Arc::new);
    recognize_page_map(a, ocr, lang, map)
}

/// Mit bereits gerechneter KI-Karte.
pub fn recognize_page_map(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang, map: Option<std::sync::Arc<SegMap>>) -> PageState {
    recognize_page_corr(a, ocr, lang, map, Vec::new(), None)
}

/// `known_texts`: bereits gelesene Texte (Symbolkorrektur – Texte ändern sich nicht)
fn recognize_page_corr(
    a: &PageAnalysis,
    ocr: Option<&Ocr>,
    lang: TextLang,
    map: Option<std::sync::Arc<SegMap>>,
    corrections: Vec<(Region, Hint)>,
    known_texts: Option<Vec<TextBox>>,
) -> PageState {
    let texts = known_texts.unwrap_or_else(|| ocr.map(|o| o.read_lang(&a.image, &a.staves, lang)).unwrap_or_default());
    let rec = recognize_corrected(a, &texts, map.as_deref(), &corrections);
    let (symbols, music) = match rec {
        Some(r) => (r.symbols.overlay, r.music),
        None => (vec![], PageMusic::default()),
    };
    PageState {
        width: a.image.width(),
        height: a.image.height(),
        scale: a.scale,
        staves: a.staves.clone(),
        notes: a.notes.clone(),
        texts,
        symbols,
        music,
        ai: map,
        corrections,
    }
}

/// Titel: erkannter Titeltext der ersten Seite(n).
pub fn title_of(pages: &[PageState]) -> Option<String> {
    pages.iter().flat_map(|p| p.texts.iter()).find(|t| t.role == "Title").map(|t| t.text.clone())
}

/// MusicXML aller Seiten (`None`, wenn nirgends Noten erkannt wurden).
pub fn musicxml(title: &str, pages: &[PageState]) -> Option<String> {
    let music: Vec<PageMusic> = pages.iter().map(|p| p.music.clone()).collect();
    if music.iter().all(|m| m.systems.is_empty()) {
        return None;
    }
    let layout = pages
        .iter()
        .map(|p| PageLayout {
            width: p.width as f64,
            height: p.height as f64,
            interline: p.scale.map(|s| s.interline as f64).unwrap_or(20.0),
            staves: &p.staves,
            texts: &p.texts,
        })
        .collect();
    Some(to_musicxml(&music, &ScoreMeta { title, layout }))
}

/// „Schau hier nochmal“: Bereich mit Hinweis neu prüfen und die Seite neu erkennen.
/// `img` = aufbereitetes Seitenbild. Liefert neue Seite, hinzugefügte und entfernte Notenzeilen.
pub fn recheck_page(st: &PageState, img: GrayImage, region: Region, hint: Hint, ocr: Option<&Ocr>, lang: TextLang) -> (PageState, usize, usize) {
    recheck_inner(st, img, region, hint, ocr, lang)
}

fn recheck_inner(st: &PageState, img: GrayImage, region: Region, hint: Hint, ocr: Option<&Ocr>, lang: TextLang) -> (PageState, usize, usize) {
    let mut staves = st.staves.clone();
    let inside = |s: &Staff| {
        let cx = (s.left + s.right) / 2.0;
        let cy = (s.top + s.bottom) / 2.0;
        cx >= region.x && cx <= region.x + region.w && cy >= region.y && cy <= region.y + region.h
    };
    let before = staves.len();
    let mut scale = st.scale;
    let mut corrections = st.corrections.clone();
    let (added, removed) = match hint {
        h if h.is_symbol() => {
            corrections.push((region, h));
            (0, 0)
        }
        Hint::Nothing => {
            staves.retain(|s| !inside(s));
            (0, before - staves.len())
        }
        _ => {
            let r = recheck_region(&img, region, hint, st.scale);
            let overlaps = |a: &Staff, b: &Staff| {
                let v = a.bottom.min(b.bottom) - a.top.max(b.top);
                let h = a.right.min(b.right) - a.left.max(b.left);
                v > 0.0 && h > 0.0
            };
            let mut removed = 0;
            for f in &r.staves {
                let len = staves.len();
                staves.retain(|s| !overlaps(s, f));
                removed += len - staves.len();
            }
            let added = r.staves.len();
            staves.extend(r.staves);
            if scale.is_none() {
                scale = r.scale;
            }
            (added, removed)
        }
    };
    staves.sort_by(|a, b| a.top.total_cmp(&b.top));
    // Seite mit neuen Notenlinien komplett neu erkennen; Texte neu lesen (Rollen hängen von den Zeilen ab)
    let a = rebuild(img, scale, staves);
    // die KI-Karte hängt nur vom Bild ab → wiederverwenden
    // Symbolkorrektur: Notenzeilen gleich → Texte nicht neu lesen
    let known = (hint.is_symbol() || ocr.is_none()).then(|| st.texts.clone());
    let mut new_state = recognize_page_corr(&a, ocr, lang, st.ai.clone(), corrections, known);
    new_state.notes = st.notes.clone();
    (new_state, added, removed)
}

/// Bericht für die Oberfläche aus dem aktuellen Seitenzustand bauen.
pub fn make_report(pages: &[PageState]) -> Report {
    let music: Vec<PageMusic> = pages.iter().map(|p| p.music.clone()).collect();
    let time = infer_time(&music);

    let book = OmrBook {
        sheets: pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut staves = p.staves.clone();
                for (k, s) in staves.iter_mut().enumerate() {
                    s.id = k as i64 + 1;
                }
                // Systeme aus der Musik-Erkennung (sonst: jede Notenzeile allein)
                let mut systems: Vec<System> = Vec::new();
                if p.music.systems.is_empty() {
                    for s in staves.iter_mut() {
                        s.system_id = s.id;
                        systems.push(System { id: s.id, staff_ids: vec![s.id], stacks: vec![], top: s.top, bottom: s.bottom });
                    }
                } else {
                    for (si, sys) in p.music.systems.iter().enumerate() {
                        let id = si as i64 + 1;
                        for &k in &sys.staves {
                            staves[k].system_id = id;
                        }
                        let top = sys.staves.iter().map(|&k| staves[k].top).fold(f64::MAX, f64::min);
                        let bottom = sys.staves.iter().map(|&k| staves[k].bottom).fold(f64::MIN, f64::max);
                        let stacks = sys
                            .measures
                            .iter()
                            .map(|m| Stack { id: None, left: m.left, right: m.right, abnormal: false })
                            .collect();
                        systems.push(System {
                            id,
                            staff_ids: sys.staves.iter().map(|&k| k as i64 + 1).collect(),
                            stacks,
                            top,
                            bottom,
                        });
                    }
                }
                let mut symbols = p.symbols.clone();
                for (j, s) in symbols.iter_mut().enumerate() {
                    s.id = j as i64 + 1;
                }
                for t in &p.texts {
                    symbols.push(Symbol {
                        id: symbols.len() as i64 + 1,
                        kind: if t.role == "Lyrics" { "lyric-item".into() } else { "sentence".into() },
                        shape: "TEXT".into(),
                        category: "text",
                        grade: Some(0.8),
                        x: t.x,
                        y: t.y,
                        w: t.w,
                        h: t.h,
                        text: Some(t.text.clone()),
                        role: Some(t.role.to_string()),
                        ..Default::default()
                    });
                }
                OmrSheet {
                    number: i as u32 + 1,
                    width: p.width,
                    height: p.height,
                    interline: p.scale.map(|s| s.interline.round() as i64),
                    staves,
                    systems,
                    symbols,
                    image_kind: Some("gray".into()),
                    image_png: None,
                }
            })
            .collect(),
    };
    let mut report = build_report(book, None, vec![]);

    // Takt-Ampel: passt die Taktlänge zur (erkannten) Taktart?
    let (mut agree, mut partial, mut differ) = (0, 0, 0);
    for (page, state) in report.pages.iter_mut().zip(pages) {
        let measures: Vec<_> = state.music.systems.iter().flat_map(|s| s.measures.iter()).collect();
        if measures.len() == page.measures.len() {
            let mut number = 0;
            for (mb, m) in page.measures.iter_mut().zip(measures) {
                number += 1;
                let (status, share) = measure_status(m, time);
                mb.status = status;
                mb.agreement = share;
                mb.number = Some(number.to_string());
                match status {
                    "agree" => agree += 1,
                    "partial" => partial += 1,
                    "differ" => differ += 1,
                    _ => {}
                }
            }
        }
        page.warnings.splice(0..0, state.notes.iter().cloned());
    }
    report.summary.agree = agree;
    report.summary.partial = partial;
    report.summary.differ = differ;
    if let Some((b, t)) = time {
        report.warnings.push(t2("Taktart erkannt: {}/{}.", "Time signature: {}/{}.", &[&b.to_string(), &t.to_string()]));
    }
    report
}

