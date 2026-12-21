//! WMucon – Tauri-Backend. Die Erkennung läuft komplett in der App (Crate `omr-engine`).
//!
//! Commands für das Frontend:
//! * `engine_status`, `load_settings`, `save_settings`
//! * `analyze`          – Datei erkennen, liefert den Bericht
//! * `recheck_region`   – „Schau hier nochmal“: Bereich mit Hinweis neu prüfen
//! * `export_musicxml`, `open_in_musescore`
//! * `model_status`     – sind die Textmodelle schon geladen?
//! * `startup_file`     – per Kommandozeile übergebene Datei
//! * `cancel_analysis`, `open_job_folder`

mod engines;
mod i18n;
mod job;
mod models;
mod settings;
#[cfg(target_os = "linux")]
mod pinch;

use job::{AnalysisResult, Ctx, JobInfo, Progress, RecheckResult};
use omr_engine::{Hint, Region};
use settings::Settings;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use omr_engine::ocr::Ocr;
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct AppState {
    jobs: Mutex<HashMap<String, JobInfo>>,
    cancel: AtomicBool,
    busy: AtomicBool,
    /// Texterkennung – einmal geladen, dann wiederverwendet
    ocr: Mutex<Option<Arc<Ocr>>>,
}

fn config_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_config_dir().map_err(|e| e.to_string())
}

/// Textmodelle laden (beim ersten Mal herunterladen). Fehler → ohne Texte bzw. ohne Kyrillisch weiter.
fn ensure_ocr(app: &AppHandle, cyrillic: bool, emit: &dyn Fn(Progress)) -> Option<Arc<Ocr>> {
    let state = app.state::<AppState>();
    if let Some(o) = state.ocr.lock().unwrap().clone() {
        // bereits geladen – nur neu laden, wenn Kyrillisch jetzt gewünscht ist und fehlt
        if !cyrillic || o.scripts().contains(&"cyrillic") {
            return Some(o);
        }
    }
    let data = app.path().app_data_dir().ok()?;
    let progress = |label: &str, p: f64| {
        emit(Progress {
            stage: "models",
            message: i18n::t2("Lade KI-Modell „{}“ (nur beim ersten Mal) … {} %", "Downloading AI model “{}” (first run only) … {} %", &[label, &format!("{:.0}", p * 100.0)]),
            percent: None,
            log: None, ..Default::default() })
    };
    let skip = |e: String| {
        emit(Progress { stage: "models", message: i18n::t2("Texterkennung übersprungen: {}", "Text recognition skipped: {}", &[&e]), percent: None, log: Some(e), ..Default::default() });
    };
    let latin = match models::ensure(&data, &models::LATIN, &progress) {
        Ok(p) => p,
        Err(e) => {
            skip(e);
            return None;
        }
    };
    let cyr = if cyrillic {
        match models::ensure(&data, &models::CYRILLIC, &progress) {
            Ok(p) => Some(p),
            Err(e) => {
                emit(Progress { stage: "models", message: i18n::t2("Kyrillische Texterkennung nicht verfügbar: {}", "Cyrillic text recognition unavailable: {}", &[&e]), percent: None, log: None, ..Default::default() });
                None
            }
        }
    } else {
        None
    };
    let cyr_arg = cyr.as_ref().map(|p| (p[0].as_path(), Some(p[1].as_path())));
    match Ocr::load(&latin[0], &latin[1], cyr_arg) {
        Ok(o) => {
            let o = Arc::new(o);
            *state.ocr.lock().unwrap() = Some(o.clone());
            Some(o)
        }
        Err(e) => {
            // defekte Dateien entfernen, damit sie beim nächsten Mal neu geladen werden
            for p in latin.iter().chain(cyr.iter().flatten()) {
                let _ = std::fs::remove_file(p);
            }
            skip(e.to_string());
            None
        }
    }
}

#[tauri::command]
fn load_settings(app: AppHandle) -> Result<Settings, String> {
    let s = Settings::load(&config_dir(&app)?);
    i18n::set(&s.language, &sys_locale());
    Ok(s)
}

/// Systemsprache fürs Frontend (für „auto“).
#[tauri::command]
fn system_language() -> String {
    sys_locale()
}

#[tauri::command]
fn save_settings(app: AppHandle, settings: Settings) -> Result<engines::EngineStatus, String> {
    settings.save(&config_dir(&app)?).map_err(|e| e.to_string())?;
    i18n::set(&settings.language, &sys_locale());
    Ok(engines::status(&settings))
}

#[tauri::command]
async fn engine_status(app: AppHandle) -> Result<engines::EngineStatus, String> {
    let s = Settings::load(&config_dir(&app)?);
    tauri::async_runtime::spawn_blocking(move || engines::status(&s))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn analyze(app: AppHandle, path: String) -> Result<AnalysisResult, String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        if state.busy.swap(true, Ordering::SeqCst) {
            return Err(i18n::tr("Es läuft bereits eine Erkennung.", "A recognition is already running.").to_string());
        }
        state.cancel.store(false, Ordering::SeqCst);

        let result = (|| {
            let cache_dir = handle.path().app_cache_dir().map_err(|e| e.to_string())?;
            let emitter = handle.clone();
            let emit = move |p: Progress| {
                let _ = emitter.emit("job-progress", p);
            };
            let settings = Settings::load(&config_dir(&handle)?);
            i18n::set(&settings.language, &sys_locale());
            let ocr = if settings.ocr { ensure_ocr(&handle, settings.cyrillic && matches!(settings.text_language.as_str(), "auto" | "uk"), &emit) } else { None };
            let text_lang = omr_engine::ocr::TextLang::parse(&settings.text_language);
            let ctx = Ctx { cache_dir, ocr: ocr.as_deref(), text_lang, cancel: &state.cancel, emit: &emit };
            job::run(&ctx, &PathBuf::from(&path))
        })();

        state.busy.store(false, Ordering::SeqCst);
        let (id, info, res) = result?;
        state.jobs.lock().unwrap().insert(id, info);
        Ok(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn recheck_region(
    app: AppHandle,
    job_id: String,
    page: usize,
    region: Region,
    hint: Hint,
) -> Result<RecheckResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ocr = state.ocr.lock().unwrap().clone();
        let lang = config_dir(&app)
            .map(|d| omr_engine::ocr::TextLang::parse(&Settings::load(&d).text_language))
            .unwrap_or_default();
        let mut jobs = state.jobs.lock().unwrap();
        let job = jobs
            .get_mut(&job_id)
            .ok_or(i18n::tr("Unbekannter Durchlauf – bitte Datei erneut erkennen lassen.", "Unknown run – please recognize the file again."))?;
        job::recheck(job, page, region, hint, ocr.as_deref(), lang)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Mehrere Korrekturen auf einmal (alle Noten eines Rechtecks übernehmen).
#[tauri::command]
async fn recheck_regions(app: AppHandle, job_id: String, page: usize, items: Vec<(Region, Hint)>) -> Result<RecheckResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let ocr = state.ocr.lock().unwrap().clone();
        let lang = config_dir(&app)
            .map(|d| omr_engine::ocr::TextLang::parse(&Settings::load(&d).text_language))
            .unwrap_or_default();
        let mut jobs = state.jobs.lock().unwrap();
        let job = jobs
            .get_mut(&job_id)
            .ok_or(i18n::tr("Unbekannter Durchlauf – bitte Datei erneut erkennen lassen.", "Unknown run – please recognize the file again."))?;
        job::recheck_many(job, page, &items, ocr.as_deref(), lang)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Noten im Rechteck (Lage, Notenwert) für „Bereich prüfen“ mit mehreren Noten.
#[tauri::command]
async fn region_notes(app: AppHandle, job_id: String, page: usize, region: Region) -> Result<Vec<omr_engine::session::RegionNote>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let jobs = state.jobs.lock().unwrap();
        let job = jobs
            .get(&job_id)
            .ok_or(i18n::tr("Unbekannter Durchlauf – bitte Datei erneut erkennen lassen.", "Unknown run – please recognize the file again."))?;
        let st = job.pages.get(page).ok_or(i18n::tr("Seite gibt es nicht", "Page does not exist"))?;
        let img = image::open(&job.images[page]).map_err(|e| e.to_string())?.to_luma8();
        Ok(omr_engine::session::region_notes(st, &img, region))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// „Was ist in diesem Rechteck?“ – wahrscheinlichste Zeichen (Klasse, Wahrscheinlichkeit).
#[tauri::command]
async fn classify_region(app: AppHandle, job_id: String, page: usize, region: Region) -> Result<Vec<(String, f32)>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let jobs = state.jobs.lock().unwrap();
        let job = jobs
            .get(&job_id)
            .ok_or(i18n::tr("Unbekannter Durchlauf – bitte Datei erneut erkennen lassen.", "Unknown run – please recognize the file again."))?;
        let st = job.pages.get(page).ok_or(i18n::tr("Seite gibt es nicht", "Page does not exist"))?;
        let img = image::open(&job.images[page]).map_err(|e| e.to_string())?.to_luma8();
        Ok(omr_engine::session::classify_region(st, &img, region))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Strg+Z / Strg+Umschalt+Z: letzte Korrektur zurücknehmen bzw. wiederholen.
#[tauri::command]
fn undo_redo(state: State<AppState>, job_id: String, redo: bool) -> Result<Option<RecheckResult>, String> {
    let mut jobs = state.jobs.lock().unwrap();
    let job = jobs
        .get_mut(&job_id)
        .ok_or(i18n::tr("Unbekannter Durchlauf – bitte Datei erneut erkennen lassen.", "Unknown run – please recognize the file again."))?;
    Ok(job::undo_redo(job, redo))
}

/// MusicXML mit den aktuellen Einstellungen (Strophen-Anordnung) neu schreiben und den Stand liefern.
fn fresh_job(app: &AppHandle, state: &State<AppState>, id: &str) -> Result<JobInfo, String> {
    let settings = Settings::load(&config_dir(app)?);
    let mut jobs = state.jobs.lock().unwrap();
    let job = jobs
        .get_mut(id)
        .ok_or_else(|| i18n::tr("Unbekannter Durchlauf – bitte Datei erneut erkennen lassen.", "Unknown run – please recognize the file again."))?;
    job::write_musicxml_with(job, omr_engine::session::VerseLayout::parse(&settings.verse_layout));
    Ok(job.clone())
}

/// Erkanntes MusicXML an einen Wunschort kopieren.
#[tauri::command]
fn export_musicxml(app: AppHandle, state: State<AppState>, job_id: String, dest: String) -> Result<String, String> {
    let info = fresh_job(&app, &state, &job_id)?;
    let src = info.musicxml.ok_or(i18n::tr("Es wurden noch keine Noten erkannt.", "No notes have been recognized yet."))?;
    let mut dest = PathBuf::from(dest);
    if dest.extension().is_none() {
        dest.set_extension("musicxml");
    }
    std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
    Ok(dest.display().to_string())
}

/// Versionshinweise (appdata/messages.json, beim Bauen eingebettet) für das Info-Fenster.
#[tauri::command]
fn changelog() -> &'static str {
    include_str!("../../appdata/messages.json")
}

/// Aktuelles MusicXML als Text (für die Ergebnis-Ansicht).
#[tauri::command]
fn musicxml_text(app: AppHandle, state: State<AppState>, job_id: String) -> Result<String, String> {
    let info = fresh_job(&app, &state, &job_id)?;
    let src = info.musicxml.ok_or(i18n::tr("Es wurden noch keine Noten erkannt.", "No notes have been recognized yet."))?;
    std::fs::read_to_string(src).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_in_musescore(app: AppHandle, state: State<AppState>, job_id: String) -> Result<(), String> {
    let info = fresh_job(&app, &state, &job_id)?;
    let file = info.musicxml.ok_or(i18n::tr("Es wurden noch keine Noten erkannt.", "No notes have been recognized yet."))?;
    let settings = Settings::load(&config_dir(&app)?);
    match engines::find_musescore(&settings) {
        Some(tool) => {
            let share = file.parent().map(PathBuf::from).unwrap_or_default();
            tool.command(&[&share])
                .arg(&file)
                .spawn()
                .map_err(|e| i18n::t2("MuseScore konnte nicht gestartet werden: {}", "Could not start MuseScore: {}", &[&e.to_string()]))?;
        }
        // Kein MuseScore gefunden → Standardprogramm für .musicxml
        None => tauri_plugin_opener::open_path(&file, None::<&str>).map_err(|e| e.to_string())?,
    }
    Ok(())
}

#[tauri::command]
fn model_status(app: AppHandle) -> Result<models::ModelStatus, String> {
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(models::status(&data))
}

/// Datei, die beim Start übergeben wurde (`wmucon noten.pdf`, „Öffnen mit …“).
#[tauri::command]
fn startup_file() -> Option<String> {
    std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .map(|p| p.display().to_string())
}

#[tauri::command]
fn cancel_analysis(state: State<AppState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn open_job_folder(state: State<AppState>, job_id: String) -> Result<(), String> {
    let dir = state
        .jobs
        .lock()
        .unwrap()
        .get(&job_id)
        .map(|j| j.dir.clone())
        .ok_or(i18n::tr("Unbekannter Durchlauf", "Unknown run"))?;
    tauri_plugin_opener::open_path(&dir, None::<&str>).map_err(|e| e.to_string())
}

/// Systemsprache (für Sprache „auto“).
fn sys_locale() -> String {
    std::env::var("LANG").or_else(|_| std::env::var("LC_ALL")).unwrap_or_default()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .setup(|app| {
            #[cfg(target_os = "linux")]
            if let Some(w) = tauri::Manager::get_webview_window(app, "main") {
                pinch::install(&w);
            }
            // Modell der früheren KI-Karte (~38 MB) aufräumen
            if let Ok(d) = app.path().app_data_dir() {
                models::remove_old(&d);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_settings,
            save_settings,
            engine_status,
            analyze,
            recheck_region,
            undo_redo,
            classify_region,
            region_notes,
            recheck_regions,
            export_musicxml,
            musicxml_text,
            changelog,
            open_in_musescore,
            model_status,
            system_language,
            startup_file,
            cancel_analysis,
            open_job_folder
        ])
        .run(tauri::generate_context!())
        .expect("WMucon konnte nicht gestartet werden");
}
