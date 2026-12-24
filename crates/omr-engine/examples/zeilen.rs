//! Notenzeilen vieler Bilder: cargo run --release --example zeilen -- bild1 bild2 …
fn main() {
    for p in std::env::args().skip(1) {
        let pages = omr_engine::input::load(std::path::Path::new(&p)).unwrap();
        let a = omr_engine::page::analyze_page(&pages[0]).unwrap();
        if let Ok(o) = std::env::var("BINAER") {
            image::GrayImage::from_fn(a.binary.width, a.binary.height, |x, y| image::Luma([if a.binary.get(x, y) { 0 } else { 255 }])).save(o).unwrap();
        }
        let w = a.image.width() as f64;
        println!("{:<14} {}x{} {:?} {:.1}° Zeilen {} Breite {:?}", p.rsplit('/').next().unwrap(), a.image.width(), a.image.height(), a.scale.map(|s| (s.line, s.interline)), a.skew, a.staves.len(),
            a.staves.iter().map(|s| (100.0 * (s.right - s.left) / w).round() as i32).collect::<Vec<_>>());
    }
}
