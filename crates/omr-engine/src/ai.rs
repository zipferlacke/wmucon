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

/// Kantenlänge eines Fensters, das das Modell auf einmal sieht
pub const WIN: usize = 288;

pub struct SegModel {
    model: Model,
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
        Ok(SegModel { model })
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Result<SegModel> {
        let model = Model::load(bytes).map_err(|e| Error::Format(format!("KI-Modell: {e}")))?;
        Ok(SegModel { model })
    }

    /// Karte für ein Seitenbild. `interline` = Linienabstand im Bild; das Modell erwartet etwa
    /// 12 px. Nur Streifen um die Notenzeilen werden gerechnet (`rows`: y-Bereiche im Bild).
    pub fn segment(&self, img: &GrayImage, interline: f64, rows: &[(f64, f64)]) -> Result<SegMap> {
        self.segment_progress(img, interline, rows, &|_| {})
    }

    /// Wie [`SegModel::segment`], meldet nach jeder Fensterreihe den fertigen Anteil (0..1).
    pub fn segment_progress(&self, img: &GrayImage, interline: f64, rows: &[(f64, f64)], progress: &dyn Fn(f64)) -> Result<SegMap> {
    crate::memo::timed("ki-karte", || {
        let mut plan = SegPlan::new(img, interline, rows)?;
        let (n, per_row) = (plan.len(), plan.per_row);
        for start in (0..n).step_by(per_row) {
            // eine Reihe Fenster als Stapel
            let end = (start + per_row).min(n);
            let input: Vec<u8> = (start..end).flat_map(|i| plan.input(i)).collect();
            let prob = self.infer(&input)?;
            for (k, p) in prob.chunks_exact(WIN * WIN * 4).enumerate() {
                plan.add(start + k, p)?;
            }
            progress(end as f64 / n as f64);
        }
        Ok(plan.finish())
        })
}

    /// Ein oder mehrere Fenster (je `WIN`×`WIN` Graustufen) rechnen: 4 Wahrscheinlichkeiten je Pixel.
    pub fn infer(&self, gray: &[u8]) -> Result<Vec<f32>> {
        if gray.is_empty() || gray.len() % (WIN * WIN) != 0 {
            return Err(Error::Format("KI: falsche Fenstergröße".into()));
        }
        let rgb: Vec<u8> = gray.iter().flat_map(|&v| [v, v, v]).collect();
        let input = NdTensor::from_data([gray.len() / (WIN * WIN), WIN, WIN, 3], rgb);
        let out = self.model.run_one(input.view().into(), None).map_err(|e| Error::Format(format!("KI: {e}")))?;
        let prob: Tensor<f32> = out.try_into().map_err(|_| Error::Format("KI: unerwartete Ausgabe".into()))?;
        Ok(prob.to_vec())
    }
}

/// Zerlegung einer Seite in Fenster. Jedes Fenster lässt sich unabhängig rechnen – im Browser
/// verteilt auf mehrere Worker (js/worker.js), in der App reihenweise als Stapel.
pub struct SegPlan {
    small: GrayImage,
    scale: f64,
    /// linke obere Ecken, reihenweise
    windows: Vec<(usize, usize)>,
    per_row: usize,
    acc: Vec<f32>,
    cnt: Vec<u16>,
}

impl SegPlan {
    pub fn new(img: &GrayImage, interline: f64, rows: &[(f64, f64)]) -> Result<SegPlan> {
        let scale = (12.5 / interline).min(1.0);
        let (w, h) = (((img.width() as f64) * scale).round() as u32, ((img.height() as f64) * scale).round() as u32);
        let (wu, hu) = (w as usize, h as usize);
        if wu < WIN || hu < WIN {
            return Err(Error::Format("Seite zu klein für die KI-Erkennung".into()));
        }
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
        // Schritt 256 (32 px Überlappung), am Ende bündig mit dem Rand
        let starts = |len: usize| -> Vec<usize> {
            let last = len - WIN;
            (0..last).step_by(WIN - 32).chain(std::iter::once(last)).collect()
        };
        let xs = starts(wu);
        // nur wo Notenzeilen liegen
        let used = |y: usize| {
            let (a, b) = (y as f64 / scale, (y + WIN) as f64 / scale);
            rows.is_empty() || rows.iter().any(|&(r0, r1)| r1 > a && r0 < b)
        };
        let windows = starts(hu).into_iter().filter(|&y| used(y)).flat_map(|y| xs.iter().map(move |&x| (x, y))).collect();
        Ok(SegPlan { small, scale, windows, per_row: xs.len(), acc: vec![0.0; wu * hu * 4], cnt: vec![0; wu * hu] })
    }

    /// Anzahl der Fenster
    pub fn len(&self) -> usize {
        self.windows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// Graustufen eines Fensters (`WIN`×`WIN`)
    pub fn input(&self, i: usize) -> Vec<u8> {
        let (x0, y0) = self.windows[i];
        let (w, raw) = (self.small.width() as usize, self.small.as_raw());
        (0..WIN).flat_map(|y| raw[(y0 + y) * w + x0..][..WIN].iter().copied()).collect()
    }

    /// Ergebnis eines Fensters eintragen (Überlappungen werden gemittelt)
    pub fn add(&mut self, i: usize, prob: &[f32]) -> Result<()> {
        if prob.len() != WIN * WIN * 4 {
            return Err(Error::Format("KI: unerwartete Ausgabe".into()));
        }
        let &(x0, y0) = self.windows.get(i).ok_or_else(|| Error::Format("KI: Fenster gibt es nicht".into()))?;
        let w = self.small.width() as usize;
        for (k, p) in prob.chunks_exact(4).enumerate() {
            let dst = (y0 + k / WIN) * w + x0 + k % WIN;
            for c in 0..4 {
                self.acc[dst * 4 + c] += p[c];
            }
            self.cnt[dst] += 1;
        }
        Ok(())
    }

    pub fn finish(self) -> SegMap {
        let cls = self
            .acc
            .chunks_exact(4)
            .zip(&self.cnt)
            .map(|(p, &n)| if n == 0 { BG } else { (0..4).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap() as u8 })
            .collect();
        SegMap { width: self.small.width(), height: self.small.height(), scale: self.scale, cls }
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
