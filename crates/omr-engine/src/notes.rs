//! Notenmodell (eigenes kleines Netz, trainiert mit `tools/train/train_notes.py`): sieht für jeden
//! gefundenen Notenkopf einen größeren Ausschnitt (7 × 12 Linienabstände bei 8 px je
//! Linienabstand, mit Hals, Balken, Fähnchen und Punkt) und beantwortet getrennt:
//!
//! * Kopf: kein Kopf / gefüllt / halbe / ganze / Doppelganze
//! * Hals: keiner / nach oben / nach unten
//! * Fähnchen bzw. Balken: 0 … 3
//! * Punkte: 0 … 2
//!
//! Daraus ergibt sich der Notenwert; die Regeln in `symbols` fügen nur noch zusammen (Akkorde,
//! Balkengruppen) und übernehmen die Antworten, wenn das Modell sich sicher ist.

use image::GrayImage;
use rayon::prelude::*;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::sync::OnceLock;

const W: usize = 56;
const H: usize = 96;
const PX: f64 = 8.0;
/// Fenstermitte liegt so weit rechts vom Kopf (Linienabstände) – wie im Training
const OFF_X: f64 = 0.75;
const SIZES: [usize; 4] = [5, 3, 4, 3];

static MODEL: OnceLock<Option<Model>> = OnceLock::new();

fn model() -> Option<&'static Model> {
    MODEL
        .get_or_init(|| {
            if std::env::var("OMR_NO_NOTES").is_ok() {
                return None;
            }
            Model::load(std::env::var("OMR_NOTES_FILE").ok().and_then(|f| std::fs::read(f).ok()).unwrap_or_else(|| include_bytes!("../models/notes.onnx").to_vec())).ok()
        })
        .as_ref()
}

/// Antworten des Modells für einen Kopf (Wahrscheinlichkeiten je Gruppe).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoteGuess {
    /// kein Kopf, gefüllt, halbe, ganze, Doppelganze
    pub head: [f32; 5],
    /// keiner, oben, unten
    pub stem: [f32; 3],
    /// 0, 1, 2, 3 Fähnchen/Balken
    pub flags: [f32; 4],
    /// 0, 1, 2 Punkte
    pub dots: [f32; 3],
}

fn argmax(v: &[f32]) -> (usize, f32) {
    v.iter().copied().enumerate().fold((0, f32::MIN), |a, (i, p)| if p > a.1 { (i, p) } else { a })
}

impl NoteGuess {
    /// Mittel zweier Antworten (z. B. Notenmodell und Erkennungsmodell)
    pub fn mean(&self, o: &NoteGuess) -> NoteGuess {
        let m = |a: &[f32], b: &[f32], out: &mut [f32]| a.iter().zip(b).zip(out.iter_mut()).for_each(|((x, y), z)| *z = (x + y) / 2.0);
        let mut r = self.clone();
        m(&self.head, &o.head, &mut r.head);
        m(&self.stem, &o.stem, &mut r.stem);
        m(&self.flags, &o.flags, &mut r.flags);
        m(&self.dots, &o.dots, &mut r.dots);
        r
    }
    pub fn head_class(&self) -> (usize, f32) {
        argmax(&self.head)
    }
    pub fn stem_class(&self) -> (usize, f32) {
        argmax(&self.stem)
    }
    pub fn flag_count(&self) -> (usize, f32) {
        argmax(&self.flags)
    }
    pub fn dot_count(&self) -> (usize, f32) {
        argmax(&self.dots)
    }
}

fn softmax(v: &[f32]) -> Vec<f32> {
    let mx = v.iter().copied().fold(f32::MIN, f32::max);
    let ex: Vec<f32> = v.iter().map(|x| (x - mx).exp()).collect();
    let s: f32 = ex.iter().sum();
    ex.iter().map(|e| e / s).collect()
}

/// Bewertet die Köpfe an den gegebenen Mittelpunkten. Leer, wenn kein Modell geladen ist.
/// `heads`: Mittelpunkt und Linienabstand der jeweiligen Notenzeile (Zeilen können verschieden groß sein).
pub fn classify(img: &GrayImage, heads: &[(f64, f64, f64)]) -> Vec<NoteGuess> {
    if model().is_none() {
        return vec![];
    }
    if std::env::var("OMR_NOTES_DUMP").is_ok() {
        return classify_raw(img, heads);
    }
    // schon bewertete Köpfe desselben Bildes aus dem Zwischenspeicher
    let fp = crate::memo::fingerprint(img);
    let keys: Vec<_> = heads.iter().map(|&(x, y, il)| crate::memo::key(fp, x, y, il)).collect();
    MEMO.batch(&keys, |miss| {
        let h: Vec<(f64, f64, f64)> = miss.iter().map(|&i| heads[i]).collect();
        classify_raw(img, &h)
    })
}

static MEMO: crate::memo::Memo<(u64, u64, u64, u64), NoteGuess> = crate::memo::Memo::new(200_000);

fn classify_raw(img: &GrayImage, heads: &[(f64, f64, f64)]) -> Vec<NoteGuess> {
    crate::memo::timed("notenmodell", || {
    let Some(m) = model() else { return vec![] };
    let dump = std::env::var("OMR_NOTES_DUMP").ok();
    // Pakete gleichzeitig (eins je Prozessorkern)
    let packs: Vec<Vec<NoteGuess>> = heads.par_chunks(32).enumerate().map(|(pi, chunk)| {
        let mut out = Vec::with_capacity(chunk.len());
        let mut input = NdTensor::<f32, 4>::zeros([chunk.len(), 1, H, W]);
        for (i, &(cx, cy, il)) in chunk.iter().enumerate() {
            let c = crop_window(img, cx + OFF_X * il, cy, il, W, H, PX);
            if let Some(dir) = &dump {
                let im = GrayImage::from_fn(W as u32, H as u32, |x, y| image::Luma([(c[y as usize * W + x as usize] * 255.0) as u8]));
                let _ = im.save(format!("{dir}/{:05}_{:.0}_{:.0}.png", pi * 32 + i, cx, cy));
            }
            for v in 0..H {
                for u in 0..W {
                    input[[i, 0, v, u]] = c[v * W + u];
                }
            }
        }
        let Ok(res) = m.run_one(input.view().into(), crate::memo::one_thread()) else { return vec![] };
        let Ok(logits): Result<Tensor<f32>, _> = res.try_into() else { return vec![] };
        let l = logits.to_vec();
        let n: usize = SIZES.iter().sum();
        for i in 0..chunk.len() {
            let row = &l[i * n..(i + 1) * n];
            let mut g = NoteGuess::default();
            let mut a = 0;
            let parts: Vec<Vec<f32>> = SIZES
                .iter()
                .map(|&k| {
                    let p = softmax(&row[a..a + k]);
                    a += k;
                    p
                })
                .collect();
            g.head.copy_from_slice(&parts[0]);
            g.stem.copy_from_slice(&parts[1]);
            g.flags.copy_from_slice(&parts[2]);
            g.dots.copy_from_slice(&parts[3]);
            out.push(g);
        }
        out
    }).collect();
    // ein Paket ohne Antwort: lieber gar keine (die Regeln übernehmen)
    if packs.iter().any(|p| p.is_empty()) {
        return vec![];
    }
    packs.concat()
    })
}

/// Ist das Modell verfügbar?
pub fn available() -> bool {
    model().is_some()
}

/// Fenster `w` × `h` px um (cx, cy) mit `px_il` Pixeln je Linienabstand.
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
