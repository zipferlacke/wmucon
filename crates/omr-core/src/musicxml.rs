//! Liest MusicXML (partwise) in eine einfache, vergleichbare Form:
//! pro Takt eine Liste von Tokens (Einsatzzeit, Tonhöhe, Dauer).
//!
//! Stimmen, Systeme und Parts werden zusammengeworfen – für den Vergleich
//! zweier Erkennungen zählt nur „welcher Ton klingt wann wie lange“.

use crate::xml::{attrs, local_name};
use crate::{Error, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;
use std::io::{Cursor, Read};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    /// Einsatz in Viertelnoten ab Taktbeginn.
    pub onset: f64,
    /// MIDI-Tonhöhe, `None` = Pause.
    pub midi: Option<i32>,
    /// Dauer in Viertelnoten.
    pub dur: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    /// `number`-Attribut des Takts (kann Text sein, z. B. "X1").
    pub number: String,
    pub tokens: Vec<Token>,
    /// Takt beginnt eine neue Seite (`<print new-page="yes">`).
    pub new_page: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub part_count: usize,
    pub measures: Vec<Measure>,
}

/// `.mxl` (ZIP) oder unkomprimiertes MusicXML – wird am Inhalt erkannt.
pub fn parse_musicxml_any(bytes: &[u8]) -> Result<Score> {
    if bytes.starts_with(b"PK") {
        parse_mxl(bytes)
    } else {
        parse_musicxml(bytes)
    }
}

/// Komprimiertes MusicXML: `META-INF/container.xml` zeigt auf die Hauptdatei.
pub fn parse_mxl(bytes: &[u8]) -> Result<Score> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut root: Option<String> = None;

    if let Ok(mut f) = zip.by_name("META-INF/container.xml") {
        let mut s = String::new();
        f.read_to_string(&mut s)?;
        let mut r = Reader::from_str(&s);
        loop {
            match r.read_event() {
                Ok(Event::Start(e)) | Ok(Event::Empty(e)) if local_name(&e) == "rootfile" => {
                    root = attrs(&e).get("full-path").cloned();
                    break;
                }
                Ok(Event::Eof) | Err(_) => break,
                _ => {}
            }
        }
    }
    let root = match root {
        Some(r) => r,
        None => zip
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .find(|n| {
                !n.starts_with("META-INF") && (n.ends_with(".xml") || n.ends_with(".musicxml"))
            })
            .ok_or_else(|| Error::Format("MXL enthält keine MusicXML-Datei".into()))?,
    };
    let mut f = zip.by_name(&root)?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf)?;
    parse_musicxml(&buf)
}

#[derive(Default)]
struct NoteState {
    is_rest: bool,
    is_chord: bool,
    is_grace: bool,
    step: Option<char>,
    alter: f64,
    octave: Option<i32>,
    duration: f64,
}

/// Unkomprimiertes `score-partwise`.
pub fn parse_musicxml(xml: &[u8]) -> Result<Score> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();

    // measures[i] sammelt Tokens aller Parts für Takt i
    let mut measures: Vec<Measure> = Vec::new();
    let mut part_count = 0usize;
    let mut saw_timewise = false;

    let mut measure_idx = 0usize;
    let mut divisions = 1.0f64;
    let mut pos = 0.0f64;
    let mut last_onset = 0.0f64;

    let mut in_note = false;
    let mut note = NoteState::default();
    let mut in_backup = false;
    let mut in_forward = false;
    let mut text_target: Option<&'static str> = None;

    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| Error::Xml(format!("Position {}: {e}", reader.buffer_position())))?;
        match ev {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let is_empty = matches!(ev, Event::Empty(_));
                let name = local_name(e);
                match name.as_str() {
                    "score-timewise" => saw_timewise = true,
                    "part" => {
                        part_count += 1;
                        measure_idx = 0;
                        divisions = 1.0;
                    }
                    "measure" => {
                        if measures.len() <= measure_idx {
                            measures.push(Measure {
                                number: attrs(e).get("number").cloned().unwrap_or_default(),
                                ..Default::default()
                            });
                        }
                        pos = 0.0;
                        last_onset = 0.0;
                        if is_empty {
                            measure_idx += 1;
                        }
                    }
                    "print" => {
                        let a = attrs(e);
                        if a.get("new-page").map(|v| v == "yes").unwrap_or(false) {
                            if let Some(m) = measures.get_mut(measure_idx) {
                                m.new_page = true;
                            }
                        }
                    }
                    "note" => {
                        in_note = true;
                        note = NoteState::default();
                    }
                    "rest" if in_note => note.is_rest = true,
                    "chord" if in_note => note.is_chord = true,
                    "grace" if in_note => note.is_grace = true,
                    "backup" => in_backup = true,
                    "forward" => in_forward = true,
                    "divisions" => text_target = Some("divisions"),
                    "duration" => text_target = Some("duration"),
                    "step" if in_note => text_target = Some("step"),
                    "alter" if in_note => text_target = Some("alter"),
                    "octave" if in_note => text_target = Some("octave"),
                    _ => {}
                }
                if is_empty && name != "measure" {
                    text_target = None;
                }
            }
            Event::Text(t) => {
                if let Some(target) = text_target.take() {
                    let raw = (*t).trim().to_string();
                    match target {
                        "divisions" => {
                            if let Ok(d) = raw.parse::<f64>() {
                                if d > 0.0 {
                                    divisions = d;
                                }
                            }
                        }
                        "duration" => {
                            let d = raw.parse::<f64>().unwrap_or(0.0);
                            if in_note {
                                note.duration = d;
                            } else if in_backup {
                                pos -= d;
                            } else if in_forward {
                                pos += d;
                            }
                        }
                        "step" => note.step = raw.chars().next(),
                        "alter" => note.alter = raw.parse().unwrap_or(0.0),
                        "octave" => note.octave = raw.parse().ok(),
                        _ => {}
                    }
                }
            }
            Event::End(ref e) => {
                text_target = None;
                let ln = e.local_name();
                match AsRef::<str>::as_ref(&ln) {
                    "note" => {
                        in_note = false;
                        if !note.is_grace {
                            let onset = if note.is_chord { last_onset } else { pos };
                            let midi = if note.is_rest {
                                None
                            } else {
                                note.step
                                    .zip(note.octave)
                                    .map(|(s, o)| to_midi(s, note.alter, o))
                            };
                            if let Some(m) = measures.get_mut(measure_idx) {
                                m.tokens.push(Token {
                                    onset: quantize(onset / divisions),
                                    midi,
                                    dur: quantize(note.duration / divisions),
                                });
                            }
                            if !note.is_chord {
                                last_onset = pos;
                                pos += note.duration;
                            }
                        }
                    }
                    "backup" => in_backup = false,
                    "forward" => in_forward = false,
                    "measure" => measure_idx += 1,
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    if saw_timewise && measures.is_empty() {
        return Err(Error::Format(
            "score-timewise wird nicht unterstützt (bitte partwise exportieren)".into(),
        ));
    }
    for m in &mut measures {
        m.tokens.sort_by(|a, b| {
            a.onset
                .total_cmp(&b.onset)
                .then(a.midi.unwrap_or(-1).cmp(&b.midi.unwrap_or(-1)))
        });
    }
    Ok(Score { part_count, measures })
}

fn to_midi(step: char, alter: f64, octave: i32) -> i32 {
    let base = match step.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => 0,
    };
    (octave + 1) * 12 + base + alter.round() as i32
}

/// Auf 1/48 Viertel runden, damit Triolen/Rundungsfehler vergleichbar bleiben.
fn quantize(v: f64) -> f64 {
    (v * 48.0).round() / 48.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &str = r#"<?xml version="1.0"?>
<score-partwise version="4.0">
  <part-list><score-part id="P1"><part-name>Piano</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <print new-page="yes"/>
      <attributes><divisions>2</divisions></attributes>
      <note><pitch><step>C</step><octave>4</octave></pitch><duration>2</duration></note>
      <note><chord/><pitch><step>E</step><octave>4</octave></pitch><duration>2</duration></note>
      <note><rest/><duration>2</duration></note>
      <backup><duration>4</duration></backup>
      <note><pitch><step>F</step><alter>1</alter><octave>3</octave></pitch><duration>4</duration></note>
    </measure>
    <measure number="2">
      <note><grace/><pitch><step>D</step><octave>5</octave></pitch></note>
      <note><pitch><step>B</step><alter>-1</alter><octave>4</octave></pitch><duration>8</duration></note>
    </measure>
  </part>
</score-partwise>"#;

    #[test]
    fn parses_tokens() {
        let s = parse_musicxml(SIMPLE.as_bytes()).unwrap();
        assert_eq!(s.part_count, 1);
        assert_eq!(s.measures.len(), 2);
        let m1 = &s.measures[0];
        assert!(m1.new_page);
        // F#3 @0 (dur 2), C4 @0, E4 @0, Pause @1
        assert_eq!(m1.tokens.len(), 4);
        assert_eq!(m1.tokens[0], Token { onset: 0.0, midi: Some(54), dur: 2.0 });
        assert!(m1.tokens.iter().any(|t| t.midi == Some(60) && t.onset == 0.0));
        assert!(m1.tokens.iter().any(|t| t.midi == Some(64) && t.onset == 0.0));
        assert!(m1.tokens.iter().any(|t| t.midi.is_none() && t.onset == 1.0));
        // Vorschlagsnote wird ignoriert, Bb4 = 70
        assert_eq!(s.measures[1].tokens, vec![Token { onset: 0.0, midi: Some(70), dur: 4.0 }]);
    }
}
