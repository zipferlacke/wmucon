//! Gedruckte Taktangaben lesen: Das Erkennungsmodell findet die Stelle („Taktzahl“, „C“), ein winziges
//! zweites Netz (`tools/train/train_ziffern.py`) liest, welche Zahl dort steht.

use crate::detect::Det;
use crate::raster::{interline, line_y};
use image::GrayImage;
use omr_core::omr::Staff;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::sync::OnceLock;

const W: usize = 32;
const H: usize = 24;
const PX: f64 = 8.0;
const NUMBERS: [u32; 11] = [0, 2, 3, 4, 5, 6, 7, 8, 9, 12, 16];

static MODEL: OnceLock<Option<Model>> = OnceLock::new();

fn model() -> Option<&'static Model> {
    MODEL.get_or_init(|| Model::load(include_bytes!("../models/ziffern.onnx").to_vec()).ok()).as_ref()
}

/// Gedruckte Taktangabe: Notenzeile, x, Zähler, Nenner
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meter {
    pub staff: usize,
    pub x: f64,
    pub time: (u32, u32),
}

/// Welche Zahl steht an den gegebenen Stellen (Mitte, Linienabstand)? 0 = keine.
fn numbers(img: &GrayImage, at: &[(f64, f64, f64)]) -> Vec<(u32, f32)> {
    let none = vec![(0, 0.0); at.len()];
    let Some(m) = model().filter(|_| !at.is_empty()) else { return none };
    let mut input = NdTensor::<f32, 4>::zeros([at.len(), 1, H, W]);
    for (i, &(x, y, il)) in at.iter().enumerate() {
        let c = crate::notes::crop_window(img, x, y, il, W, H, PX);
        for v in 0..H {
            for u in 0..W {
                input[[i, 0, v, u]] = c[v * W + u];
            }
        }
    }
    let Ok(res) = m.run_one(input.view().into(), crate::memo::one_thread()) else { return none };
    let Ok(l): Result<Tensor<f32>, _> = res.try_into() else { return none };
    l.to_vec()
        .chunks(NUMBERS.len())
        .map(|r| {
            let top = r.iter().copied().fold(f32::MIN, f32::max);
            let sum: f32 = r.iter().map(|v| (v - top).exp()).sum();
            let k = r.iter().position(|v| *v == top).unwrap_or(0);
            (NUMBERS[k], 1.0 / sum)
        })
        .collect()
}

/// Alle Taktangaben der Seite: zwei Zahlen übereinander in der Notenzeile oder ein C.
pub fn meters(img: &GrayImage, staves: &[Staff], dets: &[Det]) -> Vec<Meter> {
    let dbg = std::env::var("OMR_ZIFFERN").is_ok();
    let mut out = Vec::new();
    let mut pairs: Vec<(usize, f64, usize)> = Vec::new();
    let mut at: Vec<(f64, f64, f64)> = Vec::new();
    if dbg {
        for d in dets.iter().filter(|d| d.class.starts_with("time_")) {
            eprintln!("Fund {} {:.2} Zeile {} bei {:.0} Höhe {:.1}", d.class, d.prob, d.staff, d.x, (d.y - line_y(&staves[d.staff], 2, d.x)) / interline(&staves[d.staff]));
        }
    }
    for (k, st) in staves.iter().enumerate() {
        let il = interline(st);
        // Höhe in Linienabständen über (−) bzw. unter (+) der Mittellinie
        let off = |d: &Det| (d.y - line_y(st, 2, d.x)) / il;
        for d in dets.iter().filter(|d| d.staff == k && d.class == "time_c" && d.prob >= 0.6 && off(d).abs() < 0.8) {
            out.push(Meter { staff: k, x: d.x, time: (4, 4) });
        }
        let nums: Vec<&Det> = dets.iter().filter(|d| d.staff == k && d.class == "time_num").collect();
        for a in nums.iter().filter(|d| (off(d) + 1.0).abs() < 0.7) {
            let below = nums.iter().filter(|b| (off(b) - 1.0).abs() < 0.7 && (b.x - a.x).abs() < 0.9 * il).max_by(|p, q| p.prob.total_cmp(&q.prob));
            let Some(b) = below.filter(|b| b.prob.max(a.prob) >= 0.45) else { continue };
            pairs.push((k, a.x, at.len()));
            at.extend([(a.x, a.y, il), (b.x, b.y, il)]);
        }
    }
    let got = numbers(img, &at);
    for (staff, x, i) in pairs {
        let ((b, pb), (t, pt)) = (got[i], got[i + 1]);
        if dbg {
            eprintln!("Taktangabe Zeile {staff} x {x:.0}: {b} ({pb:.2}) / {t} ({pt:.2})");
        }
        if pb >= 0.6 && pt >= 0.6 && b > 0 && [2, 4, 8, 16].contains(&t) {
            out.push(Meter { staff, x, time: (b, t) });
        }
    }
    out
}
