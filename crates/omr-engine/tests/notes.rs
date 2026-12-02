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
    let xml = to_musicxml(&[r.music.clone()], &ScoreMeta { title: "Test & <Titel>", verses: Default::default(), layout });
    assert!(xml.contains("<page-layout>") && xml.contains("<system-distance>") && xml.contains(" width=\""));
    assert!(xml.contains(">2. Strophe: Grüße aus Köln</words>"), "Strophentext als Text unter der letzten Zeile");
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
    let xml = to_musicxml(&[r.music.clone()], &ScoreMeta { title: "Volta", verses: Default::default(), layout });
    assert!(xml.contains("<repeat direction=\"forward\"/>") && xml.contains("<repeat direction=\"backward\"/>"));
    assert!(xml.contains("<ending number=\"1\" type=\"start\">") && xml.contains("<ending number=\"2\" type=\"start\">"));
    assert!(xml.contains("<type>16th</type>"));
    omr_core::musicxml::parse_musicxml(xml.as_bytes()).expect("gültiges MusicXML");
}

/// Eigene Korrekturen: Kopf löschen, wieder hinzufügen, Vorzeichen setzen
#[test]
fn user_corrections() {
    use omr_engine::page::{Hint, Region};
    use omr_engine::session::{recheck_page, recognize_page};
    let pages = omr_engine::input::load(&fixture("score4_volta.pdf")).unwrap();
    let a = omr_engine::page::analyze_page(&pages[0]).unwrap();
    let st = recognize_page(&a, None, omr_engine::ocr::TextLang::Auto);
    let heads = |s: &omr_engine::session::PageState| s.symbols.iter().filter(|x| x.kind == "head").count();
    let n = heads(&st);
    let h = st.symbols.iter().find(|x| x.kind == "head").unwrap().clone();
    let r = Region { x: h.x - 2.0, y: h.y - 2.0, w: h.w + 4.0, h: h.h + 4.0 };
    let (gone, _, _) = recheck_page(&st, a.image.clone(), r, Hint::Erase, None, omr_engine::ocr::TextLang::Auto);
    assert_eq!(heads(&gone), n - 1);
    let (back, _, _) = recheck_page(&gone, a.image.clone(), r, Hint::Head, None, omr_engine::ocr::TextLang::Auto);
    assert_eq!(heads(&back), n);
    assert_eq!(back.corrections.len(), 2);
    // ♭ links vor die Note
    let acc = Region { x: h.x - 1.6 * (h.w), y: h.y, w: h.w * 0.8, h: h.h };
    let (flat, _, _) = recheck_page(&back, a.image.clone(), acc, Hint::Flat, None, omr_engine::ocr::TextLang::Auto);
    let has_flat = flat.music.systems.iter().flat_map(|s| &s.measures).flat_map(|m| &m.staves).flatten().any(|e| match &e.kind {
        omr_engine::music::EventKind::Note { pitches, .. } => pitches.iter().any(|p| p.alter == -1),
        _ => false,
    });
    assert!(has_flat);
}

#[test]
fn notenwert_und_punkt_korrigieren() {
    use omr_engine::page::{Hint, Region};
    use omr_engine::session::{recheck_page, recognize_page};
    let pages = omr_engine::input::load(&fixture("score4_volta.pdf")).unwrap();
    let a = omr_engine::page::analyze_page(&pages[0]).unwrap();
    let st = recognize_page(&a, None, omr_engine::ocr::TextLang::Auto);
    let h = st.symbols.iter().find(|x| x.kind == "head").unwrap().clone();
    let (cx, cy) = (h.x + h.w / 2.0, h.y + h.h / 2.0);
    let r = Region { x: h.x - 2.0, y: h.y - 2.0, w: h.w + 4.0, h: h.h + 4.0 };
    let dur_at = |s: &omr_engine::session::PageState| {
        s.music
            .systems
            .iter()
            .flat_map(|s| &s.measures)
            .flat_map(|m| &m.staves)
            .flatten()
            .filter(|e| matches!(e.kind, omr_engine::music::EventKind::Note { .. }))
            .min_by(|a, b| (a.x - cx).abs().total_cmp(&(b.x - cx).abs()))
            .map(|e| e.dur)
            .unwrap()
    };
    let _ = cy;
    let (eighth, _, _) = recheck_page(&st, a.image.clone(), r, Hint::NoteEighth, None, omr_engine::ocr::TextLang::Auto);
    assert_eq!(dur_at(&eighth), 0.5);
    let (dotted, _, _) = recheck_page(&eighth, a.image.clone(), r, Hint::Dot, None, omr_engine::ocr::TextLang::Auto);
    assert_eq!(dur_at(&dotted), 0.75);
    let (undotted, _, _) = recheck_page(&dotted, a.image.clone(), r, Hint::Dot, None, omr_engine::ocr::TextLang::Auto);
    assert_eq!(dur_at(&undotted), 0.5);
}

#[test]
fn zeichen_klassifikator_laeuft() {
    // Modell ist eingebettet und liefert für jede Stelle ein Ergebnis
    assert!(omr_engine::glyphs::available());
    let img = image::GrayImage::from_pixel(200, 200, image::Luma([255]));
    let r = omr_engine::glyphs::classify(&img, 20.0, &[(100.0, 100.0), (50.0, 60.0)]);
    assert_eq!(r.len(), 2);
    // leere Fläche ist Hintergrund
    assert_eq!(r[0].class, "background");
}
