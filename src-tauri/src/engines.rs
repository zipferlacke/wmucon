//! Findet MuseScore (optional, nur zum Öffnen der Ergebnisse) auf Linux, Windows und macOS.
//! Die Notenerkennung selbst läuft komplett in der App (Crate `omr-engine`).

use crate::settings::{non_empty, Settings};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Ein startbares Programm, ggf. mit festen Vorab-Argumenten (z. B. `flatpak run …`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub program: PathBuf,
    pub prefix_args: Vec<String>,
    /// Anzeige für die Oberfläche
    pub display: String,
    /// Läuft als Flatpak → braucht Dateisystem-Freigaben
    pub flatpak: bool,
}

impl Tool {
    fn plain(p: PathBuf) -> Self {
        Self { display: p.display().to_string(), program: p, prefix_args: vec![], flatpak: false }
    }

    /// Baut den Befehl. `share` = Ordner, auf die ein Flatpak zugreifen muss.
    pub fn command(&self, share: &[&Path]) -> Command {
        let mut cmd = Command::new(&self.program);
        if self.flatpak {
            cmd.arg("run");
            for dir in share {
                cmd.arg(format!("--filesystem={}", dir.display()));
            }
        }
        cmd.args(&self.prefix_args);
        hide_console(&mut cmd);
        cmd
    }
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
fn hide_console(_cmd: &mut Command) {}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub musescore: Option<Tool>,
}

pub fn status(settings: &Settings) -> EngineStatus {
    EngineStatus { musescore: find_musescore(settings) }
}

fn first_existing(paths: &[PathBuf]) -> Option<PathBuf> {
    paths.iter().find(|p| p.is_file()).cloned()
}

fn from_setting(v: &Option<String>) -> Option<Tool> {
    let p = PathBuf::from(non_empty(v)?);
    if p.is_file() {
        Some(Tool::plain(p))
    } else {
        which::which(&p).ok().map(Tool::plain)
    }
}

pub fn find_musescore(s: &Settings) -> Option<Tool> {
    if let Some(t) = from_setting(&s.musescore_path) {
        return Some(t);
    }
    for name in ["mscore4portable", "musescore4", "mscore4", "MuseScore4", "mscore", "musescore"] {
        if let Ok(p) = which::which(name) {
            return Some(Tool::plain(p));
        }
    }
    let mut candidates: Vec<PathBuf> = vec![
        "/Applications/MuseScore 4.app/Contents/MacOS/mscore".into(),
        "/Applications/MuseScore 3.app/Contents/MacOS/mscore".into(),
    ];
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        let pf = PathBuf::from(pf);
        candidates.push(pf.join("MuseScore 4").join("bin").join("MuseScore4.exe"));
        candidates.push(pf.join("MuseScore 3").join("bin").join("MuseScore3.exe"));
    }
    if let Some(p) = first_existing(&candidates) {
        return Some(Tool::plain(p));
    }
    if cfg!(target_os = "linux") {
        if let Ok(flatpak) = which::which("flatpak") {
            let ok = Command::new(&flatpak)
                .args(["info", "org.musescore.MuseScore"])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if ok {
                return Some(Tool {
                    program: flatpak,
                    prefix_args: vec!["org.musescore.MuseScore".into()],
                    display: "Flatpak org.musescore.MuseScore".into(),
                    flatpak: true,
                });
            }
        }
    }
    None
}
