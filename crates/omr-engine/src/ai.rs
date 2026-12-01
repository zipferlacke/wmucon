//! KI-Segmentierung (Modell aus oemer, MIT-Lizenz, auf echten Scans trainiert): für jedes Pixel
//! Hintergrund / Hals-oder-Pause / Notenkopf / Schlüssel-oder-Vorzeichen. Läuft über rten
//! (reines Rust), also auch im Browser. Die klassische Erkennung nutzt die Karte als zusätzliche
//! Quelle – vor allem für Notenköpfe, die in alten Drucken und Scans schwer zu fassen sind.

use crate::{Error, Result};
use image::GrayImage;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::path::Path;

/// Klassen der Karte
pub const BG: u8 = 0;
pub const STEM_REST: u8 = 1;
pub const NOTEHEAD: u8 = 2;
pub const CLEF_KEY: u8 = 3;

pub struct SegModel {
    model: Model,
    win: usize,
}

/// Klassenkarte im Maßstab des Seitenbilds × `scale` (Karte ist kleiner als das Bild).
pub struct SegMap {
    pub width: u32,
    pub height: u32,
    /// Kartenpixel pro Bildpixel
    pub scale: f64,
    pub cls: Vec<u8>,
}

impl SegMap {
    /// Klasse am Bildpunkt (x, y) des Seitenbilds
    pub fn at(&self, x: f64, y: f64) -> u8 {
        let (mx, my) = ((x * self.scale) as i64, (y * self.scale) as i64);
        if mx < 0 || my < 0 || mx >= self.width as i64 || my >= self.height as i64 {
            return BG;
        }
        self.cls[my as usize * self.width as usize + mx as usize]
    }
}

impl SegModel {
    pub fn load(path: &Path) -> Result<SegModel> {
        let model = Model::load_file(path).map_err(|e| Error::Format(format!("KI-Modell {}: {e}", path.display())))?;
        Ok(SegModel { model, win: 288 })
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<SegModel> {
        let model = Model::load(bytes).map_err(|e| Error::Format(format!("KI-Modell: {e}")))?;
        Ok(SegModel { model, win: 288 })
    }

    /// Karte für ein Seitenbild. `interline` = Linienabstand im Bild; das Modell erwartet etwa
    /// 12 px. Nur Streifen um die Notenzeilen werden gerechnet (`rows`: y-Bereiche im Bild).
    pub fn segment(&self, img: &GrayImage, interline: f64, rows: &[(f64, f64)]) -> Result<SegMap> {
        let scale = (12.5 / interline).min(1.0);
        let (w, h) = (((img.width() as f64) * scale).round() as u32, ((img.height() as f64) * scale).round() as u32);
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
        let win = self.win;
        let (wu, hu) = (w as usize, h as usize);
        let mut acc = vec![0f32; wu * hu * 4];
        let mut cnt = vec![0u16; wu * hu];
        if wu < win || hu < win {
            return Err(Error::Format("Seite zu klein für die KI-Erkennung".into()));
        }
        // Fenster: 288 px, Schritt 256 (32 px Überlappung), nur wo Notenzeilen liegen
        let step = win - 32;
        let mut ys: Vec<usize> = Vec::new();
        let mut y = 0;
        loop {
            let yy = y.min(hu - win);
            let (a, b) = (yy as f64 / scale, (yy + win) as f64 / scale);
            if rows.is_empty() || rows.iter().any(|&(r0, r1)| r1 > a && r0 < b) {
                ys.push(yy);
            }
            if yy == hu - win {
                break;
            }
            y += step;
        }
        let mut xs: Vec<usize> = Vec::new();
        let mut x = 0;
        loop {
            let xx = x.min(wu - win);
            xs.push(xx);
            if xx == wu - win {
                break;
            }
            x += step;
        }
        let raw = small.as_raw();
        for &y0 in &ys {
            // eine Reihe Fenster als Stapel
            let n = xs.len();
            let mut input = NdTensor::<u8, 4>::zeros([n, win, win, 3]);
            for (i, &x0) in xs.iter().enumerate() {
                for yy in 0..win {
                    let row = &raw[(y0 + yy) * wu + x0..(y0 + yy) * wu + x0 + win];
                    for (xx, &v) in row.iter().enumerate() {
                        for c in 0..3 {
                            input[[i, yy, xx, c]] = v;
                        }
                    }
                }
            }
            let out = self.model.run_one(input.view().into(), None).map_err(|e| Error::Format(format!("KI: {e}")))?;
            let prob: Tensor<f32> = out.try_into().map_err(|_| Error::Format("KI: unerwartete Ausgabe".into()))?;
            let prob = prob.to_vec();
            for (i, &x0) in xs.iter().enumerate() {
                for yy in 0..win {
                    for xx in 0..win {
                        let src = ((i * win + yy) * win + xx) * 4;
                        let dst = (y0 + yy) * wu + x0 + xx;
                        for c in 0..4 {
                            acc[dst * 4 + c] += prob[src + c];
                        }
                        cnt[dst] += 1;
                    }
                }
            }
        }
        let cls = (0..wu * hu)
            .map(|i| {
                if cnt[i] == 0 {
                    return BG;
                }
                let p = &acc[i * 4..i * 4 + 4];
                (0..4).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap() as u8
            })
            .collect();
        Ok(SegMap { width: w, height: h, scale, cls })
    }
}

impl SegMap {
    /// Karte speichern/laden (Entwicklung: KI nicht bei jedem Lauf neu rechnen)
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let mut b = Vec::with_capacity(self.cls.len() + 16);
        b.extend_from_slice(&self.width.to_le_bytes());
        b.extend_from_slice(&self.height.to_le_bytes());
        b.extend_from_slice(&self.scale.to_le_bytes());
        b.extend_from_slice(&self.cls);
        std::fs::write(path, b)
    }
    pub fn load(path: &Path) -> std::io::Result<SegMap> {
        let b = std::fs::read(path)?;
        let width = u32::from_le_bytes(b[0..4].try_into().unwrap());
        let height = u32::from_le_bytes(b[4..8].try_into().unwrap());
        let scale = f64::from_le_bytes(b[8..16].try_into().unwrap());
        Ok(SegMap { width, height, scale, cls: b[16..].to_vec() })
    }
}

/// Karte holen: aus `cache` (falls vorhanden), sonst rechnen und dort ablegen.
pub fn cached(cache: &Path, compute: impl FnOnce() -> Option<SegMap>) -> Option<SegMap> {
    if let Ok(m) = SegMap::load(cache) {
        return Some(m);
    }
    let m = compute()?;
    let _ = m.save(cache);
    Some(m)
}
