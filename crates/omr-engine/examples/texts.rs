//! Texte einer Seite mit Rollen: texts modelle-ordner seite.pdf
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let d = std::path::Path::new(&a[0]);
    let ocr = omr_engine::ocr::Ocr::load(&d.join("PP-OCRv6_det_small.onnx"), &d.join("PP-OCRv6_rec_small.onnx"), None).unwrap();
    let pages = omr_engine::input::load(std::path::Path::new(&a[1])).unwrap();
    let p = omr_engine::page::analyze_page(&pages[0]).unwrap();
    for b in ocr.read(&p.image, &p.staves) {
        println!("({:.0},{:.0} {:.0}×{:.0}) {:.2} {:7} | {}", b.x, b.y, b.w, b.h, b.conf, b.role, b.text);
    }
}
