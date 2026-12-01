//! Trefferquote der Notenerkennung auf generierten Seiten mit bekannter Lösung
//! (tools/gen_score.py). Vergleicht pro Notenzeile und Takt die Folge aus
//! (Tonhöhen, Dauer) bzw. (Pause, Dauer). `OMR_DIFF=1` zeigt abweichende Takte.

mod eval_common;
use eval_common::evaluate_paths;
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn rate(img: &str, json: &str) -> f64 {
    let s = evaluate_paths(&fixture(img), &fixture(json));
    s.full as f64 / s.truth as f64
}

#[test]
fn accuracy_pdf() {
    assert!(rate("score1.pdf", "score1.json") >= 0.95);
}

#[test]
fn accuracy_scan() {
    assert!(rate("score2.jpg", "score2.json") >= 0.85);
}

#[test]
fn accuracy_photo() {
    assert!(rate("score3_photo.jpg", "score3.json") >= 0.85);
}

/// MusicXML schreiben und mit dem unabhängigen Leser aus omr-core wieder einlesen.
#[test]
fn musicxml_roundtrip() {
    use omr_engine::music::{to_musicxml, PageLayout, ScoreMeta};
    let pages = omr_engine::input::load(&fixture("score1.pdf")).unwrap();
    let a = omr_engine::page::analyze_page(&pages[0]).unwrap();
    let r = omr_engine::recognize::recognize(&a).unwrap();
    let verse = omr_engine::ocr::TextBox {
        text: "2. Strophe: Grüße aus Köln".into(), x: 300.0, y: 3200.0, w: 900.0, h: 50.0,
        role: "Verse", conf: 0.9, script: "latin", char_x: vec![],
    };
    let texts = [verse];
    let layout = vec![PageLayout { width: a.image.width() as f64, height: a.image.height() as f64, interline: a.scale.unwrap().interline as f64, staves: &a.staves, texts: &texts }];
    let xml = to_musicxml(&[r.music.clone()], &ScoreMeta { title: "Test & <Titel>", layout });
    assert!(xml.contains("<page-layout>") && xml.contains("<system-distance>") && xml.contains(" width=\""));
    assert!(xml.contains("2. Strophe: Grüße aus Köln</credit-words>"), "Strophentext als Seitentext");
    assert!(xml.contains("<beats>3</beats>"));
    assert!(xml.contains("<sign>F</sign>"), "Bassschlüssel in Stimme 2");
    assert!(xml.contains("Test &amp; &lt;Titel&gt;"));
    let score = omr_core::musicxml::parse_musicxml(xml.as_bytes()).expect("gültiges MusicXML");
    assert_eq!(score.part_count, 2);
    assert_eq!(score.measures.len(), 16); // 4 Systeme × 4 Takte
    // jeder Takt ist 3 Viertel lang (Stimme 1 bzw. Ganztaktpausen)
    let notes: usize = score.measures.iter().map(|m| m.tokens.len()).sum();
    assert!(notes > 60);
    std::fs::write(std::env::temp_dir().join("wmucon-test.musicxml"), xml).unwrap();
}

/// Sechzehntel, kurze Pausen, Wiederholungen, Volten, Segno/Coda, Faulenzer (Texte wie D.S. brauchen die Texterkennung)
fn marks(img: &str, json: &str) -> (usize, usize, usize) {
    let s = eval_common::evaluate_paths(&fixture(img), &fixture(json));
    (s.marks_truth, s.marks_ok, s.marks_found)
}

#[test]
fn sixteenths_and_repeats() {
    assert!(rate("score4_volta.pdf", "score4_volta.json") >= 0.95);
    assert!(rate("score5_segno.pdf", "score5_segno.json") >= 0.95);
    assert!(rate("score6_repeat.pdf", "score6_repeat.json") >= 0.95);
    assert!(rate("score4_volta_scan.jpg", "score4_volta.json") >= 0.85);
    // Wiederholungen + Volten vollständig, ohne Fehlalarme
    let (t, ok, found) = marks("score4_volta.pdf", "score4_volta.json");
    assert_eq!((ok, found), (t, t));
    let (t, ok, found) = marks("score6_repeat.pdf", "score6_repeat.json");
    assert_eq!((ok, found), (t, t));
    // Segno, Coda und Faulenzer (ohne Texterkennung fehlen nur „To Coda“ und „D.S. al Coda“)
    let (_, ok, found) = marks("score5_segno.pdf", "score5_segno.json");
    assert_eq!((ok, found), (3, 3));
}

#[test]
fn musicxml_repeats() {
    use omr_engine::music::{to_musicxml, PageLayout, ScoreMeta};
    let pages = omr_engine::input::load(&fixture("score4_volta.pdf")).unwrap();
    let a = omr_engine::page::analyze_page(&pages[0]).unwrap();
    let r = omr_engine::recognize::recognize(&a).unwrap();
    let layout = vec![PageLayout { width: a.image.width() as f64, height: a.image.height() as f64, interline: a.scale.unwrap().interline as f64, staves: &a.staves, texts: &[] }];
    let xml = to_musicxml(&[r.music.clone()], &ScoreMeta { title: "Volta", layout });
    assert!(xml.contains("<repeat direction=\"forward\"/>") && xml.contains("<repeat direction=\"backward\"/>"));
    assert!(xml.contains("<ending number=\"1\" type=\"start\">") && xml.contains("<ending number=\"2\" type=\"start\">"));
    assert!(xml.contains("<type>16th</type>"));
    omr_core::musicxml::parse_musicxml(xml.as_bytes()).expect("gültiges MusicXML");
}
