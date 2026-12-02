//! Komplette Erkennung einer bereits analysierten Seite (Notenlinien bekannt).

use crate::music::{assemble, attach_lyrics, attach_navigation, attach_text_dynamics, clean_lyrics, PageMusic};
use crate::ocr::{mask_text, TextBox};
use crate::page::PageAnalysis;
use crate::ai::{SegMap, SegModel};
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

/// KI-Karte für eine analysierte Seite (nur Streifen um die Notenzeilen).
pub fn segment(a: &PageAnalysis, model: &SegModel) -> Option<SegMap> {
    let il = a.scale?.interline as f64;
    let rows: Vec<(f64, f64)> = a.staves.iter().map(|s| (s.top - 5.0 * il, s.bottom + 5.0 * il)).collect();
    model.segment(&a.image, il, &rows).ok()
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
