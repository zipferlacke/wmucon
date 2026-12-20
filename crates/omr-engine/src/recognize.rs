//! Komplette Erkennung einer bereits analysierten Seite (Notenlinien bekannt).

use crate::music::{assemble, attach_lyrics, attach_navigation, attach_text_dynamics, clean_lyrics, PageMusic};
use crate::ocr::{mask_text, TextBox};
use crate::page::PageAnalysis;
use crate::ai::{SegMap, SegModel, SegPlan};
use crate::symbols::{detect_with, PageSymbols};

pub struct Recognition {
    pub symbols: PageSymbols,
    pub music: PageMusic,
}

/// Erkennt Symbole und Musik. `texts` (aus der Texterkennung, darf leer sein) werden vorher
/// aus dem Bild maskiert, damit Buchstaben nicht als Noten gelesen werden.
pub fn recognize_with_text(a: &PageAnalysis, texts: &[TextBox]) -> Option<Recognition> {
    recognize_full(a, texts, None)
}

/// Lohnt die KI-Karte für diese Seite? Bei sauberen, digital erzeugten Seiten (PDF aus einem
/// Notensatzprogramm) bringt sie nichts – dort reichen Formregeln und Erkennungsmodell, und die
/// Karte kostet den Großteil der Rechenzeit. Bei Scans und Fotos verbessert sie die Notenköpfe.
/// Merkmal: Anteil grauer Pixel (Rauschen, Papier, unscharfe Ränder) im Verhältnis zur Tinte;
/// gerenderte Vektorseiten haben nur Kantenglättung. `OMR_AI_ALWAYS=1` rechnet sie immer.
pub fn needs_ai(a: &PageAnalysis) -> bool {
    if std::env::var_os("OMR_AI_ALWAYS").is_some() {
        return true;
    }
    let raw = a.image.as_raw();
    let step = (raw.len() / 400_000).max(1);
    let (mut mid, mut ink) = (0usize, 0usize);
    for &v in raw.iter().step_by(step) {
        mid += (v > 40 && v < 215) as usize;
        ink += (v < 128) as usize;
    }
    // gemessen: saubere PDFs ≈ 0,3, Scans und Fotos ≥ 1,2
    ink == 0 || mid as f64 / ink as f64 > 0.6
}

/// KI-Karte für eine analysierte Seite (nur Streifen um die Notenzeilen).
pub fn segment(a: &PageAnalysis, model: &SegModel) -> Option<SegMap> {
    segment_progress(a, model, &|_| {})
}

/// Wie [`segment`], meldet den fertigen Anteil (0..1).
pub fn segment_progress(a: &PageAnalysis, model: &SegModel, progress: &dyn Fn(f64)) -> Option<SegMap> {
    let (il, rows) = segment_rows(a)?;
    model.segment_progress(&a.image, il, &rows, progress).ok()
}

/// Dieselbe Aufgabe in einzelne Fenster zerlegt (Browser: auf mehrere Worker verteilt).
pub fn segment_plan(a: &PageAnalysis) -> Option<SegPlan> {
    let (il, rows) = segment_rows(a)?;
    SegPlan::new(&a.image, il, &rows).ok()
}

fn segment_rows(a: &PageAnalysis) -> Option<(f64, Vec<(f64, f64)>)> {
    let il = a.scale?.interline as f64;
    Some((il, a.staves.iter().map(|s| (s.top - 5.0 * il, s.bottom + 5.0 * il)).collect()))
}

/// Wie [`recognize_with_text`], dazu optional die KI-Karte (Notenköpfe).
pub fn recognize_full(a: &PageAnalysis, texts: &[TextBox], ai: Option<&SegMap>) -> Option<Recognition> {
    recognize_corrected(a, texts, ai, &[])
}

/// Mit Korrekturen des Nutzers (Bereich + was dort ist).
pub fn recognize_corrected(a: &PageAnalysis, texts: &[TextBox], ai: Option<&SegMap>, corr: &[(crate::page::Region, crate::page::Hint)]) -> Option<Recognition> {
    let scale = a.scale?;
    if a.staves.is_empty() {
        return None;
    }
    let mut bin = a.binary.clone();
    mask_text(&mut bin, texts, &a.staves);
    let symbols = detect_with(Some(&a.image), &bin, &a.binary, &scale, &a.staves, ai, corr);
    let mut music = assemble(&symbols, &a.staves, scale.interline as f64);
    attach_lyrics(&mut music, texts, &a.staves, scale.interline as f64);
    attach_text_dynamics(&mut music, texts, &a.staves, scale.interline as f64);
    attach_navigation(&mut music, texts, &a.staves, scale.interline as f64);
    clean_lyrics(&mut music);
    Some(Recognition { symbols, music })
}

pub fn recognize(a: &PageAnalysis) -> Option<Recognition> {
    recognize_with_text(a, &[])
}
