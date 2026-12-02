//! Einstellungen (JSON im App-Konfigurationsordner).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Eigener Pfad zu MuseScore (leer = Standardprogramm des Systems)
    pub musescore_path: Option<String>,
    /// Texte erkennen (lädt beim ersten Mal die Textmodelle)
    pub ocr: bool,
    /// zusätzlich kyrillische Schrift (Ukrainisch) erkennen
    pub cyrillic: bool,
    /// Sprache der Oberfläche: `de`, `en` oder `auto` (Systemsprache)
    pub language: String,
    /// Sprache der Texte in den Noten: `auto`, `de`, `en`, `fr`, `pl`, `uk`
    pub text_language: String,
    /// KI-Erkennung der Notenköpfe (genauer bei Scans, langsamer)
    pub ai: bool,
    /// Weitere Strophen in der Ausgabe: `auto` (wie im Original), `notes` (alle unter die Noten),
    /// `block` (als Textblock am Ende)
    pub verse_layout: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self { musescore_path: None, ocr: true, cyrillic: true, language: "auto".into(), text_language: "auto".into(), ai: true, verse_layout: "auto".into() }
    }
}

impl Settings {
    fn file(dir: &Path) -> PathBuf {
        dir.join("settings.json")
    }

    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(Self::file(dir))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(
            Self::file(dir),
            serde_json::to_string_pretty(self).expect("Settings sind serialisierbar"),
        )
    }
}

/// Leere Strings aus dem Formular als `None` behandeln.
pub fn non_empty(v: &Option<String>) -> Option<&str> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty())
}
