//! Eine Seite komplett analysieren – inklusive automatischer Auflösung –
//! und einzelne Bereiche mit Nutzerhinweis erneut prüfen.

use crate::input::PageSource;
use crate::preprocess::{estimate_skew, flatten_background, rotate, sauvola, sauvola_cut, Binary};
use crate::scale::{measure, Scale};
use crate::staves::{detect, Params};
use crate::Result;
use image::GrayImage;
use omr_core::omr::Staff;
use omr_core::i18n::t2;
use serde::{Deserialize, Serialize};

/// Basis-Auflösung für PDFs.
pub const BASE_DPI: f32 = 300.0;
/// Angestrebter Linienabstand (px) – hier arbeiten alle Schritte am zuverlässigsten.
pub const TARGET_INTERLINE: f32 = 20.0;
/// Darunter wird automatisch hochskaliert bzw. mit mehr DPI gerendert.
pub const MIN_INTERLINE: f32 = 18.0;
/// Darüber wird verkleinert (spart Zeit, z. B. bei 12-MP-Handyfotos).
pub const MAX_INTERLINE: f32 = 40.0;

pub struct PageAnalysis {
    /// Aufbereitetes, gerade gerücktes Graustufenbild – alle Koordinaten beziehen sich darauf.
    pub image: GrayImage,
    pub binary: Binary,
    pub scale: Option<Scale>,
    pub staves: Vec<Staff>,
    /// Korrigierte Schräglage in Grad
    pub skew: f32,
    /// Was automatisch gemacht wurde (für die Oberfläche)
    pub notes: Vec<String>,
    /// Empfindlichkeit der Schwarz-Weiß-Umwandlung (Stufe aus `LEVELS`)
    pub level: usize,
}

/// Analysiert eine Seite. Ist die Auflösung ungünstig, wird automatisch neu gerendert/skaliert.
use crate::memo::timed;

pub fn analyze_page(src: &PageSource) -> Result<PageAnalysis> {
    crate::memo::timed("notenlinien", || {
    let (first, faint) = analyze_levels(timed("  rendern", || src.render(BASE_DPI, 1.0))?, true);
    let il = first.scale.map(|s| s.interline);

    let factor = match il {
        Some(il) if il < MIN_INTERLINE => Some((TARGET_INTERLINE * 1.15 / il).clamp(1.2, 3.0)),
        Some(il) if il > MAX_INTERLINE => Some((TARGET_INTERLINE * 1.2 / il).clamp(0.25, 0.8)),
        None => Some(2.0),
        _ if first.staves.is_empty() => Some(2.0),
        _ => None,
    };
    let Some(f) = factor else { return Ok(first) };

    let second = if src.is_pdf() {
        analyze_levels(timed("  rendern", || src.render((BASE_DPI * f).clamp(150.0, 600.0), 1.0))?, faint).0
    } else {
        // Bilder nicht über ~9000 px Kantenlänge aufblasen
        let (w, h) = first.image.dimensions();
        let f = f.min(9000.0 / w.max(h) as f32);
        if (f - 1.0).abs() < 0.15 {
            return Ok(first);
        }
        analyze_levels(timed("  rendern", || src.render(BASE_DPI, f))?, faint).0
    };

    // Bei Gleichstand gewinnt die günstigere Auflösung (für spätere Schritte wie Notenköpfe wichtig)
    let better = !second.staves.is_empty() && second.staves.len() >= first.staves.len();
    if better {
        let mut res = second;
        let dpi = format!("{:.0}", (BASE_DPI * f).clamp(150.0, 600.0));
        let pct = format!("{:.0}", f * 100.0);
        res.notes.push(if src.is_pdf() {
            t2("Automatisch mit {} DPI gerendert.", "Automatically rendered at {} DPI.", &[&dpi])
        } else if f > 1.0 {
            t2("Bild automatisch auf {} % vergrößert (Auflösung war zu niedrig).", "Image automatically enlarged to {} % (resolution was too low).", &[&pct])
        } else {
            t2("Bild automatisch auf {} % verkleinert (schneller, gleiche Genauigkeit).", "Image automatically reduced to {} % (faster, same accuracy).", &[&pct])
        });
        Ok(res)
    } else {
        Ok(first)
    }
    })
}

/// Ein Durchlauf auf einem fertigen Graustufenbild.
pub fn analyze_image(gray: GrayImage) -> PageAnalysis {
    analyze_levels(gray, true).0
}

/// Empfindlichkeit der Schwarz-Weiß-Umwandlung (k, hellster Tintenwert): normal, dann für blasse
/// Scans und Fotos, auf denen dünne Linien und Hälse sonst verschwinden.
const LEVELS: [(f32, f64); 3] = [(0.34, 200.0), (0.1, 240.0), (0.06, 245.0)];

/// Wie viel Notenzeile gefunden wurde (Summe der Breiten in Seitenbreiten).
fn coverage(staves: &[Staff], width: u32) -> f64 {
    staves.iter().map(|s| (s.right - s.left).max(0.0)).sum::<f64>() / width.max(1) as f64
}

/// `all`: auch die empfindlicheren Stufen probieren und die nehmen, die deutlich mehr Notenzeile
/// zeigt. Liefert auch, ob eine davon gewonnen hat.
fn analyze_levels(gray: GrayImage, all: bool) -> (PageAnalysis, bool) {
    let flat = timed("  hintergrund", || flatten_background(&gray));
    let mut best = analyze_flat(&flat, 0);
    let mut faint = false;
    if all {
        let c0 = coverage(&best.staves, best.image.width());
        let next = analyze_flat(&flat, 1);
        if coverage(&next.staves, next.image.width()) > c0 * 1.08 + 0.05 {
            let last = analyze_flat(&flat, 2);
            let better = coverage(&last.staves, last.image.width()) > coverage(&next.staves, next.image.width()) * 1.05;
            best = if better { last } else { next };
            faint = true;
        }
    }
    (best, faint)
}

fn analyze_flat(flat: &GrayImage, level: usize) -> PageAnalysis {
    let win = (flat.width().min(flat.height()) / 40).clamp(15, 101);
    let a = analyze_win(flat, level, win);
    // Ausschnitt mit wenigen Zeilen: das Fenster war kleiner als ein Notenkopf (gefüllte Köpfe und
    // Balken werden dann innen hell) → nach dem Linienabstand richten
    match a.scale {
        Some(s) if (win as f32) < 2.0 * s.interline => analyze_win(flat, level, window_for(s.interline)),
        _ => a,
    }
}

/// Fenster der Schwarz-Weiß-Umwandlung zum Linienabstand.
fn window_for(il: f32) -> u32 {
    ((2.6 * il) as u32).clamp(15, 151)
}

fn analyze_win(flat: &GrayImage, level: usize, win: u32) -> PageAnalysis {
    let (k, cut) = LEVELS[level];
    let mut notes = Vec::new();
    let bin0 = timed("  sauvola", || sauvola_cut(flat, win, k, cut));

    let skew = timed("  schräglage", || estimate_skew(&bin0, 5.0));
    let (image, bin) = if skew.abs() >= 0.1 {
        notes.push(t2("Schräglage von {}° korrigiert.", "Corrected a tilt of {}°.", &[&format!("{skew:.1}")]));
        let img = timed("  drehen", || rotate(flat, skew));
        let b = timed("  sauvola", || sauvola_cut(&img, win, k, cut));
        (img, b)
    } else {
        (flat.clone(), bin0)
    };

    let scale = timed("  maßstab", || measure(&bin));
    let staves = timed("  linien", || scale.map(|s| detect(&bin, &s, &Params::BROKEN)).unwrap_or_default());
    PageAnalysis { image, binary: bin, scale, staves, skew, notes, level }
}

/// Ausschnitt in Seitenkoordinaten.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Was der Nutzer über den markierten Bereich sagt.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Hint {
    /// „Hier ist ein Notensystem“
    Staff,
    /// „Hier ist nichts“ – Fehlerkennung (Notenzeile) entfernen
    Nothing,
    /// Symbole in diesem Bereich löschen (Notenzeile bleibt)
    Erase,
    /// „Hier ist ein Notenkopf“ (gefüllt / hohl)
    Head,
    Hollow,
    /// Doppelganze (Brevis)
    Breve,
    /// Vorzeichen für die Note rechts daneben
    Flat,
    Sharp,
    Natural,
    /// Taktstrich
    Barline,
    /// Pausen
    RestWhole,
    RestHalf,
    RestQuarter,
    RestEighth,
    RestSixteenth,
    /// Note mit festem Notenwert (Kopf im Bereich bekommt diese Dauer, sonst wird einer gesetzt)
    NoteWhole,
    NoteHalf,
    NoteQuarter,
    NoteEighth,
    NoteSixteenth,
    /// Punkt an der Note im Bereich (verlängert um die Hälfte); nochmal = Punkt weg
    Dot,
    /// Note im Bereich eine Stufe höher / tiefer
    PitchUp,
    PitchDown,
    /// Vorzeichen der Note im Bereich entfernen
    AccNone,
    /// „Nicht relevant“: hier nichts melden (unbekannte Zeichen, unerklärte Tinte, Taktprüfung)
    Ignore,
}

impl Hint {
    /// Notenwert in Vierteln für die Noten-Korrekturen
    pub fn note_value(self) -> Option<f64> {
        match self {
            Hint::NoteWhole => Some(4.0),
            Hint::NoteHalf => Some(2.0),
            Hint::NoteQuarter => Some(1.0),
            Hint::NoteEighth => Some(0.5),
            Hint::NoteSixteenth => Some(0.25),
            _ => None,
        }
    }
}

impl Hint {
    /// Korrektur eines Symbols (nicht der Notenzeilen)
    pub fn is_symbol(self) -> bool {
        !matches!(self, Hint::Staff | Hint::Nothing)
    }

    /// Der Nutzer hat gesagt, was hier steht: unbekannte Zeichen und unerklärte Tinte im Bereich
    /// nicht mehr melden (auch nach neuer Erkennung).
    pub fn explains(self) -> bool {
        self.is_symbol()
    }
}

pub struct RegionResult {
    /// Gefundene Notenzeilen in Seitenkoordinaten
    pub staves: Vec<Staff>,
    pub scale: Option<Scale>,
}

/// Prüft einen Bereich erneut – mit gelockerten Grenzwerten und mehreren Binarisierungen.
/// `page_scale` = Maßstab der ganzen Seite (Fallback, falls der Ausschnitt zu klein zum Messen ist).
pub fn recheck_region(image: &GrayImage, region: Region, hint: Hint, page_scale: Option<Scale>) -> RegionResult {
    if hint == Hint::Nothing {
        return RegionResult { staves: vec![], scale: page_scale };
    }
    let il = page_scale.map(|s| s.interline).unwrap_or(TARGET_INTERLINE);
    // etwas Rand dazu, damit Linienenden nicht abgeschnitten werden
    let margin = (il * 1.5) as f64;
    let x0 = (region.x - margin).max(0.0) as u32;
    let y0 = (region.y - margin).max(0.0) as u32;
    let x1 = ((region.x + region.w + margin) as u32).min(image.width());
    let y1 = ((region.y + region.h + margin) as u32).min(image.height());
    if x1 <= x0 + 8 || y1 <= y0 + 8 {
        return RegionResult { staves: vec![], scale: page_scale };
    }
    let crop = image::imageops::crop_imm(image, x0, y0, x1 - x0, y1 - y0).to_image();

    // Zu kleine Notenlinien im Ausschnitt → lokal vergrößern
    let up = if il < MIN_INTERLINE { (TARGET_INTERLINE / il).clamp(1.0, 3.0) } else { 1.0 };
    let crop = if up > 1.05 {
        image::imageops::resize(
            &crop,
            (crop.width() as f32 * up) as u32,
            (crop.height() as f32 * up) as u32,
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        crop
    };

    let mut best: Option<(Vec<Staff>, Option<Scale>)> = None;
    for &(k, win_f) in &[(0.34f32, 3.0f32), (0.2, 3.0), (0.45, 2.0), (0.15, 5.0)] {
        let win = ((il * up * win_f) as u32).clamp(9, 151) | 1;
        let bin = sauvola(&crop, win, k);
        // Maßstab lokal messen; misslingt das, den Seitenmaßstab nehmen
        let local = measure(&bin).filter(|s| {
            let expect = il * up;
            (s.interline - expect).abs() < expect * 0.5
        });
        let scale = local.or(page_scale.map(|s| Scale { line: s.line * up, interline: s.interline * up }));
        let Some(scale) = scale else { continue };
        let staves = detect(&bin, &scale, &Params::RELAXED);
        let better = match &best {
            None => true,
            Some((b, _)) => staves.len() > b.len(),
        };
        if better {
            best = Some((staves, Some(scale)));
        }
    }

    let (staves, scale) = best.unwrap_or_default();
    // Zurück in Seitenkoordinaten
    let map = |v: f64, off: u32| v / up as f64 + off as f64;
    let staves = staves
        .into_iter()
        .map(|mut s| {
            s.left = map(s.left, x0);
            s.right = map(s.right, x0);
            s.top = map(s.top, y0);
            s.bottom = map(s.bottom, y0);
            for line in &mut s.lines {
                for p in line.iter_mut() {
                    p[0] = map(p[0], x0);
                    p[1] = map(p[1], y0);
                }
            }
            s
        })
        .collect();
    RegionResult {
        staves,
        scale: scale.map(|s| Scale { line: s.line / up, interline: s.interline / up }),
    }
}

/// Analyse aus einem gespeicherten, bereits aufbereiteten Seitenbild wiederherstellen
/// (für „Bereich prüfen“: Notenlinien kommen vom Nutzer-Stand, Bild wird neu binarisiert).
pub fn rebuild(image: GrayImage, scale: Option<Scale>, staves: Vec<Staff>, level: usize) -> PageAnalysis {
    let win = (image.width().min(image.height()) / 40).clamp(15, 101);
    let win = scale.filter(|s| (win as f32) < 2.0 * s.interline).map_or(win, |s| window_for(s.interline));
    let (k, cut) = LEVELS[level.min(LEVELS.len() - 1)];
    let binary = sauvola_cut(&image, win, k, cut);
    PageAnalysis { image, binary, scale, staves, skew: 0.0, notes: vec![], level }
}
