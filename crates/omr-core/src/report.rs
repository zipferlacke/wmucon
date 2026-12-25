//! Setzt Audiveris-Projekt, Audiveris-MusicXML und (optional) homr-Ergebnisse
//! zu einem Bericht pro Seite zusammen, den das Frontend direkt zeichnet.

use crate::category::{categories, CategoryInfo};
use crate::compare::align;
use crate::homr::{mark_found, StaffBox};
use crate::musicxml::{Measure, Score};
use crate::omr::{OmrBook, Staff, Symbol, System};
use crate::i18n::{t2, tr};
use serde::Serialize;

/// Grenzwerte für die Ampel.
pub const AGREE: f64 = 0.9;
pub const PARTIAL: f64 = 0.6;
/// Unterhalb dieses Linienabstands (px) arbeitet Audiveris unzuverlässig.
pub const MIN_GOOD_INTERLINE: i64 = 12;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub categories: Vec<CategoryInfo>,
    pub pages: Vec<PageReport>,
    pub summary: Summary,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub pages: usize,
    pub symbols: usize,
    pub measures: usize,
    pub agree: usize,
    pub partial: usize,
    pub differ: usize,
    pub unconfirmed: usize,
    pub missing_staves: usize,
    pub homr_used: bool,
    /// Strophenblock (weitere Strophen als Text unter dem Stück) erkannt
    pub verse_block: bool,
    /// höchste Strophennummer, die unter den Noten steht
    pub lyric_verses: u8,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageReport {
    pub number: u32,
    pub width: u32,
    pub height: u32,
    pub interline: Option<i64>,
    pub image_kind: Option<String>,
    pub staves: Vec<Staff>,
    pub systems: Vec<System>,
    pub symbols: Vec<Symbol>,
    pub measures: Vec<MeasureBox>,
    pub homr_staves: Vec<StaffBox>,
    pub homr_used: bool,
    pub warnings: Vec<String>,
    /// Stellen, die der Nutzer prüfen sollte (rot markiert)
    pub checks: Vec<Check>,
    /// Erkannte Noten und Pausen (für Notenkästen, Bearbeiten und die Ergebnisansicht)
    pub notes: Vec<NoteView>,
    /// Schlüssel/Tonart je Notenzeile (Index wie `staves`)
    pub staff_info: Vec<StaffView>,
    /// Halte- und Bindebögen
    pub arcs: Vec<ArcView>,
    /// Dynamik und Texte an Takten: (Notenzeile, x, Art `dynamics`/`words`, Text)
    pub directions: Vec<(usize, f64, &'static str, String)>,
}

/// Ein erkannter Bogen (Enden, Bauchrichtung, Haltebogen ja/nein).
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ArcView {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    /// Bauch nach oben
    pub above: bool,
    pub tie: bool,
    /// x, y, Breite, Höhe
    pub bbox: [f64; 4],
}

/// Eine erkannte Note/Pause, wie sie in die MusicXML geht.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NoteView {
    /// Notenzeile (0-basiert) und Takt auf der Seite (0-basiert)
    pub staff: usize,
    pub measure: usize,
    /// Nummer des Ereignisses im Takt dieser Zeile (Kennung `n{Seite}-{Takt}-{Zeile}-{ev}` im MusicXML)
    pub ev: usize,
    pub x: f64,
    /// je Ton: Höhe im Bild, Stufe über der untersten Linie (0 = Linie, 1 = Zwischenraum …),
    /// Name (z. B. `F♯4`), anzuzeigendes Vorzeichen (−2 … 2, `None` = keins)
    pub ys: Vec<f64>,
    pub steps: Vec<i32>,
    pub names: Vec<String>,
    pub accs: Vec<Option<i32>>,
    /// Dauer in Vierteln, Grundwert (`whole`, `half`, `quarter`, `eighth`, `16th`, `32nd`, `breve`) und Punkte
    pub dur: f64,
    pub base: &'static str,
    pub dots: u8,
    pub rest: bool,
    pub voice: u8,
    /// Einsatz im Takt (Viertel ab Taktanfang, je Stimme)
    pub onset: f64,
    /// Liedtext-Silben: (Strophe, Silbe, Silbenart `single`/`begin`/`middle`/`end`)
    pub lyrics: Vec<(u8, String, &'static str)>,
    /// Hals nach oben
    pub up: bool,
    /// ganze Note im Bild (Kopf, Hals, Fähnchen): x, y, w, h
    pub bbox: [f64; 4],
    /// Artikulation/Verzierungen (`staccato`, `fermata` …)
    pub notations: Vec<&'static str>,
    /// gehört zu einem Takt, der nicht aufgeht
    pub bad: bool,
    /// vom Nutzer festgelegt
    pub fixed: bool,
    /// Vorschlagsnote (klein, zählt nicht im Takt)
    pub grace: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StaffView {
    /// `treble` | `bass` | `alto`
    pub clef: &'static str,
    pub key: i32,
    /// Taktzeichen am Zeilenanfang (`common`, `cut`) bzw. Zähler/Nenner, falls bekannt
    pub time_symbol: Option<&'static str>,
    pub time: Option<(u32, u32)>,
    /// Klammer/Akkolade um mehrere Zeilen: erste Zeile der Gruppe und Art (`brace`, `bracket`)
    pub group: Option<(usize, usize, &'static str)>,
    /// Schlüsselwechsel mitten in der Zeile: (x, Schlüssel)
    pub clef_changes: Vec<(f64, &'static str)>,
    /// Tonartwechsel in der Zeile (x, neue Tonart)
    pub key_changes: Vec<(f64, i32)>,
    /// Oktavzeichen: x0, x1, Versatz in Stufen (±7), y
    pub ottavas: Vec<(f64, f64, i32, f64)>,
}

/// „Bitte prüfen“: unvollständiger/überfüllter Takt, unbekanntes Zeichen oder automatisch ergänzt.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// `gap` | `overfull` | `unknown` | `auto`
    pub kind: &'static str,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Notenzeile (0-basiert)
    pub staff: usize,
    /// Takt auf der Seite (0-basiert)
    pub measure: Option<usize>,
    /// fehlende (negativ: überzählige) Dauer in Vierteln
    pub missing: Option<f64>,
    /// Vermutung des Zeichen-Klassifikators bei unbekannten Zeichen (z. B. `head_filled`)
    pub guess: Option<String>,
    /// ganzer betroffener Takt in dieser Zeile (x, y, Breite, Höhe) – wird violett hinterlegt;
    /// x/y/w/h oben ist die Stelle, an der der Fehler vermutet wird (rot)
    pub area: Option<[f64; 4]>,
    /// betroffene Stimme (1/2), falls nur eine Stimme nicht aufgeht
    pub voice: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureBox {
    /// Laufende Nummer auf der Seite (0-basiert)
    pub index: usize,
    /// Taktnummer aus dem Audiveris-MusicXML, falls zuordenbar
    pub number: Option<String>,
    pub system_id: i64,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Audiveris selbst hält den Takt für rhythmisch falsch
    pub abnormal: bool,
    /// Übereinstimmung mit homr (0..1)
    pub agreement: Option<f64>,
    /// `agree` | `partial` | `differ` | `unconfirmed` | `unknown`
    pub status: &'static str,
}

/// homr-Ergebnis für eine Seite.
pub struct HomrPage {
    pub score: Option<Score>,
    pub staves: Vec<StaffBox>,
}

/// Baut den Bericht.
///
/// * `audiveris_score` – das von Audiveris exportierte MusicXML (ganzes Buch)
/// * `homr_pages`      – pro Seite (gleiche Reihenfolge wie `book.sheets`) das homr-Ergebnis
pub fn build_report(
    book: OmrBook,
    audiveris_score: Option<&Score>,
    mut homr_pages: Vec<Option<HomrPage>>,
) -> Report {
    let mut warnings = Vec::new();
    let homr_used = homr_pages.iter().any(|p| p.is_some());
    homr_pages.resize_with(book.sheets.len(), || None);

    let per_sheet = audiveris_score.and_then(|s| split_measures(&book, s));
    if audiveris_score.is_some() && per_sheet.is_none() && homr_used {
        warnings.push(
            tr(
                "Die Takte ließen sich nicht eindeutig den Seiten zuordnen – der Taktvergleich ist nur eingeschränkt möglich.",
                "Measures could not be matched to pages unambiguously – measure comparison is limited.",
            )
            .into(),
        );
    }

    let mut summary = Summary { pages: book.sheets.len(), homr_used, ..Default::default() };
    let mut pages = Vec::new();

    for (idx, sheet) in book.sheets.into_iter().enumerate() {
        let mut page_warnings = Vec::new();
        let interline = sheet.interline.unwrap_or(20).max(4) as f64;

        if sheet.staves.is_empty() {
            page_warnings.push(
                tr(
                    "Auf dieser Seite wurden keine Notenzeilen gefunden (auch nicht mit höherer Auflösung). Ist das Bild sehr blass oder unscharf? Mit „Bereich prüfen“ kannst du zeigen, wo sie sind.",
                    "No staves found on this page (even at higher resolution). Is the image very faint or blurry? Use “Check area” to show where they are.",
                )
                .into(),
            );
        } else if let Some(il) = sheet.interline {
            if il < MIN_GOOD_INTERLINE {
                page_warnings.push(t2(
                    "Linienabstand nur {} px – sehr klein, die Erkennung kann hier unzuverlässig sein.",
                    "Staff spacing only {} px – very small, recognition may be unreliable here.",
                    &[&il.to_string()],
                ));
            }
        }

        // Takt-Boxen in Lesereihenfolge
        let stacks = sheet.stacks_in_order();
        let mut measures: Vec<MeasureBox> = stacks
            .iter()
            .enumerate()
            .map(|(i, (sys, st))| MeasureBox {
                index: i,
                number: None,
                system_id: sys.id,
                x: st.left,
                y: sys.top - interline,
                w: (st.right - st.left).max(1.0),
                h: (sys.bottom - sys.top) + 2.0 * interline,
                abnormal: st.abnormal,
                agreement: None,
                status: "unknown",
            })
            .collect();

        let aud_measures: Option<&Vec<Measure>> = per_sheet.as_ref().map(|v| &v[idx]);
        if let Some(am) = aud_measures {
            if am.len() == measures.len() {
                for (mb, m) in measures.iter_mut().zip(am.iter()) {
                    mb.number = Some(m.number.clone());
                }
            }
        }

        let homr = homr_pages[idx].take();
        let mut homr_staves = Vec::new();
        let page_homr_used = homr.is_some();

        if let Some(hp) = homr {
            homr_staves = hp.staves;
            mark_found(&mut homr_staves, &sheet.staves);
            let missing = homr_staves.iter().filter(|b| !b.found_by_audiveris).count();
            if missing > 0 {
                summary.missing_staves += missing;
                page_warnings.push(t2(
                    "{} Notenzeile(n) nur von der zweiten Erkennung gefunden (rot gestrichelt).",
                    "{} staff line(s) found only by the second recognizer (dashed red).",
                    &[&missing.to_string()],
                ));
            }

            match (aud_measures, hp.score.as_ref()) {
                (Some(am), Some(hs)) if am.len() == measures.len() => {
                    let al = align(am, &hs.measures);
                    for (mb, a) in measures.iter_mut().zip(al) {
                        match a {
                            Some((_, sim)) => {
                                mb.agreement = Some(sim);
                                mb.status = if sim >= AGREE {
                                    "agree"
                                } else if sim >= PARTIAL {
                                    "partial"
                                } else {
                                    "differ"
                                };
                            }
                            None => mb.status = "unconfirmed",
                        }
                    }
                }
                (_, None) => page_warnings.push(tr("Die zweite Erkennung konnte diese Seite nicht lesen.", "The second recognizer could not read this page.").into()),
                _ => {}
            }
        }

        for mb in &measures {
            match mb.status {
                "agree" => summary.agree += 1,
                "partial" => summary.partial += 1,
                "differ" => summary.differ += 1,
                "unconfirmed" => summary.unconfirmed += 1,
                _ => {}
            }
        }
        summary.measures += measures.len();
        summary.symbols += sheet.symbols.len();

        pages.push(PageReport {
            number: sheet.number,
            width: sheet.width,
            height: sheet.height,
            interline: sheet.interline,
            image_kind: sheet.image_kind,
            staves: sheet.staves,
            systems: sheet.systems,
            symbols: sheet.symbols,
            measures,
            homr_staves,
            homr_used: page_homr_used,
            checks: vec![],
            notes: vec![],
            staff_info: vec![],
            arcs: vec![],
            directions: vec![],
            warnings: page_warnings,
        });
    }

    Report { categories: categories(), pages, summary, warnings }
}

/// Teilt die Takte des Audiveris-MusicXML auf die Seiten auf.
///
/// Audiveris exportiert jeden „Measure Stack“ als einen Takt, Seite für Seite.
/// Stimmen die Gesamtzahlen überein, wird nach Stack-Anzahl geschnitten,
/// sonst nach `<print new-page="yes">`-Markierungen.
pub fn split_measures(book: &OmrBook, score: &Score) -> Option<Vec<Vec<Measure>>> {
    let counts: Vec<usize> = book.sheets.iter().map(|s| s.stacks_in_order().len()).collect();
    let total: usize = counts.iter().sum();

    if total == score.measures.len() {
        let mut out = Vec::new();
        let mut it = score.measures.iter().cloned();
        for c in counts {
            out.push(it.by_ref().take(c).collect());
        }
        return Some(out);
    }

    // Fallback: Seitenumbrüche im MusicXML
    let mut chunks: Vec<Vec<Measure>> = Vec::new();
    for m in &score.measures {
        if m.new_page || chunks.is_empty() {
            chunks.push(Vec::new());
        }
        chunks.last_mut().unwrap().push(m.clone());
    }
    let non_empty: Vec<usize> = counts
        .iter()
        .enumerate()
        .filter(|(_, c)| **c > 0)
        .map(|(i, _)| i)
        .collect();
    if chunks.len() == non_empty.len() {
        let mut out = vec![Vec::new(); counts.len()];
        for (chunk, i) in chunks.into_iter().zip(non_empty) {
            out[i] = chunk;
        }
        return Some(out);
    }
    None
}
