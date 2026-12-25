//! Bildaufbereitung: Hintergrund ausgleichen, binarisieren, Schräglage korrigieren.

use image::{GrayImage, Luma};
use rayon::prelude::*;

/// Binärbild: `true` = schwarz (Vordergrund).
#[derive(Clone)]
pub struct Binary {
    pub width: u32,
    pub height: u32,
    pub data: Vec<bool>,
}

impl Binary {
    /// außerhalb des Bildes (angeschnittene Notenzeilen): weiß
    #[inline]
    pub fn get(&self, x: u32, y: u32) -> bool {
        x < self.width && self.data.get((y as usize) * self.width as usize + x as usize).copied().unwrap_or(false)
    }

    pub fn crop(&self, x0: u32, y0: u32, w: u32, h: u32) -> Binary {
        let mut data = Vec::with_capacity((w * h) as usize);
        for y in y0..y0 + h {
            let row = (y * self.width) as usize;
            data.extend_from_slice(&self.data[row + x0 as usize..row + (x0 + w) as usize]);
        }
        Binary { width: w, height: h, data }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Filter {
    Triangle,
    Lanczos3,
}

/// Größe ändern wie `image::imageops::resize`, aber zeilenweise auf allen Kernen und für Graustufen
/// zugeschnitten – ein Vielfaches schneller, Ergebnis bis auf Rundung gleich.
pub fn resize(img: &GrayImage, w: u32, h: u32, filter: Filter) -> GrayImage {
    let (sw, sh) = img.dimensions();
    if (sw, sh) == (w, h) || w == 0 || h == 0 || sw == 0 || sh == 0 {
        return img.clone();
    }
    let sinc = |x: f32| if x == 0.0 { 1.0 } else { (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x) };
    let (support, f): (f32, Box<dyn Fn(f32) -> f32>) = match filter {
        Filter::Triangle => (1.0, Box::new(|x: f32| (1.0 - x.abs()).max(0.0))),
        Filter::Lanczos3 => (3.0, Box::new(move |x: f32| if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 })),
    };
    // je Zielpunkt: erste Quelle und Gewichte
    let weights = |from: u32, to: u32| -> Vec<(usize, Vec<f32>)> {
        let ratio = from as f32 / to as f32;
        let scale = ratio.max(1.0);
        let reach = support * scale;
        (0..to)
            .map(|o| {
                let c = (o as f32 + 0.5) * ratio;
                let l = ((c - reach).floor() as i64).clamp(0, from as i64 - 1) as usize;
                let r = ((c + reach).ceil() as i64).clamp(l as i64 + 1, from as i64) as usize;
                let mut ws: Vec<f32> = (l..r).map(|i| f((i as f32 - (c - 0.5)) / scale)).collect();
                let sum: f32 = ws.iter().sum();
                ws.iter_mut().for_each(|v| *v /= sum);
                (l, ws)
            })
            .collect()
    };
    let (wx, wy) = (weights(sw, w), weights(sh, h));
    let src = img.as_raw();
    let (swu, wu) = (sw as usize, w as usize);
    let mut mid = vec![0f32; wu * sh as usize];
    mid.par_chunks_mut(wu).enumerate().for_each(|(y, row)| {
        let line = &src[y * swu..(y + 1) * swu];
        for (o, (l, ws)) in row.iter_mut().zip(&wx) {
            *o = ws.iter().zip(&line[*l..]).map(|(k, &p)| k * p as f32).sum();
        }
    });
    let mut out = GrayImage::new(w, h);
    out.par_chunks_mut(wu).enumerate().for_each(|(y, row)| {
        let (l, ws) = &wy[y];
        let mut acc = vec![0f32; wu];
        for (i, k) in ws.iter().enumerate() {
            for (a, m) in acc.iter_mut().zip(&mid[(l + i) * wu..(l + i + 1) * wu]) {
                *a += k * m;
            }
        }
        for (o, a) in row.iter_mut().zip(&acc) {
            *o = a.round().clamp(0.0, 255.0) as u8;
        }
    });
    out
}

/// Hintergrund ausgleichen: teilt durch eine grobe Schätzung der Papierhelligkeit.
/// Entfernt Schatten und Verläufe (Handyfotos), lässt Scans praktisch unverändert.
pub fn flatten_background(img: &GrayImage) -> GrayImage {
    let (w, h) = img.dimensions();
    // Hintergrund = Maximum in groben Kacheln (Papier ist hell), danach weichgezeichnet
    let tile = (w.max(h) / 40).clamp(16, 128);
    let tw = w.div_ceil(tile);
    let th = h.div_ceil(tile);
    let mut bg = GrayImage::new(tw, th);
    for ty in 0..th {
        for tx in 0..tw {
            let mut hist = [0u32; 256];
            let mut n = 0;
            for y in (ty * tile)..((ty + 1) * tile).min(h) {
                for x in (tx * tile)..((tx + 1) * tile).min(w) {
                    hist[img.get_pixel(x, y).0[0] as usize] += 1;
                    n += 1;
                }
            }
            // 90. Perzentil statt Maximum → robust gegen einzelne Glanzpunkte
            let mut acc = 0;
            let mut v = 255u8;
            for (i, c) in hist.iter().enumerate().rev() {
                acc += c;
                if acc * 10 >= n {
                    v = i as u8;
                    break;
                }
            }
            bg.put_pixel(tx, ty, Luma([v.max(1)]));
        }
    }
    let bg = image::imageops::blur(&bg, 1.5);
    let bg = resize(&bg, w, h, Filter::Triangle);

    let mut out = GrayImage::new(w, h);
    let wu = (w as usize).max(1);
    out.par_chunks_mut(wu).zip(img.as_raw().par_chunks(wu)).zip(bg.as_raw().par_chunks(wu)).for_each(|((o, p), b)| {
        for ((o, &p), &b) in o.iter_mut().zip(p).zip(b) {
            let v = p as f32 / b.max(1) as f32 * 255.0;
            *o = v.clamp(0.0, 255.0) as u8;
        }
    });
    out
}

/// Sauvola-Binarisierung (lokaler Schwellwert, robust bei ungleichmäßiger Belichtung).
/// `window` ≈ 2–3 Linienabstände, `k` 0.2–0.5 (größer = weniger Schwarz).
pub fn sauvola(img: &GrayImage, window: u32, k: f32) -> Binary {
    sauvola_cut(img, window, k, 200.0)
}

/// Wie [`sauvola`]; ab Helligkeit `cut` ist nichts schwarz (blasse Scans brauchen mehr als 200).
pub fn sauvola_cut(img: &GrayImage, window: u32, k: f32, cut: f64) -> Binary {
    let (w, h) = img.dimensions();
    let (wu, hu) = (w as usize, h as usize);
    let r = (window / 2).max(1) as usize;
    let mut data = vec![false; wu * hu];
    let px = img.as_raw();
    // Zeilenblöcke gleichzeitig; je Block laufen Spaltensummen (ganzzahlig, also exakt) mit
    const ROWS: usize = 96;
    data.par_chunks_mut((wu * ROWS).max(1)).enumerate().for_each(|(bi, block)| {
        let first = bi * ROWS;
        let mut cs = vec![0u32; wu];
        let mut cq = vec![0u32; wu];
        let add = |y: usize, plus: bool, cs: &mut [u32], cq: &mut [u32]| {
            for ((s, q), &p) in cs.iter_mut().zip(cq.iter_mut()).zip(&px[y * wu..(y + 1) * wu]) {
                let v = p as u32;
                if plus {
                    *s += v;
                    *q += v * v;
                } else {
                    *s -= v;
                    *q -= v * v;
                }
            }
        };
        let (mut top, mut bot) = (first.saturating_sub(r), first.saturating_sub(r));
        for (yi, row) in block.chunks_mut(wu.max(1)).enumerate() {
            let y = first + yi;
            let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(hu));
            while bot < y1 {
                add(bot, true, &mut cs, &mut cq);
                bot += 1;
            }
            while top < y0 {
                add(top, false, &mut cs, &mut cq);
                top += 1;
            }
            let (mut s, mut q) = (0u64, 0u64);
            let (mut l, mut rr) = (0usize, 0usize);
            for x in 0..wu {
                let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(wu));
                while rr < x1 {
                    s += cs[rr] as u64;
                    q += cq[rr] as u64;
                    rr += 1;
                }
                while l < x0 {
                    s -= cs[l] as u64;
                    q -= cq[l] as u64;
                    l += 1;
                }
                let v = px[y * wu + x] as f64;
                // sehr helle Bereiche nie schwarz (verhindert Rauschen auf leerem Papier)
                if v >= cut {
                    continue;
                }
                let n = ((y1 - y0) * (x1 - x0)) as f64;
                let mean = s as f64 / n;
                let var = (q as f64 / n - mean * mean).max(0.0);
                let t = mean * (1.0 + k as f64 * (var.sqrt() / 128.0 - 1.0));
                row[x] = v < t;
            }
        }
    });
    Binary { width: w, height: h, data }
}

/// Schätzt die Schräglage (Grad) über die Schärfe der Zeilenprojektion.
/// Notenlinien liefern bei richtigem Winkel sehr ausgeprägte Spitzen.
pub fn estimate_skew(bin: &Binary, max_deg: f32) -> f32 {
    // Verkleinert arbeiten: jede n-te Spalte reicht
    let step = (bin.width / 600).max(1);
    // Tintenpunkte der Stichproben-Spalten einmal sammeln (statt je Winkel das ganze Bild zu lesen)
    let cx = bin.width as f32 / 2.0;
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let mut x = 0;
    while x < bin.width {
        for y in 0..bin.height {
            if bin.get(x, y) {
                pts.push((x as f32 - cx, y as f32));
            }
        }
        x += step;
    }
    let mut proj = vec![0u32; bin.height as usize + 1];
    let mut score = |deg: f32| -> f64 {
        let t = deg.to_radians().tan();
        proj.iter_mut().for_each(|v| *v = 0);
        for &(dx, y) in &pts {
            let yy = (y - dx * t).round();
            if yy >= 0.0 && (yy as usize) < proj.len() {
                proj[yy as usize] += 1;
            }
        }
        proj.iter().map(|&v| (v as f64) * (v as f64)).sum()
    };
    // grob, dann fein
    let mut best = (0.0f32, score(0.0));
    let mut a = -max_deg;
    while a <= max_deg + 1e-3 {
        let s = score(a);
        if s > best.1 {
            best = (a, s);
        }
        a += 0.25;
    }
    let center = best.0;
    let mut a = center - 0.25;
    while a <= center + 0.25 + 1e-3 {
        let s = score(a);
        if s > best.1 {
            best = (a, s);
        }
        a += 0.05;
    }
    best.0
}

/// Dreht ein Graustufenbild um `deg` Grad (bilinear, Ränder weiß).
pub fn rotate(img: &GrayImage, deg: f32) -> GrayImage {
    if deg.abs() < 0.03 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut out = GrayImage::from_pixel(w, h, Luma([255]));
    out.par_chunks_mut(w.max(1) as usize).enumerate().for_each(|(y, row)| {
        let y = y as u32;
        for x in 0..w {
            // Rückwärtsabbildung: Zielpunkt → Quelle
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let sx = c * dx - s * dy + cx;
            let sy = s * dx + c * dy + cy;
            if sx < 0.0 || sy < 0.0 || sx >= (w - 1) as f32 || sy >= (h - 1) as f32 {
                continue;
            }
            let (x0, y0) = (sx.floor() as u32, sy.floor() as u32);
            let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
            let p = |xx, yy| img.get_pixel(xx, yy).0[0] as f32;
            let v = p(x0, y0) * (1.0 - fx) * (1.0 - fy)
                + p(x0 + 1, y0) * fx * (1.0 - fy)
                + p(x0, y0 + 1) * (1.0 - fx) * fy
                + p(x0 + 1, y0 + 1) * fx * fy;
            row[x as usize] = v.round() as u8;
        }
    });
    out
}

#[cfg(test)]
mod tests_resize {
    use super::*;

    #[test]
    fn wie_die_bibliothek() {
        let img = GrayImage::from_fn(61, 43, |x, y| Luma([((x * 37 + y * 91 + x * y) % 256) as u8]));
        for (w, h) in [(150, 101), (31, 20), (61, 90)] {
            for (f, g) in [(Filter::Triangle, image::imageops::FilterType::Triangle), (Filter::Lanczos3, image::imageops::FilterType::Lanczos3)] {
                let (a, b) = (resize(&img, w, h, f), image::imageops::resize(&img, w, h, g));
                let worst = a.as_raw().iter().zip(b.as_raw()).map(|(p, q)| p.abs_diff(*q)).max().unwrap();
                assert!(worst <= 2, "{w}x{h}: {worst}");
            }
        }
    }
}
