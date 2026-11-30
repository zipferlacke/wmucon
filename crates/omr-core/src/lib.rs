//! omr-core – reine Auswertungslogik für WMucon.
//!
//! Alles hier arbeitet nur auf Bytes/Strings (kein Dateisystem, keine Prozesse),
//! damit das Crate später auch nach WebAssembly kompiliert werden kann.
//!
//! * [`omr`]      – liest Audiveris-Projektdateien (`.omr`, ein ZIP mit `sheet#N/sheet#N.xml`)
//! * [`category`] – ordnet Audiveris-Symbole Kategorien und Farben zu
//! * [`musicxml`] – liest MusicXML (`.mxl` oder `.musicxml`) in vergleichbare Takt-Tokens
//! * [`compare`]  – vergleicht die Takte zweier Erkennungen (Audiveris vs. homr)
//! * [`homr`]     – liest homr-Notensystem-Positionen (`--write-staff-positions`)
//! * [`report`]   – setzt alles zu einem Ergebnis pro Seite zusammen

pub mod category;
pub mod compare;
pub mod homr;
pub mod i18n;
pub mod musicxml;
pub mod omr;
pub mod report;
mod xml;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("ZIP-Archiv ungültig: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("XML ungültig: {0}")]
    Xml(String),
    #[error("IO-Fehler: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, Error>;
