//! KI-Karte testen: ai modell.onnx seite.pdf karte.png
use omr_engine::{ai::SegModel, input::load, page::analyze_page};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let m = SegModel::load(std::path::Path::new(&a[0])).unwrap();
    let pages = load(std::path::Path::new(&a[1])).unwrap();
    let p = analyze_page(&pages[0]).unwrap();
    let il = p.scale.unwrap().interline as f64;
    let rows: Vec<(f64, f64)> = p.staves.iter().map(|s| (s.top - 5.0 * il, s.bottom + 5.0 * il)).collect();
    let t = std::time::Instant::now();
    let map = m.segment(&p.image, il, &rows).unwrap();
    eprintln!("Karte {}×{} in {:.1} s", map.width, map.height, t.elapsed().as_secs_f64());
    let cols = [[255u8, 255, 255], [220, 0, 0], [0, 150, 0], [0, 0, 230]];
    let img = image::RgbImage::from_fn(map.width, map.height, |x, y| image::Rgb(cols[map.cls[(y * map.width + x) as usize] as usize]));
    img.save(&a[2]).unwrap();
}
