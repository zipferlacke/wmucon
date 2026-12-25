//! Komplette Erkennung einer bereits analysierten Seite (Notenlinien bekannt).

use crate::music::{assemble, attach_lyrics, attach_navigation, attach_text_dynamics, clean_lyrics, share_unisons, PageMusic};
use crate::ocr::{mask_text, TextBox};
use crate::page::PageAnalysis;
use crate::symbols::{detect_with, PageSymbols};

pub struct Recognition {
    pub symbols: PageSymbols,
    pub music: PageMusic,
}

/// Erkennt Symbole und Musik. `texts` (aus der Texterkennung, darf leer sein) werden vorher
/// aus dem Bild maskiert, damit Buchstaben nicht als Noten gelesen werden.
pub fn recognize_with_text(a: &PageAnalysis, texts: &[TextBox]) -> Option<Recognition> {
    recognize_corrected(a, texts, &[])
}

/// Mit Korrekturen des Nutzers (Bereich + was dort ist).
pub fn recognize_corrected(a: &PageAnalysis, texts: &[TextBox], corr: &[(crate::page::Region, crate::page::Hint)]) -> Option<Recognition> {
    let scale = a.scale?;
    if a.staves.is_empty() {
        return None;
    }
    let mut bin = a.binary.clone();
    mask_text(&mut bin, texts, &a.staves);
    let symbols = detect_with(Some(&a.image), &bin, &a.binary, &scale, &a.staves, corr);
    let mut music = assemble(&symbols, &a.staves, scale.interline as f64);
    attach_lyrics(&mut music, texts, &a.staves, scale.interline as f64);
    attach_text_dynamics(&mut music, texts, &a.staves, scale.interline as f64);
    attach_navigation(&mut music, texts, &a.staves, scale.interline as f64);
    clean_lyrics(&mut music);
    share_unisons(&mut music);
    Some(Recognition { symbols, music })
}

pub fn recognize(a: &PageAnalysis) -> Option<Recognition> {
    recognize_with_text(a, &[])
}
