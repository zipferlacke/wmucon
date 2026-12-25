//! Erkennungsmodell (eigenes Netz in der Art von CenterNet, trainiert mit
//! `tools/train/train_det.py`): sieht eine ganze Notenzeile und findet darin selbst alle Zeichen
//! mit Rahmen – Notenköpfe, Hälse, Balken, Fähnchen, Vorzeichen, Pausen, Punkte, Artikulation,
//! Schlüssel, Taktzeichen, Dynamik … (Klassen in `models/det.json`).
//!
//! Die Notenzeile wird so ausgeschnitten wie im Training: 8 px je Linienabstand, 16
//! Linienabstände hoch (128 px), die Mittellinie bei y = 64 – entlang der erkannten Linien,
//! also auch bei leicht schiefen oder gebogenen Zeilen gerade.

use crate::raster::line_y;
use image::GrayImage;
use omr_core::omr::Staff;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use std::sync::OnceLock;

const PX: f64 = 8.0;
const H: usize = 128;
const MID: f64 = 64.0;
const STRIDE: f64 = 4.0;
/// ab dieser Wahrscheinlichkeit gilt eine Spitze als Fund
const THRESHOLD: f32 = 0.3;

static MODEL: OnceLock<Option<(Model, Vec<String>)>> = OnceLock::new();

fn model() -> Option<&'static (Model, Vec<String>)> {
    MODEL
        .get_or_init(|| {
            if std::env::var("OMR_NO_DET").is_ok() {
                return None;
            }
            // OMR_DET_FILE: anderes Modell ausprobieren (Entwicklung)
            let data = std::env::var("OMR_DET_FILE").ok().and_then(|f| std::fs::read(f).ok());
            let m = Model::load(data.unwrap_or_else(|| include_bytes!("../models/det.onnx").to_vec())).ok()?;
            Some((m, classes(include_str!("../models/det.json"))))
        })
        .as_ref()
}

/// Klassennamen aus `det.json` (`{"classes": ["sharp", …], …}`), ohne JSON-Bibliothek.
fn classes(json: &str) -> Vec<String> {
    let Some(start) = json.find("\"classes\"") else { return vec![] };
    let rest = &json[start..];
    let (Some(a), Some(b)) = (rest.find('['), rest.find(']')) else { return vec![] };
    rest[a + 1..b].split(',').map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty()).collect()
}

/// Ist das Modell vorhanden (und nicht mit `OMR_NO_DET` abgeschaltet)?
pub fn available() -> bool {
    model().is_some()
}

/// Ein Fund in Seitenkoordinaten.
/// Deutung eines Zeichens: beste Klasse mit Wahrscheinlichkeit, dazu die zweitbeste.
#[derive(Debug, Clone, Copy)]
pub struct Glyph {
    pub class: &'static str,
    pub prob: f32,
    pub second: &'static str,
    pub second_prob: f32,
}

#[derive(Debug, Clone)]
pub struct Det {
    pub class: &'static str,
    pub prob: f32,
    /// Mitte
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Notenzeile
    pub staff: usize,
}

impl Det {
    pub fn contains(&self, x: f64, y: f64, pad: f64) -> bool {
        (x - self.x).abs() <= self.w / 2.0 + pad && (y - self.y).abs() <= self.h / 2.0 + pad
    }
    /// Hals (mit oder ohne Balken-/Fähnchenzahl)
    pub fn is_stem(&self) -> bool {
        self.class == "stem" || self.class.starts_with("stem_b")
    }
    /// Zahl der Balken bzw. Fähnchen am Hals, wenn das Modell sie kennt (Klassen `stem_b1` … `stem_b3`)
    pub fn stem_beams(&self) -> Option<usize> {
        match self.class {
            "stem" => Some(0),
            "stem_b1" => Some(1),
            "stem_b2" => Some(2),
            "stem_b3" => Some(3),
            _ => None,
        }
    }
    pub fn is_accidental(&self) -> bool {
        matches!(self.class, "sharp" | "flat" | "natural" | "double_sharp" | "double_flat")
    }
}

fn static_name(names: &'static [String], k: usize) -> &'static str {
    names.get(k).map(|s| s.as_str()).unwrap_or("?")
}

/// Alle Zeichen jeder Notenzeile (Notenzeilen parallel).
pub fn detect_page(img: &GrayImage, staves: &[Staff]) -> Vec<Det> {
    if model().is_none() {
        return vec![];
    }
    // dasselbe Bild mit denselben Notenzeilen (z. B. nach einer Korrektur): Funde wiederverwenden
    let key = (crate::memo::fingerprint(img), crate::memo::hash_debug(&staves));
    if let Some(d) = PAGE_MEMO.get(&key) {
        return d;
    }
    let d = detect_page_raw(img, staves);
    PAGE_MEMO.put(key, d.clone());
    d
}

static PAGE_MEMO: crate::memo::Memo<(u64, u64), Vec<Det>> = crate::memo::Memo::new(16);

fn detect_page_raw(img: &GrayImage, staves: &[Staff]) -> Vec<Det> {
    crate::memo::timed("erkennungsmodell", || {
    use rayon::prelude::*;
    // Jeder Streifen zeigt auch Ränder der Nachbarzeilen: einen Fund nur in der Zeile behalten, zu
    // deren Mitte er am nächsten liegt (sonst stünde er doppelt und in der falschen Zeile)
    (0..staves.len())
        .into_par_iter()
        .flat_map(|k| {
            let mut v = detect_staff(img, staves, k);
            v.retain(|d| nearest_staff(staves, d.x, d.y) == Some(k));
            v
        })
        .collect()
    })
}

/// Notenzeile, deren Mittellinie an der Stelle x am nächsten bei y liegt (nur Zeilen, die dort
/// verlaufen; sonst alle).
fn nearest_staff(staves: &[Staff], x: f64, y: f64) -> Option<usize> {
    let span: Vec<usize> = (0..staves.len()).filter(|&i| x >= staves[i].left - 4.0 * (staves[i].bottom - staves[i].top) / 4.0 && x <= staves[i].right + 2.0 * (staves[i].bottom - staves[i].top) / 4.0).collect();
    let pool: Vec<usize> = if span.is_empty() { (0..staves.len()).collect() } else { span };
    pool.into_iter().min_by(|&a, &b| (line_y(&staves[a], 2, x) - y).abs().total_cmp(&(line_y(&staves[b], 2, x) - y).abs()))
}

/// Zeichen einer Notenzeile.
pub fn detect_staff(img: &GrayImage, staves: &[Staff], k: usize) -> Vec<Det> {
    let s = &staves[k];
    let il = (s.bottom - s.top) / 4.0;
    // Ausschnitt: etwas vor dem Zeilenanfang (Klammern, Schlüssel) bis knapp hinter das Ende
    detect_range(img, staves, k, s.left - 3.0 * il, s.right + 1.0 * il)
}

/// Zeichen in einem Bereich der Seite („Bereich prüfen“): das Stück der nächsten Notenzeile
/// um den Bereich (4 Linienabstände Umgebung, damit das Modell den Zusammenhang sieht), nur Funde
/// mit der Mitte im Bereich.
pub fn detect_region(img: &GrayImage, staves: &[Staff], (x, y, w, h): (f64, f64, f64, f64)) -> Vec<Det> {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let Some(k) = nearest_staff(staves, cx, cy) else { return vec![] };
    let il = (staves[k].bottom - staves[k].top) / 4.0;
    let pad = 0.3 * il;
    detect_range(img, staves, k, x - 4.0 * il, x + w + 4.0 * il)
        .into_iter()
        .filter(|d| d.x >= x - pad && d.x <= x + w + pad && d.y >= y - pad && d.y <= y + h + pad)
        .collect()
}

/// Streifen einer Notenzeile, wie ihn das Modell sieht: `H` hoch, `PX` Pixel je Linienabstand, die
/// mittlere Notenlinie waagrecht auf `MID`.
pub struct Strip {
    pub w: usize,
    pub x0: f64,
    /// Seitenpixel je Streifenpixel
    pub k_px: f64,
    /// Höhe der Mittellinie auf der Seite je Spalte
    pub mids: Vec<f64>,
    pub px: Vec<u8>,
}

pub fn strip(img: &GrayImage, staves: &[Staff], k: usize, x0: f64, x1: f64) -> Option<Strip> {
    let s = &staves[k];
    let il = (s.bottom - s.top) / 4.0;
    if il < 2.0 {
        return None;
    }
    let x0 = x0.max(0.0);
    let x1 = x1.min(img.width() as f64);
    if x1 - x0 < il {
        return None;
    }
    let w = (((x1 - x0) * PX / il) as usize / 16 * 16).max(16);
    let k_px = il / PX; // Seitenpixel je Streifenpixel
    // Mittellinie je Spalte (folgt der erkannten Linie)
    let mids: Vec<f64> = (0..w).map(|u| line_y(s, 2, x0 + u as f64 * k_px)).collect();
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let sample = |x: f64, y: f64| -> f32 {
        // flächengemittelt (wie INTER_AREA beim Verkleinern), sonst bilinear
        let r = (k_px / 2.0).max(0.5);
        let (xa, xb) = ((x - r).floor() as i64, (x + r).ceil() as i64);
        let (ya, yb) = ((y - r).floor() as i64, (y + r).ceil() as i64);
        let (mut sum, mut n) = (0f32, 0f32);
        for yy in ya.max(0)..yb.min(ih).max(ya.max(0)) {
            for xx in xa.max(0)..xb.min(iw).max(xa.max(0)) {
                sum += img.get_pixel(xx as u32, yy as u32)[0] as f32;
                n += 1.0;
            }
        }
        if n == 0.0 { 255.0 } else { sum / n }
    };
    let mut strip = vec![0f32; H * w];
    for v in 0..H {
        for u in 0..w {
            let x = x0 + (u as f64 + 0.5) * k_px;
            let y = mids[u] + (v as f64 + 0.5 - MID) * k_px;
            strip[v * w + u] = sample(x, y);
        }
    }
    // Kontrast wie im Training: 2. bzw. 98. Perzentil → 0 / 255
    let mut sorted = strip.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let lo0 = sorted[sorted.len() * 2 / 100];
    let hi = sorted[(sorted.len() * 98 / 100).min(sorted.len() - 1)];
    let lo = if hi - lo0 < 25.0 { lo0.min(hi - 25.0) } else { lo0 };
    let px = strip.iter().map(|&g| ((g - lo) * 255.0 / (hi - lo).max(1.0)).clamp(0.0, 255.0).round() as u8).collect();
    Some(Strip { w, x0, k_px, mids, px })
}

/// Zeichen im Stück x0..x1 der Notenzeile k.
pub fn detect_range(img: &GrayImage, staves: &[Staff], k: usize, x0: f64, x1: f64) -> Vec<Det> {
    let Some((m, names)) = model() else { return vec![] };
    let Some(Strip { w, x0, k_px, mids, px }) = strip(img, staves, k, x0, x1) else { return vec![] };
    let il = k_px * PX;
    let mut input = NdTensor::<f32, 4>::zeros([1, 1, H, w]);
    for v in 0..H {
        for u in 0..w {
            input[[0, 0, v, u]] = px[v * w + u] as f32 / 255.0;
        }
    }
    let ids = ["heat", "size", "off"].map(|n| m.node_id(n));
    let (Ok(inp), [Ok(h_id), Ok(s_id), Ok(o_id)]) = (m.node_id("strip"), ids) else { return vec![] };
    let Ok(res) = m.run(vec![(inp, input.view().into())], &[h_id, s_id, o_id], crate::memo::one_thread()) else { return vec![] };
    let (Ok(heat), Ok(size), Ok(off)) = (
        NdTensor::<f32, 4>::try_from(res[0].clone()),
        NdTensor::<f32, 4>::try_from(res[1].clone()),
        NdTensor::<f32, 4>::try_from(res[2].clone()),
    ) else {
        return vec![];
    };
    let [_, kc, gh, gw] = heat.shape();
    let mut out = Vec::new();
    for c in 0..kc {
        for iy in 0..gh {
            for ix in 0..gw {
                let p = heat[[0, c, iy, ix]];
                if p <= THRESHOLD {
                    continue;
                }
                // Spitze: größter Wert im 3×3-Umfeld
                let mut peak = true;
                'n: for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (y, x) = (iy as i64 + dy, ix as i64 + dx);
                        if (dy != 0 || dx != 0) && y >= 0 && x >= 0 && (y as usize) < gh && (x as usize) < gw && heat[[0, c, y as usize, x as usize]] > p {
                            peak = false;
                            break 'n;
                        }
                    }
                }
                if !peak {
                    continue;
                }
                let cu = (ix as f64 + off[[0, 0, iy, ix]] as f64) * STRIDE;
                let cv = (iy as f64 + off[[0, 1, iy, ix]] as f64) * STRIDE;
                let u = (cu as usize).min(w - 1);
                out.push(Det {
                    class: static_name(names, c),
                    prob: p,
                    x: x0 + cu * k_px,
                    y: mids[u] + (cv - MID) * k_px,
                    w: size[[0, 0, iy, ix]].max(0.05) as f64 * il,
                    h: size[[0, 1, iy, ix]].max(0.05) as f64 * il,
                    staff: k,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn klassen_aus_json() {
        let c = super::classes(r#"{"classes": ["sharp", "flat", "stem"], "stride": 4}"#);
        assert_eq!(c, vec!["sharp", "flat", "stem"]);
        assert_eq!(super::classes(include_str!("../models/det.json")).len(), 61);
    }
}

/// Keine Aussage über Fähnchen/Balken (alle gleich wahrscheinlich)
fn return_flags_unknown() -> (usize, f32) {
    (usize::MAX, 0.25)
}

/// Antworten wie vom Notenmodell (`crate::notes::NoteGuess`), aber aus den Funden des
/// Erkennungsmodells abgelesen: Kopfart des Kopfes an der Stelle, Hals daneben (Richtung aus der
/// Lage), Fähnchen bzw. Balken am Halsende, Punkt rechts daneben. `heads`: Mitte und Linienabstand.
pub fn note_guesses(dets: &[Det], heads: &[(f64, f64, f64)]) -> Vec<crate::notes::NoteGuess> {
    let spread = |n: usize, k: usize, p: f32| -> Vec<f32> {
        if k >= n {
            return vec![1.0 / n as f32; n];
        }
        let rest = (1.0 - p).max(0.0) / (n - 1) as f32;
        (0..n).map(|i| if i == k { p } else { rest }).collect()
    };
    let arr = |v: Vec<f32>| -> [f32; 5] { [v[0], v[1], v[2], v[3], v[4]] };
    let has_counts = dets.iter().any(|d| d.class.starts_with("stem_b"));
    heads
        .iter()
        .map(|&(x, y, il)| {
            // Kopfart: nächster Kopf-Fund an der Stelle; keiner → keine Aussage (alles gleich)
            let head = dets
                .iter()
                .filter(|d| d.class.starts_with("head_") && (d.x - x).abs() < 0.6 * il && (d.y - y).abs() < 0.4 * il)
                .max_by(|a, b| a.prob.total_cmp(&b.prob));
            let head_p = match head {
                Some(d) => {
                    let k = match d.class {
                        "head_filled" => 1,
                        "head_half" => 2,
                        "head_whole" => 3,
                        _ => 4,
                    };
                    arr(spread(5, k, d.prob))
                }
                None => [0.2; 5],
            };
            // Hals: rechts neben dem Kopf nach oben oder links nach unten
            let stem = dets
                .iter()
                .filter(|d| d.is_stem() && d.prob >= 0.4)
                .filter_map(|d| {
                    let (top, bot) = (d.y - d.h / 2.0, d.y + d.h / 2.0);
                    let up = d.x > x && d.x - x < 0.9 * il && (bot - y).abs() < 0.9 * il;
                    let down = d.x < x && x - d.x < 0.9 * il && (top - y).abs() < 0.9 * il;
                    (up || down).then_some((d, up))
                })
                .max_by(|a, b| a.0.prob.total_cmp(&b.0.prob));
            let (stem_p, tip) = match stem {
                Some((d, up)) => {
                    let mut v = spread(3, if up { 1 } else { 2 }, d.prob);
                    v.truncate(3);
                    ([v[0], v[1], v[2]], Some((d.x, if up { d.y - d.h / 2.0 } else { d.y + d.h / 2.0 })))
                }
                None => ([0.6, 0.2, 0.2], None),
            };
            // Fähnchen am Halsende, sonst Balken über dem Hals zählen
            // Modell mit Balkenzahl je Hals: die Klasse des Halses sagt es direkt
            let counted = stem.filter(|_| has_counts).and_then(|(d, _)| d.stem_beams().map(|n| (n, d.prob)));
            let flags_p = match tip {
                Some(_) if counted.is_some() => {
                    // die Halsklasse ist eine direkte Aussage: sicher genug, um die Zählung der
                    // Regeln zu ersetzen (die verlangt 0,9)
                    let (n, p) = counted.unwrap();
                    let v = spread(4, n, if p >= 0.6 { 0.95 } else { p });
                    [v[0], v[1], v[2], v[3]]
                }
                Some((sx, ty)) => {
                    let flag = dets
                        .iter()
                        .filter(|d| d.class.starts_with("flag") && d.prob >= 0.5 && (d.x - sx).abs() < 1.2 * il && (d.y - ty).abs() < 2.5 * il)
                        .max_by(|a, b| a.prob.total_cmp(&b.prob));
                    let beams = dets
                        .iter()
                        .filter(|d| d.class == "beam" && d.prob >= 0.5 && sx >= d.x - d.w / 2.0 - 0.2 * il && sx <= d.x + d.w / 2.0 + 0.2 * il && (d.y - ty).abs() < d.h / 2.0 + 1.6 * il)
                        .count();
                    let (n, p) = match flag {
                        Some(f) => (
                            match f.class {
                                "flag8" => 1,
                                "flag16" => 2,
                                _ => 3,
                            },
                            f.prob,
                        ),
                        // Balken: übereinander liegende Balken fasst das Modell oft zu einem
                        // Fund zusammen – die Zahl ist daher keine Aussage, nur „Balken ja“
                        None if beams > 0 => return_flags_unknown(),
                        None => (0, 0.8),
                    };
                    let v = spread(4, n, p);
                    [v[0], v[1], v[2], v[3]]
                }
                None => [0.85, 0.05, 0.05, 0.05],
            };
            // Punkte rechts daneben (auf gleicher Höhe bzw. im Zwischenraum darüber)
            let dots = dets
                .iter()
                .filter(|d| d.class == "dot" && d.prob >= 0.5 && d.x - x > 0.5 * il && d.x - x < 2.4 * il && (d.y - y).abs() < 0.6 * il)
                .count();
            // kein Punkt gefunden ist keine sichere Aussage (das Modell übersieht kleine Punkte eher)
            let dv = if dots == 0 { vec![0.45, 0.3, 0.25] } else { spread(3, dots.min(2), 0.8) };
            crate::notes::NoteGuess { head: head_p, stem: stem_p, flags: flags_p, dots: [dv[0], dv[1], dv[2]] }
        })
        .collect()
}
