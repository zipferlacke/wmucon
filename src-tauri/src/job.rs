//! Ein Erkennungsdurchlauf – komplett in der App (Crate `omr-engine`), parallel über die Seiten:
//! Seite aufbereiten → Notenlinien → (Texte) → Symbole → Musik → Bericht + MusicXML.
//! Danach können einzelne Bereiche mit einem Hinweis des Nutzers neu geprüft werden.

use omr_core::omr::{OmrBook, OmrSheet, Stack, Staff, Symbol, System};
use omr_core::report::{build_report, Report};
use omr_engine::music::{infer_time, measure_status, to_musicxml, PageLayout, PageMusic, ScoreMeta};
use omr_engine::ocr::{TextBox, TextLang};
use omr_engine::recognize::recognize_with_text;
use omr_engine::scale::Scale;
use omr_engine::{analyze_page, rebuild, recheck_region, Hint, PageAnalysis, Region};
use crate::i18n::{t2, tr};
use rayon::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: &'static str,
    pub message: String,
    /// 0..1, `None` = unbestimmt
    pub percent: Option<f64>,
    pub log: Option<String>,
}

/// Zustand einer Seite (wird bei „Bereich prüfen“ verändert).
#[derive(Clone)]
pub struct PageState {
    pub image: PathBuf,
    pub width: u32,
    pub height: u32,
    pub scale: Option<Scale>,
    pub staves: Vec<Staff>,
    pub notes: Vec<String>,
    pub texts: Vec<TextBox>,
    pub symbols: Vec<Symbol>,
    pub music: PageMusic,
}

#[derive(Clone)]
pub struct JobInfo {
    pub dir: PathBuf,
    pub title: String,
    pub pages: Vec<PageState>,
    pub musicxml: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisResult {
    pub job_id: String,
    pub input_name: String,
    pub report: Report,
    /// Absoluter Pfad zum aufbereiteten Seitenbild (für `convertFileSrc`)
    pub page_images: Vec<Option<String>>,
    pub has_musicxml: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecheckResult {
    pub report: Report,
    pub added: usize,
    pub removed: usize,
}

pub struct Ctx<'a> {
    pub cache_dir: PathBuf,
    /// Texterkennung (bereits geladen) – `None` = ohne Texte
    pub ocr: Option<&'a omr_engine::ocr::Ocr>,
    /// Sprache der Texte (`auto` = alle Zeichen, beide Schriften)
    pub text_lang: TextLang,
    pub cancel: &'a AtomicBool,
    pub emit: &'a (dyn Fn(Progress) + Sync),
}

impl Ctx<'_> {
    fn say(&self, stage: &'static str, message: impl Into<String>, percent: Option<f64>) {
        (self.emit)(Progress { stage, message: message.into(), percent, log: None });
    }
}

pub fn run(ctx: &Ctx, input: &Path) -> Result<(String, JobInfo, AnalysisResult), String> {
    if !input.is_file() {
        return Err(t2("Datei nicht gefunden: {}", "File not found: {}", &[&input.display().to_string()]));
    }
    let job_id = format!(
        "{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );
    let dir = ctx.cache_dir.join("jobs").join(&job_id);
    let pages_dir = dir.join("pages");
    std::fs::create_dir_all(&pages_dir).map_err(|e| t2("Arbeitsordner: {}", "Working folder: {}", &[&e.to_string()]))?;

    ctx.say("load", tr("Lade Datei …", "Loading file …"), Some(0.0));
    let sources = omr_engine::input::load(input).map_err(|e| e.to_string())?;
    let n = sources.len();
    ctx.say("analyze", t2("Erkenne {} Seite(n) …", "Recognizing {} page(s) …", &[&n.to_string()]), Some(0.05));

    let done = AtomicUsize::new(0);
    let pages: Vec<Result<PageState, String>> = sources
        .par_iter()
        .enumerate()
        .map(|(i, src)| {
            if ctx.cancel.load(Ordering::SeqCst) {
                return Err(tr("Abgebrochen.", "Cancelled.").to_string());
            }
            let a = analyze_page(src).map_err(|e| t2("Seite {}: {}", "Page {}: {}", &[&(i + 1).to_string(), &e.to_string()]))?;
            let image = pages_dir.join(format!("page-{}.png", i + 1));
            a.image.save(&image).map_err(|e| t2("Seite {}: {}", "Page {}: {}", &[&(i + 1).to_string(), &e.to_string()]))?;
            let state = recognize_page(&a, ctx.ocr, ctx.text_lang, image, a.notes.clone());
            let k = done.fetch_add(1, Ordering::SeqCst) + 1;
            let heads: usize = state.symbols.iter().filter(|s| s.kind == "head").count();
            (ctx.emit)(Progress {
                stage: "analyze",
                message: t2("Seite {} von {} erkannt", "Page {} of {} recognized", &[&k.to_string(), &n.to_string()]),
                percent: Some(0.05 + 0.9 * k as f64 / n as f64),
                log: Some(t2(
                    "Seite {}: {} Notenzeile(n), {} Noten, {} Textzeile(n){}",
                    "Page {}: {} staves, {} notes, {} text line(s){}",
                    &[
                        &(i + 1).to_string(),
                        &state.staves.len().to_string(),
                        &heads.to_string(),
                        &state.texts.len().to_string(),
                        &if state.notes.is_empty() { String::new() } else { format!(" – {}", state.notes.join(" ")) },
                    ],
                )),
            });
            Ok(state)
        })
        .collect();
    let pages: Vec<PageState> = pages.into_iter().collect::<Result<_, _>>()?;

    let input_name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = pages
        .iter()
        .flat_map(|p| p.texts.iter())
        .find(|t| t.role == "Title")
        .map(|t| t.text.clone())
        .unwrap_or_else(|| input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let mut job = JobInfo { dir, title, pages, musicxml: None };
    write_musicxml(&mut job);

    let result = AnalysisResult {
        job_id: job_id.clone(),
        input_name,
        report: make_report(&job.pages),
        page_images: job.pages.iter().map(|p| Some(p.image.display().to_string())).collect(),
        has_musicxml: job.musicxml.is_some(),
    };
    ctx.say("done", tr("Fertig.", "Done."), Some(1.0));
    Ok((job_id, job, result))
}

/// Texte lesen, Symbole und Musik erkennen.
fn recognize_page(a: &PageAnalysis, ocr: Option<&omr_engine::ocr::Ocr>, lang: TextLang, image: PathBuf, notes: Vec<String>) -> PageState {
    let texts = ocr.map(|o| o.read_lang(&a.image, &a.staves, lang)).unwrap_or_default();
    let rec = recognize_with_text(a, &texts);
    let (symbols, music) = match rec {
        Some(r) => (r.symbols.overlay, r.music),
        None => (vec![], PageMusic::default()),
    };
    PageState {
        image,
        width: a.image.width(),
        height: a.image.height(),
        scale: a.scale,
        staves: a.staves.clone(),
        notes,
        texts,
        symbols,
        music,
    }
}

/// MusicXML neu schreiben (nach dem Durchlauf und nach jeder Korrektur).
pub fn write_musicxml(job: &mut JobInfo) {
    let music: Vec<PageMusic> = job.pages.iter().map(|p| p.music.clone()).collect();
    if music.iter().all(|m| m.systems.is_empty()) {
        job.musicxml = None;
        return;
    }
    let layout = job
        .pages
        .iter()
        .map(|p| PageLayout {
            width: p.width as f64,
            height: p.height as f64,
            interline: p.scale.map(|s| s.interline as f64).unwrap_or(20.0),
            staves: &p.staves,
            texts: &p.texts,
        })
        .collect();
    let xml = to_musicxml(&music, &ScoreMeta { title: &job.title, layout });
    let path = job.dir.join("noten.musicxml");
    job.musicxml = std::fs::write(&path, xml).ok().map(|_| path);
}

/// „Schau hier nochmal“: Bereich mit Hinweis neu prüfen und die Seite neu erkennen.
pub fn recheck(
    job: &mut JobInfo,
    page: usize,
    region: Region,
    hint: Hint,
    ocr: Option<&omr_engine::ocr::Ocr>,
    lang: TextLang,
) -> Result<RecheckResult, String> {
    let st = job.pages.get(page).ok_or(tr("Seite gibt es nicht", "Page does not exist"))?.clone();
    let mut staves = st.staves.clone();
    let inside = |s: &Staff| {
        let cx = (s.left + s.right) / 2.0;
        let cy = (s.top + s.bottom) / 2.0;
        cx >= region.x && cx <= region.x + region.w && cy >= region.y && cy <= region.y + region.h
    };
    let img = image::open(&st.image).map_err(|e| e.to_string())?.to_luma8();

    let before = staves.len();
    let mut scale = st.scale;
    let (added, removed) = match hint {
        Hint::Nothing => {
            staves.retain(|s| !inside(s));
            (0, before - staves.len())
        }
        Hint::Staff => {
            let r = recheck_region(&img, region, hint, st.scale);
            let overlaps = |a: &Staff, b: &Staff| {
                let v = a.bottom.min(b.bottom) - a.top.max(b.top);
                let h = a.right.min(b.right) - a.left.max(b.left);
                v > 0.0 && h > 0.0
            };
            let mut removed = 0;
            for f in &r.staves {
                let len = staves.len();
                staves.retain(|s| !overlaps(s, f));
                removed += len - staves.len();
            }
            let added = r.staves.len();
            staves.extend(r.staves);
            if scale.is_none() {
                scale = r.scale;
            }
            (added, removed)
        }
    };
    staves.sort_by(|a, b| a.top.total_cmp(&b.top));
    // Seite mit neuen Notenlinien komplett neu erkennen (Texte bleiben, OCR nur falls neu nötig)
    let a = rebuild(img, scale, staves);
    // Texte neu lesen (Rollen hängen von den Notenzeilen ab), dann Noten mit den Texten erkennen
    let mut new_state = recognize_page(&a, ocr, lang, st.image.clone(), st.notes.clone());
    if ocr.is_none() {
        new_state.texts = st.texts;
    }
    job.pages[page] = new_state;
    write_musicxml(job);
    Ok(RecheckResult { report: make_report(&job.pages), added, removed })
}

/// Bericht für die Oberfläche aus dem aktuellen Seitenzustand bauen.
pub fn make_report(pages: &[PageState]) -> Report {
    let music: Vec<PageMusic> = pages.iter().map(|p| p.music.clone()).collect();
    let time = infer_time(&music);

    let book = OmrBook {
        sheets: pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut staves = p.staves.clone();
                for (k, s) in staves.iter_mut().enumerate() {
                    s.id = k as i64 + 1;
                }
                // Systeme aus der Musik-Erkennung (sonst: jede Notenzeile allein)
                let mut systems: Vec<System> = Vec::new();
                if p.music.systems.is_empty() {
                    for s in staves.iter_mut() {
                        s.system_id = s.id;
                        systems.push(System { id: s.id, staff_ids: vec![s.id], stacks: vec![], top: s.top, bottom: s.bottom });
                    }
                } else {
                    for (si, sys) in p.music.systems.iter().enumerate() {
                        let id = si as i64 + 1;
                        for &k in &sys.staves {
                            staves[k].system_id = id;
                        }
                        let top = sys.staves.iter().map(|&k| staves[k].top).fold(f64::MAX, f64::min);
                        let bottom = sys.staves.iter().map(|&k| staves[k].bottom).fold(f64::MIN, f64::max);
                        let stacks = sys
                            .measures
                            .iter()
                            .map(|m| Stack { id: None, left: m.left, right: m.right, abnormal: false })
                            .collect();
                        systems.push(System {
                            id,
                            staff_ids: sys.staves.iter().map(|&k| k as i64 + 1).collect(),
                            stacks,
                            top,
                            bottom,
                        });
                    }
                }
                let mut symbols = p.symbols.clone();
                for (j, s) in symbols.iter_mut().enumerate() {
                    s.id = j as i64 + 1;
                }
                for t in &p.texts {
                    symbols.push(Symbol {
                        id: symbols.len() as i64 + 1,
                        kind: if t.role == "Lyrics" { "lyric-item".into() } else { "sentence".into() },
                        shape: "TEXT".into(),
                        category: "text",
                        grade: Some(0.8),
                        x: t.x,
                        y: t.y,
                        w: t.w,
                        h: t.h,
                        text: Some(t.text.clone()),
                        role: Some(t.role.to_string()),
                        ..Default::default()
                    });
                }
                OmrSheet {
                    number: i as u32 + 1,
                    width: p.width,
                    height: p.height,
                    interline: p.scale.map(|s| s.interline.round() as i64),
                    staves,
                    systems,
                    symbols,
                    image_kind: Some("gray".into()),
                    image_png: None,
                }
            })
            .collect(),
    };
    let mut report = build_report(book, None, vec![]);

    // Takt-Ampel: passt die Taktlänge zur (erkannten) Taktart?
    let (mut agree, mut partial, mut differ) = (0, 0, 0);
    for (page, state) in report.pages.iter_mut().zip(pages) {
        let measures: Vec<_> = state.music.systems.iter().flat_map(|s| s.measures.iter()).collect();
        if measures.len() == page.measures.len() {
            let mut number = 0;
            for (mb, m) in page.measures.iter_mut().zip(measures) {
                number += 1;
                let (status, share) = measure_status(m, time);
                mb.status = status;
                mb.agreement = share;
                mb.number = Some(number.to_string());
                match status {
                    "agree" => agree += 1,
                    "partial" => partial += 1,
                    "differ" => differ += 1,
                    _ => {}
                }
            }
        }
        page.warnings.splice(0..0, state.notes.iter().cloned());
    }
    report.summary.agree = agree;
    report.summary.partial = partial;
    report.summary.differ = differ;
    if let Some((b, t)) = time {
        report.warnings.push(t2("Taktart erkannt: {}/{}.", "Time signature: {}/{}.", &[&b.to_string(), &t.to_string()]));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../crates/omr-engine/tests/fixtures").join(name)
    }

    #[test]
    fn run_and_recheck() {
        let tmp = std::env::temp_dir().join(format!("wmucon-job-{}", std::process::id()));
        let cancel = AtomicBool::new(false);
        let events = Mutex::new(Vec::<Progress>::new());
        let emit = |p: Progress| events.lock().unwrap().push(p);
        let ctx = Ctx { cache_dir: tmp.clone(), ocr: None, text_lang: TextLang::Auto, cancel: &cancel, emit: &emit };

        let (_, mut job, res) = run(&ctx, &fixture("score1.pdf")).expect("Durchlauf");
        let p = &res.report.pages[0];
        assert_eq!(p.staves.len(), 6);
        let heads = p.symbols.iter().filter(|s| s.kind == "head").count();
        assert!(heads > 40, "nur {heads} Köpfe");
        assert_eq!(p.measures.len(), 16);
        assert!(p.measures.iter().filter(|m| m.status == "agree").count() >= 14, "Takt-Ampel");
        assert!(res.has_musicxml);
        assert!(job.musicxml.as_ref().unwrap().is_file());
        assert_eq!(events.lock().unwrap().last().unwrap().stage, "done");

        // eine Notenzeile „wegklicken“ …
        let s = p.staves[0].clone();
        let region = Region { x: s.left - 10.0, y: s.top - 20.0, w: s.right - s.left + 20.0, h: s.bottom - s.top + 40.0 };
        let r = recheck(&mut job, 0, region, Hint::Nothing, None, TextLang::Auto).unwrap();
        assert_eq!((r.added, r.removed), (0, 1));
        assert_eq!(r.report.pages[0].staves.len(), 5);
        // … und mit „Hier ist ein Notensystem“ wiederfinden – Noten werden neu erkannt
        let r = recheck(&mut job, 0, region, Hint::Staff, None, TextLang::Auto).unwrap();
        assert_eq!(r.added, 1);
        assert_eq!(r.report.pages[0].staves.len(), 6);
        assert_eq!(r.report.pages[0].measures.len(), 16);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
