//! Weißflächen in einem Fenster ausgeben: holes2 datei x y radius
use omr_engine::{input::load, page::analyze_page, raster::components};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let pages = load(std::path::Path::new(&a[0])).unwrap();
    let p = analyze_page(&pages[0]).unwrap();
    let (x, y, r): (u32, u32, u32) = (a[1].parse().unwrap(), a[2].parse().unwrap(), a[3].parse().unwrap());
    let (_, w) = components(&p.binary, false);
    for c in w.iter().filter(|c| c.x0 + r >= x && c.x1 <= x + r && c.y0 + r >= y && c.y1 <= y + r) {
        println!("weiß x {}-{} y {}-{} fläche {}", c.x0, c.x1, c.y0, c.y1, c.area);
    }
    // ASCII-Ausschnitt
    for yy in y.saturating_sub(r)..y + r {
        let line: String = (x.saturating_sub(r)..x + r).map(|xx| if p.binary.get(xx, yy) { '#' } else { '.' }).collect();
        println!("{yy:5} {line}");
    }
}
