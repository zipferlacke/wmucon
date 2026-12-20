//! Zeichen-Klassifikator (eigenes kleines Netz, trainiert mit `tools/train`): bestimmt für einen
//! Bildausschnitt um ein Zeichen, was es ist – Vorzeichen, Pausen, Fähnchen, Punkte,
//! Artikulation, Verzierungen, Fermaten, Dynamik, Schlüssel …
//!
//! Eingabe wie im Training: Fenster von 5 × 8 Linienabständen um die Mitte des Zeichens, auf
//! 40 × 64 px gebracht (8 px je Linienabstand), Kontrast je Ausschnitt angeglichen.

use image::GrayImage;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::sync::OnceLock;

/// Klassen in der Reihenfolge der Modellausgabe (= tools/train/labels.json)
pub const CLASSES: [&str; 54] = [
    "background", "other", "sharp", "flat", "natural", "double_sharp", "double_flat", "rest_whole", "rest_half",
    "rest_quarter", "rest_8", "rest_16", "rest_32", "flag8", "flag16", "flag32", "head_filled", "head_half",
    "head_whole", "head_breve", "dot", "staccato", "staccatissimo", "tenuto", "accent", "marcato", "fermata",
    "trill", "mordent", "inverted_mordent", "turn", "breath", "clef_g", "clef_f", "clef_c", "time_c", "time_cut",
    "time_num", "segno", "coda", "tremolo", "dyn_ppp", "dyn_pp", "dyn_p", "dyn_mp", "dyn_mf", "dyn_f", "dyn_ff",
    "dyn_fff", "dyn_sf", "dyn_sfz", "dyn_fp", "dyn_rfz", "dyn_sfp",
];

const W: usize = 40;
const H: usize = 64;
const PX: f64 = 8.0;

static MODEL: OnceLock<Option<Model>> = OnceLock::new();

fn model() -> Option<&'static Model> {
    MODEL
        .get_or_init(|| {
            if std::env::var("OMR_NO_GLYPHS").is_ok() {
                return None;
            }
            Model::load(include_bytes!("../models/glyphs.onnx").to_vec()).ok()
        })
        .as_ref()
}

/// Ergebnis für einen Ausschnitt: beste Klasse mit Wahrscheinlichkeit, dazu die zweitbeste.
#[derive(Debug, Clone, Copy)]
pub struct Glyph {
    pub class: &'static str,
    pub prob: f32,
    pub second: &'static str,
    pub second_prob: f32,
}

/// Ausschnitt wie im Training: Flächenmittel beim Verkleinern, bilinear beim Vergrößern,
/// Kontrast 2./98. Perzentil → 0 / 255.
fn crop(img: &GrayImage, cx: f64, cy: f64, il: f64) -> Vec<f32> {
    crop_window(img, cx, cy, il, W, H, PX)
}

/// Fenster `w` × `h` px um (cx, cy) mit `px_il` Pixeln je Linienabstand (auch für das Notenmodell).
pub(crate) fn crop_window(img: &GrayImage, cx: f64, cy: f64, il: f64, ww: usize, hh: usize, px_il: f64) -> Vec<f32> {
    let k = px_il / il; // Ausgabepixel je Bildpixel
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    let raw = img.as_raw();
    let px = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= iw || y >= ih {
            255.0
        } else {
            raw[(y * iw + x) as usize] as f32
        }
    };
    let mut out = vec![0f32; ww * hh];
    for v in 0..hh {
        for u in 0..ww {
            // Bildbereich, den das Ausgabepixel abdeckt
            let x0 = cx + (u as f64 - ww as f64 / 2.0) / k;
            let y0 = cy + (v as f64 - hh as f64 / 2.0) / k;
            let val = if k < 1.0 {
                let (x1, y1) = (x0 + 1.0 / k, y0 + 1.0 / k);
                let (mut s, mut n) = (0f32, 0f32);
                for yy in y0.floor() as i64..y1.ceil() as i64 {
                    let wy = ((yy + 1) as f64).min(y1) - (yy as f64).max(y0);
                    if wy <= 0.0 {
                        continue;
                    }
                    for xx in x0.floor() as i64..x1.ceil() as i64 {
                        let wx = ((xx + 1) as f64).min(x1) - (xx as f64).max(x0);
                        if wx <= 0.0 {
                            continue;
                        }
                        let w = (wx * wy) as f32;
                        s += px(xx, yy) * w;
                        n += w;
                    }
                }
                if n > 0.0 { s / n } else { 255.0 }
            } else {
                // wie cv2.warpAffine (Training): Abtastpunkt ohne Halbpixel-Verschiebung
                let (fx, fy) = (x0, y0);
                let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
                let (ax, ay) = ((fx - ix as f64) as f32, (fy - iy as f64) as f32);
                let top = px(ix, iy) * (1.0 - ax) + px(ix + 1, iy) * ax;
                let bot = px(ix, iy + 1) * (1.0 - ax) + px(ix + 1, iy + 1) * ax;
                top * (1.0 - ay) + bot * ay
            };
            out[v * ww + u] = val;
        }
    }
    // Kontrast angleichen (wie numpy.percentile, lineare Interpolation)
    let mut sorted = out.to_vec();
    sorted.sort_by(f32::total_cmp);
    let pct = |p: f32| {
        let pos = p / 100.0 * (sorted.len() - 1) as f32;
        let (i, f) = (pos.floor() as usize, pos - pos.floor());
        sorted[i] * (1.0 - f) + sorted[(i + 1).min(sorted.len() - 1)] * f
    };
    let (mut lo, hi) = (pct(2.0), pct(98.0));
    if hi - lo < 25.0 {
        lo = lo.min(hi - 25.0);
    }
    let span = (hi - lo).max(1.0);
    for v in out.iter_mut() {
        // wie im Training: auf ganze Grauwerte gerundet, dann 0..1
        *v = (((*v - lo) * 255.0 / span).clamp(0.0, 255.0)).floor() / 255.0;
    }
    out
}

/// Klassifiziert Ausschnitte um die gegebenen Mittelpunkte. Leer, wenn kein Modell geladen ist.
pub fn classify(img: &GrayImage, il: f64, centers: &[(f64, f64)]) -> Vec<Glyph> {
    let c: Vec<(f64, f64, f64)> = centers.iter().map(|&(x, y)| (x, y, il)).collect();
    classify_scaled(img, &c)
}

static MEMO: crate::memo::Memo<(u64, u64, u64, u64), Glyph> = crate::memo::Memo::new(200_000);

/// Wie [`classify`], mit eigenem Linienabstand je Stelle (Notenzeilen verschiedener Größe).
/// Schon einmal bewertete Stellen desselben Bildes kommen aus dem Zwischenspeicher.
pub fn classify_scaled(img: &GrayImage, centers: &[(f64, f64, f64)]) -> Vec<Glyph> {
    if model().is_none() {
        return vec![];
    }
    if std::env::var("OMR_GLYPH_DUMP").is_ok() {
        return classify_raw(img, centers);
    }
    let fp = crate::memo::fingerprint(img);
    let keys: Vec<_> = centers.iter().map(|&(x, y, il)| crate::memo::key(fp, x, y, il)).collect();
    MEMO.batch(&keys, |miss| {
        let c: Vec<(f64, f64, f64)> = miss.iter().map(|&i| centers[i]).collect();
        classify_raw(img, &c)
    })
}

fn classify_raw(img: &GrayImage, centers: &[(f64, f64, f64)]) -> Vec<Glyph> {
    crate::memo::timed("zeichenmodell", || {
    let Some(m) = model() else { return vec![] };
    let mut out = Vec::with_capacity(centers.len());
    for chunk in centers.chunks(128) {
        let mut input = NdTensor::<f32, 4>::zeros([chunk.len(), 1, H, W]);
        let dump = std::env::var("OMR_GLYPH_DUMP").ok();
        for (i, &(cx, cy, il)) in chunk.iter().enumerate() {
            let c = crop(img, cx, cy, il);
            if let Some(dir) = &dump {
                let im = GrayImage::from_fn(W as u32, H as u32, |x, y| image::Luma([(c[y as usize * W + x as usize] * 255.0) as u8]));
                let _ = im.save(format!("{dir}/{:05}_{:.0}_{:.0}.png", out.len() + i, cx, cy));
            }
            for v in 0..H {
                for u in 0..W {
                    input[[i, 0, v, u]] = c[v * W + u];
                }
            }
        }
        let Ok(res) = m.run_one(input.view().into(), None) else { return vec![] };
        let Ok(logits): Result<Tensor<f32>, _> = res.try_into() else { return vec![] };
        let l = logits.to_vec();
        let n = CLASSES.len();
        for i in 0..chunk.len() {
            let row = &l[i * n..(i + 1) * n];
            let mx = row.iter().copied().fold(f32::MIN, f32::max);
            let ex: Vec<f32> = row.iter().map(|v| (v - mx).exp()).collect();
            let s: f32 = ex.iter().sum();
            let mut idx: Vec<usize> = (0..n).collect();
            idx.sort_by(|&a, &b| ex[b].total_cmp(&ex[a]));
            out.push(Glyph { class: CLASSES[idx[0]], prob: ex[idx[0]] / s, second: CLASSES[idx[1]], second_prob: ex[idx[1]] / s });
        }
    }
    out
    })
}

/// Ist das Modell verfügbar? (für Hinweise in der Oberfläche/Tests)
pub fn available() -> bool {
    model().is_some()
}
