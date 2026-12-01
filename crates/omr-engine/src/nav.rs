//! Wiederholungen und Sprünge: Wiederholungstaktstriche (mit Punkten), Volten (1./2. Klammer),
//! Segno und Coda. Die Texte dazu (D.C., D.S., Fine, To Coda) kommen aus der Texterkennung
//! ([`nav_kind`]).

use crate::preprocess::Binary;
use crate::raster::{components, line_y, vrun, Comp};
use crate::symbols::{BarGroup, Barline};
use omr_core::omr::{Staff, Symbol};

/// Volta-Klammer über einem oder mehreren Takten.
#[derive(Debug, Clone)]
pub struct Volta {
    pub x0: f64,
    pub x1: f64,
    pub y: f64,
    /// Notenzeile darunter
    pub staff: usize,
    pub number: Option<u8>,
    /// rechts mit senkrechtem Haken (geschlossen)
    pub closed: bool,
}

/// Segno oder Coda über einer Notenzeile.
#[derive(Debug, Clone)]
pub struct Sign {
    /// `segno` oder `coda`
    pub kind: &'static str,
    pub x: f64,
    pub staff: usize,
    /// Umriss x0, y0, x1, y1
    pub bbox: (f64, f64, f64, f64),
}

#[derive(Debug, Clone, Default)]
pub struct NavSigns {
    pub voltas: Vec<Volta>,
    pub signs: Vec<Sign>,
}

fn sym(kind: &str, shape: &str, cat: &'static str, x: f64, y: f64, w: f64, h: f64, conf: f64, staff: usize) -> Symbol {
    Symbol {
        kind: kind.into(),
        shape: shape.into(),
        category: cat,
        grade: Some(conf),
        staff: Some(staff as i64 + 1),
        x,
        y,
        w,
        h,
        ..Default::default()
    }
}

/// Art eines Sprungtexts: `dc`, `ds`, `fine`, `tocoda`, `coda` (Text „Coda“) oder `ending` (nur „1.“/„2.“).
pub fn nav_kind(text: &str) -> Option<&'static str> {
    let t: String = text.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if t.contains("d.c.") || t.starts_with("dc") && t.len() <= 12 || t.contains("dacapo") {
        return Some("dc");
    }
    if t.contains("d.s.") || t.starts_with("ds") && t.len() <= 12 || t.contains("dalsegno") {
        return Some("ds");
    }
    if t.contains("tocoda") || t == "alcoda" {
        return Some("tocoda");
    }
    if t == "fine" || t == "fine." {
        return Some("fine");
    }
    if t == "coda" {
        return Some("coda");
    }
    let digits = t.trim_end_matches(['.', ',']);
    if !digits.is_empty() && digits.len() <= 3 && digits.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '.') {
        return Some("ending");
    }
    None
}

/// Nebeneinander liegende Taktstriche zusammenfassen und Wiederholungspunkte suchen.
pub fn bar_groups(clean: &Binary, comps: &[Comp], staves: &[Staff], bars: &[Barline], il: f64, overlay: &mut Vec<Symbol>) -> Vec<BarGroup> {
    let mut sorted: Vec<&Barline> = bars.iter().collect();
    sorted.sort_by(|a, b| (a.first, a.last).cmp(&(b.first, b.last)).then(a.x.total_cmp(&b.x)));
    let mut groups: Vec<Vec<&Barline>> = Vec::new();
    for b in sorted {
        match groups.last_mut() {
            Some(g) if g[0].first == b.first && g[0].last == b.last && b.x - g[g.len() - 1].x < 1.6 * il => g.push(b),
            _ => groups.push(vec![b]),
        }
    }
    let _ = clean;
    let mut out = Vec::new();
    for g in groups {
        let (first, last) = (g[0].first, g[0].last);
        let x0 = g[0].x;
        let x1 = g[g.len() - 1].x;
        let style = match (g.len(), g[0].thick, g[g.len() - 1].thick) {
            (1, false, _) => "regular",
            (1, true, _) => "heavy",
            (_, false, true) => "light-heavy",
            (_, true, false) => "heavy-light",
            (_, true, true) => "heavy-heavy",
            _ => "light-light",
        };
        // Punkte in den beiden mittleren Zwischenräumen, links bzw. rechts neben der Gruppe
        let has_dots = |left: bool| {
            let mut ok = 0;
            for k in first..=last {
                let s = &staves[k];
                let xe = if left { x0 } else { x1 };
                let ya = (line_y(s, 1, xe) + line_y(s, 2, xe)) / 2.0;
                let yb = (line_y(s, 2, xe) + line_y(s, 3, xe)) / 2.0;
                let found = |y: f64| {
                    comps.iter().any(|c| {
                        let (w, h) = (c.w() as f64, c.h() as f64);
                        let dx = if left { xe - c.cx() } else { c.cx() - xe };
                        w >= 0.25 * il && w <= 0.8 * il && h >= 0.25 * il && h <= 0.8 * il && c.fill() > 0.5
                            && (c.cy() - y).abs() < 0.35 * il && dx > 0.3 * il && dx < 1.8 * il
                    })
                };
                if found(ya) && found(yb) {
                    ok += 1;
                }
            }
            ok > 0 && ok * 2 >= last - first + 1
        };
        let dots_left = has_dots(true);
        let dots_right = has_dots(false);
        if dots_left || dots_right {
            let shape = match (dots_left, dots_right) {
                (true, true) => "REPEAT_BOTH",
                (true, false) => "REPEAT_RIGHT",
                _ => "REPEAT_LEFT",
            };
            let y0 = staves[first].top;
            overlay.push(sym("repeat", shape, "barlines", x0 - 1.8 * il, y0, x1 - x0 + 3.6 * il, staves[last].bottom - y0, 0.75, first));
        }
        out.push(BarGroup { x: (x0 + x1) / 2.0, x0, x1, first, last, style, dots_left, dots_right });
    }
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

/// Zahl der eingeschlossenen Weißflächen in einem Ausschnitt (Coda: Kreis mit Kreuz = 4).
fn holes(raw: &Binary, c: &Comp) -> usize {
    let (w, h) = (c.w() + 2, c.h() + 2);
    let mut data = vec![false; (w * h) as usize];
    for y in 0..c.h() {
        for x in 0..c.w() {
            data[((y + 1) * w + x + 1) as usize] = raw.get(c.x0 + x, c.y0 + y);
        }
    }
    let crop = Binary { width: w, height: h, data };
    let (_, white) = components(&crop, false);
    // Rand-Weißfläche ausnehmen, Krümel ignorieren
    white.iter().filter(|o| o.x0 > 0 && o.y0 > 0 && o.x1 + 1 < w && o.y1 + 1 < h && o.area >= 6).count()
}

/// Volten, Segno und Coda über den Notenzeilen (im Originalbild, damit die Textmaske nichts zerschneidet).
pub fn find_signs(raw: &Binary, staves: &[Staff], il: f64, overlay: &mut Vec<Symbol>) -> NavSigns {
    let mut out = NavSigns::default();
    if staves.is_empty() {
        return out;
    }
    let (_, comps) = components(raw, true);
    // Notenzeile direkt unter einem Objekt (Objekt ganz oberhalb, höchstens 8 LA darüber)
    let staff_below = |c: &Comp| -> Option<usize> {
        let (x, y0, y1) = (c.cx(), c.y0 as f64, c.y1 as f64);
        let k = staves.iter().position(|s| s.top > y1 + 0.3 * il && x > s.left - il && x < s.right + il)?;
        let s = &staves[k];
        let prev_ok = k == 0 || staves[k - 1].bottom < y0 - 0.3 * il;
        (y0 > s.top - 8.0 * il && prev_ok).then_some(k)
    };
    for c in &comps {
        let (cw, ch) = (c.w() as f64, c.h() as f64);
        let Some(k) = staff_below(c) else { continue };

        // ---- Volta: dünne waagrechte Linie oben, Haken links nach unten
        if cw >= 3.0 * il && ch >= 0.6 * il && ch <= 3.5 * il && c.fill() < 0.3 {
            let line = (c.y0..=c.y0 + (0.5 * il) as u32).find(|&y| (c.x0..=c.x1).filter(|&x| raw.get(x, y)).count() as f64 >= 0.85 * cw);
            if let Some(ly) = line {
                let hook = |xa: u32, xb: u32| (xa..=xb).map(|x| vrun(raw, x, ly + 1)).max().unwrap_or(0) as f64 >= 0.8 * il;
                let thin = vrun(raw, (c.x0 + c.x1) / 2, ly) as f64 <= 0.4 * il;
                let left = hook(c.x0, c.x0 + (0.3 * il) as u32);
                if thin && left {
                    let closed = hook(c.x1.saturating_sub((0.3 * il) as u32), c.x1);
                    // Zahl darunter: „1“ hat einen langen senkrechten Strich in der Mitte
                    let number = comps
                        .iter()
                        .filter(|d| {
                            let (dw, dh) = (d.w() as f64, d.h() as f64);
                            d.x0 as f64 > c.x0 as f64 + 0.15 * il && (d.x1 as f64) < c.x0 as f64 + 3.5 * il
                                && d.y0 as f64 > ly as f64 + 0.15 * il && (d.y1 as f64) < ly as f64 + 2.8 * il
                                && dh >= 0.6 * il && dh <= 2.4 * il && dw <= 1.6 * il
                        })
                        .min_by(|a, b| a.x0.cmp(&b.x0))
                        .map(|d| {
                            let run = vrun(raw, d.cx() as u32, d.cy() as u32) as f64;
                            if run >= 0.6 * d.h() as f64 { 1 } else { 2 }
                        });
                    overlay.push(sym("ending", &format!("ENDING_{}", number.unwrap_or(0)), "barlines", c.x0 as f64, c.y0 as f64, cw, ch, 0.7, k));
                    out.voltas.push(Volta { x0: c.x0 as f64, x1: c.x1 as f64, y: ly as f64, staff: k, number, closed });
                    continue;
                }
            }
        }

        // ---- Coda: Kreis mit Kreuz (mehrere Löcher), etwa so breit wie hoch
        if ch >= 1.4 * il && ch <= 4.0 * il && cw >= 1.0 * il && cw <= 3.5 * il && cw / ch > 0.6 && cw / ch < 1.6 {
            if holes(raw, c) >= 3 {
                overlay.push(sym("coda", "CODA", "barlines", c.x0 as f64, c.y0 as f64, cw, ch, 0.7, k));
                out.signs.push(Sign { kind: "coda", x: c.cx(), staff: k, bbox: (c.x0 as f64, c.y0 as f64, c.x1 as f64, c.y1 as f64) });
                continue;
            }
        }

        // ---- Segno: S mit Schrägstrich, links und rechts je ein Punkt
        if ch >= 1.6 * il && ch <= 4.0 * il && cw >= 0.8 * il && cw <= 3.0 * il && cw / ch < 1.4 {
            let dot = |left: bool| {
                comps.iter().any(|d| {
                    let (dw, dh) = (d.w() as f64, d.h() as f64);
                    let dx = if left { c.x0 as f64 - d.cx() } else { d.cx() - c.x1 as f64 };
                    dw >= 0.2 * il && dw <= 0.8 * il && dh >= 0.2 * il && dh <= 0.8 * il && d.fill() > 0.5
                        && dx > -0.4 * il && dx < 1.0 * il && d.cy() > c.y0 as f64 && d.cy() < c.y1 as f64
                })
            };
            if dot(true) && dot(false) {
                overlay.push(sym("segno", "SEGNO", "barlines", c.x0 as f64, c.y0 as f64, cw, ch, 0.65, k));
                out.signs.push(Sign { kind: "segno", x: c.cx(), staff: k, bbox: (c.x0 as f64 - il, c.y0 as f64, c.x1 as f64 + il, c.y1 as f64) });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::nav_kind;

    #[test]
    fn texts() {
        assert_eq!(nav_kind("D.C. al Fine"), Some("dc"));
        assert_eq!(nav_kind("D. S. al Coda"), Some("ds"));
        assert_eq!(nav_kind("Fine"), Some("fine"));
        assert_eq!(nav_kind("To Coda"), Some("tocoda"));
        assert_eq!(nav_kind("1."), Some("ending"));
        assert_eq!(nav_kind("Allegretto"), None);
        assert_eq!(nav_kind("Grü"), None);
    }
}
