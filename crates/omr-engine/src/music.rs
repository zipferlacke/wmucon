//! Aus erkannten Symbolen Musik machen: Systeme, Takte, Akkorde, Tonhöhen, Dauern –
//! und daraus MusicXML schreiben.

use crate::symbols::{Clef, PageSymbols};
use omr_core::omr::Staff;
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Debug, Clone, PartialEq)]
pub struct Pitch {
    /// Diatonischer Index: Oktave·7 + Stufe (C=0 … H=6)
    pub diatonic: i32,
    pub alter: i32,
    /// Vorzeichen steht direkt an dieser Note (sonst: Tonart oder früheres Vorzeichen im Takt)
    pub own: bool,
}

impl Pitch {
    pub fn step(&self) -> char {
        ['C', 'D', 'E', 'F', 'G', 'A', 'B'][self.diatonic.rem_euclid(7) as usize]
    }
    pub fn octave(&self) -> i32 {
        self.diatonic.div_euclid(7)
    }
}

#[derive(Debug, Clone)]
pub enum EventKind {
    Note { pitches: Vec<Pitch>, conf: f64 },
    Rest,
}

#[derive(Debug, Clone)]
pub struct Event {
    pub x: f64,
    /// Dauer in Vierteln
    pub dur: f64,
    pub kind: EventKind,
    /// Liedtext-Silben (eine je Strophe)
    pub lyrics: Vec<Lyric>,
    /// Stimme in der Notenzeile (1 = Hälse oben, 2 = Hälse unten, wenn zwei Stimmen)
    pub voice: u8,
    /// Bögen an dieser Note
    pub arcs: Vec<Arc>,
    /// Rechts daneben liegt vielleicht ein Punkt (für die Takt-Reparatur)
    pub dot_hint: bool,
    /// Dauer vom Nutzer festgelegt – die Takt-Reparatur lässt sie in Ruhe
    pub fixed: bool,
    /// Artikulation/Verzierungen an der Note (Klassennamen wie `staccato`, `fermata`, `trill`)
    pub notations: Vec<&'static str>,
    /// Triole (3 im Raum von 2): 0 keine, 1 erste, 2 mittlere, 3 letzte Note – `dur` ist die
    /// klingende Dauer, `written()` der gedruckte Notenwert
    pub tuplet: u8,
    /// Lücke davor in Vierteln (nicht gedruckte Pause, meist in der zweiten Stimme)
    pub gap: f64,
    /// Vorschlagsnote (kleiner Kopf): klingt vor der nächsten Note, zählt nicht im Takt
    pub grace: bool,
    /// Teil einer Gruppe mit Triolenziffer
    pub tri: bool,
    /// Hals nach oben/unten (None: ohne Hals, Pause)
    pub up: Option<bool>,
}

impl Event {
    /// gedruckter Notenwert in Vierteln
    pub fn written(&self) -> f64 {
        if self.tuplet > 0 { self.dur * 1.5 } else { self.dur }
    }
}

/// Bogen-Anfang oder -Ende an einer Note.
#[derive(Debug, Clone, PartialEq)]
pub struct Arc {
    /// Haltebogen (gleiche Tonhöhe) statt Bindebogen
    pub tie: bool,
    pub start: bool,
    pub number: u8,
    /// bei Haltebögen: welcher Ton des Akkords
    pub diatonic: i32,
    pub above: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lyric {
    /// Strophe (1 = oberste Textzeile)
    pub verse: u8,
    /// MusicXML: `single`, `begin`, `middle`, `end`
    pub syllabic: &'static str,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct MeasureMusic {
    pub left: f64,
    pub right: f64,
    /// gedruckte Taktangabe, die in diesem Takt gilt (auch von weiter vorn)
    pub meter: Option<(u32, u32)>,
    /// pro Notenzeile des Systems
    pub staves: Vec<Vec<Event>>,
    /// Vorschlagsnoten je Notenzeile (nicht in `staves`, damit sie die Taktlänge nicht stören)
    pub graces: Vec<Vec<Event>>,
    /// Wiederholungen/Sprünge: `rep_start`, `rep_end`, `ending1`, `ending2`, `segno`, `coda`,
    /// `fine`, `dc`, `ds`, `tocoda`, `simile`
    pub marks: Vec<&'static str>,
    /// Volta über diesem Takt: Nummer, beginnt hier, endet hier, rechts geschlossen
    pub ending: Option<Ending>,
    /// Art des rechten Taktstrichs (MusicXML bar-style), falls nicht normal
    pub bar_right: Option<&'static str>,
    /// Sprungtexte wie gedruckt (Art, Text)
    pub words: Vec<(&'static str, String)>,
    /// Dynamik: (Stimme im System, x, MusicXML-Name wie `mf`)
    pub dynamics: Vec<(usize, f64, &'static str)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ending {
    pub number: u8,
    pub start: bool,
    pub stop: bool,
    pub closed: bool,
}

impl MeasureMusic {
    /// Länge je Notenzeile (bei zwei Stimmen die längere)
    pub fn durations(&self) -> Vec<f64> {
        self.staves
            .iter()
            .map(|ev| {
                let v1: f64 = ev.iter().filter(|e| e.voice <= 1).map(|e| e.dur).sum();
                let v2: f64 = ev.iter().filter(|e| e.voice == 2).map(|e| e.dur).sum();
                v1.max(v2)
            })
            .collect()
    }
}

#[derive(Debug, Clone)]
pub struct SystemMusic {
    /// eigene Taktart dieses Systems, wenn sie von der des Stücks abweicht (Taktwechsel)
    pub meter: Option<(u32, u32)>,
    /// Indizes in die Notenzeilen der Seite
    pub staves: Vec<usize>,
    /// Gruppen (Klammer/Akkolade) über Stimmen dieses Systems
    pub groups: Vec<PartGroup>,
    /// gedrucktes Taktzeichen (C / ¢), falls erkannt
    pub time_symbol: Option<&'static str>,
    pub clefs: Vec<Clef>,
    /// Schlüsselwechsel mitten in der Zeile, je Notenzeile (x, neuer Schlüssel)
    pub clef_changes: Vec<Vec<(f64, Clef)>>,
    /// Oktavzeichen je Zeile: x0, x1, Versatz in Stufen, Höhe auf der Seite
    pub ottavas: Vec<Vec<(f64, f64, i32, f64)>>,
    /// Tonartwechsel in der Zeile (alle Stimmen): x des Taktstrichs, neue Tonart
    pub key_changes: Vec<(f64, i32)>,
    pub keys: Vec<i32>,
    pub measures: Vec<MeasureMusic>,
}

/// Optische Bündelung von Stimmen: Klammer links und durchgezogene Taktstriche.
#[derive(Debug, Clone, PartialEq)]
pub struct PartGroup {
    /// erste/letzte Stimme (Index im System)
    pub first: usize,
    pub last: usize,
    /// `bracket` | `brace` | `none`
    pub symbol: &'static str,
    /// `yes` | `no` | `Mensurstrich`
    pub barline: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct PageMusic {
    pub systems: Vec<SystemMusic>,
    /// Strophenblock wurde als Liedtext (Strophe 2, 3 …) unter die Noten gelegt
    pub verses_mapped: bool,
}

/// Unterste Linie als diatonischer Index je Schlüssel (Violin: E4, Bass: G2, Alt: F3).
fn clef_name(c: Clef) -> &'static str {
    match c {
        Clef::Treble => "treble",
        Clef::Bass => "bass",
        Clef::Alto => "alto",
        Clef::Tenor => "tenor",
        Clef::Soprano => "soprano",
        Clef::Treble8 => "treble8",
        Clef::TrebleUp => "treble8up",
        Clef::Bass8 => "bass8",
    }
}

/// Schlüssel als MusicXML-Element.
fn clef_xml(c: Clef) -> String {
    let (sign, line) = match c.base() {
        Clef::Treble => ("G", 2),
        Clef::Bass => ("F", 4),
        Clef::Tenor => ("C", 4),
        Clef::Soprano => ("C", 1),
        _ => ("C", 3),
    };
    let oct = if c.octave() == 0 { String::new() } else { format!("<clef-octave-change>{}</clef-octave-change>", c.octave()) };
    format!("<clef><sign>{sign}</sign><line>{line}</line>{oct}</clef>")
}

fn ottavas_of(sym: &PageSymbols, k: usize) -> Vec<(f64, f64, i32, f64)> {
    sym.ottavas.iter().filter(|o| o.staff == k).map(|o| (o.x0, o.x1, o.shift, o.y)).collect()
}

fn shift_in(v: &[(f64, f64, i32, f64)], x: f64) -> i32 {
    v.iter().find(|o| x >= o.0 && x <= o.1).map_or(0, |o| o.2)
}

impl SystemMusic {
    /// Tonart der Zeile j an der Stelle x
    pub fn key_at(&self, j: usize, x: f64) -> i32 {
        self.key_changes.iter().rev().find(|c| c.0 <= x).map_or(self.keys[j], |c| c.1)
    }

    /// Oktavzeichen über der Note: Versatz in Stufen (0, ±7)
    pub fn shift_at(&self, j: usize, x: f64) -> i32 {
        self.ottavas.get(j).map_or(0, |v| shift_in(v, x))
    }

    /// Schlüssel der Notenzeile `j` an der Stelle `x`.
    pub fn clef_at(&self, j: usize, x: f64) -> Clef {
        let c = self.clef_changes.get(j).and_then(|v| v.iter().rev().find(|c| c.0 < x)).map(|c| c.1);
        c.or(self.clefs.get(j).copied()).unwrap_or(Clef::Treble)
    }
}

pub fn bottom_line(clef: Clef) -> i32 {
    let base = match clef.base() {
        Clef::Treble => 4 * 7 + 2,
        Clef::Bass => 2 * 7 + 4,
        Clef::Tenor => 3 * 7 + 1,
        Clef::Soprano => 4 * 7,
        _ => 3 * 7 + 3,
    };
    base + 7 * clef.octave()
}

/// Vorzeichen der Tonart für eine Stufe (0=C … 6=H).
pub fn key_alter(fifths: i32, step: i32) -> i32 {
    const SHARPS: [i32; 7] = [3, 0, 4, 1, 5, 2, 6]; // F C G D A E H
    const FLATS: [i32; 7] = [6, 2, 5, 1, 4, 0, 3]; // H E A D G C F
    if fifths > 0 && SHARPS[..fifths.min(7) as usize].contains(&step) {
        1
    } else if fifths < 0 && FLATS[..(-fifths).min(7) as usize].contains(&step) {
        -1
    } else {
        0
    }
}

/// Grundwert und Punkte zu einer Dauer in Vierteln.
pub fn base_of(dur: f64) -> (&'static str, u8) {
    const T: [(f64, &str); 7] = [(8.0, "breve"), (4.0, "whole"), (2.0, "half"), (1.0, "quarter"), (0.5, "eighth"), (0.25, "16th"), (0.125, "32nd")];
    for (v, n) in T {
        for (dots, f) in [(0u8, 1.0), (1, 1.5), (2, 1.75)] {
            if (dur - v * f).abs() < 1e-6 {
                return (n, dots);
            }
        }
    }
    ("quarter", 0)
}

/// Noten/Pausen für die Oberfläche: Lage im Bild, Namen, angezeigte Vorzeichen, Kasten um die ganze
/// Note (aus den erkannten Kopf-/Halssymbolen), Markierung bei Takten, die nicht aufgehen.
pub fn note_views(
    page: &PageMusic,
    staves: &[Staff],
    symbols: &[omr_core::omr::Symbol],
    checks: &[omr_core::report::Check],
    il: f64,
) -> (Vec<omr_core::report::NoteView>, Vec<omr_core::report::StaffView>) {
    use omr_core::report::{NoteView, StaffView};
    let mut info = vec![StaffView { clef: "treble", key: 0, time_symbol: None, time: None, group: None, clef_changes: vec![], key_changes: vec![], ottavas: vec![] }; staves.len()];
    let mut out = Vec::new();
    let mut mi = 0;
    for sys in &page.systems {
        for (j, &k) in sys.staves.iter().enumerate() {
            if k < info.len() {
                info[k] = StaffView {
                    clef: clef_name(sys.clefs[j]),
                    clef_changes: sys.clef_changes.get(j).map(|v| v.iter().map(|c| (c.0, clef_name(c.1))).collect()).unwrap_or_default(),
                    key: sys.keys[j],
                    key_changes: sys.key_changes.clone(),
                    ottavas: sys.ottavas.get(j).cloned().unwrap_or_default(),
                    time_symbol: sys.time_symbol,
                    time: None,
                    group: sys
                        .groups
                        .iter()
                        .find(|g| g.first == j && g.symbol != "none" && g.last > g.first)
                        .and_then(|g| sys.staves.get(g.last).map(|&last| (k, last, g.symbol))),
                };
            }
        }
        for m in &sys.measures {
            for (j, ev) in m.staves.iter().enumerate() {
                let k = sys.staves[j];
                let st = &staves[k];
                let key = sys.key_at(j, m.left + il);
                // rot nur ab der vermuteten Fehlerstelle (bzw. ganzer Takt) und in der betroffenen Stimme
                let bad_at = |x: f64, voice: u8| {
                    checks.iter().any(|c| {
                        c.staff == k && c.measure == Some(mi) && matches!(c.kind, "gap" | "overfull") && c.voice.is_none_or(|v| v == voice.max(1)) && (c.kind == "gap" || x >= c.x - 0.1 * il)
                    })
                };
                let two = ev.iter().any(|e| e.voice == 2);
                // im Takt bereits gesetzte Vorzeichen je Stufe (für die Anzeige)
                let mut current: HashMap<i32, i32> = HashMap::new();
                // Einsätze je Stimme
                let mut onsets: HashMap<usize, f64> = HashMap::new();
                for v in [1u8, 2] {
                    let mut idx: Vec<usize> = (0..ev.len()).filter(|&i| ev[i].voice.max(1) == v).collect();
                    idx.sort_by(|&a, &b| ev[a].x.total_cmp(&ev[b].x));
                    let mut t = 0.0;
                    for i in idx {
                        t += ev[i].gap;
                        onsets.insert(i, t);
                        t += ev[i].dur;
                    }
                }
                let none = Vec::new();
                let gr = m.graces.get(j).unwrap_or(&none);
                let mut seq: Vec<(usize, &Event)> = ev.iter().enumerate().chain(gr.iter().enumerate().map(|(i, g)| (GRACE_ID + i, g))).collect();
                seq.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
                for (ei, e) in seq {
                    let bl = bottom_line(sys.clef_at(j, e.x)) + sys.shift_at(j, e.x);
                    let bottom = crate::raster::line_y(st, 4, e.x);
                    let half = (bottom - crate::raster::line_y(st, 0, e.x)) / 8.0;
                    let (base, dots) = base_of(e.written());
                    let mut v = NoteView { staff: k, measure: mi, ev: ei, x: e.x, dur: e.dur, base, dots, voice: e.voice, onset: onsets.get(&ei).copied().unwrap_or_else(|| (0..ev.len()).filter(|&i| ev[i].x > e.x).min_by(|&a, &b| ev[a].x.total_cmp(&ev[b].x)).and_then(|i| onsets.get(&i).copied()).unwrap_or(0.0)), lyrics: e.lyrics.iter().map(|l| (l.verse, l.text.clone(), l.syllabic)).collect(), bad: bad_at(e.x, e.voice), fixed: e.fixed, notations: e.notations.clone(), grace: e.grace, ..Default::default() };
                    match &e.kind {
                        EventKind::Note { pitches, .. } => {
                            for p in pitches {
                                let sp = p.diatonic - bl;
                                v.steps.push(sp);
                                v.ys.push(bottom - sp as f64 * half);
                                let step = p.diatonic.rem_euclid(7);
                                let name = ["C", "D", "E", "F", "G", "A", "H"][step as usize];
                                let acc = match p.alter {
                                    2 => "𝄪",
                                    1 => "♯",
                                    -1 => "♭",
                                    -2 => "𝄫",
                                    _ => "",
                                };
                                v.names.push(format!("{name}{acc}{}", p.diatonic.div_euclid(7)));
                                let expected = *current.get(&p.diatonic).unwrap_or(&key_alter(key, step));
                                v.accs.push(if p.alter != expected { Some(p.alter) } else { None });
                                current.insert(p.diatonic, p.alter);
                            }
                            let mean = v.steps.iter().sum::<i32>() as f64 / v.steps.len().max(1) as f64;
                            v.up = if two { e.voice != 2 } else { mean < 4.0 };
                            // Kasten: erkannte Köpfe und Hals dieser Note
                            let (ymin, ymax) = v.ys.iter().fold((f64::MAX, f64::MIN), |a, &y| (a.0.min(y), a.1.max(y)));
                            let mut bx = [e.x - 0.65 * il, ymin - 0.5 * il, e.x + 0.65 * il, ymax + 0.5 * il];
                            // Halsrichtung aus dem erkannten Hals (sonst nach Lage bzw. Stimme)
                            let mut stem_dir: Option<bool> = None;
                            for s in symbols.iter().filter(|s| s.staff == Some(k as i64 + 1)) {
                                let cx = s.x + s.w / 2.0;
                                let hit = match s.kind.as_str() {
                                    "head" => (cx - e.x).abs() < 0.7 * il && s.y < ymax + 0.6 * il && s.y + s.h > ymin - 0.6 * il,
                                    "stem" => (cx - e.x).abs() < 1.0 * il && s.w < 0.5 * il && s.y < ymax + 0.3 * il && s.y + s.h > ymin - 0.3 * il,
                                    _ => false,
                                };
                                if hit {
                                    bx = [bx[0].min(s.x), bx[1].min(s.y), bx[2].max(s.x + s.w), bx[3].max(s.y + s.h)];
                                    if s.kind == "stem" && s.h > 1.5 * il {
                                        let mid = (ymin + ymax) / 2.0;
                                        // Hals reicht deutlich über bzw. unter die Köpfe
                                        if s.y < ymin - 1.0 * il && s.y + s.h < ymax + 0.8 * il {
                                            stem_dir = Some(true);
                                        } else if s.y + s.h > ymax + 1.0 * il && s.y > ymin - 0.8 * il {
                                            stem_dir = Some(false);
                                        } else if stem_dir.is_none() {
                                            stem_dir = Some(s.y + s.h / 2.0 < mid);
                                        }
                                    }
                                }
                            }
                            if let Some(up) = stem_dir {
                                v.up = up;
                            }
                            // ein Kasten um die ganze Note: auch Fähnchen und Punkte
                            let sil = 2.0 * half;
                            for s in symbols.iter().filter(|s| s.staff == Some(k as i64 + 1)) {
                                let (cx, cy) = (s.x + s.w / 2.0, s.y + s.h / 2.0);
                                let hit = match s.kind.as_str() {
                                    "flag" => s.x < bx[2] + 0.3 * sil && s.x + s.w > bx[0] && s.y < bx[3] + 0.3 * sil && s.y + s.h > bx[1] - 0.3 * sil,
                                    "augmentation-dot" => cx - e.x > 0.3 * sil && cx - e.x < 2.6 * sil && cy > ymin - 0.9 * sil && cy < ymax + 0.6 * sil,
                                    _ => false,
                                };
                                if hit {
                                    bx = [bx[0].min(s.x), bx[1].min(s.y), bx[2].max(s.x + s.w), bx[3].max(s.y + s.h)];
                                }
                            }
                            if v.dots > 0 {
                                bx[2] = bx[2].max(e.x + (0.75 + 0.5 * v.dots as f64) * sil);
                            }
                            // Fähnchen/Balken ragen rechts bzw. am Halsende hinaus
                            if e.dur < 1.0 {
                                bx[2] = bx[2].max(e.x + 1.4 * sil);
                            }
                            v.bbox = [bx[0], bx[1], bx[2] - bx[0], bx[3] - bx[1]];
                        }
                        EventKind::Rest => {
                            v.rest = true;
                            let y = (st.top + st.bottom) / 2.0;
                            v.ys.push(y);
                            v.steps.push(4);
                            let mut bx = [e.x - 0.6 * il, y - 1.5 * il, e.x + 0.6 * il, y + 1.5 * il];
                            for s in symbols.iter().filter(|s| s.staff == Some(k as i64 + 1) && s.kind == "rest") {
                                if (s.x + s.w / 2.0 - e.x).abs() < 0.8 * il {
                                    bx = [s.x, s.y, s.x + s.w, s.y + s.h];
                                }
                            }
                            v.bbox = [bx[0], bx[1], bx[2] - bx[0], bx[3] - bx[1]];
                        }
                    }
                    out.push(v);
                }
            }
            mi += 1;
        }
    }
    (out, info)
}

pub fn assemble(sym: &PageSymbols, staves: &[Staff], il: f64) -> PageMusic {
    let n = staves.len();
    if n == 0 {
        return PageMusic::default();
    }
    // ---- Systeme: Notenzeilen, die ein gemeinsamer Taktstrich verbindet
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize {
        while g[i] != i {
            g[i] = g[g[i]];
            i = g[i];
        }
        i
    }
    let spans = sym.barlines.iter().map(|b| (b.first, b.last)).chain(sym.brackets.iter().map(|b| (b.0, b.1)));
    for (first, last) in spans {
        for k in first + 1..=last {
            let (ra, rb) = (root(&mut group, first), root(&mut group, k));
            if ra != rb {
                group[rb.max(ra)] = rb.min(ra);
            }
        }
    }
    // Taktstriche je Zeile einzeln gedruckt, aber überall genau untereinander: dasselbe System. Nur auf
    // Seiten ohne durchgehende Taktstriche, und nur wo die Zeilen enger stehen als anderswo – gleich
    // breite Takte in aufeinanderfolgenden Systemen stehen sonst auch untereinander.
    let joined = sym.barlines.iter().any(|b| b.last > b.first);
    let gap = |k: usize| staves[k + 1].top - staves[k].bottom;
    let widest = (0..n - 1).map(gap).fold(0.0, f64::max);
    let bars = |k: usize| -> Vec<f64> {
        let mut v: Vec<f64> = sym.barlines.iter().filter(|b| b.first <= k && b.last >= k && b.x > sym.headers[k].end + il && b.x < staves[k].right - 0.8 * il).map(|b| b.x).collect();
        v.sort_by(f64::total_cmp);
        v.dedup_by(|a, b| (*a - *b).abs() < il);
        v
    };
    for k in 0..n - 1 {
        let (a, b) = (bars(k), bars(k + 1));
        let (ra, rb) = (root(&mut group, k), root(&mut group, k + 1));
        if !joined && (n == 2 || gap(k) < 0.8 * widest) && ra != rb && a.len() >= 3 && a.len() == b.len() && a.iter().zip(&b).all(|(p, q)| (p - q).abs() < 0.4 * il) {
            group[rb.max(ra)] = rb.min(ra);
        }
    }
    let roots: Vec<usize> = (0..n).map(|k| root(&mut group, k)).collect();
    let mut systems_idx: Vec<Vec<usize>> = Vec::new();
    for k in 0..n {
        match systems_idx.iter_mut().find(|s| roots[s[0]] == roots[k]) {
            Some(s) => s.push(k),
            None => systems_idx.push(vec![k]),
        }
    }
    regroup_by_pattern(&mut systems_idx, staves);
    // Die kleine 8 am Violinschlüssel ist leicht übersehen: Steht sie bei derselben Stimme in mindestens
    // der Hälfte der gleich aufgebauten Systeme, gilt sie in allen
    let mut clef_of: Vec<Clef> = sym.headers.iter().map(|h| h.clef).collect();
    let mut key_of: Vec<i32> = sym.headers.iter().map(|h| h.key).collect();
    for sys in &systems_idx {
        for (j, &k) in sys.iter().enumerate() {
            let same: Vec<Clef> = systems_idx.iter().filter(|s| s.len() == sys.len()).map(|s| sym.headers[s[j]].clef).filter(|c| c.base() == Clef::Treble).collect();
            let eight = same.iter().filter(|&&c| c == Clef::Treble8).count();
            // dieselbe Zeile steht anderswo im Bassschlüssel: Klavier, keine Tenorstimme
            let bass = systems_idx.iter().any(|s| s.len() == sys.len() && sym.headers[s[j]].clef.base() == Clef::Bass)
                // geschweifte Klammer: Tasteninstrument
                || sym.brackets.iter().any(|b| b.2 == "brace" && b.0 <= k && b.1 >= k && b.1 == b.0 + 1);
            if clef_of[k].base() == Clef::Treble && eight > 0 {
                clef_of[k] = if !bass && eight * 2 >= same.len() { Clef::Treble8 } else { Clef::Treble };
            }
        }
    }

    vote_headers(sym, &systems_idx, &mut clef_of, &mut key_of);

    let mut systems = Vec::new();
    for idx in systems_idx {
        let start = idx.iter().map(|&k| sym.headers[k].end).fold(f64::MIN, f64::max);
        let right = idx.iter().map(|&k| staves[k].right).fold(f64::MIN, f64::max);
        // Taktstriche dieses Systems (zusammengefasst). Ein Taktstrich zählt nur, wenn er (fast) alle
        // Notenzeilen des Systems trifft – durchgehend oder je Zeile an gleicher Stelle.
        let sys_bars: Vec<_> = sym.barlines.iter().filter(|b| idx.contains(&b.first) && idx.contains(&b.last)).collect();
        let mut xs: Vec<f64> = sys_bars
            .iter()
            .map(|b| b.x)
            .filter(|&x| x > start + 1.0 * il && x < right - 0.8 * il)
            .collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 1.0 * il);
        xs.retain(|&x| {
            let mut hit = vec![false; idx.len()];
            for b in sys_bars.iter().filter(|b| (b.x - x).abs() < 1.0 * il) {
                for (j, &k) in idx.iter().enumerate() {
                    if k >= b.first && k <= b.last {
                        hit[j] = true;
                    }
                }
            }
            let n = hit.iter().filter(|&&h| h).count();
            if idx.len() >= 3 { n * 2 >= idx.len() } else { n == idx.len() }
        });
        let mut bounds = vec![start];
        bounds.extend(xs);
        bounds.push(right);

        let clefs: Vec<Clef> = idx.iter().map(|&k| clef_of[k]).collect();
        let keys: Vec<i32> = idx.iter().map(|&k| key_of[k]).collect();
        // Tonartwechsel gelten für alle Stimmen; je Taktstrich die Lesart der meisten Zeilen
        let mut key_changes: Vec<(f64, i32)> = Vec::new();
        for &b in &bounds[1..bounds.len() - 1] {
            let v: Vec<i32> = idx.iter().flat_map(|&k| sym.headers[k].key_changes.iter().filter(|c| (c.0 - b).abs() < 1.6 * il).map(|c| c.2)).collect();
            if let Some(&key) = v.iter().max_by_key(|&&a| (v.iter().filter(|&&x| x == a).count(), a.abs())) {
                key_changes.push((b, key));
            }
        }
        let mut measures = Vec::new();
        for w in bounds.windows(2) {
            let (l, r) = (w[0], w[1]);
            let (mut per_staff, mut graces) = (Vec::new(), Vec::new());
            for (j, &k) in idx.iter().enumerate() {
                let key = key_changes.iter().rev().find(|c| c.0 <= l + il).map_or(keys[j], |c| c.1);
                let (ev, gr) = staff_events(sym, staves, k, l, r, clefs[j], key, il);
                per_staff.push(ev);
                graces.push(gr);
            }
            measures.push(MeasureMusic { left: l, right: r, staves: per_staff, graces, ..Default::default() });
        }
        if std::env::var("OMR_MEAS").is_ok() {
            eprintln!("System {:?}: Takte {:?}", idx, measures.iter().map(|m| (((m.right - m.left) / il * 10.0).round() / 10.0, m.staves.iter().map(|e| e.len()).sum::<usize>())).collect::<Vec<_>>());
        }
        // schmale leere „Takte“ (z. B. zwischen Kopf und Wiederholungsstrich) entfernen
        if measures.len() > 1 {
            // leerer Anfang vor einem Wiederholungsstrich (Punkte rechts) am Zeilenbeginn
            let m0 = &measures[0];
            let fwd = sym.bar_groups.iter().any(|g| g.dots_right && idx.contains(&g.first) && (g.x - m0.right).abs() < 1.6 * il);
            if fwd && m0.right - m0.left < 8.0 * il && m0.staves.iter().all(|e| e.is_empty()) {
                measures.remove(0);
            }
            // sehr schmaler „Takt“ direkt am Zeilenanfang: Rest des Kopfs (z. B. Alla-breve-Strich)
            if measures.len() > 1 && measures[0].right - measures[0].left < 3.0 * il {
                let l = measures[0].left;
                measures.remove(0);
                measures[0].left = l;
            }
            // danach noch ein ganz leerer schmaler „Takt“ (doppelter Strich am Zeilenanfang, z. B.
            // ein Wiederholungsbeginn, dessen Punkte nicht erkannt wurden)
            while measures.len() > 1 && measures[0].right - measures[0].left < 8.0 * il && measures[0].staves.iter().all(|e| e.is_empty()) {
                let l = measures[0].left;
                measures.remove(0);
                measures[0].left = l;
            }
            measures.retain(|m| m.right - m.left >= 3.0 * il || m.staves.iter().any(|e| !e.is_empty()));
            if let Some(f) = measures.first_mut() {
                f.left = f.left.min(start);
            }
        }
        navigation_marks(sym, &idx, &mut measures, start, il);
        let time_symbol = idx.iter().find_map(|&k| sym.headers[k].time_symbol);
        let groups = system_groups(sym, staves, &idx, il);
        let clef_changes = idx.iter().map(|&k| sym.headers[k].changes.iter().map(|c| (c.x(), c.clef)).collect()).collect();
        let ottavas = idx.iter().map(|&k| ottavas_of(sym, k)).collect();
        systems.push(SystemMusic { meter: None, key_changes, clef_changes, ottavas, staves: idx, groups, time_symbol, clefs, keys, measures });
    }
    let mut page = PageMusic { systems, verses_mapped: false };
    printed_meters(&mut page, sym, il);
    mark_triplets(&mut page, sym, staves, il);
    split_unbarred(&mut page, il);
    repair_rhythm(&mut page, il);
    attach_arcs(&mut page, sym, il);
    attach_marks(&mut page, &sym.marks, il);
    page
}

/// Schlüssel und Tonart über die ganze Seite vergleichen: Ein einzelner unsicherer Zeilenanfang folgt
/// den gleichen Zeilen der anderen Systeme und den übrigen Zeilen seines Systems.
fn vote_headers(sym: &PageSymbols, systems: &[Vec<usize>], clefs: &mut [Clef], keys: &mut [i32]) {
    let read: Vec<Clef> = clefs.to_vec();
    for (s, sys) in systems.iter().enumerate() {
        for (j, &k) in sys.iter().enumerate() {
            if sym.headers[k].clef_prob >= 0.7 {
                continue;
            }
            let others: Vec<usize> = systems.iter().enumerate().filter(|(t, o)| *t != s && o.len() == sys.len()).map(|(_, o)| o[j]).filter(|&o| sym.headers[o].clef_prob >= 0.6).collect();
            for &o in &others {
                let n = others.iter().filter(|&&p| read[p].base() == read[o].base()).count();
                if n >= 2 && n * 3 >= others.len() * 2 {
                    if read[k].base() != read[o].base() {
                        clefs[k] = read[o];
                    }
                    break;
                }
            }
        }
    }
    let read: Vec<i32> = keys.to_vec();
    // innerhalb des Systems: eine Zeile weicht ab, alle anderen sind einig – außer sie weicht auf der
    // Seite immer so ab (transponierendes Instrument)
    for (s, sys) in systems.iter().enumerate().filter(|(_, x)| x.len() >= 3) {
        for (j, &k) in sys.iter().enumerate() {
            let rest: Vec<i32> = sys.iter().filter(|&&o| o != k).map(|&o| read[o]).collect();
            if rest.iter().any(|r| *r != rest[0]) || rest[0] == read[k] {
                continue;
            }
            let always = systems.iter().enumerate().filter(|(t, o)| *t != s && o.len() == sys.len()).any(|(_, o)| read[o[j]] - read[o[(j + 1) % o.len()]] == read[k] - rest[0]);
            if !always {
                keys[k] = rest[0];
            }
        }
    }
    // zwischen zwei Systemen mit gleicher Tonart hat das mittlere weniger Zeichen: übersehen
    let one = |s: &Vec<usize>, keys: &[i32]| s.iter().all(|&k| keys[k] == keys[s[0]]).then(|| keys[s[0]]);
    for w in 1..systems.len().saturating_sub(1) {
        if let (Some(a), Some(m), Some(b)) = (one(&systems[w - 1], keys), one(&systems[w], keys), one(&systems[w + 1], keys)) {
            if a == b && m != a && m * a >= 0 && a != 0 && (m.abs() < a.abs() && (a - m).abs() <= 3 || (a - m).abs() <= 2) {
                systems[w].iter().for_each(|&k| keys[k] = a);
            }
        }
    }
    // erstes System: ein Vorzeichen der ersten Note als Tonart mitgezählt, alle anderen sind sich einig
    if systems.len() >= 4 {
        let rest: Vec<Option<i32>> = systems[1..].iter().map(|s| one(s, keys)).collect();
        if let (Some(m), Some(a)) = (one(&systems[0], keys), rest[0]) {
            if a != 0 && m * a > 0 && m.abs() > a.abs() && (m - a).abs() <= 2 && rest.iter().all(|r| *r == Some(a)) {
                systems[0].iter().for_each(|&k| keys[k] = a);
            }
        }
    }
}

/// Triolenziffern (Erkennungsmodell) der Dreiergruppe zuordnen, über deren Mitte sie stehen.
fn mark_triplets(page: &mut PageMusic, sym: &PageSymbols, staves: &[Staff], il: f64) {
    for &(tx, ty) in &sym.tuplets {
        // beste Gruppe: (Güte, System, Takt, Zeile, Ereignisse)
        let mut best: Option<(f64, usize, usize, usize, Vec<usize>)> = None;
        for (si, sys) in page.systems.iter().enumerate() {
            for (mi, m) in sys.measures.iter().enumerate().filter(|(_, m)| tx > m.left && tx < m.right) {
                for (j, ev) in m.staves.iter().enumerate() {
                    let st = &staves[sys.staves[j]];
                    let mid = (crate::raster::line_y(st, 0, tx) + crate::raster::line_y(st, 4, tx)) / 2.0;
                    let dy = (ty - mid).abs() / il;
                    if dy > 11.0 {
                        continue;
                    }
                    let mut o: Vec<usize> = (0..ev.len()).collect();
                    o.sort_by(|&a, &b| ev[a].x.total_cmp(&ev[b].x));
                    o.dedup_by(|a, b| (ev[*a].x - ev[*b].x).abs() < 0.5 * il);
                    for n in [3usize, 2] {
                        for g in o.windows(n) {
                            let (a, z) = (ev[g[0]].x, ev[g[n - 1]].x);
                            let sum: f64 = g.iter().map(|&i| ev[i].dur).sum();
                            // drei gleiche Teile: Summe 3·2^k
                            let unit = sum / 3.0;
                            if ![0.125, 0.25, 0.5, 1.0].contains(&unit) || (n == 2 && (ev[g[0]].dur - ev[g[1]].dur).abs() < 1e-6) || !g.iter().any(|&i| matches!(ev[i].kind, EventKind::Note { .. })) {
                                continue;
                            }
                            let off = (tx - (a + z) / 2.0).abs() / il;
                            if off > 1.6 {
                                continue;
                            }
                            let score = off + 0.25 * dy + if n == 2 { 0.4 } else { 0.0 };
                            if best.as_ref().is_none_or(|b| score < b.0) {
                                best = Some((score, si, mi, j, g.to_vec()));
                            }
                        }
                    }
                }
            }
        }
        if let Some((_, si, mi, j, g)) = best {
            let ev = &mut page.systems[si].measures[mi].staves[j];
            for i in g {
                ev[i].tri = true;
            }
        }
    }
}

/// Zeichen des Klassifikators an Noten (Artikulation …) bzw. Takte (Dynamik, Segno/Coda) hängen.
fn attach_marks(page: &mut PageMusic, marks: &[crate::symbols::Mark], il: f64) {
    for mk in marks {
        let Some((si, j)) = page.systems.iter().enumerate().find_map(|(si, s)| s.staves.iter().position(|&k| k == mk.staff).map(|j| (si, j))) else { continue };
        let sys = &mut page.systems[si];
        let Some(mi) = sys.measures.iter().position(|m| mk.x >= m.left - 0.5 * il && mk.x <= m.right + 0.5 * il) else { continue };
        let m = &mut sys.measures[mi];
        if let Some(d) = mk.kind.strip_prefix("dyn_") {
            let d: &'static str = match d {
                "ppp" => "ppp",
                "pp" => "pp",
                "p" => "p",
                "mp" => "mp",
                "mf" => "mf",
                "f" => "f",
                "ff" => "ff",
                "fff" => "fff",
                "sf" => "sf",
                "sfz" => "sfz",
                "fp" => "fp",
                "rfz" => "rfz",
                _ => "sfp",
            };
            if !m.dynamics.iter().any(|x| x.0 == j && (x.1 - mk.x).abs() < 2.0 * il) {
                m.dynamics.push((j, mk.x, d));
            }
            continue;
        }
        if matches!(mk.kind, "segno" | "coda") {
            if !m.marks.contains(&mk.kind) {
                m.marks.push(mk.kind);
            }
            continue;
        }
        // Atemzeichen: gehört hinter die Note davor (auch die letzte des vorigen Takts), nicht an die nächste
        if mk.kind == "breath" {
            for m in sys.measures[..=mi].iter_mut().rev().take(2) {
                let last = m.staves[j].iter_mut().filter(|e| matches!(e.kind, EventKind::Note { .. }) && e.x < mk.x + 0.1 * il).max_by(|a, b| a.x.total_cmp(&b.x).then(b.voice.cmp(&a.voice)));
                if let Some(e) = last {
                    if !e.notations.contains(&mk.kind) {
                        e.notations.push(mk.kind);
                    }
                    break;
                }
            }
            continue;
        }
        let m = &mut sys.measures[mi];
        // nächste Note: über der Zeile → obere Stimme, darunter → untere
        let want = if mk.above { 1 } else { m.staves[j].iter().map(|e| e.voice).max().unwrap_or(1) };
        let best = m.staves[j]
            .iter_mut()
            .filter(|e| matches!(e.kind, EventKind::Note { .. }) && (e.x - mk.x).abs() < 1.5 * il)
            .min_by(|a, b| {
                let sa = (a.x - mk.x).abs() + if a.voice == want { 0.0 } else { il };
                let sb = (b.x - mk.x).abs() + if b.voice == want { 0.0 } else { il };
                sa.total_cmp(&sb)
            });
        if let Some(e) = best {
            if !e.notations.contains(&mk.kind) {
                e.notations.push(mk.kind);
            }
        }
    }
}

/// Dynamik aus der Texterkennung („mf“ als Text gelesen) an den Takt hängen.
pub fn attach_text_dynamics(page: &mut PageMusic, texts: &[crate::ocr::TextBox], staves: &[Staff], il: f64) {
    // „tr“ als Text gelesen → Triller an der nächsten Note
    for t in texts.iter().filter(|t| t.role == "Trill") {
        let (cx, cy) = (t.x + t.w / 2.0, t.y + t.h / 2.0);
        let Some(k) = staves.iter().enumerate().min_by(|a, b| ((a.1.top + a.1.bottom) / 2.0 - cy).abs().total_cmp(&((b.1.top + b.1.bottom) / 2.0 - cy).abs())).map(|(k, _)| k) else { continue };
        let above = cy < staves[k].top;
        attach_marks(page, &[crate::symbols::Mark { kind: "trill", x: cx, y: cy, staff: k, above, conf: t.conf }], il);
    }
    for t in texts.iter().filter(|t| t.role == "Dynamic") {
        let Some(d) = crate::ocr::dynamic_of(&t.text) else { continue };
        let (cx, cy) = (t.x + t.w / 2.0, t.y + t.h / 2.0);
        // Dynamik steht meist unter ihrer Zeile: nächste Zeile darüber, sonst die nächstgelegene
        let k = staves
            .iter()
            .enumerate()
            .filter(|(_, s)| s.top - 2.0 * il < cy)
            .min_by(|a, b| (cy - a.1.bottom).abs().total_cmp(&(cy - b.1.bottom).abs()))
            .map(|(k, _)| k);
        let Some(k) = k else { continue };
        let Some((si, j)) = page.systems.iter().enumerate().find_map(|(si, s)| s.staves.iter().position(|&kk| kk == k).map(|j| (si, j))) else { continue };
        let sys = &mut page.systems[si];
        let Some(m) = sys.measures.iter_mut().find(|m| cx >= m.left - 0.5 * il && cx <= m.right + 0.5 * il) else { continue };
        if !m.dynamics.iter().any(|x| x.0 == j && (x.1 - cx).abs() < 2.0 * il) {
            m.dynamics.push((j, t.x, d));
        }
    }
}

/// Klammern und Taktstrich-Verbindungen eines Systems als Stimmgruppen.
fn system_groups(sym: &PageSymbols, staves: &[Staff], idx: &[usize], il: f64) -> Vec<PartGroup> {
    // Verbindung zwischen benachbarten Zeilen j, j+1: durchgezogene Taktstriche, Mensurstriche oder keine
    let link = |j: usize| -> &'static str {
        let (a, b) = (idx[j], idx[j + 1]);
        let (mut through, mut mensur) = (0, 0);
        for bl in sym.barlines.iter().filter(|bl| bl.first <= a && bl.last >= b) {
            if bl.y0 < staves[a].bottom - 1.0 * il || bl.y1 > staves[b].top + 1.0 * il {
                through += 1;
            } else {
                mensur += 1;
            }
        }
        if through == 0 && mensur == 0 {
            "no"
        } else if through >= mensur {
            "yes"
        } else {
            "Mensurstrich"
        }
    };
    let links: Vec<&'static str> = (0..idx.len().saturating_sub(1)).map(link).collect();
    let barline_of = |f: usize, l: usize| -> &'static str {
        let ls = &links[f..l];
        if ls.is_empty() {
            return "no";
        }
        let count = |v: &str| ls.iter().filter(|&&x| x == v).count();
        let (y, m) = (count("yes"), count("Mensurstrich"));
        if y * 2 >= ls.len() && y >= m {
            "yes"
        } else if m * 2 >= ls.len() {
            "Mensurstrich"
        } else {
            "no"
        }
    };
    let mut out: Vec<PartGroup> = Vec::new();
    for &(a, b, kind) in &sym.brackets {
        let (Some(f), Some(l)) = (idx.iter().position(|&k| k == a), idx.iter().position(|&k| k == b)) else { continue };
        if l > f && !out.iter().any(|g| g.first == f && g.last == l) {
            out.push(PartGroup { first: f, last: l, symbol: kind, barline: barline_of(f, l) });
        }
    }
    // ohne erkannte Klammer: Zeilen, die Taktstriche verbinden, während das System sonst getrennt
    // ist (Klavier im Ensemble) → Akkolade bei zwei Zeilen, sonst eckige Klammer
    if idx.len() > 2 && links.iter().any(|&l| l == "no") {
        let mut j = 0;
        while j < links.len() {
            if links[j] == "no" {
                j += 1;
                continue;
            }
            let f = j;
            while j < links.len() && links[j] != "no" {
                j += 1;
            }
            let l = j;
            if !out.iter().any(|g| g.first <= f && g.last >= l) {
                out.push(PartGroup { first: f, last: l, symbol: if l - f == 1 { "brace" } else { "bracket" }, barline: barline_of(f, l) });
            }
        }
    }
    // ein System ohne Klammer, dessen Taktstriche durchgehen: Gruppe ohne Zeichen, damit die
    // Taktstriche auch in der Ausgabe verbunden sind
    if out.is_empty() && idx.len() > 1 {
        let bl = barline_of(0, idx.len() - 1);
        if bl != "no" {
            out.push(PartGroup { first: 0, last: idx.len() - 1, symbol: "none", barline: bl });
        }
    }
    out.sort_by(|a, b| a.first.cmp(&b.first).then(b.last.cmp(&a.last)));
    out
}

/// Takt-Reparatur: Stimmen, deren Länge nicht zum Takt passt, mit der kleinsten plausiblen
/// Änderung (Punkt ergänzen/entfernen, Fähnchen/Balken ±1) korrigieren. Gleichzeitig erklingende
/// Noten der anderen, stimmigen Stimmen geben die Einsätze vor; geändert wird nur, wenn genau eine
/// Lösung klar am besten passt.
/// Alte Drucke (Choräle, Gesangbücher) setzen oft nur wenige Taktstriche – etwa Mensurstriche am
/// Zeilenende oder zwischen den Notenzeilen. Ein „Takt“ aus mehreren Takten wird dann an den
/// Stellen geteilt, an denen alle Stimmen zugleich eine volle Taktlänge erreichen (Taktlänge aus
/// C/¢, sonst aus den übrigen Takten der Seite). Liegt eine Note über der Grenze, bleibt der Takt
/// dort ungeteilt.
pub fn split_unbarred(page: &mut PageMusic, il: f64) {
    let symbol = page.systems.iter().find_map(|s| s.time_symbol);
    if std::env::var("OMR_SPLIT").is_ok() {
        eprintln!("Taktzeichen {symbol:?}");
    }
    let printed = page.systems.iter().flat_map(|s| &s.measures).any(|m| m.meter.is_some());
    let len = match symbol {
        Some(_) => 4.0,
        None => {
            // übliche Länge der vorhandenen Takte (nur wenn genug Takte gleich lang sind)
            let mut counts: HashMap<i64, usize> = HashMap::new();
            for m in page.systems.iter().flat_map(|s| &s.measures) {
                let d = m.durations().into_iter().fold(0.0, f64::max);
                if d > 0.0 {
                    *counts.entry((d * 4.0).round() as i64).or_default() += 1;
                }
            }
            match counts.iter().max_by_key(|(&k, &v)| (v, -k)) {
                Some((&q, &n)) if n >= 4 && q >= 8 => q as f64 / 4.0,
                _ if printed => f64::MAX,
                _ => return,
            }
        }
    };
    for sys in page.systems.iter_mut() {
        let mut out: Vec<MeasureMusic> = Vec::new();
        let before = sys.measures.len();
        for m in std::mem::take(&mut sys.measures) {
            let total = m.durations().into_iter().fold(0.0, f64::max);
            let len = m.meter.map_or(len, meter_len);
            if total < 1.9 * len {
                out.push(m);
                continue;
            }
            // je Stimme: Einsätze (Zeit, x, Dauer)
            let mut voices: Vec<Vec<(f64, f64, f64)>> = Vec::new();
            for ev in &m.staves {
                for v in [1u8, 2] {
                    let mut evs: Vec<&Event> = ev.iter().filter(|e| e.voice.max(1) == v).collect();
                    if evs.is_empty() {
                        continue;
                    }
                    evs.sort_by(|a, b| a.x.total_cmp(&b.x));
                    let mut t = 0.0;
                    let mut on = Vec::new();
                    for e in evs {
                        on.push((t, e.x, e.dur));
                        t += e.dur;
                    }
                    voices.push(on);
                }
            }
            let dbg = std::env::var("OMR_SPLIT").is_ok();
            if dbg {
                eprintln!("Takt {:.0}..{:.0} Länge {total} (Takt {len}), Stimmen {:?}", m.left, m.right, voices.iter().map(|v| v.iter().map(|e| e.2).sum::<f64>()).collect::<Vec<_>>());
            }
            // nur Stimmen mit der häufigsten Gesamtlänge zählen (eine falsch erkannte Stimme soll
            // die Teilung nicht verhindern)
            let mut tc: HashMap<i64, usize> = HashMap::new();
            for v in &voices {
                *tc.entry((v.iter().map(|e| e.2).sum::<f64>() * 4.0).round() as i64).or_default() += 1;
            }
            let (mode, mode_n) = tc.iter().map(|(&k, &n)| (k, n)).max_by_key(|&(k, n)| (n, k)).unwrap_or((0, 0));
            if mode_n >= 2 && (mode as f64 / 4.0) >= 1.9 * len {
                voices.retain(|v| ((v.iter().map(|e| e.2).sum::<f64>() * 4.0).round() as i64) == mode);
            }
            let total = if mode_n >= 2 { (mode as f64 / 4.0).max(1.9 * len) } else { total };
            let mut cuts: Vec<f64> = Vec::new();
            let mut k = 1.0;
            while k * len < total - 0.01 {
                let t = k * len;
                k += 1.0;
                // erlaubter Bereich für den Taktstrich: hinter allen früheren, vor allen späteren Einsätzen
                let (mut lo, mut hi) = (m.left, m.right);
                let mut with_boundary = 0;
                let mut crossing = false;
                for on in &voices {
                    let end: f64 = on.last().map(|e| e.0 + e.2).unwrap_or(0.0);
                    if end < t - 0.01 {
                        continue; // Stimme zu kurz (Fehler) – zählt hier nicht
                    }
                    if on.iter().any(|&(a, _, d)| a < t - 0.01 && a + d > t + 0.01) {
                        crossing = true;
                        break;
                    }
                    if on.iter().any(|&(a, _, _)| (a - t).abs() < 0.01) {
                        with_boundary += 1;
                    }
                    for &(a, x, _) in on {
                        if a < t - 0.01 {
                            lo = lo.max(x);
                        } else {
                            hi = hi.min(x);
                        }
                    }
                }
                if dbg {
                    eprintln!("  t={t}: Grenze in {with_boundary}/{} Stimmen, über die Grenze {crossing}, Bereich {lo:.0}..{hi:.0}", voices.len());
                }
                if crossing || with_boundary < voices.len().max(1) || hi - lo < 0.5 * il {
                    continue;
                }
                cuts.push((hi - 0.45 * (hi - lo).min(2.0 * il)).max(lo + 0.4 * il));
            }
            if cuts.is_empty() {
                out.push(m);
                continue;
            }
            let mut bounds = vec![m.left];
            bounds.extend(cuts.iter().copied());
            bounds.push(m.right);
            let n = bounds.len() - 1;
            for (i, w) in bounds.windows(2).enumerate() {
                let (l, r) = (w[0], w[1]);
                let staves = m.staves.iter().map(|ev| ev.iter().filter(|e| e.x >= l && e.x < r).cloned().collect()).collect();
                let first = i == 0;
                let last = i + 1 == n;
                let marks = m.marks.iter().copied().filter(|mk| match *mk {
                    "rep_start" | "segno" => first,
                    "rep_end" | "fine" | "dc" | "ds" | "tocoda" => last,
                    _ => first,
                }).collect();
                out.push(MeasureMusic {
                    meter: m.meter,
                    left: l,
                    right: r,
                    staves,
                    graces: m.graces.iter().map(|g| g.iter().filter(|e| e.x >= l && e.x < r).cloned().collect()).collect(),
                    marks,
                    ending: if first { m.ending } else { None },
                    bar_right: if last { m.bar_right } else { None },
                    words: if first { m.words.clone() } else { vec![] },
                    dynamics: m.dynamics.iter().filter(|d| d.1 >= l && d.1 < r).cloned().collect(),
                });
            }
        }
        // Vorzeichen gelten nur bis zum Taktende – auch bis zu dem, das hier erst dazugekommen ist
        if out.len() != before {
            for (j, _) in sys.keys.iter().enumerate() {
                for m in out.iter_mut() {
                    let key = sys.key_changes.iter().rev().find(|c| c.0 <= m.left + il).map_or(sys.keys[j], |c| c.1);
                    let (Some(ev), gr) = (m.staves.get_mut(j), m.graces.get_mut(j)) else { continue };
                    let mut all: Vec<&mut Event> = ev.iter_mut().chain(gr.into_iter().flatten()).collect();
                    all.sort_by(|a, b| a.x.total_cmp(&b.x));
                    let mut acc: HashMap<i32, i32> = HashMap::new();
                    for e in all {
                        if let EventKind::Note { pitches, .. } = &mut e.kind {
                            for p in pitches.iter_mut() {
                                if p.own {
                                    acc.insert(p.diatonic, p.alter);
                                } else {
                                    p.alter = acc.get(&p.diatonic).copied().unwrap_or_else(|| key_alter(key, p.diatonic.rem_euclid(7)));
                                }
                            }
                        }
                    }
                }
            }
        }
        sys.measures = out;
    }
}

/// Stimmen, die auch nach der Reparatur nicht aufgehen, nach den Einsätzen der stimmigen Stimmen
/// ausrichten: Noten, die untereinander stehen, klingen gleichzeitig (Lücke statt Aufrücken), und
/// Noten, die eine laufende Note überlappen, kommen in die zweite Stimme.
fn align_voices(staves: &mut [Vec<Event>], bar: f64, il: f64) {
    let total = |ev: &[Event], v: u8| -> f64 { ev.iter().filter(|e| e.voice.max(1) == v).map(|e| e.gap + e.dur).sum() };
    let mut refs: Vec<(f64, f64)> = Vec::new();
    for ev in staves.iter() {
        for v in [1u8, 2] {
            if (total(ev, v) - bar).abs() < 1e-6 {
                let mut on = 0.0;
                for e in ev.iter().filter(|e| e.voice.max(1) == v) {
                    on += e.gap;
                    refs.push((e.x, on));
                    on += e.dur;
                }
            }
        }
    }
    // Ganztaktpausen stehen in der Taktmitte und taugen nicht als Bezug
    if refs.len() < 2 {
        return;
    }
    let anchor = |x: f64| refs.iter().filter(|r| (r.0 - x).abs() < 0.6 * il).min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs())).map(|r| r.1);
    for ev in staves.iter_mut() {
        let has2 = ev.iter().any(|e| e.voice == 2);
        for v in [1u8, 2] {
            let t = total(ev, v);
            if t == 0.0 || (t - bar).abs() < 1e-6 {
                continue;
            }
            let idx: Vec<usize> = (0..ev.len()).filter(|&i| ev[i].voice.max(1) == v).collect();
            let mut end = [0.0f64; 2];
            let mut plan: Vec<(usize, u8, f64)> = Vec::new();
            let mut ok = true;
            let mut prev: Option<(usize, f64)> = None; // letzte Note der ersten Spur, unter einem Bezugspunkt
            for &i in &idx {
                let at = anchor(ev[i].x);
                let on = at.unwrap_or(end[0]);
                // vorige Note wohl nur zu lang gelesen (Punkt, Fähnchen): lieber nichts ändern
                if let (Some((p, start)), true) = (prev, on < end[0] - 1e-6) {
                    let d = on - start;
                    if d > 0.0 && !ev[p].fixed && [0.5, 2.0 / 3.0].iter().any(|f| (ev[p].dur * f - d).abs() < 1e-6) {
                        ok = false;
                        break;
                    }
                }
                // Stimme, in der die Note noch Platz hat
                let lane = if on >= end[0] - 1e-6 {
                    0
                } else if !has2 && on >= end[1] - 1e-6 {
                    1
                } else {
                    ok = false;
                    break;
                };
                if lane == 0 {
                    prev = at.map(|a| (i, a));
                }
                plan.push((i, lane as u8, on - end[lane]));
                end[lane] = on + ev[i].dur;
            }
            let second = plan.iter().filter(|p| p.1 == 1).count();
            if !ok || second == 1 && plan.len() < 6 || end[0].max(end[1]) > bar + 1e-6 || plan.iter().all(|p| p.1 == 0 && p.2 < 1e-6) {
                continue;
            }
            for (i, lane, gap) in plan {
                ev[i].gap = if gap < 1e-6 { 0.0 } else { gap };
                if lane == 1 {
                    ev[i].voice = 2;
                }
            }
        }
        ev.sort_by(|a, b| a.voice.max(1).cmp(&b.voice.max(1)).then(a.x.total_cmp(&b.x)));
    }
}

/// Triolen ohne erkannte Ziffer: Eine zu volle Stimme (`ev`: x, Dauer, Note?) geht genau auf, wenn
/// bestimmte Dreiergruppen (Beginn auf der Zählzeit) im Raum von zweien stehen, und die Einsätze passen
/// zu den Bezugspunkten `refs` der übrigen Stimmen. → (erstes Ereignis, Anzahl) je Triole.
fn find_triplets(ev: &[(f64, f64, bool)], target: f64, refs: &[(f64, f64)], il: f64) -> Option<Vec<(usize, usize)>> {
    struct Search<'a> {
        ev: &'a [(f64, f64, bool)],
        rest: Vec<f64>,
        target: f64,
        refs: &'a [(f64, f64)],
        il: f64,
        cur: Vec<(usize, usize)>,
        best: Option<(f64, Vec<(usize, usize)>)>,
        steps: usize,
    }
    impl Search<'_> {
        fn bad(&self, i: usize, on: f64) -> f64 {
            let mut near = self.refs.iter().filter(|r| (r.0 - self.ev[i].0).abs() < 0.5 * self.il).peekable();
            if near.peek().is_some() && !near.any(|r| (r.1 - on).abs() < 1e-6) { 1.0 } else { 0.0 }
        }
        fn go(&mut self, i: usize, on: f64, cost: f64) {
            self.steps += 1;
            if self.steps > 200_000 || self.best.as_ref().is_some_and(|b| cost >= b.0) {
                return;
            }
            if i == self.ev.len() {
                if (on - self.target).abs() < 1e-6 && !self.cur.is_empty() {
                    self.best = Some((cost, self.cur.clone()));
                }
                return;
            }
            // selbst mit Triolen überall bleibt der Rest zu lang, oder er ist schon zu kurz
            if on + self.rest[i] / 1.5 > self.target + 1e-6 || on + self.rest[i] < self.target - 1e-6 {
                return;
            }
            let here = cost + self.bad(i, on);
            for n in [3usize, 2] {
                let Some(g) = self.ev.get(i..i + n) else { continue };
                let sum: f64 = g.iter().map(|e| e.1).sum();
                let unit = sum / 3.0;
                let even = n == 3 && g.iter().all(|e| (e.1 - unit).abs() < 1e-6);
                let pair = n == 2 && ((g[0].1 - 2.0 * g[1].1).abs() < 1e-6 || (g[1].1 - 2.0 * g[0].1).abs() < 1e-6);
                let len = 2.0 * unit;
                let on_beat = (on / len - (on / len).round()).abs() < 1e-6;
                if !(even || pair) || ![0.125, 0.25, 0.5, 1.0].contains(&unit) || !on_beat || !g.iter().any(|e| e.2) {
                    continue;
                }
                let mut c = here + if pair { 0.7 } else { 0.1 } + if unit > 0.9 { 0.5 } else { 0.0 };
                let mut o = on;
                for (k, e) in g.iter().enumerate() {
                    if k > 0 {
                        c += self.bad(i + k, o);
                    }
                    o += e.1 / 1.5;
                }
                self.cur.push((i, n));
                self.go(i + n, o, c);
                self.cur.pop();
            }
            self.go(i + 1, on + self.ev[i].1, here);
        }
    }
    let mut rest = vec![0.0; ev.len() + 1];
    for i in (0..ev.len()).rev() {
        rest[i] = rest[i + 1] + ev[i].1;
    }
    let mut s = Search { ev, rest, target, refs, il, cur: vec![], best: None, steps: 0 };
    s.go(0, 0.0, 0.0);
    let (cost, groups) = s.best?;
    // höchstens ein Einsatz neben den übrigen Stimmen; einzelne gemischte Gruppen nur mit Beleg
    let max = 0.1 * groups.len() as f64 + if groups.len() > 1 { 1.5 } else { 0.9 };
    (cost <= max).then_some(groups)
}

pub fn repair_rhythm(page: &mut PageMusic, il: f64) {
    let read = page.clone();
    repair_streams(page, il);
    solve_measures(page, &read, il);
}

/// Ereignisse eines Takts mit ihren möglichen Lesarten für den Taktlöser.
fn inputs(src: &MeasureMusic, len: f64, il: f64) -> (Vec<(usize, usize)>, Vec<crate::takt::In>) {
    use crate::takt::{In, Q};
    let _ = il;
    let mut at: Vec<(usize, usize)> = Vec::new();
    let mut evs: Vec<In> = Vec::new();
    for (j, ev) in src.staves.iter().enumerate() {
        for (i, e) in ev.iter().enumerate() {
            let d = (e.dur * Q as f64).round() as i32;
            let rest = matches!(e.kind, EventKind::Rest);
            let more = if rest { 0.3 } else { 0.0 };
            let mut alt = vec![(d * 2, 1.0 + more), (d / 2, 1.0 + more)];
            if d % 9 == 0 && (d / 9).count_ones() == 1 {
                alt.push((d * 2 / 3, 1.2 + more));
                alt.push((d / 3, 1.6 + more));
            } else {
                alt.push((d * 3 / 2, if e.dot_hint { 0.3 } else { 1.2 } + more));
            }
            // Ganztaktpause: so lang wie der Takt
            if rest && d >= 4 * Q && src.staves[j].len() == 1 {
                alt.push(((len * Q as f64).round() as i32, 0.0));
            }
            alt.retain(|a| a.0 >= 12);
            // Zweiunddreißigstel und punktierte Sechzehntel sind selten
            for a in alt.iter_mut().filter(|a| a.0 < 24 || a.0 == 36) {
                a.1 += 0.6;
            }
            at.push((j, i));
            // die Ganztaktpause steht in der Taktmitte
            let x = if rest && src.staves[j].len() == 1 { f64::MIN / 4.0 } else { e.x };
            evs.push(In { staff: j, x, dur: d, voice: e.voice.max(1), alt, tri_hint: e.tri, rest, fixed: e.fixed });
        }
    }
    let first = evs.iter().map(|e| e.x).filter(|x| *x > f64::MIN / 8.0).fold(f64::MAX, f64::min);
    for e in evs.iter_mut().filter(|e| e.x < f64::MIN / 8.0) {
        e.x = first;
    }
    (at, evs)
}

/// Takte, die nach der einfachen Reparatur noch nicht aufgehen, als Ganzes lösen (`takt.rs`), ausgehend
/// von den gelesenen Werten.
fn solve_measures(page: &mut PageMusic, read: &PageMusic, il: f64) {
    use crate::takt::{solve, Q};
    if std::env::var("OMR_TAKT").as_deref() == Ok("0") {
        return;
    }
    let dbg = std::env::var("OMR_TAKT").as_deref() == Ok("2");
    let limit: f32 = std::env::var("OMR_TAKT_MAX").ok().and_then(|v| v.parse().ok()).unwrap_or(0.25);
    let ends = |ev: &[Event], v: u8| -> f64 { ev.iter().filter(|e| e.voice.max(1) == v).map(|e| e.gap + e.dur).sum() };
    // Taktlänge: häufigste Summe nach der Reparatur
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for ev in page.systems.iter().flat_map(|s| &s.measures).flat_map(|m| &m.staves) {
        let t = ends(ev, 1);
        if t > 0.0 {
            *counts.entry((t * 8.0).round() as i64).or_default() += 1;
        }
    }
    let common = |k: i64| [32i64, 24, 16, 48, 64, 12, 40].contains(&k);
    let all: usize = counts.values().sum();
    let Some((&k0, &n0)) = counts.iter().max_by_key(|(k, n)| (**n, common(**k), -**k)) else { return };
    let mut len = k0 as f64 / 8.0;
    // keine klare Mehrheit: die Taktlänge nehmen, mit der alle Takte zusammen am besten aufgehen
    if n0 * 10 < all * 6 {
        let ms: Vec<&MeasureMusic> = read.systems.iter().flat_map(|s| &s.measures).filter(|m| m.staves.iter().any(|e| !e.is_empty())).take(12).collect();
        let mut tryl: Vec<f64> = counts.iter().filter(|(_, n)| **n * 4 >= n0).map(|(k, _)| *k as f64 / 8.0).chain([2.0, 3.0, 4.0]).filter(|l| *l >= 1.5 && *l <= 8.0 && (*l * 2.0).fract() == 0.0).collect();
        tryl.sort_by(f64::total_cmp);
        tryl.dedup();
        let score = |l: f64| -> f32 {
            ms.iter()
                .map(|m| {
                    let (_, evs) = inputs(m, l, il);
                    let cap = 1.0 + 0.45 * evs.len() as f32;
                    solve(&evs, m.staves.len(), (l * Q as f64).round() as i32, 0.6 * il).map_or(cap, |r| r.0.min(cap))
                })
                .sum::<f32>()
                + if common((l * 8.0) as i64) { 0.0 } else { 0.8 }
        };
        let mut best = (score(len), len);
        for l in tryl {
            let s = score(l);
            if s < best.0 - 0.5 {
                best = (s, l);
            }
        }
        if dbg {
            eprintln!("Taktlöser: Länge {len} → {} ({:.1})", best.1, best.0);
        }
        len = best.1;
    }
    let page_len = len;
    own_meters(page, page_len);
    // passt der Takt schon? Alle Stimmen gleich lang und Untereinanderstehendes gleichzeitig
    let consistent = |m: &MeasureMusic, len: f64| -> bool {
        let mut on: Vec<(f64, f64)> = Vec::new();
        for ev in &m.staves {
            if !ev.is_empty() && (ends(ev, 1) - len).abs() > 1e-6 {
                return false;
            }
            for v in [1u8, 2] {
                let mut t = 0.0;
                for e in ev.iter().filter(|e| e.voice.max(1) == v) {
                    t += e.gap;
                    if !(matches!(e.kind, EventKind::Rest) && e.dur >= 0.99 * len) {
                        on.push((e.x, t));
                    }
                    t += e.dur;
                }
            }
        }
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        on.windows(2).all(|w| if w[1].0 - w[0].0 < 0.45 * il { (w[1].1 - w[0].1).abs() < 0.05 } else { w[1].0 - w[0].0 < 0.9 * il || w[1].1 > w[0].1 - 0.01 && (w[1].0 - w[0].0 < 2.0 * il || w[1].1 > w[0].1 + 0.01) })
    };
    let nsys = page.systems.len();
    for si in 0..nsys {
        let sys_len = page.systems[si].meter.map_or(page_len, meter_len);
        let nm = page.systems[si].measures.len();
        for mi in 0..nm {
            let m = &page.systems[si].measures[mi];
            let len = m.meter.map_or(sys_len, meter_len);
            let digits = src_has_digits(&read.systems[si].measures[mi]) && !m.staves.iter().flatten().any(|e| e.tuplet > 0);
            if m.staves.iter().all(|e| e.is_empty()) || consistent(m, len) && !digits {
                continue;
            }
            // steht Späteres nicht auf demselben Einsatz wie Früheres?
            let ordered = m.staves.iter().all(|ev| {
                let mut on: Vec<(f64, f64)> = Vec::new();
                for v in [1u8, 2] {
                    let mut t = 0.0;
                    for e in ev.iter().filter(|e| e.voice.max(1) == v) {
                        t += e.gap;
                        on.push((e.x, t));
                        t += e.dur;
                    }
                }
                on.sort_by(|a, b| a.0.total_cmp(&b.0));
                on.windows(2).all(|w| w[1].0 - w[0].0 < 2.0 * il || w[1].1 > w[0].1 + 0.01)
            });
            // jede Zeile für sich vollständig: so lassen
            let full = m.staves.iter().filter(|e| !e.is_empty()).all(|e| (ends(e, 1) - len).abs() < 1e-6);
            if full && !digits && ordered {
                continue;
            }
            // Auftakt, Schlusstakt, Teiltakt am Zeilenrand: in sich stimmig genügt
            let own = m.staves.iter().filter(|e| !e.is_empty()).map(|e| ends(e, 1)).fold(0.0, f64::max);
            // Taktwechsel: mehrere Zeilen sind unabhängig voneinander gleich lang gelesen worden. (Genau
            // anderthalbmal so lang sind meist Triolen ohne Ziffer.)
            let many = m.meter.is_none() && m.staves.iter().filter(|e| e.len() > 1).count() >= 2 && (own / len - 1.5).abs() > 1e-6 && (own * 2.0).fract() == 0.0;
            if (own < len || many) && consistent(m, own) && !digits {
                continue;
            }
            let src = &read.systems[si].measures[mi];
            let (at, evs) = inputs(src, len, il);
            let target = (len * Q as f64).round() as i32;
            let most = 1.0 + limit * evs.len() as f32;
            let mut found = solve(&evs, src.staves.len(), target, 0.6 * il);
            // am Zeilenrand darf der Takt kürzer sein (Auftakt, Schluss, Wiederholung, geteilter Takt)
            if (mi == 0 || mi + 1 == nm) && found.as_ref().is_none_or(|f| f.0 > most) {
                for t in (1..).map(|k| target - k * Q / 2).take_while(|t| *t >= Q / 2) {
                    if let Some((c, o)) = solve(&evs, src.staves.len(), t, 0.6 * il) {
                        let c = c + 0.8;
                        if c <= most && found.as_ref().is_none_or(|f| c < f.0) {
                            found = Some((c, o));
                        }
                    }
                }
            }
            let Some((cost, out)) = found else {
                if dbg {
                    eprintln!("Taktlöser System {si} Takt {mi}: keine Lösung ({} Noten)", evs.len());
                }
                continue;
            };
            if dbg {
                eprintln!("Taktlöser System {si} Takt {mi}: {} Noten, Kosten {cost:.2}", evs.len());
            }
            if cost > most {
                continue;
            }
            let mut staves = src.staves.clone();
            for (&(j, i), o) in at.iter().zip(&out) {
                let e = &mut staves[j][i];
                e.dur = if o.drop { -1.0 } else { o.dur as f64 / Q as f64 };
                e.voice = o.voice;
                e.tuplet = if o.tri { 2 } else { 0 };
                e.gap = o.on as f64 / Q as f64; // zunächst der Einsatz
            }
            for ev in staves.iter_mut() {
                ev.retain(|e| e.dur >= 0.0);
                let two = ev.iter().any(|e| e.voice == 2);
                ev.sort_by(|a, b| a.voice.cmp(&b.voice).then(a.gap.total_cmp(&b.gap)));
                // gleicher Einsatz in derselben Stimme: ein Akkord
                let mut i = 1;
                while i < ev.len() {
                    if ev[i].voice == ev[i - 1].voice && (ev[i].gap - ev[i - 1].gap).abs() < 1e-6 {
                        let o = ev.remove(i);
                        let e = &mut ev[i - 1];
                        if let (EventKind::Note { pitches, conf }, EventKind::Note { pitches: p2, conf: c2 }) = (&mut e.kind, o.kind) {
                            for p in p2 {
                                if !pitches.iter().any(|q| q.diatonic == p.diatonic) {
                                    pitches.push(p);
                                }
                            }
                            pitches.sort_by_key(|p| p.diatonic);
                            *conf = conf.min(c2);
                        }
                    } else {
                        i += 1;
                    }
                }
                let (mut v, mut t, mut open) = (0u8, 0.0, false);
                let n = ev.len();
                for i in 0..n {
                    if ev[i].voice != v {
                        (v, t, open) = (ev[i].voice, 0.0, false);
                    }
                    let on = ev[i].gap;
                    ev[i].gap = if on - t > 1e-6 { on - t } else { 0.0 };
                    t = on + ev[i].dur;
                    if ev[i].tuplet > 0 {
                        // Gruppe endet, wenn die Zeit wieder auf dem geraden Raster liegt
                        let ticks = (t * Q as f64).round() as i32;
                        let end = ticks % 12 == 0 || i + 1 == n || ev[i + 1].tuplet == 0 || ev[i + 1].voice != v;
                        ev[i].tuplet = if !open { 1 } else if end { 3 } else { 2 };
                        open = !(open && end);
                    }
                }
                if !two {
                    ev.iter_mut().for_each(|e| e.voice = e.voice.max(1));
                }
            }
            page.systems[si].measures[mi].staves = staves;
        }
    }
}

/// Taktlänge in Vierteln
pub fn meter_len((b, t): (u32, u32)) -> f64 {
    b as f64 * 4.0 / t.max(1) as f64
}

/// Gedruckte Taktangaben den Takten zuordnen: Sie stehen vor der ersten Note des Takts und gelten, bis eine
/// andere kommt. Uneinige Zeilen eines Systems stimmen ab.
fn printed_meters(page: &mut PageMusic, sym: &PageSymbols, il: f64) {
    if std::env::var("OMR_METER").as_deref() == Ok("0") {
        return;
    }
    let mut now: Option<(u32, u32)> = None;
    let mut late = None;
    for sys in page.systems.iter_mut() {
        let seen: Vec<&crate::ziffern::Meter> = sym.meters.iter().filter(|m| sys.staves.contains(&m.staff)).collect();
        let end = sys.measures.last().map_or(f64::MAX, |m| m.right - 0.5 * il);
        for m in sys.measures.iter_mut() {
            let first = m.staves.iter().flatten().map(|e| e.x).fold(m.right, f64::min);
            let vote = |a: f64, b: f64| -> Option<(u32, u32)> {
                let here: Vec<(u32, u32)> = seen.iter().filter(|s| s.x >= a && s.x < b).map(|s| s.time).collect();
                here.iter().copied().max_by_key(|t| here.iter().filter(|o| *o == t).count())
            };
            let empty = m.staves.iter().all(|e| e.is_empty());
            if !empty {
                now = vote(m.left - 0.5 * il, first).or(late.take()).or(now);
                late = None;
            }
            m.meter = now;
            // mitten im Takt: davor ist ein Taktstrich übersehen worden, gilt ab dem nächsten
            if !empty {
                late = vote(first, m.right - 0.5 * il);
            }
        }
        // am Zeilenende angekündigt: gilt ab der nächsten Zeile
        if let Some(m) = seen.iter().find(|s| s.x >= end) {
            late = Some(m.time);
        }
    }
}

/// Taktangaben über den Seitenwechsel mitnehmen, wenn die Takte der nächsten Seite dazu passen.
pub fn carry_meters(pages: &mut [PageMusic]) {
    let mut now: Option<(u32, u32)> = None;
    for p in pages.iter_mut() {
        if let Some(t) = now {
            let open: Vec<Option<f64>> = p.systems.iter().flat_map(|s| &s.measures).take_while(|m| m.meter.is_none()).map(|m| m.durations().first().copied().filter(|d| *d > 0.0)).collect();
            let full = open.iter().flatten().count();
            let fits = open.iter().flatten().filter(|d| (**d - meter_len(t)).abs() < 0.01).count();
            if fits * 2 >= full {
                for m in p.systems.iter_mut().flat_map(|s| s.measures.iter_mut()).take(open.len()) {
                    m.meter = now;
                }
            }
        }
        if let Some(m) = p.systems.iter().flat_map(|s| &s.measures).rev().find(|m| m.meter.is_some()) {
            now = m.meter;
        }
    }
}

/// Taktwechsel: Systeme, deren Takte in sich einig, aber anders lang sind als die der Seite. Ein einzelnes
/// System braucht dafür deutlich mehr Belege als mehrere hintereinander.
fn own_meters(page: &mut PageMusic, page_len: f64) {
    let own: Vec<Option<(f64, bool)>> = page
        .systems
        .iter()
        .map(|s| {
            if s.measures.iter().any(|m| m.meter.is_some()) {
                return None;
            }
            let mut c: HashMap<i64, usize> = HashMap::new();
            for ev in s.measures.iter().flat_map(|m| &m.staves).filter(|e| !e.is_empty()) {
                let d: f64 = ev.iter().filter(|e| e.voice.max(1) == 1).map(|e| e.gap + e.dur).sum();
                *c.entry((d * 8.0).round() as i64).or_default() += 1;
            }
            let all: usize = c.values().sum();
            let (k, n) = c.into_iter().max_by_key(|x| (x.1, -x.0))?;
            let l = k as f64 / 8.0;
            let known = [1.5, 2.0, 3.0, 4.0, 4.5, 6.0].contains(&l);
            if !known || (l - page_len).abs() < 1e-6 || s.measures.len() < 2 || n * 10 < all * 6 || n < 4 {
                return None;
            }
            Some((l, n >= 6 && n * 10 >= all * 8 && s.measures.len() >= 3))
        })
        .collect();
    for i in 0..own.len() {
        let Some((l, sure)) = own[i] else { continue };
        let near = [i.wrapping_sub(1), i + 1].iter().any(|&j| own.get(j).copied().flatten().is_some_and(|o| o.0 == l));
        if near || sure {
            page.systems[i].meter = Some(match l {
                1.5 => (3, 8),
                2.0 => (2, 4),
                3.0 => (3, 4),
                4.5 => (9, 8),
                6.0 => (6, 4),
                _ => (4, 4),
            });
        }
    }
}

fn src_has_digits(m: &MeasureMusic) -> bool {
    m.staves.iter().flatten().any(|e| e.tri)
}

fn repair_streams(page: &mut PageMusic, il: f64) {
    const VALID: [f64; 11] = [0.25, 0.375, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0];
    let valid = |d: f64| VALID.iter().any(|v| (v - d).abs() < 1e-6);
    let dotted = |d: f64| VALID.iter().any(|v| (v * 1.5 - d).abs() < 1e-6) && ![1.0, 2.0, 4.0, 8.0, 0.5, 0.25].contains(&d);
    let edits = |e: &Event| -> Vec<(f64, f64)> {
        if e.fixed {
            return vec![];
        }
        let d = e.dur;
        let rest = matches!(e.kind, EventKind::Rest { .. });
        let extra = if rest { 0.4 } else { 0.0 };
        let mut out = Vec::new();
        if dotted(d) {
            out.push((d / 1.5, 1.5 + extra));
        } else {
            out.push((d * 1.5, if e.dot_hint { 0.3 } else { 1.4 } + extra));
        }
        out.push((d * 2.0, 1.0 + extra));
        out.push((d / 2.0, 1.0 + extra));
        out.retain(|(n, _)| valid(*n));
        out
    };
    // übliche Taktlänge der Seite
    let total = |ev: &[Event], v: u8| -> f64 { ev.iter().filter(|e| e.voice.max(1) == v).map(|e| e.dur).sum() };
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for sys in &page.systems {
        for m in &sys.measures {
            for ev in &m.staves {
                for v in [1u8, 2] {
                    let t = total(ev, v);
                    if t > 0.0 {
                        *counts.entry((t * 4.0).round() as i64).or_default() += 1;
                    }
                }
            }
        }
    }
    // bei Gleichstand: übliche Taktlänge vor ungewöhnlicher, kürzere vor längerer
    let common = |k: i64| [16i64, 12, 8, 24, 32, 6, 20].contains(&k);
    let Some(page_e) = counts.iter().max_by_key(|(k, n)| (**n, common(**k), -**k)).map(|(k, _)| *k as f64 / 4.0) else { return };
    // Durchlaufende Triolen: eine Zeile zählt überall anderthalbmal so viel wie die andere und
    // besteht aus lauter Dreiergruppen → die kürzere Länge ist der Takt
    let mut page_e = page_e;
    let short = page_e / 1.5;
    let n_of = |v: f64| counts.get(&((v * 4.0).round() as i64)).copied().unwrap_or(0);
    if (short * 4.0).fract() == 0.0 && n_of(short) >= 2 && n_of(short) * 5 >= n_of(page_e) * 2 {
        let (mut all, mut tri) = (0, 0);
        for ev in page.systems.iter().flat_map(|s| &s.measures).flat_map(|m| &m.staves) {
            for v in [1u8, 2] {
                if (total(ev, v) - page_e).abs() < 1e-6 {
                    all += 1;
                    let e: Vec<(f64, f64, bool)> = ev.iter().filter(|e| e.voice.max(1) == v).map(|e| (e.x, e.dur, matches!(e.kind, EventKind::Note { .. }))).collect();
                    tri += (e.len() >= 6 && find_triplets(&e, short, &[], il).is_some()) as usize;
                }
            }
        }
        if tri * 10 >= all * 7 {
            page_e = short;
        }
    }
    if std::env::var("OMR_REPAIR").is_ok() {
        eprintln!("Reparatur: Taktlänge der Seite {page_e}");
    }
    let page_all = page_e;
    for sys in &mut page.systems {
        for m in &mut sys.measures {
          let page_e = m.meter.map_or(page_all, meter_len);
          // mehrere Runden: jede reparierte Stimme liefert neue Bezugspunkte für die übrigen
          // Note über den ganzen Takt neben anderen Noten: eigene Stimme
          for ev in m.staves.iter_mut() {
              if ev.len() >= 3 && ev.iter().all(|e| e.voice != 2) {
                  let long = |e: &Event| (e.dur - page_e).abs() < 1e-6 && matches!(e.kind, EventKind::Note { .. });
                  if ev.iter().filter(|e| long(e)).count() == 1 {
                      ev.iter_mut().filter(|e| long(e)).for_each(|e| e.voice = 2);
                      ev.sort_by(|a, b| a.voice.max(1).cmp(&b.voice.max(1)).then(a.x.total_cmp(&b.x)));
                  }
              }
          }
          let mut last = false;
          for _round in 0..14 {
            let mut changed = false;
            // Ströme: (Zeile, Stimme)
            let mut streams: Vec<(usize, u8, f64)> = Vec::new();
            for (j, ev) in m.staves.iter().enumerate() {
                for v in [1u8, 2] {
                    let t = total(ev, v);
                    if t > 0.0 {
                        streams.push((j, v, t));
                    }
                }
            }
            if streams.is_empty() {
                continue;
            }
            // Taktlänge dieses Takts: Seitenwert, außer die Mehrheit ist sich auf einen kürzeren einig
            // (Auftakt, Takt über den Zeilenumbruch)
            let mut e_m = page_e;
            let mut tc: HashMap<i64, usize> = HashMap::new();
            for s in &streams {
                *tc.entry((s.2 * 4.0).round() as i64).or_default() += 1;
            }
            if let Some((k, n)) = tc.iter().max_by_key(|(_, n)| **n) {
                let t = *k as f64 / 4.0;
                if *n * 2 > streams.len() && t < page_e {
                    e_m = t;
                }
            }
            // Bezugspunkte: Einsätze der stimmigen Ströme
            let mut refs: Vec<(f64, f64)> = Vec::new();
            for &(j, v, t) in &streams {
                if (t - e_m).abs() < 1e-6 {
                    let mut on = 0.0;
                    for e in m.staves[j].iter().filter(|e| e.voice.max(1) == v) {
                        refs.push((e.x, on));
                        on += e.dur;
                    }
                }
            }
            let mismatches = |durs: &[f64], xs: &[f64]| -> usize {
                let mut on = 0.0;
                let mut bad = 0;
                for (d, x) in durs.iter().zip(xs) {
                    let near: Vec<f64> = refs.iter().filter(|r| (r.0 - x).abs() < 0.5 * il).map(|r| r.1).collect();
                    if !near.is_empty() && !near.iter().any(|r| (r - on).abs() < 1e-6) {
                        bad += 1;
                    }
                    on += d;
                }
                bad
            };
            for &(j, v, t) in &streams {
                if (t - e_m).abs() < 1e-6 {
                    continue;
                }
                let idx: Vec<usize> = m.staves[j].iter().enumerate().filter(|(_, e)| e.voice.max(1) == v).map(|(i, _)| i).collect();
                if t > e_m && !last {
                    let ev: Vec<(f64, f64, bool)> = idx.iter().map(|&i| &m.staves[j][i]).map(|e| (e.x, e.dur, e.tuplet == 0 && matches!(e.kind, EventKind::Note { .. }))).collect();
                    if let Some(starts) = find_triplets(&ev, e_m, &refs, il).filter(|g| g.len() > 1) {
                        for (a, n) in starts {
                            for (o, &i) in idx[a..a + n].iter().enumerate() {
                                let e = &mut m.staves[j][i];
                                e.dur /= 1.5;
                                e.tuplet = if o == 0 { 1 } else if o + 1 == n { 3 } else { 2 };
                            }
                        }
                        changed = true;
                        break;
                    }
                }
                if last && t > e_m {
                    let ev: Vec<(f64, f64, bool)> = idx.iter().map(|&i| &m.staves[j][i]).map(|e| (e.x, e.dur, e.tuplet == 0 && matches!(e.kind, EventKind::Note { .. }))).collect();
                    let near = |x: f64| refs.iter().any(|r| (r.0 - x).abs() < 0.5 * il);
                    if let Some(g) = find_triplets(&ev, e_m, &refs, il) {
                        // Beleg: genug Einsätze danach stehen unter Noten der stimmigen Stimmen
                        if g.len() == 1 && ev[g[0].0 + g[0].1..].iter().filter(|e| near(e.0)).count() >= 1 {
                            for (o, &i) in idx[g[0].0..g[0].0 + g[0].1].iter().enumerate() {
                                let e = &mut m.staves[j][i];
                                e.dur /= 1.5;
                                e.tuplet = if o == 0 { 1 } else if o + 1 == g[0].1 { 3 } else { 2 };
                            }
                            changed = true;
                            break;
                        }
                    }
                }
                if idx.len() > 24 || idx.iter().any(|&i| m.staves[j][i].tuplet > 0) {
                    continue;
                }
                let durs: Vec<f64> = idx.iter().map(|&i| m.staves[j][i].dur).collect();
                let xs: Vec<f64> = idx.iter().map(|&i| m.staves[j][i].x).collect();
                let mut opts: Vec<Vec<(f64, f64)>> = idx.iter().map(|&i| edits(&m.staves[j][i])).collect();
                // übliche Figuren machen eine Halbierung billig: punktierte Achtel + „Achtel“ (→ 16tel),
                // 16tel-Pause + „Achtel“ (→ 16tel) – der zweite Balken ist dort oft nur ein Stummel
                let mut figure_at: Vec<usize> = Vec::new();
                for p in 1..idx.len() {
                    let (prev, cur) = (&m.staves[j][idx[p - 1]], &m.staves[j][idx[p]]);
                    let figure = ((prev.dur - 0.75).abs() < 1e-6 && matches!(prev.kind, EventKind::Note { .. }))
                        || ((prev.dur - 0.25).abs() < 1e-6 && matches!(prev.kind, EventKind::Rest));
                    if figure && (cur.dur - 0.5).abs() < 1e-6 && matches!(cur.kind, EventKind::Note { .. }) {
                        for o in opts[p].iter_mut().filter(|(n, _)| (n - 0.25).abs() < 1e-6) {
                            o.1 = o.1.min(0.4);
                        }
                        figure_at.push(p);
                    }
                }
                let base_bad = mismatches(&durs, &xs);
                // Kandidaten: eine oder zwei Änderungen
                let mut cands: Vec<(f64, Vec<(usize, f64)>)> = Vec::new();
                let sum: f64 = durs.iter().sum();
                for a in 0..durs.len() {
                    for &(na, ca) in &opts[a] {
                        let s1 = sum - durs[a] + na;
                        if (s1 - e_m).abs() < 1e-6 {
                            cands.push((ca, vec![(a, na)]));
                        }
                        for b in a + 1..durs.len() {
                            for &(nb, cb) in &opts[b] {
                                if (s1 - durs[b] + nb - e_m).abs() < 1e-6 {
                                    cands.push((ca + cb + 0.6, vec![(a, na), (b, nb)]));
                                }
                            }
                        }
                    }
                }
                let mut scored: Vec<(f64, usize, Vec<(usize, f64)>)> = cands
                    .into_iter()
                    .map(|(c, ch)| {
                        let mut d2 = durs.clone();
                        for &(k, n) in &ch {
                            d2[k] = n;
                        }
                        let bad = mismatches(&d2, &xs);
                        (c + 2.0 * bad as f64, bad, ch)
                    })
                    .collect();
                scored.sort_by(|a, b| a.0.total_cmp(&b.0));
                let Some(best) = scored.first() else { continue };
                let clear = scored.get(1).is_none_or(|s2| s2.0 >= best.0 + 0.5);
                // Belege: genug gleichzeitige Einsätze anderer Stimmen, oder nur Punkte, die im Bild
                // als Fleck zu sehen sind
                let anchored = xs.iter().filter(|x| refs.iter().any(|r| (r.0 - **x).abs() < 0.5 * il)).count();
                let only_hinted_dots = best.2.iter().all(|&(k, n)| {
                    let e = &m.staves[j][idx[k]];
                    e.dot_hint && (n - e.dur * 1.5).abs() < 1e-6
                });
                // nur eine solche Figur zur 16tel gemacht und der Takt geht damit genau auf
                let only_figure = best.2.len() == 1 && best.2.iter().all(|&(k, n)| figure_at.contains(&k) && (n - 0.25).abs() < 1e-6) && best.1 == 0;
                let backed = (anchored >= 2 && anchored * 2 >= xs.len() && best.1 == 0) || only_hinted_dots || only_figure;
                if std::env::var("OMR_REPAIR").is_ok() {
                    eprintln!(
                        "Reparatur Zeile {j} St {v} Summe {t} Ziel {e_m}: bestes {:?} zweites {:?} verankert {anchored}/{} Fehler vorher {base_bad}",
                        scored.first().map(|s| (s.0, s.1, s.2.clone())),
                        scored.get(1).map(|s| (s.0, s.1, s.2.clone())),
                        xs.len()
                    );
                }
                if clear && backed && best.1 <= base_bad && best.0 <= 3.5 {
                    for &(k, n) in &best.2 {
                        m.staves[j][idx[k]].dur = n;
                    }
                    changed = true;
                    break; // Bezugspunkte neu bestimmen
                }
            }
            if !changed {
                // eine einzelne Triole erst, wenn kein Lesefehler den Takt erklärt
                if last {
                    break;
                }
                last = true;
            }
          }
          align_voices(&mut m.staves, page_e, il);
        }
    }
}

/// Bögen an die Noten hängen: Haltebogen bei gleicher Tonhöhe, sonst Bindebogen.
fn attach_arcs(page: &mut PageMusic, sym: &PageSymbols, il: f64) {
    // Ereignis zu einem Kopf finden
    let find = |page: &PageMusic, h: usize| -> Option<(usize, usize, usize, usize)> {
        let head = &sym.heads[h];
        for (si, sys) in page.systems.iter().enumerate() {
            let Some(j) = sys.staves.iter().position(|&k| k == head.staff) else { continue };
            for (mi, m) in sys.measures.iter().enumerate() {
                if head.x < m.left - 0.5 * il || head.x > m.right + 0.5 * il {
                    continue;
                }
                let best = m.staves[j]
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| matches!(e.kind, EventKind::Note { .. }) && (e.x - head.x).abs() < 0.6 * il)
                    .min_by(|a, b| (a.1.x - head.x).abs().total_cmp(&(b.1.x - head.x).abs()))
                    .map(|(i, _)| i);
                if let Some(ei) = best {
                    return Some((si, mi, j, ei));
                }
            }
        }
        None
    };
    let diat = |page: &PageMusic, at: (usize, usize, usize, usize), h: usize| -> i32 {
        let sys = &page.systems[at.0];
        bottom_line(sys.clef_at(at.2, sym.heads[h].x)) + sys.shift_at(at.2, sym.heads[h].x) + sym.heads[h].steps
    };
    let mut counter: HashMap<usize, u8> = HashMap::new();
    for c in &sym.curves {
        let a = c.left.and_then(|h| find(page, h).map(|e| (e, h)));
        let b = c.right.and_then(|h| find(page, h).map(|e| (e, h)));
        if a.is_none() && b.is_none() {
            continue;
        }
        let tie = match (&a, &b) {
            (Some((ea, ha)), Some((eb, hb))) => ea.2 == eb.2 && sym.heads[*ha].staff == sym.heads[*hb].staff && sym.heads[*ha].steps == sym.heads[*hb].steps && ea != eb,
            // über den Zeilenrand: Haltebogen, wenn der Bogen flach und kurz ist
            _ => c.x1 - c.x0 < 4.0 * il,
        };
        if let (Some((ea, _)), Some((eb, _))) = (&a, &b) {
            if ea == eb {
                continue;
            }
        }
        let staff = c.left.or(c.right).map(|h| sym.heads[h].staff).unwrap_or(0);
        let number = if tie {
            1
        } else {
            let n = counter.entry(staff).or_insert(0);
            *n = *n % 6 + 1;
            *n
        };
        for (end, start) in [(a, true), (b, false)] {
            if let Some((at, h)) = end {
                let d = diat(page, at, h);
                let e = &mut page.systems[at.0].measures[at.1].staves[at.2][at.3];
                if !e.arcs.iter().any(|x| x.tie == tie && x.start == start && (!tie || x.diatonic == d)) {
                    e.arcs.push(Arc { tie, start, number, diatonic: d, above: c.above });
                }
            }
        }
    }
    carry_ties(page);
}

/// Ein Haltebogen über den Taktstrich trägt das Vorzeichen mit: Die gehaltene Note klingt weiter wie vorher,
/// auch wenn im neuen Takt kein Zeichen davor steht. Spätere Noten im Takt richten sich wieder nach der Tonart.
fn carry_ties(page: &mut PageMusic) {
    let voices = page.systems.iter().map(|s| s.staves.len()).max().unwrap_or(0);
    for j in 0..voices {
        // (Tonstufe, Versetzung) aller Noten, an denen am Taktende ein Haltebogen beginnt
        let mut open: Vec<(i32, i32)> = vec![];
        for sys in page.systems.iter_mut() {
            for m in sys.measures.iter_mut() {
                let Some(ev) = m.staves.get_mut(j) else {
                    open.clear();
                    continue;
                };
                for v in [1u8, 2] {
                    let Some(e) = ev.iter_mut().filter(|e| e.voice == v).find(|e| e.dur > 0.0) else { continue };
                    let EventKind::Note { pitches, .. } = &mut e.kind else { continue };
                    for p in pitches.iter_mut().filter(|p| !p.own) {
                        if !e.arcs.iter().any(|a| a.tie && !a.start && a.diatonic == p.diatonic) {
                            continue;
                        }
                        if let Some(&(_, alter)) = open.iter().find(|o| o.0 == p.diatonic) {
                            p.alter = alter;
                        }
                    }
                }
                open.clear();
                for v in [1u8, 2] {
                    let Some(e) = ev.iter().rev().find(|e| e.voice == v) else { continue };
                    let EventKind::Note { pitches, .. } = &e.kind else { continue };
                    open.extend(pitches.iter().filter(|p| e.arcs.iter().any(|a| a.tie && a.start && a.diatonic == p.diatonic)).map(|p| (p.diatonic, p.alter)));
                }
            }
        }
    }
}

/// Seiten wiederholen meist denselben Systemaufbau. Wurde ein System sicher erkannt (z. B. 4 Zeilen)
/// und zerfallen spätere in Stücke (fehlende Taktstriche), werden benachbarte Stücke wieder
/// zusammengefasst – nur wenn der Abstand dazwischen wie innerhalb des Vorbilds ist.
fn regroup_by_pattern(systems: &mut Vec<Vec<usize>>, staves: &[Staff]) {
    let Some(n) = systems.iter().map(|s| s.len()).max() else { return };
    if n < 2 {
        return;
    }
    // größter Innenabstand in Systemen mit n Zeilen
    let inner = systems
        .iter()
        .filter(|s| s.len() == n)
        .flat_map(|s| s.windows(2).map(|w| staves[w[1]].top - staves[w[0]].bottom))
        .fold(0.0, f64::max);
    if inner <= 0.0 {
        return;
    }
    let mut out: Vec<Vec<usize>> = Vec::new();
    for s in systems.drain(..) {
        if let Some(last) = out.last_mut() {
            let gap = staves[s[0]].top - staves[*last.last().unwrap()].bottom;
            if last.len() < n && last.len() + s.len() <= n && gap <= inner * 1.25 {
                last.extend(s);
                continue;
            }
        }
        out.push(s);
    }
    *systems = out;
}

/// Wiederholungsstriche, Volten, Segno/Coda und Faulenzer den Takten eines Systems zuordnen.
fn navigation_marks(sym: &PageSymbols, idx: &[usize], measures: &mut [MeasureMusic], start: f64, il: f64) {
    if measures.is_empty() {
        return;
    }
    let first = idx[0];
    // Taktgrenzen: linker Rand jedes Takts + rechter Rand des letzten
    let mut bounds: Vec<f64> = measures.iter().map(|m| m.left).collect();
    bounds.push(measures[measures.len() - 1].right);
    let n = measures.len();
    for g in sym.bar_groups.iter().filter(|g| idx.contains(&g.first) && idx.contains(&g.last)) {
        let i = match bounds.iter().enumerate().map(|(i, &b)| (i, (b - g.x).abs())).min_by(|a, b| a.1.total_cmp(&b.1)) {
            Some((i, d)) if d < 1.6 * il => i,
            _ if g.x - start < 4.0 * il && g.x >= start - il => 0,
            _ if (g.x - bounds[n]).abs() < 2.5 * il => n,
            _ => continue,
        };
        if g.dots_right && i < n && !measures[i].marks.contains(&"rep_start") {
            measures[i].marks.push("rep_start");
        }
        if i >= 1 {
            if g.dots_left && !measures[i - 1].marks.contains(&"rep_end") {
                measures[i - 1].marks.push("rep_end");
            }
            if g.style != "regular" {
                measures[i - 1].bar_right = Some(if g.dots_left { "light-heavy" } else if g.style == "heavy-light" && g.dots_right { "regular" } else { g.style });
            }
        }
    }
    let rights: Vec<f64> = measures.iter().map(|m| m.right).collect();
    let at = |x: f64| rights.iter().position(|&r| x < r).unwrap_or(n - 1);
    // Volten
    let mut voltas: Vec<_> = sym.nav.voltas.iter().filter(|v| v.staff == first).collect();
    voltas.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    let mut last_num = 0u8;
    for v in voltas {
        let a = at(v.x0 + 0.5 * il);
        let b = at(v.x1 - 0.5 * il).max(a);
        let number = v.number.unwrap_or(last_num + 1).max(1);
        last_num = number;
        for (j, m) in measures.iter_mut().enumerate().take(b + 1).skip(a) {
            m.ending = Some(Ending { number, start: j == a, stop: j == b, closed: v.closed });
        }
        let tok = if number == 1 { "ending1" } else { "ending2" };
        measures[a].marks.push(tok);
    }
    for sg in sym.nav.signs.iter().filter(|s| s.staff == first) {
        let m = at(sg.x);
        measures[m].marks.push(sg.kind);
    }
    // Faulenzer: Takt = vorheriger Takt (je Notenzeile)
    for i in 0..n {
        let mut any = false;
        for (j, &k) in idx.iter().enumerate() {
            let hit = sym.similes.iter().any(|&(x, st)| st == k && x >= measures[i].left && x < measures[i].right);
            if hit && i > 0 {
                let prev = measures[i - 1].staves[j].clone();
                let dx = measures[i].left - measures[i - 1].left;
                measures[i].staves[j] = prev.into_iter().map(|mut e| { e.x += dx; e }).collect();
                any = true;
            }
        }
        if any {
            measures[i].marks.push("simile");
        }
    }
}

/// Sprungtexte (D.C., D.S., Fine, To Coda) dem Takt zuordnen, an dessen Ende sie stehen.
pub fn attach_navigation(page: &mut PageMusic, texts: &[crate::ocr::TextBox], staves: &[Staff], il: f64) {
    for t in texts.iter().filter(|t| t.role == "Nav") {
        let Some(kind) = crate::nav::nav_kind(&t.text) else { continue };
        if kind == "ending" {
            continue;
        }
        let cy = t.y + t.h / 2.0;
        // nächstes System (über oder unter dem Text)
        let best = page
            .systems
            .iter()
            .enumerate()
            .map(|(si, sys)| {
                let top = sys.staves.iter().map(|&k| staves[k].top).fold(f64::MAX, f64::min);
                let bot = sys.staves.iter().map(|&k| staves[k].bottom).fold(f64::MIN, f64::max);
                let d = if cy < top { top - cy } else if cy > bot { cy - bot } else { 0.0 };
                (si, d)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((si, d)) = best else { continue };
        if d > 9.0 * il {
            continue;
        }
        let sys = &mut page.systems[si];
        let n = sys.measures.len();
        if n == 0 {
            continue;
        }
        // „Coda“ als Text am Anfang, alles andere am Ende des Takts
        let x = if kind == "coda" { t.x + 0.5 * il } else { t.x + t.w - 0.5 * il };
        let mi = sys.measures.iter().position(|m| x < m.right).unwrap_or(n - 1);
        let m = &mut sys.measures[mi];
        if !m.marks.contains(&kind) {
            m.marks.push(kind);
        }
        m.words.push((kind, t.text.clone()));
    }
}

fn staff_events(sym: &PageSymbols, staves: &[Staff], k: usize, l: f64, r: f64, clef: Clef, key: i32, il: f64) -> (Vec<Event>, Vec<Event>) {
    let changes = &sym.headers[k].changes;
    let ottavas = ottavas_of(sym, k);
    let clef_at = |x: f64| changes.iter().rev().find(|c| c.x() < x).map_or(clef, |c| c.clef);
    let in_clef = |x: f64, y: f64| changes.iter().any(|c| x > c.bbox.0 && x < c.bbox.2 && y > c.bbox.1 && y < c.bbox.3);
    let mut events: Vec<Event> = Vec::new();
    let mut graces: Vec<Event> = Vec::new();
    let mut dirs: Vec<(Option<bool>, f64)> = Vec::new();
    let staves_mid = |k: usize, x: f64| (crate::raster::line_y(&staves[k], 0, x) + crate::raster::line_y(&staves[k], 4, x)) / 2.0;
    let mut used = vec![false; sym.heads.len()];
    let mut measure_acc: HashMap<i32, i32> = HashMap::new();

    // Köpfe in Lesereihenfolge
    let mut order: Vec<usize> = (0..sym.heads.len())
        .filter(|&i| sym.heads[i].staff == k && sym.heads[i].x >= l && sym.heads[i].x < r)
        // Punkte und Bauch eines Schlüssels mitten in der Zeile sind keine Köpfe
        .filter(|&i| sym.heads[i].conf >= 1.0 || !in_clef(sym.heads[i].x, sym.heads[i].y))
        // nicht Teil eines Segno-/Coda-Zeichens oder einer Volta-Zahl
        .filter(|&i| {
            let h = &sym.heads[i];
            !sym.nav.signs.iter().any(|s| h.x >= s.bbox.0 && h.x <= s.bbox.2 && h.y >= s.bbox.1 && h.y <= s.bbox.3)
                && !sym.nav.voltas.iter().any(|v| h.x >= v.x0 && h.x <= v.x1 && h.y >= v.y && h.y <= v.y + 3.0 * il)
        })
        .collect();
    order.sort_by(|&a, &b| sym.heads[a].x.total_cmp(&sym.heads[b].x));

    // kleine Köpfe sind Vorschlagsnoten – außer die ganze Zeile besteht hier nur aus kleinen (Stichnoten)
    let is_small = |j: usize| sym.heads[j].small && sym.heads[j].conf < 1.0 && sym.heads[j].forced.is_none();
    let any_normal = order.iter().any(|&j| !is_small(j)) || sym.rests.iter().any(|rs| rs.staff == k && rs.x >= l && rs.x < r);

    for &i in &order {
        if used[i] {
            continue;
        }
        let h = &sym.heads[i];
        // Akkord: gleicher Hals, sonst gleicher x-Bereich bei halslosen Köpfen
        let members: Vec<usize> = match h.stem {
            Some(s) => sym.stems[s].heads.iter().copied().filter(|&j| sym.heads[j].staff == k).collect(),
            None => order
                .iter()
                .copied()
                .filter(|&j| sym.heads[j].stem.is_none() && (sym.heads[j].x - h.x).abs() < if h.breve { 1.4 } else { 0.6 } * il)
                .collect(),
        };
        // kleiner Kopf am Hals einer normalen Note daneben (nicht darüber/darunter): eigene Vorschlagsnote
        let apart = |j: usize| is_small(j) && members.iter().any(|&o| !is_small(o)) && members.iter().filter(|&&o| !is_small(o)).all(|&o| (sym.heads[o].x - sym.heads[j].x).abs() > 0.7 * il);
        let members: Vec<usize> = if apart(i) { vec![i] } else { members.iter().copied().filter(|&j| !apart(j)).collect() };
        let members = if members.is_empty() { vec![i] } else { members };
        for &j in &members {
            used[j] = true;
        }
        let stem = h.stem.map(|s| &sym.stems[s]);
        // Akkord an einem Hals: hohl/gefüllt gilt für alle Köpfe (Mehrheit, bei Gleichstand hohl –
        // Köpfe auf Linien wirken oft gefüllt)
        let filled = if members.len() > 1 && stem.is_some() {
            let nf = members.iter().filter(|&&j| sym.heads[j].filled).count();
            nf * 2 > members.len()
        } else {
            h.filled
        };
        let mut dur = if h.breve { 8.0 } else { match (filled, stem) {
            (true, Some(st)) => 1.0 / 2f64.powi(st.flags as i32),
            (true, None) => 1.0,
            (false, Some(_)) => 2.0,
            (false, None) => 4.0,
        } };
        // Nutzer-Korrektur: fester Notenwert / Punkt
        let forced = members.iter().find_map(|&j| sym.heads[j].forced);
        if let Some(v) = forced {
            dur = v;
        }
        let dotted = match members.iter().find_map(|&j| sym.heads[j].forced_dot) {
            Some(d) => d,
            None => members.iter().any(|&j| sym.heads[j].dot),
        };
        let grace = any_normal && members.iter().all(|&j| is_small(j));
        if grace {
            // gedruckter Wert: nach Fähnchen/Balken, mindestens eine Achtel
            dur = 1.0 / 2f64.powi(stem.map_or(1, |s| s.flags.clamp(1, 3)) as i32);
        }
        let fixed = forced.is_some() || members.iter().any(|&j| sym.heads[j].forced_dot.is_some());
        // punktierte Doppelganze: praktisch immer ein Fleck oder Doppelstrich daneben
        if dotted && !grace && (!h.breve || fixed) {
            dur *= 1.5;
        }
        let mut pitches = Vec::new();
        let mut conf: f64 = 1.0;
        let mut sorted = members.clone();
        sorted.sort_by_key(|&j| sym.heads[j].steps);
        for &j in &sorted {
            let hh = &sym.heads[j];
            let d = bottom_line(clef_at(hh.x)) + shift_in(&ottavas, hh.x) + hh.steps;
            let step = d.rem_euclid(7);
            let now = *measure_acc.get(&d).unwrap_or(&key_alter(key, step));
            let acc = match (hh.acc, hh.acc_alt) {
                (Some(a), Some(b)) if a.alter() == now && b.alter() != now => Some(b),
                (a, _) => a,
            };
            let alter = match acc {
                Some(a) => {
                    measure_acc.insert(d, a.alter());
                    a.alter()
                }
                None => now,
            };
            conf = conf.min(hh.conf);
            if !pitches.iter().any(|p: &Pitch| p.diatonic == d) {
                pitches.push(Pitch { diatonic: d, alter, own: hh.acc.is_some() });
            }
        }
        if grace {
            graces.push(Event { x: h.x, dur, kind: EventKind::Note { pitches, conf }, lyrics: vec![], voice: 1, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: true, tri: false, up: None });
            continue;
        }
        dirs.push((stem.map(|st| st.up), h.y));
        let dot_hint = !members.iter().any(|&j| sym.heads[j].dot) && members.iter().any(|&j| sym.heads[j].dot_maybe);
        events.push(Event { x: h.x, dur, kind: EventKind::Note { pitches, conf }, lyrics: vec![], voice: 1, arcs: vec![], dot_hint, fixed, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: stem.map(|st| st.up) });
    }
    // Zwei Hälse an einer Note, nach oben und nach unten: Sie gehört zu beiden Stimmen, jede mit dem
    // Notenwert ihres Halses
    let mut double: Vec<(Event, usize, f64)> = Vec::new();
    if std::env::var("OMR_ZWEI").as_deref() != Ok("0") {
        for (si, st) in sym.stems.iter().enumerate() {
            let hs: Vec<usize> = st.heads.iter().copied().filter(|&j| sym.heads[j].staff == k && used[j] && !is_small(j)).collect();
            let Some(&h0) = hs.first() else { continue };
            // nur Hälse, deren Köpfe alle schon an einem anderen, entgegengesetzten Hals hängen
            // (oder von ihm mitgenommen wurden: Oktave der einen Stimme, deren unterer Ton die andere anfängt)
            let other = |j: usize| {
                sym.heads[j].stem.filter(|&o| o != si && sym.stems[o].up != st.up).or_else(|| sym.stems.iter().position(|o| o.up != st.up && o.heads.contains(&j) && (o.x - st.x).abs() < 2.0 * il))
            };
            if hs.len() != st.heads.len() || !hs.iter().all(|&j| other(j).is_some()) || hs.iter().any(|&j| sym.heads[j].forced.is_some()) {
                continue;
            }
            let one = &sym.stems[other(h0).unwrap()];
            // der eine steht rechts oben, der andere links unten am Kopf
            let (u, d) = if st.up { (st, one) } else { (one, st) };
            let y = sym.heads[h0].y;
            // beide Hälse enden am Kopf (keiner läuft nur daran vorbei)
            let low = u.heads.iter().map(|&j| sym.heads[j].y).fold(f64::MIN, f64::max);
            let high = d.heads.iter().map(|&j| sym.heads[j].y).fold(f64::MAX, f64::min);
            if (u.y1 - low).abs() > 0.6 * il || (d.y0 - high).abs() > 0.6 * il {
                continue;
            }
            if u.x - d.x < 0.4 * il || u.x - d.x > 1.9 * il || y - u.y0 < 2.0 * il || d.y1 - y < 2.0 * il {
                continue;
            }
            let step = |j: usize| bottom_line(clef_at(sym.heads[j].x)) + shift_in(&ottavas, sym.heads[j].x) + sym.heads[j].steps;
            let has = |e: &Event| (e.x - sym.heads[h0].x).abs() < 0.8 * il && matches!(&e.kind, EventKind::Note { pitches, .. } if hs.iter().all(|&j| pitches.iter().any(|p| p.diatonic == step(j))));
            // mit diesem Hals schon gelesen
            if events.iter().any(|e| has(e) && e.up == Some(st.up)) {
                continue;
            }
            let Some(src) = events.iter().position(has) else { continue };
            let filled = sym.heads[h0].filled;
            let dur = if filled { 1.0 / 2f64.powi(st.flags as i32) } else { 2.0 };
            let mut kind = events[src].kind.clone();
            if let EventKind::Note { pitches, .. } = &mut kind {
                let want: Vec<i32> = hs.iter().map(|&j| step(j)).collect();
                pitches.retain(|p| want.contains(&p.diatonic));
                if pitches.is_empty() {
                    continue;
                }
            }
            let mut e = events[src].clone();
            e.kind = kind;
            e.dur = dur;
            e.dot_hint = false;
            if std::env::var("OMR_ZWEI").as_deref() == Ok("2") {
                eprintln!("zwei Hälse: Zeile {k} x {:.0} Werte {} und {dur}", e.x, events[src].dur);
            }
            e.up = Some(st.up);
            double.push((e, src, y));
        }
    }
    // Doppelganze neben anderen Noten derselben Zeile gibt es nicht: Fehlfund (Text, Klammer)
    let breve = |e: &Event| e.dur >= 8.0 && !e.fixed && matches!(&e.kind, EventKind::Note { conf, .. } if *conf < 1.0);
    if events.iter().filter(|e| !breve(e)).count() >= 2 {
        let keep: Vec<bool> = events.iter().map(|e| !breve(e)).collect();
        let mut it = keep.iter();
        events.retain(|_| *it.next().unwrap());
        let mut it = keep.iter();
        dirs.retain(|_| *it.next().unwrap());
    }
    // Akkord, dessen Köpfe an verschiedenen (oder keinem) Hals hängen: untereinander, gleiche
    // Halsrichtung → eine Note mit mehreren Tönen
    let mut i = 0;
    while i < events.len() {
        let mut j = i + 1;
        while j < events.len() {
            let same_dir = match (dirs[i].0, dirs[j].0) {
                (Some(a), Some(b)) => a == b,
                (None, None) => false,
                // Kopf ohne Hals: gefüllt gehört er zum Hals daneben, hohl ist er eine Ganze
                (None, _) => events[i].dur < 4.0,
                (_, None) => events[j].dur < 4.0,
            };
            if (events[i].x - events[j].x).abs() < 0.7 * il && same_dir && !events[i].fixed && !events[j].fixed {
                let other = events.remove(j);
                let d = dirs.remove(j);
                let e = &mut events[i];
                e.dur = match (dirs[i].0, d.0) {
                    (None, Some(_)) => other.dur,
                    (Some(_), None) => e.dur,
                    _ => e.dur.min(other.dur),
                };
                e.dot_hint |= other.dot_hint;
                if dirs[i].0.is_none() {
                    dirs[i] = d;
                }
                if let (EventKind::Note { pitches, conf }, EventKind::Note { pitches: p2, conf: c2 }) = (&mut e.kind, other.kind) {
                    for p in p2 {
                        if !pitches.iter().any(|q| q.diatonic == p.diatonic) {
                            pitches.push(p);
                        }
                    }
                    pitches.sort_by_key(|p| p.diatonic);
                    *conf = conf.min(c2);
                }
            } else {
                j += 1;
            }
        }
        i += 1;
    }
    // Zwei Stimmen in einer Zeile: gleichzeitige Noten mit Hals oben und Hals unten
    let mid = (staves_mid)(k, (l + r) / 2.0);
    let mut pairs = 0;
    for i in 0..events.len() {
        for j in i + 1..events.len() {
            if let (Some(a), Some(b)) = (dirs[i].0, dirs[j].0) {
                if a != b && (events[i].x - events[j].x).abs() < 1.0 * il {
                    pairs += 1;
                }
            }
        }
    }
    // Fallback ohne verlässliche Halsrichtung: getrennte Noten an derselben Stelle → zwei Stimmen
    let mut partner: Vec<Option<usize>> = vec![None; events.len()];
    let mut close_pairs = 0;
    for i in 0..events.len() {
        for j in i + 1..events.len() {
            if (events[i].x - events[j].x).abs() < 0.6 * il && partner[i].is_none() && partner[j].is_none() {
                partner[i] = Some(j);
                partner[j] = Some(i);
                close_pairs += 1;
            }
        }
    }
    if pairs < 2 && close_pairs >= 2 {
        for i in 0..events.len() {
            events[i].voice = match partner[i] {
                Some(j) => if dirs[i].1 <= dirs[j].1 { 1 } else { 2 },
                None => match dirs[i].0 {
                    Some(true) => 1,
                    Some(false) => 2,
                    None => if dirs[i].1 < mid { 1 } else { 2 },
                },
            };
        }
    }
    let two = pairs >= 2;
    if two {
        for (e, _, y) in double.drain(..) {
            dirs.push((e.up, y));
            events.push(e);
        }
    }
    // einzelne Stelle mit zwei verschiedenen Noten untereinander: die untere als zweite Stimme (statt
    // nacheinander)
    if !two && close_pairs < 2 {
        for i in 0..events.len() {
            if let Some(j) = partner[i].filter(|&j| j > i) {
                let low = if dirs[i].1 > dirs[j].1 { i } else { j };
                events[low].voice = 2;
            }
        }
    }
    if two {
        for (e, (up, y)) in events.iter_mut().zip(&dirs) {
            e.voice = match up {
                Some(true) => 1,
                Some(false) => 2,
                None => if *y < mid { 1 } else { 2 },
            };
        }
        // Akkord an einem Hals in einer zweistimmigen Zeile (Chorsatz: beide Stimmen gleicher
        // Rhythmus) → oberster Ton Stimme 1, die übrigen Stimme 2
        // – aber nur, wenn die andere Stimme an dieser Stelle keine eigene Note hat (sonst gehört der
        // ganze Akkord zur Stimme seines Halses)
        let mut extra = Vec::new();
        let snapshot: Vec<(f64, u8)> = events.iter().map(|e| (e.x, e.voice)).collect();
        for (i, e) in events.iter_mut().enumerate() {
            let own = e.voice;
            let other_here = snapshot.iter().enumerate().any(|(j, &(x, v))| j != i && v != own && (x - e.x).abs() < 0.7 * il);
            if other_here {
                continue;
            }
            if let EventKind::Note { pitches, conf } = &mut e.kind {
                if pitches.len() >= 2 {
                    pitches.sort_by_key(|p| p.diatonic);
                    let top = pitches.pop().unwrap();
                    let rest = std::mem::take(pitches);
                    extra.push(Event { x: e.x, dur: e.dur, kind: EventKind::Note { pitches: rest, conf: *conf }, lyrics: vec![], voice: 2, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: None });
                    *pitches = vec![top];
                    e.voice = 1;
                }
            }
        }
        events.extend(extra);
    }
    // Einzelne Noten mit zwei Hälsen in einer sonst einstimmigen Zeile: Die durchlaufende Stimme (deren
    // Halsrichtung auch die anderen Noten haben) bleibt die erste, die ausgehaltene wird die zweite
    let ups = events.iter().filter(|e| e.up == Some(true)).count();
    let main_up = 2 * ups >= events.iter().filter(|e| e.up.is_some()).count();
    for (mut e, _, _) in double {
        let Some(o) = events.iter_mut().find(|o| (o.x - e.x).abs() < 0.1 && o.up == e.up.map(|u| !u)) else { continue };
        // gleiche Richtung wie die Nachbarn oder der kürzere Wert läuft durch
        let main = if e.dur != o.dur { e.dur < o.dur } else { e.up == Some(main_up) };
        (e.voice, o.voice) = if main { (1, 2) } else { (2, 1) };
        events.push(e);
    }
    for rest in sym.rests.iter().filter(|rs| rs.staff == k && rs.x >= l && rs.x < r) {
        let ry = rest.bbox.1 + rest.bbox.3 / 2.0;
        let voice = if two && ry > mid { 2 } else { 1 };
        // dieselbe Pause doppelt gefunden
        if events.iter().any(|e| matches!(e.kind, EventKind::Rest) && e.voice == voice && (e.x - rest.x).abs() < 0.5 * il) {
            continue;
        }
        events.push(Event { x: rest.x, dur: rest.dur, kind: EventKind::Rest, lyrics: vec![], voice, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: None });
    }
    events.sort_by(|a, b| a.voice.cmp(&b.voice).then(a.x.total_cmp(&b.x)));
    (events, graces)
}

/// Liedtext-Zeilen (aus der Texterkennung) silbenweise den Noten der Notenzeile darüber zuordnen.
/// Mehrere übereinander liegende Textzeilen = mehrere Strophen.
pub fn attach_lyrics(page: &mut PageMusic, texts: &[crate::ocr::TextBox], staves: &[Staff], il: f64) {
    // endet eine Zeile mit „-“, geht das Wort in der nächsten Zeile derselben Stimme weiter
    let mut open: HashMap<(usize, u8), bool> = HashMap::new();
    // Textzeilen je Notenzeile sammeln
    let mut per_staff: Vec<Vec<&crate::ocr::TextBox>> = vec![Vec::new(); staves.len()];
    // einzelne, viel zu hohe „Buchstaben“ sind meist Notenzeichen, die die Texterkennung gelesen hat
    let mut hs: Vec<f64> = texts.iter().filter(|t| t.role == "Lyrics").map(|t| t.h).collect();
    hs.sort_by(f64::total_cmp);
    let median_h = hs.get(hs.len() / 2).copied().unwrap_or(f64::MAX);
    for t in texts.iter().filter(|t| t.role == "Lyrics" && !(t.text.trim().chars().count() <= 1 && t.h > 1.15 * median_h)) {
        let k = staves
            .iter()
            .enumerate()
            .filter(|(_, s)| t.y > s.bottom && t.y - s.bottom < 7.0 * il && t.x < s.right && t.x + t.w > s.left)
            .min_by(|a, b| (t.y - a.1.bottom).total_cmp(&(t.y - b.1.bottom)))
            .map(|(k, _)| k);
        if let Some(k) = k {
            per_staff[k].push(t);
        }
    }
    for (k, lines) in per_staff.into_iter().enumerate() {
        if lines.is_empty() {
            continue;
        }
        // Strophen: nach y gruppieren
        let mut rows: Vec<(f64, Vec<&crate::ocr::TextBox>)> = Vec::new();
        let mut sorted = lines.clone();
        sorted.sort_by(|a, b| (a.y + a.h / 2.0).total_cmp(&(b.y + b.h / 2.0)));
        for t in sorted {
            let cy = t.y + t.h / 2.0;
            match rows.iter_mut().find(|r| (r.0 - cy).abs() < t.h * 0.6) {
                Some(r) => r.1.push(t),
                None => rows.push((cy, vec![t])),
            }
        }
        // Noten dieser Notenzeile in Lesereihenfolge (Zeiger auf Events)
        let mut slots: Vec<(usize, usize, usize, f64)> = Vec::new(); // System, Takt, Event, x
        for (si, sys) in page.systems.iter().enumerate() {
            let Some(j) = sys.staves.iter().position(|&s| s == k) else { continue };
            for (mi, m) in sys.measures.iter().enumerate() {
                for (ei, e) in m.staves[j].iter().enumerate() {
                    // Liedtext gehört zur oberen Stimme
                    if matches!(e.kind, EventKind::Note { .. }) && e.voice <= 1 {
                        slots.push((si, mi, ei, e.x));
                    }
                }
            }
        }
        for (verse, (_, row)) in rows.into_iter().enumerate() {
            // alle Boxen der Zeile zu einer Zeichenfolge (nach x) zusammensetzen; zwischen Boxen Leerzeichen
            let mut boxes = row.clone();
            boxes.sort_by(|a, b| a.x.total_cmp(&b.x));
            let mut text = String::new();
            let mut xs = Vec::new();
            for t in boxes {
                if !text.is_empty() {
                    text.push(' ');
                    xs.push(t.x);
                }
                text.push_str(&t.text);
                xs.extend(t.char_x.iter().copied().chain(std::iter::repeat(t.x + t.w / 2.0)).take(t.text.chars().count()));
            }
            let mut syl = syllables(&text, &xs);
            let voice = page.systems.iter().find_map(|s| s.staves.iter().position(|&x| x == k)).unwrap_or(0);
            let key = (voice, verse as u8 + 1);
            if *open.get(&key).unwrap_or(&false) {
                if let Some(first) = syl.first_mut() {
                    first.1 = match first.1 {
                        "single" => "end",
                        "begin" => "middle",
                        other => other,
                    };
                }
            }
            open.insert(key, text.trim_end().ends_with('-'));
            // reihenfolgetreu zuordnen: jede Silbe zur nächsten freien Note rechts der letzten
            let mut next = 0usize;
            for (text, syllabic, x) in syl {
                let cand = slots[next..]
                    .iter()
                    .enumerate()
                    .take(4)
                    .filter(|(_, s)| (s.3 - x).abs() < 3.5 * il)
                    .min_by(|a, b| (a.1 .3 - x).abs().total_cmp(&(b.1 .3 - x).abs()));
                if let Some((off, &(si, mi, _, _))) = cand {
                    let (si, mi, ei) = (si, mi, slots[next + off].2);
                    let j = page.systems[si].staves.iter().position(|&s| s == k).unwrap();
                    page.systems[si].measures[mi].staves[j][ei].lyrics.push(Lyric { verse: verse as u8 + 1, syllabic, text });
                    next += off + 1;
                }
            }
        }
    }
}

/// Strophenblock unter den Noten („2. Heute geht …“) als weitere Liedtextzeilen: Wörter in Silben
/// trennen und der Reihe nach den Noten zuordnen, die in Strophe 1 eine Silbe haben.
/// Liedtext unter den Noten aufräumen (Streu-Buchstaben, zusammengelesene Silben).
pub fn clean_lyrics(page: &mut PageMusic) {
    prune_stray_lyrics(page);
    split_merged_lyrics(page);
}

/// Chorsatz mit zwei Stimmen in einer Zeile: Teilen sich die Stimmen erst mitten im Takt, singen vorher
/// beide die eine gedruckte Note. Lücken einer Stimme ohne gedruckte Pause werden deshalb mit den Noten
/// der anderen gefüllt. Nur in Zeilen mit Liedtext im System; im Klaviersatz setzt die Stimme später ein.
pub fn share_unisons(page: &mut PageMusic) {
    for sys in &mut page.systems {
        if !sys.measures.iter().flat_map(|m| &m.staves).flatten().any(|e| !e.lyrics.is_empty()) {
            continue;
        }
        let braced: Vec<bool> = sys.staves.iter().enumerate().map(|(j, _)| sys.groups.iter().any(|g| g.symbol == "brace" && g.first <= j && g.last >= j)).collect();
        for m in &mut sys.measures {
            for (j, ev) in m.staves.iter_mut().enumerate() {
                if !braced[j] && ev.iter().any(|e| e.voice == 2) {
                    fill_from_other(ev);
                }
            }
        }
    }
}

/// Lücken (`gap`) und fehlendes Ende einer Stimme mit den Ereignissen der anderen füllen, wenn diese
/// genau hineinpassen.
fn fill_from_other(ev: &mut Vec<Event>) {
    let timed = |ev: &[Event], v: u8| -> Vec<(f64, usize)> {
        let mut t = 0.0;
        ev.iter().enumerate().filter(|(_, e)| e.voice.max(1) == v).map(|(i, e)| {
            t += e.gap;
            let on = t;
            t += e.dur;
            (on, i)
        }).collect()
    };
    let (a, b) = (timed(ev, 1), timed(ev, 2));
    let end = |v: &[(f64, usize)]| v.last().map_or(0.0, |&(t, i)| t + ev[i].dur);
    let total = end(&a).max(end(&b));
    let mut add: Vec<Event> = Vec::new();
    let mut closed: Vec<usize> = Vec::new();
    for (own, other, v) in [(&a, &b, 1u8), (&b, &a, 2u8)] {
        // Lücken: Anfang, Ende, Ereignis danach
        let mut holes: Vec<(f64, f64, Option<usize>)> = own.iter().filter(|(_, i)| ev[*i].gap > 1e-6).map(|&(t, i)| (t - ev[i].gap, t, Some(i))).collect();
        if end(own) < total - 1e-6 {
            holes.push((end(own), total, None));
        }
        for (s, e, next) in holes {
            let fit: Vec<usize> = other.iter().filter(|&&(t, i)| t > s - 1e-6 && t + ev[i].dur < e + 1e-6).map(|x| x.1).collect();
            // lückenlos und mit wenigstens einer Note
            let sum: f64 = fit.iter().map(|&i| ev[i].dur).sum();
            if (sum - (e - s)).abs() > 1e-6 || fit.iter().skip(1).any(|&i| ev[i].gap > 1e-6) || !fit.iter().any(|&i| matches!(ev[i].kind, EventKind::Note { .. })) {
                continue;
            }
            for i in fit {
                let mut n = ev[i].clone();
                n.voice = v;
                n.gap = 0.0;
                n.lyrics.clear();
                n.arcs.clear();
                add.push(n);
            }
            closed.extend(next);
        }
    }
    if add.is_empty() {
        return;
    }
    for i in closed {
        ev[i].gap = 0.0;
    }
    ev.extend(add);
    ev.sort_by(|a, b| a.voice.max(1).cmp(&b.voice.max(1)).then(a.x.total_cmp(&b.x)));
}

pub fn attach_verse_block(page: &mut PageMusic, texts: &[crate::ocr::TextBox]) {
    let mut lines: Vec<&crate::ocr::TextBox> = texts.iter().filter(|t| t.role == "Verse").collect();
    lines.sort_by(|a, b| a.y.total_cmp(&b.y));
    // Strophen: neue Strophe bei führender Nummer
    let mut stanzas: Vec<(u8, String)> = Vec::new();
    for t in lines {
        let txt = t.text.trim();
        let digits: String = txt.chars().take_while(|c| c.is_ascii_digit()).collect();
        let rest = txt[digits.len()..].trim_start();
        if !digits.is_empty() && (rest.starts_with('.') || rest.starts_with(')')) {
            let n: u8 = digits.parse().unwrap_or(0);
            stanzas.push((n, rest[1..].trim().to_string()));
        } else if let Some(last) = stanzas.last_mut() {
            last.1.push(' ');
            last.1.push_str(txt);
        }
    }
    if stanzas.is_empty() {
        return;
    }
    // Noten mit Silbe in Strophe 1, je Notenzeile in Lesereihenfolge
    let mut slots: HashMap<usize, Vec<(usize, usize, usize, usize)>> = HashMap::new(); // Stimme im System → (System, Takt, j, Ereignis), über alle Systeme fortlaufend
    for (si, sys) in page.systems.iter().enumerate() {
        for (mi, m) in sys.measures.iter().enumerate() {
            for (j, ev) in m.staves.iter().enumerate() {
                for (ei, e) in ev.iter().enumerate() {
                    if e.lyrics.iter().any(|l| l.verse == 1) {
                        slots.entry(j).or_default().push((si, mi, j, ei));
                    }
                }
            }
        }
    }
    let mut any = false;
    for (n, text) in stanzas {
        let syl: Vec<(String, &'static str)> = text.split_whitespace().flat_map(|w| {
            let parts = syllabify(w);
            let k = parts.len();
            parts.into_iter().enumerate().map(move |(i, p)| {
                let s = match (k, i) {
                    (1, _) => "single",
                    (_, 0) => "begin",
                    (_, i) if i + 1 == k => "end",
                    _ => "middle",
                };
                (p, s)
            })
        }).collect();
        for list in slots.values() {
            // der Strophenblock ersetzt, was unter den Noten für diese Strophe gelesen wurde
            for (si, mi, j, ei) in list {
                page.systems[*si].measures[*mi].staves[*j][*ei].lyrics.retain(|l| l.verse != n.max(2));
            }
            for ((si, mi, j, ei), (t, s)) in list.iter().zip(syl.iter()) {
                page.systems[*si].measures[*mi].staves[*j][*ei].lyrics.push(Lyric { verse: n.max(2), syllabic: s, text: t.clone() });
                any = true;
            }
        }
    }
    page.verses_mapped = any;
}

/// Einzelne Silben an Stimmen ohne Liedtext (z. B. ein Buchstabe neben einer Instrumentalstimme)
/// sind Fehlzuordnungen: Liedtext nur an Stimmen, die nennenswert viel davon tragen.
fn prune_stray_lyrics(page: &mut PageMusic) {
    let mut count: HashMap<usize, usize> = HashMap::new();
    for sys in &page.systems {
        for m in &sys.measures {
            for (j, ev) in m.staves.iter().enumerate() {
                *count.entry(j).or_default() += ev.iter().filter(|e| e.lyrics.iter().any(|l| l.verse == 1)).count();
            }
        }
    }
    let max = count.values().copied().max().unwrap_or(0);
    let keep = |j: usize| count.get(&j).copied().unwrap_or(0) >= 3.max(max * 3 / 10);
    // Strophen mit nur vereinzelten Silben (Fehllesungen in der Textzeile darunter)
    let mut per_verse: HashMap<u8, usize> = HashMap::new();
    for sys in &page.systems {
        for m in &sys.measures {
            for e in m.staves.iter().flatten() {
                for l in &e.lyrics {
                    *per_verse.entry(l.verse).or_default() += 1;
                }
            }
        }
    }
    let v1 = per_verse.get(&1).copied().unwrap_or(0);
    let weak: Vec<u8> = per_verse.iter().filter(|(v, n)| **v > 1 && **n * 4 < v1).map(|(v, _)| *v).collect();
    for sys in &mut page.systems {
        for m in &mut sys.measures {
            for e in m.staves.iter_mut().flatten() {
                e.lyrics.retain(|l| !weak.contains(&l.verse));
            }
        }
    }
    for sys in &mut page.systems {
        for m in &mut sys.measures {
            for (j, ev) in m.staves.iter_mut().enumerate() {
                if !keep(j) {
                    for e in ev.iter_mut() {
                        e.lyrics.clear();
                    }
                }
            }
        }
    }
}

/// Die Texterkennung liest eng stehende Silben manchmal als ein Wort („vollenCho“). Solche Silben
/// auf freie Nachbarnoten (gleiche Stimme, ohne Text) verteilen.
fn split_merged_lyrics(page: &mut PageMusic) {
    let mut seqs: HashMap<usize, Vec<(usize, usize, usize, usize)>> = HashMap::new();
    for (si, sys) in page.systems.iter().enumerate() {
        for (mi, m) in sys.measures.iter().enumerate() {
            for (j, ev) in m.staves.iter().enumerate() {
                for (ei, e) in ev.iter().enumerate() {
                    if e.voice <= 1 && matches!(e.kind, EventKind::Note { .. }) {
                        seqs.entry(j).or_default().push((si, mi, j, ei));
                    }
                }
            }
        }
    }
    for seq in seqs.values() {
        let get = |page: &PageMusic, k: usize| {
            let (si, mi, j, ei) = seq[k];
            page.systems[si].measures[mi].staves[j][ei].lyrics.iter().find(|l| l.verse == 1).cloned()
        };
        for k in 0..seq.len() {
            let Some(l) = get(page, k) else { continue };
            // Wortgrenzen an Groß-/Kleinwechsel mitten im Wort
            let ch: Vec<char> = l.text.chars().collect();
            let mut words = Vec::new();
            let mut cur = String::new();
            for (i, c) in ch.iter().enumerate() {
                if i > 0 && c.is_uppercase() && ch[i - 1].is_lowercase() {
                    words.push(std::mem::take(&mut cur));
                }
                cur.push(*c);
            }
            words.push(cur);
            if words.len() < 2 {
                continue;
            }
            let mut parts: Vec<(String, &'static str)> = Vec::new();
            for (wi, w) in words.iter().enumerate() {
                let syl = syllabify(w);
                let n = syl.len();
                for (i, p) in syl.into_iter().enumerate() {
                    let last_word = wi + 1 == words.len();
                    let s = match (n, i) {
                        (1, _) if last_word && l.syllabic == "begin" || last_word && l.syllabic == "middle" => "begin",
                        (1, _) => "single",
                        (_, 0) => "begin",
                        (_, i) if i + 1 == n => if last_word && matches!(l.syllabic, "begin" | "middle") { "middle" } else { "end" },
                        _ => "middle",
                    };
                    parts.push((p, s));
                }
            }
            let free = |page: &PageMusic, k: usize| get(page, k).is_none();
            let mut before = 0;
            while before < parts.len() - 1 && k > before && free(page, k - before - 1) {
                before += 1;
            }
            let mut after = 0;
            while before + after < parts.len() - 1 && k + after + 1 < seq.len() && free(page, k + after + 1) {
                after += 1;
            }
            if before + after + 1 != parts.len() {
                continue;
            }
            for (o, (t, s)) in parts.into_iter().enumerate() {
                let (si, mi, j, ei) = seq[k - before + o];
                let ly = &mut page.systems[si].measures[mi].staves[j][ei].lyrics;
                ly.retain(|x| x.verse != 1);
                ly.push(Lyric { verse: 1, syllabic: s, text: t });
            }
        }
    }
}

/// Silbentrennung (deutsch und ähnliche Sprachen, einfache Regeln): zwischen zwei Vokalgruppen
/// geht ein einzelner Konsonant zur nächsten Silbe, bei mehreren der letzte (ch, ck, sch, ph,
/// th, qu bleiben zusammen). Satzzeichen bleiben an der Silbe.
pub fn syllabify(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let is_v = |c: char| "aeiouyäöüàâéèêëîïôœùûÿáíóúąęAEIOUYÄÖÜÉÈ".contains(c);
    // Vokalgruppen (Diphthonge/Doppelvokale zählen als eine)
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut nuclei: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < lower.len() {
        if is_v(lower[i]) {
            let s = i;
            i += 1;
            while i < lower.len() && is_v(lower[i]) {
                let pair: String = [lower[i - 1], lower[i]].iter().collect();
                // „ie“, „ei“, „au“, „eu“, „äu“, „ai“, „aa“, „ee“, „oo“ gehören zusammen, sonst neue Silbe
                if ["ie", "ei", "au", "eu", "äu", "ai", "aa", "ee", "oo", "ey", "ay", "ou", "qu"].contains(&pair.as_str()) {
                    i += 1;
                } else {
                    break;
                }
            }
            nuclei.push((s, i));
        } else {
            i += 1;
        }
    }
    // „qu“: u ist kein Vokal
    if nuclei.len() < 2 {
        return vec![word.to_string()];
    }
    let mut cuts = Vec::new();
    for w in nuclei.windows(2) {
        let (a, b) = (w[0].1, w[1].0); // Konsonanten a..b
        let cons: String = lower[a..b].iter().collect();
        let n = b - a;
        let cut = if n == 0 {
            a
        } else if n == 1 {
            a
        } else {
            // untrennbare Gruppen am Ende des Konsonantenblocks
            let tail = ["sch", "ch", "ck", "ph", "th", "qu"].iter().find(|g| cons.ends_with(*g)).map(|g| g.len()).unwrap_or(1);
            b - tail
        };
        if cut > 0 && cut < chars.len() {
            cuts.push(cut);
        }
    }
    let mut out = Vec::new();
    let mut prev = 0;
    for c in cuts {
        out.push(chars[prev..c].iter().collect::<String>());
        prev = c;
    }
    out.push(chars[prev..].iter().collect());
    out.retain(|s| !s.is_empty());
    out
}

/// Zerlegt eine Liedtextzeile in Silben mit x-Position. „Grü - ße“ → Grü(begin), ße(end).
fn syllables(text: &str, xs: &[f64]) -> Vec<(String, &'static str, f64)> {
    // Wörter mit Positionen
    let mut words: Vec<(String, f64)> = Vec::new();
    let mut cur = String::new();
    let mut cx = Vec::new();
    for (c, &x) in text.chars().zip(xs.iter().chain(std::iter::repeat(&0.0))) {
        // Bindestrich mitten im Wort („Bo-że“) trennt ebenfalls
        if (c == '-' || c == '–') && !cur.is_empty() {
            words.push((std::mem::take(&mut cur), cx.iter().sum::<f64>() / cx.len() as f64));
            cx.clear();
            words.push(("-".into(), x));
            continue;
        }
        if c.is_whitespace() {
            if !cur.is_empty() {
                words.push((std::mem::take(&mut cur), cx.iter().sum::<f64>() / cx.len() as f64));
                cx.clear();
            }
        } else {
            cur.push(c);
            cx.push(x);
        }
    }
    if !cur.is_empty() {
        words.push((cur, cx.iter().sum::<f64>() / cx.len() as f64));
    }
    // Strophennummer („1.“, „2)“) gehört zu keiner Note
    words.retain(|(w, _)| !(w.len() <= 3 && w.chars().next().is_some_and(|c| c.is_ascii_digit()) && w.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ')')));
    let is_dash = |w: &str| w.chars().all(|c| matches!(c, '-' | '–' | '—' | '_'));
    let mut out: Vec<(String, &'static str, f64)> = Vec::new();
    let mut open = false; // vorige Silbe endete mit Bindestrich
    let n = words.len();
    for i in 0..n {
        let (w, x) = &words[i];
        if is_dash(w) {
            if let Some(last) = out.last_mut() {
                last.1 = if last.1 == "end" || last.1 == "middle" { "middle" } else { "begin" };
            }
            open = true;
            continue;
        }
        let trailing = w.ends_with('-') || w.ends_with('–');
        let core = w.trim_matches(|c| c == '-' || c == '–').to_string();
        if core.is_empty() {
            continue;
        }
        let syllabic = match (open, trailing) {
            (false, false) => "single",
            (false, true) => "begin",
            (true, true) => "middle",
            (true, false) => "end",
        };
        out.push((core, syllabic, *x));
        open = trailing;
    }
    out
}

/// Taktart aus den Taktlängen ableiten (häufigste Länge, in Vierteln).
pub fn infer_time(pages: &[PageMusic]) -> Option<(u32, u32)> {
    // steht am Anfang eine Taktangabe, gilt sie
    if let Some(t) = pages.iter().flat_map(|p| &p.systems).flat_map(|s| &s.measures).next().and_then(|m| m.meter) {
        return Some(t);
    }
    // jede Notenzeile jedes Takts zählt einzeln (ein Fehler in einer Stimme kippt nicht den Takt)
    let mut counts: HashMap<i64, usize> = HashMap::new();
    for p in pages {
        for s in &p.systems {
            for m in &s.measures {
                for d in m.durations() {
                    if d > 0.0 {
                        *counts.entry((d * 4.0).round() as i64).or_default() += 1;
                    }
                }
            }
        }
    }
    // übliche Taktarten (in 16teln) werden bevorzugt; seltene nur, wenn sie klar überwiegen
    // (6/8 klingt wie 3/4 und 12/8 wie 6/4 – ohne gelesene Taktangabe nicht unterscheidbar)
    const COMMON: [(i64, (u32, u32)); 8] = [(16, (4, 4)), (12, (3, 4)), (8, (2, 4)), (24, (6, 4)), (6, (3, 8)), (20, (5, 4)), (18, (9, 8)), (32, (4, 2))];
    let best_common = COMMON.iter().map(|&(q, t)| (counts.get(&q).copied().unwrap_or(0), t)).max_by_key(|x| x.0);
    let (q4, n) = counts.iter().map(|(&k, &v)| (k, v)).max_by_key(|&(k, v)| (v, k))?;
    if let Some((nc, t)) = best_common {
        if nc > 0 && nc * 2 >= n {
            return Some(t);
        }
    }
    if q4 % 4 == 0 {
        Some(((q4 / 4) as u32, 4))
    } else if q4 % 2 == 0 {
        Some(((q4 / 2) as u32, 8))
    } else {
        Some((q4 as u32, 16))
    }
}

/// Status eines Takts gemessen an der Taktart.
pub fn measure_status(m: &MeasureMusic, time: Option<(u32, u32)>) -> (&'static str, Option<f64>) {
    let Some((b, t)) = time else { return ("unknown", None) };
    let expect = b as f64 * 4.0 / t as f64;
    let durs = m.durations();
    if durs.iter().all(|&d| d == 0.0) {
        return ("unknown", None);
    }
    // Schlusstakt alter Drucke: in jeder Zeile nur eine lange Schlussnote (Ganze/Doppelganze), alle
    // gleich lang – länger als der Takt, aber so gedruckt und gemeint
    let final_long = durs.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01)
        && durs[0] >= expect.max(4.0)
        && m.staves.iter().all(|ev| {
            ev.iter().all(|e| matches!(e.kind, EventKind::Note { .. }))
                && ev.iter().filter(|e| e.voice <= 1).count() <= 1
                && ev.iter().filter(|e| e.voice == 2).count() <= 1
        });
    if final_long {
        return ("agree", Some(1.0));
    }
    let ok = durs.iter().filter(|&&d| (d - expect).abs() < 0.01).count();
    let low_conf = m.staves.iter().flatten().any(|e| matches!(&e.kind, EventKind::Note { conf, .. } if *conf < 0.5));
    let share = ok as f64 / durs.len() as f64;
    if share >= 1.0 && !low_conf {
        ("agree", Some(1.0))
    } else if share >= 0.5 {
        ("partial", Some(share))
    } else {
        ("differ", Some(share))
    }
}

/// Prüfstellen: je Notenzeile eines Takts, dessen Länge nicht zur Taktart passt, die größte Lücke
/// zwischen den Noten (dort fehlt vermutlich etwas) bzw. der ganze Takt, wenn er zu voll ist.
pub fn measure_checks(page: &PageMusic, staves: &[Staff], time: Option<(u32, u32)>, il: f64) -> Vec<omr_core::report::Check> {
    let Some((b, t)) = time else { return vec![] };
    let expect = b as f64 * 4.0 / t as f64;
    let mut out = Vec::new();
    let mut mi = 0;
    let ns = page.systems.len();
    // Takt über den Zeilenumbruch geteilt: Rest am Zeilenende + Anfang der nächsten Zeile = ein Takt
    let split = |si: usize, i: usize, j: usize, d: f64| -> bool {
        let sys = &page.systems[si];
        let other = if i + 1 == sys.measures.len() && si + 1 < ns {
            page.systems[si + 1].measures.first()
        } else if i == 0 && si > 0 {
            page.systems[si - 1].measures.last()
        } else {
            None
        };
        other.and_then(|o| o.durations().get(j).copied()).is_some_and(|o| (o + d - expect).abs() < 0.01)
    };
    for (si, sys) in page.systems.iter().enumerate() {
        let sys_expect = sys.meter.map_or(expect, meter_len);
        let n = sys.measures.len();
        for (i, m) in sys.measures.iter().enumerate() {
            let expect = m.meter.map_or(sys_expect, meter_len);
            let durs = m.durations();
            let all_empty = durs.iter().all(|&d| d == 0.0);
            // Auftakt/Schlusstakt (erster/letzter Takt) dürfen kürzer sein, wenn alle Zeilen gleich sind
            let edge = (si == 0 && i == 0) || (si + 1 == ns && i + 1 == n);
            let same = durs.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01);
            // Schlusstakt alter Drucke: Doppelganze/Ganze als Schlussnote in allen Zeilen (länger als der Takt)
            let final_long = si + 1 == ns && i + 1 == n && m.staves.iter().all(|ev| ev.iter().max_by(|a, b| a.x.total_cmp(&b.x)).is_some_and(|e| e.dur >= 4.0));
            if !all_empty && !(edge && same && durs[0] < expect) && !final_long && !m.marks.contains(&"simile") {
                // je Stimme Einsätze (x, Zeit, Dauer); Stimmen mit richtiger Länge sind Bezug für die Fehlersuche
                let voices_of = |ev: &Vec<Event>| -> Vec<(u8, Vec<(f64, f64, f64)>)> {
                    let mut res = Vec::new();
                    for v in [1u8, 2] {
                        let mut es: Vec<&Event> = ev.iter().filter(|e| e.voice.max(1) == v).collect();
                        if es.is_empty() {
                            continue;
                        }
                        es.sort_by(|a, b| a.x.total_cmp(&b.x));
                        let mut t = 0.0;
                        res.push((v, es.iter().map(|e| {
                            let r = (e.x, t, e.dur);
                            t += e.dur;
                            r
                        }).collect()));
                    }
                    res
                };
                let all: Vec<Vec<(u8, Vec<(f64, f64, f64)>)>> = m.staves.iter().map(voices_of).collect();
                let reference: Vec<(f64, f64)> = all
                    .iter()
                    .flatten()
                    .filter(|(_, on)| (on.iter().map(|e| e.2).sum::<f64>() - expect).abs() < 0.01)
                    .flat_map(|(_, on)| on.iter().map(|&(x, t, _)| (x, t)))
                    .collect();
                for (j, &d) in durs.iter().enumerate() {
                    let k = sys.staves[j];
                    let st = &staves[k];
                    let (y, h) = (st.top - 1.0 * il, st.bottom - st.top + 2.0 * il);
                    let area = Some([m.left, y, m.right - m.left, h]);
                    // jede Stimme muss aufgehen (auch die zweite, sonst bleibt ein fehlender Ton unbemerkt)
                    let mut bad: Option<(u8, f64)> = None;
                    for (v, on) in &all[j] {
                        let tot: f64 = on.iter().map(|e| e.2).sum();
                        if (tot - expect).abs() > 0.01 && bad.is_none() {
                            bad = Some((*v, tot));
                        }
                    }
                    let Some((voice, tot)) = bad else { continue };
                    if tot < expect - 0.01 && split(si, i, j, d) {
                        continue;
                    }
                    // Fehlerstelle: erster Einsatz, der zeitlich nicht zu einer gleich stehenden Note einer
                    // richtigen Stimme passt – der Fehler liegt in der Note davor
                    let on = &all[j].iter().find(|(v, _)| *v == voice).map(|(_, o)| o.clone()).unwrap_or_default();
                    let mut suspect: Option<f64> = None;
                    for (n, &(x, t, _)) in on.iter().enumerate() {
                        if let Some(&(_, tr)) = reference.iter().filter(|r| (r.0 - x).abs() < 0.6 * il).min_by(|a, b| (a.0 - x).abs().total_cmp(&(b.0 - x).abs())) {
                            if (tr - t).abs() > 0.01 {
                                suspect = Some(if n > 0 { on[n - 1].0 } else { x });
                                break;
                            }
                        }
                    }
                    let voice = if all[j].len() > 1 { Some(voice) } else { None };
                    let missing = Some(expect - tot);
                    if let Some(sx) = suspect {
                        let x0 = (sx - 0.8 * il).max(m.left);
                        let kind = if tot < expect { "gap" } else { "overfull" };
                        out.push(omr_core::report::Check { kind, x: x0, y, w: m.right - x0, h, staff: k, measure: Some(mi), missing, guess: None, area, voice });
                    } else if tot < expect - 0.01 {
                        // größte Lücke zwischen Ereignissen (inkl. Taktanfang/-ende)
                        let mut xs: Vec<f64> = on.iter().map(|e| e.0).collect();
                        xs.push(m.left + 0.5 * il);
                        xs.push(m.right);
                        xs.sort_by(f64::total_cmp);
                        let (a, bb) = xs.windows(2).map(|w| (w[0], w[1])).max_by(|p, q| (p.1 - p.0).total_cmp(&(q.1 - q.0))).unwrap_or((m.left, m.right));
                        let (mut x0, mut x1) = (a + 0.7 * il, bb - 0.7 * il);
                        if x1 - x0 < 1.5 * il {
                            let c = (a + bb) / 2.0;
                            x0 = c - 0.75 * il;
                            x1 = c + 0.75 * il;
                        }
                        out.push(omr_core::report::Check { kind: "gap", x: x0, y, w: x1 - x0, h, staff: k, measure: Some(mi), missing, guess: None, area, voice });
                    } else {
                        out.push(omr_core::report::Check { kind: "overfull", x: m.left, y, w: m.right - m.left, h, staff: k, measure: Some(mi), missing, guess: None, area, voice });
                    }
                }
            }
            mi += 1;
        }
    }
    out
}

// ============================================================================ MusicXML

/// Vorschlagsnoten haben eigene Ereignisnummern ab hier (Kennung im MusicXML, `NoteView::ev`)
const GRACE_ID: usize = 1000;
const DIV: i64 = 24; // Divisions pro Viertel (Zweiunddreißigstel = 3, Triolen-Sechzehntel = 4)

/// Wohin die weiteren Strophen in der Ausgabe kommen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VerseLayout {
    /// wie im Original: Strophenblock bleibt Block, Strophen unter den Noten bleiben dort
    #[default]
    Auto,
    /// alle Strophen unter die Noten (Strophenblock wird getrennt und verteilt)
    Notes,
    /// nur die 1. Strophe unter den Noten, alle weiteren als Textblock am Ende
    Block,
}

impl VerseLayout {
    pub fn parse(s: &str) -> Self {
        match s {
            "notes" => Self::Notes,
            "block" => Self::Block,
            _ => Self::Auto,
        }
    }
}

/// Strophen ab 2 unter den Noten als Text („2. Heu-te geht …“ → „2. Heute geht …“) herauslösen.
fn verses_to_block(page: &mut PageMusic) -> Vec<String> {
    let mut stanzas: std::collections::BTreeMap<u8, (usize, String)> = Default::default(); // Strophe → (Silben, Text)
    // Stimme mit den meisten Silben je Strophe
    let mut per: HashMap<(u8, usize), Vec<(String, &'static str)>> = HashMap::new();
    for sys in &page.systems {
        for m in &sys.measures {
            for (j, ev) in m.staves.iter().enumerate() {
                for e in ev {
                    for l in e.lyrics.iter().filter(|l| l.verse >= 2) {
                        per.entry((l.verse, j)).or_default().push((l.text.clone(), l.syllabic));
                    }
                }
            }
        }
    }
    for ((v, _), syl) in per {
        let mut t = String::new();
        for (txt, sy) in &syl {
            t.push_str(txt);
            if matches!(*sy, "single" | "end") {
                t.push(' ');
            }
        }
        let t = t.trim().to_string();
        if stanzas.get(&v).is_none_or(|(n, _)| syl.len() > *n) {
            stanzas.insert(v, (syl.len(), t));
        }
    }
    for sys in &mut page.systems {
        for m in &mut sys.measures {
            for ev in &mut m.staves {
                for e in ev {
                    e.lyrics.retain(|l| l.verse < 2);
                }
            }
        }
    }
    stanzas.into_iter().map(|(v, (_, t))| format!("{v}. {t}")).collect()
}

pub struct ScoreMeta<'a> {
    pub title: &'a str,
    pub verses: VerseLayout,
    /// Seitenlayout je Seite (gleiche Reihenfolge wie `pages`) – damit die Datei wie das Original aussieht
    pub layout: Vec<PageLayout<'a>>,
}

/// Geometrie einer Seite in Pixeln des aufbereiteten Bildes.
pub struct PageLayout<'a> {
    pub width: f64,
    pub height: f64,
    pub interline: f64,
    pub staves: &'a [Staff],
    pub texts: &'a [crate::ocr::TextBox],
}

/// Umrechnung Pixel → MusicXML-Zehntel (10 Zehntel = 1 Linienabstand).
struct Geo {
    page_w: f64,
    page_h: f64,
    left: f64,
    right: f64,
    top: f64,
    mm_per_tenth: f64,
}

/// Schreibt MusicXML (partwise). Eine Stimme pro Notenzeile innerhalb eines Systems;
/// Systeme mit weniger Notenzeilen bekommen für fehlende Stimmen Ganztaktpausen.
pub fn to_musicxml(pages: &[PageMusic], meta: &ScoreMeta) -> String {
    // Strophen je nach Wunsch unter die Noten legen oder als Block ans Ende
    let mut owned: Vec<PageMusic> = pages.to_vec();
    let mut extra_blocks: Vec<Vec<String>> = vec![vec![]; owned.len()];
    match meta.verses {
        VerseLayout::Auto => {}
        VerseLayout::Notes => {
            for (p, l) in owned.iter_mut().zip(&meta.layout) {
                attach_verse_block(p, l.texts);
            }
        }
        VerseLayout::Block => {
            for (i, p) in owned.iter_mut().enumerate() {
                extra_blocks[i] = verses_to_block(p);
            }
        }
    }
    carry_meters(&mut owned);
    let pages: &[PageMusic] = &owned;
    let mut time = infer_time(pages).unwrap_or((4, 4));
    // gedrucktes C/¢: Zeichen übernehmen, Länge aus den Takten (alte Drucke: ¢ mit 4 Halben)
    let symbol = pages.iter().flat_map(|p| &p.systems).find_map(|s| s.time_symbol);
    if symbol == Some("cut") {
        let eighths = time.0 * 8 / time.1;
        if eighths % 4 == 0 {
            time = (eighths / 4, 2);
        }
    }
    // C und ¢ stehen nie vor einem Dreiertakt: dann war es ein anderes Zeichen
    let symbol = symbol.filter(|_| (time.0 * 4 / time.1.max(1)) % 2 == 0);
    let time_attr = symbol.map(|s| format!(" symbol=\"{s}\"")).unwrap_or_default();
    let parts = pages
        .iter()
        .flat_map(|p| p.systems.iter().map(|s| s.staves.len()))
        .max()
        .unwrap_or(1)
        .max(1);
    let measure_q = time.0 as f64 * 4.0 / time.1 as f64;

    let mut x = String::new();
    x.push_str(r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<!DOCTYPE score-partwise PUBLIC "-//Recordare//DTD MusicXML 4.0 Partwise//EN" "http://www.musicxml.org/dtds/partwise.dtd">
<score-partwise version="4.0">
"#);
    let _ = writeln!(x, "  <work><work-title>{}</work-title></work>", esc(meta.title));
    x.push_str("  <identification><encoding><software>WMucon</software></encoding></identification>\n");

    // ---- Seitenlayout wie im Original (aus der ersten Seite mit Notenzeilen)
    let geo = meta.layout.iter().find(|l| !l.staves.is_empty()).map(|l| {
        let k = 10.0 / l.interline.max(1.0);
        let left = l.staves.iter().map(|s| s.left).fold(f64::MAX, f64::min) * k;
        let right = (l.width - l.staves.iter().map(|s| s.right).fold(f64::MIN, f64::max)) * k;
        let page_w = l.width * k;
        let page_h = l.height * k;
        Geo { page_w, page_h, left, right, top: page_h * 0.04, mm_per_tenth: 210.0 / page_w }
    });
    if let Some(g) = &geo {
        let _ = writeln!(
            x,
            "  <defaults><scaling><millimeters>{:.3}</millimeters><tenths>40</tenths></scaling><page-layout><page-height>{:.1}</page-height><page-width>{:.1}</page-width><page-margins type=\"both\"><left-margin>{:.1}</left-margin><right-margin>{:.1}</right-margin><top-margin>{:.1}</top-margin><bottom-margin>{:.1}</bottom-margin></page-margins></page-layout></defaults>",
            g.mm_per_tenth * 40.0, g.page_h, g.page_w, g.left, g.right, g.top, g.page_h * 0.04
        );
        // freie Texte (Titel, Strophenblöcke, Fußnoten) an ihrer Stelle auf der Seite
        for (pi, l) in meta.layout.iter().enumerate() {
            // alle Seiten auf die Breite der ersten Seite skalieren
            let k = g.page_w / l.width;
            for t in l.texts.iter().filter(|t| matches!(t.role, "Title" | "Text")) {
                let size_pt = (t.h * k * g.mm_per_tenth / 0.3528 * 0.72).clamp(6.0, 36.0);
                let (dx, justify) = if t.role == "Title" { ((t.x + t.w / 2.0) * k, "center") } else { (t.x * k, "left") };
                let _ = writeln!(
                    x,
                    "  <credit page=\"{}\"><credit-type>{}</credit-type><credit-words default-x=\"{:.1}\" default-y=\"{:.1}\" font-size=\"{:.1}\" justify=\"{justify}\" valign=\"top\">{}</credit-words></credit>",
                    pi + 1,
                    match t.role {
                        "Title" => "title",
                        "Verse" => "lyrics",
                        _ if t.x > l.width * 0.5 && l.staves.first().is_some_and(|s| t.y < s.top) => "composer",
                        _ => "rights",
                    },
                    dx,
                    g.page_h - t.y * k,
                    size_pt,
                    esc(&t.text)
                );
            }
        }
    }
    // Spielanweisungen (Tempo, Ausdruck) → <direction> am Takt darunter
    let mut directions: HashMap<(usize, usize, usize, usize), Vec<String>> = HashMap::new(); // Seite, System, Takt, Stimme
    for (pi, (page, l)) in pages.iter().zip(meta.layout.iter()).enumerate() {
        for t in l.texts.iter().filter(|t| t.role == "Direction") {
            let target = page.systems.iter().enumerate().flat_map(|(si, sys)| {
                sys.staves.iter().enumerate().map(move |(j, &k)| (si, j, k))
            })
            .filter(|&(_, _, k)| l.staves[k].top > t.y)
            .min_by(|a, b| (l.staves[a.2].top - t.y).total_cmp(&(l.staves[b.2].top - t.y)));
            if let Some((si, j, _)) = target {
                let cx = t.x + t.w / 2.0;
                let mi = page.systems[si].measures.iter().position(|m| cx < m.right).unwrap_or(0);
                directions.entry((pi, si, mi, j)).or_default().push(t.text.clone());
            }
        }
    }
    // Stimmennamen aus dem ersten System („Instrumentum I“ links über der Zeile), sonst unsichtbar
    let mut names: Vec<Option<String>> = vec![None; parts];
    if let (Some(page), Some(l)) = (pages.first(), meta.layout.first()) {
        if let Some(sys) = page.systems.first() {
            for (j, &k) in sys.staves.iter().enumerate() {
                let st = &l.staves[k];
                let il = crate::raster::interline(st);
                names[j] = l
                    .texts
                    .iter()
                    .filter(|t| t.role == "PartName" && t.y + t.h <= st.top + 0.5 * il && t.y + t.h > st.top - 3.5 * il)
                    .min_by(|a, b| (st.top - a.y).total_cmp(&(st.top - b.y)))
                    .map(|t| t.text.trim_end_matches(['*', ')', ' ']).trim().to_string());
            }
        }
    }
    x.push_str("  <part-list>\n");
    // Stimmgruppen aus dem System mit den meisten Stimmen
    let groups: Vec<PartGroup> = pages
        .iter()
        .flat_map(|p| p.systems.iter())
        .filter(|s| s.staves.len() == names.len())
        .map(|s| s.groups.clone())
        .next()
        .unwrap_or_default();
    for (p, name) in names.iter().enumerate() {
        for (gi, g) in groups.iter().enumerate().filter(|(_, g)| g.first == p) {
            let _ = writeln!(
                x,
                "    <part-group type=\"start\" number=\"{}\"><group-symbol>{}</group-symbol><group-barline>{}</group-barline></part-group>",
                gi + 1,
                g.symbol,
                g.barline
            );
        }
        match name {
            Some(n) => {
                let _ = writeln!(x, "    <score-part id=\"P{}\"><part-name>{}</part-name></score-part>", p + 1, esc(n));
            }
            None => {
                let _ = writeln!(x, "    <score-part id=\"P{}\"><part-name print-object=\"no\">Stimme {}</part-name></score-part>", p + 1, p + 1);
            }
        }
        for (gi, _) in groups.iter().enumerate().filter(|(_, g)| g.last == p).collect::<Vec<_>>().into_iter().rev() {
            let _ = writeln!(x, "    <part-group type=\"stop\" number=\"{}\"/>", gi + 1);
        }
    }
    x.push_str("  </part-list>\n");
    // Strophenblock je Seite: als mehrzeiliger Text unter dem letzten Takt der Seite (unterste Stimme)
    let verses: Vec<String> = meta
        .layout
        .iter()
        .zip(pages.iter())
        .enumerate()
        .map(|(pi, (l, pg))| {
            let mut v: Vec<String> = if pg.verses_mapped { vec![] } else { l.texts.iter().filter(|t| t.role == "Verse").map(|t| t.text.clone()).collect() };
            // aus den Noten gelöste Strophen, sofern der Block sie nicht schon enthält
            for extra in extra_blocks.get(pi).cloned().unwrap_or_default() {
                let num: String = extra.chars().take_while(|c| c.is_ascii_digit()).collect();
                if !v.iter().any(|b| b.trim_start().starts_with(&format!("{num}."))) {
                    v.push(extra);
                }
            }
            v.join("\n")
        })
        .collect();

    for p in 0..parts {
        let _ = writeln!(x, "  <part id=\"P{}\">", p + 1);
        let mut number = 0;
        let mut last_clef: Option<Clef> = None;
        let mut last_shift = 0;
        let mut last_key: Option<i32> = None;
        let mut last_meter = time;
        for (pi, page) in pages.iter().enumerate() {
            // Takt auf der Seite (wie in der Notenansicht) für die Kennungen der Noten
            let mut page_mi = 0usize;
            for (si, sys) in page.systems.iter().enumerate() {
                let lay = meta.layout.get(pi);
                for (mi, m) in sys.measures.iter().enumerate() {
                    number += 1;
                    page_mi += 1;
                    let page_m = page_mi - 1;
                    // Taktbreite wie im Original (erster Takt inkl. Schlüssel/Tonart)
                    let width = match (&geo, lay) {
                        (Some(g), Some(l)) if !l.staves.is_empty() => {
                            let k = g.page_w / l.width;
                            let left = if mi == 0 { sys.staves.iter().map(|&s| l.staves[s].left).fold(f64::MAX, f64::min) } else { m.left };
                            format!(" width=\"{:.1}\"", (m.right - left) * k)
                        }
                        _ => String::new(),
                    };
                    let _ = writeln!(x, "    <measure number=\"{number}\"{width}>");
                    if mi == 0 {
                        let brk = if number == 1 { "" } else if si == 0 && pi > 0 { " new-page=\"yes\"" } else { " new-system=\"yes\"" };
                        let mut inner = String::new();
                        if let (Some(g), Some(l)) = (&geo, lay.filter(|l| !l.staves.is_empty())) {
                            let k = g.page_w / l.width;
                            let st: Vec<&Staff> = sys.staves.iter().map(|&s| &l.staves[s]).collect();
                            let sl = st.iter().map(|s| s.left).fold(f64::MAX, f64::min) * k;
                            let sr = (l.width - st.iter().map(|s| s.right).fold(f64::MIN, f64::max)) * k;
                            let top = st[0].top * k;
                            let dist = if si == 0 {
                                format!("<top-system-distance>{:.1}</top-system-distance>", (top - g.top).max(0.0))
                            } else {
                                let prev = &page.systems[si - 1];
                                let pb = prev.staves.iter().map(|&s| l.staves[s].bottom).fold(f64::MIN, f64::max) * k;
                                format!("<system-distance>{:.1}</system-distance>", (top - pb).max(0.0))
                            };
                            if p == 0 {
                                inner.push_str(&format!(
                                    "<system-layout><system-margins><left-margin>{:.1}</left-margin><right-margin>{:.1}</right-margin></system-margins>{dist}</system-layout>",
                                    (sl - g.left).max(0.0),
                                    (sr - g.right).max(0.0)
                                ));
                            } else if let (Some(a), Some(b)) = (st.get(p - 1), st.get(p)) {
                                inner.push_str(&format!("<staff-layout><staff-distance>{:.1}</staff-distance></staff-layout>", ((b.top - a.bottom) * k).max(0.0)));
                            }
                        }
                        if !brk.is_empty() || !inner.is_empty() {
                            let _ = writeln!(x, "      <print{brk}>{inner}</print>");
                        }
                    }
                    let start_x = m.staves.get(p).and_then(|v| v.iter().map(|e| e.x).min_by(f64::total_cmp));
                    let clef = sys.clefs.get(p).copied().map(|c| start_x.map_or(c, |x| sys.clef_at(p, x)));
                    let key = if p < sys.keys.len() { sys.key_at(p, m.left + 1.0) } else { last_key.unwrap_or(0) };
                    let meter = if number == 1 && m.meter.is_some() { time } else { m.meter.or(sys.meter).unwrap_or(time) };
                    // gedruckt: jede andere Angabe; aus den Längen erschlossen: nur eine andere Länge am Zeilenanfang
                    let new_meter = number > 1 && if m.meter.is_some() { meter != last_meter } else { mi == 0 && meter_len(meter) != meter_len(last_meter) };
                    last_meter = meter;
                    let need_attr = number == 1 || (clef.is_some() && clef != last_clef) || Some(key) != last_key || new_meter;
                    if need_attr {
                        x.push_str("      <attributes>\n");
                        if number == 1 {
                            let _ = writeln!(x, "        <divisions>{DIV}</divisions>");
                        }
                        let _ = writeln!(x, "        <key><fifths>{key}</fifths></key>");
                        if new_meter {
                            let _ = writeln!(x, "        <time><beats>{}</beats><beat-type>{}</beat-type></time>", meter.0, meter.1);
                        } else if number == 1 && m.meter.is_none() && sys.meter.is_some() {
                            let _ = writeln!(x, "        <time><beats>{}</beats><beat-type>{}</beat-type></time>", meter.0, meter.1);
                        } else if number == 1 {
                            let _ = writeln!(x, "        <time{time_attr}><beats>{}</beats><beat-type>{}</beat-type></time>", time.0, time.1);
                        }
                        if let Some(c) = clef.or(if number == 1 { Some(Clef::Treble) } else { None }) {
                            let _ = writeln!(x, "        {}", clef_xml(c));
                            last_clef = Some(c);
                        }
                        x.push_str("      </attributes>\n");
                        last_key = Some(key);
                    }
                    // Faulenzer
                    let simile = m.marks.contains(&"simile");
                    let prev_simile = mi > 0 && sys.measures[mi - 1].marks.contains(&"simile");
                    if simile != prev_simile {
                        let ty = if simile { "start" } else { "stop" };
                        let _ = writeln!(x, "      <attributes><measure-style><measure-repeat type=\"{ty}\">{}</measure-repeat></measure-style></attributes>", if simile { "1" } else { "" });
                    }
                    // linker Taktstrich: Wiederholung vorwärts, Volta-Beginn
                    let rep_start = m.marks.contains(&"rep_start");
                    let end_start = m.ending.filter(|e| e.start);
                    if rep_start || end_start.is_some() {
                        x.push_str("      <barline location=\"left\">");
                        if rep_start {
                            x.push_str("<bar-style>heavy-light</bar-style>");
                        }
                        if let Some(e) = end_start {
                            let _ = write!(x, "<ending number=\"{}\" type=\"start\">{}.</ending>", e.number, e.number);
                        }
                        if rep_start {
                            x.push_str("<repeat direction=\"forward\"/>");
                        }
                        x.push_str("</barline>\n");
                    }
                    // Segno/Coda-Zeichen am Taktanfang (nur oberste Stimme)
                    if p == 0 {
                        if m.marks.contains(&"segno") {
                            x.push_str("      <direction placement=\"above\"><direction-type><segno/></direction-type><sound segno=\"segno\"/></direction>\n");
                        }
                        if m.marks.contains(&"coda") && !m.words.iter().any(|w| w.0 == "coda") {
                            x.push_str("      <direction placement=\"above\"><direction-type><coda/></direction-type><sound coda=\"coda\"/></direction>\n");
                        }
                    }
                    if let Some(ds) = directions.get(&(pi, si, mi, p)) {
                        for d in ds {
                            let _ = writeln!(x, "      <direction placement=\"above\"><direction-type><words font-style=\"italic\">{}</words></direction-type></direction>", esc(d));
                        }
                    }
                    match m.staves.get(p) {
                        Some(events) if !events.is_empty() => {
                            let two = events.iter().any(|e| e.voice == 2);
                            let mut prev: Option<u8> = None;
                            let mut sum = 0.0;
                            // Dynamik dieser Stimme, vor die erste Note an/hinter ihrer Stelle
                            let mut dyns: Vec<(f64, &'static str)> = m.dynamics.iter().filter(|d| d.0 == p).map(|d| (d.1, d.2)).collect();
                            dyns.sort_by(|a, b| a.0.total_cmp(&b.0));
                            let mut di = 0;
                            let beams = beam_marks(events, beat_group(time));
                            let graces: &[Event] = m.graces.get(p).map_or(&[], |g| g);
                            // sichtbare Vorzeichen in Leserichtung über Noten und Vorschlagsnoten
                            let all: Vec<Event> = events.iter().chain(graces).cloned().collect();
                            let accs = accidental_marks(&all, key);
                            // jede Vorschlagsnote steht vor der nächsten Note (Stimme 1 zuerst)
                            let target = |g: &Event| events.iter().enumerate().filter(|(_, e)| e.x > g.x).min_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.1.voice.cmp(&b.1.voice))).map(|(i, _)| i);
                            let staff_no = sys.staves.get(p).copied().unwrap_or(p);
                            let write_graces = |x: &mut String, at: Option<usize>, voice: u8| {
                                let list: Vec<usize> = (0..graces.len()).filter(|&g| target(&graces[g]) == at).collect();
                                for (n, &g) in list.iter().enumerate() {
                                    // mehrere hintereinander: mit Balken
                                    let beam = if list.len() < 2 { "" } else if n == 0 { "begin" } else if n + 1 == list.len() { "end" } else { "continue" };
                                    let levels = if beam.is_empty() { 0 } else { (1.0 / graces[list[0]].dur).log2().round().clamp(1.0, 3.0) as usize };
                                    let mut e = graces[g].clone();
                                    e.voice = voice;
                                    write_event(x, &e, two, &format!("n{pi}-{page_m}-{staff_no}-{}", GRACE_ID + g), &vec![beam; levels], &accs[events.len() + g]);
                                }
                            };
                            for (ei, e) in events.iter().enumerate() {
                                // Schlüsselwechsel vor dieser Note (nur in der ersten Stimme)
                                if prev.is_none_or(|v| v == e.voice) && e.voice.max(1) == 1 {
                                    let c = sys.clef_at(p, e.x);
                                    if last_clef.is_some_and(|l| l != c) {
                                        let _ = writeln!(x, "      <attributes>{}</attributes>", clef_xml(c));
                                        last_clef = Some(c);
                                    }
                                }
                                if e.voice.max(1) == 1 {
                                    let now = sys.shift_at(p, e.x);
                                    if now != last_shift {
                                        if last_shift != 0 {
                                            x.push_str("      <direction><direction-type><octave-shift type=\"stop\" size=\"8\"/></direction-type></direction>\n");
                                        }
                                        if now != 0 {
                                            let (place, ty) = if now > 0 { ("above", "down") } else { ("below", "up") };
                                            let _ = writeln!(x, "      <direction placement=\"{place}\"><direction-type><octave-shift type=\"{ty}\" size=\"8\"/></direction-type></direction>");
                                        }
                                        last_shift = now;
                                    }
                                }
                                if prev.is_none_or(|v| v == 1) {
                                    while di < dyns.len() && (dyns[di].0 <= e.x + 0.5 * DYN_X_SLACK || e.voice != 1) {
                                        if e.voice != 1 {
                                            break;
                                        }
                                        let _ = writeln!(x, "      <direction placement=\"below\"><direction-type><dynamics><{}/></dynamics></direction-type></direction>", dyns[di].1);
                                        di += 1;
                                    }
                                }
                                if prev.is_some_and(|v| v != e.voice) {
                                    let _ = writeln!(x, "      <backup><duration>{}</duration></backup>", ((sum * DIV as f64).round() as i64).max(1));
                                    sum = 0.0;
                                }
                                prev = Some(e.voice);
                                sum += e.gap + e.dur;
                                if e.gap > 0.0 {
                                    let voice = if two { format!("<voice>{}</voice>", e.voice) } else { String::new() };
                                    let _ = writeln!(x, "      <forward><duration>{}</duration>{voice}</forward>", ((e.gap * DIV as f64).round() as i64).max(1));
                                }
                                // Kennung: Seite, Takt auf der Seite, Notenzeile, Ereignis (Ergebnis-Ansicht ordnet so zu)
                                let id = format!("n{pi}-{page_m}-{}-{ei}", sys.staves.get(p).copied().unwrap_or(p));
                                write_graces(&mut x, Some(ei), e.voice);
                                write_event(&mut x, e, two, &id, &beams[ei], &accs[ei]);
                            }
                            write_graces(&mut x, None, events.last().map_or(1, |e| e.voice));
                            // übrige Dynamik (hinter der letzten Note) am Taktende
                            for d in &dyns[di..] {
                                let _ = writeln!(x, "      <direction placement=\"below\"><direction-type><dynamics><{}/></dynamics></direction-type></direction>", d.1);
                            }
                        }
                        _ => {
                            let d = (m.meter.or(sys.meter).map_or(measure_q, meter_len) * DIV as f64).round() as i64;
                            let _ = writeln!(x, "      <note><rest measure=\"yes\"/><duration>{d}</duration></note>");
                        }
                    }
                    // Strophenblock unter der letzten Zeile der Seite: am Anfang ihres ersten Takts
                    // (dort beginnt der Text auch im Druck), weit unter der untersten Stimme
                    let last_sys = si + 1 == page.systems.len() && mi == 0;
                    if last_sys && p + 1 == sys.staves.len().min(parts) {
                        if let Some(v) = verses.get(pi).filter(|v| !v.is_empty()) {
                            let _ = writeln!(x, "      <direction placement=\"below\"><direction-type><words default-y=\"-110\" justify=\"left\" font-size=\"10\">{}</words></direction-type><offset>1</offset></direction>", esc(v));
                        }
                    }
                    // Sprungtexte am Taktende (nur oberste Stimme)
                    if p == 0 {
                        for (kind, text) in &m.words {
                            let sound = match *kind {
                                "dc" => "<sound dacapo=\"yes\"/>",
                                "ds" => "<sound dalsegno=\"segno\"/>",
                                "fine" => "<sound fine=\"yes\"/>",
                                "tocoda" => "<sound tocoda=\"coda\"/>",
                                "coda" => "<sound coda=\"coda\"/>",
                                _ => "",
                            };
                            let _ = writeln!(x, "      <direction placement=\"above\"><direction-type><words font-style=\"italic\" font-weight=\"bold\">{}</words></direction-type>{sound}</direction>", esc(text));
                        }
                    }
                    // rechter Taktstrich: Wiederholung rückwärts, Volta-Ende, Doppel-/Schlussstrich
                    let rep_end = m.marks.contains(&"rep_end");
                    let end_stop = m.ending.filter(|e| e.stop);
                    if rep_end || end_stop.is_some() || m.bar_right.is_some() {
                        x.push_str("      <barline location=\"right\">");
                        let style = if rep_end { Some("light-heavy") } else { m.bar_right };
                        if let Some(st) = style {
                            let _ = write!(x, "<bar-style>{st}</bar-style>");
                        }
                        if let Some(e) = end_stop {
                            let _ = write!(x, "<ending number=\"{}\" type=\"{}\"/>", e.number, if e.closed { "stop" } else { "discontinue" });
                        }
                        if rep_end {
                            x.push_str("<repeat direction=\"backward\"/>");
                        }
                        x.push_str("</barline>\n");
                    }
                    x.push_str("    </measure>\n");
                }
            }
        }
        x.push_str("  </part>\n");
    }
    x.push_str("</score-partwise>\n");
    x
}

/// Dynamik gilt für die Note, unter der sie beginnt (etwas links davon ist üblich)
const DYN_X_SLACK: f64 = 30.0;

/// Länge einer Balkengruppe in Vierteln (wie MuseScore: 4/4 und ¢ in Halben, 6/8 … in punktierten Vierteln).
fn beat_group(time: (u32, u32)) -> f64 {
    match time {
        (b, 8) if b % 3 == 0 => 1.5,
        (4, 4) => 2.0,
        (_, 2) => 2.0,
        _ => 1.0,
    }
}

/// Balken je Ereignis (`begin`/`continue`/`end`/`forward hook`/`backward hook` je Balkenebene):
/// aufeinanderfolgende Achtel und kürzere derselben Stimme innerhalb einer Zählzeit-Gruppe.
fn beam_marks(events: &[Event], group: f64) -> Vec<Vec<&'static str>> {
    let mut out = vec![Vec::new(); events.len()];
    let flags = |e: &Event| -> usize {
        if !matches!(e.kind, EventKind::Note { .. }) {
            return 0;
        }
        match note_type(e.written()).0 {
            Some("eighth") => 1,
            Some("16th") => 2,
            Some("32nd") => 3,
            _ => 0,
        }
    };
    for v in [1u8, 2] {
        let mut idx: Vec<usize> = (0..events.len()).filter(|&i| events[i].voice.max(1) == v).collect();
        idx.sort_by(|&a, &b| events[a].x.total_cmp(&events[b].x));
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut t = 0.0;
        let mut start = 0.0;
        for i in idx {
            let e = &events[i];
            t += e.gap;
            let same = !cur.is_empty() && e.gap == 0.0 && ((start + 1e-6) / group).floor() == ((t + 1e-6) / group).floor();
            if flags(e) == 0 || !same {
                if cur.len() >= 2 {
                    groups.push(std::mem::take(&mut cur));
                }
                cur.clear();
            }
            if flags(e) > 0 {
                if cur.is_empty() {
                    start = t;
                }
                cur.push(i);
            }
            t += e.dur;
        }
        if cur.len() >= 2 {
            groups.push(cur);
        }
        for g in groups {
            let max = g.iter().map(|&i| flags(&events[i])).max().unwrap_or(1);
            for level in 1..=max {
                for (pos, &i) in g.iter().enumerate() {
                    let has = |p: usize| g.get(p).is_some_and(|&j| flags(&events[j]) >= level);
                    if !has(pos) {
                        continue;
                    }
                    let left = pos > 0 && has(pos - 1);
                    let right = has(pos + 1);
                    out[i].push(match (left, right, level) {
                        (_, _, 1) if pos == 0 => "begin",
                        (_, _, 1) if pos + 1 == g.len() => "end",
                        (_, _, 1) => "continue",
                        (false, true, _) => "begin",
                        (true, true, _) => "continue",
                        (true, false, _) => "end",
                        (false, false, _) if pos == 0 => "forward hook",
                        (false, false, _) => "backward hook",
                    });
                }
            }
        }
    }
    out
}

/// Sichtbare Vorzeichen je Ereignis und Ton (MusicXML `<accidental>`; Verovio zeichnet nur diese):
/// wo der Ton von der Tonart bzw. einem früheren Vorzeichen im selben Takt abweicht.
/// Fortgesetzte Haltebögen bekommen keins.
fn accidental_marks(events: &[Event], fifths: i32) -> Vec<Vec<Option<&'static str>>> {
    let mut out: Vec<Vec<Option<&'static str>>> = events
        .iter()
        .map(|e| match &e.kind {
            EventKind::Note { pitches, .. } => vec![None; pitches.len()],
            EventKind::Rest => vec![],
        })
        .collect();
    // in Leserichtung über beide Stimmen
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_by(|&a, &b| events[a].x.total_cmp(&events[b].x));
    let mut state: std::collections::HashMap<i32, i32> = std::collections::HashMap::new();
    for i in order {
        let e = &events[i];
        let EventKind::Note { pitches, .. } = &e.kind else { continue };
        for (j, p) in pitches.iter().enumerate() {
            let tied_in = e.arcs.iter().any(|a| a.tie && !a.start && (a.diatonic == p.diatonic || pitches.len() == 1));
            let current = state.get(&p.diatonic).copied().unwrap_or_else(|| key_alter(fifths, p.diatonic.rem_euclid(7)));
            if p.alter != current && !tied_in {
                out[i][j] = Some(match p.alter {
                    2 => "double-sharp",
                    1 => "sharp",
                    -1 => "flat",
                    -2 => "flat-flat",
                    _ => "natural",
                });
            }
            state.insert(p.diatonic, p.alter);
        }
    }
    out
}

fn write_event(x: &mut String, e: &Event, voices: bool, id: &str, beams: &[&str], accs: &[Option<&str>]) {
    let voice = if voices { format!("<voice>{}</voice>", e.voice) } else { String::new() };
    let d = ((e.dur * DIV as f64).round() as i64).max(1);
    let (ty, dots) = note_type(e.written());
    let ratio = if e.tuplet > 0 { "<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>" } else { "" };
    match &e.kind {
        EventKind::Rest => {
            let _ = write!(x, "      <note id=\"{id}\"><rest/><duration>{d}</duration>{voice}");
            if let Some(t) = ty {
                let _ = write!(x, "<type>{t}</type>");
            }
            for _ in 0..dots {
                x.push_str("<dot/>");
            }
            x.push_str(ratio);
            match e.tuplet {
                1 => x.push_str("<notations><tuplet type=\"start\"/></notations>"),
                3 => x.push_str("<notations><tuplet type=\"stop\"/></notations>"),
                _ => {}
            }
            x.push_str("</note>\n");
        }
        EventKind::Note { pitches, .. } => {
            for (i, p) in pitches.iter().enumerate() {
                if i == 0 {
                    let _ = write!(x, "      <note id=\"{id}\">");
                } else {
                    let _ = write!(x, "      <note id=\"{id}-{i}\">");
                }
                if e.grace {
                    x.push_str("<grace/>");
                }
                if i > 0 {
                    x.push_str("<chord/>");
                }
                let _ = write!(x, "<pitch><step>{}</step>", p.step());
                if p.alter != 0 {
                    let _ = write!(x, "<alter>{}</alter>", p.alter);
                }
                let _ = write!(x, "<octave>{}</octave></pitch>", p.octave());
                if !e.grace {
                    let _ = write!(x, "<duration>{d}</duration>");
                }
                let ties: Vec<&Arc> = e.arcs.iter().filter(|a| a.tie && (a.diatonic == p.diatonic || pitches.len() == 1)).collect();
                for a in &ties {
                    let _ = write!(x, "<tie type=\"{}\"/>", if a.start { "start" } else { "stop" });
                }
                x.push_str(&voice);
                if let Some(t) = ty {
                    let _ = write!(x, "<type>{t}</type>");
                }
                for _ in 0..dots {
                    x.push_str("<dot/>");
                }
                if let Some(a) = accs.get(i).copied().flatten() {
                    let _ = write!(x, "<accidental>{a}</accidental>");
                }
                x.push_str(ratio);
                if i == 0 {
                    for (l, b) in beams.iter().enumerate() {
                        let _ = write!(x, "<beam number=\"{}\">{b}</beam>", l + 1);
                    }
                }
                let slurs: Vec<&Arc> = if i == 0 { e.arcs.iter().filter(|a| !a.tie).collect() } else { vec![] };
                let marks: &[&'static str] = if i == 0 { &e.notations } else { &[] };
                let bracket = i == 0 && (e.tuplet == 1 || e.tuplet == 3);
                if !ties.is_empty() || !slurs.is_empty() || !marks.is_empty() || bracket {
                    x.push_str("<notations>");
                    if bracket {
                        let _ = write!(x, "<tuplet type=\"{}\"/>", if e.tuplet == 1 { "start" } else { "stop" });
                    }
                    let arts: Vec<&str> = marks
                        .iter()
                        .filter_map(|m| match *m {
                            "staccato" => Some("<staccato/>"),
                            "staccatissimo" => Some("<staccatissimo/>"),
                            "tenuto" => Some("<tenuto/>"),
                            "accent" => Some("<accent/>"),
                            "marcato" => Some("<strong-accent/>"),
                            "breath" => Some("<breath-mark/>"),
                            _ => None,
                        })
                        .collect();
                    if !arts.is_empty() {
                        let _ = write!(x, "<articulations>{}</articulations>", arts.concat());
                    }
                    let orns: Vec<&str> = marks
                        .iter()
                        .filter_map(|m| match *m {
                            "trill" => Some("<trill-mark/>"),
                            "mordent" => Some("<mordent/>"),
                            "inverted_mordent" => Some("<inverted-mordent/>"),
                            "turn" => Some("<turn/>"),
                            "tremolo" => Some("<tremolo type=\"single\">3</tremolo>"),
                            _ => None,
                        })
                        .collect();
                    if !orns.is_empty() {
                        let _ = write!(x, "<ornaments>{}</ornaments>", orns.concat());
                    }
                    if marks.contains(&"fermata") {
                        x.push_str("<fermata type=\"upright\"/>");
                    }
                    for a in &ties {
                        let _ = write!(x, "<tied type=\"{}\"/>", if a.start { "start" } else { "stop" });
                    }
                    for a in &slurs {
                        let _ = write!(
                            x,
                            "<slur type=\"{}\" number=\"{}\"{}/>",
                            if a.start { "start" } else { "stop" },
                            a.number,
                            if a.start { if a.above { " placement=\"above\"" } else { " placement=\"below\"" } } else { "" }
                        );
                    }
                    x.push_str("</notations>");
                }
                if i == 0 {
                    for l in &e.lyrics {
                        let _ = write!(
                            x,
                            "<lyric number=\"{}\"><syllabic>{}</syllabic><text>{}</text></lyric>",
                            l.verse,
                            l.syllabic,
                            esc(&l.text)
                        );
                    }
                }
                x.push_str("</note>\n");
            }
        }
    }
}

fn note_type(dur: f64) -> (Option<&'static str>, u8) {
    let table = [(8.0, "breve"), (4.0, "whole"), (2.0, "half"), (1.0, "quarter"), (0.5, "eighth"), (0.25, "16th"), (0.125, "32nd")];
    for (base, name) in table {
        if (dur - base).abs() < 1e-6 {
            return (Some(name), 0);
        }
        if (dur - base * 1.5).abs() < 1e-6 {
            return (Some(name), 1);
        }
    }
    (None, 0)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::syllables;

    #[test]
    fn syllable_split() {
        let t = "Grü - ße aus Köln, Stra- ße";
        let xs: Vec<f64> = (0..t.chars().count()).map(|i| i as f64).collect();
        let s: Vec<(String, &str)> = syllables(t, &xs).into_iter().map(|(a, b, _)| (a, b)).collect();
        assert_eq!(
            s,
            vec![
                ("Grü".into(), "begin"),
                ("ße".into(), "end"),
                ("aus".into(), "single"),
                ("Köln,".into(), "single"),
                ("Stra".into(), "begin"),
                ("ße".into(), "end"),
            ]
        );
    }
}

#[cfg(test)]
mod tests_verses {
    use super::*;

    fn note(x: f64, dur: f64, lyrics: Vec<Lyric>) -> Event {
        Event { x, dur, kind: EventKind::Note { pitches: vec![Pitch { diatonic: 30, alter: 0, own: false }], conf: 1.0 }, lyrics, voice: 1, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: None }
    }
    fn ly(verse: u8, syllabic: &'static str, text: &str) -> Lyric {
        Lyric { verse, syllabic, text: text.into() }
    }
    fn page(staves: Vec<Vec<Event>>) -> PageMusic {
        let n = staves.len();
        let m = MeasureMusic { left: 0.0, right: 100.0, staves, ..Default::default() };
        PageMusic { systems: vec![SystemMusic { meter: None, key_changes: vec![], clef_changes: vec![], ottavas: vec![], staves: (0..n).collect(), groups: vec![], time_symbol: None, clefs: vec![Clef::Treble; n], keys: vec![0; n], measures: vec![m] }], verses_mapped: false }
    }

    #[test]
    fn strophen_als_block() {
        let mut p = page(vec![vec![
            note(10.0, 1.0, vec![ly(1, "begin", "Fröh"), ly(2, "begin", "Heu")]),
            note(20.0, 1.0, vec![ly(1, "end", "lich"), ly(2, "end", "te")]),
            note(30.0, 2.0, vec![ly(1, "single", "soll"), ly(2, "single", "geht")]),
        ]]);
        let b = verses_to_block(&mut p);
        assert_eq!(b, ["2. Heute geht"]);
        assert!(p.systems[0].measures[0].staves[0].iter().all(|e| e.lyrics.iter().all(|l| l.verse == 1)));
    }

    #[test]
    fn takt_reparatur_mit_bezug() {
        // Stimme 1 stimmt (4 Viertel), Stimme 2 hat eine halbe Note als ganze gelesen
        let mut p = page(vec![
            vec![note(10.0, 1.0, vec![]), note(30.0, 1.0, vec![]), note(50.0, 2.0, vec![])],
            vec![note(10.0, 4.0, vec![]), note(50.0, 2.0, vec![])],
        ]);
        repair_rhythm(&mut p, 10.0);
        let d: Vec<f64> = p.systems[0].measures[0].staves[1].iter().map(|e| e.dur).collect();
        assert_eq!(d, [2.0, 2.0]);
    }

    #[test]
    fn gedruckte_taktangabe() {
        let n = |x: f64| note(x, 1.0, vec![]);
        let mut a = page(vec![vec![n(10.0), n(20.0)]]);
        a.systems[0].measures[0].meter = Some((6, 8));
        assert_eq!(infer_time(&[a.clone()]), Some((6, 8)));
        // Seite 2 ohne Angabe übernimmt sie nur, wenn die Takte passen
        let b = page(vec![vec![n(10.0), n(20.0), n(30.0)]]);
        let c = page(vec![vec![n(10.0), n(20.0), n(30.0), n(40.0)]]);
        let mut p = [a.clone(), b, c];
        carry_meters(&mut p);
        assert_eq!(p[1].systems[0].measures[0].meter, Some((6, 8)));
        assert_eq!(p[2].systems[0].measures[0].meter, None);
        let xml = to_musicxml(&p, &ScoreMeta { title: "", verses: Default::default(), layout: vec![] });
        assert!(xml.contains("<beats>6</beats><beat-type>8</beat-type>"));
    }

    #[test]
    fn vorschlagsnote_und_tonartwechsel_im_export() {
        let q = |x: f64| note(x, 1.0, vec![]);
        let mut p = page(vec![vec![q(10.0), q(30.0), q(50.0), q(70.0)]]);
        let mut g = note(27.0, 0.5, vec![]);
        g.grace = true;
        p.systems[0].measures[0].graces = vec![vec![g]];
        let mut m2 = p.systems[0].measures[0].clone();
        (m2.left, m2.right) = (100.0, 200.0);
        m2.graces.clear();
        m2.staves[0].iter_mut().for_each(|e| e.x += 100.0);
        p.systems[0].measures.push(m2);
        p.systems[0].key_changes = vec![(100.0, 3)];
        let xml = to_musicxml(&[p], &ScoreMeta { title: "", verses: Default::default(), layout: vec![] });
        assert_eq!(xml.matches("<grace/>").count(), 1);
        // steht vor der zweiten Note und hat keine Dauer
        let g = xml.find("<grace/>").unwrap();
        assert_eq!(xml[..g].matches("<duration>24</duration>").count(), 1);
        assert!(!xml[g..g + xml[g..].find("</note>").unwrap()].contains("<duration>"));
        assert!(xml.contains("<fifths>0</fifths>") && xml.contains("<fifths>3</fifths>"));
    }

    #[test]
    fn triolen_ohne_ziffer() {
        // Zeile 0: drei Achtel als Triole über einem Viertel, dann drei Viertel; Zeile 1 stimmt
        let e = |x: f64| note(x, 0.5, vec![]);
        let q = |x: f64| note(x, 1.0, vec![]);
        let mut p = page(vec![
            vec![e(10.0), e(17.0), e(24.0), e(31.0), e(38.0), e(45.0), q(52.0), q(73.0)],
            vec![q(10.0), q(31.0), q(52.0), q(73.0)],
        ]);
        repair_rhythm(&mut p, 10.0);
        let v = &p.systems[0].measures[0].staves[0];
        assert_eq!(v.iter().map(|e| e.tuplet).collect::<Vec<_>>(), [1, 2, 3, 1, 2, 3, 0, 0]);
        assert!(v[..6].iter().all(|e| (e.dur - 1.0 / 3.0).abs() < 1e-9 && (e.written() - 0.5).abs() < 1e-9));
    }

    #[test]
    fn zweite_stimme_beginnt_spaeter() {
        // Stimme 2 der unteren Zeile hat nur die dritte Zählzeit: Lücke davor statt Taktanfang
        let q = |x: f64| note(x, 1.0, vec![]);
        let mut low = vec![q(10.0), q(30.0), q(50.0), q(70.0), q(50.0)];
        low[4].voice = 2;
        let mut p = page(vec![vec![q(10.0), q(30.0), q(50.0), q(70.0)], low]);
        repair_rhythm(&mut p, 10.0);
        let v = p.systems[0].measures[0].staves[1].iter().find(|e| e.voice == 2).unwrap().clone();
        assert_eq!((v.gap, v.dur), (2.0, 1.0));
    }

    #[test]
    fn takt_reparatur_punkt_im_bild() {
        let mut p = page(vec![vec![note(10.0, 2.0, vec![]), note(40.0, 1.0, vec![]), note(60.0, 1.0, vec![])], vec![note(10.0, 2.0, vec![]), note(40.0, 2.0, vec![])]]);
        p.systems[0].measures[0].staves[0][1].dot_hint = true;
        // ohne Takt-Vorbild (4 Viertel häufigster Wert) – Zeile 0 hat 4, passt
        repair_rhythm(&mut p, 10.0);
        assert_eq!(p.systems[0].measures[0].staves[0][1].dur, 1.0);
    }
}

#[cfg(test)]
mod tests_syl {
    use super::syllabify;
    #[test]
    fn silben() {
        assert_eq!(syllabify("Kammer"), ["Kam", "mer"]);
        assert_eq!(syllabify("Gottes"), ["Got", "tes"]);
        assert_eq!(syllabify("zugute;"), ["zu", "gu", "te;"]);
        assert_eq!(syllabify("Freud"), ["Freud"]);
        assert_eq!(syllabify("Heute"), ["Heu", "te"]);
        assert_eq!(syllabify("schweben"), ["schwe", "ben"]);
        assert_eq!(syllabify("Menschen"), ["Men", "schen"]);
        assert_eq!(syllabify("Liebe"), ["Lie", "be"]);
    }
}

#[cfg(test)]
mod note_view_tests {
    use super::base_of;

    #[test]
    fn notenwerte_mit_punkten() {
        assert_eq!(base_of(1.0), ("quarter", 0));
        assert_eq!(base_of(3.0), ("half", 1));
        assert_eq!(base_of(0.75), ("eighth", 1));
        assert_eq!(base_of(1.75), ("quarter", 2));
        assert_eq!(base_of(4.0), ("whole", 0));
        assert_eq!(base_of(0.25), ("16th", 0));
    }
}

#[cfg(test)]
mod tests_unbarred {
    use super::*;

    fn n(x: f64, dur: f64) -> Event {
        Event { x, dur, kind: EventKind::Note { pitches: vec![Pitch { diatonic: 30, alter: 0, own: false }], conf: 1.0 }, lyrics: vec![], voice: 1, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: None }
    }

    fn page(staves: Vec<Vec<Event>>, symbol: Option<&'static str>) -> PageMusic {
        let k = staves.len();
        let m = MeasureMusic { left: 0.0, right: 200.0, staves, ..Default::default() };
        PageMusic { systems: vec![SystemMusic { meter: None, key_changes: vec![], clef_changes: vec![], ottavas: vec![], staves: (0..k).collect(), groups: vec![], time_symbol: symbol, clefs: vec![Clef::Treble; k], keys: vec![0; k], measures: vec![m] }], verses_mapped: false }
    }

    #[test]
    fn ohne_taktstriche_wird_geteilt() {
        // ¢, zwei Takte ohne Strich dazwischen: Halbe Halbe | punktierte Halbe Viertel
        let mut p = page(
            vec![vec![n(10.0, 2.0), n(40.0, 2.0), n(100.0, 3.0), n(160.0, 1.0)], vec![n(12.0, 1.5), n(25.0, 0.5), n(42.0, 2.0), n(101.0, 4.0)]],
            Some("cut"),
        );
        split_unbarred(&mut p, 10.0);
        let ms = &p.systems[0].measures;
        assert_eq!(ms.len(), 2);
        assert!(ms[0].right > 42.0 && ms[0].right < 100.0);
        assert_eq!(ms[0].durations(), vec![4.0, 4.0]);
        assert_eq!(ms[1].durations(), vec![4.0, 4.0]);
    }

    #[test]
    fn note_ueber_die_grenze_bleibt_ungeteilt() {
        let mut p = page(vec![vec![n(10.0, 3.0), n(60.0, 2.0), n(120.0, 3.0)], vec![n(12.0, 4.0), n(110.0, 4.0)]], Some("cut"));
        split_unbarred(&mut p, 10.0);
        assert_eq!(p.systems[0].measures.len(), 1);
    }
}

#[cfg(test)]
mod tests_beams {
    use super::*;

    fn n(x: f64, dur: f64) -> Event {
        Event { x, dur, kind: EventKind::Note { pitches: vec![Pitch { diatonic: 30, alter: 0, own: false }], conf: 1.0 }, lyrics: vec![], voice: 1, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: None }
    }

    #[test]
    fn achtel_je_halbe_gruppiert() {
        // 4/4: vier Achtel, Halbe → die vier Achtel unter einem Balken (eine Halbe)
        let ev = vec![n(1.0, 0.5), n(2.0, 0.5), n(3.0, 0.5), n(4.0, 0.5), n(5.0, 2.0)];
        let b = beam_marks(&ev, beat_group((4, 4)));
        assert!(b[4].is_empty());
        assert_eq!(b[0], vec!["begin"]);
        assert_eq!(b[1], vec!["continue"]);
        assert_eq!(b[3], vec!["end"]);
        // Viertel davor: die Achtel liegen über der Takthälfte → zwei Gruppen
        let ev = vec![n(0.0, 1.0), n(1.0, 0.5), n(2.0, 0.5), n(3.0, 0.5), n(4.0, 0.5), n(5.0, 1.0)];
        let b = beam_marks(&ev, beat_group((4, 4)));
        assert_eq!(b[2], vec!["end"]);
        assert_eq!(b[3], vec!["begin"]);
    }

    #[test]
    fn punktierte_achtel_mit_sechzehntel() {
        // punktierte Achtel + Sechzehntel: ein Balken, an der Sechzehntel ein Fähnchen-Stummel nach links
        let ev = vec![n(0.0, 0.75), n(1.0, 0.25), n(2.0, 1.0), n(3.0, 2.0)];
        let b = beam_marks(&ev, beat_group((4, 4)));
        assert_eq!(b[0], vec!["begin"]);
        assert_eq!(b[1], vec!["end", "backward hook"]);
    }

    #[test]
    fn keine_gruppe_ueber_die_takthaelfte() {
        // Viertel, Viertel, Achtel | Achtel … : die Achtel an der Halben-Grenze nicht verbinden
        let ev = vec![n(0.0, 1.0), n(1.0, 0.5), n(2.0, 0.5), n(3.0, 0.5), n(4.0, 0.5), n(5.0, 1.0)];
        let b = beam_marks(&ev, 1.0);
        assert_eq!(b[1], vec!["begin"]);
        assert_eq!(b[2], vec!["end"]);
        assert_eq!(b[3], vec!["begin"]);
    }
}

#[cfg(test)]
mod tests_accidentals {
    use super::*;

    fn n(x: f64, diatonic: i32, alter: i32) -> Event {
        Event { x, dur: 1.0, kind: EventKind::Note { pitches: vec![Pitch { diatonic, alter, own: false }], conf: 1.0 }, lyrics: vec![], voice: 1, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap: 0.0, grace: false, tri: false, up: None }
    }

    #[test]
    fn vorzeichen_nach_tonart_und_takt() {
        // F-Dur (ein ♭): H♭ ohne Zeichen, H mit ♮, danach H wieder ohne, Fis mit ♯
        let b = 4 * 7 + 6; // H4
        let f = 4 * 7 + 3; // F4
        let ev = vec![n(0.0, b, -1), n(1.0, b, 0), n(2.0, b, 0), n(3.0, f, 1)];
        let a = accidental_marks(&ev, -1);
        assert_eq!(a[0], vec![None]);
        assert_eq!(a[1], vec![Some("natural")]);
        assert_eq!(a[2], vec![None]);
        assert_eq!(a[3], vec![Some("sharp")]);
    }
}

#[cfg(test)]
mod tests_unisons {
    use super::*;

    fn n(x: f64, dur: f64, voice: u8, gap: f64, d: i32) -> Event {
        Event { x, dur, kind: EventKind::Note { pitches: vec![Pitch { diatonic: d, alter: 0, own: false }], conf: 1.0 }, lyrics: vec![], voice, arcs: vec![], dot_hint: false, fixed: false, notations: vec![], tuplet: 0, gap, grace: false, tri: false, up: None }
    }

    /// Halbe Note für beide, danach teilen sich die Stimmen: Die zweite bekommt die Halbe dazu.
    #[test]
    fn gemeinsamer_anfang() {
        let mut ev = vec![n(0.0, 2.0, 1, 0.0, 35), n(20.0, 1.0, 1, 0.0, 36), n(30.0, 1.0, 1, 0.0, 37), n(20.0, 2.0, 2, 2.0, 33)];
        fill_from_other(&mut ev);
        let two: Vec<&Event> = ev.iter().filter(|e| e.voice == 2).collect();
        assert_eq!(two.len(), 2);
        assert_eq!((two[0].dur, two[0].gap, two[1].gap), (2.0, 0.0, 0.0));
        assert!(matches!(&two[0].kind, EventKind::Note { pitches, .. } if pitches[0].diatonic == 35));
    }

    /// Passt keine Note genau in die Lücke, bleibt sie.
    #[test]
    fn luecke_bleibt() {
        let mut ev = vec![n(0.0, 4.0, 1, 0.0, 35), n(20.0, 2.0, 2, 2.0, 33)];
        fill_from_other(&mut ev);
        assert_eq!(ev.len(), 2);
    }
}
