//! Ein Erkennungsdurchlauf – komplett in der App (Crate `omr-engine`), parallel über die Seiten:
//! Seite aufbereiten → Notenlinien → (Texte) → Symbole → Musik → Bericht + MusicXML.
//! Danach können einzelne Bereiche mit einem Hinweis des Nutzers neu geprüft werden.

use omr_core::report::Report;
use omr_engine::ocr::TextLang;
use omr_engine::session::{self, make_report, PageState};
use omr_engine::{analyze_page, Hint, Region};
use crate::i18n::{t2, tr};
use rayon::prelude::*;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: &'static str,
    pub message: String,
    /// 0..1, `None` = unbestimmt
    pub percent: Option<f64>,
    pub log: Option<String>,
    /// Schrittliste der Erkennung (`staves`, `ocr`, `symbols`) und Seitenzahl – einmal am Anfang
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<Vec<&'static str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<usize>,
    /// Seite (0-basiert) und Schritt, der gerade beginnt (`done` = Seite fertig)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<&'static str>,
    /// wirklich fertiger Anteil dieses Schritts (0..1), für die Restzeit
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frac: Option<f64>,
}

#[derive(Clone)]
pub struct JobInfo {
    pub dir: PathBuf,
    pub title: String,
    pub pages: Vec<PageState>,
    /// aufbereitete Seitenbilder (PNG im Arbeitsordner)
    pub images: Vec<PathBuf>,
    pub musicxml: Option<PathBuf>,
    /// Rückgängig/Wiederholen: frühere bzw. zurückgenommene Seitenstände (Seite, Stand)
    pub undo: Vec<(usize, PageState)>,
    pub redo: Vec<(usize, PageState)>,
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
    /// betroffene Seite (bei Rückgängig/Wiederholen dorthin wechseln)
    pub page: usize,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// So viele Schritte lassen sich zurücknehmen.
const HISTORY: usize = 50;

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
        (self.emit)(Progress { stage, message: message.into(), percent, log: None, ..Default::default() });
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
    // Plan für die Fortschrittsanzeige: diese Schritte je Seite
    let mut steps = vec!["staves"];
    if ctx.ocr.is_some() {
        steps.push("ocr");
    }
    steps.push("symbols");
    (ctx.emit)(Progress { stage: "plan", steps: Some(steps), pages: Some(n), ..Default::default() });

    let done = AtomicUsize::new(0);
    // Fortschritt je Seite (0..1, in Tausendsteln) – Seiten laufen parallel
    let frac: Vec<std::sync::atomic::AtomicU32> = (0..n).map(|_| std::sync::atomic::AtomicU32::new(0)).collect();
    let report = |i: usize, f: f64, stage: &'static str, step_frac: f64| {
        frac[i].store((f.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::SeqCst);
        let total: f64 = frac.iter().map(|a| a.load(Ordering::SeqCst) as f64 / 1000.0).sum::<f64>() / n.max(1) as f64;
        let what = match stage {
            "staves" => tr("Notenlinien suchen", "Finding staff lines"),
            "ocr" => tr("Texte lesen", "Reading text"),
            "symbols" => tr("Zeichen, Noten und Takte erkennen", "Recognizing symbols, notes and measures"),
            _ => tr("fertig", "done"),
        };
        (ctx.emit)(Progress {
            stage: "analyze",
            message: t2("Seite {} von {}: {}", "Page {} of {}: {}", &[&(i + 1).to_string(), &n.to_string(), what]),
            percent: Some(0.05 + 0.9 * total),
            log: None,
            page: Some(i),
            step: Some(match stage {
                "staves" | "ocr" | "symbols" => stage,
                _ => "done",
            }),
            frac: Some(step_frac), ..Default::default() });
    };
    let pages: Vec<Result<(PageState, PathBuf), String>> = sources
        .par_iter()
        .enumerate()
        .map(|(i, src)| {
            if ctx.cancel.load(Ordering::SeqCst) {
                return Err(tr("Abgebrochen.", "Cancelled.").to_string());
            }
            report(i, 0.0, "staves", 0.0);
            let a = analyze_page(src).map_err(|e| t2("Seite {}: {}", "Page {}: {}", &[&(i + 1).to_string(), &e.to_string()]))?;
            let image = pages_dir.join(format!("page-{}.png", i + 1));
            a.image.save(&image).map_err(|e| t2("Seite {}: {}", "Page {}: {}", &[&(i + 1).to_string(), &e.to_string()]))?;
            // Notenlinien ≈ 10 % der Seite, der Rest nach den Schritten der Erkennung
            let state = session::recognize_page_progress(&a, ctx.ocr, ctx.text_lang, &|stage, f, step_frac| report(i, 0.1 + 0.9 * f, stage, step_frac));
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
                )), ..Default::default() });
            Ok((state, image))
        })
        .collect();
    let (pages, images): (Vec<PageState>, Vec<PathBuf>) = pages.into_iter().collect::<Result<Vec<_>, _>>()?.into_iter().unzip();

    let input_name = input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let title = session::title_of(&pages).unwrap_or_else(|| input.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
    let mut job = JobInfo { dir, title, pages, images, musicxml: None, undo: vec![], redo: vec![] };
    write_musicxml(&mut job);

    let result = AnalysisResult {
        job_id: job_id.clone(),
        input_name,
        report: make_report(&job.pages),
        page_images: job.images.iter().map(|p| Some(p.display().to_string())).collect(),
        has_musicxml: job.musicxml.is_some(),
    };
    ctx.say("done", tr("Fertig.", "Done."), Some(1.0));
    Ok((job_id, job, result))
}

/// MusicXML neu schreiben (nach dem Durchlauf und nach jeder Korrektur).
pub fn write_musicxml(job: &mut JobInfo) {
    write_musicxml_with(job, session::VerseLayout::Auto);
}

/// MusicXML mit gewünschter Strophen-Anordnung schreiben (beim Export/Öffnen in MuseScore).
pub fn write_musicxml_with(job: &mut JobInfo, verses: session::VerseLayout) {
    job.musicxml = session::musicxml(&job.title, &job.pages, verses).and_then(|xml| {
        let path = job.dir.join("noten.musicxml");
        std::fs::write(&path, xml).ok().map(|_| path)
    });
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
    let img = image::open(&job.images[page]).map_err(|e| e.to_string())?.to_luma8();
    let (new_state, added, removed) = session::recheck_page(&st, img, region, hint, ocr, lang);
    let old = std::mem::replace(&mut job.pages[page], new_state);
    job.undo.push((page, old));
    if job.undo.len() > HISTORY {
        job.undo.remove(0);
    }
    job.redo.clear();
    write_musicxml(job);
    Ok(RecheckResult { report: make_report(&job.pages), added, removed, page, can_undo: !job.undo.is_empty(), can_redo: false })
}

/// Mehrere Zeichen-Korrekturen auf einmal (z. B. alle Noten eines Rechtecks), ein Schritt zum Zurücknehmen.
pub fn recheck_many(
    job: &mut JobInfo,
    page: usize,
    items: &[(Region, Hint)],
    ocr: Option<&omr_engine::ocr::Ocr>,
    lang: TextLang,
) -> Result<RecheckResult, String> {
    let st = job.pages.get(page).ok_or(tr("Seite gibt es nicht", "Page does not exist"))?.clone();
    let img = image::open(&job.images[page]).map_err(|e| e.to_string())?.to_luma8();
    let (new_state, added, removed) = session::recheck_many(&st, img, items, ocr, lang);
    let old = std::mem::replace(&mut job.pages[page], new_state);
    job.undo.push((page, old));
    if job.undo.len() > HISTORY {
        job.undo.remove(0);
    }
    job.redo.clear();
    write_musicxml(job);
    Ok(RecheckResult { report: make_report(&job.pages), added, removed, page, can_undo: !job.undo.is_empty(), can_redo: false })
}

/// Letzte Korrektur zurücknehmen (`redo = false`) bzw. wiederholen (`redo = true`).
/// `None`, wenn es nichts zurückzunehmen bzw. zu wiederholen gibt.
pub fn undo_redo(job: &mut JobInfo, redo: bool) -> Option<RecheckResult> {
    let (page, state) = if redo { job.redo.pop()? } else { job.undo.pop()? };
    let current = std::mem::replace(&mut job.pages[page], state);
    if redo {
        job.undo.push((page, current));
    } else {
        job.redo.push((page, current));
    }
    write_musicxml(job);
    Some(RecheckResult { report: make_report(&job.pages), added: 0, removed: 0, page, can_undo: !job.undo.is_empty(), can_redo: !job.redo.is_empty() })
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
        assert!(r.can_undo && !r.can_redo);

        // Rückgängig: wieder 5 Zeilen, nochmal: 6 → 5 → zurück; Wiederholen: 6
        let u = undo_redo(&mut job, false).unwrap();
        assert_eq!(u.report.pages[0].staves.len(), 5);
        assert!(u.can_redo);
        let u = undo_redo(&mut job, false).unwrap();
        assert_eq!(u.report.pages[0].staves.len(), 6);
        assert!(!u.can_undo);
        assert!(undo_redo(&mut job, false).is_none());
        let u = undo_redo(&mut job, true).unwrap();
        assert_eq!(u.report.pages[0].staves.len(), 5);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
