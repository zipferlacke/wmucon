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
    /// Brevis (Doppelganze: hohler Kopf zwischen senkrechten Strichen)
    pub breve: bool,
    /// Kein sicherer Punkt gefunden, aber rechts neben dem Kopf liegt ein punktartiger Fleck
    /// (z. B. auf einer Notenlinie) – Hinweis für die Takt-Reparatur
    pub dot_maybe: bool,
    /// vom Nutzer festgelegter Notenwert (Viertel, ohne Punkt)
    pub forced: Option<f64>,
    /// vom Nutzer festgelegt: punktiert ja/nein
    pub forced_dot: Option<bool>,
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
    /// Quintenzirkel: +n Kreuze, −n Be
    pub key: i32,
    /// Ende des Kopfbereichs (x)
    pub end: f64,
    pub time_sig: bool,
    /// Taktzeichen statt Ziffern: `common` (C) oder `cut` (¢, Alla breve)
    pub time_symbol: Option<&'static str>,
}

pub struct PageSymbols {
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

/// Fleck mit dem Zeichenmodell im Maßstab der Notenzeile ansehen (wie „Bereich prüfen“: Mitte und
/// vier Stellen darum). Ist er sicher ein ♭/♯/♮ und steht rechts daneben eine Note ohne Vorzeichen,
/// bekommt sie es (und es wird gezeichnet) → `true`.
fn accidental_from_blob(g: &image::GrayImage, staves: &[Staff], heads: &mut [Head], overlay: &mut Vec<Symbol>, (x, y, w, h): (f64, f64, f64, f64), k: usize) -> bool {
    let sil = staff_il(staves, k, x + w / 2.0);
    if w > 2.0 * sil || h > 4.5 * sil || h < 0.8 * sil {
        return false;
    }
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    // nur wenn rechts daneben überhaupt eine Note ohne Vorzeichen steht (spart das Modell)
    let near = |hd: &Head| hd.staff == k && hd.acc.is_none() && hd.x > cx && hd.x - cx < 3.0 * sil && (hd.y - cy).abs() < 1.2 * sil;
    if !heads.iter().any(near) {
        return false;
    }
    let mut pos = vec![(cx, cy, sil)];
    for (dx, dy) in [(-0.3, 0.0), (0.3, 0.0), (0.0, -0.3), (0.0, 0.3)] {
        pos.push((cx + dx * w.min(2.0 * sil), cy + dy * h.min(2.0 * sil), sil));
    }
    let mut best: Option<(Acc, f32)> = None;
    for r in crate::glyphs::classify_scaled(g, &pos) {
        for (c, p) in [(r.class, r.prob), (r.second, r.second_prob)] {
            let acc = match c {
                "flat" => Acc::Flat,
                "sharp" => Acc::Sharp,
                "natural" => Acc::Natural,
                _ => continue,
            };
            if best.is_none_or(|b| p > b.1) {
                best = Some((acc, p));
            }
        }
    }
    let Some((acc, p)) = best.filter(|b| b.1 >= 0.65) else { return false };
    if std::env::var("OMR_ACC").is_ok() {
        eprintln!("Fleck → Vorzeichen {x:.0},{y:.0} {w:.0}x{h:.0}: {acc:?} {p:.2}");
    }
    let Some(hd) = heads.iter_mut().filter(|hd| near(hd)).min_by(|a, b| (a.x - cx).total_cmp(&(b.x - cx))) else { return false };
    hd.acc = Some(acc);
    let shape = match acc {
        Acc::Sharp => "SHARP",
        Acc::Flat => "FLAT",
        _ => "NATURAL",
    };
    overlay.push(sym("alter", shape, "accidentals", x, y, w, h, p as f64, k));
    true
}

/// Sieht das Zeichenmodell (Mitte und vier Stellen darum, im Maßstab der Notenzeile) hier eher ein
/// Vorzeichen als eine Pause?
fn looks_like_accidental(g: &image::GrayImage, staves: &[Staff], k: usize, (x, y, w, h): (f64, f64, f64, f64)) -> bool {
    let sil = staff_il(staves, k, x + w / 2.0);
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let mut pos = vec![(cx, cy, sil)];
    for (dx, dy) in [(-0.3, 0.0), (0.3, 0.0), (0.0, -0.3), (0.0, 0.3)] {
        pos.push((cx + dx * w.min(2.0 * sil), cy + dy * h.min(2.0 * sil), sil));
    }
    let (mut acc, mut rest) = (0f32, 0f32);
    for r in crate::glyphs::classify_scaled(g, &pos) {
        for (c, p) in [(r.class, r.prob), (r.second, r.second_prob)] {
            if matches!(c, "sharp" | "flat" | "natural") {
                acc = acc.max(p);
            } else if c.starts_with("rest") {
                rest = rest.max(p);
            }
        }
    }
    acc > rest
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
pub fn detect(bin: &Binary, raw: &Binary, scale: &Scale, staves: &[Staff]) -> PageSymbols {
    detect_with(None, bin, raw, scale, staves, None, &[])
}

/// Wie [`detect`], mit KI-Karte: Notenköpfe kommen dann aus der Karte (genauer bei Scans).
/// `corr`: Korrekturen des Nutzers („hier ist eine Note / ein ♭ / nichts“), werden zuletzt angewandt.
pub fn detect_with(
    gray: Option<&image::GrayImage>,
    bin: &Binary,
    raw: &Binary,
    scale: &Scale,
    staves: &[Staff],
    ai: Option<&crate::ai::SegMap>,
    corr: &[(crate::page::Region, crate::page::Hint)],
) -> PageSymbols {
    crate::memo::timed("zeichen-gesamt", || {
    use crate::page::Hint;
    let inside = |r: &crate::page::Region, x: f64, y: f64| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h;
    let il = scale.interline as f64;
    let clean = remove_staff_lines(bin, staves, scale.line);
    let (blab, bcomps) = components(&clean, true);
    let mut overlay: Vec<Symbol> = Vec::new();
    // Erkennungsmodell: alle Zeichen jeder Notenzeile auf einmal (sieht den Zusammenhang, z. B. ein
    // von der Linie zerteiltes ♯ oder ein ♭, dessen Strich wie ein Hals aussieht)
    let dets: Vec<crate::detect::Det> = gray.map(|g| crate::detect::detect_page(g, staves)).unwrap_or_default();
    if std::env::var("OMR_DET").is_ok() {
        for d in dets.iter().filter(|d| std::env::var("OMR_DET").as_deref() == Ok("alle") || !(d.is_stem() || matches!(d.class, "head_filled" | "beam" | "barline"))) {
            eprintln!("Modell: {} {:.2} bei {:.0},{:.0} ({:.0}×{:.0}) Zeile {}", d.class, d.prob, d.x, d.y, d.w, d.h, d.staff);
        }
    }
    // Köpfe direkt vom Erkennungsmodell statt aus der KI-Karte (OMR_DETHEADS=1, Versuch)
    let det_heads_mode = ai.is_none() && !dets.is_empty() && std::env::var("OMR_DETHEADS").as_deref() == Ok("1");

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
            let best = dets
                .iter()
                .filter(|d| d.staff == k && d.class.starts_with("clef_") && d.prob >= 0.6 && d.x > s.left - 1.0 * il && d.x < s.left + 4.0 * il)
                .max_by(|a, b| a.prob.total_cmp(&b.prob));
            if let Some(d) = best {
                let c = match d.class {
                    "clef_g" => Clef::Treble,
                    "clef_f" => Clef::Bass,
                    _ => Clef::Alto,
                };
                if c != headers[k].clef {
                    headers[k].clef = c;
                    let shape = match c {
                        Clef::Treble => "G_CLEF",
                        Clef::Bass => "F_CLEF",
                        Clef::Alto => "C_CLEF",
                    };
                    if let Some(o) = overlay.iter_mut().find(|o| o.kind == "clef" && o.staff == Some(k as i64)) {
                        o.shape = shape.into();
                    }
                }
            }
        }
    }
    // Tonart mit dem Zeichen-Klassifikator vervollständigen: weitere ♭/♯ direkt hinter den
    // erkannten, wenn sie an der Stelle stehen, an der das nächste Tonart-Vorzeichen stehen muss
    if let Some(g) = gray {
        const FLATS: [i32; 7] = [4, 7, 3, 6, 2, 5, 1];
        const SHARPS: [i32; 7] = [8, 5, 9, 6, 3, 7, 4];
        for (k, st) in staves.iter().enumerate() {
            let off = match headers[k].clef {
                Clef::Treble => 0,
                Clef::Bass => -2,
                Clef::Alto => -1,
            };
            // Senkrechte Striche hinter dem bisherigen Kopfbereich: ♭ hat einen, ♯ zwei. Jeder Kandidat
            // muss an der Höhe des nächsten Tonart-Vorzeichens stehen und vom Klassifikator bestätigt werden.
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
                for (kind, list, dx, dy) in [("flat", &FLATS, 0.3, 0.7), ("sharp", &SHARPS, 0.2, 0.0)] {
                    if (kind == "flat" && headers[k].key > 0) || (kind == "sharp" && headers[k].key < 0) {
                        continue;
                    }
                    let y_pitch = bottom - (list[n] + off) as f64 * half;
                    if (mid - (y_pitch - dy * il)).abs() > 0.7 * il {
                        continue;
                    }
                    let r = crate::glyphs::classify(g, il, &[(sx + dx * il, mid)]);
                    let Some(r) = r.first().copied() else { continue };
                    if std::env::var("OMR_GLYPHS").is_ok() {
                        eprintln!("Tonart Zeile {k} (bisher {}): Strich x {sx:.0} → {} {:.2}", headers[k].key, r.class, r.prob);
                    }
                    if r.class == kind && r.prob >= 0.7 {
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
        let dist0 = distance(&clean);
        for (k, st) in staves.iter().enumerate() {
            if let Some((x1, cut, bbox)) = common_time(&clean, &dist0, st, headers[k].end, il) {
                headers[k].end = x1;
                headers[k].time_sig = true;
                headers[k].time_symbol = Some(if cut { "cut" } else { "common" });
                overlay.push(sym("time-symbol", if cut { "CUT_TIME" } else { "COMMON_TIME" }, "time", bbox.0, bbox.1, bbox.2, bbox.3, 0.7, k));
            }
        }
    }

    // ------------------------------------------------------------ 3. Notenköpfe
    let dist = distance(&clean);
    let w = clean.width as usize;
    let mut heads: Vec<Head> = Vec::new();
    let r_min = (il * 0.30) as f32;
    let nms = (il * 0.45) as i64;
    for y in 1..clean.height as usize - 1 {
        for x in 1..w - 1 {
            let d = dist[y * w + x];
            if d < r_min {
                continue;
            }
            // lokales Maximum im Fenster
            let mut is_max = true;
            'win: for dy in -nms..=nms {
                for dx in -nms..=nms {
                    let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                    if xx < 0 || yy < 0 || xx >= w as i64 || yy >= clean.height as i64 {
                        continue;
                    }
                    let o = dist[yy as usize * w + xx as usize];
                    if o > d || (o == d && (dy < 0 || (dy == 0 && dx < 0))) {
                        is_max = false;
                        break 'win;
                    }
                }
            }
            if !is_max {
                continue;
            }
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
            heads.push(Head { outer_w: 0.0, x: fx, y: fy, filled: true, staff: k, steps: steps_of(k, fx, fy), stem: None, dot: false, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf });
        }
    }

    // hohle Köpfe: eingeschlossene Weißflächen im ORIGINALbild (mit Linien). Liegt der Kopf auf
    // einer Linie (oder Hilfslinie), teilt sie das Loch in zwei Hälften → wieder zusammenfügen.
    let (_wlab, wcomps) = components(bin, false);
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
        heads.push(Head { outer_w: ox1 - ox0 + 1.0, x: fx, y: fy, filled: false, staff: k, steps: steps_of(k, fx, fy), stem: None, dot: false, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf: 0.75 });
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
        heads.push(Head { outer_w: 1.0 * il, x: fx, y: fy, filled: false, staff: k, steps: steps_of(k, fx, fy), stem: None, dot: false, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf: 0.6 });
    }
    // Köpfe vom Erkennungsmodell: Lage auf Linie/Zwischenraum einrasten, Kopfart vom Modell
    if det_heads_mode {
        let mut dh: Vec<Head> = Vec::new();
        for d in dets.iter().filter(|d| d.class.starts_with("head_") && d.prob >= 0.5) {
            let Some(k) = staff_of(d.x, d.y) else { continue };
            if d.x < headers[k].end + 0.2 * il {
                continue;
            }
            let sp = steps_of(k, d.x, d.y);
            let bottom = line_y(&staves[k], 4, d.x);
            let fy = bottom - sp as f64 * (bottom - line_y(&staves[k], 0, d.x)) / 8.0;
            // gefüllt: Modell, bei Unsicherheit die Schwärzung innen
            let filled = if d.prob >= 0.7 {
                d.class == "head_filled"
            } else {
                [-0.12, 0.0, 0.12].iter().map(|dx| ring_score(bin, &clean, d.x + dx * il, fy, il).1).fold(1.0, f64::min) > 0.55
            };
            if dh.iter().any(|u| u.staff == k && u.steps == sp && (u.x - d.x).abs() < 0.8 * il) {
                continue;
            }
            dh.push(Head {
                outer_w: 1.3 * il,
                x: d.x,
                y: fy,
                filled,
                staff: k,
                steps: sp,
                stem: None,
                dot: false,
                acc: None,
                breve: d.class == "head_breve",
                dot_maybe: false,
                forced: None,
                forced_dot: None,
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
        heads = dh;
    }
    // KI-Karte vorhanden: Notenköpfe aus der Karte (Akkorde werden in einzelne Köpfe zerlegt)
    if let Some(map) = ai {
        let mask = Binary {
            width: map.width,
            height: map.height,
            data: map.cls.iter().map(|&c| c == crate::ai::NOTEHEAD).collect(),
        };
        let (mlab, mcomps) = components(&mask, true);
        let sc = map.scale;
        let mut ai_heads: Vec<Head> = Vec::new();
        for (ci, c) in mcomps.iter().enumerate() {
            let (x0, y0, x1, y1) = (c.x0 as f64 / sc, c.y0 as f64 / sc, (c.x1 + 1) as f64 / sc, (c.y1 + 1) as f64 / sc);
            let (cw, ch) = (x1 - x0, y1 - y0);
            if cw < 0.5 * il || ch < 0.4 * il || cw > 3.0 * il || ch > 6.0 * il || (c.area as f64) / (sc * sc) < 0.35 * il * il {
                continue;
            }
            // Spaltenweise: Sekunden liegen nebeneinander → breite Flecken in zwei Hälften teilen
            let cols: Vec<(f64, f64)> = if cw > 1.75 * il { vec![(x0, (x0 + x1) / 2.0), ((x0 + x1) / 2.0, x1)] } else { vec![(x0, x1)] };
            for (cx0, cx1) in cols {
                // Zeilenprofil dieser Spalte (Kartenpixel)
                let (mx0, mx1) = ((cx0 * sc) as u32, ((cx1 * sc) as u32).min(map.width - 1));
                let rows: Vec<(f64, u32)> = (c.y0..=c.y1)
                    .map(|my| {
                        let n = (mx0..=mx1).filter(|&mx| mlab[(my * map.width + mx) as usize] == ci as u32 + 1).count() as u32;
                        (my as f64 / sc, n)
                    })
                    .collect();
                let ys: Vec<f64> = rows.iter().filter(|r| r.1 > 0).map(|r| r.0).collect();
                let (Some(&ya), Some(&yb)) = (ys.first(), ys.last()) else { continue };
                let hh = yb - ya + 1.0 / sc;
                // Köpfe auf Linien-/Zwischenraumhöhen suchen: je Höhe Anteil Kartenpixel in einem Band
                // von ±0,4 LA; die besten Höhen mit mindestens einer Terz Abstand nehmen
                let cyb = (ya + yb) / 2.0;
                let Some(k0) = staff_of((cx0 + cx1) / 2.0, cyb) else { continue };
                let xm = (cx0 + cx1) / 2.0;
                let bottom0 = line_y(&staves[k0], 4, xm);
                let half0 = (bottom0 - line_y(&staves[k0], 0, xm)) / 8.0;
                let band = |y: f64| -> f64 {
                    let (my0, my1) = (((y - 0.4 * il) * sc).max(0.0) as u32, ((y + 0.4 * il) * sc) as u32);
                    let mut n = 0;
                    let mut tot = 0;
                    for my in my0..=my1.min(map.height - 1) {
                        for mx in mx0..=mx1 {
                            tot += 1;
                            n += (mlab[(my * map.width + mx) as usize] == ci as u32 + 1) as usize;
                        }
                    }
                    n as f64 / tot.max(1) as f64
                };
                let s_lo = ((bottom0 - (yb - 0.3 * il)) / half0).ceil() as i32;
                let s_hi = ((bottom0 - (ya + 0.3 * il)) / half0).floor() as i32;
                let mut cand: Vec<(i32, f64)> = (s_lo..=s_hi.max(s_lo)).map(|sp| (sp, band(bottom0 - sp as f64 * half0))).collect();
                cand.sort_by(|a, b| b.1.total_cmp(&a.1));
                let best = cand.first().map(|c| c.1).unwrap_or(0.0);
                let mut picks: Vec<i32> = Vec::new();
                for (sp, v) in cand {
                    if v >= 0.6 * best && picks.iter().all(|&q| (q - sp).abs() >= 2) {
                        picks.push(sp);
                    }
                }
                let _ = hh;
                let n = picks.len();
                for j in 0..n {
                    let fy = bottom0 - picks[j] as f64 * half0;
                    // x-Mitte dieses Kopfes aus den Kartenpixeln seiner Höhe
                    let (mut sx, mut cnt) = (0.0, 0.0);
                    let (my0, my1) = (((fy - 0.35 * il) * sc) as u32, ((fy + 0.35 * il) * sc) as u32);
                    for my in my0.max(c.y0)..=my1.min(c.y1) {
                        for mx in mx0..=mx1 {
                            if mlab[(my * map.width + mx) as usize] == ci as u32 + 1 {
                                sx += mx as f64 / sc;
                                cnt += 1.0;
                            }
                        }
                    }
                    if cnt == 0.0 {
                        continue;
                    }
                    let fx = sx / cnt;
                    let Some(k) = staff_of(fx, fy) else { continue };
                    if fx < headers[k].end + 0.2 * il {
                        continue;
                    }
                    // auf Linie/Zwischenraum einrasten (genauere Mitte für den Füll-Test)
                    let sp = steps_of(k, fx, fy);
                    let bottom = line_y(&staves[k], 4, fx);
                    let fy = bottom - sp as f64 * (bottom - line_y(&staves[k], 0, fx)) / 8.0;
                    // gefüllt oder hohl: Schwärzung innen (ohne Notenlinien), bestes von drei x-Lagen
                    let inner = [-0.12, 0.0, 0.12].iter().map(|dx| ring_score(bin, &clean, fx + dx * il, fy, il).1).fold(1.0, f64::min);
                    let filled = inner > 0.55;
                    ai_heads.push(Head {
                        outer_w: 1.3 * il,
                        x: fx,
                        y: fy,
                        filled,
                        staff: k,
                        steps: steps_of(k, fx, fy),
                        stem: None,
                        dot: false,
                        acc: None,
                        breve: false, dot_maybe: false, forced: None, forced_dot: None,
                        conf: 0.9,
                    });
                }
            }
        }
        // doppelte Köpfe (gleiche Zeile und Höhe, fast gleiche Stelle) zusammenfassen
        let mut uniq: Vec<Head> = Vec::new();
        for h in ai_heads {
            if let Some(u) = uniq.iter_mut().find(|u| u.staff == h.staff && u.steps == h.steps && (u.x - h.x).abs() < 0.8 * il) {
                u.x = (u.x + h.x) / 2.0;
                u.filled |= h.filled;
                continue;
            }
            uniq.push(h);
        }
        heads = uniq;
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
                        heads.push(Head { outer_w: 1.3 * il, x: cx, y: fy, filled: v < 2.0, staff: k, steps: sp, stem: None, dot: false, acc: None, breve: false, dot_maybe: false, forced: Some(v), forced_dot: None, conf: 1.0 });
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
                    heads.push(Head { outer_w: 1.3 * il, x: cx, y: fy, filled: *h == Hint::Head, staff: k, steps: sp, stem: None, dot: false, acc: None, breve: *h == Hint::Breve, dot_maybe: false, forced: None, forced_dot: None, conf: 1.0 });
                }
            }
            _ => {}
        }
    }
    let mut stems: Vec<Stem> = Vec::new();
    let mut barlines: Vec<Barline> = Vec::new();
    let mut loose: Vec<Seg> = Vec::new();
    for sg in segs {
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
        if ai.is_none() && !det_heads_mode && !bar_like && len >= 2.5 * il && len <= 6.0 * il {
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
            if let Some((cx, cy, filled, up, _)) = best {
                if let Some(k) = staff_of(cx, cy) {
                    if cx > headers[k].end + 0.3 * il && !heads.iter().any(|h| (h.x - cx).abs() < 0.6 * il && (h.y - cy).abs() < 0.4 * il) {
                        let idx = stems.len();
                        heads.push(Head { outer_w: 1.2 * il, x: cx, y: cy, filled, staff: k, steps: steps_of(k, cx, cy), stem: Some(idx), dot: false, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf: 0.6 });
                        stems.push(Stem { x: sg.x, y0: sg.y0, y1: sg.y1, up, heads: vec![heads.len() - 1], flags: 0, beamed: false });
                        continue;
                    }
                }
            }
        }
        loose.push(sg);
    }
    // Akkorde: weitere (v. a. hohle) Köpfe am Hals übereinander suchen (die KI-Karte kennt sie schon)
    for si in 0..if ai.is_some() || det_heads_mode { 0 } else { stems.len() } {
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
                    heads.push(Head { outer_w: 1.2 * il, x: hx, y: hy, filled: f, staff: k, steps: steps_of(k, hx, hy), stem: Some(si), dot: false, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf: 0.55 });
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
        if h.filled && h.stem.is_none() && h.conf < 0.9 {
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
        // hohler „Kopf“ am Hals einer gefüllten Note: Lücke zwischen zwei Fähnchen/Balken
        if !h.filled {
            if let Some(si) = h.stem {
                if stems[si].heads.iter().any(|&j| heads[j].filled) {
                    keep[i] = false;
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
    // Fähnchen mit dem Zeichen-Klassifikator gegenprüfen (nur Hälse ohne Balken): das Fenster
    // liegt dort, wo das Fähnchen vom Halsende herabhängt
    if let Some(g) = gray {
        let idx: Vec<usize> = (0..stems.len()).filter(|&i| !stems[i].beamed && !stems[i].heads.is_empty() && stems[i].heads.iter().all(|&h| heads[h].filled)).collect();
        let centers: Vec<(f64, f64)> = idx
            .iter()
            .map(|&i| {
                let st = &stems[i];
                let (tip, dir) = if st.up { (st.y0, 1.0) } else { (st.y1, -1.0) };
                (st.x + 0.55 * il, tip + dir * 1.3 * il)
            })
            .collect();
        let res = crate::glyphs::classify(g, il, &centers);
        for (n, &i) in idx.iter().enumerate() {
            let Some(r) = res.get(n) else { break };
            let want = match r.class {
                "flag8" => Some(1),
                "flag16" => Some(2),
                "flag32" => Some(3),
                _ => None,
            };
            if std::env::var("OMR_GLYPHS").is_ok() {
                eprintln!("Fähnchen? Hals x {:.0}: klassisch {} → {} {:.2}", stems[i].x, stems[i].flags, r.class, r.prob);
            }
            match want {
                Some(f) if r.prob >= 0.8 && f != stems[i].flags => stems[i].flags = f,
                // sicher kein Fähnchen (Kopf/Linie/Hintergrund an der Stelle)
                None if stems[i].flags > 0 && r.prob >= 0.92 && matches!(r.class, "background" | "head_filled" | "head_half") => stems[i].flags = 0,
                _ => {}
            }
        }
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
    // Notenmodell: je Kopf ein größerer Ausschnitt mit Hals, Balken/Fähnchen und Punkt. Wo es sich
    // sicher ist, gilt seine Antwort (Kopfart, Hals vorhanden, Anzahl Fähnchen/Balken, Punkt).
    // Köpfe, die die Kopfsuche übersehen hat (Akkorde mit eng liegenden Köpfen, Köpfe an Hilfslinien
    // neben Liedtext): entlang jedes Halses am Kopfende auf dem Raster der Notenzeile nachsehen, ob
    // das Notenmodell dort sicher einen Kopf sieht – passend zur Halsrichtung.
    if let Some(g) = gray.filter(|_| std::env::var("OMR_NO_CAND").is_err()) {
        let mut cand: Vec<(f64, f64, usize, usize)> = Vec::new(); // x, y, Hals, Zeile
        for (si, st) in stems.iter().enumerate() {
            let k = match st.heads.first() {
                Some(&h) => heads[h].staff,
                None => match staves.iter().enumerate().min_by(|a, b| {
                    let d = |s: &Staff| ((line_y(s, 0, st.x) + line_y(s, 4, st.x)) / 2.0 - (st.y0 + st.y1) / 2.0).abs();
                    d(a.1).total_cmp(&d(b.1))
                }) {
                    Some((k, _)) => k,
                    None => continue,
                },
            };
            let bottom = line_y(&staves[k], 4, st.x);
            let half = (bottom - line_y(&staves[k], 0, st.x)) / 8.0;
            let il = 2.0 * half; // Linienabstand dieser Zeile
            let end = if st.up { st.y1 } else { st.y0 };
            let inward = if st.up { -1.0 } else { 1.0 };
            for side in [if st.up { -0.6 } else { 0.6 }] {
                let hx = st.x + side * il;
                let s_end = ((bottom - end) / half).round() as i32;
                for ds in -3..=6 {
                    let sp = s_end - (ds as f64 * inward) as i32;
                    let hy = bottom - sp as f64 * half;
                    // nur am Hals entlang (nicht darüber hinaus)
                    if hy < st.y0 - 1.6 * il || hy > st.y1 + 1.6 * il {
                        continue;
                    }
                    // Abstand zu vorhandenen Köpfen: mindestens eine Terz (sonst sieht das Modell den
                    // Nachbarkopf im Ausschnitt)
                    if heads.iter().any(|h| (h.x - hx).abs() < 1.3 * il && (h.y - hy).abs() < 0.9 * il) {
                        continue;
                    }
                    // Tinte im Kopfbereich (hohle Köpfe: Rand) – leere Stellen gar nicht erst prüfen
                    if fill_ratio(bin, hx - 0.55 * il, hy - 0.4 * il, hx + 0.55 * il, hy + 0.4 * il) < 0.18 {
                        continue;
                    }
                    cand.push((hx, hy, si, k));
                }
            }
        }
        if !cand.is_empty() {
            let pos: Vec<(f64, f64, f64)> = cand.iter().map(|c| (c.0, c.1, staff_il(staves, c.3, c.0))).collect();
            let res = crate::notes::classify(g, &pos);
            let mut added: Vec<(f64, f64)> = Vec::new();
            // beste Kandidaten zuerst
            let mut order: Vec<usize> = (0..res.len()).collect();
            order.sort_by(|&a, &b| res[b].head_class().1.total_cmp(&res[a].head_class().1));
            for i in order {
                let (kc, kp) = res[i].head_class();
                let (sc, sp) = res[i].stem_class();
                let (hx, hy, si, k) = cand[i];
                let up = stems[si].up;
                if std::env::var("OMR_CAND").is_ok() {
                    eprintln!("Kandidat {hx:.0},{hy:.0} Hals {:.0} oben {up}: Kopf {kc} {kp:.2} Hals {sc} {sp:.2}", stems[si].x);
                }
                // gleiche Halsrichtung: Akkordton; andere Richtung (sicher): zweite Stimme mit eigenem Hals
                let same = (sc == 1) == up;
                if !(1..=2).contains(&kc) || sc == 0 || (same && (kp < 0.9 || sp < 0.8)) || (!same && (kp < 0.7 || sp < 0.95)) {
                    continue;
                }
                if added.iter().any(|&(x, y)| (x - hx).abs() < 1.3 * il && (y - hy).abs() < 0.9 * il) {
                    continue;
                }
                added.push((hx, hy));
                let hi = heads.len();
                let si = if same {
                    si
                } else {
                    let nup = sc == 1;
                    let x = if nup { hx + 0.55 * il } else { hx - 0.55 * il };
                    let (y0, y1) = if nup { (hy - 3.3 * il, hy) } else { (hy, hy + 3.3 * il) };
                    stems.push(Stem { x, y0, y1, up: nup, heads: vec![], flags: 0, beamed: false });
                    overlay.push(sym("stem", "STEM_MODEL", "stems", x - 0.1 * il, y0, 0.2 * il, y1 - y0, sp as f64, k));
                    stems.len() - 1
                };
                heads.push(Head { outer_w: if kc == 2 { 1.2 * il } else { 0.0 }, x: hx, y: hy, filled: kc == 1, staff: k, steps: steps_of(k, hx, hy), stem: Some(si), dot: false, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf: 0.8 });
                stems[si].heads.push(hi);
                if std::env::var("OMR_NOTES").is_ok() {
                    eprintln!("  Kopf ergänzt bei {hx:.0},{hy:.0} ({kc}, {kp:.2})");
                }
            }
        }
    }
    // Kopfhöhe mit dem Notenmodell nachprüfen: eine Stufe höher/tiefer probieren und die Lage nehmen,
    // an der das Modell am sichersten einen Kopf sieht (verschmierte Köpfe auf Linien in Scans)
    if let Some(g) = gray.filter(|_| std::env::var("OMR_NO_REFINE").is_err()) {
        let mut pos = Vec::with_capacity(heads.len() * 3);
        let mut halves = Vec::with_capacity(heads.len());
        for h in heads.iter() {
            let k = h.staff;
            let half = (line_y(&staves[k], 4, h.x) - line_y(&staves[k], 0, h.x)) / 8.0;
            halves.push(half);
            for d in [-1.0, 0.0, 1.0] {
                pos.push((h.x, h.y + d * half, 2.0 * half));
            }
        }
        let res = crate::notes::classify(g, &pos);
        if res.len() == pos.len() {
            let score = |r: &crate::notes::NoteGuess| r.head[1] + r.head[2] + r.head[3] + r.head[4];
            for (i, h) in heads.iter_mut().enumerate() {
                if h.conf >= 1.0 || h.forced.is_some() {
                    continue;
                }
                let sc: Vec<f32> = (0..3).map(|j| score(&res[i * 3 + j])).collect();
                let best = if sc[0] > sc[2] { 0 } else { 2 };
                if sc[best] > sc[1] + 0.25 && sc[best] > 0.8 {
                    let d = if best == 0 { -1.0 } else { 1.0 };
                    let k = h.staff;
                    h.y += d * halves[i];
                    h.steps = steps_of(k, h.x, h.y);
                    if std::env::var("OMR_NOTES").is_ok() {
                        eprintln!("  Kopf {:.0} verschoben um {d} Stufe ({:.2} → {:.2})", h.x, sc[1], sc[best]);
                    }
                }
            }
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
    if let Ok(z) = std::env::var("OMR_HEADS") {
        for h in heads.iter().filter(|h| z.is_empty() || z.parse::<usize>().ok() == Some(h.staff)) {
            eprintln!("Kopf Zeile {} {:.0},{:.0} Stufe {} gefüllt {} Sicherheit {:.2} Hals {:?}", h.staff, h.x, h.y, h.steps, h.filled, h.conf, h.stem);
        }
    }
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
            apply_note_model(&mut heads, &mut stems, &guess, il, &mut overlay);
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
    // Vorzeichen links neben Köpfen
    for i in 0..heads.len() {
        let h = heads[i].clone();
        if let Some((acc, bb, conf)) = accidental_left_of(&clean, &blab, &bcomps, h.x, h.y, il) {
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
    let (mut rests, similes) = find_rests(&clean, &blab, &bcomps, &dist, staves, &headers, &heads, &stems, &barlines, il, &mut overlay, gray, &dets);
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
            if rests.iter().any(|re| re.staff == k && re.bbox.0 < r.1 + 0.2 * il && re.bbox.0 + re.bbox.2 > l.0 - 0.2 * il) {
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
            heads.push(Head { outer_w: cw, x: cx, y, filled: false, staff: k, steps: sp, stem: None, dot: false, acc: None, breve: true, dot_maybe: false, forced: None, forced_dot: None, conf: 0.7 });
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
    let guesses = match gray {
        Some(g) if !centers.is_empty() => crate::glyphs::classify(g, il, &centers),
        _ => vec![],
    };
    let dbg_glyphs = std::env::var("OMR_GLYPHS").is_ok();
    let mut unknown = Vec::new();
    let mut marks: Vec<Mark> = Vec::new();
    for (ci, c) in merged.iter().enumerate() {
        let (x0, y0, x1, y1, k, inline) = *c;
        let (cx, cy) = centers[ci];
        let (w, h) = (x1 - x0, y1 - y0);
        let mut g = guesses.get(ci).copied();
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
                g = Some(crate::glyphs::Glyph { class: d.class, prob: p, second: g.map(|g| g.class).unwrap_or("other"), second_prob: g.map(|g| g.prob).unwrap_or(0.0) });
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
                    if let Some(hd) = heads
                        .iter_mut()
                        .filter(|hd| hd.staff == k && hd.x - cx > 0.5 * il && hd.x - cx < 3.2 * il && (hd.y - cy).abs() < 1.0 * il)
                        .min_by(|a, b| (a.x - cx).total_cmp(&(b.x - cx)))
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
    // Unbekannte Flecken: steckt ein Notenkopf darin (z. B. hohler Kopf mit aufgebrochenem Ring, an
    // Hals und Linie geklebt)? Dann als Note übernehmen statt „unbekannt“.
    let mut unknown = unknown;
    // was jetzt ein Kopf ist, ist nicht mehr unbekannt
    unknown.retain(|&(x, y, w, h, k, _)| !heads.iter().any(|hd| hd.staff == k && hd.x >= x - 1.0 && hd.x <= x + w + 1.0 && hd.y >= y - 1.0 && hd.y <= y + h + 1.0));
    if let Some(g) = gray {
        unknown.retain(|&(x, y, w, h, k, _)| recover_heads(g, (x, y, w, h), k, staves, &mut heads, &mut stems, &mut overlay) == 0);
    }
    // Unbekannte Flecken genau ansehen: sicheres ♭/♯/♮ mit einer Note rechts daneben wird zu deren
    // Vorzeichen (oft ein ♭, dessen Strich als Hals erkannt wurde – übrig bleibt nur der Bauch)
    if let Some(g) = gray {
        unknown.retain(|&(x, y, w, h, k, _)| !(joins_accidental(&mut overlay, staves, (x, y, w, h), k) || accidental_from_blob(g, staves, &mut heads, &mut overlay, (x, y, w, h), k)));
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
            .min_by(|a, b| (a.x - d.x).total_cmp(&(b.x - d.x)))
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
            .min_by(|a, b| (a.x - d.x).total_cmp(&(b.x - d.x)))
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
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        // (klein, schmal und hoch; das Zeichenmodell kennt die kleine Schrift kaum, daher genügt
        // eine schwache Vermutung oder die Form)
        let acc_guess = g.filter(|g| g.prob >= 0.12 && matches!(g.class, "sharp" | "flat" | "natural")).map(|g| g.class);
        let acc_shape = classify_acc(&clean, x, y, x + w, y + h, il).map(|a| match a {
            Acc::Sharp | Acc::DoubleSharp => "sharp",
            Acc::Flat | Acc::DoubleFlat => "flat",
            Acc::Natural => "natural",
        });
        if let Some(cls) = acc_guess.or(acc_shape) {
            let small = h >= 1.0 * il && h <= 2.5 * il && w >= 0.3 * il && w <= 1.4 * il;
            if small && heads.iter().any(|hd| (hd.x - cx).abs() < 0.9 * il && (hd.y - cy).abs() > 0.9 * il && (hd.y - cy).abs() < 3.5 * il) {
                overlay.push(sym("figure", &format!("FIGURE_{}", cls.to_uppercase()), "accidentals", x, y, w, h, 0.6, k));
                continue;
            }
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
    // Vorzeichen direkt vor Köpfen gezielt nachsehen – im Maßstab der jeweiligen Notenzeile (kleine
    // ♭ vor Noten in Scans gehen bei der Suche nach freien Flecken oft unter, weil sie Kopf oder
    // Hilfslinie berühren)
    if let Some(g) = gray {
        let mut cand: Vec<(f64, f64, f64)> = Vec::new();
        let mut owner: Vec<usize> = Vec::new();
        for (i, hd) in heads.iter().enumerate() {
            if hd.acc.is_some() || hd.x < headers[hd.staff].end + 1.5 * il {
                continue;
            }
            let sil = staff_il(staves, hd.staff, hd.x);
            for d in [1.25, 1.55, 1.85] {
                for dy in [-0.45, -0.15, 0.0] {
                    let (cx, cy) = (hd.x - d * sil, hd.y + dy * sil);
                    // kein anderer Kopf an der Stelle (Sekunde im Akkord) und überhaupt Tinte
                    if heads.iter().any(|o| (o.x - cx).abs() < 0.7 * sil && (o.y - cy).abs() < 0.5 * sil) {
                        continue;
                    }
                    if fill_ratio(&clean, cx - 0.35 * sil, cy - 0.9 * sil, cx + 0.35 * sil, cy + 0.6 * sil) < 0.12 {
                        continue;
                    }
                    cand.push((cx, cy, sil));
                    owner.push(i);
                }
            }
        }
        if !cand.is_empty() {
            let res = crate::glyphs::classify_scaled(g, &cand);
            if std::env::var("OMR_ACC").is_ok() {
                for (j, r) in res.iter().enumerate() {
                    if r.class != "background" {
                        eprintln!("Vorzeichen-Kandidat {:.0},{:.0}: {} {:.2} ({} {:.2})", cand[j].0, cand[j].1, r.class, r.prob, r.second, r.second_prob);
                    }
                }
                eprintln!("{} Kandidaten", cand.len());
            }
            let mut best: std::collections::HashMap<usize, (f32, &'static str, usize)> = std::collections::HashMap::new();
            for (j, r) in res.iter().enumerate() {
                if matches!(r.class, "sharp" | "flat" | "natural") && r.prob >= 0.85 {
                    let e = best.entry(owner[j]).or_insert((0.0, r.class, j));
                    if r.prob > e.0 {
                        *e = (r.prob, r.class, j);
                    }
                }
            }
            for (i, (p, class, j)) in best {
                let acc = match class {
                    "sharp" => Acc::Sharp,
                    "flat" => Acc::Flat,
                    _ => Acc::Natural,
                };
                heads[i].acc = Some(acc);
                let (cx, cy, sil) = cand[j];
                overlay.push(sym("alter", &class.to_uppercase(), "accidentals", cx - 0.45 * sil, cy - 1.1 * sil, 0.9 * sil, 1.9 * sil, p as f64, heads[i].staff));
                if std::env::var("OMR_NOTES").is_ok() {
                    eprintln!("  Vorzeichen {class} vor Kopf {:.0},{:.0} ({p:.2})", heads[i].x, heads[i].y);
                }
            }
        }
    }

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
            // dünner senkrechter Rest neben einem Kopf: Hals der zweiten Stimme (die Note ist erkannt)
            if w <= 0.45 * il && h >= 1.2 * il && heads.iter().any(|hd| hd.staff == k && ((hd.x - 0.6 * il - x).abs() < 0.5 * il || (hd.x + 0.6 * il - x).abs() < 0.5 * il) && hd.y >= y - 1.0 * il && hd.y <= y + h + 1.0 * il) {
                continue;
            }
            if let Some(g) = gray {
                if recover_heads(g, (x, y, w, h), k, staves, &mut heads, &mut stems, &mut overlay) > 0 {
                    continue;
                }
                if joins_accidental(&mut overlay, staves, (x, y, w, h), k) || accidental_from_blob(g, staves, &mut heads, &mut overlay, (x, y, w, h), k) {
                    continue;
                }
            }
            if let Some((kind, shape, cat, p)) = explain_blob(&dets, &staves[k], (x, y, w, h), il) {
                overlay.push(sym(kind, &shape, cat, x, y, w, h, p, k));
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
        .filter(|d| matches!(d.class, "head_filled" | "head_half" | "head_whole") && d.prob >= 0.5 && d.x > headers[d.staff].end + 0.3 * il)
        .filter(|d| {
            let sil = staff_il(staves, d.staff, d.x);
            !heads.iter().any(|hd| hd.staff == d.staff && (hd.x - d.x).abs() < 0.8 * sil && (hd.y - d.y).abs() < 0.45 * sil)
                && !dets.iter().any(|o| o.is_accidental() && o.prob > d.prob && o.contains(d.x, d.y, 0.0))
                && !corr.iter().any(|(r, _)| inside(r, d.x, d.y))
        })
        .map(|d| (d.x, d.y, d.staff, d.class != "head_filled"))
        .collect();
    PageSymbols { brackets, headers, heads, stems, rests, barlines, bar_groups, similes, nav, overlay, curves, marks, det_heads }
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

/// Köpfe filtern und Hals-Verweise anpassen.
/// Sucht im Bereich mit dem Notenmodell nach Notenköpfen und übernimmt sichere Treffer (mit Hals,
/// Fähnchen und Punkt nach dem Modell). Liefert die Zahl der übernommenen Köpfe.
#[allow(clippy::too_many_arguments)]
fn recover_heads(g: &image::GrayImage, area: (f64, f64, f64, f64), k: usize, staves: &[Staff], heads: &mut Vec<Head>, stems: &mut Vec<Stem>, overlay: &mut Vec<Symbol>) -> usize {
    recover_heads_min(g, area, k, staves, heads, stems, overlay, 0.92)
}

/// Wie [`recover_heads`], mit eigener Mindestsicherheit des Notenmodells (niedriger, wenn das
/// Erkennungsmodell den Kopf schon gesehen hat).
#[allow(clippy::too_many_arguments)]
fn recover_heads_min(g: &image::GrayImage, (x, y, w, h): (f64, f64, f64, f64), k: usize, staves: &[Staff], heads: &mut Vec<Head>, stems: &mut Vec<Stem>, overlay: &mut Vec<Symbol>, min_p: f32) -> usize {
    let il = staff_il(staves, k, x + w / 2.0);
    if w < 0.5 * il || h < 0.5 * il || w > 8.0 * il || h > 8.0 * il {
        return 0;
    }
    let bottom = line_y(&staves[k], 4, x + w / 2.0);
    let half = il / 2.0;
    let mut cand = Vec::new();
    let mut cx = x + 0.45 * il;
    loop {
        let s_lo = ((bottom - (y + h - 0.3 * il)) / half).ceil() as i32;
        let s_hi = ((bottom - (y + 0.3 * il)) / half).floor() as i32;
        for sp in s_lo..=s_hi.max(s_lo) {
            cand.push((cx.min(x + w - 0.45 * il).max(x + 0.3 * il), bottom - sp as f64 * half, il));
        }
        if cx >= x + w - 0.45 * il {
            break;
        }
        cx += 0.35 * il;
    }
    if cand.is_empty() || cand.len() > 400 {
        return 0;
    }
    let res = crate::notes::classify(g, &cand);
    if res.len() != cand.len() {
        return 0;
    }
    let mut order: Vec<usize> = (0..res.len()).collect();
    order.sort_by(|&a, &b| res[b].head_class().1.total_cmp(&res[a].head_class().1));
    let mut added: Vec<(f64, f64)> = Vec::new();
    for i in order {
        let (kc, kp) = res[i].head_class();
        let (sc, sp) = res[i].stem_class();
        if !(1..=3).contains(&kc) || kp < min_p {
            continue;
        }
        let (hx, hy, _) = cand[i];
        if added.iter().any(|&(ax, ay)| (ax - hx).abs() < 1.1 * il && (ay - hy).abs() < 0.9 * il)
            || heads.iter().any(|hd| (hd.x - hx).abs() < 0.9 * il && (hd.y - hy).abs() < 0.45 * il)
        {
            continue;
        }
        added.push((hx, hy));
        let hi = heads.len();
        let (dc, dp) = res[i].dot_count();
        let mut head = Head { outer_w: if kc >= 2 { 1.2 * il } else { 0.0 }, x: hx, y: hy, filled: kc == 1, staff: k, steps: ((bottom - hy) / half).round() as i32, stem: None, dot: dp >= 0.5 && dc >= 1, acc: None, breve: false, dot_maybe: false, forced: None, forced_dot: None, conf: 0.8 };
        if kc != 3 && sc > 0 && sp >= 0.8 {
            let up = sc == 1;
            // vorhandenen Hals daneben nutzen, sonst einen ergänzen
            let near = stems.iter().position(|st| st.up == up && (st.x - (if up { hx + 0.55 * il } else { hx - 0.55 * il })).abs() < 0.5 * il && hy >= st.y0 - 0.8 * il && hy <= st.y1 + 0.8 * il);
            let si = match near {
                Some(si) => si,
                None => {
                    let sx = if up { hx + 0.55 * il } else { hx - 0.55 * il };
                    let (y0, y1) = if up { (hy - 3.3 * il, hy) } else { (hy, hy + 3.3 * il) };
                    let (fc, fp) = res[i].flag_count();
                    stems.push(Stem { x: sx, y0, y1, up, heads: vec![], flags: if fp >= 0.6 { fc as u8 } else { 0 }, beamed: false });
                    overlay.push(sym("stem", "STEM_MODEL", "stems", sx - 0.1 * il, y0, 0.2 * il, y1 - y0, sp as f64, k));
                    stems.len() - 1
                }
            };
            head.stem = Some(si);
            stems[si].heads.push(hi);
        }
        overlay.push(sym("head", if kc == 1 { "NOTEHEAD_BLACK" } else { "NOTEHEAD_VOID" }, "heads", hx - 0.6 * il, hy - 0.5 * il, 1.2 * il, il, kp as f64, k));
        if std::env::var("OMR_NOTES").is_ok() {
            eprintln!("  Kopf im Fleck gefunden bei {hx:.0},{hy:.0} ({kc}, {kp:.2})");
        }
        heads.push(head);
    }
    added.len()
}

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
            let shape = match clef {
                Clef::Treble => "G_CLEF",
                Clef::Bass => "F_CLEF",
                Clef::Alto => "C_CLEF",
            };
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
    StaffHeader { clef, key, end, time_sig, time_symbol: None }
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
    gray: Option<&image::GrayImage>,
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
            // direkt vor einem Notenkopf auf gleicher Höhe steht oft ein Vorzeichen (z. B. ein von der Linie
            // zerteiltes ♯): sieht das Zeichenmodell dort eher ein Vorzeichen als eine Pause, keine Pause
            if heads.iter().any(|h| h.staff == k && h.x - cx > 0.6 * il && h.x - cx < 2.4 * il && (h.y - cy).abs() < 1.5 * il)
                && gray.is_some_and(|g| looks_like_accidental(g, staves, k, (c.x0 as f64, c.y0 as f64, cw, ch)))
            {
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
