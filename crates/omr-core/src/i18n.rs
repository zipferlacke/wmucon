//! Zweisprachige Meldungen (Deutsch/Englisch) für alles, was der Nutzer sieht.
//! Die Sprache wird einmal pro Durchlauf gesetzt (Einstellung „auto“ → Systemsprache).

use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

/// `lang` = `de` | `en` | `auto`; `system` = Systemsprache, z. B. `de_DE.UTF-8`.
pub fn set(lang: &str, system: &str) {
    let en = match lang {
        "en" => true,
        "de" => false,
        _ => !system.to_ascii_lowercase().starts_with("de"),
    };
    EN.store(en, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// Fester Text in der aktuellen Sprache.
pub fn tr(de: &'static str, en: &'static str) -> &'static str {
    if is_en() { en } else { de }
}

/// Text mit Platzhaltern `{}` (der Reihe nach ersetzt).
pub fn t2(de: &str, en: &str, args: &[&str]) -> String {
    let mut s = if is_en() { en } else { de }.to_string();
    for a in args {
        if let Some(i) = s.find("{}") {
            s.replace_range(i..i + 2, a);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch() {
        set("en", "");
        assert_eq!(t2("{} Seiten", "{} pages", &["3"]), "3 pages");
        set("auto", "de_DE.UTF-8");
        assert_eq!(tr("Ja", "Yes"), "Ja");
        set("auto", "fr_FR");
        assert!(is_en());
        set("de", "");
    }
}
