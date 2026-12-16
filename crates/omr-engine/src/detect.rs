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
            let m = Model::load(include_bytes!("../models/det.onnx").to_vec()).ok()?;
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
    pub fn is_accidental(&self) -> bool {
        matches!(self.class, "sharp" | "flat" | "natural" | "double_sharp" | "double_flat")
    }
}

fn static_name(names: &'static [String], k: usize) -> &'static str {
    names.get(k).map(|s| s.as_str()).unwrap_or("?")
}

/// Alle Zeichen jeder Notenzeile (Notenzeilen parallel).
pub fn detect_page(img: &GrayImage, staves: &[Staff]) -> Vec<Det> {
    use rayon::prelude::*;
    if model().is_none() {
        return vec![];
    }
    (0..staves.len()).into_par_iter().flat_map(|k| detect_staff(img, staves, k)).collect()
}

/// Zeichen einer Notenzeile.
pub fn detect_staff(img: &GrayImage, staves: &[Staff], k: usize) -> Vec<Det> {
    let Some((m, names)) = model() else { return vec![] };
    let s = &staves[k];
    let il = (s.bottom - s.top) / 4.0;
    if il < 2.0 {
        return vec![];
    }
    // Ausschnitt: etwas vor dem Zeilenanfang (Klammern, Schlüssel) bis knapp hinter das Ende
    let x0 = (s.left - 3.0 * il).max(0.0);
    let x1 = (s.right + 1.0 * il).min(img.width() as f64);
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
    let mut input = NdTensor::<f32, 4>::zeros([1, 1, H, w]);
    for v in 0..H {
        for u in 0..w {
            let g = ((strip[v * w + u] - lo) * 255.0 / (hi - lo).max(1.0)).clamp(0.0, 255.0);
            input[[0, 0, v, u]] = g.round() / 255.0;
        }
    }
    let ids = ["heat", "size", "off"].map(|n| m.node_id(n));
    let (Ok(inp), [Ok(h_id), Ok(s_id), Ok(o_id)]) = (m.node_id("strip"), ids) else { return vec![] };
    let Ok(res) = m.run(vec![(inp, input.view().into())], &[h_id, s_id, o_id], None) else { return vec![] };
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
        assert_eq!(super::classes(include_str!("../models/det.json")).len(), 55);
    }
}
