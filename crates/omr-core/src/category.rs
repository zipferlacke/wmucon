//! Zuordnung der Audiveris-Symboltypen (XML-Elementnamen der „Inters“) zu Kategorien.
//!
//! Die Kategorien bilden die oberste Ebene der Legende im Viewer; darunter
//! kommt der konkrete Audiveris-`shape` (z. B. `NOTEHEAD_BLACK`).

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryInfo {
    pub id: &'static str,
    pub label: &'static str,
    /// Farbe als Hex – wird im Frontend als Strich/Füllung verwendet.
    pub color: &'static str,
}

/// Reihenfolge = Reihenfolge in der Legende.
pub const CATEGORIES: &[CategoryInfo] = &[
    // Noten und Pausen dunkelblau, Vorzeichen hellblau, Schlüssel/Taktart violett, Taktstriche orange
    CategoryInfo { id: "notes", label: "Noten", color: "#1e40af" },
    CategoryInfo { id: "stems", label: "Hälse, Fähnchen & Balken", color: "#1e3a8a" },
    CategoryInfo { id: "rests", label: "Pausen", color: "#1e40af" },
    CategoryInfo { id: "accidentals", label: "Vorzeichen & Tonart", color: "#0ea5e9" },
    CategoryInfo { id: "clefs", label: "Schlüssel", color: "#7c3aed" },
    CategoryInfo { id: "time", label: "Taktart", color: "#7c3aed" },
    CategoryInfo { id: "barlines", label: "Taktstriche & Klammern", color: "#ea580c" },
    CategoryInfo { id: "dots", label: "Punkte & Artikulation", color: "#ca8a04" },
    CategoryInfo { id: "expression", label: "Dynamik & Bögen", color: "#dc2626" },
    CategoryInfo { id: "text", label: "Text & Liedtext", color: "#4b5563" },
    CategoryInfo { id: "ledgers", label: "Hilfslinien", color: "#64748b" },
    CategoryInfo { id: "other", label: "Sonstiges", color: "#78716c" },
];

/// Kategorie-ID für einen Audiveris-Inter-Elementnamen.
pub fn category_of(kind: &str) -> &'static str {
    match kind {
        "head" | "hidden-head" | "head-chord" | "small-chord" | "grace-chord" => "notes",
        "stem" | "hidden-stem" | "flag" | "small-flag" | "beam" | "beam-hook" | "small-beam"
        | "beam-group" => "stems",
        "rest" | "rest-chord" | "multiple-rest" | "measure-repeat" | "simile" => "rests",
        "alter" | "key-alter" | "key" => "accidentals",
        "clef" => "clefs",
        "time-whole" | "time-pair" | "time-number" | "time-custom" | "beat-unit" => "time",
        "barline" | "staff-barline" | "bar-connector" | "repeat-dot" | "bracket" | "brace"
        | "bracket-connector" | "ending" | "vertical-serif" => "barlines",
        "augmentation-dot" | "articulation" | "fermata" | "fermata-arc" | "fermata-dot"
        | "ornament" | "arpeggiato" | "tremolo" | "breath-mark" | "caesura" | "plucking"
        | "fingering" | "playing" => "dots",
        "dynamics" | "wedge" | "slur" | "octave-shift" | "pedal" | "tuplet" => "expression",
        "word" | "sentence" | "lyric-item" | "lyric-line" | "chord-name" | "metronome"
        | "rehearsal" | "number" | "measure-count" | "fret" | "music-word" => "text",
        "ledger" | "segment" => "ledgers",
        _ => "other",
    }
}

pub fn categories() -> Vec<CategoryInfo> {
    CATEGORIES.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_and_unknown() {
        assert_eq!(category_of("head"), "notes");
        assert_eq!(category_of("staff-barline"), "barlines");
        assert_eq!(category_of("irgendwas-neues"), "other");
        assert!(CATEGORIES.iter().any(|c| c.id == "other"));
    }
}
