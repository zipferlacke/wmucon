//! Mehrsprachige Texterkennung mit PaddleOCR-Modellen (ONNX), ausgeführt mit rten (reines Rust).
//!
//! * Erkennen:  DB-Textdetektion (PP-OCRv6) → Wahrscheinlichkeitskarte → Textboxen
//! * Lesen:     CTC-Texterkennung pro Zeile; Zeichensatz aus den Modell-Metadaten (`character`)
//!   oder einer Wörterbuchdatei
//!   - Latein (PP-OCRv6 multi): Deutsch, Englisch, Französisch, Polnisch, … inkl. ä ö ü ß é ç ł ż …
//!   - Kyrillisch (PP-OCRv5 eslav, optional): Ukrainisch, Russisch, Belarussisch
//!   Sind beide geladen, wird pro Zeile das Ergebnis mit der höheren Sicherheit genommen.
//!
//! Danach bekommt jede Zeile eine Rolle (Titel, Spielanweisung, Liedtext, Text).

use crate::preprocess::Binary;
use crate::{Error, Result};
use image::GrayImage;
use rayon::prelude::*;
use omr_core::omr::Staff;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct TextBox {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// `Title`, `Direction`, `Lyrics` oder `Text`
    pub role: &'static str,
    /// mittlere Zeichensicherheit 0..1
    pub conf: f64,
    /// `latin` oder `cyrillic`
    pub script: &'static str,
    /// x-Mitte jedes Zeichens von `text` (gleiche Reihenfolge, Leerzeichen inklusive)
    pub char_x: Vec<f64>,
}

/// Text, Sicherheit, Lage je Zeichen (Anteil der Breite), Schrift
type Reading = (String, f64, Vec<f64>, &'static str);

/// Gefundene Textzeilen je Bild, gelesene Zeilen je Bild, Lage, Sprache und Zahl der Schriften
type LineKey = (u64, (u32, u32, u32, u32), u8, usize);
static FOUND: crate::memo::Memo<u64, Vec<(u32, u32, u32, u32)>> = crate::memo::Memo::new(16);
static LINES: crate::memo::Memo<LineKey, Option<Reading>> = crate::memo::Memo::new(4000);

struct Recognizer {
    model: Model,
    chars: Vec<String>,
    script: &'static str,
}

/// Sprache der Texte auf der Seite. `Auto` = alle Zeichen, beide Schriften.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextLang {
    #[default]
    Auto,
    De,
    En,
    Fr,
    Pl,
    Uk,
}

impl TextLang {
    pub fn parse(s: &str) -> TextLang {
        match s {
            "de" => TextLang::De,
            "en" => TextLang::En,
            "fr" => TextLang::Fr,
            "pl" => TextLang::Pl,
            "uk" => TextLang::Uk,
            _ => TextLang::Auto,
        }
    }

    /// Zusätzlich zu ASCII erlaubte Buchstaben (lateinische Sprachen); `None` = keine Einschränkung.
    fn extra_letters(self) -> Option<&'static str> {
        match self {
            TextLang::De => Some("äöüÄÖÜßẞ"),
            TextLang::En => Some(""),
            TextLang::Fr => Some("àâæçéèêëîïôœùûüÿÀÂÆÇÉÈÊËÎÏÔŒÙÛÜŸ«»"),
            TextLang::Pl => Some("ąćęłńóśźżĄĆĘŁŃÓŚŹŻ"),
            TextLang::Uk | TextLang::Auto => None,
        }
    }

    fn allows_script(self, script: &str) -> bool {
        match self {
            TextLang::Auto => true,
            TextLang::Uk => true, // Titel/Anweisungen können trotzdem lateinisch sein
            _ => script == "latin",
        }
    }
}

pub struct Ocr {
    det: Model,
    recs: Vec<Recognizer>,
}

/// Größte Kantenlänge für die Detektion (Seiten werden dafür verkleinert).
const DET_MAX_SIDE: u32 = 1600;
const DET_THRESH: f32 = 0.3;
const BOX_THRESH: f32 = 0.5;
const UNCLIP: f64 = 1.6;
const REC_HEIGHT: u32 = 48;

/// Anteil der Textsuche an der Laufzeit der Texterkennung (Rest: Zeilen lesen)
const DETECT_SHARE: f64 = 0.4;

impl Ocr {
    /// `latin_rec` ist Pflicht, `cyrillic_rec` optional (Modell + ggf. Wörterbuch).
    pub fn load(det: &Path, latin_rec: &Path, cyrillic: Option<(&Path, Option<&Path>)>) -> Result<Ocr> {
        let load = |p: &Path| Model::load_file(p).map_err(|e| Error::Format(format!("OCR-Modell {}: {e}", p.display())));
        let det = load(det)?;
        let mut recs = vec![Recognizer::new(load(latin_rec)?, None, "latin")?];
        if let Some((model, dict)) = cyrillic {
            recs.push(Recognizer::new(load(model)?, dict, "cyrillic")?);
        }
        Ok(Ocr { det, recs })
    }

    /// Wie [`Ocr::load`], aber aus Bytes (z. B. im Browser per `fetch` geladen).
    pub fn from_bytes(det: Vec<u8>, latin_rec: Vec<u8>, cyrillic: Option<(Vec<u8>, Option<String>)>) -> Result<Ocr> {
        let load = |b: Vec<u8>| Model::load(b).map_err(|e| Error::Format(format!("OCR-Modell: {e}")));
        let det = load(det)?;
        let mut recs = vec![Recognizer::with_chars(load(latin_rec)?, None, "latin")?];
        if let Some((model, dict)) = cyrillic {
            recs.push(Recognizer::with_chars(load(model)?, dict, "cyrillic")?);
        }
        Ok(Ocr { det, recs })
    }

    pub fn scripts(&self) -> Vec<&'static str> {
        self.recs.iter().map(|r| r.script).collect()
    }

    /// Alle Textzeilen der Seite lesen (Sprache automatisch).
    pub fn read(&self, img: &GrayImage, staves: &[Staff]) -> Vec<TextBox> {
        self.read_lang(img, staves, TextLang::Auto)
    }

    /// Alle Textzeilen der Seite lesen. `staves` dienen der Rollenzuordnung und dazu, Noten nicht
    /// als Text zu lesen. Mit fester Sprache werden nur deren Zeichen zugelassen.
    pub fn read_lang(&self, img: &GrayImage, staves: &[Staff], lang: TextLang) -> Vec<TextBox> {
        self.read_lang_progress(img, staves, lang, &|_| {})
    }

    /// Wie [`Ocr::read_lang`], meldet den fertigen Anteil (0..1).
    pub fn read_lang_progress(&self, img: &GrayImage, staves: &[Staff], lang: TextLang, progress: &dyn Fn(f64)) -> Vec<TextBox> {
    crate::memo::timed("texterkennung", || {
        // Suche und Lesen hängen nur vom Bild ab: nach einer Korrektur (z. B. an den Notenzeilen) liegen
        // die Antworten im Zwischenspeicher
        let fp = crate::memo::fingerprint(img);
        let boxes = match FOUND.get(&fp) {
            Some(b) => b,
            None => {
                let Ok(b) = crate::memo::timed("  textsuche", || self.detect(img)) else { return vec![] };
                FOUND.put(fp, b.clone());
                b
            }
        };
        // Zeilen, die gelesen werden: groß genug und nicht mitten in einer Notenzeile (das sind Noten)
        let boxes: Vec<(u32, u32, u32, u32)> = boxes
            .into_iter()
            .filter(|&(x0, y0, x1, y1)| {
                let (cx, cy) = ((x0 + x1) as f64 / 2.0, (y0 + y1) as f64 / 2.0);
                x1 - x0 >= 8 && y1 - y0 >= 6 && !staves.iter().any(|s| cy > s.top && cy < s.bottom && cx > s.left && cx < s.right)
            })
            .collect();
        let read_line = |&(x0, y0, x1, y1): &(u32, u32, u32, u32)| -> Option<Reading> {
            let crop = image::imageops::crop_imm(img, x0, y0, x1 - x0, y1 - y0).to_image();
            self.recs
                .iter()
                .filter(|r| lang.allows_script(r.script))
                .filter_map(|r| r.read(&crop, lang).ok().map(|(t, c, xs)| (t, c, xs, r.script)))
                .max_by(|a, b| {
                    // Ukrainisch gewählt → kyrillische Lesart bevorzugen
                    let bonus = |s: &str| if lang == TextLang::Uk && s == "cyrillic" { 1.25 } else { 1.0 };
                    (score(&a.0, a.1) * bonus(a.3)).total_cmp(&(score(&b.0, b.1) * bonus(b.3)))
                })
        };
        let read = |b: &(u32, u32, u32, u32)| -> Option<Reading> {
            let key = (fp, *b, lang as u8, self.recs.len());
            if let Some(r) = LINES.get(&key) {
                return r;
            }
            let r = read_line(b);
            LINES.put(key, r.clone());
            r
        };
        // Mehrere Zeilen gleichzeitig (eine je Prozessorkern): Das lohnt viel mehr, als eine kurze
        // Zeile auf alle Kerne zu verteilen. Das Ergebnis ist dasselbe.
        let mut readings: Vec<Option<Reading>> = Vec::with_capacity(boxes.len());
        crate::memo::timed("  textzeilen", || {
            let chunk = if cfg!(target_arch = "wasm32") { 1 } else { 4 * rayon::current_num_threads() };
            for part in boxes.chunks(chunk.max(1)) {
                // Suchen der Zeilen und Lesen dauern grob DETECT_SHARE zu 1 − DETECT_SHARE
                progress(DETECT_SHARE + (1.0 - DETECT_SHARE) * readings.len() as f64 / boxes.len() as f64);
                if cfg!(target_arch = "wasm32") {
                    readings.extend(part.iter().map(read));
                } else {
                    readings.par_extend(part.par_iter().with_max_len(1).map(read));
                }
            }
        });
        let mut out = Vec::new();
        for ((x0, y0, x1, y1), best) in boxes.into_iter().zip(readings) {
            let (w, h) = (x1 - x0, y1 - y0);
            let Some((text, conf, xs, script)) = best else { continue };
            // Leerzeichen am Rand entfernen, Positionen mitführen
            let chars: Vec<(char, f64)> = text.chars().zip(xs.iter().map(|&f| x0 as f64 + f * w as f64)).collect();
            let start = chars.iter().position(|c| !c.0.is_whitespace()).unwrap_or(chars.len());
            let end = chars.iter().rposition(|c| !c.0.is_whitespace()).map(|i| i + 1).unwrap_or(start);
            let chars = &chars[start..end.max(start)];
            let text: String = chars.iter().map(|c| c.0).collect();
            let char_x: Vec<f64> = chars.iter().map(|c| c.1).collect();
            let (x, y, wf, hf) = (x0 as f64, y0 as f64, w as f64, h as f64);
            let role = role_of(Some(&text), x, y, wf, hf, img.width() as f64, staves);
            // Im Liedtext zählt jede Box (einzelne Buchstaben, Silbenstriche „-“); sonst ≥ 2 Zeichen
            let enough = if role == "Lyrics" { !text.is_empty() } else { text.chars().filter(|c| c.is_alphanumeric()).count() >= 2 };
            if !enough || conf < 0.5 {
                continue;
            }
            let (text, char_x) = if role == "Lyrics" {
                split_lyric_box(img, (x0, y0, w, h), &text, &char_x)
            } else {
                (text, char_x)
            };
            out.push(TextBox { role, text, x, y, w: wf, h: hf, conf, script, char_x });
        }
        out.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        // Stimmenname nur, wenn allein in seiner Zeile (sonst erste Silbe einer Liedtextzeile)
        let rows: Vec<(f64, f64, f64)> = out.iter().filter(|t| t.role == "Lyrics").map(|t| (t.x, t.y + t.h / 2.0, t.h)).collect();
        for (i, t) in out.iter_mut().enumerate() {
            if t.role == "PartName" {
                let cy = t.y + t.h / 2.0;
                let x1 = t.x + t.w;
                let _ = i;
                if rows.iter().any(|r| (r.1 - cy).abs() < 0.5 * r.2 && r.0 > x1) {
                    t.role = "Lyrics";
                }
            }
        }
        // Titel = größte Schrift über der ersten Notenzeile (auch linksbündig); übrige Kopftexte
        // (Komponist, Dichter, Instrumentnamen) sind freie Texte, keine Spielanweisungen
        if let Some(first_top) = staves.iter().map(|s| s.top).reduce(f64::min) {
            let il = (staves[0].bottom - staves[0].top) / 4.0;
            let head: Vec<usize> = (0..out.len()).filter(|&i| out[i].y + out[i].h < first_top - 1.5 * il && out[i].role != "Nav").collect();
            if let Some(&big) = head.iter().max_by(|&&a, &&b| out[a].h.total_cmp(&out[b].h)) {
                if out[big].h > 1.1 * il && !out.iter().any(|t| t.role == "Title" && t.h > out[big].h) {
                    for &i in &head {
                        if out[i].role == "Title" {
                            out[i].role = "Text";
                        }
                    }
                    out[big].role = "Title";
                }
            }
        }
        add_lyric_dashes(img, &mut out);
        out
        })
}

    /// DB-Detektion → achsenparallele Boxen in Bildkoordinaten.
    fn detect(&self, img: &GrayImage) -> Result<Vec<(u32, u32, u32, u32)>> {
        let (iw, ih) = img.dimensions();
        let s = (DET_MAX_SIDE as f64 / iw.max(ih) as f64).min(1.0);
        let w = (((iw as f64 * s) / 32.0).round() as u32).max(1) * 32;
        let h = (((ih as f64 * s) / 32.0).round() as u32).max(1) * 32;
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Triangle);
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const STD: [f32; 3] = [0.229, 0.224, 0.225];
        let mut input = NdTensor::<f32, 4>::zeros([1, 3, h as usize, w as usize]);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let v = small.as_raw()[y * w as usize + x] as f32 / 255.0;
                for c in 0..3 {
                    input[[0, c, y, x]] = (v - MEAN[c]) / STD[c];
                }
            }
        }
        let out = self.det.run_one(input.view().into(), None).map_err(|e| Error::Format(format!("OCR: {e}")))?;
        let prob: Tensor<f32> = out.try_into().map_err(|_| Error::Format("OCR: unerwartete Ausgabe".into()))?;
        let prob = prob.to_vec();

        // Wahrscheinlichkeitskarte binarisieren → Komponenten → Boxen
        let mask = Binary { width: w, height: h, data: prob.iter().map(|&p| p > DET_THRESH).collect() };
        let (lab, comps) = crate::raster::components(&mask, true);
        let mut sums = vec![0f32; comps.len()];
        for (i, &l) in lab.iter().enumerate() {
            if l != 0 {
                sums[l as usize - 1] += prob[i];
            }
        }
        let (sx, sy) = (iw as f64 / w as f64, ih as f64 / h as f64);
        let mut boxes = Vec::new();
        for (i, c) in comps.iter().enumerate() {
            if c.w() * c.h() < 30 || sums[i] / (c.area as f32) < BOX_THRESH {
                continue;
            }
            // „Unclip“: Box um d = Fläche·Faktor / Umfang vergrößern (wie PaddleOCR)
            let (bw, bh) = (c.w() as f64, c.h() as f64);
            let d = bw * bh * UNCLIP / (2.0 * (bw + bh));
            let x0 = ((c.x0 as f64 - d) * sx).max(0.0) as u32;
            let y0 = ((c.y0 as f64 - d) * sy).max(0.0) as u32;
            let x1 = (((c.x1 + 1) as f64 + d) * sx).min(iw as f64) as u32;
            let y1 = (((c.y1 + 1) as f64 + d) * sy).min(ih as f64) as u32;
            if x1 > x0 && y1 > y0 {
                boxes.push((x0, y0, x1, y1));
            }
        }
        Ok(boxes)
    }
}

/// Liedtext-Box anhand des Bildes in Silben zerlegen: Spalten ohne Tinte (≥ 0,35 × Zeilenhöhe)
/// trennen Silben; flache Flecken in halber Höhe sind Silbenstriche „-“. Die erkannten
/// Buchstaben werden nach ihrer x-Position den Stücken zugeordnet.
fn split_lyric_box(img: &GrayImage, (x0, y0, w, h): (u32, u32, u32, u32), text: &str, xs: &[f64]) -> (String, Vec<f64>) {
    let ink = |x: u32, y: u32| img.get_pixel(x, y).0[0] < 140;
    let cols: Vec<bool> = (x0..x0 + w).map(|x| (y0..y0 + h).any(|y| ink(x, y))).collect();
    // Tinten-Stücke
    let min_gap = (h as f64 * 0.35).max(3.0) as usize;
    let mut segs: Vec<(u32, u32)> = Vec::new();
    let mut i = 0;
    while i < cols.len() {
        if !cols[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i;
        let mut gap = 0;
        while i < cols.len() && gap <= min_gap {
            if cols[i] {
                end = i;
                gap = 0;
            } else {
                gap += 1;
            }
            i += 1;
        }
        segs.push((x0 + start as u32, x0 + end as u32));
    }
    if segs.len() < 2 {
        return (text.to_string(), xs.to_vec());
    }
    // Strich? (flach, schmal, in mittlerer Höhe)
    let is_dash = |&(a, b): &(u32, u32)| {
        let (mut top, mut bot) = (u32::MAX, 0u32);
        for x in a..=b {
            for y in y0..y0 + h {
                if ink(x, y) {
                    top = top.min(y);
                    bot = bot.max(y);
                }
            }
        }
        let th = bot.saturating_sub(top) + 1;
        let mid = (top + bot) as f64 / 2.0 - y0 as f64;
        (th as f64) < h as f64 * 0.18 && ((b - a + 1) as f64) < h as f64 * 1.2 && mid > h as f64 * 0.3 && mid < h as f64 * 0.8
    };
    let chars: Vec<(char, f64)> = text.chars().zip(xs.iter().copied()).filter(|(c, _)| !c.is_whitespace() && *c != '-' && *c != '–').collect();
    let mut out = String::new();
    let mut out_x = Vec::new();
    for (k, seg) in segs.iter().enumerate() {
        let (a, b) = (seg.0 as f64, seg.1 as f64 + 1.0);
        let token: Vec<(char, f64)> = if is_dash(seg) {
            vec![('-', (a + b) / 2.0)]
        } else {
            // Buchstaben, deren x im Stück liegt (Rand: zum nächsten Stück)
            chars
                .iter()
                .copied()
                .filter(|(_, x)| {
                    let nearest = segs
                        .iter()
                        .enumerate()
                        .min_by(|p, q| dist(*x, *p.1).total_cmp(&dist(*x, *q.1)))
                        .map(|(i, _)| i);
                    nearest == Some(k)
                })
                .collect()
        };
        if token.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
            out_x.push(a);
        }
        for (c, x) in token {
            out.push(c);
            out_x.push(x);
        }
    }
    if out.chars().any(|c| c.is_alphanumeric()) {
        (out, out_x)
    } else {
        (text.to_string(), xs.to_vec())
    }
}

/// Silbenstriche zwischen zwei Liedtext-Boxen derselben Zeile finden (die Texterkennung übersieht
/// einzelne „-“ meist): flacher, kurzer Tintenfleck in halber Zeilenhöhe in der Lücke.
fn add_lyric_dashes(img: &GrayImage, boxes: &mut Vec<TextBox>) {
    let ly: Vec<usize> = (0..boxes.len()).filter(|&i| boxes[i].role == "Lyrics").collect();
    let mut new = Vec::new();
    for &i in &ly {
        let a = &boxes[i];
        // rechter Nachbar in derselben Zeile; ohne Nachbar (Zeilenende) bis 3 Zeilenhöhen weit suchen
        let b = ly
            .iter()
            .map(|&j| &boxes[j])
            .filter(|b| b.x > a.x + a.w - 1.0 && ((b.y + b.h / 2.0) - (a.y + a.h / 2.0)).abs() < a.h * 0.5)
            .min_by(|p, q| p.x.total_cmp(&q.x));
        if a.text.ends_with('-') || b.map(|b| b.text.starts_with('-')).unwrap_or(false) {
            continue;
        }
        let h = b.map(|b| a.h.min(b.h)).unwrap_or(a.h);
        let gx1_f = b.map(|b| b.x).unwrap_or(a.x + a.w + 3.0 * h).min(img.width() as f64 - 1.0);
        let (gx0, gx1) = ((a.x + a.w) as u32, gx1_f as u32);
        if gx1 <= gx0 + 2 || (gx1 - gx0) as f64 > 6.0 * h {
            continue;
        }
        let cy = b.map(|b| (a.y + a.h / 2.0).min(b.y + b.h / 2.0)).unwrap_or(a.y + a.h / 2.0);
        let (y0, y1) = ((cy - 0.45 * h).max(0.0) as u32, ((cy + 0.45 * h) as u32).min(img.height() - 1));
        let (mut bx0, mut bx1, mut by0, mut by1, mut n) = (u32::MAX, 0, u32::MAX, 0, 0);
        for y in y0..=y1 {
            for x in gx0 + 1..gx1.min(img.width()) {
                if img.get_pixel(x, y).0[0] < 140 {
                    bx0 = bx0.min(x);
                    bx1 = bx1.max(x);
                    by0 = by0.min(y);
                    by1 = by1.max(y);
                    n += 1;
                }
            }
        }
        if n == 0 {
            continue;
        }
        let (dw, dh) = ((bx1 - bx0 + 1) as f64, (by1 - by0 + 1) as f64);
        if dh <= 0.22 * h && dw >= 0.15 * h && dw <= 1.4 * h {
            new.push(TextBox {
                text: "-".into(),
                x: bx0 as f64,
                y: a.y,
                w: dw,
                h: a.h,
                role: "Lyrics",
                conf: 0.9,
                script: a.script,
                char_x: vec![(bx0 + bx1) as f64 / 2.0],
            });
        }
    }
    boxes.extend(new);
}

fn dist(x: f64, seg: (u32, u32)) -> f64 {
    if x < seg.0 as f64 {
        seg.0 as f64 - x
    } else if x > seg.1 as f64 + 1.0 {
        x - seg.1 as f64 - 1.0
    } else {
        0.0
    }
}

/// Bewertung zum Vergleich zweier Lesarten: Sicherheit, aber leere/sinnlose Ergebnisse verlieren.
fn score(text: &str, conf: f64) -> f64 {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count() as f64;
    let total = text.chars().filter(|c| !c.is_whitespace()).count().max(1) as f64;
    conf * (letters / total).max(0.05)
}

impl Recognizer {
    fn new(model: Model, dict: Option<&Path>, script: &'static str) -> Result<Recognizer> {
        let dict = dict.map(std::fs::read_to_string).transpose()?;
        Self::with_chars(model, dict, script)
    }

    fn with_chars(model: Model, dict: Option<String>, script: &'static str) -> Result<Recognizer> {
        // Zeichensatz: Modell-Metadaten (`character`) oder Wörterbuchdatei, eine Zeile pro Zeichen
        let from_meta = model.metadata().fields().find_map(|(k, v)| (k == "character").then(|| v.to_string()));
        let text = match (from_meta, dict) {
            (Some(t), _) => t,
            (None, Some(t)) => t,
            (None, None) => return Err(Error::Format("OCR-Modell ohne Zeichensatz".into())),
        };
        let chars: Vec<String> = text.split('\n').map(|s| s.trim_end_matches('\r').to_string()).collect();
        Ok(Recognizer { model, chars, script })
    }

    /// Eine Zeile lesen → (Text, mittlere Sicherheit, x-Position je Zeichen als Anteil 0..1).
    /// Die Position kommt aus dem CTC-Zeitschritt: Schritt t deckt die Spalte t/T der Zeile ab.
    fn read(&self, crop: &GrayImage, lang: TextLang) -> Result<(String, f64, Vec<f64>)> {
        // erlaubte Klassen: Platzhalter (0), alle Zeichen ohne Buchstaben (Ziffern, Satzzeichen),
        // ASCII-Buchstaben und die Buchstaben der gewählten Sprache
        // ostasiatische Schriften kommen in Noten für unsere Sprachen nicht vor (das Modell liest
        // sonst Bindestriche als „一“ und Flecken als „小“)
        let cjk = |ch: char| matches!(ch as u32, 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF);
        let allowed: Option<Vec<bool>> = (self.script == "latin").then(|| {
            let extra = lang.extra_letters();
            std::iter::once(true)
                .chain(self.chars.iter().map(|c| match extra {
                    Some(extra) => c.chars().all(|ch| ch.is_ascii() || extra.contains(ch) || "„“”‚‘’–—…«»·".contains(ch)),
                    None => !c.chars().any(cjk),
                }))
                .chain(std::iter::once(true)) // Leerzeichen
                .collect()
        });
        let w = ((REC_HEIGHT as f64 * crop.width() as f64 / crop.height() as f64).ceil() as u32).clamp(8, 4000);
        let img = image::imageops::resize(crop, w, REC_HEIGHT, image::imageops::FilterType::Triangle);
        let mut input = NdTensor::<f32, 4>::zeros([1, 3, REC_HEIGHT as usize, w as usize]);
        for y in 0..REC_HEIGHT as usize {
            for x in 0..w as usize {
                let v = (img.as_raw()[y * w as usize + x] as f32 / 255.0 - 0.5) / 0.5;
                for c in 0..3 {
                    input[[0, c, y, x]] = v;
                }
            }
        }
        let out = self.model.run_one(input.view().into(), crate::memo::one_thread()).map_err(|e| Error::Format(format!("OCR: {e}")))?;
        let out: Tensor<f32> = out.try_into().map_err(|_| Error::Format("OCR: unerwartete Ausgabe".into()))?;
        let shape = out.shape().to_vec();
        let (t_len, n_cls) = (shape[1], shape[2]);
        let data = out.to_vec();
        // CTC-Greedy: Klasse 0 = Leerzeichen-Platzhalter (blank), Wiederholungen zusammenfassen,
        // Klasse > Zeichenzahl = Leerzeichen
        let mut text = String::new();
        let mut confs = Vec::new();
        let mut xs = Vec::new();
        let mut prev = 0usize;
        for t in 0..t_len {
            let row = &data[t * n_cls..(t + 1) * n_cls];
            let (idx, p) = row.iter().enumerate().fold((0, f32::MIN), |acc, (i, &v)| {
                let ok = allowed.as_ref().map(|a| *a.get(i).unwrap_or(&true)).unwrap_or(true);
                if ok && v > acc.1 { (i, v) } else { acc }
            });
            if idx != 0 && idx != prev {
                let ch = self.chars.get(idx - 1).map(|s| s.as_str()).unwrap_or(" ");
                for c in ch.chars() {
                    text.push(c);
                    xs.push((t as f64 + 0.5) / t_len as f64);
                }
                confs.push(p as f64);
            }
            prev = idx;
        }
        let conf = if confs.is_empty() { 0.0 } else { confs.iter().sum::<f64>() / confs.len() as f64 };
        Ok((text, conf, xs))
    }
}

/// Rolle aus Lage und Größe ableiten.
/// Dynamik-Bezeichnung eines Texts (MusicXML-Elementname), sonst `None`.
pub fn dynamic_of(t: &str) -> Option<&'static str> {
    let t: String = t.trim().trim_matches(|c: char| c == '(' || c == ')' || c == '.').to_lowercase();
    Some(match t.as_str() {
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
        "fz" => "fz",
        "fp" => "fp",
        "rf" => "rf",
        "rfz" => "rfz",
        "sfp" => "sfp",
        "sffz" => "sffz",
        _ => return None,
    })
}

fn role_of(text: Option<&str>, x: f64, y: f64, w: f64, h: f64, page_w: f64, staves: &[Staff]) -> &'static str {
    let il = staves.first().map(|s| (s.bottom - s.top) / 4.0).unwrap_or(20.0);
    let first_top = staves.iter().map(|s| s.top).fold(f64::MAX, f64::min);
    // Sprungtexte (D.C., Fine …) und Volta-Zahlen gehören zu den Takten, nicht zum Liedtext
    if let Some(t) = text {
        if crate::nav::nav_kind(t).is_some() && !staves.is_empty() && y < staves.iter().map(|s| s.bottom).fold(f64::MIN, f64::max) + 6.0 * il {
            return "Nav";
        }
    }
    // Dynamik („p“, „mf“, „sfz“ …) nahe einer Notenzeile
    if let Some(t) = text {
        if dynamic_of(t).is_some() && staves.iter().any(|s| y < s.bottom + 5.0 * il && y + h > s.top - 3.0 * il && x > s.left - il && x < s.right) {
            return "Dynamic";
        }
        // Triller („tr“) über/unter einer Note
        let tt = t.trim().trim_end_matches(['.', '~', '∼']).to_lowercase();
        if tt == "tr" && staves.iter().any(|s| y < s.bottom + 4.0 * il && y + h > s.top - 4.0 * il && x > s.left - il && x < s.right) {
            return "Trill";
        }
    }
    let last_bottom = staves.iter().map(|s| s.bottom).fold(f64::MIN, f64::max);
    // Strophen als Textblock unter den Noten (oder Seite ohne Noten): breite Zeilen; kurze Zeilen
    // darunter (Dichter, Fußnoten, Seitenzahl) sind freie Texte
    if staves.is_empty() || y > last_bottom + 5.0 * il || (y > last_bottom + 2.0 * il && w > page_w * 0.6) {
        return if staves.is_empty() || w > page_w * 0.45 { "Verse" } else { "Text" };
    }
    // Stimmenname: links oben an einer Notenzeile, vor den ersten Noten („Instrumentum I“, „Sopran“)
    if let Some(t) = text {
        let letters = t.chars().filter(|c| c.is_alphabetic()).count();
        if letters >= 3
            && staves.iter().any(|s| y + h <= s.top + 0.5 * il && y + h > s.top - 3.5 * il && x < s.left + 12.0 * il && x + w < s.left + (s.right - s.left) * 0.4)
            && !t.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            return "PartName";
        }
    }
    let centered = ((x + w / 2.0) - page_w / 2.0).abs() < page_w * 0.12;
    if y + h < first_top - 2.0 * il && centered && h > 1.2 * il {
        return "Title";
    }
    // knapp unter einer Notenzeile → Liedtext
    if staves.iter().any(|s| y > s.bottom + 0.3 * il && y < s.bottom + 6.0 * il && x > s.left - il && x < s.right) {
        return "Lyrics";
    }
    // knapp über einer Notenzeile, links → Spielanweisung (Tempo, Ausdruck)
    if staves.iter().any(|s| y + h < s.top && y + h > s.top - 5.0 * il && x < s.left + (s.right - s.left) * 0.5) {
        return "Direction";
    }
    "Text"
}

/// Textbereiche außerhalb der Notenzeilen im Binärbild löschen, damit Buchstaben
/// nicht als Notenköpfe, Punkte oder Pausen gelesen werden.
pub fn mask_text(bin: &mut Binary, texts: &[TextBox], staves: &[Staff]) {
    for t in texts {
        let pad = 2.0;
        let (x0, y0) = ((t.x - pad).max(0.0) as u32, (t.y - pad).max(0.0) as u32);
        let x1 = ((t.x + t.w + pad) as u32).min(bin.width.saturating_sub(1));
        let y1 = ((t.y + t.h + pad) as u32).min(bin.height.saturating_sub(1));
        // Spalten, in denen ein senkrechter Strich über den Kasten hinausragt (Taktstrich, der durch
        // den Liedtext läuft), bleiben stehen
        let wpx = bin.width;
        let through: Vec<bool> = (x0..=x1)
            .map(|x| {
                let above = (y0 > 0 && bin.data[((y0 - 1) * wpx + x) as usize]) as u32;
                let below = (y1 + 1 < bin.height && bin.data[((y1 + 1) * wpx + x) as usize]) as u32;
                let col = (y0..=y1).filter(|&y| bin.data[(y * wpx + x) as usize]).count() as u32;
                above + below >= 1 && col * 10 >= (y1 - y0 + 1) * 8
            })
            .collect();
        for y in y0..=y1 {
            // Zeilen innerhalb einer Notenzeile nie löschen
            if staves.iter().any(|s| (y as f64) >= s.top - 2.0 && (y as f64) <= s.bottom + 2.0 && t.x < s.right) {
                continue;
            }
            for x in x0..=x1 {
                if through[(x - x0) as usize] {
                    continue;
                }
                bin.data[(y * bin.width + x) as usize] = false;
            }
        }
    }
}
