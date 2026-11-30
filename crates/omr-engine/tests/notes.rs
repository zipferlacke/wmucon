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
