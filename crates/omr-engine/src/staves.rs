//! Notenlinien finden.
//!
//! 1. Linien-Maske: nur Schwarz-Pixel aus langen waagrechten Läufen (entfernt Hälse, Köpfe, Text)
//! 2. Vertikale Streifen: pro Streifen Zeilenprojektion → Linienkandidaten (dünne Spitzen)
//! 3. In jedem Streifen 5 Kandidaten mit gleichmäßigem Abstand ≈ Linienabstand suchen
//!    (im gelockerten Modus reichen 4, die fehlende Linie wird ergänzt)
//! 4. Fundstücke benachbarter Streifen verketten → Notenzeile mit leicht gebogenen Linien
//! 5. Links/rechts entlang der Linien bis zum echten Ende verlängern

use crate::preprocess::Binary;
use crate::scale::Scale;
use omr_core::omr::Staff;

/// Strenge der Suche.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Mindestlänge eines waagrechten Laufs (in Linienabständen)
    pub min_run: f32,
    /// Anteil des Streifens, den eine Linie bedecken muss
    pub row_fill: f32,
    /// erlaubte Abweichung des Linienabstands (relativ)
    pub spacing_tol: f32,
    /// mindestens so viele Streifen pro Notenzeile
    pub min_slices: usize,
    /// auch Notenzeilen mit nur 4 sichtbaren Linien akzeptieren
    pub allow_four: bool,
}

impl Params {
    pub const NORMAL: Params =
        Params { min_run: 2.0, row_fill: 0.5, spacing_tol: 0.22, min_slices: 3, allow_four: false };
    /// Für „Hier ist ein Notensystem“: deutlich toleranter.
    pub const RELAXED: Params =
        Params { min_run: 1.2, row_fill: 0.3, spacing_tol: 0.35, min_slices: 2, allow_four: true };
}

/// Ein Treffer in einem Streifen: Mittelpunkt x und die 5 Linien-y.
#[derive(Debug, Clone)]
struct SliceHit {
    slice: usize,
    x: f32,
    ys: [f32; 5],
}

pub fn detect(bin: &Binary, scale: &Scale, p: &Params) -> Vec<Staff> {
    let il = scale.interline;
    if il < 3.0 || bin.width < 10 || bin.height < 10 {
        return vec![];
    }
    let mask = line_mask(bin, (p.min_run * il).max(6.0) as u32);

    // Streifenbreite ~ 4 Linienabstände
    let sw = ((il * 4.0) as u32).clamp(24, 400).min(bin.width);
    let n_slices = (bin.width / sw).max(1) as usize;
    let max_thick = (scale.line * 2.5 + 2.0).max(il * 0.35);

    let mut hits: Vec<SliceHit> = Vec::new();
    for s in 0..n_slices {
        let x0 = s as u32 * sw;
        let x1 = if s + 1 == n_slices { bin.width } else { x0 + sw };
        let width = (x1 - x0) as f32;
        // Zeilenprojektion im Streifen
        let mut prof = vec![0u32; bin.height as usize];
        for y in 0..bin.height {
            let row = (y * bin.width) as usize;
            prof[y as usize] = mask[row + x0 as usize..row + x1 as usize].iter().filter(|b| **b).count() as u32;
        }
        let cands = peaks(&prof, width * p.row_fill, max_thick);
        for ys in five_line_groups(&cands, il, p) {
            hits.push(SliceHit { slice: s, x: (x0 + x1) as f32 / 2.0, ys });
        }
    }

    let chains = link(hits, il);
    let mut staves: Vec<Staff> = chains
        .into_iter()
        .filter(|c| c.len() >= p.min_slices)
        .map(|c| build_staff(&c, &mask, bin.width, il))
        .collect();

    // Überlappende Doppel (z. B. aus „4 Linien“-Varianten) entfernen
    staves.sort_by(|a, b| a.top.total_cmp(&b.top));
    let mut out: Vec<Staff> = Vec::new();
    for s in staves {
        if let Some(last) = out.last() {
            let overlap = last.bottom.min(s.bottom) - last.top.max(s.top);
            let horiz = last.right.min(s.right) - last.left.max(s.left);
            if overlap > il as f64 && horiz > 0.0 {
                // längere behalten
                if (s.right - s.left) > (last.right - last.left) {
                    out.pop();
                    out.push(s);
                }
                continue;
            }
        }
        out.push(s);
    }
    for (i, s) in out.iter_mut().enumerate() {
        s.id = i as i64 + 1;
        s.system_id = s.id;
    }
    out
}

/// Nur Pixel aus waagrechten Schwarz-Läufen mit Mindestlänge.
fn line_mask(bin: &Binary, min_run: u32) -> Vec<bool> {
    let mut mask = vec![false; bin.data.len()];
    for y in 0..bin.height {
        let row = (y * bin.width) as usize;
        let mut x = 0u32;
        while x < bin.width {
            if !bin.data[row + x as usize] {
                x += 1;
                continue;
            }
            let start = x;
            while x < bin.width && bin.data[row + x as usize] {
                x += 1;
            }
            if x - start >= min_run {
                mask[row + start as usize..row + x as usize].fill(true);
            }
        }
    }
    mask
}

/// Zusammenhängende Zeilen über dem Schwellwert → Kandidat (Mitte), wenn dünn genug.
fn peaks(prof: &[u32], min: f32, max_thick: f32) -> Vec<f32> {
    let mut out = Vec::new();
    let mut y = 0;
    while y < prof.len() {
        if (prof[y] as f32) < min {
            y += 1;
            continue;
        }
        let start = y;
        let mut wsum = 0f32;
        let mut sum = 0f32;
        while y < prof.len() && prof[y] as f32 >= min {
            wsum += y as f32 * prof[y] as f32;
            sum += prof[y] as f32;
            y += 1;
        }
        if ((y - start) as f32) <= max_thick {
            out.push(wsum / sum);
        }
    }
    out
}

/// Gruppen gleichmäßig verteilter Linien.
fn five_line_groups(c: &[f32], il: f32, p: &Params) -> Vec<[f32; 5]> {
    let lo = il * (1.0 - p.spacing_tol);
    let hi = il * (1.0 + p.spacing_tol);
    let mut out: Vec<[f32; 5]> = Vec::new();
    let mut used_until = f32::MIN;

    for i in 0..c.len() {
        if c[i] <= used_until {
            continue;
        }
        // Kette von Linien mit passendem Abstand aufbauen (je Schritt die nächstpassende)
        let mut chain = vec![c[i]];
        let mut j = i;
        while chain.len() < 5 {
            let last = *chain.last().unwrap();
            let next = (j + 1..c.len()).find(|&k| {
                let d = c[k] - last;
                d >= lo && d <= hi
            });
            match next {
                Some(k) => {
                    chain.push(c[k]);
                    j = k;
                }
                None => break,
            }
        }
        let group = if chain.len() == 5 {
            Some([chain[0], chain[1], chain[2], chain[3], chain[4]])
        } else if p.allow_four && chain.len() == 4 {
            // Fehlende Linie: oben oder unten? Wir prüfen, ob in doppeltem Abstand eine Linie folgt.
            let d = (chain[3] - chain[0]) / 3.0;
            let below = chain[3] + d;
            Some([chain[0], chain[1], chain[2], chain[3], below])
        } else {
            None
        };
        if let Some(g) = group {
            // Gleichmäßigkeit prüfen: Abstände dürfen untereinander nicht zu stark schwanken
            let ds: Vec<f32> = g.windows(2).map(|w| w[1] - w[0]).collect();
            let mean = ds.iter().sum::<f32>() / 4.0;
            if ds.iter().all(|d| (d - mean).abs() <= mean * p.spacing_tol) {
                used_until = g[4];
                out.push(g);
            }
        }
    }
    out
}

/// Treffer benachbarter Streifen zu Ketten verbinden (Lücken bis 2 Streifen erlaubt).
fn link(mut hits: Vec<SliceHit>, il: f32) -> Vec<Vec<SliceHit>> {
    hits.sort_by(|a, b| a.slice.cmp(&b.slice).then(a.ys[0].total_cmp(&b.ys[0])));
    let mut chains: Vec<Vec<SliceHit>> = Vec::new();
    for h in hits {
        let mid = h.ys[2];
        let best = chains
            .iter_mut()
            .filter(|c| {
                let last = c.last().unwrap();
                h.slice > last.slice && h.slice - last.slice <= 3 && (last.ys[2] - mid).abs() < il * 0.7
            })
            .min_by(|a, b| {
                let da = (a.last().unwrap().ys[2] - mid).abs();
                let db = (b.last().unwrap().ys[2] - mid).abs();
                da.total_cmp(&db)
            });
        match best {
            Some(c) => c.push(h),
            None => chains.push(vec![h]),
        }
    }
    chains
}

fn build_staff(chain: &[SliceHit], mask: &[bool], width: u32, il: f32) -> Staff {
    let first = chain.first().unwrap();
    let last = chain.last().unwrap();

    // Linien-Ende suchen: entlang der Mittellinie gehen, solange die Maske Linie zeigt
    // der Linie folgen (leicht schräge/gebogene Linien in Scans): y wandert mit
    let walk = |start_x: f32, y: f32, dir: i32| -> f32 {
        let mut x = start_x as i64;
        let mut gap = 0i64;
        let mut end = start_x;
        let mut yc = y;
        let max_gap = (il * 1.5) as i64 + 1;
        let h = (mask.len() / width as usize) as i64;
        while x >= 0 && x < width as i64 {
            let yy = yc.round() as i64;
            let hit = [0i64, -1, 1, -2, 2].into_iter().find(|&dy| {
                let r = yy + dy;
                r >= 0 && r < h && mask[r as usize * width as usize + x as usize]
            });
            if let Some(dy) = hit {
                end = x as f32;
                gap = 0;
                // langsam nachführen
                yc += dy as f32 * 0.25;
            } else {
                gap += 1;
                if gap > max_gap {
                    break;
                }
            }
            x += dir as i64;
        }
        end
    };
    // Mehrheitsentscheid über die 5 Linien, damit eine kurze Unterbrechung nicht zählt
    let mut lefts: Vec<f32> = (0..5).map(|i| walk(first.x, first.ys[i], -1)).collect();
    let mut rights: Vec<f32> = (0..5).map(|i| walk(last.x, last.ys[i], 1)).collect();
    lefts.sort_by(f32::total_cmp);
    rights.sort_by(f32::total_cmp);
    let left = lefts[2];
    let right = rights[2];

    let mut lines: Vec<Vec<[f64; 2]>> = vec![Vec::new(); 5];
    for i in 0..5 {
        lines[i].push([left as f64, first.ys[i] as f64]);
        for h in chain {
            lines[i].push([h.x as f64, h.ys[i] as f64]);
        }
        lines[i].push([right as f64, last.ys[i] as f64]);
    }
    let top = chain.iter().map(|h| h.ys[0]).fold(f32::MAX, f32::min);
    let bottom = chain.iter().map(|h| h.ys[4]).fold(f32::MIN, f32::max);
    Staff {
        id: 0,
        system_id: 0,
        left: left as f64,
        right: right as f64,
        top: top as f64,
        bottom: bottom as f64,
        lines,
    }
}
