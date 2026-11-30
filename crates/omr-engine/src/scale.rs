//! Maßstab einer Seite messen – wie der SCALE-Schritt von Audiveris:
//! * Linienstärke  = häufigste Länge vertikaler Schwarz-Läufe
//! * Linienabstand = häufigste Länge „Schwarz-Lauf + folgender Weiß-Lauf“ (Combo-Histogramm)

use crate::preprocess::Binary;
use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Scale {
    /// Linienstärke in Pixel
    pub line: f32,
    /// Abstand von Linienmitte zu Linienmitte in Pixel
    pub interline: f32,
}

/// Misst den Maßstab; `None`, wenn kein klares Linienmuster vorhanden ist.
pub fn measure(bin: &Binary) -> Option<Scale> {
    let max_len = (bin.height / 8).clamp(16, 400) as usize;
    let mut black = vec![0u64; max_len + 1];
    let mut combo = vec![0u64; max_len * 2 + 2];
    let step = (bin.width / 800).max(1);

    let mut x = 0;
    while x < bin.width {
        let mut y = 0;
        let mut prev_black: Option<usize> = None;
        while y < bin.height {
            let start = y;
            let is_black = bin.get(x, y);
            while y < bin.height && bin.get(x, y) == is_black {
                y += 1;
            }
            let len = (y - start) as usize;
            if is_black {
                if len <= max_len {
                    black[len] += 1;
                    prev_black = Some(len);
                } else {
                    prev_black = None;
                }
            } else if let Some(b) = prev_black.take() {
                // Weiß-Lauf am Bildrand zählt nicht
                if y < bin.height && b + len < combo.len() {
                    combo[b + len] += 1;
                }
            }
        }
        x += step;
    }

    let line = argmax(&black[1..])? + 1;
    // Combo: Peak deutlich über der Linienstärke suchen (Abstand ≥ 3 × Linie)
    let min_combo = (line * 3).max(4);
    let (ci, cv) = combo
        .iter()
        .enumerate()
        .skip(min_combo)
        .max_by_key(|(_, v)| **v)?;
    let total: u64 = combo.iter().sum();
    // Ein echtes Notenlinien-Muster ergibt einen klaren Gipfel
    if *cv < 20 || (*cv as f64) < total as f64 * 0.04 {
        return None;
    }
    // Teilpixel-Genauigkeit über die Nachbarn
    let interline = refine(&combo, ci);
    let line = refine(&black, line);
    Some(Scale { line: line.max(1.0), interline })
}

fn argmax(v: &[u64]) -> Option<usize> {
    let (i, m) = v.iter().enumerate().max_by_key(|(_, x)| **x)?;
    (*m > 0).then_some(i)
}

fn refine(h: &[u64], i: usize) -> f32 {
    let a = if i > 0 { h[i - 1] as f32 } else { 0.0 };
    let b = h[i] as f32;
    let c = h.get(i + 1).copied().unwrap_or(0) as f32;
    let sum = a + b + c;
    if sum == 0.0 {
        return i as f32;
    }
    (i as f32 - 1.0) * a / sum + i as f32 * b / sum + (i as f32 + 1.0) * c / sum
}
