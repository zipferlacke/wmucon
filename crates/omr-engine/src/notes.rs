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
            Model::load(include_bytes!("../models/notes.onnx").to_vec()).ok()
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
    let mut out = Vec::with_capacity(heads.len());
    let dump = std::env::var("OMR_NOTES_DUMP").ok();
    for chunk in heads.chunks(128) {
        let mut input = NdTensor::<f32, 4>::zeros([chunk.len(), 1, H, W]);
        for (i, &(cx, cy, il)) in chunk.iter().enumerate() {
            let c = crate::glyphs::crop_window(img, cx + OFF_X * il, cy, il, W, H, PX);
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
    }
    out
    })
}

/// Ist das Modell verfügbar?
pub fn available() -> bool {
    model().is_some()
}
