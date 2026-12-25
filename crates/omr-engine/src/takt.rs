//! Taktlöser: sucht für einen ganzen Takt die Lesart, die am wenigsten von den erkannten Notenwerten
//! abweicht und in der alles zusammenpasst – Noten, die untereinander stehen, beginnen gleichzeitig,
//! jede Stimme läuft lückenlos bis zum Taktende. Strahlsuche von links nach rechts über die Spalten.

/// Zeit in Ticks: 96 je Viertel (Zweiunddreißigstel 12, Triolensechzehntel 16)
pub const Q: i32 = 96;
/// Raster der geraden Teilung: nur Triolennoten dürfen daneben beginnen
const GRID: i32 = 12;

#[derive(Debug, Clone)]
pub struct In {
    pub staff: usize,
    pub x: f64,
    /// gelesener Notenwert in Ticks
    pub dur: i32,
    /// zweite Stimme (1/2, wie erkannt)
    pub voice: u8,
    /// andere Lesarten: Notenwert, Kosten
    pub alt: Vec<(i32, f32)>,
    /// Triolenziffer in der Nähe
    pub tri_hint: bool,
    pub rest: bool,
    pub fixed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Out {
    pub on: i32,
    /// klingende Dauer
    pub dur: i32,
    pub voice: u8,
    pub tri: bool,
    /// Pause, die es nicht gibt (weglassen)
    pub drop: bool,
}

#[derive(Clone)]
struct State {
    ends: Vec<[i32; 2]>,
    cost: f32,
    /// letzter Eintrag im Verlauf
    back: usize,
}

struct Step {
    prev: usize,
    ev: usize,
    out: Out,
}

const BEAM: usize = 240;

/// Beste Lesart für die Taktlänge `len` → (Kosten, je Ereignis Einsatz/Dauer/Stimme).
pub fn solve(evs: &[In], staves: usize, len: i32, tol: f64) -> Option<(f32, Vec<Out>)> {
    if evs.is_empty() || evs.len() > 160 {
        return None;
    }
    let mut order: Vec<usize> = (0..evs.len()).collect();
    order.sort_by(|&a, &b| evs[a].x.total_cmp(&evs[b].x));
    // Spalten: was dicht untereinander steht (Bezug: Mitte der bisherigen Spalte)
    let mut cols: Vec<Vec<usize>> = Vec::new();
    let mut cx = f64::MIN;
    for i in order {
        let x = evs[i].x;
        let same_staff = cols.last().is_some_and(|c| c.iter().filter(|&&j| evs[j].staff == evs[i].staff).count() >= 2);
        if x - cx > tol || same_staff {
            cols.push(vec![i]);
            cx = x;
        } else {
            let c = cols.last_mut().unwrap();
            c.push(i);
            cx = c.iter().map(|&j| evs[j].x).sum::<f64>() / c.len() as f64;
        }
    }
    // Triole ohne Ziffer und ohne schiefen Einsatz: möglich, aber teuer
    let bare = 0.8;
    // Kosten: Pause weglassen, Ganze in die zweite Stimme, Triole gleich nach einer Triole
    let (kr, kw, ka) = (0.6, 0.6, 0.15);
    let alone: Vec<usize> = (0..staves).map(|k| evs.iter().filter(|e| e.staff == k).count()).collect();
    let mut hist: Vec<Step> = vec![Step { prev: 0, ev: usize::MAX, out: Out { on: 0, dur: 0, voice: 1, tri: false, drop: false } }];
    let mut beam: Vec<(i32, State)> = vec![(-1, State { ends: vec![[0, 0]; staves], cost: 0.0, back: 0 })];
    for (ci, col) in cols.iter().enumerate() {
        // Zeitpunkt der Spalte: das Ende irgendeiner laufenden Note
        let mut cur: Vec<(i32, State)> = Vec::new();
        for (t0, s) in &beam {
            let mut ts: Vec<i32> = if ci == 0 { vec![0] } else { s.ends.iter().flatten().copied().filter(|&t| t > *t0 && t < len).collect() };
            ts.sort_unstable();
            ts.dedup();
            for t in ts {
                cur.push((t, s.clone()));
            }
        }
        prune(&mut cur);
        for &i in col {
            let e = &evs[i];
            let mut next: Vec<(i32, State)> = Vec::new();
            for (t, s) in &cur {
                let [a, b] = s.ends[e.staff];
                // Köpfe derselben Spalte und Zeile mit gleichem Wert: ein Akkord
                if !e.rest {
                    let mut at = s.back;
                    while at != 0 && col.contains(&hist[at].ev) {
                        let (o, h) = (hist[at].out, &evs[hist[at].ev]);
                        if h.staff == e.staff && !h.rest {
                            let read = if o.tri { o.dur * 3 / 2 } else { o.dur };
                            let k = if read == e.dur { Some(0.4) } else { e.alt.iter().find(|a| a.0 == read && !e.fixed).map(|a| a.1 + 0.4) };
                            if let Some(k) = k {
                                let mut n = s.clone();
                                n.cost += k;
                                hist.push(Step { prev: s.back, ev: i, out: o });
                                n.back = hist.len() - 1;
                                next.push((*t, n));
                            }
                        }
                        at = hist[at].prev;
                    }
                }
                // Fleck als Pause gelesen: weglassen
                if e.rest && !e.fixed && alone[e.staff] > 1 {
                    let mut n = s.clone();
                    n.cost += kr;
                    hist.push(Step { prev: s.back, ev: i, out: Out { on: *t, dur: 0, voice: 1, tri: false, drop: true } });
                    n.back = hist.len() - 1;
                    next.push((*t, n));
                }
                // Ganze Note neben anderen Noten der Zeile: klingt bis zum Taktende in der zweiten Stimme
                if !e.rest && !e.fixed && e.dur >= 4 * Q && alone[e.staff] > 1 && b <= *t && *t < len {
                    let mut n = s.clone();
                    n.cost += kw;
                    let dur = [384, 288, 192, 144, 96, 72, 48, 24, 12].into_iter().find(|d| *d <= len - t).unwrap_or(12);
                    n.ends[e.staff][1] = t + dur;
                    hist.push(Step { prev: s.back, ev: i, out: Out { on: *t, dur, voice: 2, tri: false, drop: false } });
                    n.back = hist.len() - 1;
                    next.push((*t, n));
                }
                // schon eine Triole in dieser Spalte oder gerade eine zu Ende gegangen?
                let (mut same, mut after) = (false, false);
                {
                    let (mut at, mut k) = (s.back, 0);
                    while at != 0 && k < 12 {
                        let (o, h) = (hist[at].out, &evs[hist[at].ev]);
                        same |= o.tri && o.on == *t && h.staff != e.staff;
                        after |= o.tri && o.on + o.dur == *t && h.staff == e.staff;
                        at = hist[at].prev;
                        k += 1;
                    }
                }
                for v in 0..2usize {
                    let busy = if v == 0 { a } else { b };
                    if busy > *t {
                        continue;
                    }
                    let mut c = s.cost;
                    if v == 0 {
                        if busy < *t {
                            c += 1.3; // stille Lücke in der Hauptstimme
                        }
                        if e.voice == 2 {
                            c += 0.5;
                        }
                    } else {
                        if a <= *t && e.voice != 2 {
                            continue; // Platz in der ersten Stimme
                        }
                        if e.voice != 2 {
                            c += 0.7;
                        }
                    }
                    let off = t % GRID != 0;
                    let mut put = |dur: i32, cost: f32, tri: bool| {
                        if t + dur > len || off && !tri {
                            return;
                        }
                        let mut n = s.clone();
                        n.ends[e.staff][v] = t + dur;
                        n.cost = c + cost;
                        hist.push(Step { prev: s.back, ev: i, out: Out { on: *t, dur, voice: v as u8 + 1, tri, drop: false } });
                        n.back = hist.len() - 1;
                        next.push((*t, n));
                    };
                    // Ziffer da, aber nicht als Triole gelesen
                    let miss = if e.tri_hint { 0.35 } else { 0.0 };
                    put(e.dur, miss, false);
                    let base = if e.tri_hint { 0.02 } else if off || same { 0.1 } else if after { ka } else { bare };
                    if e.dur % 3 == 0 && e.dur <= 2 * Q && (e.tri_hint || (e.dur / 3).count_ones() == 1) {
                        put(e.dur * 2 / 3, base, true);
                    }
                    if !e.fixed {
                        for &(d, k) in &e.alt {
                            put(d, k + miss, false);
                            if e.tri_hint && d % 3 == 0 && d <= 2 * Q {
                                put(d * 2 / 3, base + k, true);
                            }
                        }
                    }
                }
            }
            prune(&mut next);
            cur = next;
            if hist.len() > 3_000_000 {
                return None;
            }
        }
        beam = cur;
        if beam.is_empty() {
            return None;
        }
    }
    let used: Vec<bool> = (0..staves).map(|k| evs.iter().any(|e| e.staff == k)).collect();
    let best = beam
        .into_iter()
        .map(|(_, s)| {
            let mut c = s.cost;
            for k in 0..staves {
                if !used[k] {
                    continue;
                }
                if s.ends[k][0] != len {
                    c += 1.3;
                }
                if s.ends[k][1] != len && s.ends[k][1] != 0 {
                    c += 0.2;
                }
            }
            (c, s.back)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let mut out = vec![Out { on: 0, dur: 0, voice: 1, tri: false, drop: false }; evs.len()];
    let mut at = best.1;
    while at != 0 {
        out[hist[at].ev] = hist[at].out;
        at = hist[at].prev;
    }
    Some((best.0, out))
}

fn prune(v: &mut Vec<(i32, State)>) {
    v.sort_by(|a, b| a.1.cost.total_cmp(&b.1.cost));
    let mut seen = std::collections::HashSet::new();
    v.retain(|(t, s)| seen.insert((*t, s.ends.clone())));
    v.truncate(BEAM);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(staff: usize, x: f64, q: f64) -> In {
        let d = (q * Q as f64) as i32;
        In { staff, x, dur: d, voice: 1, alt: vec![(d * 2, 1.0), (d / 2, 1.0), (d * 3 / 2, 1.4)], tri_hint: false, rest: false, fixed: false }
    }

    #[test]
    fn verlesene_halbe() {
        // oben vier Viertel, unten zwei Halbe – die erste als Viertel gelesen
        let e = vec![n(0, 0.0, 1.0), n(0, 10.0, 1.0), n(0, 20.0, 1.0), n(0, 30.0, 1.0), n(1, 0.0, 1.0), n(1, 20.0, 2.0)];
        let (c, o) = solve(&e, 2, 4 * Q, 3.0).unwrap();
        assert_eq!((o[4].dur, o[5].on), (2 * Q, 2 * Q));
        assert!(c <= 1.0);
    }

    #[test]
    fn triolen_gegen_viertel() {
        let mut e: Vec<In> = (0..6).map(|i| n(0, i as f64 * 5.0, 0.5)).collect();
        e.push(n(1, 0.0, 1.0));
        e.push(n(1, 15.0, 1.0));
        // Ziffer je Gruppe
        for i in 0..6 {
            e[i].tri_hint = true;
        }
        let (_, o) = solve(&e, 2, 2 * Q, 2.0).unwrap();
        assert!(o[..6].iter().all(|x| x.tri && x.dur == 32));
        assert_eq!(o[7].on, Q);
    }

    #[test]
    fn zweite_stimme() {
        // Halbe Note über zwei Vierteln in derselben Zeile
        let e = vec![n(0, 0.0, 2.0), n(0, 0.0, 1.0), n(0, 10.0, 1.0)];
        let (_, o) = solve(&e, 1, 2 * Q, 2.0).unwrap();
        assert_ne!(o[0].voice, o[1].voice);
        assert_eq!(o[2].on, Q);
    }
}
