//! homr-Notensystem-Positionen (`homr --write-staff-positions`).
//!
//! Format pro Zeile (YOLO-artig, alles relativ zur Bildgröße 0..1):
//! `klasse center_x center_y breite höhe` – Klasse 1 = Teil eines Klaviersystems.

use crate::omr::Staff;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StaffBox {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub grand_staff: bool,
    /// Gibt es an dieser Stelle auch ein Audiveris-Notensystem?
    pub found_by_audiveris: bool,
}

/// Liest die Textdatei und rechnet in Pixel der Zielseite um.
pub fn parse_staff_positions(text: &str, width: f64, height: f64) -> Vec<StaffBox> {
    text.lines()
        .filter_map(|line| {
            let v: Vec<f64> = line
                .split_whitespace()
                .filter_map(|p| p.parse::<f64>().ok())
                .collect();
            if v.len() != 5 {
                return None;
            }
            let (cls, cx, cy, w, h) = (v[0], v[1], v[2], v[3], v[4]);
            Some(StaffBox {
                x: (cx - w / 2.0) * width,
                y: (cy - h / 2.0) * height,
                w: w * width,
                h: h * height,
                grand_staff: cls != 0.0,
                found_by_audiveris: false,
            })
        })
        .collect()
}

/// Markiert jede homr-Box, die (genug) mit einem Audiveris-Notensystem überlappt.
pub fn mark_found(boxes: &mut [StaffBox], staves: &[Staff]) {
    for b in boxes.iter_mut() {
        let area = (b.w * b.h).max(1.0);
        b.found_by_audiveris = staves.iter().any(|s| {
            let ix = (b.x + b.w).min(s.right) - b.x.max(s.left);
            let iy = (b.y + b.h).min(s.bottom) - b.y.max(s.top);
            ix > 0.0 && iy > 0.0 && (ix * iy) / area > 0.25
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_match() {
        let txt = "0 0.5 0.1 0.8 0.04\n1 0.5 0.5 0.8 0.04\nkaputt\n";
        let mut boxes = parse_staff_positions(txt, 1000.0, 2000.0);
        assert_eq!(boxes.len(), 2);
        assert!((boxes[0].x - 100.0).abs() < 1e-6);
        assert!((boxes[0].y - 160.0).abs() < 1e-6);
        assert!((boxes[0].h - 80.0).abs() < 1e-6);
        let staves = vec![Staff { left: 110.0, right: 890.0, top: 165.0, bottom: 235.0, ..Default::default() }];
        mark_found(&mut boxes, &staves);
        assert!(boxes[0].found_by_audiveris);
        assert!(!boxes[1].found_by_audiveris);
    }
}
