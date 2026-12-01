//! Komplette Erkennung einer bereits analysierten Seite (Notenlinien bekannt).

use crate::music::{assemble, attach_lyrics, attach_navigation, PageMusic};
use crate::ocr::{mask_text, TextBox};
use crate::page::PageAnalysis;
use crate::symbols::{detect, PageSymbols};

pub struct Recognition {
    pub symbols: PageSymbols,
    pub music: PageMusic,
}

/// Erkennt Symbole und Musik. `texts` (aus der Texterkennung, darf leer sein) werden vorher
/// aus dem Bild maskiert, damit Buchstaben nicht als Noten gelesen werden.
pub fn recognize_with_text(a: &PageAnalysis, texts: &[TextBox]) -> Option<Recognition> {
    let scale = a.scale?;
    if a.staves.is_empty() {
        return None;
    }
    let mut bin = a.binary.clone();
    mask_text(&mut bin, texts, &a.staves);
    let symbols = detect(&bin, &a.binary, &scale, &a.staves);
    let mut music = assemble(&symbols, &a.staves, scale.interline as f64);
    attach_lyrics(&mut music, texts, &a.staves, scale.interline as f64);
    attach_navigation(&mut music, texts, &a.staves, scale.interline as f64);
    Some(Recognition { symbols, music })
}

pub fn recognize(a: &PageAnalysis) -> Option<Recognition> {
    recognize_with_text(a, &[])
}
