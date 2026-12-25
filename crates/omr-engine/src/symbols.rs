//! Klassische Symbolerkennung auf einer Seite mit bekannten Notenzeilen.
//!
//! Reihenfolge (jede Stufe nutzt die vorherigen):
//! 1. Notenlinien entfernen (Symbole, die Linien kreuzen, bleiben)
//! 2. Kopfbereich je Notenzeile: Schlüssel, Tonart, Taktart
//! 3. Gefüllte Notenköpfe = Maxima der Distanztransformation mit passender Form,
//!    hohle Notenköpfe/ganze Noten = eingeschlossene, quer-ovale Weißflächen
//! 4. Senkrechte Striche → Hälse (an Köpfen) oder Taktstriche (Linie oben bis unten)
//! 5. Balken/Fähnchen am Halsende zählen, Verlängerungspunkte, Vorzeichen vor Köpfen
//! 6. Pausen (Balken-Pausen, Viertelpause), Hilfslinien
//! 7. Taktstriche → Systeme (welche Notenzeilen gehören zusammen) und Takte

use crate::preprocess::Binary;
use crate::raster::{components, distance, fill_ratio, hrun, line_y, remove_staff_lines, vrun, Comp};
use crate::scale::Scale;
use omr_core::omr::{Staff, Symbol};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clef {
    Treble,
    Bass,
    Alto,
    /// C-Schlüssel auf der vierten Linie
    Tenor,
    /// C-Schlüssel auf der ersten Linie
    Soprano,
    /// Violinschlüssel mit 8 darunter (Tenor, Gitarre): klingt eine Oktave tiefer
    Treble8,
    /// Violinschlüssel mit 8 darüber
    TrebleUp,
    /// Bassschlüssel mit 8 darunter
    Bass8,
}

impl Clef {
    /// ohne die 8
    pub fn base(self) -> Clef {
        match self {
            Clef::Treble8 | Clef::TrebleUp => Clef::Treble,
            Clef::Bass8 => Clef::Bass,
            c => c,
        }
    }

    /// Oktavversatz der 8 am Schlüssel
    pub fn octave(self) -> i32 {
        match self {
            Clef::Treble8 | Clef::Bass8 => -1,
            Clef::TrebleUp => 1,
            _ => 0,
        }
    }

    /// Name der Form (Zeichen auf der Seite)
    pub fn shape(self) -> &'static str {
        match self.base() {
            Clef::Treble => "G_CLEF",
            Clef::Bass => "F_CLEF",
            _ => "C_CLEF",
        }
    }

    /// Stufen (über der untersten Linie), auf denen die Vorzeichen der Tonart stehen
    pub fn key_places(self, flats: bool) -> [i32; 7] {
        let list = if flats { [4, 7, 3, 6, 2, 5, 1] } else { [8, 5, 9, 6, 3, 7, 4] };
        match (self.base(), flats) {
            (Clef::Bass, _) => list.map(|s| s - 2),
            (Clef::Alto, _) => list.map(|s| s - 1),
            (Clef::Tenor, true) => list.map(|s| s + 1),
            (Clef::Tenor, false) => [2, 6, 3, 7, 4, 8, 5],
            (Clef::Soprano, true) => [6, 2, 5, 1, 4, 0, 3],
            (Clef::Soprano, false) => [3, 7, 4, 8, 5, 2, 6],
            _ => list,
        }
    }
}

/// Oktavzeichen über bzw. unter einer Notenzeile: Bereich x0..x1, Versatz in Stufen (±7)
#[derive(Debug, Clone, Copy)]
pub struct Ottava {
    pub staff: usize,
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
    pub shift: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acc {
    Sharp,
    Flat,
    Natural,
    DoubleSharp,
    DoubleFlat,
}

impl Acc {
    pub fn alter(self) -> i32 {
        match self {
            Acc::Sharp => 1,
            Acc::Flat => -1,
            Acc::Natural => 0,
            Acc::DoubleSharp => 2,
            Acc::DoubleFlat => -2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Head {
    /// Außenbreite (nur hohle Köpfe, sonst 0)
    pub outer_w: f64,
    pub x: f64,
    pub y: f64,
    pub filled: bool,
    pub staff: usize,
    /// halbe Linienabstände über der untersten Linie
    pub steps: i32,
    pub stem: Option<usize>,
    pub dot: bool,
    pub acc: Option<Acc>,
    /// zweite Deutung des Vorzeichens (♯/♮ oder ♭/♮ schwer zu unterscheiden): zählt, wenn die erste an
    /// dieser Stelle nichts ändern würde
    pub acc_alt: Option<Acc>,
    /// Brevis (Doppelganze: hohler Kopf zwischen senkrechten Strichen)
    pub breve: bool,
    /// Kein sicherer Punkt gefunden, aber rechts neben dem Kopf liegt ein punktartiger Fleck
    /// (z. B. auf einer Notenlinie) – Hinweis für die Takt-Reparatur
    pub dot_maybe: bool,
    /// vom Nutzer festgelegter Notenwert (Viertel, ohne Punkt)
    pub forced: Option<f64>,
    /// vom Nutzer festgelegt: punktiert ja/nein
    pub forced_dot: Option<bool>,
    /// deutlich kleiner als die übrigen Köpfe der Seite: Vorschlagsnote
    pub small: bool,
    pub conf: f64,
}

#[derive(Debug, Clone)]
pub struct Stem {
    pub x: f64,
    pub y0: f64,
    pub y1: f64,
    pub up: bool,
    pub heads: Vec<usize>,
    /// Anzahl Balken/Fähnchen
    pub flags: u8,
    pub beamed: bool,
}

#[derive(Debug, Clone)]
pub struct Rest {
    pub x: f64,
    pub staff: usize,
    pub dur: f64,
    pub bbox: (f64, f64, f64, f64),
    pub conf: f64,
}

#[derive(Debug, Clone)]
pub struct Barline {
    pub x: f64,
    pub first: usize,
    pub last: usize,
    pub y0: f64,
    pub y1: f64,
    /// dicker Strich (Schluss-/Wiederholungsstrich)
    pub thick: bool,
    /// gemessene Strichbreite in Pixeln
    pub width: f64,
}

/// Zusammengehörige Taktstriche (z. B. dünn+dick mit Wiederholungspunkten).
#[derive(Debug, Clone)]
pub struct BarGroup {
    pub x: f64,
    pub x0: f64,
    pub x1: f64,
    pub first: usize,
    pub last: usize,
    /// MusicXML bar-style: `regular`, `light-light`, `light-heavy`, `heavy-light`, `heavy`
    pub style: &'static str,
    /// Punkte links (Wiederholung rückwärts) / rechts (Wiederholung vorwärts)
    pub dots_left: bool,
    pub dots_right: bool,
}

#[derive(Debug, Clone)]
pub struct StaffHeader {
    pub clef: Clef,
    /// Sicherheit des Erkennungsmodells für diesen Schlüssel (0: keine Angabe)
    pub clef_prob: f32,
    /// Quintenzirkel: +n Kreuze, −n Be
    pub key: i32,
    /// Ende des Kopfbereichs (x)
    pub end: f64,
    pub time_sig: bool,
    /// Taktzeichen statt Ziffern: `common` (C) oder `cut` (¢, Alla breve)
    pub time_symbol: Option<&'static str>,
    /// Schlüsselwechsel mitten in der Zeile
    pub changes: Vec<ClefChange>,
    /// Tonartwechsel in der Zeile: x des Taktstrichs davor, Ende der Vorzeichen, neue Tonart
    pub key_changes: Vec<(f64, f64, i32)>,
}

/// Kleiner Schlüssel mitten in der Zeile: gilt für alle Noten rechts davon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClefChange {
    pub clef: Clef,
    /// Kasten (x0, y0, x1, y1)
    pub bbox: (f64, f64, f64, f64),
}

impl ClefChange {
    pub fn x(&self) -> f64 {
        (self.bbox.0 + self.bbox.2) / 2.0
    }
}

pub struct PageSymbols {
    /// Oktavzeichen („8va“)
    pub ottavas: Vec<Ottava>,
    /// Triolenziffern (x, y)
    pub tuplets: Vec<(f64, f64)>,
    /// Klammern links (eckig/geschweift): verbinden Notenzeilen first..=last zu einem System
    /// Klammern links am System: erste/letzte Notenzeile, `bracket` | `brace`
    pub brackets: Vec<(usize, usize, &'static str)>,
    pub headers: Vec<StaffHeader>,
    pub heads: Vec<Head>,
    pub stems: Vec<Stem>,
    pub rests: Vec<Rest>,
    pub barlines: Vec<Barline>,
    pub bar_groups: Vec<BarGroup>,
    /// Faulenzer (Takt wiederholen): x, Notenzeile
    pub similes: Vec<(f64, usize)>,
    /// Volten, Segno, Coda (über den Notenzeilen, im Originalbild gesucht)
    pub nav: crate::nav::NavSigns,
    /// Für das Overlay (Audiveris-ähnliche Namen, damit Legende/Labels passen)
    pub overlay: Vec<Symbol>,
    /// Halte- und Bindebögen
    pub curves: Vec<crate::curves::Curve>,
    /// gedruckte Taktangaben
    pub meters: Vec<crate::ziffern::Meter>,
    /// Artikulation, Verzierungen, Fermaten, Dynamik, Atemzeichen … (vom Zeichen-Klassifikator)
    pub marks: Vec<Mark>,
    /// Notenköpfe, die das Erkennungsmodell sieht, die aber fehlen (z. B. Akkordtöne): x, y,
    /// Notenzeile, hohl – die Sitzung probiert sie aus und behält sie, wo kein Takt schlechter wird
    pub det_heads: Vec<(f64, f64, usize, bool)>,
}

/// Zeichen an einer Note oder Stelle (Klassenname wie im Klassifikator, z. B. `staccato`, `dyn_mf`).
#[derive(Debug, Clone)]
pub struct Mark {
    pub kind: &'static str,
    pub x: f64,
    pub y: f64,
    pub staff: usize,
    /// über der Notenzeile (sonst darunter/innerhalb)
    pub above: bool,
    pub conf: f64,
}

pub(crate) fn sym_pub(kind: &str, shape: &str, cat: &'static str, x: f64, y: f64, w: f64, h: f64, conf: f64, staff: usize) -> Symbol {
    sym(kind, shape, cat, x, y, w, h, conf, staff)
}

/// Fleck, in dem das Erkennungsmodell sicher ein ♭/♯/♮ sieht: und steht rechts daneben eine Note ohne Vorzeichen,
/// bekommt sie es (und es wird gezeichnet) → `true`.
fn accidental_from_blob(dets: &[crate::detect::Det], staves: &[Staff], heads: &mut [Head], overlay: &mut Vec<Symbol>, (x, y, w, h): (f64, f64, f64, f64), k: usize) -> bool {
    let sil = staff_il(staves, k, x + w / 2.0);
    if w > 2.0 * sil || h > 4.5 * sil || h < 0.8 * sil {
        return false;
    }
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    // nur wenn rechts daneben überhaupt eine Note ohne Vorzeichen steht
    let near = |hd: &Head| hd.staff == k && hd.acc.is_none() && hd.x > cx && hd.x - cx < 3.0 * sil && (hd.y - cy).abs() < 1.2 * sil;
    if !heads.iter().any(near) {
        return false;
    }
    let best = dets
        .iter()
        .filter(|d| d.staff == k && d.contains(cx, cy, 0.2 * sil))
        .filter_map(|d| {
            let acc = match d.class {
                "flat" => Acc::Flat,
                "sharp" => Acc::Sharp,
                "natural" => Acc::Natural,
                _ => return None,
            };
            Some((acc, d.prob))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1));
    let Some((acc, p)) = best.filter(|b| b.1 >= 0.65) else { return false };
    if std::env::var("OMR_ACC").is_ok() {
        eprintln!("Fleck → Vorzeichen {x:.0},{y:.0} {w:.0}x{h:.0}: {acc:?} {p:.2}");
    }
    let by = if acc == Acc::Flat { y + 0.72 * h } else { cy };
    let fit = |hd: &Head| (hd.x - cx) + 1.5 * (hd.y - by).abs();
    let Some(hd) = heads.iter_mut().filter(|hd| near(hd)).min_by(|a, b| fit(a).total_cmp(&fit(b))) else { return false };
    hd.acc = Some(acc);
    if std::env::var("OMR_ACC").is_ok() {
        eprintln!("Vorzeichen Fleck {acc:?} → Kopf {:.0},{:.0}", hd.x, hd.y);
    }
    let shape = match acc {
        Acc::Sharp => "SHARP",
        Acc::Flat => "FLAT",
        _ => "NATURAL",
    };
    overlay.push(sym("alter", shape, "accidentals", x, y, w, h, p as f64, k));
    true
}

/// Teil eines schon erkannten Vorzeichens (z. B. die von einer Notenlinie abgetrennte Hälfte eines ♯):
/// gleiche Spalte, direkt darüber oder darunter → dem Vorzeichen zuschlagen → `true`.
fn joins_accidental(overlay: &mut [Symbol], staves: &[Staff], (x, y, w, h): (f64, f64, f64, f64), k: usize) -> bool {
    let sil = staff_il(staves, k, x + w / 2.0);
    let Some(s) = overlay.iter_mut().find(|s| {
        s.kind == "alter" && {
            let ov = (s.x + s.w).min(x + w) - s.x.max(x);
            let gap = (y - (s.y + s.h)).max(s.y - (y + h));
            ov > 0.5 * w.min(s.w) && gap < 0.6 * sil && (s.h + h + gap.max(0.0)) < 4.5 * sil
        }
    }) else {
        return false;
    };
    let (x0, y0) = (s.x.min(x), s.y.min(y));
    let (x1, y1) = ((s.x + s.w).max(x + w), (s.y + s.h).max(y + h));
    (s.x, s.y, s.w, s.h) = (x0, y0, x1 - x0, y1 - y0);
    true
}

fn sym(kind: &str, shape: &str, cat: &'static str, x: f64, y: f64, w: f64, h: f64, conf: f64, staff: usize) -> Symbol {
    Symbol {
        id: 0,
        kind: kind.into(),
        shape: shape.into(),
        category: cat,
        grade: Some((conf * 1000.0).round() / 1000.0),
        ctx_grade: None,
        staff: Some(staff as i64 + 1),
        system_id: 0,
        abnormal: false,
        x,
        y,
        w,
        h,
        text: None,
        role: None,
    }
}

/// `raw` = Originalbild ohne Textmaske (für Volten, Segno, Coda über den Zeilen).
/// Was nur von Bild und Notenlinien abhängt: gilt für alle Durchgänge und jede spätere Korrektur.
struct Base {
    /// ohne Notenlinien
    clean: Binary,
    blab: Vec<u32>,
    bcomps: Vec<Comp>,
    dist: Vec<f32>,
    /// dickste Stellen (mögliche gefüllte Köpfe): x, y, Abstand zum Rand
    peaks: Vec<(usize, usize, f32)>,
    /// eingeschlossene Weißflächen im Bild mit Linien
    wcomps: Vec<Comp>,
}

static BASE: crate::memo::Memo<u64, std::sync::Arc<Base>> = crate::memo::Memo::new(1);

fn base_of(bin: &Binary, staves: &[Staff], line: f32, il: f64) -> std::sync::Arc<Base> {
    let mut key: u64 = 0xcbf2_9ce4_8422_2325 ^ ((bin.width as u64) << 32 | bin.height as u64);
    let mut mix = |v: u64| key = (key ^ v).wrapping_mul(0x0100_0000_01b3).rotate_left(23);
    for c in bin.data.chunks(64) {
        mix(c.iter().fold(0u64, |a, &b| a << 1 | b as u64));
    }
    mix(line.to_bits() as u64);
    mix(il.to_bits());
    for q in staves.iter().flat_map(|s| s.lines.iter()).flatten() {
        mix(q[0].to_bits());
        mix(q[1].to_bits());
    }
    if let Some(b) = BASE.get(&key) {
        return b;
    }
    let clean = remove_staff_lines(bin, staves, line);
    let ((blab, bcomps), ((dist, peaks), wcomps)) = rayon::join(
        || components(&clean, true),
        || {
            rayon::join(
                || {
                    let dist = distance(&clean);
                    let peaks = dist_peaks(&dist, clean.width as usize, clean.height as usize, il);
                    (dist, peaks)
                },
                || components(bin, false).1,
            )
        },
    );
    let b = std::sync::Arc::new(Base { clean, blab, bcomps, dist, peaks, wcomps });
    BASE.put(key, b.clone());
    b
}

/// Lokale Höchstwerte des Randabstands ab Kopfdicke, in Lesereihenfolge.
fn dist_peaks(dist: &[f32], w: usize, h: usize, il: f64) -> Vec<(usize, usize, f32)> {
    use rayon::prelude::*;
    let r_min = (il * 0.30) as f32;
    let nms = (il * 0.45) as usize;
    if h < 3 || w < 3 {
        return vec![];
    }
    (1..h - 1)
        .into_par_iter()
        .flat_map_iter(|y| {
            let row = &dist[y * w..(y + 1) * w];
            (1..w - 1).filter_map(move |x| {
                let d = row[x];
                // schon der Nachbar ist größer: kein Höchstwert (spart fast alle Fensterprüfungen)
                if d < r_min || row[x - 1] >= d || row[x + 1] > d || dist[(y - 1) * w + x] >= d || dist[(y + 1) * w + x] > d {
                    return None;
                }
                for yy in y.saturating_sub(nms)..(y + nms + 1).min(h) {
                    for xx in x.saturating_sub(nms)..(x + nms + 1).min(w) {
                        let o = dist[yy * w + xx];
                        if o > d || o == d && (yy, xx) < (y, x) {
                            return None;
                        }
                    }
                }
                Some((x, y, d))
            })
        })
        .collect()
}

pub fn detect(bin: &Binary, raw: &Binary, scale: &Scale, staves: &[Staff]) -> PageSymbols {
    detect_with(None, bin, raw, scale, staves, &[])
}

/// Wie [`detect`], mit Graubild für Erkennungs- und Notenmodell.
/// `corr`: Korrekturen des Nutzers („hier ist eine Note / ein ♭ / nichts“), werden zuletzt angewandt.
pub fn detect_with(
    gray: Option<&image::GrayImage>,
    bin: &Binary,
    raw: &Binary,
    scale: &Scale,
    staves: &[Staff],
    corr: &[(crate::page::Region, crate::page::Hint)],
) -> PageSymbols {
    crate::memo::timed("zeichen-gesamt", || {
    use crate::page::Hint;
    let inside = |r: &crate::page::Region, x: f64, y: f64| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h;
    let il = scale.interline as f64;
    let base = base_of(bin, staves, scale.line, il);
    let Base { clean, blab, bcomps, dist, peaks, wcomps } = &*base;
    let mut overlay: Vec<Symbol> = Vec::new();
    // Erkennungsmodell: alle Zeichen jeder Notenzeile auf einmal (sieht den Zusammenhang, z. B. ein
    // von der Linie zerteiltes ♯ oder ein ♭, dessen Strich wie ein Hals aussieht)
    let dets: Vec<crate::detect::Det> = gray.map(|g| crate::detect::detect_page(g, staves)).unwrap_or_default();
    if std::env::var("OMR_DET").is_ok() {
        for d in dets.iter().filter(|d| std::env::var("OMR_DET").as_deref() == Ok("alle") || !(d.is_stem() || matches!(d.class, "head_filled" | "beam" | "barline"))) {
            eprintln!("Modell: {} {:.2} bei {:.0},{:.0} ({:.0}×{:.0}) Zeile {}", d.class, d.prob, d.x, d.y, d.w, d.h, d.staff);
        }
    }
    // Köpfe direkt vom Erkennungsmodell, die Formsuche ergänzt nur (OMR_DETHEADS=0: wie früher)
    let det_heads_mode = !dets.is_empty() && std::env::var("OMR_DETHEADS").as_deref() != Ok("0");

    // Zone jeder Notenzeile (bis zur Mitte zur Nachbarzeile, max. 6 Linienabstände)
    let zones: Vec<(f64, f64)> = (0..staves.len())
        .map(|k| {
            let s = &staves[k];
            let up = if k > 0 { (staves[k - 1].bottom + s.top) / 2.0 } else { s.top - 6.0 * il };
            let down = if k + 1 < staves.len() { (s.bottom + staves[k + 1].top) / 2.0 } else { s.bottom + 6.0 * il };
            (up.max(s.top - 6.0 * il).max(0.0), down.min(s.bottom + 6.0 * il).min(bin.height as f64 - 1.0))
        })
        .collect();
    let staff_of = |x: f64, y: f64| -> Option<usize> {
        (0..staves.len()).find(|&k| {
            y >= zones[k].0 && y <= zones[k].1 && x >= staves[k].left - il && x <= staves[k].right + il
        })
    };
    let steps_of = |k: usize, x: f64, y: f64| -> i32 {
        let bottom = line_y(&staves[k], 4, x);
        let top = line_y(&staves[k], 0, x);
        let half = (bottom - top) / 8.0;
        ((bottom - y) / half).round() as i32
    };

    // ------------------------------------------------------------ 2. Kopfbereich
    let mut headers: Vec<StaffHeader> = staves
        .iter()
        .enumerate()
        .map(|(k, s)| header(&clean, &bcomps, s, il, k, &mut overlay))
        .collect();
    // Schlüssel: sieht das Erkennungsmodell am Zeilenanfang sicher einen anderen, gilt seiner
    // (die Formregel verwechselt auf Fotos Violin- und Bassschlüssel). OMR_DET_CLEF=0 schaltet ab.
    if std::env::var("OMR_DET_CLEF").as_deref() != Ok("0") {
        for (k, s) in staves.iter().enumerate() {
            let first: Vec<&crate::detect::Det> = dets.iter().filter(|d| d.staff == k && matches!(d.class, "clef_g" | "clef_f" | "clef_c") && d.x > s.left - 1.0 * il && d.x < s.left + 4.0 * il).collect();
            let top = first.iter().copied().max_by(|a, b| a.prob.total_cmp(&b.prob));
            // C-Schlüssel (alte Formen) meldet das Modell oft unsicher und in zwei Hälften: zusammenzählen
            let halves: f32 = first.iter().filter(|d| d.class == "clef_c").map(|d| d.prob).sum();
            let best = top.filter(|d| d.prob >= 0.6 || d.class == "clef_c" && (d.prob >= 0.3 || halves >= 0.6));
            if let Some(d) = best {
                let c = clef_of(d, s, &dets, il);
                // mit einem C-Schlüssel verwechselt das Modell die anderen nicht
                headers[k].clef_prob = if d.class == "clef_c" { d.prob.max(0.7) } else { d.prob };
                if c != headers[k].clef {
                    headers[k].clef = c;
                    let shape = c.shape();
                    if let Some(o) = overlay.iter_mut().find(|o| o.kind == "clef" && o.staff == Some(k as i64)) {
                        o.shape = shape.into();
                    }
                }
            }
        }
    }
    // Kein Schlüssel zu erkennen zwischen Violin- und Bassschlüssel (Streichquartett, alter Chorsatz):
    // Einen Violinschlüssel übersieht das Modell kaum, ein altes C-Zeichen schon
    for k in 1..staves.len().saturating_sub(1) {
        let g = dets.iter().any(|d| d.staff == k && d.class == "clef_g" && d.prob >= 0.3 && d.x < staves[k].left + 5.0 * il);
        let sure = |h: &StaffHeader, c: Clef| h.clef.base() == c && h.clef_prob >= 0.6;
        if !g && headers[k].clef_prob == 0.0 && headers[k].clef == Clef::Treble && sure(&headers[k - 1], Clef::Treble) && sure(&headers[k + 1], Clef::Bass) {
            headers[k].clef = Clef::Alto;
        }
    }
    // Schlüsselwechsel mitten in der Zeile (Klaviernoten)
    // Bei Klavier und Gesang sind auch halb verdeckte kleine Schlüssel meist echt; in Streichersätzen (C-Schlüssel am
    // Zeilenanfang) sind unsichere Funde fast immer andere Zeichen
    let change_min = if headers.iter().any(|h| matches!(h.clef.base(), Clef::Alto | Clef::Tenor | Clef::Soprano)) { 0.5 } else { 0.35 };
    for (k, s) in staves.iter().enumerate() {
        let mut cur = headers[k].clef;
        let mut ds: Vec<&crate::detect::Det> = dets
            .iter()
            .filter(|d| d.staff == k && d.class.starts_with("clef_") && d.prob >= change_min && d.w > 1.2 * il && d.x > (s.left + 4.0 * il).max(headers[k].end + 0.5 * il) && d.h > 1.6 * il)
            .collect();
        ds.sort_by(|a, b| a.x.total_cmp(&b.x));
        for d in ds {
            let clef = clef_of(d, s, &dets, il);
            if clef == cur || headers[k].changes.last().is_some_and(|c| d.x - c.x() < il) {
                continue;
            }
            cur = clef;
            let b = (d.x - d.w / 2.0, d.y - d.h / 2.0, d.x + d.w / 2.0, d.y + d.h / 2.0);
            headers[k].changes.push(ClefChange { clef, bbox: b });
            let shape = clef.shape();
            overlay.push(sym("clef", shape, "clefs", b.0, b.1, d.w, d.h, d.prob as f64, k));
        }
    }
    // Tonart aus dem Erkennungsmodell: Folge von ♯ oder ♭ hinter dem Schlüssel, jedes an seiner Stelle
    if std::env::var("OMR_DET_KEY").as_deref() != Ok("0") {
        for (k, st) in staves.iter().enumerate() {
            if let Some((key, end, used)) = det_key(&dets, st, k, headers[k].clef, il) {
                if key.abs() > headers[k].key.abs() || key.signum() != headers[k].key.signum() {
                    headers[k].key = key;
                    headers[k].end = headers[k].end.max(end);
                    for d in used {
                        overlay.push(sym("key-alter", if key > 0 { "SHARP" } else { "FLAT" }, "accidentals", d.x - d.w / 2.0, d.y - d.h / 2.0, d.w, d.h, d.prob as f64, k));
                    }
                }
            }
        }
        // zwei Zeilen mit Violin- und Bassschlüssel direkt untereinander und bis auf die Zahl gleicher
        // Tonart (Klavier, Chorsatz): in einer wurden Vorzeichen übersehen
        for k in 1..staves.len() {
            let pair = headers[k - 1].clef.base() == Clef::Treble && headers[k].clef.base() == Clef::Bass && staves[k].top - staves[k - 1].bottom < 12.0 * il;
            let (a, b) = (headers[k - 1].key, headers[k].key);
            if pair && a != b && a.signum() * b.signum() >= 0 {
                let m = if a.abs() > b.abs() { a } else { b };
                let end = headers[k - 1].end.max(headers[k].end);
                for h in [k - 1, k] {
                    headers[h].key = m;
                    headers[h].end = end;
                }
            }
        }
    }
    // Tonart mit dem Erkennungsmodell vervollständigen: weitere ♭/♯ direkt hinter den
    // erkannten, wenn sie an der Stelle stehen, an der das nächste Tonart-Vorzeichen stehen muss
    if !dets.is_empty() {
        for (k, st) in staves.iter().enumerate() {
            // Senkrechte Striche hinter dem bisherigen Kopfbereich: ♭ hat einen, ♯ zwei. Jeder Kandidat
            // muss an der Höhe des nächsten Tonart-Vorzeichens stehen und vom Erkennungsmodell bestätigt werden.
            let bottom = line_y(st, 4, headers[k].end);
            let half = (bottom - line_y(st, 0, headers[k].end)) / 8.0;
            let (ytop, ybot) = ((st.top - 3.0 * il).max(0.0) as u32, ((st.bottom + 3.0 * il) as u32).min(clean.height - 1));
            let run_at = |x: u32| -> (f64, f64) {
                // längster senkrechter Lauf in der Spalte: (Länge, Mitte)
                let (mut best, mut bc, mut cur, mut st0) = (0u32, 0f64, 0u32, 0u32);
                for y in ytop..=ybot {
                    if clean.get(x, y) {
                        if cur == 0 {
                            st0 = y;
                        }
                        cur += 1;
                        if cur > best {
                            best = cur;
                            bc = st0 as f64 + cur as f64 / 2.0;
                        }
                    } else {
                        cur = 0;
                    }
                }
                (best as f64, bc)
            };
            loop {
                let n = headers[k].key.unsigned_abs() as usize;
                if n >= 7 {
                    break;
                }
                let end = headers[k].end;
                let mut found = None;
                let mut x = (end + 0.1 * il) as u32;
                while (x as f64) < end + 1.6 * il && x + 1 < clean.width {
                    let (len, mid) = run_at(x);
                    if len >= 1.6 * il && len <= 3.4 * il {
                        found = Some((x as f64, mid));
                        break;
                    }
                    x += 1;
                }
                let Some((sx, mid)) = found else { break };
                let mut accepted = false;
                for (kind, list, dx, dy) in [("flat", headers[k].clef.key_places(true), 0.3, 0.7), ("sharp", headers[k].clef.key_places(false), 0.2, 0.0)] {
                    if (kind == "flat" && headers[k].key > 0) || (kind == "sharp" && headers[k].key < 0) {
                        continue;
                    }
                    let y_pitch = bottom - list[n] as f64 * half;
                    if (mid - (y_pitch - dy * il)).abs() > 0.7 * il {
                        continue;
                    }
                    let (px, py) = (sx + dx * il, mid);
                    let Some(r) = dets.iter().filter(|d| d.staff == k && d.class == kind && d.contains(px, py, 0.3 * il)).max_by(|a, b| a.prob.total_cmp(&b.prob)) else { continue };
                    if r.prob >= 0.7 {
                        let sign = if kind == "flat" { -1 } else { 1 };
                        headers[k].key += sign;
                        let wdt = if kind == "flat" { 0.85 } else { 1.0 };
                        headers[k].end = sx + wdt * il;
                        let shape = if sign > 0 { "SHARP" } else { "FLAT" };
                        overlay.push(sym("key-alter", shape, "accidentals", sx - 0.1 * il, mid - 1.3 * il, wdt * il, 2.6 * il, r.prob as f64, k));
                        accepted = true;
                        break;
                    }
                }
                if !accepted {
                    break;
                }
            }
        }
    }
    // Tonart auf der Seite angleichen: Zeilen mit weniger Vorzeichen derselben Richtung als die
    // meisten anderen haben welche übersehen (umgekehrt nie – Transpositionsinstrumente)
    if staves.len() >= 2 {
        let mut cnt: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
        for h in &headers {
            *cnt.entry(h.key).or_default() += 1;
        }
        if let Some((&mode, &n)) = cnt.iter().max_by_key(|(k, n)| (**n, k.abs())) {
            if n >= 2 && n * 3 >= headers.len() && mode != 0 {
                for h in headers.iter_mut() {
                    if h.key.signum() * mode.signum() >= 0 && h.key.abs() < mode.abs() {
                        h.key = mode;
                    }
                }
            }
        }
    }
    // C / ¢ direkt nach Schlüssel und Vorzeichen (zerfällt nach dem Linienentfernen oft in Stücke)
    {
        for (k, st) in staves.iter().enumerate() {
            if let Some((x1, cut, bbox)) = common_time(clean, dist, st, headers[k].end, il) {
                headers[k].end = x1;
                headers[k].time_sig = true;
                headers[k].time_symbol = Some(if cut { "cut" } else { "common" });
                overlay.push(sym("time-symbol", if cut { "CUT_TIME" } else { "COMMON_TIME" }, "time", bbox.0, bbox.1, bbox.2, bbox.3, 0.7, k));
            }
        }
    }

    // ------------------------------------------------------------ 3. Notenköpfe
    let mut heads: Vec<Head> = Vec::new();
    {
        for &(x, y, d) in peaks {
            let (fx, fy) = (x as f64, y as f64);
            let Some(k) = staff_of(fx, fy) else { continue };
            if fx < headers[k].end + 0.3 * il {
                continue;
            }
            // Form prüfen: Breite/Höhe des Schwarz-Laufs durch das Zentrum
            let hr = hrun(&clean, x as u32, y as u32) as f64;
            let vr = vrun(&clean, x as u32, y as u32) as f64;
            if hr < 0.8 * il || hr > 1.9 * il || vr < 0.55 * il || vr > 1.4 * il {
                // Köpfe mit Hals: der senkrechte Lauf kann durch den Hals länger sein → seitlich messen
                let vr2 = vrun(&clean, (x as f64 - 0.25 * il).max(0.0) as u32, y as u32) as f64;
                if !(hr >= 0.8 * il && hr <= 1.9 * il && vr2 >= 0.55 * il && vr2 <= 1.4 * il) {
                    continue;
                }
            }
            let fill = fill_ratio(&clean, fx - 0.4 * il, fy - 0.25 * il, fx + 0.4 * il, fy + 0.25 * il);
            if fill < 0.85 {
                continue;
            }
            let conf = (0.55 + (d as f64 / il - 0.3) * 1.5 + (fill - 0.85)).clamp(0.3, 0.99);
            heads.push(Head { outer_w: 0.0, x: fx, y: fy, filled: true, staff: k, steps: steps_of(k, fx, fy), stem: None, dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, small: false, conf });
        }
    }

    // hohle Köpfe: eingeschlossene Weißflächen im ORIGINALbild (mit Linien). Liegt der Kopf auf
    // einer Linie (oder Hilfslinie), teilt sie das Loch in zwei Hälften → wieder zusammenfügen.
    let mut holes: Vec<(f64, f64, f64, f64)> = wcomps
        .iter()
        .filter(|c| c.x0 > 0 && c.y0 > 0 && c.x1 + 1 < bin.width && c.y1 + 1 < bin.height)
        .filter(|c| (c.w() as f64) >= 0.3 * il && (c.w() as f64) <= 1.2 * il && (c.h() as f64) <= 0.85 * il && c.area >= 6)
        .map(|c| (c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64))
        .collect();
    holes.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut merged: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut used = vec![false; holes.len()];
    let gap = scale.line as f64 + 2.5;
    for a in 0..holes.len() {
        if used[a] {
            continue;
        }
        let mut h = holes[a];
        for b in a + 1..holes.len() {
            let o = holes[b];
            if used[b] || o.1 - h.3 > gap {
                continue;
            }
            let ox = h.2.min(o.2) - h.0.max(o.0);
            if o.1 > h.3 && ox > 0.5 * (h.2 - h.0).min(o.2 - o.0) {
                h = (h.0.min(o.0), h.1, h.2.max(o.2), o.3);
                used[b] = true;
                break;
            }
        }
        merged.push(h);
    }
    for (x0, y0, x1, y1) in merged {
        let (cw, ch) = (x1 - x0 + 1.0, y1 - y0 + 1.0);
        if !(ch >= 0.2 * il && ch <= 0.95 * il && cw >= ch * 1.1) {
            continue;
        }
        let (fx, fy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let Some(k) = staff_of(fx, fy) else { continue };
        if fx < headers[k].end + 0.3 * il {
            continue;
        }
        // schwarzer Ring links und rechts, nicht zu dick (sonst Ziffer/Buchstabe/Be)
        let ring = 0.3 * il;
        let left = fill_ratio(bin, x0 - ring, fy - 0.15 * il, x0 - 1.0, fy + 0.15 * il);
        let right = fill_ratio(bin, x1 + 1.0, fy - 0.15 * il, x1 + ring, fy + 0.15 * il);
        let far_l = fill_ratio(bin, x0 - 0.75 * il, fy - 0.1 * il, x0 - 0.45 * il, fy + 0.1 * il);
        let far_r = fill_ratio(bin, x1 + 0.45 * il, fy - 0.1 * il, x1 + 0.75 * il, fy + 0.1 * il);
        if left < 0.3 || right < 0.3 || (far_l > 0.8 && far_r > 0.8) {
            continue;
        }
        if heads.iter().any(|h| (h.x - fx).abs() < 0.6 * il && (h.y - fy).abs() < 0.4 * il) {
            continue;
        }
        // Loch eines Vorzeichens (Kreuz, Be, Auflöser)?
        let lx = (x0 - 2.0).max(0.0) as usize;
        let ly = fy as usize;
        let lab = blab[ly * clean.width as usize + lx.min(clean.width as usize - 1)];
        if lab != 0 {
            let c = bcomps[lab as usize - 1];
            if (c.h() as f64) > 1.6 * il && (c.h() as f64) < 3.8 * il && (c.w() as f64) < 1.6 * il
                && classify_acc(&clean, c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64, il).is_some()
            {
                continue;
            }
        }
        // Außenbreite: Loch + Ring links/rechts
        let mut ox0 = x0;
        while ox0 > 0.0 && bin.get((ox0 - 1.0) as u32, fy as u32) && x0 - ox0 < 0.6 * il {
            ox0 -= 1.0;
        }
        let mut ox1 = x1;
        while ox1 + 1.0 < bin.width as f64 && bin.get((ox1 + 1.0) as u32, fy as u32) && ox1 - x1 < 0.6 * il {
            ox1 += 1.0;
        }
        heads.push(Head { outer_w: ox1 - ox0 + 1.0, x: fx, y: fy, filled: false, staff: k, steps: steps_of(k, fx, fy), stem: None, dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 0.75 });
    }

    // ------------------------------------------------------------ 4. Senkrechte Striche
    let segs = vertical_segments(&clean, il);

    // hohle Köpfe, deren Loch nicht geschlossen ist (Scans: Loch „läuft“ an den Notenlinien aus):
    // Ellipsen-Ring auf jeder Linien-/Zwischenraum-Höhe suchen, nur mit passendem Hals daneben
    if let Ok(v) = std::env::var("OMR_RING") {
        let (a, b) = v.split_once(',').unwrap();
        let (x0, y0): (f64, f64) = (a.parse().unwrap(), b.parse().unwrap());
        for dy in [-6.0, -3.0, 0.0, 3.0, 6.0] {
            let row: Vec<String> = [-6.0, -3.0, 0.0, 3.0, 6.0].iter().map(|dx| {
                let (r, i) = ring_score(bin, &clean, x0 + dx, y0 + dy, il);
                format!("{r:.2}/{i:.2}")
            }).collect();
            eprintln!("Ring y{:+} {}", dy, row.join(" "));
        }
    }
    let mut found: Vec<(f64, f64, usize, f64)> = Vec::new();
    for (k, st) in staves.iter().enumerate() {
        let x_start = headers[k].end + 0.6 * il;
        let mut x = x_start;
        while x < st.right - 0.5 * il {
            let bottom = line_y(st, 4, x);
            let top = line_y(st, 0, x);
            let half = (bottom - top) / 8.0;
            for sp in -5..=13 {
                let y = bottom - sp as f64 * half;
                let edge = |dx: f64| bin.get((x + dx).max(0.0) as u32, y as u32);
                if !(edge(-0.55 * il) || edge(-0.45 * il)) || !(edge(0.55 * il) || edge(0.45 * il)) {
                    continue;
                }
                let (ring, inner) = ring_score(bin, &clean, x, y, il);
                if ring >= 0.85 && inner < 0.22 {
                    found.push((x, y, k, ring - inner));
                }
            }
            x += 0.12 * il;
        }
    }
    found.sort_by(|a, b| b.3.total_cmp(&a.3));
    let mut kept: Vec<(f64, f64, usize, f64)> = Vec::new();
    for f in found {
        if kept.iter().any(|q| (q.0 - f.0).abs() < 0.9 * il && (q.1 - f.1).abs() < 0.45 * il) {
            continue;
        }
        if heads.iter().any(|h| (h.x - f.0).abs() < 0.8 * il && (h.y - f.1).abs() < 0.45 * il) {
            continue;
        }
        // Hals: rechts davon nach oben oder links davon nach unten
        let stem = segs.iter().any(|sg| {
            let up = sg.x - f.0 > 0.3 * il && sg.x - f.0 < 0.85 * il && (sg.y1 - f.1).abs() < 0.8 * il;
            let down = f.0 - sg.x > 0.3 * il && f.0 - sg.x < 0.85 * il && (sg.y0 - f.1).abs() < 0.8 * il;
            (up || down) && sg.y1 - sg.y0 >= 2.4 * il
        });
        if stem {
            kept.push(f);
        }
    }
    for (fx, fy, k, _) in kept {
        // schmale Außenbreite: ohne Hals fällt der Kopf später wieder weg (keine ganze Note)
        heads.push(Head { outer_w: 1.0 * il, x: fx, y: fy, filled: false, staff: k, steps: steps_of(k, fx, fy), stem: None, dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 0.6 });
    }
    // Köpfe vom Erkennungsmodell: Lage auf Linie/Zwischenraum einrasten, Kopfart vom Modell
    if det_heads_mode {
        // übliche Fläche eines gefüllten Kopfs auf dieser Seite (in Linienabständen²)
        let mut areas: Vec<f64> = dets.iter().filter(|d| d.class == "head_filled" && d.prob >= 0.6).map(|d| d.w * d.h / staff_il(staves, d.staff, d.x).powi(2)).collect();
        areas.sort_by(f64::total_cmp);
        let head_area = if areas.len() >= 12 { areas[areas.len() / 2] } else { 1.3 };
        let mut dh: Vec<Head> = Vec::new();
        // Vorschlagsnoten sieht das Modell weniger sicher: kleine Köpfe schon ab 0,35
        let is_small = |d: &crate::detect::Det| d.class == "head_filled" && d.w * d.h < 0.72 * head_area * staff_il(staves, d.staff, d.x).powi(2);
        for d in dets.iter().filter(|d| d.class.starts_with("head_") && (d.prob >= 0.5 || d.prob >= 0.35 && is_small(d))) {
            let Some(k) = staff_of(d.x, d.y) else { continue };
            if d.x < headers[k].end + 0.2 * il {
                continue;
            }
            let sp = steps_of(k, d.x, d.y);
            let bottom = line_y(&staves[k], 4, d.x);
            let fy = bottom - sp as f64 * (bottom - line_y(&staves[k], 0, d.x)) / 8.0;
            // gefüllt: Modell, bei Unsicherheit die Schwärzung innen
            let filled = if d.prob >= 0.7 || is_small(d) {
                d.class == "head_filled"
            } else {
                [-0.12, 0.0, 0.12].iter().map(|dx| ring_score(bin, &clean, d.x + dx * il, fy, il).1).fold(1.0, f64::min) > 0.55
            };
            if dh.iter().any(|u| u.staff == k && u.steps == sp && (u.x - d.x).abs() < 0.8 * il) {
                continue;
            }
            // waagrechte Lage von der Formsuche, wenn sie den Kopf auch hat (genauer am Hals; der
            // Kasten des Modells ist bei verschwommenen Fotos oft zu breit)
            let form = heads.iter().filter(|h| h.staff == k && (h.x - d.x).abs() < 0.8 * il && (h.y - d.y).abs() < 0.6 * il).min_by(|a, b| (a.x - d.x).abs().total_cmp(&(b.x - d.x).abs()));
            let (hx, ow) = form.map_or((d.x, 1.3 * il), |h| (h.x, h.outer_w.max(1.1 * il)));
            dh.push(Head {
                outer_w: ow,
                x: hx,
                y: fy,
                filled,
                staff: k,
                steps: sp,
                stem: None,
                dot: false,
                acc: None,
                acc_alt: None,
                breve: d.class == "head_breve",
                dot_maybe: false,
                forced: None,
                forced_dot: None,
                small: is_small(d),
                conf: (0.6 + 0.4 * d.prob as f64).min(0.95),
            });
        }
        // Köpfe der Formsuche, die das Modell nicht hat, bleiben (das Modell übersieht selten einen)
        if std::env::var("OMR_DETHEADS_ONLY").is_err() {
            for h in std::mem::take(&mut heads) {
                if !dh.iter().any(|u| u.staff == h.staff && (u.x - h.x).abs() < 0.8 * il && (u.y - h.y).abs() < 0.6 * il) {
                    dh.push(h);
                }
            }
        }
        // Gruppe von Vorschlagsnoten: ein Kopf dicht zwischen zwei kleinen, den nur die Formsuche hat,
        // gehört dazu
        for i in 0..dh.len() {
            let h = &dh[i];
            if h.small || !h.filled || h.conf >= 1.0 {
                continue;
            }
            let sil = staff_il(staves, h.staff, h.x);
            let sure = dets.iter().any(|d| d.class == "head_filled" && d.prob >= 0.35 && !is_small(d) && (d.x - h.x).abs() < 0.6 * sil && (d.y - h.y).abs() < 0.6 * sil);
            let side = |s: f64| dh.iter().any(|o| o.small && o.staff == h.staff && (o.x - h.x) * s > 0.5 * sil && (o.x - h.x) * s < 2.0 * sil);
            if !sure && side(1.0) && side(-1.0) {
                dh[i].small = true;
            }
        }
        heads = dh;
    }
    // Köpfe zwischen zwei Zeilen: zu welcher gehören sie? Zu der, von der aus die Hilfslinien
    // lückenlos bis zum Kopf führen
    for h in heads.iter_mut().filter(|h| h.steps < -2 || h.steps > 10) {
        let other = if h.steps < 0 { h.staff + 1 } else { h.staff.wrapping_sub(1) };
        if other >= staves.len() {
            continue;
        }
        let s = steps_of(other, h.x, h.y);
        if (-1..=9).contains(&s) || s.signum() == h.steps.signum() && s.abs() > 24 {
            continue;
        }
        let (a, b) = (ledger_share(bin, &staves[h.staff], h.x, h.steps, il), ledger_share(bin, &staves[other], h.x, s, il));
        if b > a + 0.3 {
            h.staff = other;
            h.steps = s;
        }
    }
    // Terz im Akkord: Zwei Köpfe berühren sich, das Modell meldet manchmal nur einen. Liegt genau eine
    // Terz darüber oder darunter eine ebenso große, seitlich begrenzte schwarze Fläche, ist dort ein Kopf
    if det_heads_mode && std::env::var("OMR_TERZ").as_deref() != Ok("0") {
        let min: f64 = std::env::var("OMR_TERZ").ok().and_then(|v| v.parse().ok()).unwrap_or(0.93);
        let mut add: Vec<Head> = Vec::new();
        for h in heads.iter().filter(|h| h.filled && !h.small && h.conf < 1.0 && h.conf >= 0.8 && h.forced.is_none()) {
            let sil = staff_il(staves, h.staff, h.x);
            for dir in [-1.0, 1.0] {
                let y = h.y + dir * sil;
                let taken = |o: &Head| (o.x - h.x).abs() < 1.5 * sil && (o.y - y).abs() < 0.7 * sil;
                if heads.iter().any(taken) || add.iter().any(taken) || dets.iter().any(|d| matches!(d.class, "beam") && d.prob >= 0.3 && d.contains(h.x, y, 0.2 * sil)) {
                    continue;
                }
                let sign = dets.iter().any(|d| d.is_accidental() && d.prob >= 0.4 && h.x - d.x > 0.8 * sil && h.x - d.x < 2.8 * sil && (if d.class == "flat" { d.y + 0.22 * d.h } else { d.y } - y).abs() < 0.3 * sil);
                if std::env::var("OMR_CHORDS").is_ok() {
                    eprintln!("Terz? x {:.0} y {y:.0} {:.2} {sign}", h.x, head_blob(bin, h.x, y, sil));
                }
                if head_blob(bin, h.x, y, sil) >= if sign { min - 0.1 } else { min } {
                    if std::env::var("OMR_CHORDS").is_ok() {
                        eprintln!("Terz ergänzt: Zeile {} x {:.0} y {y:.0} Zeichen {sign}", h.staff, h.x);
                    }
                    let mut n = h.clone();
                    n.y = y;
                    n.steps = h.steps - (dir * 2.0) as i32;
                    n.conf = 0.8;
                    n.stem = None;
                    n.acc = None;
                    add.push(n);
                }
            }
        }
        heads.extend(add);
    }
    // Weit außerhalb der Zeile ohne eine einzige Hilfslinie: Kopf einer nicht erkannten oder
    // angeschnittenen Zeile daneben, Text, Fleck
    let ls: f64 = std::env::var("OMR_FERN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.2);
    heads.retain(|h| h.conf >= 1.0 || h.forced.is_some() || (-4..=12).contains(&h.steps) || ledger_share(bin, &staves[h.staff], h.x, h.steps, il) >= ls);
    // derselbe Kopf doppelt (aus zwei Quellen): einer reicht
    {
        let mut out: Vec<Head> = Vec::new();
        for h in std::mem::take(&mut heads) {
            if !out.iter().any(|u| u.staff == h.staff && u.steps == h.steps && (u.x - h.x).abs() < 0.8 * il) {
                out.push(h);
            }
        }
        heads = out;
    }
    if let Ok(rg) = std::env::var("OMR_SEGS") {
        let (a, b) = rg.split_once('-').unwrap_or(("0", "0"));
        let (a, b): (f64, f64) = (a.parse().unwrap_or(0.0), b.parse().unwrap_or(0.0));
        for sg in segs.iter().filter(|g| g.x >= a && g.x <= b) {
            eprintln!("Strich x {:.1} y {:.0}-{:.0} breit {:.1}", sg.x, sg.y0, sg.y1, sg.width);
        }
        for (k, st) in staves.iter().enumerate() {
            eprintln!("Zeile {k}: oben {:.0} unten {:.0}", line_y(st, 0, a), line_y(st, 4, a));
        }
    }
    // Korrekturen: Köpfe löschen / hinzufügen (vor den Hälsen, damit sie angehängt werden)
    for (r, h) in corr {
        match h {
            Hint::Erase => heads.retain(|hd| !inside(r, hd.x, hd.y)),
            Hint::PitchUp | Hint::PitchDown => {
                let d = if *h == Hint::PitchUp { 1 } else { -1 };
                for hd in heads.iter_mut().filter(|hd| inside(r, hd.x, hd.y)) {
                    let k = hd.staff;
                    let bottom = line_y(&staves[k], 4, hd.x);
                    let half = (bottom - line_y(&staves[k], 0, hd.x)) / 8.0;
                    hd.steps += d;
                    hd.y = bottom - hd.steps as f64 * half;
                }
            }
            h if h.note_value().is_some() => {
                let v = h.note_value().unwrap();
                let inner: Vec<usize> = (0..heads.len()).filter(|&i| inside(r, heads[i].x, heads[i].y)).collect();
                if inner.is_empty() {
                    // keine Note im Bereich: eine setzen (auf Linie/Zwischenraum eingerastet)
                    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    if let Some(k) = staff_of(cx, cy) {
                        let sp = steps_of(k, cx, cy);
                        let bottom = line_y(&staves[k], 4, cx);
                        let half = (bottom - line_y(&staves[k], 0, cx)) / 8.0;
                        let fy = bottom - sp as f64 * half;
                        heads.push(Head { outer_w: 1.3 * il, x: cx, y: fy, filled: v < 2.0, staff: k, steps: sp, stem: None, dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: Some(v), forced_dot: None, small: false, conf: 1.0 });
                    }
                } else {
                    for i in inner {
                        heads[i].forced = Some(v);
                        heads[i].filled = v < 2.0;
                        heads[i].breve = false;
                    }
                }
            }
            Hint::Head | Hint::Hollow | Hint::Breve => {
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                if let Some(k) = staff_of(cx, cy) {
                    // auf Linie/Zwischenraum einrasten
                    let sp = steps_of(k, cx, cy);
                    let bottom = line_y(&staves[k], 4, cx);
                    let half = (bottom - line_y(&staves[k], 0, cx)) / 8.0;
                    let fy = bottom - sp as f64 * half;
                    heads.retain(|hd| !((hd.x - cx).abs() < 0.6 * il && (hd.y - fy).abs() < 0.4 * il));
                    heads.push(Head { outer_w: 1.3 * il, x: cx, y: fy, filled: *h == Hint::Head, staff: k, steps: sp, stem: None, dot: false, acc: None, acc_alt: None, breve: *h == Hint::Breve, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 1.0 });
                }
            }
            _ => {}
        }
    }
    let mut stems: Vec<Stem> = Vec::new();
    let mut barlines: Vec<Barline> = Vec::new();
    let mut loose: Vec<Seg> = Vec::new();
    // Zerfaserte Taktstriche: Stücke, die zusammen von der obersten bis zur untersten Linie eines
    // Systems reichen. Welche Zeilen zusammengehören, zeigt ein durchgehender Strich.
    let mut broken = broken_bars(bin, &segs, staves, il);
    // bei nur zwei Zeilen könnte es auch ein langer Hals sein: kein Kopf darf anliegen
    broken.retain(|&(x, a, z, tilt)| {
        let (t, b) = (line_y(&staves[a], 0, x), line_y(&staves[z], 4, x));
        let near = heads.iter().filter(|h| h.y > t - il && h.y < b + il && (h.x - (x + tilt * ((h.y - t) / (b - t) - 0.5))).abs() < 0.95 * il).count();
        near < z - a
    });
    for &(x, a, z, _) in &broken {
        if x > (a..=z).map(|k| headers[k].end).fold(f64::MAX, f64::min) + 0.5 * il {
            barlines.push(Barline { x, first: a, last: z, y0: line_y(&staves[a], 0, x), y1: line_y(&staves[z], 4, x), thick: false, width: 0.15 * il });
        }
    }
    for sg in segs {
        let mid = (sg.y0 + sg.y1) / 2.0;
        if broken.iter().any(|&(x, a, z, tilt)| {
            let (t, b) = (line_y(&staves[a], 0, x), line_y(&staves[z], 4, x));
            sg.y0 > t - 0.8 * il && sg.y1 < b + 0.8 * il && (x + tilt * ((mid - t) / (b - t) - 0.5) - sg.x).abs() < 0.25 * il
        }) {
            continue;
        }
        if std::env::var("OMR_SEG").is_ok() && sg.y1 - sg.y0 > 3.9 * il {
            let f = |l: usize, y: f64| staves.iter().map(|s| (line_y(s, l, sg.x) - y) / il).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(9.0);
            eprintln!("Strich x {:.0} y {:.0}-{:.0} Breite {:.2} oben {:.2} unten {:.2} IL, Kopfbereich {:?}", sg.x, sg.y0, sg.y1, sg.width / il, f(0, sg.y0), f(4, sg.y1), headers.iter().map(|h| h.end.round()).collect::<Vec<_>>());
        }
        // langer Strich über die ganze Lücke zwischen zwei Zeilen: Taktstrich, auch wenn ein Ende
        // ausgefranst ist oder etwas übersteht (Hälse sind nie so lang)
        if sg.y1 - sg.y0 >= 7.0 * il && sg.width <= 0.9 * il {
            // alle Lücken, die der Strich ganz überbrückt (auch über mehr als zwei Zeilen)
            let gaps: Vec<usize> = (1..staves.len())
                .filter(|&b| {
                    let (u, l) = (&staves[b - 1], &staves[b]);
                    let (ub, lt) = (line_y(u, 4, sg.x), line_y(l, 0, sg.x));
                    ub < lt && sg.x > u.left.max(l.left) && sg.x < u.right.min(l.right) + il && sg.y0 <= ub + 0.4 * il && sg.y1 >= lt - 0.4 * il
                })
                .collect();
            let hit = gaps.first().zip(gaps.last()).map(|(&a, &z)| (a - 1, z)).filter(|&(a, z)| {
                let (ut, ub) = (line_y(&staves[a], 0, sg.x), line_y(&staves[a], 4, sg.x));
                let (lt, lb) = (line_y(&staves[z], 0, sg.x), line_y(&staves[z], 4, sg.x));
                let ends = (sg.y0 - ut).abs() < 0.6 * il || (sg.y1 - lb).abs() < 0.6 * il || (sg.y0 < ub - 1.5 * il && sg.y1 > lt + 1.5 * il);
                gaps.len() == z - a && sg.y0 >= ut - 1.2 * il && sg.y1 <= lb + 1.2 * il && ends && sg.x > (a..=z).map(|k| headers[k].end).fold(f64::MAX, f64::min) + 0.5 * il
            });
            if let Some((a, z)) = hit {
                let (y0, y1) = (line_y(&staves[a], 0, sg.x), line_y(&staves[z], 4, sg.x));
                if !barlines.iter().any(|q| (q.x - sg.x).abs() < 0.3 * il && q.first <= a && q.last >= z) {
                    barlines.push(Barline { x: sg.x, first: a, last: z, y0, y1, thick: sg.width > 0.3 * il, width: sg.width });
                }
                continue;
            }
        }
        // gehört der Strich zu Köpfen (Hals)?
        let attached: Vec<usize> = heads
            .iter()
            .enumerate()
            .filter(|(_, h)| {
                (h.x - sg.x).abs() <= 0.95 * il && (h.x - sg.x).abs() >= 0.2 * il && h.y >= sg.y0 - 0.6 * il && h.y <= sg.y1 + 0.6 * il
            })
            .map(|(i, _)| i)
            .collect();
        // Köpfe nur an einem Ende (sonst eher Taktstrich durch Akkord)
        let at_end: Vec<usize> = attached
            .iter()
            .copied()
            .filter(|&i| (heads[i].y - sg.y1).abs() < 0.9 * il || (heads[i].y - sg.y0).abs() < 0.9 * il)
            .collect();
        let len = sg.y1 - sg.y0;
        // Strich genau von oberster bis unterster Linie (einer oder mehrerer Zeilen) = wahrscheinlich
        // Taktstrich, auch wenn eine Note daneben steht: dann nur als Hals, wenn der Kopf wirklich anliegt
        let bar_like = staves.iter().any(|s| (line_y(s, 0, sg.x) - sg.y0).abs() < 0.3 * il && sg.x > s.left && sg.x < s.right)
            && staves.iter().any(|s| (line_y(s, 4, sg.x) - sg.y1).abs() < 0.3 * il && sg.x > s.left && sg.x < s.right);
        let at_end: Vec<usize> = if bar_like {
            at_end
                .into_iter()
                .filter(|&i| {
                    let dx = (heads[i].x - sg.x).abs();
                    let dy = (heads[i].y - sg.y1).abs().min((heads[i].y - sg.y0).abs());
                    dx <= 0.75 * il && dy < 0.45 * il
                })
                .collect()
        } else {
            at_end
        };
        // Stück eines Mensurstrichs: liegt ganz im Zwischenraum zweier Zeilen und setzt genau an der
        // untersten Linie oben bzw. der obersten Linie unten an → kein Hals
        let mensur = staves.windows(2).any(|w| {
            let (b, t) = (line_y(&w[0], 4, sg.x), line_y(&w[1], 0, sg.x));
            sg.y0 >= b - 0.3 * il && sg.y1 <= t + 0.3 * il && ((sg.y0 - b).abs() < 0.4 * il || (sg.y1 - t).abs() < 0.4 * il)
        });
        if mensur {
            let strict = at_end.iter().any(|&i| {
                let dx = (heads[i].x - sg.x).abs();
                let dy = (heads[i].y - sg.y1).abs().min((heads[i].y - sg.y0).abs());
                dx <= 0.75 * il && dy < 0.45 * il
            });
            if !strict {
                loose.push(sg);
                continue;
            }
        }
        if !at_end.is_empty() && len >= 2.4 * il {
            let lowest = at_end.iter().map(|&i| heads[i].y).fold(f64::MIN, f64::max);
            let up = (lowest - sg.y1).abs() < (heads[at_end[0]].y - sg.y0).abs().min((lowest - sg.y0).abs()) + 0.01;
            // Alle Köpfe am Hals (Akkord) – auch die zwischen den Enden
            let idx = stems.len();
            for &i in &attached {
                if heads[i].stem.is_none() {
                    heads[i].stem = Some(idx);
                }
            }
            stems.push(Stem { x: sg.x, y0: sg.y0, y1: sg.y1, up, heads: attached, flags: 0, beamed: false });
            continue;
        }
        // Taktstrich: oben an einer obersten Linie, unten an einer untersten Linie
        let first = staves.iter().position(|s| (line_y(s, 0, sg.x) - sg.y0).abs() < 0.6 * il && sg.x > s.left - il && sg.x < s.right + il);
        let last = staves.iter().rposition(|s| (line_y(s, 4, sg.x) - sg.y1).abs() < 0.6 * il && sg.x > s.left - il && sg.x < s.right + il);
        if let (Some(a), Some(b)) = (first, last) {
            // normaler Taktstrich hinter dem Kopfbereich – oder Anfangsstrich eines Systems aus mehreren Zeilen
            let regular = b >= a && sg.x > headers[a].end + 0.5 * il;
            let system_start = b > a && sg.x <= staves[a].left + 0.6 * il;
            if sg.width <= 0.9 * il && (regular || system_start) {
                barlines.push(Barline { x: sg.x, first: a, last: b, y0: sg.y0, y1: sg.y1, thick: sg.width > 0.3 * il, width: sg.width });
                continue;
            }
        }
        // Hals ohne erkannten Kopf: Kopf am Ende per Ellipsen-Ring suchen (hohle Köpfe in Scans,
        // deren Loch durch Notenlinien „ausläuft“)
        // Sieht das Erkennungsmodell den Hals sicher, aber keinen Kopf daran (zwei Köpfe verschiedener
        // Stimmen berühren sich), wird ebenso gesucht – dann aber nur nach einem gefüllten.
        let seen_stem = det_heads_mode && dets.iter().any(|d| d.is_stem() && d.prob >= 0.5 && (d.x - sg.x).abs() < 0.3 * il && (d.y + d.h / 2.0).min(sg.y1) - (d.y - d.h / 2.0).max(sg.y0) > 0.6 * len);
        if (!det_heads_mode || seen_stem) && !bar_like && len >= 2.5 * il && len <= 6.0 * il {
            let mut best: Option<(f64, f64, bool, bool, f64)> = None;
            for up in [true, false] {
                if let Some((cx, cy, filled, score)) = head_at_stem_end(bin, &clean, sg.x, if up { sg.y1 } else { sg.y0 }, up, il) {
                    if best.is_none_or(|b| score > b.4) {
                        best = Some((cx, cy, filled, up, score));
                    }
                }
            }
            // das Erkennungsmodell muss dort auch einen Kopf sehen (sonst sind es oft Balkenenden)
            let best = best.filter(|b| dets.is_empty() || std::env::var("OMR_STEMEND_DET").is_err() || dets.iter().any(|d| d.class.starts_with("head_") && d.prob >= 0.3 && (d.x - b.0).abs() < 0.7 * il && (d.y - b.1).abs() < 0.6 * il));
            if let Some((cx, cy, filled, up, _)) = best.filter(|b| !det_heads_mode || b.2) {
                if let Some(k) = staff_of(cx, cy) {
                    if cx > headers[k].end + 0.3 * il && !heads.iter().any(|h| (h.x - cx).abs() < 0.6 * il && (h.y - cy).abs() < 0.4 * il) {
                        let idx = stems.len();
                        heads.push(Head { outer_w: 1.2 * il, x: cx, y: cy, filled, staff: k, steps: steps_of(k, cx, cy), stem: Some(idx), dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 0.6 });
                        stems.push(Stem { x: sg.x, y0: sg.y0, y1: sg.y1, up, heads: vec![heads.len() - 1], flags: 0, beamed: false });
                        continue;
                    }
                }
            }
        }
        loose.push(sg);
    }
    // Hals, den nur das Erkennungsmodell sieht (stößt an ein Zeichen), ohne Kopf: dort ebenso suchen
    for d in dets.iter().filter(|d| det_heads_mode && d.is_stem() && d.prob >= 0.5 && d.h >= 2.2 * il && d.h <= 6.0 * il) {
        let (y0, y1) = (d.y - d.h / 2.0, d.y + d.h / 2.0);
        if stems.iter().any(|s| (s.x - d.x).abs() < 0.35 * il && s.y1.min(y1) - s.y0.max(y0) > 0.3 * d.h)
            || heads.iter().any(|h| (h.x - d.x).abs() < 0.95 * il && ((h.y - y0).abs() < 0.6 * il || (h.y - y1).abs() < 0.6 * il))
            || barlines.iter().any(|b| (b.x - d.x).abs() < 0.5 * il && b.y0 < y1 && b.y1 > y0)
        {
            continue;
        }
        let best = [true, false].into_iter().filter_map(|up| head_at_stem_end(bin, &clean, d.x, if up { y1 } else { y0 }, up, il).map(|h| (h, up))).filter(|(h, _)| h.2).max_by(|a, b| a.0 .3.total_cmp(&b.0 .3));
        if let Some(((cx, cy, filled, _), up)) = best {
            if let Some(k) = staff_of(cx, cy).filter(|&k| cx > headers[k].end + 0.3 * il) {
                if !heads.iter().any(|h| (h.x - cx).abs() < 0.6 * il && (h.y - cy).abs() < 0.4 * il) {
                    heads.push(Head { outer_w: 1.2 * il, x: cx, y: cy, filled, staff: k, steps: steps_of(k, cx, cy), stem: Some(stems.len()), dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 0.6 });
                    stems.push(Stem { x: d.x, y0, y1, up, heads: vec![heads.len() - 1], flags: 0, beamed: false });
                }
            }
        }
    }
    // Akkorde: weitere (v. a. hohle) Köpfe am Hals übereinander suchen
    for si in 0..if det_heads_mode { 0 } else { stems.len() } {
        let st = stems[si].clone();
        let Some(&h0) = st.heads.first() else { continue };
        let k = heads[h0].staff;
        let filled = heads[h0].filled;

        let half = il / 2.0;
        let end = if st.up { st.y1 } else { st.y0 };
        // vom Kopfende zur Mitte hin, höchstens bis 2,5 LA vor das andere Ende
        let n = (((st.y1 - st.y0) - 2.5 * il) / half).floor().max(0.0) as i32 + 2;
        for j in -1..n {
            let cy = end
                + if st.up { -(j as f64) * half } else { j as f64 * half };
            if heads.iter().any(|h| h.staff == k && (h.y - cy).abs() < 0.4 * il && (h.x - st.x).abs() < 1.2 * il) {
                continue;
            }
            let cx = st.x + if st.up { -0.55 * il } else { 0.55 * il };
            if let Some((hx, hy, f, _)) = head_near(bin, &clean, cx, cy, il, 2.0) {
                // mit Erkennungsmodell: nur, wenn es dort auch einen Kopf sieht (OMR_CHORD_FREE=1: immer)
                let det_ok = dets.is_empty()
                    || std::env::var("OMR_CHORD_FREE").is_ok()
                    || dets.iter().any(|d| d.class.starts_with("head_") && d.prob >= 0.3 && (d.x - hx).abs() < 0.7 * il && (d.y - hy).abs() < 0.6 * il);
                if det_ok && f == filled && !heads.iter().any(|h| (h.x - hx).abs() < 0.6 * il && (h.y - hy).abs() < 0.4 * il) {
                    heads.push(Head { outer_w: 1.2 * il, x: hx, y: hy, filled: f, staff: k, steps: steps_of(k, hx, hy), stem: Some(si), dot: false, acc: None, acc_alt: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 0.55 });
                    stems[si].heads.push(heads.len() - 1);
                }
            }
        }
    }
    if std::env::var("OMR_LOOSE").is_ok() {
        for g in &loose {
            eprintln!("lose x {:.0} y {:.0}-{:.0}", g.x, g.y0, g.y1);
        }
    }
    // Mensurstriche: Taktstriche nur ZWISCHEN zwei Notenzeilen (alte Ausgaben, Chorsätze), oft vom
    // Liedtext unterbrochen → übereinander liegende Stücke im Zwischenraum zusammenfassen
    for a in 0..staves.len().saturating_sub(1) {
        let (s0, s1) = (&staves[a], &staves[a + 1]);
        let gap_top = s0.bottom;
        let gap_bot = s1.top;
        if gap_bot - gap_top > 14.0 * il || gap_bot <= gap_top {
            continue;
        }
        let mut cand: Vec<&Seg> = loose
            .iter()
            .filter(|g| g.y0 >= gap_top - 0.6 * il && g.y1 <= gap_bot + 0.6 * il && g.x > s0.left.max(s1.left) && g.x < s0.right.min(s1.right))
            .collect();
        cand.sort_by(|p, q| p.x.total_cmp(&q.x));
        let mut i = 0;
        while i < cand.len() {
            let mut j = i;
            while j + 1 < cand.len() && cand[j + 1].x - cand[i].x <= 0.35 * il {
                j += 1;
            }
            let grp = &cand[i..=j];
            i = j + 1;
            let top = grp.iter().map(|g| g.y0).fold(f64::MAX, f64::min);
            let bot = grp.iter().map(|g| g.y1).fold(f64::MIN, f64::max);
            let x = grp.iter().map(|g| g.x).sum::<f64>() / grp.len() as f64;
            let covered: f64 = grp.iter().map(|g| g.y1 - g.y0).sum();
            let ty = line_y(s0, 4, x);
            let by = line_y(s1, 0, x);
            if (top - ty).abs() > 0.6 * il || (bot - by).abs() > 0.6 * il || covered < 0.45 * (by - ty) {
                continue;
            }
            if x <= headers[a].end.max(headers[a + 1].end) + 0.5 * il {
                continue;
            }
            let width = grp.iter().map(|g| g.width).fold(0.0, f64::max);
            barlines.push(Barline { x, first: a, last: a + 1, y0: ty, y1: by, thick: width > 0.3 * il, width });
        }
    }
    // Taktstriche, die nur das Erkennungsmodell sieht (ausgefranst, mit Hals oder Text verbunden):
    // in zwei verbundenen Zeilen an derselben Stelle, in einzelnen Zeilen nur sehr sichere
    {
        let seen = |k: usize, min: f32| dets.iter().filter(move |d| d.class == "barline" && d.staff == k && d.prob >= min && d.h >= 3.2 * il && d.h <= 14.0 * il);
        let mut add: Vec<Barline> = Vec::new();
        for k in 0..staves.len() {
            let single = !barlines.iter().any(|b| b.last > b.first && b.first <= k && b.last >= k);
            for d in seen(k, 0.4) {
                let pair = k + 1 < staves.len() && seen(k + 1, 0.4).any(|e| (e.x - d.x).abs() < 0.5 * il && e.prob + d.prob >= 1.0) && (barlines.iter().any(|b| b.first <= k && b.last > k)
                        // oder der Strich läuft sichtbar unter der Zeile weiter und kommt oben in der nächsten an
                        || d.y + d.h / 2.0 > line_y(&staves[k], 4, d.x) + 3.0 * il
                            && seen(k + 1, 0.4).any(|e| (e.x - d.x).abs() < 0.5 * il && e.y + e.h / 2.0 > line_y(&staves[k + 1], 4, e.x) - 1.0 * il));
                if !pair && !(single && d.prob >= 0.75) {
                    continue;
                }
                if std::env::var("OMR_BARS").is_ok() {
                    eprintln!("Taktstrich vom Modell: Zeile {k} x {:.0} p {:.2} Paar {pair}, vorhanden {:?}", d.x, d.prob, barlines.iter().filter(|b| (b.x - d.x).abs() < 1.5 * il).map(|b| (b.first, b.last, b.x)).collect::<Vec<_>>());
                }
                let last = if pair { k + 1 } else { k };
                // in beiden Zeilen sicher gesehen: ein Kopf darf dicht daneben stehen
                let near = if pair { 0.45 } else { 0.9 };
                // (ein Teilstück in nur einer der beiden Zeilen zählt nicht als vorhandener Taktstrich)
                let free = |b: &Barline| (b.x - d.x).abs() > 1.5 * il || b.last < k || b.first > last || pair && b.first == b.last && (b.x - d.x).abs() < 0.6 * il;
                let (y0, y1) = (line_y(&staves[k], 0, d.x), line_y(&staves[last], 4, d.x));
                if d.x > headers[k].end + 1.0 * il
                    && d.x < staves[k].right + 0.5 * il
                    && barlines.iter().chain(add.iter()).all(free)
                    && !heads.iter().any(|h| (h.x - d.x).abs() < near * il && h.y > y0 - il && h.y < y1 + il)
                {
                    add.push(Barline { x: d.x, first: k, last, y0, y1, thick: false, width: 0.15 * il });
                }
            }
        }
        barlines.extend(add);
    }
    // Dick nur im Vergleich zu den übrigen Taktstrichen der Seite: kräftiger Druck oder Scans machen
    // alle Striche breiter, ein Schlussstrich ist aber deutlich (≥ 1,8×) breiter als ein normaler.
    if barlines.len() >= 3 {
        let mut ws: Vec<f64> = barlines.iter().map(|b| b.width).collect();
        ws.sort_by(|a, b| a.total_cmp(b));
        let normal = ws[ws.len() / 3];
        for b in barlines.iter_mut() {
            b.thick = b.width > 0.3 * il && b.width > 1.8 * normal;
        }
    }
    // Köpfe ohne Hals, die gefüllt sind und keinen Hals haben, sind meist Fehlalarme (Balkenecken etc.)
    // – außer bei sehr hoher Konfidenz behalten wir nur hohle (ganze Noten).
    let mut keep = vec![true; heads.len()];
    for (i, h) in heads.iter().enumerate() {
        if h.filled && h.stem.is_none() && h.conf < if h.small { 0.8 } else { 0.9 } {
            keep[i] = false;
        }
        // ganze Note ohne Hals: breit (≥ 1,3 Linienabstände) – sonst eher Buchstabe/Ziffer
        if !h.filled && h.stem.is_none() && h.outer_w < 1.1 * il {
            keep[i] = false;
        }
        // vom Nutzer gelöscht
        // (die letzte Korrektur an dieser Stelle zählt: „löschen“, dann „Note“ → Note bleibt)
        let last = corr.iter().rev().find(|(r, hn)| matches!(hn, Hint::Erase | Hint::Head | Hint::Hollow) && inside(r, h.x, h.y));
        if matches!(last, Some((_, Hint::Erase))) {
            keep[i] = false;
        }
        // hohler „Kopf“ am Hals einer gefüllten Note: Lücke zwischen zwei Fähnchen/Balken – außer das
        // Erkennungsmodell sieht ihn sicher und der „gefüllte“ ist innen hell (Akkord aus halben Noten,
        // s. u.)
        if !h.filled {
            if let Some(si) = h.stem {
                if stems[si].heads.iter().any(|&j| heads[j].filled) && !(h.conf >= 0.85 && hollow_chord(bin, &clean, &heads, &stems[si], il)) {
                    keep[i] = false;
                }
            }
        }
    }
    // Akkord mit hohlen und „gefüllten“ Köpfen, die innen hell sind: alle hohl
    for si in 0..stems.len() {
        let hs = stems[si].heads.clone();
        if hs.iter().any(|&j| !heads[j].filled && keep[j] && heads[j].conf >= 0.85) && hollow_chord(bin, &clean, &heads, &stems[si], il) {
            for j in hs {
                if heads[j].conf < 1.0 && heads[j].forced.is_none() {
                    heads[j].filled = false;
                }
            }
        }
    }
    let heads = reindex(heads, &keep, &mut stems);
    let mut heads = heads;

    // ------------------------------------------------------------ 5. Balken/Fähnchen, Punkte, Vorzeichen
    for st in stems.iter_mut() {
        let (tip, dir) = if st.up { (st.y0, 1.0) } else { (st.y1, -1.0) };
        let mut best = 0u8;
        let mut beam = false;
        for (side, off) in [(-1.0, 0.55), (1.0, 0.55)] {
            let cx = st.x + side * off * il;
            if cx < 0.0 || cx >= clean.width as f64 {
                continue;
            }
            // vom Halsende Richtung Kopf: getrennte Schwarzläufe zählen; Lücken < 0,25 LA
            // (gebogene Fähnchen-Enden) trennen nicht
            let mut n = 0u8;
            let mut run = 0.0f64;
            let mut gap = f64::MAX;
            let mut y = tip - 0.3 * il * dir;
            // nicht bis in den Kopf hinein zählen (kurze Hälse!)
            let head_end = st
                .heads
                .iter()
                .map(|&h| heads[h].y)
                .min_by(|a, b| ((a - tip) * dir).total_cmp(&((b - tip) * dir)))
                .map(|hy| hy - 0.65 * il * dir);
            let end = match head_end {
                Some(he) if (he - tip) * dir < 2.6 * il => he,
                _ => tip + 2.6 * il * dir,
            };
            // Reste von Noten-/Hilfslinien neben dem Hals sind keine Fähnchen
            let staff = st.heads.first().map(|&h| heads[h].staff);
            let lt = scale.line as f64;
            let on_line = |yc: f64, run: f64| -> bool {
                let Some(k) = staff else { return false };
                if run > 2.2 * lt + 1.0 {
                    return false;
                }
                let top = line_y(&staves[k], 0, cx);
                let r = (yc - top) / il;
                (r - r.round()).abs() * il <= lt + 1.5 && r.round() >= -5.0 && r.round() <= 9.0
            };
            let dbgx = std::env::var("OMR_FLAGS").ok().and_then(|v| v.parse::<f64>().ok()).filter(|x| (st.x - x).abs() < 3.0 * il).is_some();
            let close = |run: f64, yend: f64, n: &mut u8| {
                let yc = yend - dir * run / 2.0;
                if dbgx {
                    eprintln!("   Lauf {run} bei y {yc:.0} Seite {side} Linie {} (lt {lt})", on_line(yc, run));
                }
                if run >= 0.2 * il && run <= 1.4 * il && !on_line(yc, run) {
                    *n += 1;
                }
            };
            while (dir > 0.0 && y <= end) || (dir < 0.0 && y >= end) {
                let blk = y >= 0.0 && y < clean.height as f64 && clean.get(cx as u32, y as u32);
                if blk {
                    if run == 0.0 && gap < 0.25 * il && n > 0 {
                        n -= 1; // mit dem vorigen Lauf zusammenfassen
                    }
                    run += 1.0;
                    gap = 0.0;
                } else {
                    if run > 0.0 {
                        close(run, y, &mut n);
                        run = 0.0;
                    }
                    gap += 1.0;
                }
                y += dir;
            }
            if run > 0.0 {
                close(run, y, &mut n);
            }
            if off > 0.6 {
                // weiter außen nur Fähnchen zählen (Balken wurden bei 0,55 schon erfasst)
                best = best.max(n.min(4));
                continue;
            }
            // Balken: auf dieser Seite reicht die Schwarzfläche weit waagrecht
            let probe_y = (tip + 0.2 * il * dir).clamp(0.0, clean.height as f64 - 1.0) as u32;
            let probe_x = (st.x + side * 0.9 * il).clamp(0.0, clean.width as f64 - 1.0) as u32;
            let long = hrun(&clean, probe_x, probe_y) as f64 >= 1.5 * il;
            if long {
                beam = true;
            }
            best = best.max(n.min(4));
        }
        if let Ok(v) = std::env::var("OMR_FLAGS") {
            if let Ok(x) = v.parse::<f64>() {
                if (st.x - x).abs() < 3.0 * il {
                    eprintln!("Hals x {:.0} y {:.0}..{:.0} oben {} Fähnchen {best} Balken {beam}", st.x, st.y0, st.y1, st.up);
                }
            }
        }
        st.flags = best;
        st.beamed = beam;
    }
    // Punkte: kleine runde Flecken rechts neben Köpfen
    for c in bcomps.iter() {
        let (cw, ch) = (c.w() as f64, c.h() as f64);
        if !(cw >= 0.2 * il && cw <= 0.6 * il && ch >= 0.2 * il && ch <= 0.6 * il && c.fill() > 0.55) {
            continue;
        }
        let (fx, fy) = (c.cx(), c.cy());
        if barlines.iter().any(|b| b.thick && (b.x - fx).abs() < 2.6 * il && fy > b.y0 && fy < b.y1) {
            continue; // Wiederholungspunkte
        }
        if let Some(h) = heads
            .iter_mut()
            .filter(|h| fx - h.x >= 0.7 * il && fx - h.x <= 1.9 * il && (fy - h.y).abs() <= 0.75 * il)
            .min_by(|a, b| (a.x - fx).abs().total_cmp(&(b.x - fx).abs()))
        {
            h.dot = true;
            overlay.push(sym("augmentation-dot", "AUGMENTATION_DOT", "dots", c.x0 as f64, c.y0 as f64, cw, ch, 0.7, h.staff));
        }
    }
    // doppelt gefundene Köpfe (gleiche Stelle, z. B. hohler Kopf als Ring und als Fläche): einen behalten
    {
        let mut keep = vec![true; heads.len()];
        for i in 0..heads.len() {
            for j in i + 1..heads.len() {
                if !keep[i] || !keep[j] || heads[i].staff != heads[j].staff {
                    continue;
                }
                let sil = staff_il(staves, heads[i].staff, heads[i].x);
                if (heads[i].x - heads[j].x).abs() < 0.6 * sil && (heads[i].y - heads[j].y).abs() < 0.6 * sil {
                    let (a, b) = if heads[i].conf >= heads[j].conf { (i, j) } else { (j, i) };
                    keep[b] = false;
                    if heads[b].dot {
                        heads[a].dot = true;
                    }
                    if heads[a].stem.is_none() {
                        heads[a].stem = heads[b].stem;
                        if let Some(si) = heads[b].stem {
                            stems[si].heads.push(a);
                        }
                    }
                }
            }
        }
        if keep.iter().any(|k| !k) {
            let old = std::mem::take(&mut heads);
            heads = reindex(old, &keep, &mut stems);
            for st in stems.iter_mut() {
                st.heads.sort_unstable();
                st.heads.dedup();
            }
        }
    }
    // Köpfe der Formsuche, wo das Erkennungsmodell keinen Kopf, aber einen Balken oder ein Fähnchen
    // sieht: das Ende eines Balkens, kein Kopf. OMR_BEAMHEAD=0 schaltet ab.
    if !dets.is_empty() && std::env::var("OMR_BEAMHEAD").as_deref() != Ok("0") {
        let keep: Vec<bool> = heads
            .iter()
            .map(|h| {
                if h.conf >= 1.0 || h.forced.is_some() {
                    return true;
                }
                let head_seen = dets.iter().any(|d| d.class.starts_with("head_") && d.prob >= 0.3 && (d.x - h.x).abs() < 0.7 * il && (d.y - h.y).abs() < 0.6 * il);
                let beam_here = dets.iter().any(|d| (d.class == "beam" || d.class.starts_with("flag")) && d.prob >= 0.3 && d.contains(h.x, h.y, 0.1 * il));
                head_seen || !beam_here
            })
            .collect();
        if keep.iter().any(|k| !k) {
            let old = std::mem::take(&mut heads);
            heads = reindex(old, &keep, &mut stems);
            for st in stems.iter_mut() {
                st.heads.sort_unstable();
                st.heads.dedup();
            }
        }
    }
    snap_to_det(&mut heads, &dets, staves, il);
    snap_to_ledgers(&mut heads, bin, staves);
    if let Ok(z) = std::env::var("OMR_HEADS") {
        for h in heads.iter().filter(|h| z.is_empty() || z.parse::<usize>().ok() == Some(h.staff)) {
            eprintln!("Kopf Zeile {} {:.0},{:.0} Stufe {} gefüllt {} Sicherheit {:.2} Hals {:?}", h.staff, h.x, h.y, h.steps, h.filled, h.conf, h.stem);
        }
    }
    let meters = gray.map_or(vec![], |g| crate::ziffern::meters(g, staves, &dets));
    if let Some(g) = gray {
        let pos: Vec<(f64, f64, f64)> = heads.iter().map(|h| (h.x, h.y, staff_il(staves, h.staff, h.x))).collect();
        // Antworten je Kopf: Notenmodell und/oder Erkennungsmodell (OMR_NOTE_SRC = notes | det | beide)
        let src = std::env::var("OMR_NOTE_SRC").unwrap_or_else(|_| "notes".into());
        let from_notes = if src == "det" { vec![] } else { crate::notes::classify(g, &pos) };
        let from_det = if src == "notes" || dets.is_empty() { vec![] } else { crate::detect::note_guesses(&dets, &pos) };
        let guess = match (from_notes.len() == heads.len(), from_det.len() == heads.len()) {
            (true, true) => from_notes.iter().zip(&from_det).map(|(a, b)| a.mean(b)).collect(),
            (true, false) => from_notes,
            (false, true) => from_det,
            _ => vec![],
        };
        if guess.len() == heads.len() {
            let rule: Vec<(f64, f64, u8)> = stems.iter().map(|s| (s.x, s.y0, s.flags)).collect();
            let flags: Vec<Option<(usize, f32)>> = stems.iter().map(|s| mean_flags(s, &guess)).collect();
            apply_note_model(&mut heads, &mut stems, &guess, il, &mut overlay);
            vote_flags(&mut stems, &heads, &rule, &flags, &dets, il);
        }
    }
    // Hohl oder gefüllt: Schwärzung innen nachmessen (Regel) – deutlich hell innen ist ein hohler
    // Kopf, deutlich dunkel ein gefüllter, auch wenn ein Modell es anders sah (auf Fotos und Scans
    // laufen hohle Köpfe zu bzw. werden gefüllte grau). OMR_FILL=0 schaltet ab, OMR_FILL=a,b setzt
    // die Schwellen.
    let fill_t: Option<(f64, f64)> = match std::env::var("OMR_FILL").as_deref() {
        Ok("0") => None,
        Ok(v) => v.split_once(',').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))),
        Err(_) => Some((0.4, 0.8)),
    };
    if let Some((lo, hi)) = fill_t {
        for h in heads.iter_mut().filter(|h| h.conf < 1.0 && h.forced.is_none() && !h.breve) {
            let inner = [-0.12, 0.0, 0.12].iter().map(|dx| ring_score(bin, &clean, h.x + dx * il, h.y, il).1).fold(1.0, f64::min);
            if std::env::var("OMR_FILL_DBG").is_ok() {
                eprintln!("Kopf {:.0},{:.0} gefüllt {} innen {inner:.2}", h.x, h.y, h.filled);
            }
            let det = dets
                .iter()
                .filter(|d| d.class.starts_with("head_") && d.prob >= 0.5 && (d.x - h.x).abs() < 0.6 * il && (d.y - h.y).abs() < 0.45 * il)
                .max_by(|a, b| a.prob.total_cmp(&b.prob));
            // beide Modelle einig: gilt (alter Druck mit rauen Köpfen täuscht die Messung)
            let agree: f32 = std::env::var("OMR_FILL_AGREE").ok().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            if det.is_some_and(|d| (d.class == "head_filled") == h.filled && d.prob >= agree) {
                continue;
            }
            if h.filled && inner < lo {
                h.filled = false;
            } else if !h.filled && inner > hi {
                h.filled = true;
            }
        }
    }
    // Korrektur „Punkt“: Note im Bereich (oder links daneben, wenn nur der Punkt markiert wurde)
    for (r, h) in corr {
        if *h != Hint::Dot {
            continue;
        }
        let mut hit: Vec<usize> = (0..heads.len()).filter(|&i| inside(r, heads[i].x, heads[i].y)).collect();
        if hit.is_empty() {
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            if let Some(i) = (0..heads.len())
                .filter(|&i| cx - heads[i].x > 0.3 * il && cx - heads[i].x < 2.2 * il && (cy - heads[i].y).abs() < 0.9 * il)
                .min_by(|&a, &b| (cx - heads[a].x).total_cmp(&(cx - heads[b].x)))
            {
                hit.push(i);
            }
        }
        for i in hit {
            let now = heads[i].forced_dot.unwrap_or(heads[i].dot);
            heads[i].forced_dot = Some(!now);
        }
    }
    // unsichere Punkte: dunkler Fleck rechts neben dem Kopf, darüber/darunter hell
    let head_pos: Vec<(f64, f64)> = heads.iter().map(|h| (h.x, h.y)).collect();
    let stem_x: Vec<(f64, f64, f64)> = stems.iter().map(|s| (s.x, s.y0.min(s.y1), s.y0.max(s.y1))).collect();
    for h in heads.iter_mut().filter(|h| !h.dot) {
        let r = 0.12 * il;
        let step = 0.08 * il;
        let mut best: f64 = 0.0;
        let mut dy = -0.75 * il;
        while dy <= 0.75 * il {
            let mut dx = 0.7 * il;
            while dx <= 1.9 * il {
                let (px, py) = (h.x + dx, h.y + dy);
                dx += step;
                let core = fill_ratio(bin, px - r, py - r, px + r, py + r);
                if core < 0.8 {
                    continue;
                }
                let other = head_pos.iter().any(|&(x, y)| (x - px).abs() < 0.75 * il && (y - py).abs() < 0.6 * il)
                    || stem_x.iter().any(|&(x, y0, y1)| (x - px).abs() < 0.4 * il && py > y0 - 0.3 * il && py < y1 + 0.3 * il);
                if other {
                    continue;
                }
                // ringsum hell: oben/unten und schräg; waagrecht darf eine Notenlinie liegen
                let o = 0.4 * il;
                let ring = [
                    fill_ratio(bin, px - r, py - o - r, px + r, py - o + r),
                    fill_ratio(bin, px - r, py + o - r, px + r, py + o + r),
                    fill_ratio(bin, px - o - r, py - o - r, px - o + r, py - o + r),
                    fill_ratio(bin, px + o - r, py + o - r, px + o + r, py + o + r),
                    fill_ratio(bin, px + o - r, py - o - r, px + o + r, py - o + r),
                    fill_ratio(bin, px - o - r, py + o - r, px - o + r, py + o + r),
                ];
                let ring_max = ring.iter().copied().fold(0.0, f64::max);
                // links/rechts auf Punkthöhe: nicht durchgehend schwarz (sonst Balken/Strich)
                let side = fill_ratio(bin, px - 0.6 * il, py - 0.04 * il, px - 0.35 * il, py + 0.04 * il)
                    .min(fill_ratio(bin, px + 0.35 * il, py - 0.04 * il, px + 0.6 * il, py + 0.04 * il));
                if ring_max < 0.35 && side < 0.9 {
                    best = best.max(core - ring_max);
                }
            }
            dy += step;
        }
        if std::env::var("OMR_DOTS").ok().and_then(|v| v.parse::<f64>().ok()).is_some_and(|x| (h.x - x).abs() < 30.0) {
            eprintln!("Punktprobe Kopf {:.0},{:.0} beste {best:.2}", h.x, h.y);
        }
        if best >= 0.6 {
            h.dot_maybe = true;
        }
    }
    // Vorzeichen links neben Köpfen (ein hohes Zeichen kann zu zwei Köpfen gehören: ♯♯ eng untereinander)
    for i in 0..heads.len() {
        let h = heads[i].clone();
        let Some((acc, bb, conf)) = accidental_left_of(&clean, &blab, &bcomps, h.x, h.y, il) else { continue };
        {
            heads[i].acc = Some(acc);
            let shape = match acc {
                Acc::Sharp => "SHARP",
                Acc::Flat => "FLAT",
                Acc::Natural => "NATURAL",
                Acc::DoubleSharp => "DOUBLE_SHARP",
                Acc::DoubleFlat => "DOUBLE_FLAT",
            };
            overlay.push(sym("alter", shape, "accidentals", bb.0, bb.1, bb.2, bb.3, conf, h.staff));
        }
    }

    // Korrekturen: Vorzeichen gehört zur nächsten Note rechts
    for (r, h) in corr {
        let acc = match h {
            Hint::Flat => Acc::Flat,
            Hint::Sharp => Acc::Sharp,
            Hint::Natural => Acc::Natural,
            Hint::AccNone => {
                for hd in heads.iter_mut().filter(|hd| inside(r, hd.x, hd.y)) {
                    hd.acc = None;
                }
                continue;
            }
            _ => continue,
        };
        let shape = match acc {
            Acc::Sharp => "SHARP",
            Acc::Flat => "FLAT",
            _ => "NATURAL",
        };
        // Vorzeichen des Nutzers sichtbar machen; ein erkanntes an derselben Stelle ersetzen
        let draw = |overlay: &mut Vec<Symbol>, x: f64, y: f64, w: f64, h: f64, k: usize| {
            overlay.retain(|s| !(s.kind == "alter" && s.x < x + w && s.x + s.w > x && s.y < y + h && s.y + s.h > y));
            overlay.push(sym("alter", shape, "accidentals", x, y, w, h, 1.0, k));
        };
        // Note im Bereich (Klick auf die Note): Vorzeichen links davor zeichnen
        if heads.iter().any(|hd| inside(r, hd.x, hd.y)) {
            for hd in heads.iter_mut().filter(|hd| inside(r, hd.x, hd.y)) {
                hd.acc = Some(acc);
                let (ax, ay) = (hd.x - 1.9 * il, hd.y - if acc == Acc::Flat { 1.5 } else { 1.0 } * il);
                draw(&mut overlay, ax, ay, 0.9 * il, 2.0 * il, hd.staff);
            }
            continue;
        }
        // sonst gehört es zur nächsten Note rechts vom Vorzeichen: erst eine auf Höhe des Rechtecks
        // (gezogenes Rechteck kann größer sein), sonst nahe seiner Mitte
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let in_band = |hd: &Head| hd.x > cx && hd.x - (r.x + r.w) < 2.5 * il && hd.y >= r.y - 0.5 * il && hd.y <= r.y + r.h + 0.5 * il;
        let near_mid = |hd: &Head| hd.x > cx && hd.x - cx < 3.0 * il && (hd.y - cy).abs() < 1.2 * il;
        let band = heads.iter().any(in_band);
        let pick = |hd: &Head| if band { in_band(hd) } else { near_mid(hd) };
        if let Some(hd) = heads
            .iter_mut()
            .filter(|hd| pick(hd))
            .min_by(|a, b| (a.x - cx).total_cmp(&(b.x - cx)).then((a.y - cy).abs().total_cmp(&(b.y - cy).abs())))
        {
            hd.acc = Some(acc);
            draw(&mut overlay, r.x, r.y, r.w, r.h, hd.staff);
        }
    }

    // ------------------------------------------------------------ 6. Pausen, Hilfslinien
    let (mut rests, similes) = find_rests(&clean, &blab, &bcomps, &dist, staves, &headers, &heads, &stems, &barlines, il, &mut overlay, &dets);
    ledgers(bin, staves, &heads, il, scale.line as f64, &mut overlay);
    for (r, h) in corr {
        let dur = match h {
            Hint::Erase => {
                rests.retain(|re| !inside(r, re.x, re.bbox.1 + re.bbox.3 / 2.0));
                continue;
            }
            Hint::RestWhole => 4.0,
            Hint::RestHalf => 2.0,
            Hint::RestQuarter => 1.0,
            Hint::RestEighth => 0.5,
            Hint::RestSixteenth => 0.25,
            _ => continue,
        };
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        if let Some(k) = staff_of(cx, cy) {
            rests.retain(|re| !(re.staff == k && (re.x - cx).abs() < 0.8 * il));
            rests.push(Rest { x: cx, staff: k, dur, bbox: (r.x, r.y, r.w, r.h), conf: 1.0 });
            overlay.push(sym("rest", "USER_REST", "rests", r.x, r.y, r.w, r.h, 1.0, k));
        }
    }

    // Brevis |o|: hohler Kopf zwischen zwei kurzen senkrechten Strichen (oft doppelt)
    let breve_dbg = std::env::var("OMR_BREVE").is_ok();
    let mut breves: Vec<(usize, f64, f64, f64, f64)> = Vec::new(); // Zeile, x0, x1, y0, y1
    for k in 0..staves.len() {
        let (z0, z1) = (zones[k].0.max(0.0) as u32, zones[k].1 as u32);
        let x_start = headers[k].end.max(0.0) as u32;
        let x_end = (staves[k].right as u32).min(clean.width - 1);
        // längster senkrechter Lauf je Spalte (Start, Länge)
        let mut runs: Vec<(u32, u32, u32)> = Vec::new(); // x, y0, y1
        for x in x_start..=x_end {
            let (mut best, mut cur, mut st, mut bst) = (0u32, 0u32, 0u32, 0u32);
            for y in z0..=z1 {
                if clean.get(x, y) {
                    if cur == 0 {
                        st = y;
                    }
                    cur += 1;
                    if cur > best {
                        best = cur;
                        bst = st;
                    }
                } else {
                    cur = 0;
                }
            }
            if best as f64 >= 1.0 * il && (best as f64) <= 8.0 * il {
                runs.push((x, bst, bst + best - 1));
            }
        }
        // zu Strichen gruppieren (benachbarte Spalten, ähnliche Ausdehnung; Doppelstriche zusammen)
        let mut strokes: Vec<(f64, f64, f64, f64)> = Vec::new(); // x0, x1, y0, y1
        for (x, y0, y1) in runs {
            let (fy0, fy1) = (y0 as f64, y1 as f64);
            if let Some(l) = strokes.iter_mut().rev().take(3).find(|l| {
                let ov = l.3.min(fy1) - l.2.max(fy0);
                (x as f64) - l.1 <= 0.35 * il && ov >= 0.5 * (l.3 - l.2).min(fy1 - fy0)
            }) {
                {
                    l.1 = x as f64;
                    l.2 = l.2.min(y0 as f64);
                    l.3 = l.3.max(y1 as f64);
                    continue;
                }
            }
            strokes.push((x as f64, x as f64, y0 as f64, y1 as f64));
        }
        strokes.retain(|s| s.1 - s.0 <= 0.8 * il && s.3 - s.2 <= 3.0 * il && s.3 - s.2 >= 1.0 * il);
        if breve_dbg {
            eprintln!("Zeile {k} x {x_start}..{x_end} Striche rechts: {:?}", strokes.iter().filter(|s| s.0 > x_end as f64 - 400.0).map(|s| (s.0 as i32, s.1 as i32, s.2 as i32, s.3 as i32)).collect::<Vec<_>>());
        }
        for (li, l) in strokes.iter().enumerate() {
            let Some(r) = strokes[li + 1..].iter().find(|r| {
                let gap = r.0 - l.1;
                let ov = l.3.min(r.3) - l.2.max(r.2);
                let (la, lb) = (l.3 - l.2, r.3 - r.2);
                (0.8 * il..=2.4 * il).contains(&gap) && ov >= 0.6 * la.min(lb) && la.min(lb) >= 0.5 * la.max(lb) && la.max(lb) >= 1.6 * il
            }) else { continue };
            let r = *r;
            let wd = r.1 - l.0;
            let cy = (l.2.max(r.2) + l.3.min(r.3)) / 2.0;
            let fill = fill_ratio(bin, l.1 + 2.0, cy - 0.5 * il, r.0 - 2.0, cy + 0.5 * il);
            if breve_dbg {
                eprintln!("Paar {:.0}..{:.0} y {cy:.0} breit {:.2} Füllung {fill:.2}", l.0, r.1, wd / il);
            }
            if !(1.9 * il..=2.8 * il).contains(&wd) || !(0.1..=0.85).contains(&fill) {
                continue;
            }
            // keine Hälse und keine schwarzen Köpfe
            let (y0, y1) = (l.2.min(r.2), l.3.max(r.3));
            let stem_at = |a: f64, b: f64| stems.iter().any(|st| st.x > a - 0.3 * il && st.x < b + 0.3 * il && st.y0.min(st.y1) < y1 && st.y0.max(st.y1) > y0);
            if stem_at(l.0, l.1) || stem_at(r.0, r.1) {
                continue;
            }
            if heads.iter().any(|h| h.staff == k && (h.filled || h.stem.is_some()) && h.x > l.0 - 0.6 * il && h.x < r.1 + 0.6 * il && h.y > y0 - 0.5 * il && h.y < y1 + 0.5 * il) {
                continue;
            }
            // eine Pause an der Stelle zählt nur, wenn auch das Erkennungsmodell sie sieht
            let there = |re: &Rest| re.staff == k && re.bbox.0 < r.1 + 0.2 * il && re.bbox.0 + re.bbox.2 > l.0 - 0.2 * il;
            let sure = |re: &Rest| !det_heads_mode || re.conf >= 1.0 || dets.iter().any(|d| d.class.starts_with("rest_") && d.prob >= 0.4 && d.staff == k && (d.x - re.x).abs() < 1.0 * il);
            if rests.iter().any(|re| there(re) && sure(re)) {
                continue;
            }
            if barlines.iter().any(|b| (b.x - l.0).abs() < 0.5 * il || (b.x - r.1).abs() < 0.5 * il) {
                continue;
            }
            let long = if l.3 - l.2 >= r.3 - r.2 { *l } else { r };
            breves.push((k, l.0, r.1, long.2, long.3));
        }
    }
    for (k, bx0, bx1, by0, by1) in breves {
        rests.retain(|re| !(re.staff == k && re.bbox.0 < bx1 + 0.2 * il && re.bbox.0 + re.bbox.2 > bx0 - 0.2 * il));
        let (cx, cw) = ((bx0 + bx1) / 2.0, bx1 - bx0);
        // Kopf in der Mitte der Striche (die Striche stehen symmetrisch um den Kopf)
        let bottom = line_y(&staves[k], 4, cx);
        let half = (bottom - line_y(&staves[k], 0, cx)) / 8.0;
        let sp = ((bottom - (by0 + by1) / 2.0) / half).round() as i32;
        let pick = vec![(sp, bottom - sp as f64 * half)];
        if breve_dbg {
            eprintln!("Brevis {bx0:.0}..{bx1:.0} Zeile {k} Stufe {sp}");
        }
        let mut have: Vec<i32> = Vec::new();
        for hi in 0..heads.len() {
            let h = &heads[hi];
            if h.staff == k && h.x > bx0 - 0.3 * il && h.x < bx1 + 0.3 * il && h.y > by0 - 0.3 * il && h.y < by1 + 0.3 * il {
                if let Some(si) = h.stem {
                    stems[si].heads.retain(|&x| x != hi);
                }
                let h = &mut heads[hi];
                h.stem = None;
                h.breve = true;
                h.filled = false;
                h.x = cx;
                have.push(h.steps);
            }
        }
        for (sp, y) in pick {
            if have.iter().any(|&s| (s - sp).abs() < 2) {
                continue;
            }
            heads.push(Head { outer_w: cw, x: cx, y, filled: false, staff: k, steps: sp, stem: None, dot: false, acc: None, acc_alt: None, breve: true, dot_maybe: false, forced: None, forced_dot: None, small: false, conf: 0.7 });
        }
    }

    // Overlay: Köpfe, Hälse, Fähnchen/Balken, Taktstriche
    for h in &heads {
        let (shape, w, hh) = if h.breve { ("BREVE", h.outer_w, 0.95 * il) } else { match (h.filled, h.stem.is_some()) {
            (true, _) => ("NOTEHEAD_BLACK", 1.25 * il, 0.95 * il),
            (false, true) => ("NOTEHEAD_VOID", 1.25 * il, 0.95 * il),
            (false, false) => ("WHOLE_NOTE", 1.4 * il, 0.95 * il),
        } };
        overlay.push(sym("head", shape, "notes", h.x - w / 2.0, h.y - hh / 2.0, w, hh, h.conf, h.staff));
    }
    for st in &stems {
        let k = st.heads.first().map(|&i| heads[i].staff).unwrap_or(0);
        overlay.push(sym("stem", "STEM", "stems", st.x - 0.1 * il, st.y0, 0.2 * il, st.y1 - st.y0, 0.8, k));
        if st.flags > 0 {
            let (y, h) = if st.up { (st.y0, 2.0 * il) } else { (st.y1 - 2.0 * il, 2.0 * il) };
            let (kind, shape) = if st.beamed { ("beam", "BEAM".to_string()) } else { ("flag", format!("FLAG_{}", st.flags)) };
            overlay.push(sym(kind, &shape, "stems", st.x - 0.1 * il, y, if st.beamed { 1.4 * il } else { 1.1 * il }, h, 0.65, k));
        }
    }
    for b in &barlines {
        let (shape, w) = if b.thick { ("THICK_BARLINE", 0.6 * il) } else { ("THIN_BARLINE", 0.3 * il) };
        overlay.push(sym("barline", shape, "barlines", b.x - w / 2.0, b.y0, w, b.y1 - b.y0, 0.85, b.first));
    }
    for (r, h) in corr {
        match h {
            Hint::Erase => barlines.retain(|b| !inside(r, b.x, (b.y0 + b.y1) / 2.0)),
            Hint::Barline => {
                let cx = r.x + r.w / 2.0;
                let covered: Vec<usize> = (0..staves.len()).filter(|&k| staves[k].bottom > r.y && staves[k].top < r.y + r.h).collect();
                if let (Some(&a), Some(&b)) = (covered.first(), covered.last()) {
                    barlines.push(Barline { x: cx, first: a, last: b, y0: staves[a].top, y1: staves[b].bottom, thick: false, width: 0.0 });
                    overlay.push(sym("barline", "USER_BARLINE", "barlines", cx - 0.15 * il, staves[a].top, 0.3 * il, staves[b].bottom - staves[a].top, 1.0, a));
                }
            }
            _ => {}
        }
    }
    let bar_groups = crate::nav::bar_groups(&clean, &bcomps, staves, &barlines, il, &mut overlay);
    let nav = crate::nav::find_signs(raw, staves, il, &mut overlay);

    let brackets = find_brackets(&bcomps, &blab, clean.width as usize, staves, il, &mut overlay);
    let starts: Vec<f64> = headers.iter().map(|h| h.end).collect();
    let mut curves = crate::curves::find(bin, staves, scale, &heads, &stems, &starts, &mut overlay);
    // gelöschte Bögen: auch aus der Anzeige nehmen
    let erased = |x: f64, y: f64| corr.iter().any(|(r, h)| matches!(h, Hint::Erase) && inside(r, x, y));
    curves.retain(|c| !erased((c.x0 + c.x1) / 2.0, c.bbox.1 + c.bbox.3 / 2.0));
    overlay.retain(|s| s.kind != "slur" || !erased(s.x + s.w / 2.0, s.y + s.h / 2.0));

    // Nicht erklärte Tinte: Kandidaten für den Zeichen-Klassifikator; was er nicht sicher zuordnet
    // (und in der Notenzeile liegt), wird „Bitte prüfen“
    let boxes: Vec<(f64, f64, f64, f64)> = overlay.iter().map(|o| (o.x - 0.15 * il, o.y - 0.15 * il, o.x + o.w + 0.15 * il, o.y + o.h + 0.15 * il)).collect();
    let lw = clean.width as usize;
    // (x0, y0, x1, y1, Zeile, in der Zeile)
    let mut cands: Vec<(f64, f64, f64, f64, usize, bool)> = Vec::new();
    for (ci, c) in bcomps.iter().enumerate() {
        let (cw, ch) = (c.w() as f64, c.h() as f64);
        if (c.area as f64) < 0.06 * il * il || cw.max(ch) < 0.25 * il || cw > 12.0 * il || ch > 6.0 * il {
            continue;
        }
        let (cx, cy) = (c.cx(), c.cy());
        let Some(k) = staff_of(cx, cy) else { continue };
        if cx < headers[k].end + 0.5 * il || corr.iter().any(|(r, h)| matches!(h, Hint::Erase) && inside(r, cx, cy)) {
            continue;
        }
        let near: Vec<&(f64, f64, f64, f64)> = boxes.iter().filter(|b| b.0 < c.x1 as f64 && b.2 > c.x0 as f64 && b.1 < c.y1 as f64 && b.3 > c.y0 as f64).collect();
        let id = ci as u32 + 1;
        let (mut tot, mut cov) = (0usize, 0usize);
        for y in c.y0..=c.y1 {
            for x in c.x0..=c.x1 {
                if blab[y as usize * lw + x as usize] == id {
                    tot += 1;
                    let (fx, fy) = (x as f64, y as f64);
                    if near.iter().any(|b| fx >= b.0 && fx <= b.2 && fy >= b.1 && fy <= b.3) {
                        cov += 1;
                    }
                }
            }
        }
        if (cov as f64) >= 0.35 * tot as f64 {
            continue;
        }
        // „in der Zeile“: früheres Kriterium für Prüfstellen (keine Hilfslinien/Strichreste,
        // keine kleinen Zeichen außerhalb der Linien wie Fingersatz oder Text)
        let (top, bot) = (line_y(&staves[k], 0, cx), line_y(&staves[k], 4, cx));
        let outside = c.y0 as f64 > bot + 0.8 * il || (c.y1 as f64) < top - 0.8 * il;
        let inline = (c.area as f64) >= 0.3 * il * il && cw.max(ch) >= 0.7 * il && ch > 0.4 * il && cw > 0.5 * il && !(outside && ch < 2.0 * il && cw < 1.6 * il);
        cands.push((c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64, k, inline));
    }
    // Buchstaben außerhalb der Linien (Dynamik „mf“, „sfz“) zu einem Kandidaten zusammenfassen
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64, f64, f64, usize, bool)> = Vec::new();
    for c in cands {
        let outside_c = { let (top, bot) = (staves[c.4].top, staves[c.4].bottom); c.1 > bot + 0.3 * il || c.3 < top - 0.3 * il };
        if outside_c && c.3 - c.1 < 2.0 * il {
            if let Some(m) = merged.iter_mut().rev().take(6).find(|m| {
                m.4 == c.4 && c.0 - m.2 < 0.45 * il && c.0 > m.0 && m.3 - m.1 < 2.0 * il && (m.1.max(c.1) < m.3.min(c.3))
                    && { let (top, bot) = (staves[m.4].top, staves[m.4].bottom); m.1 > bot + 0.3 * il || m.3 < top - 0.3 * il }
            }) {
                m.0 = m.0.min(c.0);
                m.1 = m.1.min(c.1);
                m.2 = m.2.max(c.2);
                m.3 = m.3.max(c.3);
                m.5 |= c.5;
                continue;
            }
        }
        merged.push(c);
    }
    let centers: Vec<(f64, f64)> = merged.iter().map(|c| ((c.0 + c.2) / 2.0, (c.1 + c.3) / 2.0)).collect();
    let dbg_glyphs = std::env::var("OMR_GLYPHS").is_ok();
    let mut unknown = Vec::new();
    let mut marks: Vec<Mark> = Vec::new();
    for (ci, c) in merged.iter().enumerate() {
        let (x0, y0, x1, y1, k, inline) = *c;
        let (cx, cy) = centers[ci];
        let (w, h) = (x1 - x0, y1 - y0);
        let mut g: Option<crate::detect::Glyph> = None;
        // Sieht das Erkennungsmodell hier sicher ein Zeichen, gilt seine Antwort (es kennt den
        // Zusammenhang der ganzen Zeile); Wahrscheinlichkeit auf die Schwellen unten umgerechnet
        let sil = staff_il(staves, k, cx);
        if let Some(d) = dets
            .iter()
            .filter(|d| d.staff == k && d.prob >= 0.5 && d.contains(cx, cy, 0.3 * sil) && !d.is_stem() && !matches!(d.class, "head_filled" | "head_half" | "head_whole" | "head_breve" | "beam" | "barline"))
            .max_by(|a, b| a.prob.total_cmp(&b.prob))
        {
            let p = 0.6 + 0.4 * d.prob;
            if g.is_none_or(|g| g.class != d.class || g.prob < p) {
                g = Some(crate::detect::Glyph { class: d.class, prob: p, second: g.map(|g| g.class).unwrap_or("other"), second_prob: g.map(|g| g.prob).unwrap_or(0.0) });
            }
        }
        if dbg_glyphs {
            if let Some(g) = g {
                eprintln!("Zeichen {x0:.0},{y0:.0} {w:.0}x{h:.0} Zeile {k}: {} {:.2} ({} {:.2}){}", g.class, g.prob, g.second, g.second_prob, if inline { " [Zeile]" } else { "" });
            }
        }
        let mut handled = false;
        if let Some(g) = g.filter(|g| g.prob >= 0.6) {
            let conf = g.prob as f64;
            let above = cy < staves[k].top;
            match g.class {
                "background" | "other" => handled = g.prob >= 0.8,
                "sharp" | "flat" | "natural" | "double_sharp" | "double_flat" if g.prob >= 0.75 => {
                    let acc = match g.class {
                        "sharp" => Acc::Sharp,
                        "flat" => Acc::Flat,
                        "natural" => Acc::Natural,
                        "double_sharp" => Acc::DoubleSharp,
                        _ => Acc::DoubleFlat,
                    };
                    // zwei Köpfe übereinander (zwei Stimmen): der auf Höhe des Zeichens (beim ♭ des Bauchs)
                    let by = if matches!(acc, Acc::Flat | Acc::DoubleFlat) { y0 + 0.72 * h } else { cy };
                    let fit = |hd: &Head| (hd.x - cx) + 1.5 * (hd.y - by).abs();
                    // (zwei Zeichen untereinander für zwei Köpfe: zuerst einer ohne Vorzeichen)
                    let near = |hd: &Head| hd.staff == k && hd.x - cx > 0.5 * il && hd.x - cx < 3.2 * il && (hd.y - cy).abs() < 1.0 * il;
                    let free = heads.iter().any(|hd| near(hd) && hd.acc.is_none());
                    if let Some(hd) = heads
                        .iter_mut()
                        .filter(|hd| near(hd) && (!free || hd.acc.is_none()))
                        .min_by(|a, b| fit(a).total_cmp(&fit(b)))
                    {
                        if hd.acc.is_none() {
                            hd.acc = Some(acc);
                        }
                        overlay.push(sym("alter", &g.class.to_uppercase(), "accidentals", x0, y0, w, h, conf, k));
                        handled = true;
                    }
                }
                "rest_whole" | "rest_half" | "rest_quarter" | "rest_8" | "rest_16" | "rest_32" if g.prob >= 0.75 => {
                    let dur = match g.class {
                        "rest_whole" => 4.0,
                        "rest_half" => 2.0,
                        "rest_quarter" => 1.0,
                        "rest_8" => 0.5,
                        "rest_16" => 0.25,
                        _ => 0.125,
                    };
                    if !rests.iter().any(|r| r.staff == k && (r.x - cx).abs() < 0.8 * il) {
                        rests.push(Rest { x: cx, staff: k, dur, bbox: (x0, y0, w, h), conf });
                        overlay.push(sym("rest", &g.class.to_uppercase(), "rests", x0, y0, w, h, conf, k));
                    }
                    handled = true;
                }
                "dot" if g.prob >= 0.7 => {
                    if let Some(hd) = heads
                        .iter_mut()
                        .filter(|hd| hd.staff == k && cx - hd.x > 0.6 * il && cx - hd.x < 2.0 * il && (hd.y - cy).abs() < 0.8 * il)
                        .min_by(|a, b| (cx - a.x).total_cmp(&(cx - b.x)))
                    {
                        hd.dot = true;
                        overlay.push(sym("augmentation-dot", "AUGMENTATION_DOT", "dots", x0, y0, w, h, conf, k));
                        handled = true;
                    }
                }
                "staccato" | "staccatissimo" | "tenuto" | "accent" | "marcato" | "fermata" | "trill" | "mordent"
                | "inverted_mordent" | "turn" | "breath" | "segno" | "coda" | "tremolo" | "dyn_ppp" | "dyn_pp" | "dyn_p"
                | "dyn_mp" | "dyn_mf" | "dyn_f" | "dyn_ff" | "dyn_fff" | "dyn_sf" | "dyn_sfz" | "dyn_fp" | "dyn_rfz"
                | "dyn_sfp" if g.prob >= 0.7 => {
                    marks.push(Mark { kind: g.class, x: cx, y: cy, staff: k, above, conf });
                    let cat = if g.class.starts_with("dyn_") { "dynamics" } else { "articulations" };
                    overlay.push(sym(g.class, &g.class.to_uppercase(), cat, x0, y0, w, h, conf, k));
                    handled = true;
                }
                _ => {}
            }
        }
        let ignored = corr.iter().any(|(r, h)| h.explains() && inside(r, cx, cy));
        if !handled && inline && !ignored {
            unknown.push((x0, y0, w, h, k, g));
        }
    }
    let mut unknown = unknown;
    // was jetzt ein Kopf ist, ist nicht mehr unbekannt
    unknown.retain(|&(x, y, w, h, k, _)| !heads.iter().any(|hd| hd.staff == k && hd.x >= x - 1.0 && hd.x <= x + w + 1.0 && hd.y >= y - 1.0 && hd.y <= y + h + 1.0));
    // Unbekannte Flecken genau ansehen: sicheres ♭/♯/♮ mit einer Note rechts daneben wird zu deren
    // Vorzeichen (oft ein ♭, dessen Strich als Hals erkannt wurde – übrig bleibt nur der Bauch)
    if !dets.is_empty() {
        unknown.retain(|&(x, y, w, h, k, _)| !(joins_accidental(&mut overlay, staves, (x, y, w, h), k) || accidental_from_blob(&dets, staves, &mut heads, &mut overlay, (x, y, w, h), k)));
    }
    // Vorzeichen, die das Erkennungsmodell sicher sieht, deren Fleck aber anderswo aufgegangen ist
    // (z. B. der Strich eines ♭ als Notenhals): der Note rechts daneben geben
    for d in dets.iter().filter(|d| d.is_accidental() && d.prob >= 0.6) {
        let k = d.staff;
        if d.x < headers[k].end + 0.3 * il {
            continue;
        }
        let (bx, by) = (d.x - d.w / 2.0, d.y - d.h / 2.0);
        if overlay.iter().any(|s| s.kind == "alter" && s.x < bx + d.w && s.x + s.w > bx && s.y < by + d.h && s.y + s.h > by) {
            continue;
        }
        let sil = staff_il(staves, k, d.x);
        let (acc, shape) = match d.class {
            "sharp" => (Acc::Sharp, "SHARP"),
            "flat" => (Acc::Flat, "FLAT"),
            "natural" => (Acc::Natural, "NATURAL"),
            "double_sharp" => (Acc::DoubleSharp, "DOUBLE_SHARP"),
            _ => (Acc::DoubleFlat, "DOUBLE_FLAT"),
        };
        if let Some(hd) = heads
            .iter_mut()
            .filter(|hd| hd.staff == k && hd.acc.is_none() && hd.x - d.x > 0.4 * sil && hd.x - d.x < 3.0 * sil && (hd.y - d.y).abs() < 1.2 * sil)
            .min_by(|a, b| acc_fit(d, a).total_cmp(&acc_fit(d, b)))
        {
            hd.acc = Some(acc);
            overlay.push(sym("alter", shape, "accidentals", bx, by, d.w, d.h, d.prob as f64, k));
        }
    }
    // Vorzeichen, die die Formregel anders gelesen hat als das Erkennungsmodell (♯/♭ auf Fotos):
    // ist das Modell sehr sicher, gilt seines. OMR_DET_ACC=0 schaltet ab.
    for d in dets.iter().filter(|d| d.is_accidental() && d.prob as f64 >= std::env::var("OMR_DET_ACC").ok().and_then(|v| v.parse().ok()).unwrap_or(0.75)) {
        let k = d.staff;
        let sil = staff_il(staves, k, d.x);
        let acc = match d.class {
            "sharp" => Acc::Sharp,
            "flat" => Acc::Flat,
            "natural" => Acc::Natural,
            "double_sharp" => Acc::DoubleSharp,
            _ => Acc::DoubleFlat,
        };
        if let Some(hd) = heads
            .iter_mut()
            .filter(|hd| hd.staff == k && hd.conf < 1.0 && hd.forced.is_none() && hd.acc.is_some_and(|a| a != acc) && hd.x - d.x > 0.4 * sil && hd.x - d.x < 3.0 * sil && (hd.y - d.y).abs() < 1.0 * sil)
            .min_by(|a, b| acc_fit(d, a).total_cmp(&acc_fit(d, b)))
        {
            hd.acc = Some(acc);
        }
    }
    // Flecken, die zu einem solchen Vorzeichen gehören, sind erklärt
    unknown.retain(|&(x, y, w, h, k, _)| {
        !dets.iter().any(|d| d.staff == k && d.is_accidental() && d.prob >= 0.6 && d.contains(x + w / 2.0, y + h / 2.0, 0.2 * il))
    });
    for &(x, y, w, h, k, g) in &unknown {
        if let Some((kind, shape, cat, p)) = explain_blob(&dets, &staves[k], (x, y, w, h), il) {
            overlay.push(sym(kind, &shape, cat, x, y, w, h, p, k));
            continue;
        }
        // Vorzeichen der Bezifferung (alte Choralbücher): ♮/♯/♭ genau über oder unter einer Note,
        // nicht links davon – gehört nicht zur Tonhöhe, ist aber kein Fehler
        // (klein, schmal und hoch; das Zeichenmodell kennt die kleine Schrift kaum, daher genügt
        // eine schwache Vermutung oder die Form)
        let acc_guess = g.filter(|g| g.prob >= 0.12 && matches!(g.class, "sharp" | "flat" | "natural")).map(|g| g.class);
        if let Some(cls) = figure_like(&clean, &heads, (x, y, w, h), k, acc_guess, il) {
            overlay.push(sym("figure", &format!("FIGURE_{}", cls.to_uppercase()), "accidentals", x, y, w, h, 0.6, k));
            continue;
        }
        if std::env::var("OMR_UNKNOWN").is_ok() {
            eprintln!("Unbekannt {x:.0},{y:.0} {w:.0}x{h:.0} Zeile {k} Vermutung {:?}", g.map(|g| (g.class, g.prob)));
        }
        // Vermutung des Klassifikators mitgeben (für die Erklärung in der Oberfläche)
        let mut s = sym("unknown", "UNKNOWN", "other", x, y, w, h, 0.0, k);
        if let Some(g) = g.filter(|g| g.prob >= 0.4 && g.class != "background" && g.class != "other") {
            s.text = Some(g.class.to_string());
            s.grade = Some(g.prob as f64);
        }
        overlay.push(s);
    }

    // Punkt neben einem Kopf, dessen Akkord punktiert ist (der Punkt der zweiten Kopfreihe): als Punkt
    // übernehmen statt als unbekanntes Zeichen
    let dot_like = |x: f64, y: f64, w: f64, h: f64, k: usize, heads: &mut Vec<Head>| -> bool {
        let sil = staff_il(staves, k, x);
        if w > 0.75 * sil || h > 0.75 * sil {
            return false;
        }
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let cand = heads
            .iter()
            .enumerate()
            .filter(|(_, hd)| hd.staff == k && cx - hd.x > 0.4 * sil && cx - hd.x < 2.6 * sil && (hd.y - cy).abs() < 0.9 * sil)
            .min_by(|a, b| ((a.1.y - cy).abs()).total_cmp(&(b.1.y - cy).abs()))
            .map(|(i, _)| i);
        let Some(i) = cand else { return false };
        let chord_dotted = heads[i].dot || heads[i].stem.is_some_and(|s| heads.iter().any(|o| o.stem == Some(s) && o.dot));
        if chord_dotted {
            heads[i].dot = true;
        }
        chord_dotted
    };
    let mut unknown = unknown;
    unknown.retain(|&(x, y, w, h, k, _)| {
        if dot_like(x, y, w, h, k, &mut heads) {
            overlay.push(sym("augmentation-dot", "AUGMENTATION_DOT", "dots", x, y, w, h, 0.8, k));
            false
        } else {
            true
        }
    });

    // Unerklärte Tinte: alles, was erkannt wurde, als Maske abziehen. Reste ab etwa einem halben
    // Notenkopf, die zu nichts gehören (auch wenn sie an einer erkannten Note hängen), werden
    // gemeldet – oder als Kopf übernommen, wenn das Notenmodell dort sicher einen sieht.
    {
        let (wd, ht) = (clean.width as usize, clean.height as usize);
        let mut mask = vec![false; wd * ht];
        let stamp_rect = |x0: f64, y0: f64, x1: f64, y1: f64, mask: &mut Vec<bool>| {
            let (a, b) = ((x0.floor().max(0.0)) as usize, (x1.ceil().max(0.0) as usize).min(wd.saturating_sub(1)));
            let (c, d) = ((y0.floor().max(0.0)) as usize, (y1.ceil().max(0.0) as usize).min(ht.saturating_sub(1)));
            for yy in c..=d {
                for xx in a..=b {
                    mask[yy * wd + xx] = true;
                }
            }
        };
        let m = 0.15 * il;
        for o in overlay.iter().filter(|o| o.kind != "unknown" && o.kind != "slur") {
            stamp_rect(o.x - m, o.y - m, o.x + o.w + m, o.y + o.h + m, &mut mask);
        }
        for st in &stems {
            stamp_rect(st.x - 0.2 * il, st.y0 - m, st.x + 0.2 * il, st.y1 + m, &mut mask);
        }
        for h in &heads {
            let sil = staff_il(staves, h.staff, h.x);
            stamp_rect(h.x - 0.8 * sil, h.y - 0.62 * sil, h.x + 0.8 * sil, h.y + 0.62 * sil, &mut mask);
        }
        for &(x, y, w, h, _, _) in &unknown {
            stamp_rect(x - m, y - m, x + w + m, y + h + m, &mut mask);
        }
        // Balken: Band zwischen den Halsenden benachbarter Hälse mit Balken (auch Teilbalken)
        {
            let mut bs: Vec<&Stem> = stems.iter().filter(|st| st.beamed || st.flags > 0).collect();
            bs.sort_by(|a, b| a.x.total_cmp(&b.x));
            for (ai, a) in bs.iter().enumerate() {
                let tip_a = if a.up { a.y0 } else { a.y1 };
                let depth = (a.flags.max(1) as f64) * 0.8 * il + 0.3 * il;
                // Teilbalken/Fähnchen am Hals selbst
                let dir = if a.up { 1.0 } else { -1.0 };
                let (ya, yb) = if a.up { (tip_a - 0.3 * il, tip_a + depth) } else { (tip_a - depth, tip_a + 0.3 * il) };
                stamp_rect(a.x - 1.4 * il, ya, a.x + 1.4 * il, yb, &mut mask);
                for b in bs.iter().skip(ai + 1).take(3) {
                    if b.x - a.x > 6.0 * il || b.up != a.up {
                        break;
                    }
                    let tip_b = if b.up { b.y0 } else { b.y1 };
                    let n = ((b.x - a.x) / (0.25 * il)).ceil().max(1.0) as usize;
                    for i in 0..=n {
                        let t = i as f64 / n as f64;
                        let x = a.x + t * (b.x - a.x);
                        let y = tip_a + t * (tip_b - tip_a);
                        let (y0, y1) = if dir > 0.0 { (y - 0.3 * il, y + depth) } else { (y - depth, y + 0.3 * il) };
                        stamp_rect(x - 0.15 * il, y0, x + 0.15 * il, y1, &mut mask);
                    }
                }
            }
        }
        // Bögen als Linie mit Rand
        for c in &curves {
            let (_, by, _, bh) = c.bbox;
            let apex = if c.above { by } else { by + bh };
            let (mx, cy) = ((c.x0 + c.x1) / 2.0, 2.0 * apex - (c.y0 + c.y1) / 2.0);
            for i in 0..=40 {
                let t = i as f64 / 40.0;
                let px = (1.0 - t) * (1.0 - t) * c.x0 + 2.0 * (1.0 - t) * t * mx + t * t * c.x1;
                let py = (1.0 - t) * (1.0 - t) * c.y0 + 2.0 * (1.0 - t) * t * cy + t * t * c.y1;
                stamp_rect(px - 0.3 * il, py - 0.3 * il, px + 0.3 * il, py + 0.3 * il, &mut mask);
            }
        }
        let mut res = Binary { width: clean.width, height: clean.height, data: vec![false; wd * ht] };
        for st in staves.iter() {
            // nur im Notensystem und knapp darum (Ziffern, Text darunter/darüber nicht)
            let y0 = (st.top - 1.2 * il).max(0.0) as usize;
            let y1 = ((st.bottom + 1.2 * il) as usize).min(ht - 1);
            let x0 = (st.left.max(0.0)) as usize;
            let x1 = (st.right as usize).min(wd - 1);
            for yy in y0..=y1 {
                for xx in x0..=x1 {
                    let i = yy * wd + xx;
                    if clean.data[i] && !mask[i] {
                        res.data[i] = true;
                    }
                }
            }
        }
        let (_, comps) = components(&res, true);
        let min_area = 0.3 * il * il;
        for c in comps.iter().filter(|c| c.area as f64 >= min_area && (c.w().max(c.h()) as f64) >= 0.5 * il) {
            let (x, y, w, h) = (c.x0 as f64, c.y0 as f64, c.w() as f64, c.h() as f64);
            let Some(k) = staff_of(x + w / 2.0, y + h / 2.0) else { continue };
            // sehr lange dünne Reste (Bogen, Linienrest, Text am Rand) nicht melden
            // sehr flache lange Stücke: Rest einer Notenlinie
            if w > 6.0 * il || h > 6.0 * il || (c.area as f64) < 0.15 * w * h || (h < 0.35 * il && w > 2.0 * il) {
                continue;
            }
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            if corr.iter().any(|(r, hn)| hn.explains() && inside(r, cx, cy)) {
                continue;
            }
            // flacher Rest zwischen zwei Halsenden: Balken(stück) – gehört zu den Noten
            if h <= 1.3 * il && w >= 0.8 * il {
                let tip_near = |xx: f64| {
                    stems.iter().any(|st| {
                        let tip = if st.up { st.y0 } else { st.y1 };
                        (st.x - xx).abs() < 0.9 * il && tip > y - 1.2 * il && tip < y + h + 1.2 * il
                    })
                };
                if tip_near(x) || tip_near(x + w) {
                    continue;
                }
                // Mittelstück eines Balkens: links und rechts je ein Hals gleicher Richtung,
                // dessen Ende auf Höhe des Rests liegt
                let tip_at = |st: &&Stem| {
                    let tip = if st.up { st.y0 } else { st.y1 };
                    tip > y - 1.2 * il && tip < y + h + 1.2 * il
                };
                let left = stems.iter().filter(|st| st.x <= x + 0.3 * il && x - st.x < 6.0 * il).filter(tip_at).map(|st| st.up).collect::<Vec<_>>();
                let right = stems.iter().filter(|st| st.x >= x + w - 0.3 * il && st.x - (x + w) < 6.0 * il).filter(tip_at).map(|st| st.up).collect::<Vec<_>>();
                if left.iter().any(|u| right.contains(u)) {
                    continue;
                }
            }
            if dot_like(x, y, w, h, k, &mut heads) {
                continue;
            }
            // Striche einer Doppelganzen (‖▭‖), deren Kopf schon erkannt ist
            if heads.iter().any(|hd| hd.breve && hd.staff == k && (hd.x - cx).abs() < 1.3 * il && (hd.y - cy).abs() < 1.2 * il) {
                continue;
            }
            // dünner senkrechter Rest neben einem Kopf: Hals der zweiten Stimme (die Note ist erkannt)
            if w <= 0.45 * il && h >= 1.2 * il && heads.iter().any(|hd| hd.staff == k && ((hd.x - 0.6 * il - x).abs() < 0.5 * il || (hd.x + 0.6 * il - x).abs() < 0.5 * il) && hd.y >= y - 1.0 * il && hd.y <= y + h + 1.0 * il) {
                continue;
            }
            if gray.is_some() {
                if joins_accidental(&mut overlay, staves, (x, y, w, h), k) || accidental_from_blob(&dets, staves, &mut heads, &mut overlay, (x, y, w, h), k) {
                    continue;
                }
            }
            if let Some((kind, shape, cat, p)) = explain_blob(&dets, &staves[k], (x, y, w, h), il) {
                overlay.push(sym(kind, &shape, cat, x, y, w, h, p, k));
                continue;
            }
            if let Some(cls) = figure_like(&clean, &heads, (x, y, w, h), k, None, il) {
                overlay.push(sym("figure", &format!("FIGURE_{}", cls.to_uppercase()), "accidentals", x, y, w, h, 0.6, k));
                continue;
            }
            if std::env::var("OMR_UNKNOWN").is_ok() {
                eprintln!("Unerklärt {x:.0},{y:.0} {w:.0}x{h:.0} Zeile {k}");
            }
            overlay.push(sym("ink", "INK", "other", x - 0.2 * il, y - 0.2 * il, w + 0.4 * il, h + 0.4 * il, 0.0, k));
        }
    }
    // Köpfe, die das Erkennungsmodell sieht, die aber fehlen (z. B. Akkordtöne): nur vormerken –
    // eingebaut werden sie als Korrektur, wenn dadurch kein Takt schlechter wird (Sitzung)
    let det_heads: Vec<(f64, f64, usize, bool)> = dets
        .iter()
        .filter(|d| matches!(d.class, "head_filled" | "head_half" | "head_whole") && d.prob >= 0.5 && d.w * d.h > 0.9 * staff_il(staves, d.staff, d.x).powi(2) && d.x > headers[d.staff].end + 0.3 * il)
        .filter(|d| {
            let sil = staff_il(staves, d.staff, d.x);
            !heads.iter().any(|hd| hd.staff == d.staff && (hd.x - d.x).abs() < 0.8 * sil && (hd.y - d.y).abs() < 0.45 * sil)
                && !dets.iter().any(|o| o.is_accidental() && o.prob > d.prob && o.contains(d.x, d.y, 0.0))
                && !corr.iter().any(|(r, _)| inside(r, d.x, d.y))
        })
        .map(|d| (d.x, d.y, d.staff, d.class != "head_filled"))
        .collect();
    snap_to_det(&mut heads, &dets, staves, il);
    snap_to_ledgers(&mut heads, bin, staves);
    // Triolenziffern: beide Nachbarzeilen sehen dieselbe
    let mut tuplets: Vec<(f64, f64)> = Vec::new();
    for d in dets.iter().filter(|d| d.class == "tuplet" && d.prob >= 0.35) {
        if !tuplets.iter().any(|t| (t.0 - d.x).abs() < il && (t.1 - d.y).abs() < il) {
            tuplets.push((d.x, d.y));
            overlay.push(sym("tuplet", "TUPLET_THREE", "expression", d.x - d.w / 2.0, d.y - d.h / 2.0, d.w, d.h, d.prob as f64, d.staff));
        }
    }
    let ottavas = find_ottavas(&dets, bin, &bcomps, staves, &headers, &mut overlay);
    find_key_changes(&mut headers, &dets, &heads, &barlines, staves, &mut overlay);
    assign_accidentals(&mut heads, &dets, &headers, staves, il);
    PageSymbols { brackets, headers, heads, stems, rests, barlines, bar_groups, similes, nav, overlay, curves, meters, marks, det_heads, ottavas, tuplets }
    })
}

/// Eckige und geschweifte Klammern links vor den Notenzeilen. Sie gruppieren Zeilen zu Systemen,
/// auch wenn die Taktstriche nicht durchgezogen sind (Chor, Orchester).
fn find_brackets(comps: &[Comp], lab: &[u32], lw: usize, staves: &[Staff], il: f64, overlay: &mut Vec<Symbol>) -> Vec<(usize, usize, &'static str)> {
    let mut out = Vec::new();
    if staves.len() < 2 {
        return out;
    }
    let staff_at = |y: f64, top: bool| -> Option<usize> {
        if top {
            staves.iter().position(|s| (s.top - y).abs() < 2.5 * il)
        } else {
            staves.iter().rposition(|s| (s.bottom - y).abs() < 2.5 * il)
        }
    };
    for (ci, c) in comps.iter().enumerate() {
        let (x0, x1, y0, y1) = (c.x0 as f64, c.x1 as f64, c.y0 as f64, c.y1 as f64);
        let h = y1 - y0;
        if h < 3.5 * il || c.w() as f64 > 2.5 * il || c.w() as f64 > h * 0.3 {
            continue;
        }
        // links von den Notenzeilen
        if !staves.iter().any(|s| x1 <= s.left + 1.4 * il && x0 >= s.left - 3.5 * il && x0 < s.left && y0 < s.bottom && y1 > s.top) {
            continue;
        }
        // Zeilenprofil: Breite und Mitte der Schwärzung je Zeile
        let id = ci as u32 + 1;
        let mut rows: Vec<(f64, f64, f64)> = Vec::new(); // y, Breite, Mitte
        for y in c.y0..=c.y1 {
            let (mut n, mut sx) = (0.0, 0.0);
            for x in c.x0..=c.x1 {
                if lab[y as usize * lw + x as usize] == id {
                    n += 1.0;
                    sx += x as f64;
                }
            }
            if n > 0.0 {
                rows.push((y as f64, n, sx / n));
            }
        }
        // Form: Akkolade = gebogen (Mitte wandert), an den Enden spitz; eckige Klammer = gerader,
        // dicker Balken mit Haken; Systemlinie = dünner gerader Strich
        let n = rows.len();
        let mid = &rows[n / 10..n - n / 10];
        let cmin = mid.iter().map(|r| r.2).fold(f64::MAX, f64::min);
        let cmax = mid.iter().map(|r| r.2).fold(f64::MIN, f64::max);
        let mut ws: Vec<f64> = mid.iter().map(|r| r.1).collect();
        ws.sort_by(f64::total_cmp);
        let wmed = ws[ws.len() / 2];
        let wmax = ws.last().copied().unwrap_or(0.0);
        let ends = rows[..n / 12 + 1].iter().chain(rows[n - n / 12 - 1..].iter()).map(|r| r.1).fold(0.0, f64::max);
        if std::env::var("OMR_BRACKET").is_ok() {
            eprintln!("   Mitte wandert {:.2} LA, Breite median {:.2} max {:.2} Enden {:.2}", (cmax - cmin) / il, wmed / il, wmax / il, ends / il);
        }
        let brace = cmax - cmin > 0.35 * il && wmax >= 0.3 * il && ends < 0.6 * wmax;
        if brace {
            if let (Some(f), Some(l)) = (staff_at(y0, true), staff_at(y1, false)) {
                if l > f {
                    overlay.push(sym("brace", "BRACE", "barlines", x0, y0, c.w() as f64, h, 0.75, f));
                    out.push((f, l, "brace"));
                }
            }
            continue;
        }
        let thick: Vec<&(f64, f64, f64)> = rows.iter().filter(|r| r.1 >= 0.45 * il).collect();
        let thin_line = rows.iter().filter(|r| r.1 < 0.45 * il).count() as f64 > 0.3 * n as f64;
        if thin_line {
            if let (Some(f), Some(l)) = (staff_at(y0, true), staff_at(y1, false)) {
                if l > f {
                    out.push((f, l, "line"));
                }
            }
        }
        if thick.len() as f64 >= 2.5 * il {
            // längster zusammenhängender dicker Abschnitt (Lücken bis 0,5 LA) = Klammerbalken
            let mut best: (f64, f64) = (0.0, 0.0);
            let mut cur: (f64, f64) = (thick[0].0, thick[0].0);
            for w in thick.windows(2) {
                if w[1].0 - w[0].0 <= 0.5 * il {
                    cur.1 = w[1].0;
                } else {
                    cur = (w[1].0, w[1].0);
                }
                if cur.1 - cur.0 > best.1 - best.0 {
                    best = cur;
                }
            }
            if best.1 - best.0 >= 2.5 * il {
                if let (Some(f), Some(l)) = (staff_at(best.0, true), staff_at(best.1, false)) {
                    if l > f {
                        overlay.push(sym("bracket", "BRACKET", "barlines", x0, best.0, c.w() as f64, best.1 - best.0, 0.75, f));
                        out.push((f, l, "bracket"));
                    }
                }
            }
        }
    }
    out
}

/// Vorzeichen der Bezifferung (alte Choralbücher): kleines ♮/♯/♭ über oder unter einer Note, nicht
/// links davon – gehört nicht zur Tonhöhe, ist aber kein Fehler. `guess`: schwache Vermutung eines
/// Modells (die kleine Schrift kennt es kaum), sonst entscheidet die Form.
fn figure_like(clean: &Binary, heads: &[Head], (x, y, w, h): (f64, f64, f64, f64), k: usize, guess: Option<&'static str>, il: f64) -> Option<&'static str> {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let small = h >= 1.0 * il && h <= 2.5 * il && w >= 0.3 * il && w <= 1.4 * il;
    if !small || !heads.iter().any(|hd| hd.staff == k && (hd.x - cx).abs() < 1.3 * il && (hd.y - cy).abs() > 0.9 * il && (hd.y - cy).abs() < 3.5 * il) {
        return None;
    }
    guess.or_else(|| {
        classify_acc(clean, x, y, x + w, y + h, il).map(|a| match a {
            Acc::Sharp | Acc::DoubleSharp => "sharp",
            Acc::Flat | Acc::DoubleFlat => "flat",
            Acc::Natural => "natural",
        })
    })
}

/// Fähnchenzahl nach dem Notenmodell, über die Köpfe am Hals gemittelt.
fn mean_flags(st: &Stem, guess: &[crate::notes::NoteGuess]) -> Option<(usize, f32)> {
    let mut avg = [0f32; 4];
    for &j in &st.heads {
        for (k, v) in guess.get(j)?.flags.iter().enumerate() {
            avg[k] += v / st.heads.len() as f32;
        }
    }
    avg.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).filter(|b| b.1 > 0.0)
}

/// Balken-/Fähnchenzahl je Hals abstimmen: Zählregel, Notenmodell und Erkennungsmodell, die beiden
/// Modelle nach ihrer Sicherheit gewichtet (auf echten Scans verzählt sich die Regel oft).
fn vote_flags(stems: &mut [Stem], heads: &[Head], rule: &[(f64, f64, u8)], notes: &[Option<(usize, f32)>], dets: &[crate::detect::Det], il: f64) {
    let w: Vec<f32> = std::env::var("OMR_VOTE").unwrap_or("0.6,1.0,0.7".into()).split(',').filter_map(|v| v.parse().ok()).collect();
    if w.len() != 3 {
        return;
    }
    for st in stems.iter_mut() {
        if st.heads.is_empty() || st.heads.iter().any(|&j| !heads[j].filled || heads[j].forced.is_some()) {
            continue;
        }
        let Some(i) = rule.iter().position(|r| r.0 == st.x && r.1 == st.y0) else { continue };
        let mut v = [0f32; 4];
        v[rule[i].2.min(3) as usize] += w[0];
        if let Some((n, p)) = notes[i] {
            v[n] += w[1] * p;
        }
        let d = dets
            .iter()
            .filter(|d| (d.x - st.x).abs() < 0.4 * il && (d.y + d.h / 2.0).min(st.y1) - (d.y - d.h / 2.0).max(st.y0) > 0.5 * (st.y1 - st.y0))
            .filter_map(|d| d.stem_beams().map(|n| (n, d.prob)))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        // Hals ohne Balken: Fähnchen meldet das Modell als eigenes Zeichen am Halsende
        let tip = if st.up { st.y0 } else { st.y1 };
        let flag = dets
            .iter()
            .filter(|f| f.class.starts_with("flag") && f.prob >= 0.35 && f.x - st.x > -0.3 * il && f.x - st.x < 1.3 * il && (f.y - tip).abs() < 0.5 * f.h + 0.8 * il)
            .max_by(|a, b| a.prob.total_cmp(&b.prob))
            .map(|f| (match f.class { "flag8" => 1, "flag16" => 2, _ => 3 }, f.prob));
        let d = match (d, flag) {
            (Some((0, _)) | None, Some(f)) => Some(f),
            _ => d,
        };
        if let Some((n, p)) = d {
            v[n] += w[2] * p;
        }
        // weniger als gezählt nur bei großer Einigkeit: den Balkenstummel (Achtel + Sechzehntel)
        // übersehen beide Modelle leicht
        let r = rule[i].2.min(3) as usize;
        let low = std::env::var("OMR_VOTE_LOW").ok().and_then(|x| x.parse().ok()).unwrap_or(0.6f32);
        let best = (0..4).max_by(|&a, &b| (v[a] - if a < r && a > 0 { low } else { 0.0 }).total_cmp(&(v[b] - if b < r && b > 0 { low } else { 0.0 }))).unwrap_or(0);
        st.flags = if best == 3 && rule[i].2 > 3 { rule[i].2 } else { best as u8 };
    }
}

/// Taktstriche aus Bruchstücken → (x in der Mitte, erste, letzte Zeile, Neigung in Pixeln über die Höhe).
fn broken_bars(bin: &Binary, segs: &[Seg], staves: &[Staff], il: f64) -> Vec<(f64, usize, usize, f64)> {
    // Zeilenbereiche, die irgendwo ein durchgehender Strich verbindet
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for sg in segs.iter().filter(|g| g.y1 - g.y0 >= 7.0 * il) {
        let at = |l: usize, y: f64| (0..staves.len()).find(|&k| (line_y(&staves[k], l, sg.x) - y).abs() < 0.6 * il && sg.x > staves[k].left - 1.5 * il && sg.x < staves[k].right + 1.5 * il);
        if let (Some(a), Some(z)) = (at(0, sg.y0), at(4, sg.y1)) {
            if z > a && !spans.contains(&(a, z)) {
                spans.push((a, z));
            }
        }
    }
    let all = spans.clone();
    spans.retain(|s| !all.iter().any(|o| o != s && o.0 <= s.0 && o.1 >= s.1));
    let ink = |x: f64, y: f64| {
        let r = (0.08 * il).ceil() as i32;
        y >= 0.0 && (y as u32) < bin.height && (-r..=r).any(|d| x + d as f64 >= 0.0 && ((x + d as f64) as u32) < bin.width && bin.get((x + d as f64) as u32, y as u32))
    };
    let mut out: Vec<(f64, usize, usize, f64, f64)> = Vec::new();
    for &(a, z) in &spans {
        let (left, right) = ((a..=z).map(|k| staves[k].left).fold(f64::MIN, f64::max), (a..=z).map(|k| staves[k].right).fold(f64::MAX, f64::min));
        for sg in segs {
            let (t, b) = (line_y(&staves[a], 0, sg.x), line_y(&staves[z], 4, sg.x));
            // Anfang: ein Stück durch eine ganze Zeile hindurch
            let through = (a..=z).any(|k| sg.y0 < line_y(&staves[k], 0, sg.x) + 0.4 * il && sg.y1 > line_y(&staves[k], 4, sg.x) - 0.4 * il);
            if !through || sg.x < left + il || sg.x > right + 0.5 * il || sg.y0 < t - 0.8 * il || sg.y1 > b + 0.8 * il || sg.width > 0.6 * il || (sg.y0 - t).abs() < 0.6 * il && (sg.y1 - b).abs() < 0.6 * il {
                continue;
            }
            let mid = (sg.y0 + sg.y1) / 2.0;
            let mut best: Option<(f64, f64, f64)> = None;
            for ti in -4..=4 {
                let tilt = ti as f64 * 0.12 * il;
                let x0 = sg.x - tilt * ((mid - t) / (b - t) - 0.5);
                let share = |y0: f64, y1: f64| -> f64 {
                    let (mut n, mut h, mut y) = (0, 0, y0);
                    while y < y1 {
                        n += 1;
                        h += ink(x0 + tilt * ((y - t) / (b - t) - 0.5), y) as usize;
                        y += 1.0;
                    }
                    h as f64 / n.max(1) as f64
                };
                let whole = share(t, b);
                if whole < 0.8 || best.is_some_and(|q| q.2 >= whole) {
                    continue;
                }
                let ok = (a..=z).all(|k| share(line_y(&staves[k], 0, x0), line_y(&staves[k], 4, x0)) >= 0.65) && (a..z).all(|k| share(line_y(&staves[k], 4, x0), line_y(&staves[k + 1], 0, x0)) >= 0.5);
                if ok {
                    best = Some((x0, tilt, whole));
                }
            }
            if let Some((x, tilt, w)) = best {
                match out.iter_mut().find(|o| (o.0 - x).abs() < 0.8 * il && o.1 == a && o.2 == z) {
                    Some(o) if o.4 < w => *o = (x, a, z, tilt, w),
                    Some(_) => {}
                    None => out.push((x, a, z, tilt, w)),
                }
            }
        }
    }
    // ein ganzer Strich an derselben Stelle: nichts zu tun
    out.retain(|o| !segs.iter().any(|g| (g.x - o.0).abs() < 0.8 * il && (g.y0 - line_y(&staves[o.1], 0, g.x)).abs() < 0.6 * il && (g.y1 - line_y(&staves[o.2], 4, g.x)).abs() < 0.6 * il));
    out.into_iter().map(|o| (o.0, o.1, o.2, o.3)).collect()
}

/// Köpfe außerhalb der Notenzeile: Die Stufe zählt sich an den Hilfslinien ab, nicht am Abstand – alte
/// Stiche setzen die Hilfslinien weiter auseinander als die Notenlinien.
fn snap_to_ledgers(heads: &mut [Head], bin: &Binary, staves: &[Staff]) {
    if std::env::var("OMR_LEDGER").as_deref() == Ok("0") {
        return;
    }
    // Lage der Hilfslinien auf dieser Seite, in Linienabständen vom Rand: erste, weitere Abstände
    let (mut firsts, mut steps): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let mut open: Vec<(usize, f64)> = Vec::new();
    // mehrmals: im Akkord macht erst der eine Kopf dem anderen Platz
    for i in (0..3).flat_map(|_| 0..heads.len()).collect::<Vec<_>>() {
        let h = &heads[i];
        if h.conf >= 1.0 || h.forced.is_some() || (-1..=9).contains(&h.steps) || h.steps.abs() > 20 {
            continue;
        }
        let st = &staves[h.staff];
        let il = staff_il(staves, h.staff, h.x);
        let above = h.steps > 4;
        let (edge, dir) = if above { (line_y(st, 0, h.x), -1.0) } else { (line_y(st, 4, h.x), 1.0) };
        let far = (h.y - edge) * dir;
        // Zeilen vom Rand der Notenzeile nach außen: Tinte links oder rechts neben dem Kopf
        let half = if h.small { 0.45 } else { 0.62 };
        let n = ((far + 0.45 * il).max(0.0)) as usize;
        let mut row = vec![false; n + 1];
        for (r, v) in row.iter_mut().enumerate() {
            let y = edge + dir * r as f64;
            *v = [-1.0, 1.0].iter().any(|sd| {
                let (mut on, mut all) = (0, 0);
                let mut dx = (half + 0.08) * il;
                while dx <= (half + 0.32) * il {
                    let (px, py) = (h.x + sd * dx, y);
                    all += 1;
                    on += (px >= 0.0 && py >= 0.0 && bin.get(px as u32, py as u32)) as i32;
                    dx += 1.0;
                }
                on * 10 >= all * 7
            });
        }
        // dünne Striche herausgreifen, der Reihe nach im Abstand von etwa einem Linienabstand
        let mut marks: Vec<f64> = Vec::new();
        let mut r = (0.3 * il) as usize;
        let mut last = 0.0;
        let mut fine = true;
        while r <= n {
            if !row[r] {
                r += 1;
                continue;
            }
            let a = r;
            while r <= n && row[r] {
                r += 1;
            }
            let (c, w) = ((a + r - 1) as f64 / 2.0, (r - a) as f64);
            if w > 0.6 * il || c - last < 0.7 * il || c - last > 1.5 * il {
                fine = false;
                break;
            }
            marks.push(c);
            last = c;
        }
        if std::env::var("OMR_LEDGER").as_deref() == Ok("2") {
            eprintln!("Hilfslinien x {:.0} y {:.0} Stufe {} Abstand {:.2} Striche {:?} {fine}", h.x, h.y, h.steps, far / il, marks.iter().map(|m| (m / il * 100.0).round() / 100.0).collect::<Vec<_>>());
        }
        if !fine || marks.is_empty() {
            open.push((i, far / il));
            continue;
        }
        firsts.push(marks[0] / il);
        steps.extend(marks.windows(2).map(|w| (w[1] - w[0]) / il));
        let d = (far - last) / il;
        let k = 2 * marks.len() as i32 + if d.abs() < 0.3 { 0 } else if (0.3..0.95).contains(&d) { 1 } else { continue };
        let s = if above { 8 + k } else { -k };
        if (s - h.steps).abs() != 1 {
            continue;
        }
        let taken = heads.iter().enumerate().any(|(j, o)| j != i && o.staff == h.staff && o.steps == s && (o.x - h.x).abs() < 1.2 * il);
        if !taken {
            heads[i].steps = s;
        }
    }
    // Wo die Hilfslinien nicht einzeln zu erkennen sind: nach ihrer üblichen Lage auf der Seite
    if firsts.len() < 9 {
        return;
    }
    firsts.sort_by(f64::total_cmp);
    steps.sort_by(f64::total_cmp);
    let first = firsts[firsts.len() / 2];
    let next = if steps.len() >= 6 { steps[steps.len() / 2] } else { 1.03 };
    if first < 1.08 {
        return;
    }
    open.sort_by(|a, b| a.0.cmp(&b.0));
    open.dedup_by_key(|o| o.0);
    for (i, far) in open.into_iter() {
        let h = &heads[i];
        // Stufe über der Randlinie → erwarteter Abstand
        let at = |k: i32| -> f64 {
            let line = |n: i32| if n == 0 { 0.0 } else { first + (n - 1) as f64 * next };
            if k % 2 == 0 { line(k / 2) } else { (line(k / 2) + line(k / 2 + 1)) / 2.0 }
        };
        let Some(k) = (0..24).min_by(|&a, &b| (at(a) - far).abs().total_cmp(&(at(b) - far).abs())) else { continue };
        let s = if h.steps > 4 { 8 + k } else { -k };
        if (s - h.steps).abs() == 1 && !heads.iter().enumerate().any(|(j, o)| j != i && o.staff == h.staff && o.steps == s && (o.x - h.x).abs() < 1.2 * staff_il(staves, h.staff, h.x)) {
            if std::env::var("OMR_LEDGER").as_deref() == Ok("2") {
                eprintln!("Hilfslinien üblich {first:.2}+{next:.2}: x {:.0} y {:.0} {} → {s}", h.x, h.y, h.steps);
            }
            heads[i].steps = s;
        }
    }
}

/// Anteil der Hilfslinien, die zwischen Notenzeile und Kopf (Stufe `steps`) wirklich da sind.
fn ledger_share(bin: &Binary, st: &Staff, x: f64, steps: i32, il: f64) -> f64 {
    let (b, t) = (line_y(st, 4, x), line_y(st, 0, x));
    let half = (b - t) / 8.0;
    let lines: Vec<i32> = if steps < 0 { (steps..0).filter(|v| v % 2 == 0).collect() } else { (9..=steps).filter(|v| v % 2 == 0).collect() };
    if lines.is_empty() {
        return 1.0;
    }
    let ok = lines
        .iter()
        .filter(|&&l| {
            let y = b - l as f64 * half;
            // auf Höhe des Kopfes selbst ragt die Hilfslinie links und rechts heraus
            let xs: Vec<f64> = if (l - steps).abs() <= 1 { vec![-0.8, -0.75, 0.75, 0.8] } else { vec![-0.5, -0.3, -0.15, 0.15, 0.3, 0.5] };
            let n = xs
                .iter()
                .filter(|&&dx| {
                    let r = (0.16 * il).ceil() as i32;
                    (-r..=r).any(|d| {
                        let (px, py) = (x + dx * il, y + d as f64);
                        px >= 0.0 && py >= 0.0 && (px as u32) < bin.width && (py as u32) < bin.height && bin.get(px as u32, py as u32)
                    })
                })
                .count();
            n * 2 >= xs.len()
        })
        .count();
    ok as f64 / lines.len() as f64
}

/// Vorzeichenfolgen, die beim Wechsel von Tonart `old` nach `new` hinter dem Taktstrich stehen können:
/// (Zeichen, Stufe über der untersten Linie).
fn key_change_signs(old: i32, new: i32, clef: Clef) -> Vec<Vec<(char, i32)>> {
    let signs = |k: i32| -> Vec<(char, i32)> { clef.key_places(k < 0)[..(k.unsigned_abs() as usize).min(7)].iter().map(|&p| (if k < 0 { 'b' } else { '#' }, p)).collect() };
    let nat = |v: &[(char, i32)]| -> Vec<(char, i32)> { v.iter().map(|s| ('n', s.1)).collect() };
    let (o, n) = (signs(old), signs(new));
    let mut out = vec![[nat(&o), n.clone()].concat()];
    if !n.is_empty() {
        out.push(n.clone());
    }
    if old * new > 0 && n.len() < o.len() {
        // nur die weggefallenen auflösen, vor oder hinter den bleibenden
        let gone = nat(&o[n.len()..]);
        out.push([gone.clone(), n.clone()].concat());
        out.push([n, gone.clone()].concat());
        out.push(gone);
    }
    out
}

/// Wie weit weicht die gelesene Folge von der erwarteten ab? (Zeichen, Stufe) – die Stufe zählt mehr als
/// die Art, denn ♮ und ♯ werden in alten Drucken leicht verwechselt.
fn sign_distance(seen: &[(char, f64)], want: &[(char, i32)]) -> f64 {
    let (n, m) = (seen.len(), want.len());
    let mut dp = vec![vec![0.0f64; m + 1]; n + 1];
    for i in 0..=n {
        for j in 0..=m {
            if i == 0 && j == 0 {
                continue;
            }
            let mut v = f64::MAX;
            if i > 0 {
                v = v.min(dp[i - 1][j] + 1.0);
            }
            if j > 0 {
                v = v.min(dp[i][j - 1] + 1.0);
            }
            if i > 0 && j > 0 {
                let dy = (seen[i - 1].1 - want[j - 1].1 as f64).abs();
                let kind = match (seen[i - 1].0, want[j - 1].0) {
                    (a, b) if a == b => 0.0,
                    ('b', '#') | ('#', 'b') => 0.6,
                    _ => 0.35,
                };
                v = v.min(dp[i - 1][j - 1] + kind + ((dy - 0.7).max(0.0) * 1.2).min(1.4));
            }
            dp[i][j] = v;
        }
    }
    dp[n][m]
}

/// Tonartwechsel mitten in der Zeile: Direkt hinter einem Taktstrich steht in allen Zeilen des Systems
/// eine Vorzeichenfolge, die zu einem Wechsel passt (♮ für die alte, ♯/♭ für die neue Tonart). Alle Zeilen
/// entscheiden gemeinsam; ein einzelnes Vorzeichen vor einer Note zählt nicht.
fn find_key_changes(headers: &mut [StaffHeader], dets: &[crate::detect::Det], heads: &[Head], barlines: &[Barline], staves: &[Staff], overlay: &mut Vec<Symbol>) {
    let dbg = std::env::var("OMR_KEY").is_ok();
    // Vorzeichen, die wirklich vor einer Note stehen, und Köpfe, die in Wahrheit Teil eines Vorzeichens sind
    let real_head = |h: &&Head| !dets.iter().any(|d| d.is_accidental() && d.prob >= 0.4 && d.contains(h.x, h.y, 0.0));
    let run_at = |k: usize, bx: f64| -> Vec<&crate::detect::Det> {
        let sil = staff_il(staves, k, bx);
        let mut ds: Vec<&crate::detect::Det> = dets.iter().filter(|d| d.staff == k && matches!(d.class, "flat" | "sharp" | "natural") && d.x > bx && d.x < bx + 16.0 * sil && d.y > line_y(&staves[k], 0, d.x) - 1.5 * sil && d.y < line_y(&staves[k], 4, d.x) + 1.0 * sil).collect();
        ds.sort_by(|a, b| b.prob.total_cmp(&a.prob));
        let mut keep: Vec<&crate::detect::Det> = Vec::new();
        for d in ds {
            if !keep.iter().any(|p| (p.x - d.x).abs() < 0.45 * sil) {
                keep.push(d);
            }
        }
        keep.sort_by(|a, b| a.x.total_cmp(&b.x));
        // erste Note dahinter (sicherer Kopf, der nicht auf einem Vorzeichen sitzt)
        let stop = dets.iter().filter(|h| h.staff == k && h.x > bx && h.class.starts_with("head_") && h.prob >= 0.6 && !keep.iter().any(|a| a.contains(h.x, h.y, 0.1 * sil))).map(|h| h.x).fold(f64::MAX, f64::min);
        let mut run: Vec<&crate::detect::Det> = Vec::new();
        let mut last = bx;
        for d in keep {
            if d.x - last > if run.is_empty() { 3.2 } else { 2.0 } * sil || d.x > stop - 0.5 * sil {
                break;
            }
            run.push(d);
            last = d.x;
        }
        // das letzte steht dicht vor einer Note auf seiner Höhe: gehört zu ihr
        while let Some(l) = run.last().filter(|_| run.len() < 4) {
            let y = if l.class == "flat" { l.y + 0.22 * l.h } else { l.y };
            if heads.iter().filter(real_head).any(|h| h.staff == k && h.x > l.x && h.x < l.x + 2.4 * sil && (h.y - y).abs() < 0.7 * sil) {
                run.pop();
            } else {
                break;
            }
        }
        run
    };
    // Gruppen untereinanderliegender Taktstriche: Zeilen a..=b
    let mut spots: Vec<(f64, Vec<usize>)> = Vec::new();
    let mut xs: Vec<(f64, usize)> = barlines.iter().flat_map(|b| (b.first..=b.last).map(move |k| (b.x, k))).filter(|&(x, k)| x > headers[k].end + 0.5 * staff_il(staves, k, x)).collect();
    xs.sort_by(|a, b| a.1.cmp(&b.1).then(b.0.total_cmp(&a.0)));
    for (x, k) in xs {
        let sil = staff_il(staves, k, x);
        // Doppelstrich: nur der letzte Strich (Reihenfolge von rechts)
        if spots.iter().any(|s| s.1.contains(&k) && s.0 > x - 0.1 && s.0 - x < 1.6 * sil) {
            continue;
        }
        match spots.iter_mut().find(|s| (s.0 - x).abs() < 1.2 * sil && s.1.last().is_some_and(|&l| l + 1 == k && staves[k].top - staves[l].bottom < 14.0 * sil)) {
            Some(s) => s.1.push(k),
            None => spots.push((x, vec![k])),
        }
    }
    spots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut now: Vec<i32> = headers.iter().map(|h| h.key).collect();
    for (bx, ks) in spots {
        let runs: Vec<(usize, Vec<&crate::detect::Det>)> = ks.iter().map(|&k| (k, run_at(k, bx))).collect();
        // ungerade Zahl gemeinsamer Zeilen (z. B. zwei Systeme zusammen) ist unschädlich: Zeilen ohne Folge zählen als Fehler
        let total: usize = runs.iter().map(|r| r.1.len()).sum();
        let filled = runs.iter().filter(|r| !r.1.is_empty()).count();
        if std::env::var("OMR_KEY").as_deref() == Ok("2") {
            eprintln!("  Strich {bx:.0} {:?}", runs.iter().map(|r| (r.0, r.1.iter().map(|d| d.class).collect::<Vec<_>>())).collect::<Vec<_>>());
        }
        if total < 2 || filled * 3 < runs.len() * 2 {
            continue;
        }
        let mut best: Vec<(f64, i32)> = Vec::new();
        for new in -7..=7 {
            let mut cost = 0.0;
            let mut len = 0.0;
            for (k, run) in &runs {
                if new == now[*k] {
                    cost += 99.0;
                }
                let clef = headers[*k].changes.iter().rev().find(|c| c.x() < bx + 3.0 * staff_il(staves, *k, bx)).map_or(headers[*k].clef, |c| c.clef);
                let seen: Vec<(char, f64)> = run
                    .iter()
                    .map(|d| {
                        let y = if d.class == "flat" { d.y + 0.22 * d.h } else { d.y };
                        let (b, t) = (line_y(&staves[*k], 4, d.x), line_y(&staves[*k], 0, d.x));
                        (match d.class { "flat" => 'b', "sharp" => '#', _ => 'n' }, (b - y) / ((b - t) / 8.0))
                    })
                    .collect();
                let opt = key_change_signs(now[*k], new, clef).into_iter().map(|w| (sign_distance(&seen, &w), w.len())).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((c, l)) = opt {
                    cost += c;
                    len += l.max(seen.len()) as f64;
                }
            }
            best.push((cost / f64::max(len, 1.0), new));
        }
        best.sort_by(|a, b| a.0.total_cmp(&b.0));
        if dbg {
            eprintln!("Tonartwechsel? x {bx:.0} Zeilen {ks:?} Zeichen {:?} beste {:?}", runs.iter().map(|r| r.1.len()).collect::<Vec<_>>(), &best[..3]);
        }
        let (c, key) = best[0];
        // wenige Zeichen müssen genau passen
        if c > if total >= 6 { 0.42 } else if total >= 4 { 0.3 } else { 0.1 } || best[1].0 - c < 0.02 {
            continue;
        }
        if dbg {
            eprintln!("Tonartwechsel übernommen: x {bx:.0} Zeilen {ks:?} → {key}");
        }
        for (k, run) in runs {
            now[k] = key;
            let end = run.last().map_or(bx, |l| l.x + 0.5 * l.w);
            headers[k].key_changes.push((bx, end, key));
            for d in run {
                overlay.push(sym("key-alter", &d.class.to_uppercase(), "accidentals", d.x - d.w / 2.0, d.y - d.h / 2.0, d.w, d.h, d.prob as f64, k));
            }
        }
    }
}

/// Vorzeichen eins zu eins zuordnen: jedes vom Erkennungsmodell gesehene ♯/♭/♮ gehört genau dem Kopf
/// rechts daneben auf seiner Höhe. Hat ein Kopf nach der Formregel ein Zeichen, das in Wahrheit
/// einem anderen Ton des Akkords gehört, verliert er es.
fn assign_accidentals(heads: &mut [Head], dets: &[crate::detect::Det], headers: &[StaffHeader], staves: &[Staff], il: f64) {
    let min: f32 = std::env::var("OMR_ACC_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.33);
    let class = |c: &str| match c {
        "flat" => Some(Acc::Flat),
        "sharp" => Some(Acc::Sharp),
        "natural" => Some(Acc::Natural),
        "double_sharp" => Some(Acc::DoubleSharp),
        "double_flat" => Some(Acc::DoubleFlat),
        _ => None,
    };
    let mut ds: Vec<(&crate::detect::Det, Acc)> = dets.iter().filter(|d| d.prob >= min && d.staff < headers.len() && d.x > headers[d.staff].end + 0.2 * il && !headers[d.staff].key_changes.iter().any(|c| d.x > c.0 && d.x <= c.1)).filter_map(|d| class(d.class).map(|a| (d, a))).collect();
    ds.sort_by(|a, b| b.0.prob.total_cmp(&a.0.prob));
    // dieselbe Stelle nur einmal (die sicherste Deutung, auch wenn zwei Zeilen sie sehen)
    let mut marks: Vec<(&crate::detect::Det, Acc)> = Vec::new();
    for (d, a) in ds {
        if !marks.iter().any(|(m, _)| (m.x - d.x).abs() < 0.6 * il && (m.y - d.y).abs() < 0.6 * il) {
            marks.push((d, a));
        }
    }
    let gap: f32 = std::env::var("OMR_ALT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.35);
    let second = |m: &crate::detect::Det, a: Acc| -> Option<Acc> {
        dets.iter()
            .filter(|d| d.prob >= m.prob - gap && (m.x - d.x).abs() < 0.6 * il && (m.y - d.y).abs() < 0.6 * il)
            .filter_map(|d| class(d.class).map(|b| (d.prob, b)))
            .filter(|(_, b)| *b != a)
            .max_by(|x, y| x.0.total_cmp(&y.0))
            .map(|x| x.1)
    };
    let height = |d: &crate::detect::Det| if matches!(d.class, "flat" | "double_flat") { d.y + 0.22 * d.h } else { d.y };
    let mut got: Vec<Option<Acc>> = vec![None; heads.len()];
    let mut alt: Vec<Option<Acc>> = vec![None; heads.len()];
    // vergebene Zeichen (x, y)
    let mut given: Vec<(f64, f64)> = Vec::new();
    for (d, a) in &marks {
        let y = height(d);
        let best = (0..heads.len())
            .filter(|&i| {
                let h = &heads[i];
                let dx = h.x - d.x;
                got[i].is_none() && dx > 0.5 * il && dx < 3.6 * il && (h.y - y).abs() < 0.5 * il && (h.staff == d.staff || (h.y < staves[h.staff].top) || (h.y > staves[h.staff].bottom))
            })
            .min_by(|&i, &j| {
                let f = |h: &Head| (h.x - d.x) + 2.5 * (h.y - y).abs();
                f(&heads[i]).total_cmp(&f(&heads[j]))
            });
        if let Some(i) = best {
            got[i] = Some(*a);
            alt[i] = second(d, *a);
            given.push((d.x, y));
            continue;
        }
        // Kleines Vorzeichen über oder unter der Note (Zusatz des Herausgebers): gilt für die äußerste
        // Note darunter bzw. darüber. Unter einer Basszeile ist es Generalbass und gehört zu keiner Note.
        let st = &staves[d.staff];
        let above = d.y < line_y(st, 0, d.x);
        let below = d.y > line_y(st, 4, d.x);
        if d.h > 2.4 * il || !above && !below || below && headers[d.staff].clef.base() == Clef::Bass {
            continue;
        }
        let col: Vec<usize> = (0..heads.len()).filter(|&i| heads[i].staff == d.staff && (heads[i].x - d.x).abs() < 0.75 * il).collect();
        let outer = if above { col.iter().min_by(|&&i, &&j| heads[i].y.total_cmp(&heads[j].y)) } else { col.iter().max_by(|&&i, &&j| heads[i].y.total_cmp(&heads[j].y)) };
        if let Some(&i) = outer {
            let dist = if above { heads[i].y - d.y } else { d.y - heads[i].y };
            if got[i].is_none() && dist > 1.0 * il && dist < 7.0 * il {
                got[i] = Some(*a);
            }
        }
    }
    for ((h, g), alt) in heads.iter_mut().zip(&got).zip(&alt) {
        if h.conf >= 1.0 || h.forced.is_some() {
            continue;
        }
        match g {
            Some(a) => {
                h.acc = Some(*a);
                h.acc_alt = *alt;
            }
            // was nur die Formregel sieht, zählt nicht (Schnörkel, Triller, Vorzeichen der Tonart)
            None => h.acc = None,
        }
    }
}

/// Sind die gefüllten Köpfe am Hals innen eher hell (Schwärzung innen unter 0,6)? Dann ist es ein
/// Akkord aus hohlen Köpfen, den das Erkennungsmodell teils als gefüllt gelesen hat.
fn hollow_chord(bin: &Binary, clean: &Binary, heads: &[Head], st: &Stem, il: f64) -> bool {
    let filled: Vec<&Head> = st.heads.iter().map(|&j| &heads[j]).filter(|h| h.filled).collect();
    !filled.is_empty() && filled.iter().all(|h| ring_score(bin, clean, h.x, h.y, il).1 < 0.6)
}

/// Schlüssel zu einem Fund: beim C-Schlüssel entscheidet die Linie, auf der er sitzt, und eine kleine 8
/// darunter oder darüber versetzt um eine Oktave.
fn clef_of(d: &crate::detect::Det, st: &Staff, dets: &[crate::detect::Det], il: f64) -> Clef {
    let step = (line_y(st, 4, d.x) - d.y) / ((line_y(st, 4, d.x) - line_y(st, 0, d.x)) / 8.0);
    // das eingerollte Ende des Violinschlüssels sieht auf Scans wie eine 8 aus: nur, wenn die Seite
    // wenigstens eine sichere zeigt
    // echte 8en liegen auf einer Seite im Mittel bei 0,7; Schnörkel des Schlüssels streuen bis dahin, im Mittel darunter
    let eights: Vec<f32> = dets.iter().filter(|e| e.class == "clef_8" && e.prob >= 0.4).map(|e| e.prob).collect();
    let sure = eights.iter().any(|&p| p >= 0.66) && eights.iter().sum::<f32>() >= 0.6 * eights.len() as f32;
    let eight = |below: bool| sure && dets.iter().any(|e| e.class == "clef_8" && e.staff == d.staff && e.prob >= 0.4 && (e.x - d.x).abs() < 1.5 * il && if below { e.y > d.y + 1.5 * il } else { e.y < d.y - 1.5 * il });
    match d.class {
        "clef_g" if eight(true) => Clef::Treble8,
        "clef_g" if eight(false) => Clef::TrebleUp,
        "clef_g" => Clef::Treble,
        "clef_f" if eight(true) => Clef::Bass8,
        "clef_f" => Clef::Bass,
        _ if step > 5.0 => Clef::Tenor,
        _ if step < 1.2 => Clef::Soprano,
        _ => Clef::Alto,
    }
}

/// Schwarzanteil in der Fläche eines gefüllten Kopfes – 0, wenn die Fläche seitlich weitergeht (Balken)
/// oder darüber/darunter kein Rand kommt.
fn head_blob(bin: &Binary, x: f64, y: f64, il: f64) -> f64 {
    let ink = |px: f64, py: f64| px >= 0.0 && py >= 0.0 && bin.get(px as u32, py as u32);
    let (rx, ry) = (0.46 * il, 0.34 * il);
    let (mut n, mut on) = (0, 0);
    let mut py = -ry;
    while py <= ry {
        let mut px = -rx;
        while px <= rx {
            if (px / rx).powi(2) + (py / ry).powi(2) <= 1.0 {
                n += 1;
                on += ink(x + px, y + py) as i32;
            }
            px += 1.0;
        }
        py += 1.0;
    }
    // links und rechts neben dem Kopf hell (bis auf Notenlinie und Hals)
    for sd in [-1.0, 1.0] {
        let (mut a, mut b) = (0, 0);
        let mut py = -0.35 * il;
        while py <= 0.35 * il {
            let mut dx = 0.95 * il;
            while dx <= 1.25 * il {
                a += 1;
                b += ink(x + sd * dx, y + py) as i32;
                dx += 1.0;
            }
            py += 1.0;
        }
        if b * 10 > a * 6 {
            return 0.0;
        }
    }
    on as f64 / n.max(1) as f64
}

/// Hat die Form genau zwei Löcher übereinander, wie eine 8?
fn two_holes(bin: &Binary, c: &Comp) -> bool {
    let (w, h) = (c.w() as usize + 2, c.h() as usize + 2);
    let ink = |x: usize, y: usize| x > 0 && y > 0 && x + 1 < w && y + 1 < h && bin.get(c.x0 + x as u32 - 1, c.y0 + y as u32 - 1);
    let mut seen = vec![false; w * h];
    let mut holes: Vec<(f64, usize)> = Vec::new();
    for s in 0..w * h {
        if seen[s] || ink(s % w, s / w) {
            continue;
        }
        let (mut stack, mut n, mut sy) = (vec![s], 0usize, 0usize);
        seen[s] = true;
        while let Some(p) = stack.pop() {
            let (x, y) = (p % w, p / w);
            n += 1;
            sy += y;
            for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                if nx < w && ny < h && !seen[ny * w + nx] && !ink(nx, ny) {
                    seen[ny * w + nx] = true;
                    stack.push(ny * w + nx);
                }
            }
        }
        // das erste Stück ist der Rand
        if s > 0 && n >= 3 {
            holes.push((sy as f64 / n as f64, n));
        }
    }
    holes.len() == 2 && (holes[0].0 - holes[1].0).abs() > 0.25 * h as f64
}

/// Oktavzeichen („8“, „8va“) mit gestrichelter Linie: gilt, so weit die Striche reichen. Ohne Linie
/// (Fingersatz, Taktzahl) zählt es nicht.
fn find_ottavas(dets: &[crate::detect::Det], bin: &Binary, comps: &[Comp], staves: &[Staff], headers: &[StaffHeader], overlay: &mut Vec<Symbol>) -> Vec<Ottava> {
    let mut out: Vec<Ottava> = Vec::new();
    let mut ds: Vec<&crate::detect::Det> = dets.iter().filter(|d| d.class == "ottava" && d.prob >= 0.35).collect();
    // dazu jede Form mit zwei Löchern übereinander (eine 8) außerhalb der Notenzeilen: Für sie muss die
    // gestrichelte Linie dahinter deutlich länger sein
    let eights: Vec<crate::detect::Det> = comps
        .iter()
        .filter_map(|c| {
            let (x, y) = ((c.x0 + c.x1) as f64 / 2.0, (c.y0 + c.y1) as f64 / 2.0);
            let k = (0..staves.len()).filter(|&k| y < line_y(&staves[k], 0, x)).min_by(|&a, &b| staves[a].top.total_cmp(&staves[b].top))?;
            let il = staff_il(staves, k, x);
            let (w, h) = (c.w() as f64 / il, c.h() as f64 / il);
            let far = line_y(&staves[k], 0, x) - y;
            if !(0.45..=1.5).contains(&w) || !(0.8..=2.2).contains(&h) || h < w || far < 1.2 * il || far > 9.0 * il || x < headers[k].end - 2.0 * il || k > 0 && y < line_y(&staves[k - 1], 4, x) + il || !two_holes(bin, c) {
                return None;
            }
            Some(crate::detect::Det { class: "ottava", prob: 0.0, x, y, w: c.w() as f64, h: c.h() as f64, staff: k })
        })
        .collect();
    ds.extend(eights.iter());
    ds.sort_by(|a, b| b.prob.total_cmp(&a.prob));
    for d in ds {
        let k = d.staff;
        let il = staff_il(staves, k, d.x);
        if out.iter().any(|o| (o.x0 - (d.x - d.w / 2.0)).abs() < 1.5 * il && (o.y - d.y).abs() < 1.5 * il) {
            continue;
        }
        // Zwischen zwei Zeilen steht es fast immer über der unteren
        let (above, k) = if d.y < line_y(&staves[k], 0, d.x) {
            (true, k)
        } else if k + 1 < staves.len() && staves[k + 1].top - d.y < d.y - staves[k].bottom {
            (true, k + 1)
        } else {
            (false, k)
        };
        // unter der Zeile stehen oft Texte mit Strichen dahinter: dort nur, wenn das Modell sicherer ist
        if !above && d.prob < 0.5 {
            continue;
        }
        if d.y > line_y(&staves[k], 0, d.x) - 0.3 * il && d.y < line_y(&staves[k], 4, d.x) + 0.3 * il {
            continue;
        }
        // Linie: Zeilenband mit den meisten kurzen Strichen, Lücken höchstens 2 Linienabstände
        let right = staves[k].right + il;
        let mut best: (usize, f64, f64) = (0, 0.0, 9.0);
        let start = d.x + d.w / 2.0 + 0.1 * il;
        let mut dy = -0.8 * il;
        while dy <= 0.8 * il {
            let (mut n, mut last, mut run, mut x) = (0usize, start, 0.0f64, start);
            let mut at: Vec<f64> = Vec::new();
            while x < right {
                // die Zeile darf leicht schief sein: mit der Notenlinie mitgehen
                let y = d.y + dy + line_y(&staves[k], 0, x) - line_y(&staves[k], 0, d.x);
                let ink = (-1..=1).any(|o| {
                    let yy = y.round() as i64 + o;
                    yy >= 0 && yy < bin.height as i64 && (x as u32) < bin.width && bin.get(x as u32, yy as u32)
                });
                // dünn: ein Stück darüber und darunter ist frei
                let thin = [-0.45 * il, 0.45 * il].iter().all(|o| {
                    let yy = y + o;
                    yy < 0.0 || yy as u32 >= bin.height || x as u32 >= bin.width || !bin.get(x as u32, yy as u32)
                });
                if ink && thin {
                    run += 1.0;
                    last = x;
                } else {
                    if run >= 0.15 * il && run < 3.0 * il {
                        n += 1;
                        at.push(x);
                    }
                    run = 0.0;
                    if x - last > 2.0 * il {
                        break;
                    }
                }
                x += 1.0;
            }
            if n > best.0 || n == best.0 && last > best.1 {
                // wie gleichmäßig die Striche aufeinander folgen (Text ist es nicht)
                let mut p: Vec<f64> = at.windows(2).map(|w| w[1] - w[0]).collect();
                p.sort_by(f64::total_cmp);
                let even = if p.len() < 5 { 9.0 } else { (p[p.len() * 85 / 100] - p[p.len() * 15 / 100]) / p[p.len() / 2] };
                best = (n, last, even);
            }
            dy += (0.12 * il).max(1.0);
        }
        let (n, end, even) = best;
        if std::env::var("OMR_OTT").is_ok() {
            eprintln!("Oktavzeichen Zeile {k} x {:.0} y {:.0} p {:.2} Striche {n} ungleich {even:.2} bis {end:.0} über {above}", d.x, d.y, d.prob);
        }
        if n < 3 || end - start < 1.5 * il || d.prob < 0.3 && (n < 7 || end - start < 5.0 * il || even > if n >= 25 { 1.0 } else { 0.6 }) {
            continue;
        }
        // Unsicherer Fund mit ungleichen Strichen dahinter (oft Text): Dort muss wirklich eine 8 stehen
        if d.prob < 0.5 && even > 1.5 {
            let eight = comps.iter().any(|c| {
                let (x, y) = ((c.x0 + c.x1) as f64 / 2.0, (c.y0 + c.y1) as f64 / 2.0);
                (x - d.x).abs() < d.w / 2.0 + 0.3 * il && (y - d.y).abs() < 0.8 * il && c.h() as f64 >= 0.8 * il && two_holes(bin, c)
            });
            if std::env::var("OMR_OTT").is_ok() {
                eprintln!("  Oktavzeichen {:.0} unsicher, 8 zu sehen: {eight}", d.x);
            }
            if !eight {
                continue;
            }
        }
        // unter der Zeile im Violinschlüssel ist es fast nie eine Oktave tiefer, sondern gehört zur nächsten
        if !above && headers[k].clef.base() == Clef::Treble && k + 1 < staves.len() && staves[k + 1].top - staves[k].bottom < 14.0 * il {
            continue;
        }
        overlay.push(sym("ottava", "OTTAVA", "expression", d.x - d.w / 2.0, d.y - d.h / 2.0, d.w, d.h, d.prob as f64, k));
        out.push(Ottava { staff: k, x0: d.x - d.w / 2.0 - 0.6 * il, x1: end + 0.4 * il, y: d.y, shift: if above { 7 } else { -7 } });
    }
    out
}

/// Tonart aus den Funden des Erkennungsmodells: hinter dem Schlüssel stehen ♯ bzw. ♭ dicht
/// nebeneinander, das n-te immer auf derselben Höhe. Ein übersehenes Zeichen in der Mitte wird
/// ergänzt. Liefert (Quintenzirkel, rechtes Ende, Zeichen).
fn det_key<'a>(dets: &'a [crate::detect::Det], st: &Staff, k: usize, clef: Clef, il: f64) -> Option<(i32, f64, Vec<&'a crate::detect::Det>)> {
    let c = dets.iter().filter(|d| d.staff == k && d.class.starts_with("clef") && d.prob >= 0.4 && d.x < st.left + 5.0 * il).min_by(|a, b| a.x.total_cmp(&b.x))?;
    let start = c.x + c.w / 2.0;
    let mut best: Option<(i32, f64, Vec<&crate::detect::Det>, f32)> = None;
    for (class, list, sign) in [("flat", clef.key_places(true), -1), ("sharp", clef.key_places(false), 1)] {
        let mut ds: Vec<&crate::detect::Det> = dets.iter().filter(|d| d.staff == k && d.class == class && d.x > start && d.x < start + 11.0 * il).collect();
        ds.sort_by(|a, b| a.x.total_cmp(&b.x));
        let (mut n, mut last, mut used) = (0usize, start, Vec::new());
        for d in ds {
            // Höhe des Zeichens als Stufe über der untersten Linie (beim ♭ zählt der Bauch)
            let y = if sign < 0 { d.y + 0.22 * d.h } else { d.y };
            let (b, t) = (line_y(st, 4, d.x), line_y(st, 0, d.x));
            let step = (b - y) / ((b - t) / 8.0);
            let gap = (d.x - last) / il;
            // alte Drucke setzen einzelne Vorzeichen eine Oktave höher oder tiefer
            let fits = |i: usize| i < 7 && [0.0, 7.0, -7.0].iter().any(|o| (step - list[i] as f64 - o).abs() < 1.0 && (*o == 0.0 || i == 4 && n == 4 && (-1.0..=9.5).contains(&step)));
            let lim = if n == 0 { 3.2 } else { 1.9 };
            if gap > lim + 1.2 {
                break;
            }
            if gap <= lim && fits(n) {
                n += 1;
            } else if n > 0 && gap > 1.3 && fits(n + 1) {
                n += 2;
            } else {
                continue;
            }
            last = d.x;
            used.push(d);
        }
        let p: f32 = used.iter().map(|d| d.prob).sum();
        if n > 0 && best.as_ref().is_none_or(|b| p > b.3) {
            let end = used.last().map_or(last, |d| d.x + d.w / 2.0);
            best = Some((sign * n as i32, end, used, p));
        }
    }
    best.map(|b| (b.0, b.1, b.2))
}

/// Wie gut passt ein Kopf rechts neben einem Vorzeichen des Erkennungsmodells? Kleiner ist besser:
/// Abstand nach rechts und Höhe (beim ♭ sitzt der Kopf auf Höhe des Bauchs, unter der Kastenmitte),
/// damit bei zwei Stimmen übereinander der richtige Kopf das Zeichen bekommt.
fn acc_fit(d: &crate::detect::Det, hd: &Head) -> f64 {
    let y = if matches!(d.class, "flat" | "double_flat") { d.y + 0.22 * d.h } else { d.y };
    (hd.x - d.x) + 1.5 * (hd.y - y).abs()
}

/// Tonhöhe nach dem Erkennungsmodell: liegt dessen Kopf um eine Stufe neben dem gefundenen (alte
/// Drucke mit schrägen, dickwandigen hohlen Köpfen), gilt seine Mitte. OMR_SNAP=0 schaltet ab,
/// OMR_SNAP=<p> setzt die Mindestsicherheit.
fn snap_to_det(heads: &mut [Head], dets: &[crate::detect::Det], staves: &[Staff], il: f64) {
    if dets.is_empty() || std::env::var("OMR_SNAP").as_deref() == Ok("0") {
        return;
    }
    let snap_p: f32 = std::env::var("OMR_SNAP").ok().and_then(|v| v.parse().ok()).unwrap_or(0.5);
    for i in 0..heads.len() {
        let h = &heads[i];
        if h.conf >= 1.0 || h.forced.is_some() || h.breve {
            continue;
        }
        let Some(d) = dets
            .iter()
            .filter(|d| d.class.starts_with("head_") && d.prob >= snap_p && (d.x - h.x).abs() < 0.7 * il && (d.y - h.y).abs() < 0.8 * il)
            .min_by(|a, b| ((a.x - h.x).powi(2) + (a.y - h.y).powi(2)).total_cmp(&((b.x - h.x).powi(2) + (b.y - h.y).powi(2))))
        else {
            continue;
        };
        let st = &staves[h.staff];
        let (bottom, top) = (line_y(st, 4, d.x), line_y(st, 0, d.x));
        let s = ((bottom - d.y) / ((bottom - top) / 8.0)).round() as i32;
        if (s - h.steps).abs() != 1 {
            continue;
        }
        // ein anderer Kopf am selben Hals sitzt schon dort: Akkord, nicht verschieben
        let taken = heads.iter().enumerate().any(|(j, o)| j != i && o.staff == h.staff && o.steps == s && (o.x - h.x).abs() < 1.2 * il);
        if !taken {
            heads[i].y = d.y;
            heads[i].steps = s;
        }
    }
}

/// Köpfe filtern und Hals-Verweise anpassen.
/// Linienabstand einer Notenzeile an der Stelle x (Zeilen einer Seite können verschieden groß sein).
fn staff_il(staves: &[Staff], k: usize, x: f64) -> f64 {
    (line_y(&staves[k], 4, x) - line_y(&staves[k], 0, x)) / 4.0
}

/// Antworten des Notenmodells übernehmen (nur wo es sich sicher ist; Korrekturen des Nutzers
/// bleiben unberührt).
fn apply_note_model(heads: &mut Vec<Head>, stems: &mut Vec<Stem>, guess: &[crate::notes::NoteGuess], il: f64, overlay: &mut Vec<Symbol>) {
    let dbg = std::env::var("OMR_NOTES").is_ok();
    let user = |h: &Head| h.conf >= 1.0 || h.forced.is_some();
    // 1. Kopfart und Punkte je Kopf
    let mut keep = vec![true; heads.len()];
    for (i, g) in guess.iter().enumerate() {
        let h = &mut heads[i];
        let (kc, kp) = g.head_class();
        let (dc, dp) = g.dot_count();
        if dbg {
            eprintln!(
                "Kopf {:.0},{:.0} gefüllt {} Punkt {} → Kopf {kc} {kp:.2} Hals {:?} Fähnchen {:?} Punkte {dc} {dp:.2}",
                h.x, h.y, h.filled, h.dot, g.stem_class(), g.flag_count()
            );
        }
        if user(h) {
            continue;
        }
        // Doppelganze (Schlussnoten alter Drucke, |o|) kennt das Modell kaum – nicht verwerfen
        let off = |n: &str| std::env::var(n).is_ok();
        // Vorschlagsnoten kennt das Notenmodell nicht: da zählt das Erkennungsmodell
        if h.small && h.conf >= 0.8 {
            continue;
        }
        if kc == 0 && kp >= 0.8 && !h.breve && !off("OMR_NA_DROP") {
            keep[i] = false;
            continue;
        }
        match if off("OMR_NA_HEAD") { 99 } else { kc } {
            1 if kp >= 0.6 => h.filled = true,
            2 | 3 if kp >= 0.6 => h.filled = false,
            4 if kp >= 0.8 => {
                h.filled = false;
                h.breve = true;
            }
            _ => {}
        }
        if dp >= 0.5 && !off("OMR_NA_DOTS") {
            h.dot = dc >= 1;
            if dc == 0 {
                h.dot_maybe = false;
            }
        }
    }
    // 2. Hals: fehlt einer, obwohl das Modell sicher einen sieht → ergänzen (sonst wird aus der
    //    halben eine ganze Note, aus der Viertel eine „ganze“ ohne Hals); ganze Noten vom Hals lösen
    for (i, g) in guess.iter().enumerate() {
        if !keep[i] || user(&heads[i]) {
            continue;
        }
        let (sc, sp) = g.stem_class();
        let (kc, _) = g.head_class();
        if std::env::var("OMR_NA_STEM").is_ok() {
            continue;
        }
        if heads[i].stem.is_none() && sc > 0 && sp >= 0.8 && kc != 3 && kc != 4 && !heads[i].breve {
            let up = sc == 1;
            let h = &heads[i];
            let x = if up { h.x + 0.55 * il } else { h.x - 0.55 * il };
            let (y0, y1) = if up { (h.y - 3.3 * il, h.y) } else { (h.y, h.y + 3.3 * il) };
            // Kopf daneben auf gleicher Höhe des Halses (Akkord) mitnehmen
            let mut members = vec![i];
            for j in 0..heads.len() {
                if j != i && keep[j] && heads[j].stem.is_none() && (heads[j].x - h.x).abs() < 0.4 * il && (heads[j].y - h.y).abs() < 3.0 * il {
                    members.push(j);
                }
            }
            let si = stems.len();
            let (fc, fp) = g.flag_count();
            stems.push(Stem { x, y0, y1, up, heads: members.clone(), flags: if fp >= 0.6 { fc as u8 } else { 0 }, beamed: false });
            for &j in &members {
                heads[j].stem = Some(si);
            }
            overlay.push(sym("stem", "STEM_MODEL", "stems", x - 0.1 * il, y0, 0.2 * il, y1 - y0, sp as f64, heads[i].staff));
            if dbg {
                eprintln!("  Hals ergänzt bei {:.0},{:.0} oben {up}", heads[i].x, heads[i].y);
            }
        } else if let Some(si) = heads[i].stem {
            // hohler Kopf, sicher ohne Hals und ganze Note: vom Hals lösen
            if sc == 0 && sp >= 0.9 && kc == 3 && !heads[i].filled {
                stems[si].heads.retain(|&j| j != i);
                heads[i].stem = None;
            }
        }
    }
    // 3. Fähnchen/Balken je Hals: Antworten der Köpfe am Hals mitteln
    for st in stems.iter_mut() {
        if st.heads.is_empty() || st.heads.iter().any(|&j| user(&heads[j])) || st.heads.iter().any(|&j| !heads[j].filled) {
            continue;
        }
        let mut avg = [0f32; 4];
        for &j in &st.heads {
            for (k, v) in guess[j].flags.iter().enumerate() {
                avg[k] += v / st.heads.len() as f32;
            }
        }
        let (fc, fp) = avg.iter().copied().enumerate().fold((0, 0f32), |a, (k, v)| if v > a.1 { (k, v) } else { a });
        // nur bei großer Sicherheit: die klassische Zählung ist auf sauberen Vorlagen sehr verlässlich
        let need = 0.9;
        if fp >= need && fc as u8 != st.flags && std::env::var("OMR_NA_FLAGS").is_err() {
            if dbg {
                eprintln!("  Hals {:.0}: Fähnchen {} → {fc} ({fp:.2})", st.x, st.flags);
            }
            st.flags = fc as u8;
        }
    }
    // 4. sicher kein Kopf: entfernen (und angezeigte Punkte daneben)
    if keep.iter().any(|k| !k) {
        let old = std::mem::take(heads);
        *heads = reindex(old, &keep, stems);
    }
    // Punkte, die das Modell verworfen hat, nicht mehr anzeigen
    overlay.retain(|s| {
        s.kind != "augmentation-dot"
            || heads.iter().any(|h| h.dot && s.x - h.x > 0.0 && s.x - h.x < 2.6 * il && (s.y + s.h / 2.0 - h.y).abs() < 1.0 * il)
    });
}

fn reindex(heads: Vec<Head>, keep: &[bool], stems: &mut [Stem]) -> Vec<Head> {
    let mut map = vec![usize::MAX; heads.len()];
    let mut out = Vec::new();
    for (i, h) in heads.into_iter().enumerate() {
        if keep[i] {
            map[i] = out.len();
            out.push(h);
        }
    }
    for st in stems.iter_mut() {
        st.heads = st.heads.iter().filter(|&&i| map[i] != usize::MAX).map(|&i| map[i]).collect();
    }
    out
}

#[derive(Debug, Clone)]
struct Seg {
    x: f64,
    y0: f64,
    y1: f64,
    width: f64,
}

/// Senkrechte Striche: Spalten-Läufe ≥ 2,2 Linienabstände, benachbarte Spalten zusammengefasst.
fn vertical_segments(b: &Binary, il: f64) -> Vec<Seg> {
    let min_len = (2.2 * il) as u32;
    let mut runs: Vec<(u32, u32, u32)> = Vec::new(); // x, y0, y1
    for x in 0..b.width {
        let mut y = 0;
        while y < b.height {
            if !b.get(x, y) {
                y += 1;
                continue;
            }
            let s = y;
            while y < b.height && b.get(x, y) {
                y += 1;
            }
            if y - s >= min_len {
                runs.push((x, s, y - 1));
            }
        }
    }
    // gruppieren: gleiche/aufeinanderfolgende Spalten mit überlappendem y-Bereich
    let mut segs: Vec<(u32, u32, u32, u32)> = Vec::new(); // x0, x1, y0, y1
    for (x, y0, y1) in runs {
        if let Some(s) = segs.iter_mut().rev().take(64).find(|s| x <= s.1 + 1 && x >= s.0 && y0 <= s.3 && y1 >= s.2) {
            s.1 = s.1.max(x);
            s.2 = s.2.min(y0);
            s.3 = s.3.max(y1);
        } else {
            segs.push((x, x, y0, y1));
        }
    }
    segs.into_iter()
        .filter(|s| ((s.1 - s.0 + 1) as f64) <= 0.9 * il)
        .map(|s| Seg { x: (s.0 + s.1) as f64 / 2.0, y0: s.2 as f64, y1: s.3 as f64, width: (s.1 - s.0 + 1) as f64 })
        .collect()
}

/// Schlüssel, Tonart, Taktart am Anfang einer Notenzeile.
fn header(clean: &Binary, comps: &[Comp], s: &Staff, il: f64, k: usize, overlay: &mut Vec<Symbol>) -> StaffHeader {
    let top = s.top;
    let bottom = s.bottom;
    let in_staff = |c: &Comp| (c.y1 as f64) > top - 2.5 * il && (c.y0 as f64) < bottom + 2.5 * il;
    // Schlüssel: alle Stücke im Schlüsselbereich am Zeilenanfang vereinigen (Linienentfernung
    // zerlegt dünne Schlüssel wie den Bassschlüssel). Der Bereich endet vor dem Tonart-Vorzeichen.
    let mut clef_box: Option<(f64, f64, f64, f64)> = None;
    for c in comps.iter().filter(|c| in_staff(c)) {
        let (x0, x1) = (c.x0 as f64, c.x1 as f64);
        let barlike = (c.w() as f64) < 0.6 * il && (c.h() as f64) > 3.5 * il;
        if x0 >= s.left - 0.3 * il && x0 <= s.left + 2.5 * il && x1 <= s.left + 5.0 * il && !barlike && c.area as f64 > 0.05 * il * il {
            let b = clef_box.get_or_insert((x0, c.y0 as f64, x1, c.y1 as f64));
            b.0 = b.0.min(x0);
            b.1 = b.1.min(c.y0 as f64);
            b.2 = b.2.max(x1);
            b.3 = b.3.max(c.y1 as f64);
        }
    }
    let clef_box = clef_box.filter(|b| b.3 - b.1 >= 1.5 * il);
    let (clef, mut end) = match clef_box {
        Some((x0, y0, x1, y1)) => {
            let h = y1 - y0;
            // Violinschlüssel ragt unten deutlich heraus; Bassschlüssel sitzt in der oberen Hälfte;
            // Altschlüssel füllt genau die Zeile.
            // Schwerpunkt der Schwärzung: Bassschlüssel liegt oben (auch wenn eine Klammer oder ein
            // Bogen den Kasten nach unten verlängert)
            let (mut sy, mut n) = (0.0, 0.0);
            for yy in y0 as u32..=y1 as u32 {
                for xx in x0 as u32..=x1 as u32 {
                    if clean.get(xx, yy) {
                        sy += yy as f64;
                        n += 1.0;
                    }
                }
            }
            let cy_ink = if n > 0.0 { sy / n } else { (y0 + y1) / 2.0 };
            let mid = (top + bottom) / 2.0;
            let clef = if (y1 > bottom + 0.3 * il && y0 < top - 0.3 * il) || h >= 4.6 * il {
                Clef::Treble
            } else if cy_ink < mid - 0.35 * il && y0 > top - 0.6 * il {
                Clef::Bass
            } else if y1 > bottom + 0.4 * il {
                Clef::Treble
            } else if h < 3.4 * il && (y0 + y1) / 2.0 < (top + bottom) / 2.0 {
                Clef::Bass
            } else if h >= 3.4 * il {
                Clef::Alto
            } else {
                Clef::Treble
            };
            let shape = clef.shape();
            overlay.push(sym("clef", shape, "clefs", x0, y0, x1 - x0, h, 0.8, k));
            (clef, x1)
        }
        None => (Clef::Treble, s.left),
    };

    // Danach: Tonart-Vorzeichen und Taktart, von links nach rechts
    let mut key = 0i32;
    let mut time_sig = false;
    let mid = (top + bottom) / 2.0;
    let mut cands: Vec<&Comp> = comps
        .iter()
        .filter(|c| in_staff(c) && (c.x0 as f64) > end - 0.2 * il && (c.x0 as f64) < end + 10.0 * il && c.area as f64 > 0.15 * il * il)
        .collect();
    cands.sort_by_key(|c| c.x0);
    let mut i = 0;
    while i < cands.len() {
        let c = cands[i];
        // erstes Element darf etwas weiter weg sein (schmaler Bassschlüssel), danach dicht folgend
        let max_gap = if key == 0 && !time_sig { 3.8 } else { 1.8 };
        if (c.x0 as f64) > end + max_gap * il {
            break;
        }
        let (cw, ch) = (c.w() as f64, c.h() as f64);
        // Taktart: zwei gestapelte, fette Ziffern (obere/untere Hälfte)
        let partner = cands.iter().find(|o| {
            !std::ptr::eq(**o, c) && (o.cx() - c.cx()).abs() < 0.8 * il && (o.h() as f64) > 1.1 * il && (o.h() as f64) < 2.6 * il
        });
        if ch > 1.1 * il && ch < 2.6 * il && cw > 0.6 * il && cw < 2.2 * il && partner.is_some() {
            let o = partner.unwrap();
            let (upper, lower) = if c.cy() < o.cy() { (c, *o) } else { (*o, c) };
            if upper.cy() < mid && lower.cy() > mid {
                let x0 = upper.x0.min(lower.x0) as f64;
                let x1 = upper.x1.max(lower.x1) as f64;
                overlay.push(sym("time-pair", "TIME_SIGNATURE", "time", x0, upper.y0 as f64, x1 - x0, (lower.y1 - upper.y0) as f64, 0.7, k));
                end = end.max(x1);
                time_sig = true;
                break;
            }
        }
        // Taktart als ein Teil (Ziffern berühren sich): füllt genau die Notenzeile
        if ch > 3.5 * il && ch < 4.6 * il && cw > 0.7 * il && cw < 2.2 * il
            && (c.y0 as f64 - top).abs() < 0.5 * il && (c.y1 as f64 - bottom).abs() < 0.5 * il
            && c.fill() > 0.25
        {
            overlay.push(sym("time-pair", "TIME_SIGNATURE", "time", c.x0 as f64, c.y0 as f64, cw, ch, 0.6, k));
            end = end.max(c.x1 as f64);
            time_sig = true;
            break;
        }
        // Common-/Alla-breve-Zeichen (C bzw. durchgestrichenes C): nach dem Linienentfernen oft in
        // Stücke zerfallen → alle Stücke im Fenster vereinigen und die C-Form prüfen
        if !time_sig && classify_acc(clean, c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64, il).is_none() {
            let mid = (top + bottom) / 2.0;
            let (wx0, wx1) = (c.x0 as f64, c.x0 as f64 + 2.6 * il);
            let parts: Vec<&Comp> = comps
                .iter()
                .filter(|d| d.x0 as f64 >= wx0 - 1.0 && (d.x1 as f64) <= wx1 && d.y0 as f64 > top - 1.2 * il && (d.y1 as f64) < bottom + 1.2 * il)
                .collect();
            let bx0 = parts.iter().map(|d| d.x0).min().unwrap_or(c.x0);
            let bx1 = parts.iter().map(|d| d.x1).max().unwrap_or(c.x1);
            let by0 = parts.iter().map(|d| d.y0).min().unwrap_or(c.y0);
            let by1 = parts.iter().map(|d| d.y1).max().unwrap_or(c.y1);
            let (bw, bh) = ((bx1 - bx0 + 1) as f64, (by1 - by0 + 1) as f64);
            let cy = (by0 + by1) as f64 / 2.0;
            if bw > 1.0 * il && bw < 2.6 * il && bh > 2.0 * il && bh < 5.2 * il && (cy - mid).abs() < 0.8 * il {
                let bcx = (bx0 + bx1) as f64 / 2.0;
                // in den Zwischenräumen um die Mitte: links schwarz, rechts offen (bis auf einen Strich)
                let row = |y: f64| {
                    let y = y as u32;
                    let left = (bx0..=(bx0 + (0.5 * il) as u32)).any(|x| clean.get(x, y));
                    let right = ((bcx + 0.35 * il) as u32..=bx1.saturating_sub((0.1 * il) as u32)).filter(|&x| clean.get(x, y)).count() as f64;
                    left && right <= 0.25 * il
                };
                let arc_top = (bx0..=bx1).filter(|&x| (by0..by0 + (0.3 * bh) as u32).any(|yy| clean.get(x, yy))).count() as f64 >= 0.5 * bw;
                if row(mid - 0.5 * il) && row(mid + 0.5 * il) && arc_top {
                    overlay.push(sym("time-symbol", "COMMON_TIME", "time", bx0 as f64, by0 as f64, bw, bh, 0.6, k));
                    end = end.max(bx1 as f64);
                    time_sig = true;
                    break;
                }
            }
        }
        // Tonart-Vorzeichen
        if ch > 1.6 * il && ch < 3.6 * il && cw > 0.5 * il && cw < 1.6 * il {
            if let Some(acc) = classify_acc(clean, c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64, il) {
                match acc {
                    Acc::Sharp if key >= 0 => key += 1,
                    Acc::Flat if key <= 0 => key -= 1,
                    _ => break,
                }
                let shape = if acc == Acc::Sharp { "SHARP" } else { "FLAT" };
                overlay.push(sym("key-alter", shape, "accidentals", c.x0 as f64, c.y0 as f64, cw, ch, 0.7, k));
                end = end.max(c.x1 as f64);
                i += 1;
                continue;
            }
        }
        break;
    }
    StaffHeader { clef, clef_prob: 0.0, key, end, time_sig, time_symbol: None, changes: vec![], key_changes: vec![] }
}

/// Vorzeichen links neben einem Kopf (Abstand 0,8–3 Linienabstände).
fn accidental_left_of(
    clean: &Binary,
    lab: &[u32],
    comps: &[Comp],
    hx: f64,
    hy: f64,
    il: f64,
) -> Option<(Acc, (f64, f64, f64, f64), f64)> {
    let w = clean.width as usize;
    // Komponenten im Suchfenster sammeln
    let x0 = (hx - 3.2 * il).max(0.0) as usize;
    let x1 = (hx - 0.75 * il).max(0.0) as usize;
    let y0 = (hy - 1.2 * il).max(0.0) as usize;
    let y1 = ((hy + 1.2 * il) as usize).min(clean.height as usize - 1);
    if x1 <= x0 {
        return None;
    }
    let mut seen: Vec<u32> = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            let l = lab[y * w + x];
            if l != 0 && !seen.contains(&l) {
                seen.push(l);
            }
        }
    }
    // Stücke vereinigen (Linienentfernung zerteilt v. a. Be-Zeichen)
    let mut bb: Option<(f64, f64, f64, f64)> = None;
    for l in seen {
        let c = comps[l as usize - 1];
        if (c.x1 as f64) > hx - 0.5 * il || (c.w() as f64) > 1.8 * il || (c.h() as f64) > 4.0 * il {
            continue;
        }
        let b = bb.get_or_insert((c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64));
        b.0 = b.0.min(c.x0 as f64);
        b.1 = b.1.min(c.y0 as f64);
        b.2 = b.2.max(c.x1 as f64);
        b.3 = b.3.max(c.y1 as f64);
    }
    let (x0, y0, x1, y1) = bb?;
    let (cw, ch) = (x1 - x0 + 1.0, y1 - y0 + 1.0);
    if !(ch > 1.6 * il && ch < 3.8 * il && cw > 0.45 * il && cw < 1.6 * il) || ((y0 + y1) / 2.0 - hy).abs() > 1.3 * il {
        return None;
    }
    if let Some(acc) = classify_acc(clean, x0, y0, x1, y1, il) {
        return Some((acc, (x0, y0, cw, ch), 0.7));
    }
    None
}

/// Kreuz / Be / Auflöser anhand von Loch und Ecken unterscheiden.
fn classify_acc(b: &Binary, x0: f64, y0: f64, x1: f64, y1: f64, il: f64) -> Option<Acc> {
    let (w, h) = (x1 - x0 + 1.0, y1 - y0 + 1.0);
    // Löcher: Weiß im Kasten, das nicht vom Rand erreichbar ist
    let (bw, bh) = (w as usize + 2, h as usize + 2);
    let get = |x: usize, y: usize| -> bool {
        if x == 0 || y == 0 || x + 1 >= bw || y + 1 >= bh {
            return false;
        }
        let (px, py) = (x0 as u32 + x as u32 - 1, y0 as u32 + y as u32 - 1);
        px < b.width && py < b.height && b.get(px, py)
    };
    let mut outside = vec![false; bw * bh];
    let mut stack = vec![(0usize, 0usize)];
    while let Some((x, y)) = stack.pop() {
        if outside[y * bw + x] || get(x, y) {
            continue;
        }
        outside[y * bw + x] = true;
        if x > 0 { stack.push((x - 1, y)); }
        if y > 0 { stack.push((x, y - 1)); }
        if x + 1 < bw { stack.push((x + 1, y)); }
        if y + 1 < bh { stack.push((x, y + 1)); }
    }
    let (mut hn, mut hy) = (0usize, 0f64);
    for y in 0..bh {
        for x in 0..bw {
            if !outside[y * bw + x] && !get(x, y) {
                hn += 1;
                hy += y as f64;
            }
        }
    }
    // Schwerpunkt der Schwärze: Be = dünner Strich oben, Bauch unten
    let top_fill = fill_ratio(b, x0, y0, x1, y0 + 0.45 * h);
    let bot_fill = fill_ratio(b, x0, y0 + 0.55 * h, x1, y1);
    let left_col = fill_ratio(b, x0, y0, x0 + 0.3 * w, y1);
    let flat_like = w < 1.1 * il && bot_fill > top_fill * 1.6 && left_col > 0.35 && h > 1.8 * il;
    if (hn as f64) < 0.02 * il * il {
        return flat_like.then_some(Acc::Flat);
    }
    let hole_rel = (hy / hn as f64) / bh as f64; // 0 oben … 1 unten
    // Ecken: Schwarzanteil in den vier Eckfeldern
    let q = |fx0: f64, fy0: f64| fill_ratio(b, x0 + fx0 * w, y0 + fy0 * h, x0 + (fx0 + 0.3) * w, y0 + (fy0 + 0.2) * h);
    let (tl, tr, bl, br) = (q(0.0, 0.0), q(0.7, 0.0), q(0.0, 0.8), q(0.7, 0.8));
    if hole_rel > 0.58 {
        // Be: Bauch unten, Strich links lang nach oben
        if (tl > 0.08 && tr < 0.15) || flat_like {
            return Some(Acc::Flat);
        }
        return None;
    }
    if hole_rel > 0.3 && hole_rel < 0.7 {
        let corners_open = (tr < 0.1) as u8 + (bl < 0.1) as u8;
        if corners_open >= 1 && tl > 0.08 && br > 0.08 {
            return Some(Acc::Natural);
        }
        if tl > 0.05 && tr > 0.05 && bl > 0.05 && br > 0.05 {
            return Some(Acc::Sharp);
        }
        let _ = il;
    }
    None
}

/// Pausen: Ganze/Halbe (Rechteck an Linie 4 bzw. auf Linie 3) und Viertelpause (Zickzack).
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn find_rests(
    clean: &Binary,
    labels: &[u32],
    comps: &[Comp],
    dist: &[f32],
    staves: &[Staff],
    headers: &[StaffHeader],
    heads: &[Head],
    stems: &[Stem],
    barlines: &[Barline],
    il: f64,
    overlay: &mut Vec<Symbol>,
    dets: &[crate::detect::Det],
) -> (Vec<Rest>, Vec<(f64, usize)>) {
    let mut out = Vec::new();
    let mut similes = Vec::new();
    for (ci, c) in comps.iter().enumerate() {
        let (cw, ch) = (c.w() as f64, c.h() as f64);
        let (cx, cy) = (c.cx(), c.cy());
        let Some(k) = staves.iter().position(|s| cy > s.top - 0.3 * il && cy < s.bottom + 0.3 * il && cx > s.left && cx < s.right) else {
            continue;
        };
        let s = &staves[k];
        if cx < headers[k].end + 0.5 * il {
            continue;
        }
        // nicht Teil eines Kopfes/Halses
        let near_note = heads.iter().any(|h| (h.x - cx).abs() < 1.0 * il && (h.y - cy).abs() < 1.6 * il)
            // Vorzeichen direkt vor einem Kopf (auch wenn es allein nicht als solches erkannt wurde)
            || heads.iter().any(|h| h.acc.is_some() && h.x - cx > 0.5 * il && h.x - cx < 3.0 * il && (h.y - cy).abs() < 1.2 * il && ch_of(c) < 3.2 * il)
            || stems.iter().any(|st| (st.x - cx).abs() < 0.5 * il && cy > st.y0 && cy < st.y1);
        if near_note {
            continue;
        }
        let l1 = line_y(s, 1, cx); // zweitoberste Linie
        let l2 = line_y(s, 2, cx); // Mittellinie
        // nicht Teil eines Halses (Fähnchen hängen am Hals) oder eines Taktstrichs
        let touches = stems.iter().any(|st| st.x >= c.x0 as f64 - 1.0 && st.x <= c.x1 as f64 + 1.0 && st.y1 >= c.y0 as f64 && st.y0 <= c.y1 as f64)
            // vom Hals abgerissenes Fähnchen: beginnt direkt neben dem Halsende
            || stems.iter().any(|st| {
                let near_x = (c.x0 as f64 - st.x) > -0.4 * il && (c.x0 as f64 - st.x) < 0.7 * il;
                // bis zu drei Fähnchen untereinander am Halsende
                let near_y = if st.up {
                    c.y0 as f64 > st.y0 - 0.5 * il && (c.y0 as f64) < st.y0 + 2.6 * il
                } else {
                    (c.y1 as f64) < st.y1 + 0.5 * il && c.y1 as f64 > st.y1 - 2.6 * il
                };
                near_x && near_y
            })
            || barlines.iter().any(|b| b.x >= c.x0 as f64 - 1.0 && b.x <= c.x1 as f64 + 1.0);
        if touches {
            continue;
        }
        // Faulenzer: dicker Schrägstrich nach rechts oben, Punkt links oben und rechts unten
        if let Some(x) = simile(clean, comps, c, il) {
            overlay.push(sym("measure-repeat", "REPEAT_ONE_BAR", "barlines", c.x0 as f64 - 0.5 * il, c.y0 as f64, cw + il, ch, 0.7, k));
            similes.push((x, k));
            continue;
        }
        // Achtel-/Sechzehntel-/32tel-Pause: Schrägstrich mit 1–3 runden Köpfchen links
        if let Some(n) = short_rest(clean, labels, ci as u32 + 1, c, dist, il) {
            let dur = 0.5 / 2f64.powi(n as i32 - 1);
            let shape = ["EIGHTH_REST", "SIXTEENTH_REST", "THIRTY_SECOND_REST"][(n - 1) as usize];
            // alte Viertelpause (wie eine gespiegelte Achtelpause) sieht für die Regel aus wie eine
            // Sechzehntel: sieht das Erkennungsmodell sicher eine andere Pause, gilt dessen Wert
            let (dur, shape) = det_rest(dets, k, cx, cy, il).unwrap_or((dur, shape));
            overlay.push(sym("rest", shape, "rests", c.x0 as f64, c.y0 as f64, cw, ch, 0.7, k));
            out.push(Rest { x: cx, staff: k, dur, bbox: (c.x0 as f64, c.y0 as f64, cw, ch), conf: 0.7 });
            continue;
        }
        // Rechteck-Pausen
        if cw > 0.8 * il && cw < 1.6 * il && ch > 0.3 * il && ch < 0.75 * il && c.fill() > 0.8 {
            let (dur, shape) = if (c.y0 as f64 - l1).abs() < 0.3 * il {
                (4.0, "WHOLE_REST") // hängt an Linie 2 von oben
            } else if (c.y1 as f64 - l2).abs() < 0.3 * il {
                (2.0, "HALF_REST") // sitzt auf der Mittellinie
            } else {
                continue;
            };
            overlay.push(sym("rest", shape, "rests", c.x0 as f64, c.y0 as f64, cw, ch, 0.8, k));
            out.push(Rest { x: cx, staff: k, dur, bbox: (c.x0 as f64, c.y0 as f64, cw, ch), conf: 0.8 });
            continue;
        }
        // Viertelpause: hoch, schmal, mittig in der Zeile, kein langer senkrechter Strich, kein Vorzeichen
        if ch > 2.0 * il && ch < 3.6 * il && cw > 0.6 * il && cw < 1.4 * il && c.fill() > 0.2 && c.fill() < 0.6
            && classify_acc(clean, c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64, il).is_none()
        {
            let col_max = (c.x0..=c.x1).map(|x| vrun(clean, x, cy as u32)).max().unwrap_or(0) as f64;
            if col_max > 2.0 * il {
                continue;
            }
            // das Erkennungsmodell sieht hier ein Vorzeichen (und keine Pause)
            let here = |d: &&crate::detect::Det| d.staff == k && d.prob >= 0.5 && d.contains(cx, cy, 0.3 * il);
            if dets.iter().filter(here).any(|d| d.is_accidental()) && !dets.iter().filter(here).any(|d| d.class == "rest_quarter") {
                continue;
            }
            let (dur, shape) = det_rest(dets, k, cx, cy, il).unwrap_or((1.0, "QUARTER_REST"));
            overlay.push(sym("rest", shape, "rests", c.x0 as f64, c.y0 as f64, cw, ch, 0.6, k));
            out.push(Rest { x: cx, staff: k, dur, bbox: (c.x0 as f64, c.y0 as f64, cw, ch), conf: 0.6 });
        }
    }
    // Pausen, die nur das Erkennungsmodell sieht (die Formregeln fanden dort nichts): sehr sicher,
    // hinter dem Kopfbereich und nicht auf einem Notenkopf. OMR_DET_RESTS=0 schaltet das ab.
    if std::env::var("OMR_DET_RESTS").as_deref() != Ok("0") {
        let rest_min: f64 = std::env::var("OMR_REST_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(0.8);
        for d in dets.iter().filter(|d| d.class.starts_with("rest_") && d.prob as f64 >= rest_min) {
            let k = d.staff;
            if k >= staves.len() || d.x < headers[k].end + 0.5 * il {
                continue;
            }
            if out.iter().any(|r: &Rest| r.staff == k && (r.x - d.x).abs() < 0.8 * il)
                || heads.iter().any(|h| h.staff == k && (h.x - d.x).abs() < 0.8 * il && (h.y - d.y).abs() < 1.2 * il)
            {
                continue;
            }
            let Some((dur, shape)) = det_rest(dets, k, d.x, d.y, il) else { continue };
            let (x0, y0) = (d.x - d.w / 2.0, d.y - d.h / 2.0);
            overlay.push(sym("rest", shape, "rests", x0, y0, d.w, d.h, d.prob as f64, k));
            out.push(Rest { x: d.x, staff: k, dur, bbox: (x0, y0, d.w, d.h), conf: d.prob as f64 });
        }
    }
    (out, similes)
}

/// Ein sonst unerklärter Fleck, der doch ein bekanntes Zeichen ist: Zeilenstrich der
/// Gesangbücher (kurzer senkrechter Strich durch die oberste Linie, Ende einer Liedzeile) oder ein
/// Zeichen, das das Erkennungsmodell dort sicher sieht (z. B. ein ♮ der Bezifferung unter der Note,
/// ein Schlüssel). Liefert (Art, Form, Kategorie, Sicherheit).
fn explain_blob(dets: &[crate::detect::Det], st: &Staff, (x, y, w, h): (f64, f64, f64, f64), il: f64) -> Option<(&'static str, String, &'static str, f64)> {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let top = line_y(st, 0, cx);
    if std::env::var("OMR_TICK").is_ok() {
        eprintln!("Strich? {x:.0},{y:.0} {w:.0}x{h:.0} oben {top:.0} LA {il:.1}");
    }
    if w <= 0.5 * il && h >= 0.5 * il && h <= 1.9 * il && y >= top - 1.9 * il && y + h <= top + 0.9 * il && y + h >= top - 0.45 * il {
        return Some(("line-end", "LINE_END_TICK".into(), "barlines", 0.7));
    }
    // Rest der Systemklammer links vor den Notenlinien
    if cx < st.left + 0.3 * il && w <= 0.8 * il {
        return Some(("bracket", "BRACKET".into(), "barlines", 0.7));
    }
    // Stück eines Balkens, Taktstrichs oder einer Doppelganzen, die das Modell sieht und die schon erkannt sind
    if let Some(d) = dets.iter().filter(|d| d.prob >= 0.6 && matches!(d.class, "beam" | "barline" | "head_breve") && d.contains(cx, cy, 0.15 * il)).max_by(|a, b| a.prob.total_cmp(&b.prob)) {
        let cat = if d.class == "barline" { "barlines" } else { "stems" };
        return Some(("part", d.class.to_uppercase(), cat, d.prob as f64));
    }
    let d = dets
        .iter()
        .filter(|d| d.prob >= 0.6 && !matches!(d.class, "stem" | "beam" | "barline") && !d.class.starts_with("head_") && !d.class.starts_with("stem_"))
        .filter(|d| d.contains(cx, cy, 0.3 * il))
        .max_by(|a, b| a.prob.total_cmp(&b.prob))?;
    let cat = if d.is_accidental() {
        "accidentals"
    } else if d.class.starts_with("clef_") {
        "clefs"
    } else if d.class.starts_with("rest_") {
        "rests"
    } else if d.class.starts_with("dyn_") {
        "dynamics"
    } else if d.class.starts_with("flag") {
        "stems"
    } else {
        "articulations"
    };
    Some((d.class, d.class.to_uppercase(), cat, d.prob as f64))
}

/// Pause, die das Erkennungsmodell an dieser Stelle sicher sieht: (Dauer in Vierteln, Form).
fn det_rest(dets: &[crate::detect::Det], k: usize, cx: f64, cy: f64, il: f64) -> Option<(f64, &'static str)> {
    let d = dets
        .iter()
        .filter(|d| d.staff == k && d.prob >= 0.7 && d.class.starts_with("rest_") && d.contains(cx, cy, 0.3 * il))
        .max_by(|a, b| a.prob.total_cmp(&b.prob))?;
    Some(match d.class {
        "rest_whole" => (4.0, "WHOLE_REST"),
        "rest_half" => (2.0, "HALF_REST"),
        "rest_quarter" => (1.0, "QUARTER_REST"),
        "rest_8" => (0.5, "EIGHTH_REST"),
        "rest_16" => (0.25, "SIXTEENTH_REST"),
        "rest_32" => (0.125, "THIRTY_SECOND_REST"),
        _ => return None,
    })
}

/// C oder ¢ hinter dem Kopfbereich: liefert (rechter Rand, durchgestrichen, Umriss x,y,w,h).
fn common_time(clean: &Binary, dist: &[f32], st: &Staff, end: f64, il: f64) -> Option<(f64, bool, (f64, f64, f64, f64))> {
    let (top, bottom) = (st.top, st.bottom);
    let x_from = (end + 0.1 * il) as u32;
    let x_to = (end + 3.0 * il) as u32;
    // Tinte im Fenster sammeln: Spaltengruppen ab dem Kopfende; eine schmale erste Gruppe (übersehenes
    // Vorzeichen) wird übersprungen
    let col_ink = |x: u32| ((top - 1.2 * il) as u32..(bottom + 1.2 * il) as u32).filter(|&y| clean.get(x, y)).count();
    let mut groups: Vec<(u32, u32)> = Vec::new();
    let mut cur: Option<(u32, u32)> = None;
    let mut gap = 0;
    for x in x_from..x_to + (1.5 * il) as u32 {
        if col_ink(x) > 0 {
            cur = Some(cur.map_or((x, x), |c| (c.0, x)));
            gap = 0;
        } else if let Some(c) = cur {
            gap += 1;
            if gap as f64 > 0.3 * il {
                groups.push(c);
                cur = None;
                if groups.len() == 2 {
                    break;
                }
            }
        }
    }
    if let Some(c) = cur {
        groups.push(c);
    }
    for g in groups.iter().take(3).filter(|g| (g.1 - g.0 + 1) as f64 >= 0.8 * il) {
        if let Some(r) = common_time_at(clean, dist, top, bottom, g.0, g.1, il) {
            return Some(r);
        }
    }
    None
}

fn common_time_at(clean: &Binary, dist: &[f32], top: f64, bottom: f64, x0: u32, x1: u32, il: f64) -> Option<(f64, bool, (f64, f64, f64, f64))> {
    let w = clean.width as usize;
    let mid = (top + bottom) / 2.0;
    let bw = (x1 - x0 + 1) as f64;
    let dbg = std::env::var("OMR_HEADER").is_ok();
    if dbg {
        eprintln!("Taktzeichen? Zeile oben {top:.0}: x {x0}-{x1} ({:.1} LA)", bw / il);
    }
    if !(0.8 * il..=2.4 * il).contains(&bw) {
        return None;
    }
    let ys: Vec<u32> = ((top - 1.2 * il) as u32..(bottom + 1.2 * il) as u32).filter(|&y| (x0..=x1).any(|x| clean.get(x, y))).collect();
    let (y0, y1) = (*ys.first()? as f64, *ys.last()? as f64);
    let bh = y1 - y0 + 1.0;
    let cy = (y0 + y1) / 2.0;
    if dbg {
        eprintln!("   y {y0:.0}-{y1:.0} ({:.1} LA), Mitte {:.1}", bh / il, (cy - mid) / il);
    }
    if !(1.8 * il..=5.5 * il).contains(&bh) || (cy - mid).abs() > 0.8 * il {
        return None;
    }
    // kein Notenkopf (dicke Stelle) darin
    let maxd = (y0 as u32..=y1 as u32).flat_map(|y| (x0..=x1).map(move |x| (x, y))).map(|(x, y)| dist[y as usize * w + x as usize]).fold(0f32, f32::max);
    if maxd as f64 > 0.45 * il {
        return None;
    }
    // C-Form: nahe der Mitte links ein Bogen, dann Weiß, rechts höchstens ein schmaler Strich (¢)
    let row_ok = |y: f64| {
        let y = y as u32;
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for x in x0..=x1 {
            if clean.get(x, y) {
                match runs.last_mut() {
                    Some(r) if r.1 + 1 == x => r.1 = x,
                    _ => runs.push((x, x)),
                }
            }
        }
        let starts_left = runs.first().is_some_and(|r| (r.0 as f64) < x0 as f64 + 0.4 * il);
        // links der Bogen, dann Lücke; rechts höchstens Strich und Bogenenden (schmal)
        let white = runs.len() >= 2 && (runs[1].0 - runs[0].1) as f64 > 0.1 * il;
        let thin = runs.iter().skip(1).all(|r| ((r.1 - r.0 + 1) as f64) < 0.8 * il);
        starts_left && white && thin && runs.len() <= 3
    };
    let rows_ok = [-0.3, 0.3, -0.7, 0.7].iter().filter(|&&d| row_ok(mid + d * il)).count();
    if dbg {
        eprintln!("   C-Zeilen {rows_ok}/4, maxd {:.2}", maxd as f64 / il);
    }
    if rows_ok < 3 {
        return None;
    }
    // Bögen oben und unten über die halbe Breite
    let arc = |ya: f64, yb: f64| (x0..=x1).filter(|&x| (ya as u32..=yb as u32).any(|y| clean.get(x, y))).count() as f64 >= 0.5 * bw;
    let (ta, tb) = (arc(mid - 1.1 * il, mid - 0.45 * il), arc(mid + 0.45 * il, mid + 1.1 * il));
    if dbg {
        eprintln!("   Bögen {ta} {tb}");
    }
    if !(ta && tb) {
        return None;
    }
    // Strich: reicht deutlich über/unter das C hinaus
    let cut = bh > 3.0 * il;
    Some((x1 as f64, cut, (x0 as f64, y0, bw, bh)))
}

/// Ellipsen-Ring-Test für einen Notenkopf um (cx, cy): Anteil schwarzer Randrichtungen und
/// Schwärzung innen (ohne Notenlinien). Liefert (Rand, Innen).
fn ring_score(bin: &Binary, clean: &Binary, cx: f64, cy: f64, il: f64) -> (f64, f64) {
    let (a, b) = (0.6 * il, 0.42 * il);
    let (sn, cs) = (-0.4f64).sin_cos();
    let mut ring = 0;
    let n = 24;
    for i in 0..n {
        let t = i as f64 * std::f64::consts::TAU / n as f64;
        let (ux, uy) = (t.cos(), t.sin());
        let hit = [0.7, 0.8, 0.9, 1.0, 1.1].iter().any(|&r| {
            let (ex, ey) = (a * r * ux, b * r * uy);
            let x = cx + ex * cs - ey * sn;
            let y = cy + ex * sn + ey * cs;
            x >= 0.0 && y >= 0.0 && bin.get(x as u32, y as u32)
        });
        ring += hit as usize;
    }
    let mut inner = 0;
    let mut tot = 0;
    for dy in -2..=2 {
        for dx in -3..=3 {
            let x = cx + dx as f64 * 0.08 * il;
            let y = cy + dy as f64 * 0.07 * il;
            if x >= 0.0 && y >= 0.0 {
                tot += 1;
                inner += clean.get(x as u32, y as u32) as usize;
            }
        }
    }
    (ring as f64 / n as f64, inner as f64 / tot.max(1) as f64)
}

/// Bester Notenkopf in der Nähe von (cx, cy) (± r Pixel-Schritte von 0,1 LA): (x, y, gefüllt, Güte).
fn head_near(bin: &Binary, clean: &Binary, cx: f64, cy: f64, il: f64, r: f64) -> Option<(f64, f64, bool, f64)> {
    let mut best: Option<(f64, f64, bool, f64)> = None;
    let st = 0.1 * il;
    let n = r as i32;
    for iy in -n..=n {
        for ix in -n..=n {
            let (x, y) = (cx + ix as f64 * st, cy + iy as f64 * st);
            let (ring, inner) = ring_score(bin, clean, x, y, il);
            if ring < 0.9 {
                continue;
            }
            let (filled, score) = if inner > 0.85 { (true, ring + inner - 1.0) } else if inner < 0.3 { (false, ring - inner) } else { continue };
            if best.is_none_or(|b| score > b.3) {
                best = Some((x, y, filled, score));
            }
        }
    }
    best
}

/// Kopf am Halsende: Hals oben → Kopf unten links, Hals unten → Kopf oben rechts.
fn head_at_stem_end(bin: &Binary, clean: &Binary, sx: f64, ey: f64, up: bool, il: f64) -> Option<(f64, f64, bool, f64)> {
    let cx = if up { sx - 0.55 * il } else { sx + 0.55 * il };
    let cy = if up { ey - 0.15 * il } else { ey + 0.15 * il };
    head_near(bin, clean, cx, cy, il, 3.0)
}

/// Achtelpause & Co.: Anzahl der runden Köpfchen links am Schrägstrich (1 = Achtel, 2 = 16tel, 3 = 32tel).
fn short_rest(clean: &Binary, labels: &[u32], id: u32, c: &Comp, dist: &[f32], il: f64) -> Option<u8> {
    let r = short_rest_inner(clean, labels, id, c, dist, il);
    if std::env::var("OMR_DEBUG_RESTS").is_ok() && (c.h() as f64) > 1.5 * il && (c.h() as f64) < 5.5 * il && (c.w() as f64) < 2.0 * il {
        eprintln!("kurze Pause? x {} y {} w {} h {} → {:?}", c.x0, c.y0, c.w(), c.h(), r);
    }
    r.ok()
}

fn short_rest_inner(clean: &Binary, labels: &[u32], id: u32, c: &Comp, dist: &[f32], il: f64) -> Result<u8, &'static str> {
    let (cw, ch) = (c.w() as f64, c.h() as f64);
    if !(ch >= 1.5 * il && ch <= 5.5 * il && cw >= 0.6 * il && cw <= 2.0 * il) {
        return Err("0");
    }
    let w = clean.width as usize;
    // dicke Stellen (Köpfchen) sammeln und zu Klecksen zusammenfassen
    let mut blobs: Vec<(f64, f64, u32)> = Vec::new();
    for y in c.y0..=c.y1 {
        for x in c.x0..=c.x1 {
            let i = y as usize * w + x as usize;
            if labels[i] != id || (dist[i] as f64) < 0.21 * il {
                continue;
            }
            let (fx, fy) = (x as f64, y as f64);
            match blobs.iter_mut().find(|b| (b.0 / b.2 as f64 - fx).abs() < 0.5 * il && (b.1 / b.2 as f64 - fy).abs() < 0.5 * il) {
                Some(b) => {
                    b.0 += fx;
                    b.1 += fy;
                    b.2 += 1;
                }
                None => blobs.push((fx, fy, 1)),
            }
        }
    }
    let mut raw_blobs: Vec<(f64, f64)> = blobs.iter().map(|b| (b.0 / b.2 as f64, b.1 / b.2 as f64)).collect();
    raw_blobs.sort_by(|a, b| a.1.total_cmp(&b.1));
    // Kleckse auf gleicher Höhe gehören zu einem Köpfchen (unscharfe Scans): linke Lage zählt
    let mut blobs: Vec<(f64, f64)> = Vec::new();
    for b in raw_blobs {
        match blobs.last_mut() {
            Some(l) if (b.1 - l.1).abs() < 0.45 * il => {
                l.0 = l.0.min(b.0);
                l.1 = (l.1 + b.1) / 2.0;
            }
            _ => blobs.push(b),
        }
    }
    let n = blobs.len();
    if !(1..=3).contains(&n) {
        return Err("1");
    }
    // Köpfchen links, untereinander im Abstand ~1 Linienabstand, oben beginnend
    if blobs.iter().any(|b| b.0 > c.x0 as f64 + 0.62 * cw) || blobs[0].1 - (c.y0 as f64) > 1.15 * il {
        if std::env::var("OMR_DEBUG_RESTS").is_ok() {
            eprintln!("   Kleckse {:?} (x0 {} y0 {} cw {cw})", blobs, c.x0, c.y0);
        }
        return Err("2");
    }
    if blobs.windows(2).any(|p| p[1].1 - p[0].1 < 0.6 * il || p[1].1 - p[0].1 > 1.5 * il) {
        return Err("3");
    }
    // Strich reicht unter das letzte Köpfchen und ist schräg (oben rechts → unten links)
    if c.y1 as f64 - blobs[n - 1].1 < 0.7 * il {
        return Err("4");
    }
    let row_x = |y: u32| -> Option<f64> {
        let xs: Vec<u32> = (c.x0..=c.x1).filter(|&x| labels[y as usize * w + x as usize] == id).collect();
        (!xs.is_empty()).then(|| xs.iter().sum::<u32>() as f64 / xs.len() as f64)
    };
    let bottom = row_x(c.y1.saturating_sub((0.15 * il) as u32).max(c.y0)).ok_or("bottom")?;
    let right_top = (c.y0..=c.y0 + (0.6 * il) as u32)
        .filter_map(|y| (c.x0..=c.x1).rev().find(|&x| labels[y as usize * w + x as usize] == id))
        .max().ok_or("top")? as f64;
    if right_top - bottom < 0.25 * il {
        return Err("5");
    }
    // Höhe passt zur Zahl der Köpfchen
    if ch > (n as f64 + 1.8) * il {
        return Err("6");
    }
    // unter dem letzten Köpfchen nur ein dünner, gerader Schrägstrich (die Viertelpause hat
    // dort einen dicken Haken): jede Zeile höchstens ein schmaler Lauf
    let ya = (blobs[n - 1].1 + 0.55 * il) as u32;
    let yb = (c.y1 as f64 - 0.15 * il) as u32;
    let mut prev: Option<f64> = None;
    for y in ya..=yb.max(ya) {
        let xs: Vec<u32> = (c.x0..=c.x1).filter(|&x| labels[y as usize * w + x as usize] == id).collect();
        let Some((&a, &b)) = xs.first().zip(xs.last()) else { continue };
        if (b - a + 1) as f64 > 0.5 * il || (b - a + 1) as usize != xs.len() {
            return Err("7");
        }
        // Mitte wandert stetig nach links
        let m = (a + b) as f64 / 2.0;
        if let Some(p) = prev {
            if m > p + 0.15 * il {
                return Err("8");
            }
        }
        prev = Some(m);
    }
    Ok(n as u8)
}

/// Faulenzer (Takt-Wiederholungszeichen): liefert die Mitte.
fn simile(clean: &Binary, comps: &[Comp], c: &Comp, il: f64) -> Option<f64> {
    let (cw, ch) = (c.w() as f64, c.h() as f64);
    if !(ch >= 1.4 * il && ch <= 3.6 * il && cw >= 0.9 * il && cw <= 2.6 * il) {
        return None;
    }
    // Schräg nach rechts oben: oben schwarz rechts, unten links
    let band = (0.25 * il).max(1.0) as u32;
    let mean_x = |ya: u32, yb: u32| -> Option<f64> {
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in ya..=yb {
            for x in c.x0..=c.x1 {
                if clean.get(x, y) {
                    sum += x as f64;
                    n += 1.0;
                }
            }
        }
        (n > 0.0).then(|| sum / n)
    };
    let top = mean_x(c.y0, c.y0 + band)?;
    let bot = mean_x(c.y1.saturating_sub(band), c.y1)?;
    if top - bot < 0.5 * cw {
        return None;
    }
    // dick: mittlere Zeile hat einen Schwarzlauf von ~0,4–1,2 LA
    let mid = (c.y0 + c.y1) / 2;
    let run = (c.x0..=c.x1).map(|x| hrun(clean, x, mid)).max().unwrap_or(0) as f64;
    if !(0.35 * il..=1.3 * il).contains(&run) {
        return None;
    }
    let dot = |want_left: bool| {
        comps.iter().any(|d| {
            let (dw, dh) = (d.w() as f64, d.h() as f64);
            let (dx, dy) = (d.cx(), d.cy());
            dw >= 0.3 * il && dw <= 0.85 * il && dh >= 0.3 * il && dh <= 0.85 * il && d.fill() > 0.55
                && dy > c.y0 as f64 - 0.3 * il && dy < c.y1 as f64 + 0.3 * il
                && if want_left { dx < c.cx() && dx > c.x0 as f64 - 0.8 * il && dy < c.cy() } else { dx > c.cx() && dx < c.x1 as f64 + 0.8 * il && dy > c.cy() }
        })
    };
    (dot(true) && dot(false)).then(|| c.cx())
}

fn ch_of(c: &Comp) -> f64 {
    c.h() as f64
}

/// Hilfslinien unter/über Köpfen außerhalb der Notenzeile (nur fürs Overlay).
fn ledgers(bin: &Binary, staves: &[Staff], heads: &[Head], il: f64, _line: f64, overlay: &mut Vec<Symbol>) {
    for h in heads {
        let s = &staves[h.staff];
        let n = if h.steps <= -2 { (-h.steps) / 2 } else if h.steps >= 10 { (h.steps - 8) / 2 } else { 0 };
        for i in 1..=n {
            let y = if h.steps < 0 { line_y(s, 4, h.x) + i as f64 * il } else { line_y(s, 0, h.x) - i as f64 * il };
            if y < 0.0 || y >= bin.height as f64 {
                continue;
            }
            overlay.push(sym("ledger", "LEDGER", "ledgers", h.x - 1.0 * il, y - 0.1 * il, 2.0 * il, 0.2 * il, 0.7, h.staff));
        }
    }
}

#[cfg(test)]
mod tests_key {
    use super::*;

    fn best(old: i32, seen: &[(char, f64)]) -> i32 {
        let cost = |new: i32| key_change_signs(old, new, Clef::Treble).iter().map(|w| sign_distance(seen, w) / seen.len().max(w.len()) as f64).fold(f64::MAX, f64::min);
        (-7..=7).filter(|&n| n != old).min_by(|&a, &b| cost(a).total_cmp(&cost(b))).unwrap()
    }

    #[test]
    fn tonartwechsel_aus_vorzeichen() {
        // 1 ♯ → 4 ♯ ohne Auflösung
        assert_eq!(best(1, &[('#', 8.0), ('#', 5.1), ('#', 8.9), ('#', 6.0)]), 4);
        // 4 ♭ → 1 ♭: drei Auflösungszeichen, eins davon als ♯ gelesen
        assert_eq!(best(-4, &[('n', 7.1), ('#', 3.2), ('n', 6.0), ('b', 4.2)]), -1);
        // 2 ♯ → keine Vorzeichen
        assert_eq!(best(2, &[('n', 8.0), ('n', 5.0)]), 0);
    }
}
