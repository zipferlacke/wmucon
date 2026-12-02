//! Datei → MusicXML (wie die App): cargo run --release --example xml -- noten.pdf aus.musicxml
use omr_engine::{input::load, page::analyze_page, session};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let ocr = std::env::var("WMUCON_MODELS").ok().and_then(|d| {
        let d = std::path::PathBuf::from(d);
        omr_engine::ocr::Ocr::load(&d.join("PP-OCRv6_det_small.onnx"), &d.join("PP-OCRv6_rec_small.onnx"), None).ok()
    });
    let ai = std::env::var("WMUCON_AI").ok().map(|p| omr_engine::ai::SegModel::load(std::path::Path::new(&p)).unwrap());
    let a_path = a[0].clone();
    let pages: Vec<_> = load(std::path::Path::new(&a[0]))
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let a = analyze_page(p).unwrap();
            // KI-Karte neben der Datei zwischenspeichern (Entwicklung)
            let map = ai.as_ref().and_then(|m| {
                omr_engine::ai::cached(std::path::Path::new(&format!("{}.{i}.karte", a_path)), || omr_engine::recognize::segment(&a, m))
            });
            session::recognize_page_map(&a, ocr.as_ref(), omr_engine::ocr::TextLang::Auto, map.map(std::sync::Arc::new))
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
