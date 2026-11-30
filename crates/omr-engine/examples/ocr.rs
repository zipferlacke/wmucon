//! Texterkennung testen: cargo run --release -p omr-engine --example ocr -- <modelle-ordner> <bild>
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::Path::new(&a[1]);
    let t = std::time::Instant::now();
    let cyr = dir.join("eslav_PP-OCRv5_rec_mobile.onnx");
    let dict = dir.join("ppocrv5_eslav_dict.txt");
    let ocr = omr_engine::ocr::Ocr::load(
        &dir.join("PP-OCRv6_det_small.onnx"),
        &dir.join("PP-OCRv6_rec_small.onnx"),
        cyr.is_file().then(|| (cyr.as_path(), dict.is_file().then_some(dict.as_path()))),
    )
    .unwrap();
    println!("geladen in {:?}, Schriften {:?}", t.elapsed(), ocr.scripts());
    let img = image::open(&a[2]).unwrap().to_luma8();
    let t = std::time::Instant::now();
    let lang = omr_engine::ocr::TextLang::parse(&std::env::var("LANG_TEXT").unwrap_or_default());
    for b in ocr.read_lang(&img, &[], lang) {
        println!("({:.0},{:.0},{:.0},{:.0}) {:.2} {} {} | {}", b.x, b.y, b.x + b.w, b.y + b.h, b.conf, b.script, b.role, b.text);
        if std::env::var("XS").is_ok() {
            println!("    {:?}", b.text.chars().zip(b.char_x.iter().map(|x| *x as i64)).collect::<Vec<_>>());
        }
    }
    println!("gelesen in {:?}", t.elapsed());
}
