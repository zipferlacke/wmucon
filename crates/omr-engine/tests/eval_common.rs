#![allow(dead_code)]
use omr_engine::input::load;
use omr_engine::music::{bottom_line, key_alter, EventKind};
use omr_engine::page::analyze_page;
use omr_engine::recognize::recognize_with_text;
use omr_engine::symbols::Clef;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub type Tok = (Vec<(i32, i32)>, i64); // Tonhöhen (diatonisch, alter) – leer = Pause; Dauer in 1/4-Vierteln

fn truth_tokens(v: &Value) -> (Vec<(Clef, Vec<Vec<Tok>>)>, i64, i64) {
    let key = v["key"].as_i64().unwrap() as i32;
    let mut staves = Vec::new();
    for sys in v["systems"].as_array().unwrap() {
        for (j, st) in sys["staves"].as_array().unwrap().iter().enumerate() {
            let clef = if sys["clefs"][j] == "bass" { Clef::Bass } else { Clef::Treble };
            let mut measures = Vec::new();
            for m in st.as_array().unwrap() {
                let mut acc: HashMap<i32, i32> = HashMap::new();
                let mut toks = Vec::new();
                for e in m.as_array().unwrap() {
                    let dur = (e["dur"].as_f64().unwrap() * 4.0).round() as i64;
                    if e["t"] == "r" {
                        toks.push((vec![], dur));
                        continue;
                    }
                    let mut ps = Vec::new();
                    for (i, s) in e["steps"].as_array().unwrap().iter().enumerate() {
                        let d = bottom_line(clef) + s.as_i64().unwrap() as i32;
                        let alter = match e["acc"][i].as_str() {
                            Some("sharp") => { acc.insert(d, 1); 1 }
                            Some("flat") => { acc.insert(d, -1); -1 }
                            Some("natural") => { acc.insert(d, 0); 0 }
                            _ => *acc.get(&d).unwrap_or(&key_alter(key, d.rem_euclid(7))),
                        };
                        ps.push((d, alter));
                    }
                    ps.sort();
                    ps.dedup();
                    toks.push((ps, dur));
                }
                measures.push(toks);
            }
            staves.push((clef, measures));
        }
    }
    (staves, key as i64, v["beats"].as_i64().unwrap())
}

fn lcs<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut dp = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            dp[i][j] = if a[i - 1] == b[j - 1] { dp[i - 1][j - 1] + 1 } else { dp[i - 1][j].max(dp[i][j - 1]) };
        }
    }
    dp[a.len()][b.len()]
}

pub struct Score {
    pub truth: usize,
    pub found: usize,
    pub full: usize,
    pub pitch: usize,
    pub systems_ok: bool,
    pub lyr_truth: usize,
    pub lyr_ok: usize,
    /// Wiederholungen/Sprünge (rep_start, ending1, segno, dc …): soll / richtig / gefunden
    pub marks_truth: usize,
    pub marks_ok: usize,
    pub marks_found: usize,
    /// nach Notenwert: (Dauer in 16teln, soll, richtig gefunden)
    pub by_dur: Vec<(i64, usize, usize)>,
}

/// Texterkennung laden, falls WMUCON_MODELS auf einen Ordner mit den Modellen zeigt.
fn ocr() -> Option<omr_engine::ocr::Ocr> {
    let dir = std::path::PathBuf::from(std::env::var("WMUCON_MODELS").ok()?);
    let cyr = dir.join("eslav_PP-OCRv5_rec_mobile.onnx");
    omr_engine::ocr::Ocr::load(
        &dir.join("PP-OCRv6_det_small.onnx"),
        &dir.join("PP-OCRv6_rec_small.onnx"),
        cyr.is_file().then_some((cyr.as_path(), None)),
    )
    .ok()
}

pub fn evaluate_paths(img: &Path, json: &Path) -> Score {
    let truth: Value = serde_json::from_str(&std::fs::read_to_string(json).unwrap()).unwrap();
    let (tstaves, key, beats) = truth_tokens(&truth);
    let pages = load(img).unwrap();
    let a = analyze_page(&pages[0]).unwrap();
    let texts = ocr().map(|o| o.read(&a.image, &a.staves)).unwrap_or_default();
    // WMUCON_AI=modell.onnx: mit KI-Notenköpfen (Karte wird neben der Datei zwischengespeichert)
    // wie in der App: saubere Digitalseiten ohne KI-Karte
    let map = std::env::var("WMUCON_AI").ok().filter(|_| omr_engine::recognize::needs_ai(&a)).and_then(|m| {
        let cache = std::path::PathBuf::from(format!("{}.karte", img.display()));
        omr_engine::ai::cached(&cache, || {
            let model = omr_engine::ai::SegModel::load(std::path::Path::new(&m)).ok()?;
            omr_engine::recognize::segment(&a, &model)
        })
    });
    let r = omr_engine::recognize::recognize_full(&a, &texts, map.as_ref()).expect("Erkennung");
    let _ = recognize_with_text;

    // erkannte Notenzeilen in Seitenreihenfolge
    let mut det: Vec<(Clef, i32, Vec<Vec<Tok>>)> = vec![(Clef::Treble, 0, vec![]); a.staves.len()];
    for sys in &r.music.systems {
        for (j, &k) in sys.staves.iter().enumerate() {
            det[k].0 = sys.clefs[j];
            det[k].1 = sys.keys[j];
            for m in &sys.measures {
                let toks = m.staves[j]
                    .iter()
                    .map(|e| match &e.kind {
                        EventKind::Rest => (vec![], (e.dur * 4.0).round() as i64),
                        EventKind::Note { pitches, .. } => {
                            let mut ps: Vec<(i32, i32)> = pitches.iter().map(|p| (p.diatonic, p.alter)).collect();
                            ps.sort();
                            (ps, (e.dur * 4.0).round() as i64)
                        }
                    })
                    .collect();
                det[k].2.push(toks);
            }
        }
    }
    let sys_sizes: Vec<usize> = r.music.systems.iter().map(|s| s.staves.len()).collect();
    let truth_sizes: Vec<usize> = truth["systems"].as_array().unwrap().iter().map(|s| s["staves"].as_array().unwrap().len()).collect();

    let mut sc = Score {
        truth: 0, found: 0, full: 0, pitch: 0, systems_ok: sys_sizes == truth_sizes, lyr_truth: 0, lyr_ok: 0,
        marks_truth: 0, marks_ok: 0, marks_found: 0, by_dur: vec![],
    };
    // Wiederholungen/Sprünge je System vergleichen
    for (si, sys) in truth["systems"].as_array().unwrap().iter().enumerate() {
        let t: Vec<(i64, String)> = sys["marks"].as_array().map(|v| v.iter().map(|m| (m[0].as_i64().unwrap(), m[1].as_str().unwrap().to_string())).collect()).unwrap_or_default();
        let d: Vec<(i64, String)> = r.music.systems.get(si).map(|s| {
            s.measures.iter().enumerate().flat_map(|(mi, m)| m.marks.iter().map(move |k| (mi as i64, k.to_string()))).collect()
        }).unwrap_or_default();
        sc.marks_truth += t.len();
        sc.marks_found += d.len();
        let ok = t.iter().filter(|x| d.contains(x)).count();
        sc.marks_ok += ok;
        if std::env::var("OMR_DIFF").is_ok() && (ok < t.len() || d.len() > ok) {
            eprintln!("  Zeichen System {si}: soll {t:?}\n                   ist  {d:?}");
        }
    }
    // Liedtext: pro Notenzeile die Silbenfolge der Noten vergleichen
    let mut det_lyr: Vec<Vec<String>> = vec![vec![]; a.staves.len()];
    for sys in &r.music.systems {
        for (j, &k) in sys.staves.iter().enumerate() {
            for m in &sys.measures {
                for e in &m.staves[j] {
                    if let Some(l) = e.lyrics.first() {
                        det_lyr[k].push(format!("{}/{}", l.text, l.syllabic));
                    }
                }
            }
        }
    }
    let mut k = 0;
    for sys in truth["systems"].as_array().unwrap() {
        for st in sys["staves"].as_array().unwrap() {
            let t: Vec<String> = st
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|m| m.as_array().unwrap().iter())
                .filter_map(|e| e.get("lyric").map(|l| format!("{}/{}", l["text"].as_str().unwrap(), l["syl"].as_str().unwrap())))
                .collect();
            if !t.is_empty() {
                sc.lyr_truth += t.len();
                if let Some(d) = det_lyr.get(k) {
                    sc.lyr_ok += lcs(&t, d);
                    if std::env::var("OMR_DIFF").is_ok() && lcs(&t, d) < t.len() {
                        eprintln!("  Liedtext Zeile {k}: soll {t:?}\n                     ist  {d:?}");
                    }
                }
            }
            k += 1;
        }
    }
    let mut clef_ok = 0;
    let mut key_ok = 0;
    let mut meas_ok = 0;
    for (k, (tclef, tmeas)) in tstaves.iter().enumerate() {
        let Some((dclef, dkey, dmeas)) = det.get(k) else { continue };
        clef_ok += (dclef == tclef) as usize;
        key_ok += (*dkey as i64 == key) as usize;
        meas_ok += (dmeas.len() == tmeas.len()) as usize;
        if std::env::var("OMR_DIFF").is_ok() {
            for (mi, tm) in tmeas.iter().enumerate() {
                let dm = dmeas.get(mi).cloned().unwrap_or_default();
                if *tm != dm {
                    let f = |v: &Vec<Tok>| v.iter().map(|(p, d)| if p.is_empty() { format!("R{d}") } else { format!("{:?}{d}", p.iter().map(|(x, a)| format!("{}{}", x, if *a > 0 { "#" } else if *a < 0 { "b" } else { "" })).collect::<Vec<_>>()) }).collect::<Vec<_>>().join(" ");
                    eprintln!("  Zeile {k} Takt {mi}: soll {} | ist {}", f(tm), f(&dm));
                }
            }
        }
        let t: Vec<Tok> = tmeas.iter().flatten().cloned().collect();
        let d: Vec<Tok> = dmeas.iter().flatten().cloned().collect();
        sc.truth += t.len();
        sc.found += d.len();
        sc.full += lcs(&t, &d);
        // nach Notenwert: pro Takt die gefundenen Ereignisse gleicher Dauer zählen (Mehrfachmenge)
        for (mi, tm) in tmeas.iter().enumerate() {
            let mut dm: Vec<Tok> = dmeas.get(mi).cloned().unwrap_or_default();
            for tok in tm {
                let hit = dm.iter().position(|x| x == tok);
                if let Some(i) = hit {
                    dm.remove(i);
                }
                match sc.by_dur.iter_mut().find(|e| e.0 == tok.1) {
                    Some(e) => { e.1 += 1; e.2 += hit.is_some() as usize; }
                    None => sc.by_dur.push((tok.1, 1, hit.is_some() as usize)),
                }
            }
        }
        let tp: Vec<_> = t.iter().map(|x| x.0.clone()).collect();
        let dp: Vec<_> = d.iter().map(|x| x.0.clone()).collect();
        sc.pitch += lcs(&tp, &dp);
    }
    let time = omr_engine::music::infer_time(std::slice::from_ref(&r.music));
    eprintln!(
        "{}: Notenzeilen {}/{} Systeme {:?} vs {:?} | Schlüssel {clef_ok} Tonart {key_ok} Taktzahl ok {meas_ok} | Takt {:?} (soll {beats}/4) | Texte {}\n   Ereignisse soll {} gefunden {} | Tonhöhe+Dauer {:.1} % | nur Tonhöhe {:.1} % | Präzision {:.1} % | Liedtext {}/{}",
        img.display(), a.staves.len(), tstaves.len(), sys_sizes, truth_sizes, time, texts.len(),
        sc.truth, sc.found,
        100.0 * sc.full as f64 / sc.truth as f64,
        100.0 * sc.pitch as f64 / sc.truth as f64,
        100.0 * sc.full as f64 / sc.found.max(1) as f64,
        sc.lyr_ok, sc.lyr_truth,
    );
    sc
}

