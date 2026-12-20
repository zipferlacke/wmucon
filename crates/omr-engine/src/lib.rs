//! omr-engine – die eigene Erkennung von WMucon. Läuft komplett im Prozess:
//! keine externen Programme, keine Java-Laufzeit.
//!
//! Ablauf pro Seite (angelehnt an die bewährten Audiveris-Schritte):
//! 1. [`input`]      – PDF (reines Rust via hayro) oder Bild laden
//! 2. [`preprocess`] – Graustufen, Hintergrund ausgleichen (Schatten bei Fotos),
//!    adaptiv binarisieren (Sauvola), Schräglage korrigieren
//! 3. [`scale`]      – Linienstärke und Linienabstand messen (wie Audiveris' SCALE-Schritt)
//! 4. [`staves`]     – Notenlinien finden (Projektion in vertikalen Streifen + Verkettung)
//! 5. [`page`]       – alles zusammen, inkl. automatischer Auflösung und
//!    „Bereich neu prüfen“ mit Nutzerhinweis
//!
//! Die KI-Modelle (ONNX) kommen in späteren Schritten als zweite Meinung dazu.

pub mod input;
pub mod ai;
pub mod curves;
pub mod detect;
pub mod glyphs;
pub mod memo;
pub mod notes;
pub mod music;
pub mod nav;
pub mod ocr;
pub mod page;
pub mod raster;
pub mod recognize;
pub mod preprocess;
pub mod scale;
pub mod session;
pub mod staves;
pub mod symbols;

pub use page::{analyze_page, rebuild, recheck_region, Hint, PageAnalysis, Region};

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Image(image::ImageError),
    Pdf(String),
    Format(String),
}

impl std::error::Error for Error {}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "Datei konnte nicht gelesen werden: {e}"),
            Error::Image(e) => write!(f, "Bild konnte nicht gelesen werden: {e}"),
            Error::Pdf(e) => write!(f, "PDF konnte nicht gelesen werden: {e}"),
            Error::Format(e) => write!(f, "{e}"),
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<image::ImageError> for Error {
    fn from(e: image::ImageError) -> Self {
        Error::Image(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
