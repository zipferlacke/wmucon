//! Bögen (Halte- und Bindebögen): dünne, gekrümmte Striche zwischen Notenköpfen.
//!
//! Gesucht wird im Bild ohne Notenlinien: Komponenten, die breit und flach sind, deren Strich
//! dünn ist und deren Mitte deutlich von der Verbindungslinie der Enden abweicht (gerade Striche
//! wie Balken, Gabeln oder Bindestriche fallen dadurch heraus).

use crate::preprocess::Binary;
use crate::raster::{components, remove_staff_lines};
use crate::scale::Scale;
use crate::symbols::{sym_pub, Head, Stem};
use omr_core::omr::Symbol;
use omr_core::omr::Staff;

#[derive(Debug, Clone)]
pub struct Curve {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    /// Bauch nach oben (Bogen über den Noten)
    pub above: bool,
    /// Köpfe an den Enden (Index in `heads`); `None` = Bogen läuft über den Zeilenrand
    pub left: Option<usize>,
    pub right: Option<usize>,
    pub bbox: (f64, f64, f64, f64),
}

pub fn find(bin: &Binary, staves: &[Staff], scale: &Scale, heads: &[Head], stems: &[Stem], starts: &[f64], overlay: &mut Vec<Symbol>) -> Vec<Curve> {
    let il = scale.interline as f64;
    if staves.is_empty() {
        return vec![];
    }
    let mut clean = remove_staff_lines(bin, staves, scale.line);
    // Köpfe und Hälse entfernen, damit Bögen, die sie berühren, frei stehen
    let (bw, bh) = (clean.width as i64, clean.height as i64);
    let mut wipe = |x0: f64, y0: f64, x1: f64, y1: f64| {
        for y in (y0.floor() as i64).max(0)..=(y1.ceil() as i64).min(bh - 1) {
            for x in (x0.floor() as i64).max(0)..=(x1.ceil() as i64).min(bw - 1) {
                clean.data[(y * bw + x) as usize] = false;
            }
        }
    };
    for h in heads {
        wipe(h.x - 0.7 * il, h.y - 0.5 * il, h.x + 0.7 * il, h.y + 0.5 * il);
    }
    let lt = scale.line as f64;
    for s in stems {
        wipe(s.x - lt - 1.0, s.y0.min(s.y1), s.x + lt + 1.0, s.y0.max(s.y1));
    }
    let dbg = std::env::var("OMR_CURVES").is_ok();
    if let Ok(path) = std::env::var("OMR_CURVES_PNG") {
        let img = image::GrayImage::from_fn(clean.width, clean.height, |x, y| image::Luma([if clean.data[(y * clean.width + x) as usize] { 0 } else { 255 }]));
        let _ = img.save(path);
    }
    let (lab, comps) = components(&clean, true);
    let w = clean.width as usize;
    // dünne Stücke mit Mittellinie je Spalte
    struct Piece {
        x0: usize,
        x1: usize,
        y0: f64,
        y1: f64,
        ys: Vec<Option<f64>>,
        thick: f64,
    }
    let mut pieces: Vec<Piece> = Vec::new();
    for (ci, c) in comps.iter().enumerate() {
        let (cw, ch) = (c.w() as f64, c.h() as f64);
        if cw < 0.5 * il || cw > 60.0 * il || ch > 0.4 * cw + 0.6 * il || ch > 5.0 * il {
            continue;
        }
        let id = ci as u32 + 1;
        let mut ys = Vec::with_capacity(c.w() as usize);
        let mut thick = 0usize;
        let mut tsum = 0.0;
        for x in c.x0..=c.x1 {
            let (mut n, mut s) = (0.0, 0.0);
            for y in c.y0..=c.y1 {
                if lab[y as usize * w + x as usize] == id {
                    n += 1.0;
                    s += y as f64;
                }
            }
            if n > 0.75 * il {
                thick += 1;
            }
            tsum += n;
            ys.push((n > 0.0).then(|| s / n));
        }
        let cnt = ys.iter().flatten().count().max(1) as f64;
        if thick as f64 > 0.25 * ys.len() as f64 || tsum / cnt > 0.45 * il {
            continue;
        }
        pieces.push(Piece { x0: c.x0 as usize, x1: c.x1 as usize, y0: c.y0 as f64, y1: c.y1 as f64, ys, thick: tsum / cnt });
    }
    pieces.sort_by_key(|p| p.x0);
    // Stücke verketten (Notenlinien und Hälse schneiden Bögen in Teile)
    let end_y = |p: &Piece, right: bool| -> f64 {
        let k = (p.ys.len() / 5).max(1);
        let r: Vec<f64> = if right { p.ys[p.ys.len() - k..].iter().flatten().copied().collect() } else { p.ys[..k].iter().flatten().copied().collect() };
        r.iter().sum::<f64>() / r.len().max(1) as f64
    };
    let mut used = vec![false; pieces.len()];
    let mut chains: Vec<Vec<usize>> = Vec::new();
    for i in 0..pieces.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut chain = vec![i];
        loop {
            let last = &pieces[*chain.last().unwrap()];
            let ye = end_y(last, true);
            let next = (0..pieces.len())
                .filter(|&j| !used[j])
                .filter(|&j| {
                    let p = &pieces[j];
                    let gap = p.x0 as f64 - last.x1 as f64;
                    gap > -0.3 * il && gap < 2.5 * il && (end_y(p, false) - ye).abs() < 0.4 * il + 0.2 * gap.max(0.0)
                })
                .min_by(|&a, &b| (pieces[a].x0 as f64 - last.x1 as f64).abs().total_cmp(&(pieces[b].x0 as f64 - last.x1 as f64).abs()));
            match next {
                Some(j) => {
                    used[j] = true;
                    chain.push(j);
                }
                None => break,
            }
        }
        chains.push(chain);
    }
    let mut out = Vec::new();
    for chain in chains {
        let x0 = pieces[chain[0]].x0;
        let x1 = chain.iter().map(|&i| pieces[i].x1).max().unwrap();
        let cw = (x1 - x0 + 1) as f64;
        let ytop = chain.iter().map(|&i| pieces[i].y0).fold(f64::MAX, f64::min);
        let ybot = chain.iter().map(|&i| pieces[i].y1).fold(f64::MIN, f64::max);
        let ch = ybot - ytop + 1.0;
        if cw < 1.6 * il || ch > 0.35 * cw + 0.6 * il || ch < 0.25 * il {
            continue;
        }
        let mut ys: Vec<Option<f64>> = vec![None; x1 - x0 + 1];
        for &i in &chain {
            let p = &pieces[i];
            for (k, v) in p.ys.iter().enumerate() {
                if v.is_some() {
                    ys[p.x0 - x0 + k] = *v;
                }
            }
        }
        let filled = ys.iter().filter(|v| v.is_some()).count() as f64 / ys.len() as f64;
        if dbg {
            eprintln!("Kandidat {x0},{ytop:.0} {cw}x{ch} Stücke {} filled {filled:.2} dick {:.1}", chain.len(), pieces[chain[0]].thick);
        }
        if filled < 0.7 {
            continue;
        }
        let k = (ys.len() / 12).max(1);
        let avg = |r: &[Option<f64>]| {
            let v: Vec<f64> = r.iter().flatten().copied().collect();
            v.iter().sum::<f64>() / v.len().max(1) as f64
        };
        let (ya, yb) = (avg(&ys[..k]), avg(&ys[ys.len() - k..]));
        let n = ys.len() as f64;
        let mut dev: f64 = 0.0;
        for (i, v) in ys.iter().enumerate() {
            if let Some(y) = v {
                let line = ya + (yb - ya) * i as f64 / (n - 1.0);
                if (y - line).abs() > dev.abs() {
                    dev = y - line;
                }
            }
        }
        if dbg {
            eprintln!("  dev {dev:.1} il {il:.1}");
        }
        if dev.abs() < 0.22 * il || dev.abs() < 0.03 * cw {
            continue;
        }
        // Gleichmäßig gebogen: Mitte weicht deutlich in dieselbe Richtung ab
        let mid = avg(&ys[ys.len() * 2 / 5..ys.len() * 3 / 5 + 1]);
        let mid_dev = mid - (ya + yb) / 2.0;
        if mid_dev.signum() != dev.signum() || mid_dev.abs() < 0.5 * dev.abs() {
            continue;
        }
        let c = crate::raster::Comp { x0: x0 as u32, y0: ytop as u32, x1: x1 as u32, y1: ybot as u32, area: 0 };
        let above = dev < 0.0;
        let (x0, x1) = (x0 as f64, x1 as f64);
        // nächstgelegener Kopf je Ende
        let near = |x: f64, y: f64, left_end: bool| -> Option<usize> {
            heads
                .iter()
                .enumerate()
                .filter(|(_, h)| {
                    let dx = if left_end { x - h.x } else { h.x - x };
                    dx > -1.4 * il && dx < 1.6 * il && (h.y - y).abs() < 3.0 * il
                })
                .min_by(|a, b| {
                    let s = |h: &Head| (h.x - x).abs() + 0.6 * (h.y - y).abs();
                    s(a.1).total_cmp(&s(b.1))
                })
                .map(|(i, _)| i)
        };
        let left = near(x0, ya, true);
        let right = near(x1, yb, false);
        // nächste Notenzeile
        let staff = staves
            .iter()
            .enumerate()
            .min_by(|a, b| ((a.1.top + a.1.bottom) / 2.0 - c.cy()).abs().total_cmp(&((b.1.top + b.1.bottom) / 2.0 - c.cy()).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let st = &staves[staff];
        let at_start = x0 < starts.get(staff).copied().unwrap_or(st.left) + 2.5 * il;
        let at_end = x1 > st.right - 2.0 * il;
        let ok = match (left, right) {
            (Some(a), Some(b)) => a != b,
            (None, Some(_)) => at_start,
            (Some(_), None) => at_end,
            _ => false,
        };
        if dbg {
            eprintln!("  links {left:?} rechts {right:?} start {at_start} ende {at_end}");
        }
        if !ok {
            continue;
        }
        out.push(Curve { x0, y0: ya, x1, y1: yb, above, left, right, bbox: (x0, c.y0 as f64, cw, ch) });
        let tie = matches!((left, right), (Some(a), Some(b)) if heads[a].steps == heads[b].steps && heads[a].staff == heads[b].staff);
        overlay.push(sym_pub("slur", if tie { "TIE" } else { "SLUR" }, "expression", x0, c.y0 as f64, cw, ch, 0.8, staff));
    }
    out
}
