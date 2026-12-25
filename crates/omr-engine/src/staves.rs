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
    /// Unterbrochene oder leicht gebogene Linien (alte Drucke, Fotos).
    pub const BROKEN: Params =
        Params { min_run: 1.2, row_fill: 0.35, spacing_tol: 0.22, min_slices: 3, allow_four: false };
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

    let chains = join(link(hits, il), il, p.min_slices);
    let mut staves: Vec<Staff> = chains
        .into_iter()
        .filter(|c| c.len() >= p.min_slices)
        .map(|c| build_staff(&c, &mask, bin.width, il))
        .collect();
    for s in staves.iter_mut() {
        // auch um mehr als zwei Linien daneben (Zeile über Bögen und Hilfslinien gefunden)
        for _ in 0..3 {
            if !fix_shift(s, bin, il as f64) {
                break;
            }
        }
    }
    extend_to_margin(&mut staves, bin, il as f64);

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

/// Ausgleichsgerade der Mittellinie: (Steigung, Höhe bei x = 0). Kurze Stücke gelten als waagrecht.
fn fit(c: &[SliceHit]) -> (f32, f32) {
    let n = c.len() as f32;
    let (mx, my) = (c.iter().map(|h| h.x).sum::<f32>() / n, c.iter().map(|h| h.ys[2]).sum::<f32>() / n);
    let sxx: f32 = c.iter().map(|h| (h.x - mx).powi(2)).sum();
    let sxy: f32 = c.iter().map(|h| (h.x - mx) * (h.ys[2] - my)).sum();
    let k = if c.len() >= 5 && sxx > 0.0 { sxy / sxx } else { 0.0 };
    (k, my - k * mx)
}

/// Bruchstücke derselben Notenzeile (blasse, unterbrochene Linien) auch über größere Lücken
/// verbinden, wenn das eine in der Verlängerung des anderen liegt.
fn join(mut chains: Vec<Vec<SliceHit>>, il: f32, min: usize) -> Vec<Vec<SliceHit>> {
    chains.sort_by_key(|c| (c[0].slice, c.len()));
    let mut out: Vec<Vec<SliceHit>> = Vec::new();
    for c in chains {
        let (k, b) = fit(&c);
        let best = out
            .iter_mut()
            .filter_map(|o| {
                let (last, first) = (o.last().unwrap(), &c[0]);
                if first.slice <= last.slice || o.len() + c.len() < min {
                    return None;
                }
                let mx = (last.x + first.x) / 2.0;
                let (ko, bo) = fit(o);
                let d = (ko * mx + bo - k * mx - b).abs().min((last.ys[2] - first.ys[2]).abs());
                (d < il * 0.8).then_some((d, o))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((_, o)) => o.extend(c),
            None => out.push(c),
        }
    }
    out
}

/// Sitzt die Zeile um eine oder zwei Linien daneben (ein langer Bogen oder eine Klammer genau im
/// Linienabstand zählte als Linie)? Dann die fünf Linien nehmen, die über die ganze Breite da sind.
pub fn fix_shift(s: &mut Staff, bin: &Binary, il: f64) -> bool {
    let at = |l: &[[f64; 2]], x: f64| -> f64 {
        let i = l.iter().position(|q| q[0] > x).unwrap_or(l.len() - 1).max(1);
        let (a, b) = (l[i - 1], l[i]);
        if b[0] - a[0] < 1.0 { a[1] } else { a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]) }
    };
    // Tinte je Linie −2 … 6 (0 … 4 = bisherige Linien)
    let mut sup = [0.0f64; 9];
    let (mut n, mut x) = (0.0, s.left + il);
    while x < s.right - il {
        let (t, b) = (at(&s.lines[0], x), at(&s.lines[4], x));
        let d = (b - t) / 4.0;
        for (i, v) in sup.iter_mut().enumerate() {
            let y = (t + (i as f64 - 2.0) * d).round() as i64;
            let ink = |yy: i64| yy >= 0 && (yy as u32) < bin.height && bin.get(x as u32, yy as u32);
            // dünner Strich: Tinte auf der Linie, darüber und darunter hell
            let r = (0.18 * il).ceil() as i64;
            let on = (-r..=r).any(|k| ink(y + k));
            let thin = !(ink(y - (0.45 * il) as i64) && ink(y + (0.45 * il) as i64));
            *v += (on && thin) as u8 as f64;
        }
        n += 1.0;
        x += 2.0;
    }
    if n < 20.0 {
        return false;
    }
    let sum = |o: usize| sup[o..o + 5].iter().sum::<f64>() / n;
    let best = (0..5).max_by(|&a, &b| sum(a).total_cmp(&sum(b))).unwrap_or(2);
    if std::env::var("OMR_TRACK").is_ok() {
        eprintln!("Lage {:.0}: {:?} beste {best}", s.top, sup.iter().map(|v| (v / n * 100.0).round() as i32).collect::<Vec<_>>());
    }
    if best == 2 || sum(best) < sum(2) + 0.2 {
        return false;
    }
    let o = best as f64 - 2.0;
    let (top, bot) = (s.lines[0].clone(), s.lines[4].clone());
    for l in s.lines.iter_mut() {
        for (j, q) in l.iter_mut().enumerate() {
            q[1] += o * (bot[j][1] - top[j][1]) / 4.0;
        }
    }
    s.top = s.lines[0].iter().map(|q| q[1]).fold(f64::MAX, f64::min);
    s.bottom = s.lines[4].iter().map(|q| q[1]).fold(f64::MIN, f64::max);
    true
}

/// Zeilen, die kürzer sind als die anderen, bis zum gemeinsamen Rand verlängern, wenn dort in ihrer
/// Verlängerung noch Linienreste liegen.
pub fn extend_to_margin(staves: &mut [Staff], bin: &Binary, il: f64) {
    let widest = staves.iter().map(|s| s.right - s.left).fold(0.0, f64::max);
    let median = |mut v: Vec<f64>| -> f64 {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let wide: Vec<&Staff> = staves.iter().filter(|s| s.right - s.left > 0.8 * widest).collect();
    if wide.len() < 3 {
        // Ausschnitt mit einem System: die Zeile dicht daneben zeigt, wo der Rand ist
        extend_to_neighbour(staves, il);
        return;
    }
    let (ml, mr) = (median(wide.iter().map(|s| s.left).collect()), median(wide.iter().map(|s| s.right).collect()));
    for s in staves.iter_mut() {
        for right in [false, true] {
            let (edge, goal) = if right { (s.right, mr) } else { (s.left, ml) };
            if (goal - edge) * if right { 1.0 } else { -1.0 } < 2.0 * il {
                continue;
            }
            // Steigung über die ganze Zeile fortsetzen
            let l = &s.lines[2];
            let (a, z) = (l[0], l[l.len() - 1]);
            let k = if z[0] - a[0] > 20.0 * il { (z[1] - a[1]) / (z[0] - a[0]) } else { 0.0 };
            let (x0, x1) = (edge.min(goal), edge.max(goal));
            let (mut hit, mut n) = (0, 0);
            for line in &s.lines {
                let e = if right { line[line.len() - 1] } else { line[0] };
                let mut x = x0;
                while x < x1 {
                    let y = e[1] + k * (x - edge);
                    n += 1;
                    hit += (-2..=2).any(|d| {
                        let yy = y.round() as i64 + d;
                        yy >= 0 && (yy as u32) < bin.height && bin.get((x as u32).min(bin.width - 1), yy as u32)
                    }) as usize;
                    x += 3.0;
                }
            }
            if n == 0 || (hit as f64) < 0.45 * n as f64 {
                continue;
            }
            for line in s.lines.iter_mut() {
                let e = if right { line[line.len() - 1] } else { line[0] };
                let q = [goal, e[1] + k * (goal - edge)];
                if right { line.push(q) } else { line.insert(0, q) }
            }
            if right { s.right = goal } else { s.left = goal }
            s.top = s.lines[0].iter().map(|q| q[1]).fold(f64::MAX, f64::min);
            s.bottom = s.lines[4].iter().map(|q| q[1]).fold(f64::MIN, f64::max);
        }
    }
}

/// Alle fünf Linien zusammen über die ganze Breite nachführen (schiefe, gebogene Zeilen; verlängerte Enden):
/// Je Fenster die Höhe, bei der am meisten Linie liegt, mit kleinen Schritten von Fenster zu Fenster.
pub fn track(s: &mut Staff, ridge: &Binary, il: f64) {
    const R: usize = 18;
    let step = 0.07 * il;
    let win = 1.5 * il;
    let n = ((s.right - s.left) / win) as usize;
    if n < 4 {
        return;
    }
    let y_at = |line: usize, x: f64| crate::raster::line_y(s, line, x);
    let on = |x: f64, y: f64| {
        (-1..=1).any(|d| {
            let yy = y.round() as i64 + d;
            x >= 0.0 && (x as u32) < ridge.width && yy >= 0 && (yy as u32) < ridge.height && ridge.get(x as u32, yy as u32)
        })
    };
    let k = 2 * R + 1;
    let mut cost = vec![0f64; k];
    for (i, c) in cost.iter_mut().enumerate() {
        *c = 0.004 * (i as f64 - R as f64).abs();
    }
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(n);
    for w in 0..n {
        let x0 = s.left + w as f64 * win;
        let score: Vec<f64> = (0..k)
            .map(|i| {
                let o = (i as f64 - R as f64) * step;
                let (mut h, mut m) = (0, 0);
                let mut x = x0;
                while x < x0 + win {
                    for l in 0..5 {
                        m += 1;
                        h += on(x, y_at(l, x) + o) as i32;
                    }
                    x += 2.0;
                }
                h as f64 / m.max(1) as f64
            })
            .collect();
        let mut next = vec![f64::MAX; k];
        let mut from = vec![0usize; k];
        for i in 0..k {
            for j in i.saturating_sub(3)..=(i + 3).min(k - 1) {
                let c = cost[j] + 0.03 * (i as f64 - j as f64).abs();
                if c < next[i] {
                    next[i] = c;
                    from[i] = j;
                }
            }
            next[i] -= score[i];
        }
        cost = next;
        back.push(from);
    }
    let mut i = (0..k).min_by(|&a, &b| cost[a].total_cmp(&cost[b])).unwrap();
    let mut off = vec![0f64; n];
    for w in (0..n).rev() {
        off[w] = (i as f64 - R as f64) * step;
        i = back[w][i];
    }
    if std::env::var("OMR_TRACK").is_ok() {
        eprintln!("Zeile {:.0}: nachgeführt {:.1} … {:.1} … {:.1} (größte {:.1})", s.top, off[0], off[n / 2], off[n - 1], off.iter().fold(0.0f64, |a, b| a.max(b.abs())));
    }
    if off.iter().all(|o| o.abs() < 1.5 * step) {
        return;
    }
    let smooth: Vec<f64> = (0..n).map(|w| { let (a, b) = (w.saturating_sub(1), (w + 1).min(n - 1)); off[a..=b].iter().sum::<f64>() / (b - a + 1) as f64 }).collect();
    let xs: Vec<(f64, f64)> = std::iter::once((s.left, smooth[0])).chain(smooth.iter().enumerate().map(|(w, o)| (s.left + (w as f64 + 0.5) * win, *o))).chain(std::iter::once((s.right, smooth[n - 1]))).collect();
    let lines: Vec<Vec<[f64; 2]>> = (0..s.lines.len()).map(|l| xs.iter().map(|&(x, o)| [x, y_at(l, x) + o]).collect()).collect();
    s.lines = lines;
    s.top = s.lines[0].iter().map(|q| q[1]).fold(f64::MAX, f64::min);
    s.bottom = s.lines[4].iter().map(|q| q[1]).fold(f64::MIN, f64::max);
}

/// Zwei Zeilen dicht untereinander beginnen und enden gemeinsam: die kürzere verlängern.
fn extend_to_neighbour(staves: &mut [Staff], il: f64) {
    for k in 1..staves.len() {
        if staves[k].top - staves[k - 1].bottom > 9.0 * il {
            continue;
        }
        for (a, b) in [(k - 1, k), (k, k - 1)] {
            let (l, r) = (staves[b].left, staves[b].right);
            let s = &mut staves[a];
            for (right, edge, goal) in [(false, s.left, l), (true, s.right, r)] {
                let far = if right { goal - edge } else { edge - goal };
                if far < 1.0 * il || far > 12.0 * il {
                    continue;
                }
                let m = &s.lines[2];
                let (p, q) = (m[0], m[m.len() - 1]);
                let g = if q[0] - p[0] > 20.0 * il { (q[1] - p[1]) / (q[0] - p[0]) } else { 0.0 };
                for line in s.lines.iter_mut() {
                    let e = if right { line[line.len() - 1] } else { line[0] };
                    let n = [goal, e[1] + g * (goal - edge)];
                    if right { line.push(n) } else { line.insert(0, n) }
                }
                if right { s.right = goal } else { s.left = goal }
            }
            s.top = s.lines[0].iter().map(|q| q[1]).fold(f64::MAX, f64::min);
            s.bottom = s.lines[4].iter().map(|q| q[1]).fold(f64::MIN, f64::max);
        }
    }
}

/// Linien über das gefundene Ende hinaus verfolgen, solange dort mindestens drei der fünf weitergehen
/// (auch blass; über Schlüssel und Vorzeichen hinweg). `ridge`: was etwas dunkler ist als darüber und darunter.
pub fn extend_faint(s: &mut Staff, ridge: &Binary, il: f64) {
    for right in [false, true] {
        let dir = if right { 1.0 } else { -1.0 };
        let ends: Vec<[f64; 2]> = s.lines.iter().map(|l| if right { l[l.len() - 1] } else { l[0] }).collect();
        let l = &s.lines[2];
        let (a, z) = (l[0], l[l.len() - 1]);
        let mut k = if z[0] - a[0] > 20.0 * il { (z[1] - a[1]) / (z[0] - a[0]) } else { 0.0 };
        // Steigung am Rand, falls der Bogen dort anders verläuft
        if l.len() > 6 {
            let (p, q) = if right { (l[l.len() - 6], z) } else { (a, l[5]) };
            if q[0] - p[0] > 10.0 * il {
                k = (q[1] - p[1]) / (q[0] - p[0]);
            }
        }
        let edge = ends[2][0];
        let on = |x: f64, y: f64| (-2..=2).any(|d| {
            let yy = y.round() as i64 + d;
            x >= 0.0 && (x as u32) < ridge.width && yy >= 0 && (yy as u32) < ridge.height && ridge.get(x as u32, yy as u32)
        });
        let (mut far, mut miss, mut i, mut drift) = (0.0, 0, 0, 0.0);
        let mut path: Vec<(f64, f64)> = Vec::new();
        while miss < 5 && i < 200 {
            // Fenster von einem Linienabstand; die Höhe darf langsam mitgehen
            let share = |o: f64| -> Vec<f64> {
                ends.iter()
                    .map(|e| {
                        let n = il as usize;
                        (0..n).filter(|t| {
                            let dx = dir * (i as f64 * il + *t as f64 + 1.0);
                            on(edge + dx, e[1] + k * dx + drift + o)
                        }).count() as f64 / n.max(1) as f64
                    })
                    .collect()
            };
            let good = |v: &[f64]| v.iter().filter(|c| **c >= 0.6).count();
            let mut best = (share(0.0), 0.0);
            // Höhe nachführen: genau auf die Mitte der Striche (±2 Pixel erlaubt, also beide Ränder prüfen)
            let side = |o: f64| share(o).iter().sum::<f64>();
            let (up, down) = (side(-0.1 * il - 1.0), side(0.1 * il + 1.0));
            if (up - down).abs() > 0.5 {
                let o = if up > down { -0.05 * il } else { 0.05 * il };
                best = (share(o), o);
            }
            i += 1;
            if good(&best.0) >= 3 {
                far = i as f64 * il;
                drift += best.1;
                miss = 0;
                path.push((far, drift));
            } else {
                miss += 1;
            }
        }
        if far < 1.5 * il {
            continue;
        }
        if std::env::var("OMR_EXT").is_ok() {
            eprintln!("Zeile oben {:.0}: Rand {edge:.0} → {:.0}, Verschiebung {drift:.1}", s.top, edge + dir * far);
        }
        let x = (edge + dir * far).clamp(0.0, ridge.width as f64 - 1.0);
        for (line, e) in s.lines.iter_mut().zip(&ends) {
            for &(f, d) in path.iter().filter(|p| p.0 < far).step_by(4).chain([(far, drift)].iter()) {
                let px = if f == far { x } else { edge + dir * f };
                let q = [px, e[1] + k * (px - edge) + d];
                if right { line.push(q) } else { line.insert(0, q) }
            }
        }
        if right { s.right = x } else { s.left = x }
        s.top = s.lines[0].iter().map(|q| q[1]).fold(f64::MAX, f64::min);
        s.bottom = s.lines[4].iter().map(|q| q[1]).fold(f64::MIN, f64::max);
    }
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
