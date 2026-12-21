//! Gemeinsamer Ablauf für App und Browser: Seite erkennen, Bereich neu prüfen, Bericht für die
//! Oberfläche bauen, MusicXML schreiben. Ohne Dateisystem – Bilder und Texte liegen im Speicher.

use crate::music::{infer_time, measure_status, to_musicxml, PageLayout, PageMusic, ScoreMeta};
pub use crate::music::VerseLayout;
use crate::ocr::{Ocr, TextBox, TextLang};
use crate::page::{rebuild, recheck_region, Hint, PageAnalysis, Region};
use crate::ai::{SegMap, SegModel};
use crate::recognize::{recognize_corrected, segment_progress};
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
    /// erkannte Bögen
    pub arcs: Vec<omr_core::report::ArcView>,
    /// KI-Karte (einmal gerechnet, bei „Bereich prüfen“ wiederverwendet)
    pub ai: Option<std::sync::Arc<SegMap>>,
    /// Korrekturen des Nutzers (bleiben bei jeder neuen Erkennung der Seite erhalten)
    pub corrections: Vec<(Region, Hint)>,
    /// Vom Programm selbst ergänzte Stellen (zweiter Durchgang bei unvollständigen Takten)
    pub auto_fixed: Vec<Region>,
}

/// Texte lesen, Symbole und Musik erkennen.
pub fn recognize_page(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang) -> PageState {
    recognize_page_ai(a, ocr, lang, None)
}

/// Wie [`recognize_page`], mit KI-Modell für die Notenköpfe (langsamer, genauer bei Scans).
pub fn recognize_page_ai(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang, ai: Option<&SegModel>) -> PageState {
    recognize_page_progress(a, ocr, lang, ai, &|_, _, _| {})
}

/// Meldet den Fortschritt einer Seite: (Schritt, Anteil der Seite 0..1, Anteil des Schritts 0..1).
/// Schritte: `ai` (KI-Karte der Notenköpfe), `ocr` (Texte), `symbols` (Zeichen, Noten, Takte), `done`.
pub type StepProgress<'a> = &'a dyn Fn(&'static str, f64, f64);

/// Anteile von KI und Texterkennung grob nach gemessener Laufzeit (KI-Karte ist der größte Brocken)
fn shares(ai: bool, ocr: bool) -> (f64, f64) {
    match (ai, ocr) {
        (true, true) => (0.5, 0.2),
        (true, false) => (0.6, 0.0),
        (false, true) => (0.0, 0.35),
        (false, false) => (0.0, 0.0),
    }
}

/// Wie [`recognize_page_ai`], meldet den Fortschritt der Seite.
pub fn recognize_page_progress(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang, ai: Option<&SegModel>, progress: StepProgress) -> PageState {
    // saubere Digitalseiten brauchen die (langsame) KI-Karte nicht
    let ai = ai.filter(|_| crate::recognize::needs_ai(a));
    let (w_ai, _) = shares(ai.is_some(), ocr.is_some());
    let map = ai.and_then(|m| {
        progress("ai", 0.0, 0.0);
        segment_progress(a, m, &|f| progress("ai", w_ai * f, f))
    });
    finish_page(a, ocr, lang, map, w_ai, progress)
}

/// Zweite Hälfte der Erkennung mit fertiger KI-Karte (im Browser von mehreren Workern gerechnet).
pub fn recognize_page_with_map(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang, map: Option<SegMap>, progress: StepProgress) -> PageState {
    let (w_ai, _) = shares(map.is_some(), ocr.is_some());
    finish_page(a, ocr, lang, map, w_ai, progress)
}

fn finish_page(a: &PageAnalysis, ocr: Option<&Ocr>, lang: TextLang, map: Option<SegMap>, w_ai: f64, progress: StepProgress) -> PageState {
    let (_, w_ocr) = shares(w_ai > 0.0, ocr.is_some());
    let texts = ocr
        .map(|o| {
            progress("ocr", w_ai, 0.0);
            o.read_lang_progress(&a.image, &a.staves, lang, &|f| progress("ocr", w_ai + w_ocr * f, f))
        })
        .unwrap_or_default();
    progress("symbols", w_ai + w_ocr, 0.0);
    let st = recognize_page_corr(a, ocr, lang, map.map(std::sync::Arc::new), Vec::new(), Some(texts));
    progress("done", 1.0, 1.0);
    st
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
    let (rec, corrections, auto_fixed) = second_pass(a, &texts, map.as_deref(), corrections);
    let (symbols, music, arcs) = match rec {
        Some(r) => {
            let arcs = r
                .symbols
                .curves
                .iter()
                .map(|c| omr_core::report::ArcView {
                    x0: c.x0,
                    y0: c.y0,
                    x1: c.x1,
                    y1: c.y1,
                    above: c.above,
                    tie: matches!((c.left, c.right), (Some(a), Some(b)) if r.symbols.heads[a].steps == r.symbols.heads[b].steps && r.symbols.heads[a].staff == r.symbols.heads[b].staff),
                    bbox: [c.bbox.0, c.bbox.1, c.bbox.2, c.bbox.3],
                })
                .collect();
            (r.symbols.overlay, r.music, arcs)
        }
        None => (vec![], PageMusic::default(), vec![]),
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
        arcs,
        ai: map,
        corrections,
        auto_fixed,
    }
}

/// Zweiter Durchgang: In Takten, die nicht voll sind, liegt oft ein Zeichen, das nicht erkannt
/// wurde. Dort der Reihe nach passende Deutungen (Pause/Note der fehlenden Länge) ausprobieren und
/// nur übernehmen, wenn der Takt danach stimmt und kein anderer schlechter wird.
fn second_pass(
    a: &PageAnalysis,
    texts: &[TextBox],
    map: Option<&SegMap>,
    mut corrections: Vec<(Region, Hint)>,
) -> (Option<crate::recognize::Recognition>, Vec<(Region, Hint)>, Vec<Region>) {
    // Köpfe des Erkennungsmodells nur bei der ersten Erkennung ausprobieren
    let auto_heads = corrections.is_empty();
    let mut rec = recognize_corrected(a, texts, map, &corrections);
    let mut auto = Vec::new();
    let Some(il) = a.scale.map(|s| s.interline as f64) else { return (rec, corrections, auto) };
    let bad = |r: &crate::recognize::Recognition| -> (usize, Vec<omr_core::report::Check>) {
        let time = infer_time(std::slice::from_ref(&r.music));
        let c = crate::music::measure_checks(&r.music, &a.staves, time, il);
        (c.len(), c)
    };
    let mut tries = 0;
    let Some(r0) = rec.as_ref() else { return (rec, corrections, auto) };
    let (mut nbad, checks) = bad(r0);
    let mut unknown: Vec<Symbol> = r0.symbols.overlay.iter().filter(|s| s.kind == "unknown").cloned().collect();
    for chk in checks.iter().filter(|c| c.kind == "gap") {
        let Some(missing) = chk.missing else { continue };
        let cand: Vec<Symbol> = unknown
            .iter()
            .filter(|u| u.staff == Some(chk.staff as i64 + 1) && u.x < chk.x + chk.w + 0.7 * il && u.x + u.w > chk.x - 0.7 * il)
            .take(2)
            .cloned()
            .collect();
        for u in cand {
            let region = Region { x: u.x - 0.2 * il, y: u.y - 0.2 * il, w: u.w + 0.4 * il, h: u.h + 0.4 * il };
            // Stellen, die der Nutzer schon bearbeitet hat, nicht anfassen
            if corrections.iter().any(|(r, _)| r.x < region.x + region.w && r.x + r.w > region.x && r.y < region.y + region.h && r.y + r.h > region.y) {
                continue;
            }
            let rest = match missing {
                m if (m - 4.0).abs() < 0.01 => Some(Hint::RestWhole),
                m if (m - 2.0).abs() < 0.01 => Some(Hint::RestHalf),
                m if (m - 1.0).abs() < 0.01 => Some(Hint::RestQuarter),
                m if (m - 0.5).abs() < 0.01 => Some(Hint::RestEighth),
                m if (m - 0.25).abs() < 0.01 => Some(Hint::RestSixteenth),
                _ => None,
            };
            let note = if missing >= 2.0 { Hint::Hollow } else { Hint::Head };
            for hint in rest.into_iter().chain([note]) {
                if tries >= 8 {
                    break;
                }
                tries += 1;
                let mut c2 = corrections.clone();
                c2.push((region, hint));
                let Some(r2) = recognize_corrected(a, texts, map, &c2) else { continue };
                let (n2, _) = bad(&r2);
                if n2 < nbad {
                    nbad = n2;
                    corrections = c2;
                    auto.push(region);
                    unknown.retain(|x| !(x.x == u.x && x.y == u.y));
                    rec = Some(r2);
                    break;
                }
            }
        }
    }

    // Köpfe, die das Erkennungsmodell sieht, die aber fehlen: alle zusammen als Korrektur
    // ausprobieren, in Takten, die dadurch schlechter werden, wieder weglassen (nur bei der ersten
    // Erkennung – bei Nutzerkorrekturen stecken die übernommenen schon in den Korrekturen)
    if auto_heads && std::env::var("OMR_NO_DET_HEADS").is_err() {
        if let Some(r0) = rec.as_ref() {
            let props: Vec<(Region, Hint)> = r0
                .symbols
                .det_heads
                .iter()
                .map(|&(x, y, _k, hollow)| (Region { x: x - 0.6 * il, y: y - 0.5 * il, w: 1.2 * il, h: il }, if hollow { Hint::Hollow } else { Hint::Head }))
                .filter(|(r, _)| !corrections.iter().any(|(q, _)| q.x < r.x + r.w && q.x + q.w > r.x && q.y < r.y + r.h && q.y + q.h > r.y))
                .collect();
            if !props.is_empty() {
                let (_, before) = bad(r0);
                let key = |c: &omr_core::report::Check| (c.staff, c.measure, c.kind);
                let old: std::collections::HashSet<_> = before.iter().map(key).collect();
                let mut c2 = corrections.clone();
                c2.extend(props.iter().copied());
                if let Some(r2) = recognize_corrected(a, texts, map, &c2) {
                    let (n2, after) = bad(&r2);
                    // neu schlechte Takte (Fläche des ganzen Takts)
                    let worse: Vec<[f64; 4]> = after.iter().filter(|c| !old.contains(&key(c))).map(|c| c.area.unwrap_or([c.x, c.y, c.w, c.h])).collect();
                    let in_worse = |r: &Region| {
                        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                        worse.iter().any(|b| cx >= b[0] - 0.5 * il && cx <= b[0] + b[2] + 0.5 * il && cy >= b[1] - il && cy <= b[1] + b[3] + il)
                    };
                    let kept: Vec<(Region, Hint)> = props.iter().copied().filter(|(r, _)| !in_worse(r)).collect();
                    if std::env::var("OMR_DET").is_ok() {
                        eprintln!("Modell-Köpfe: {} vorgeschlagen, {} behalten (Takte vorher {nbad}, mit allen {n2})", props.len(), kept.len());
                    }
                    let r3 = if kept.len() == props.len() && n2 <= nbad {
                        Some(r2)
                    } else if !kept.is_empty() {
                        let mut c3 = corrections.clone();
                        c3.extend(kept.iter().copied());
                        recognize_corrected(a, texts, map, &c3).filter(|r| bad(r).0 <= nbad)
                    } else {
                        None
                    };
                    if let Some(r3) = r3 {
                        corrections.extend(kept.iter().copied());
                        auto.extend(kept.iter().map(|(r, _)| *r));
                        rec = Some(r3);
                    }
                }
            }
        }
    }
    (rec, corrections, auto)
}

/// Titel: erkannter Titeltext der ersten Seite(n).
pub fn title_of(pages: &[PageState]) -> Option<String> {
    pages.iter().flat_map(|p| p.texts.iter()).find(|t| t.role == "Title").map(|t| t.text.clone())
}

/// MusicXML aller Seiten (`None`, wenn nirgends Noten erkannt wurden).
pub fn musicxml(title: &str, pages: &[PageState], verses: VerseLayout) -> Option<String> {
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
    Some(to_musicxml(&music, &ScoreMeta { title, verses, layout }))
}

/// „Schau hier nochmal“: Bereich mit Hinweis neu prüfen und die Seite neu erkennen.
/// `img` = aufbereitetes Seitenbild. Liefert neue Seite, hinzugefügte und entfernte Notenzeilen.
/// Bereich neu prüfen bzw. Korrektur anwenden. Liefert den neuen Zustand und (hinzugefügt, entfernt):
/// bei Notenzeilen deren Anzahl; bei Zeichen-Korrekturen `added` = 1, wenn sie gegriffen hat
/// (Vorzeichen: eine Note dafür gefunden), sonst 0.
pub fn recheck_page(st: &PageState, img: GrayImage, region: Region, hint: Hint, ocr: Option<&Ocr>, lang: TextLang) -> (PageState, usize, usize) {
    let (new_state, added, removed) = recheck_inner(st, img, region, hint, ocr, lang);
    if !hint.is_symbol() {
        return (new_state, added, removed);
    }
    let applied = match hint {
        // das Vorzeichen des Nutzers ist gezeichnet (am Rechteck oder links vor der Note darin)
        Hint::Flat | Hint::Sharp | Hint::Natural => {
            let il = st.scale.map(|s| s.interline as f64).unwrap_or(20.0);
            new_state.symbols.iter().any(|s| {
                s.kind == "alter" && s.grade.is_some_and(|g| g >= 0.999) && s.x < region.x + region.w + 0.5 * il && s.x + s.w > region.x - 2.5 * il && s.y < region.y + region.h + 2.0 * il && s.y + s.h > region.y - 2.0 * il
            })
        }
        _ => true,
    };
    if !applied {
        // nicht gegriffen: nichts merken (sonst wäre die Stelle „erklärt“, ohne dass sich etwas ändert)
        return (st.clone(), 0, 0);
    }
    (new_state, 1, 0)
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
    // automatisch Ergänztes bleibt zum Nachsehen markiert – außer dort, wo der Nutzer gerade korrigiert hat
    let touched = |r: &Region| r.x < region.x + region.w && r.x + r.w > region.x && r.y < region.y + region.h && r.y + r.h > region.y;
    for r in st.auto_fixed.iter().filter(|r| !touched(r)) {
        if !new_state.auto_fixed.iter().any(|q| (q.x - r.x).abs() < 0.5 && (q.y - r.y).abs() < 0.5) {
            new_state.auto_fixed.push(*r);
        }
    }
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
        // „Bitte prüfen“: Lücken/überfüllte Takte, unbekannte Zeichen, automatisch ergänzte Stellen
        let il = state.scale.map(|s| s.interline as f64).unwrap_or(20.0);
        let mut checks = crate::music::measure_checks(&state.music, &state.staves, time, il);
        // Takt (Index, Fläche) einer Stelle in Zeile k
        let area_of = |k: usize, x: f64| -> (Option<usize>, Option<[f64; 4]>) {
            let mut mi = 0;
            for sys in &state.music.systems {
                for m in &sys.measures {
                    if sys.staves.contains(&k) && x >= m.left - 0.3 * il && x < m.right + 0.3 * il {
                        let st = &state.staves[k];
                        return (Some(mi), Some([m.left, st.top - 1.0 * il, m.right - m.left, st.bottom - st.top + 2.0 * il]));
                    }
                    mi += 1;
                }
            }
            (None, None)
        };
        // unerklärte Reste, die in erkanntem Text liegen (Liedtext, Anweisungen), sind erklärt
        let in_text = |u: &Symbol| state.texts.iter().any(|t| u.x < t.x + t.w && u.x + u.w > t.x && u.y < t.y + t.h && u.y + u.h > t.y);
        for u in state.symbols.iter().filter(|s| s.kind == "unknown" || (s.kind == "ink" && !in_text(s))) {
            let staff = u.staff.unwrap_or(1).max(1) as usize - 1;
            let (measure, area) = area_of(staff, u.x + u.w / 2.0);
            checks.push(omr_core::report::Check {
                kind: if u.kind == "ink" { "ink" } else { "unknown" },
                x: u.x,
                y: u.y,
                w: u.w,
                h: u.h,
                staff,
                measure,
                missing: None,
                guess: u.text.clone(),
                area,
                voice: None,
            });
        }
        for r in &state.auto_fixed {
            checks.push(omr_core::report::Check { kind: "auto", x: r.x, y: r.y, w: r.w, h: r.h, ..Default::default() });
        }
        // vom Nutzer als „nicht relevant“ markierte Stellen bleiben ausgeblendet (auch nach neuer Erkennung);
        // wo der Nutzer gesagt hat, was steht, keine „unbekannt“/„Tinte“-Meldung mehr
        checks.retain(|c| {
            let (cx, cy) = (c.x + c.w / 2.0, c.y + c.h / 2.0);
            !state.corrections.iter().any(|(r, h)| {
                let inside = cx >= r.x && cx <= r.x + r.w && cy >= r.y && cy <= r.y + r.h;
                inside && (*h == Hint::Ignore || (h.explains() && matches!(c.kind, "unknown" | "ink")))
            })
        });
        checks.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        let (notes, info) = crate::music::note_views(&state.music, &state.staves, &state.symbols, &checks, il);
        page.notes = notes;
        page.staff_info = info;
        for i in page.staff_info.iter_mut() {
            i.time = time.map(|(b, t)| (b as u32, t as u32));
        }
        // Dynamik und Sprungtexte (für die Ergebnisansicht)
        page.directions.clear();
        for sys in &state.music.systems {
            for m in &sys.measures {
                for &(j, x, name) in &m.dynamics {
                    if let Some(&k) = sys.staves.get(j) {
                        page.directions.push((k, x, "dynamics", name.to_string()));
                    }
                }
                if let Some(&k) = sys.staves.first() {
                    for (_, text) in &m.words {
                        page.directions.push((k, m.left, "words", text.clone()));
                    }
                }
            }
        }
        page.arcs = state.arcs.clone();
        page.checks = checks;
    }
    report.summary.agree = agree;
    report.summary.partial = partial;
    report.summary.differ = differ;
    report.summary.verse_block = pages.iter().any(|p| p.texts.iter().any(|t| t.role == "Verse"));
    report.summary.lyric_verses = pages
        .iter()
        .flat_map(|p| p.music.systems.iter())
        .flat_map(|s| s.measures.iter())
        .flat_map(|m| m.staves.iter().flatten())
        .flat_map(|e| e.lyrics.iter().map(|l| l.verse))
        .max()
        .unwrap_or(0);
    let symbol = music.iter().flat_map(|m| &m.systems).find_map(|s| s.time_symbol);
    match (symbol, time) {
        (Some("cut"), _) => report.warnings.push(t2("Taktart erkannt: ¢ (alla breve).", "Time signature: ¢ (cut time).", &[])),
        (Some(_), _) => report.warnings.push(t2("Taktart erkannt: C (4/4).", "Time signature: C (common time).", &[])),
        (None, Some((b, t))) => report.warnings.push(t2("Taktart erkannt: {}/{}.", "Time signature: {}/{}.", &[&b.to_string(), &t.to_string()])),
        _ => {}
    }
    report
}


/// „Was ist in diesem Rechteck?“ – Zeichen-Klassifikator und Notenmodell im Maßstab der nächsten
/// Notenzeile an einigen Stellen im Rechteck. Liefert die wahrscheinlichsten Deutungen (Klasse,
/// Wahrscheinlichkeit), beste zuerst. Notenköpfe kommen als `note_quarter`, `note_half_dot` usw.
/// Nächste Notenzeile zu `cy` und ihr Linienabstand an der Stelle `cx`.
fn staff_near(staves: &[Staff], cx: f64, cy: f64) -> Option<(usize, f64)> {
    let k = (0..staves.len()).min_by(|&a, &b| {
        let d = |s: &Staff| ((s.top + s.bottom) / 2.0 - cy).abs();
        d(&staves[a]).total_cmp(&d(&staves[b]))
    })?;
    let s = &staves[k];
    Some((k, (crate::raster::line_y(s, 4, cx) - crate::raster::line_y(s, 0, cx)) / 4.0))
}

/// Zeichenmodell auf einen Bereich (Mitte und vier Stellen darum, im Maßstab der Notenzeile):
/// beste Wahrscheinlichkeit je Klasse.
fn glyph_guesses(img: &image::GrayImage, il: f64, r: Region) -> std::collections::HashMap<String, f32> {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    // einige Stellen im Rechteck (bei kleinen Rechtecken nur die Mitte)
    let mut pos = vec![(cx, cy, il)];
    for (dx, dy) in [(-0.3, 0.0), (0.3, 0.0), (0.0, -0.3), (0.0, 0.3)] {
        let (x, y) = (cx + dx * r.w.min(2.0 * il), cy + dy * r.h.min(2.0 * il));
        pos.push((x, y, il));
    }
    let mut best: std::collections::HashMap<String, f32> = std::collections::HashMap::new();
    let mut add = |c: &str, p: f32| {
        if c == "background" || c == "other" {
            return;
        }
        let e = best.entry(c.to_string()).or_insert(0.0);
        *e = e.max(p);
    };
    for g in crate::glyphs::classify_scaled(img, &pos) {
        add(g.class, g.prob);
        add(g.second, g.second_prob);
    }
    best
}

pub fn classify_region(st: &PageState, img: &image::GrayImage, r: Region) -> Vec<(String, f32)> {
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let Some((k, il)) = staff_near(&st.staves, cx, cy) else {
        return vec![];
    };
    let s = &st.staves[k];
    let mut best = glyph_guesses(img, il, r);
    let mut add = |c: &str, p: f32| {
        let e = best.entry(c.to_string()).or_insert(0.0);
        *e = e.max(p);
    };
    // Erkennungsmodell auf dem Stück der Notenzeile um das Rechteck (sieht den Zusammenhang)
    for d in crate::detect::detect_region(img, &st.staves, (r.x, r.y, r.w, r.h)) {
        if !d.is_stem() && !matches!(d.class, "beam" | "barline") {
            add(d.class, d.prob);
        }
    }
    // Notenkopf? Dann mit Notenwert aus dem Notenmodell
    let bottom = crate::raster::line_y(s, 4, cx);
    let half = il / 2.0;
    let mut hp: Vec<(f64, f64, f64)> = Vec::new();
    let steps = ((r.h / half).ceil() as i32).clamp(1, 12);
    let s0 = ((bottom - (r.y + r.h)) / half).ceil() as i32;
    for sp in s0..s0 + steps {
        hp.push((cx, bottom - sp as f64 * half, il));
    }
    for g in crate::notes::classify(img, &hp) {
        let (kc, kp) = g.head_class();
        if kc == 0 || kp < 0.5 {
            continue;
        }
        let (fc, _) = g.flag_count();
        let (dc, _) = g.dot_count();
        let (sc, _) = g.stem_class();
        let base = match (kc, sc, fc) {
            (3, _, _) => "whole",
            (4, _, _) => "breve",
            (2, _, _) => "half",
            (1, 0, _) => "quarter",
            (1, _, 0) => "quarter",
            (1, _, 1) => "eighth",
            _ => "sixteenth",
        };
        add(&format!("note_{base}{}", if dc > 0 { "_dot" } else { "" }), kp);
    }
    let mut out: Vec<(String, f32)> = best.into_iter().filter(|(_, p)| *p >= 0.2).collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out.truncate(4);
    out
}
