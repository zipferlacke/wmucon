use omr_engine::{input::load, page::analyze_page, raster::{components, remove_staff_lines}};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (cx, cy): (u32, u32) = (a[2].parse().unwrap(), a[3].parse().unwrap());
    let pages = load(std::path::Path::new(&a[1])).unwrap();
    let an = analyze_page(&pages[0]).unwrap();
    let s = an.scale.unwrap();
    let clean = remove_staff_lines(&an.binary, &an.staves, s.line);
    let (_l, comps) = components(&clean, false);
    for c in comps.iter().filter(|c| c.x0 < cx + 60 && c.x1 + 60 > cx && c.y0 < cy + 60 && c.y1 + 60 > cy && c.area < 5000) {
        println!("white {:?} w {} h {}", c, c.w(), c.h());
    }
    let (_l, comps) = components(&clean, true);
    for c in comps.iter().filter(|c| c.x0 < cx + 40 && c.x1 + 40 > cx && c.y0 < cy + 40 && c.y1 + 40 > cy) {
        println!("black {:?} w {} h {}", c, c.w(), c.h());
    }
    // Ausschnitt speichern
    let crop = image::imageops::crop_imm(&an.image, cx - 60, cy - 60, 120, 120).to_image();
    crop.save("/tmp/hole_crop.png").unwrap();
    let mut b = image::GrayImage::new(120, 120);
    for y in 0..120 { for x in 0..120 { b.put_pixel(x, y, image::Luma([if clean.get(cx - 60 + x, cy - 60 + y) { 0 } else { 255 }])); } }
    b.save("/tmp/hole_clean.png").unwrap();
    println!("line {:.2} il {:.2}", s.line, s.interline);
}
