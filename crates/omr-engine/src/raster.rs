//! Rasterwerkzeuge: Notenlinien entfernen, Distanztransformation, Zusammenhangskomponenten.

use crate::preprocess::Binary;
use omr_core::omr::Staff;

/// Linienabstand einer Notenzeile (Mittel über die Breite; `bottom − top` wäre bei schiefen Zeilen zu groß).
pub fn interline(s: &Staff) -> f64 {
    let (a, b) = (s.left, s.right);
    let v: f64 = (0..9).map(|i| a + (b - a) * (i as f64 + 0.5) / 9.0).map(|x| line_y(s, 4, x) - line_y(s, 0, x)).sum();
    v / 36.0
}

/// y einer Notenlinie (0 = oberste, 4 = unterste) an Position x – entlang der Polylinie interpoliert.
pub fn line_y(staff: &Staff, line: usize, x: f64) -> f64 {
    let pts = &staff.lines[line.min(staff.lines.len().saturating_sub(1))];
    if pts.is_empty() {
        return staff.top + (staff.bottom - staff.top) * line as f64 / 4.0;
    }
    if x <= pts[0][0] {
        return pts[0][1];
    }
    for w in pts.windows(2) {
        if x >= w[0][0] && x <= w[1][0] {
            let t = if w[1][0] > w[0][0] { (x - w[0][0]) / (w[1][0] - w[0][0]) } else { 0.0 };
            return w[0][1] + t * (w[1][1] - w[0][1]);
        }
    }
    pts.last().unwrap()[1]
}

/// Entfernt Notenlinien (und optional weitere dünne waagrechte Linien): an jeder Spalte wird der
/// senkrechte Schwarz-Lauf durch die Linie gelöscht, wenn er nicht dicker als eine Linie ist –
/// Symbole, die die Linie kreuzen, bleiben dadurch erhalten.
pub fn remove_staff_lines(bin: &Binary, staves: &[Staff], line_thick: f32) -> Binary {
    let mut out = bin.clone();
    // knapp über Linienstärke: dickere Läufe gehören zu Symbolen (z. B. Rand hohler Köpfe + Linie)
    let max_run = (line_thick * 1.6 + 0.5).ceil() as i64;
    for st in staves {
        let x0 = st.left.max(0.0) as i64;
        let x1 = (st.right as i64).min(bin.width as i64 - 1);
        for l in 0..st.lines.len() {
            for x in x0..=x1 {
                let y = line_y(st, l, x as f64).round() as i64;
                erase_thin_run(&mut out, x, y, max_run);
            }
        }
    }
    remove_ledgers(&mut out, staves, max_run);
    out
}

/// Hilfslinien über/unter der Notenzeile entfernen: kurze, dünne waagrechte Linien im
/// Abstand ganzer Linienabstände. Notenköpfe darauf bleiben (dickerer senkrechter Lauf).
fn remove_ledgers(b: &mut Binary, staves: &[Staff], max_run: i64) {
    for st in staves {
        let il = interline(st);
        let x0 = st.left.max(0.0) as i64;
        let x1 = (st.right as i64).min(b.width as i64 - 1);
        for k in 1..=5 {
            for (base, dir) in [(0usize, -1.0), (4usize, 1.0)] {
                for x in x0..=x1 {
                    let y = (line_y(st, base, x as f64) + dir * k as f64 * il).round() as i64;
                    if y < 1 || y + 1 >= b.height as i64 {
                        continue;
                    }
                    // nur wenn hier eine waagrechte Linie (1,2–4 Linienabstände lang) verläuft
                    let hit = (-1..=1).any(|dy| {
                        let yy = (y + dy) as u32;
                        b.get(x as u32, yy) && {
                            let r = hrun(b, x as u32, yy) as f64;
                            r >= 1.2 * il && r <= 4.0 * il
                        }
                    });
                    if hit {
                        erase_thin_run(b, x, y, max_run);
                    }
                }
            }
        }
    }
}

/// Löscht den senkrechten Schwarz-Lauf an (x, y±1), falls er höchstens `max_run` lang ist.
pub fn erase_thin_run(b: &mut Binary, x: i64, y: i64, max_run: i64) {
    let (w, h) = (b.width as i64, b.height as i64);
    if x < 0 || x >= w {
        return;
    }
    // Startpunkt: schwarzes Pixel nahe y
    let Some(ys) = [y, y - 1, y + 1].into_iter().find(|&yy| yy >= 0 && yy < h && b.data[(yy * w + x) as usize])
    else {
        return;
    };
    let mut a = ys;
    while a > 0 && b.data[((a - 1) * w + x) as usize] {
        a -= 1;
    }
    let mut e = ys;
    while e + 1 < h && b.data[((e + 1) * w + x) as usize] {
        e += 1;
    }
    if e - a + 1 <= max_run {
        for yy in a..=e {
            b.data[(yy * w + x) as usize] = false;
        }
    }
}

/// Chamfer-Distanz (3-4) jedes schwarzen Pixels zum nächsten weißen – in Pixeln.
pub fn distance(b: &Binary) -> Vec<f32> {
    let (w, h) = (b.width as usize, b.height as usize);
    let inf = u32::MAX / 4;
    let mut d: Vec<u32> = b.data.iter().map(|&v| if v { inf } else { 0 }).collect();
    let at = |x: usize, y: usize| y * w + x;
    for y in 0..h {
        for x in 0..w {
            let i = at(x, y);
            if d[i] == 0 {
                continue;
            }
            let mut v = d[i];
            if x > 0 { v = v.min(d[i - 1] + 3); } else { v = v.min(3); }
            if y > 0 {
                v = v.min(d[i - w] + 3);
                if x > 0 { v = v.min(d[i - w - 1] + 4); }
                if x + 1 < w { v = v.min(d[i - w + 1] + 4); }
            } else {
                v = v.min(3);
            }
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = at(x, y);
            if d[i] == 0 {
                continue;
            }
            let mut v = d[i];
            if x + 1 < w { v = v.min(d[i + 1] + 3); } else { v = v.min(3); }
            if y + 1 < h {
                v = v.min(d[i + w] + 3);
                if x + 1 < w { v = v.min(d[i + w + 1] + 4); }
                if x > 0 { v = v.min(d[i + w - 1] + 4); }
            } else {
                v = v.min(3);
            }
            d[i] = v;
        }
    }
    d.into_iter().map(|v| v as f32 / 3.0).collect()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Comp {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub area: u32,
}

impl Comp {
    pub fn w(&self) -> u32 {
        self.x1 - self.x0 + 1
    }
    pub fn h(&self) -> u32 {
        self.y1 - self.y0 + 1
    }
    pub fn cx(&self) -> f64 {
        (self.x0 + self.x1) as f64 / 2.0
    }
    pub fn cy(&self) -> f64 {
        (self.y0 + self.y1) as f64 / 2.0
    }
    pub fn fill(&self) -> f64 {
        self.area as f64 / (self.w() * self.h()) as f64
    }
}

/// Zusammenhangskomponenten (Schwarz mit 8er-, Weiß mit 4er-Nachbarschaft).
/// Liefert Label je Pixel (0 = andere Farbe) und Statistiken (Index = Label - 1).
pub fn components(b: &Binary, black: bool) -> (Vec<u32>, Vec<Comp>) {
    let (w, h) = (b.width as usize, b.height as usize);
    let mut parent: Vec<u32> = vec![0];
    fn find(p: &mut [u32], mut x: u32) -> u32 {
        while p[x as usize] != x {
            p[x as usize] = p[p[x as usize] as usize];
            x = p[x as usize];
        }
        x
    }
    let mut lab = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if b.data[i] != black {
                continue;
            }
            let mut nb = [0u32; 4];
            let mut n = 0;
            if x > 0 && lab[i - 1] != 0 { nb[n] = lab[i - 1]; n += 1; }
            if y > 0 && lab[i - w] != 0 { nb[n] = lab[i - w]; n += 1; }
            if black && y > 0 {
                if x > 0 && lab[i - w - 1] != 0 { nb[n] = lab[i - w - 1]; n += 1; }
                if x + 1 < w && lab[i - w + 1] != 0 { nb[n] = lab[i - w + 1]; n += 1; }
            }
            if n == 0 {
                let l = parent.len() as u32;
                parent.push(l);
                lab[i] = l;
            } else {
                let mut r = find(&mut parent, nb[0]);
                for &o in &nb[1..n] {
                    let ro = find(&mut parent, o);
                    if ro != r {
                        let (a, bb) = (r.min(ro), r.max(ro));
                        parent[bb as usize] = a;
                        r = a;
                    }
                }
                lab[i] = r;
            }
        }
    }
    // Labels kompaktieren + Statistik
    let mut remap = vec![0u32; parent.len()];
    let mut comps: Vec<Comp> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if lab[i] == 0 {
                continue;
            }
            let r = find(&mut parent, lab[i]) as usize;
            if remap[r] == 0 {
                comps.push(Comp { x0: x as u32, y0: y as u32, x1: x as u32, y1: y as u32, area: 0 });
                remap[r] = comps.len() as u32;
            }
            let id = remap[r];
            lab[i] = id;
            let c = &mut comps[id as usize - 1];
            c.x0 = c.x0.min(x as u32);
            c.x1 = c.x1.max(x as u32);
            c.y0 = c.y0.min(y as u32);
            c.y1 = c.y1.max(y as u32);
            c.area += 1;
        }
    }
    (lab, comps)
}

/// Anteil schwarzer Pixel in einem Rechteck (geclippt).
pub fn fill_ratio(b: &Binary, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    let xa = x0.max(0.0) as u32;
    let ya = y0.max(0.0) as u32;
    let xb = (x1.min(b.width as f64 - 1.0)).max(0.0) as u32;
    let yb = (y1.min(b.height as f64 - 1.0)).max(0.0) as u32;
    if xb < xa || yb < ya {
        return 0.0;
    }
    let mut n = 0u32;
    for y in ya..=yb {
        for x in xa..=xb {
            if b.get(x, y) {
                n += 1;
            }
        }
    }
    n as f64 / ((xb - xa + 1) * (yb - ya + 1)) as f64
}

/// Länge des waagrechten Schwarz-Laufs durch (x, y).
pub fn hrun(b: &Binary, x: u32, y: u32) -> u32 {
    if !b.get(x, y) {
        return 0;
    }
    let mut a = x;
    while a > 0 && b.get(a - 1, y) {
        a -= 1;
    }
    let mut e = x;
    while e + 1 < b.width && b.get(e + 1, y) {
        e += 1;
    }
    e - a + 1
}

/// Länge des senkrechten Schwarz-Laufs durch (x, y).
pub fn vrun(b: &Binary, x: u32, y: u32) -> u32 {
    if !b.get(x, y) {
        return 0;
    }
    let mut a = y;
    while a > 0 && b.get(x, a - 1) {
        a -= 1;
    }
    let mut e = y;
    while e + 1 < b.height && b.get(x, e + 1) {
        e += 1;
    }
    e - a + 1
}
