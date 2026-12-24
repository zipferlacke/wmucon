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
    #[inline]
    pub fn get(&self, x: u32, y: u32) -> bool {
        self.data[(y * self.width + x) as usize]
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
    let bg = image::imageops::resize(&bg, w, h, image::imageops::FilterType::Triangle);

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
    // Integralbilder für Summe und Quadratsumme
    let mut sum = vec![0f64; (wu + 1) * (hu + 1)];
    let mut sq = vec![0f64; (wu + 1) * (hu + 1)];
    for y in 0..hu {
        let mut rs = 0f64;
        let mut rq = 0f64;
        for x in 0..wu {
            let v = img.as_raw()[y * wu + x] as f64;
            rs += v;
            rq += v * v;
            let i = (y + 1) * (wu + 1) + x + 1;
            sum[i] = sum[i - (wu + 1)] + rs;
            sq[i] = sq[i - (wu + 1)] + rq;
        }
    }
    let r = (window / 2).max(1) as usize;
    let mut data = vec![false; wu * hu];
    data.par_chunks_mut(wu.max(1)).enumerate().for_each(|(y, row)| {
        let y0 = y.saturating_sub(r);
        let y1 = (y + r + 1).min(hu);
        for x in 0..wu {
            let x0 = x.saturating_sub(r);
            let x1 = (x + r + 1).min(wu);
            let n = ((y1 - y0) * (x1 - x0)) as f64;
            let a = |yy: usize, xx: usize| yy * (wu + 1) + xx;
            let s = sum[a(y1, x1)] - sum[a(y0, x1)] - sum[a(y1, x0)] + sum[a(y0, x0)];
            let q = sq[a(y1, x1)] - sq[a(y0, x1)] - sq[a(y1, x0)] + sq[a(y0, x0)];
            let mean = s / n;
            let var = (q / n - mean * mean).max(0.0);
            let t = mean * (1.0 + k as f64 * (var.sqrt() / 128.0 - 1.0));
            let v = img.as_raw()[y * wu + x] as f64;
            // sehr helle Bereiche nie schwarz (verhindert Rauschen auf leerem Papier)
            row[x] = v < t && v < cut;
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
