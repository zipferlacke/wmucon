//! Datei → MusicXML (wie die App): cargo run --release --example xml -- noten.pdf aus.musicxml
use omr_engine::{input::load, page::analyze_page, session};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let ocr = std::env::var("WMUCON_MODELS").ok().and_then(|d| {
        let d = std::path::PathBuf::from(d);
        omr_engine::ocr::Ocr::load(&d.join("PP-OCRv6_det_small.onnx"), &d.join("PP-OCRv6_rec_small.onnx"), None).ok()
    });
    let pages: Vec<_> = load(std::path::Path::new(&a[0]))
        .unwrap()
        .iter()
        .map(|p| session::recognize_page(&analyze_page(p).unwrap(), ocr.as_ref(), omr_engine::ocr::TextLang::Auto))
        .collect();
    let title = session::title_of(&pages).unwrap_or("Noten".into());
    std::fs::write(&a[1], session::musicxml(&title, &pages).expect("keine Noten")).unwrap();
}
