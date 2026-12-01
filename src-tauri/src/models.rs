//! KI-Modelle für die Texterkennung: werden beim ersten Bedarf heruntergeladen, per SHA-256
//! geprüft und im App-Datenordner abgelegt. Weitere Quellen (z. B. GitHub-Releases des
//! WMucon-Repos) einfach in `urls` ergänzen – es wird die erste funktionierende genommen.
//!
//! Modelle: PaddleOCR (Apache-2.0), als ONNX von RapidOCR bereitgestellt; Noten-Segmentierung aus
//! oemer (MIT).

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct ModelFile {
    pub file: &'static str,
    pub label: &'static str,
    pub label_en: &'static str,
    pub urls: &'static [&'static str],
    /// erwartete Prüfsumme (hex); `None` = nur Größenprüfung
    pub sha256: Option<&'static str>,
}

/// Textbereiche finden + lateinische Schrift lesen (Deutsch, Englisch, Französisch, Polnisch, …)
pub const LATIN: [ModelFile; 2] = [
    ModelFile {
        file: "PP-OCRv6_det_small.onnx",
        label: "Text finden",
        label_en: "Find text",
        urls: &[concat!("https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0", "/onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx")],
        sha256: Some("090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f"),
    },
    ModelFile {
        file: "PP-OCRv6_rec_small.onnx",
        label: "Text lesen (lateinisch)",
        label_en: "Read text (Latin)",
        urls: &[concat!("https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0", "/onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx")],
        sha256: Some("6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884"),
    },
];

/// Kyrillisch (Ukrainisch, Russisch, Belarussisch)
pub const CYRILLIC: [ModelFile; 2] = [
    ModelFile {
        file: "eslav_PP-OCRv5_rec_mobile.onnx",
        label: "Text lesen (kyrillisch)",
        label_en: "Read text (Cyrillic)",
        urls: &[concat!("https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0", "/onnx/PP-OCRv5/rec/eslav_PP-OCRv5_rec_mobile.onnx")],
        sha256: Some("08705d6721849b1347d26187f15a5e362c431963a2a62bfff4feac578c489aab"),
    },
    ModelFile {
        file: "ppocrv5_eslav_dict.txt",
        label: "Zeichensatz (kyrillisch)",
        label_en: "Character set (Cyrillic)",
        urls: &[concat!(
            "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0",
            "/paddle/PP-OCRv5/rec/eslav_PP-OCRv5_rec_mobile/ppocrv5_eslav_dict.txt"
        )],
        sha256: None,
    },
];

/// KI-Segmentierung der Noten (oemer, MIT-Lizenz): Notenköpfe, Hälse, Schlüssel auf echten Scans
pub const AI: [ModelFile; 1] = [ModelFile {
    file: "oemer_seg_net.onnx",
    label: "Notenerkennung (KI)",
    label_en: "Music recognition (AI)",
    urls: &["https://github.com/BreezeWhite/oemer/releases/download/checkpoints/2nd_model.onnx"],
    sha256: Some("ed2e1a86ea75712ee6cdc740e96f7a36753543cf9bb980227c071c9256d9d82e"),
}];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStatus {
    pub latin_ready: bool,
    pub cyrillic_ready: bool,
    pub ai_ready: bool,
    pub dir: String,
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("models")
}

pub fn status(data_dir: &Path) -> ModelStatus {
    let d = dir(data_dir);
    ModelStatus {
        latin_ready: LATIN.iter().all(|m| d.join(m.file).is_file()),
        cyrillic_ready: CYRILLIC.iter().all(|m| d.join(m.file).is_file()),
        ai_ready: AI.iter().all(|m| d.join(m.file).is_file()),
        dir: d.display().to_string(),
    }
}

/// Stellt sicher, dass die Modelle vorhanden sind. `progress(label, 0..1)`.
pub fn ensure(data_dir: &Path, models: &[ModelFile], progress: &dyn Fn(&str, f64)) -> Result<Vec<PathBuf>, String> {
    let d = dir(data_dir);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let mut paths = Vec::new();
    for m in models {
        let target = d.join(m.file);
        if !target.is_file() {
            let mut last_err = String::from(crate::i18n::tr("keine Quelle angegeben", "no source given"));
            let mut ok = false;
            for url in m.urls {
                let label = if crate::i18n::tr("de", "en") == "en" { m.label_en } else { m.label };
                match download(url, &target, m.sha256, &|p| progress(label, p)) {
                    Ok(()) => {
                        ok = true;
                        break;
                    }
                    Err(e) => last_err = e,
                }
            }
            if !ok {
                return Err(format!("{}: {last_err}", crate::i18n::tr(m.label, m.label_en)));
            }
        }
        paths.push(target);
    }
    Ok(paths)
}

fn download(url: &str, target: &Path, sha256: Option<&str>, progress: &dyn Fn(f64)) -> Result<(), String> {
    let resp = ureq::get(url).call().map_err(|e| e.to_string())?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let mut reader = resp.into_body().into_reader();
    let mut data = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if let Some(t) = total {
            progress(data.len() as f64 / t as f64);
        }
    }
    if let Some(expected) = sha256 {
        let got = hex(&Sha256::digest(&data));
        if got != expected {
            return Err(crate::i18n::tr("Prüfsumme stimmt nicht (Datei beschädigt oder verändert)", "Checksum mismatch (file damaged or altered)").into());
        }
    } else if data.len() < 1000 {
        return Err(crate::i18n::t2("unerwartet kleine Datei ({} Bytes)", "unexpectedly small file ({} bytes)", &[&data.len().to_string()]));
    }
    // erst vollständig schreiben, dann umbenennen → keine halben Dateien
    let tmp = target.with_extension("part");
    std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, target).map_err(|e| e.to_string())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha_hex() {
        use sha2::{Digest, Sha256};
        assert_eq!(super::hex(&Sha256::digest(b"abc"))[..8], *"ba7816bf");
    }
}
