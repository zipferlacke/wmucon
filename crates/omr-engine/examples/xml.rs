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
        .map(|p| {
            let a = analyze_page(p).unwrap();
            session::recognize_page(&a, ocr.as_ref(), omr_engine::ocr::TextLang::Auto)
        })
        .collect();
    let rep = session::make_report(&pages);
    if let Ok(path) = std::env::var("OMR_REPORT") {
        std::fs::write(path, serde_json::to_string(&rep).unwrap()).unwrap();
    }
    for p in &rep.pages {
        for c in &p.checks {
            eprintln!("Prüfen: {} Zeile {} Takt {:?} fehlt {:?} bei {:.0},{:.0}", c.kind, c.staff, c.measure, c.missing, c.x, c.y);
        }
    }
    let title = session::title_of(&pages).unwrap_or("Noten".into());
    std::fs::write(&a[1], session::musicxml(&title, &pages, session::VerseLayout::parse(&std::env::var("OMR_VERSES").unwrap_or_default())).expect("keine Noten")).unwrap();
}
