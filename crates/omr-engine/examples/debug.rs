//! Diagnose: zeichnet erkannte Köpfe/Hälse/Taktstriche/Pausen ins Bild.
//! cargo run --release -p omr-engine --example debug -- <datei> <ausgabe.png>
use image::{Rgb, RgbImage};
use omr_engine::{input::load, page::analyze_page, recognize::recognize};

fn rect(img: &mut RgbImage, x: f64, y: f64, w: f64, h: f64, c: Rgb<u8>) {
    let (x0, y0) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let (x1, y1) = (((x + w) as u32).min(img.width() - 1), ((y + h) as u32).min(img.height() - 1));
    for xx in x0..=x1 {
        for t in 0..2 {
            img.put_pixel(xx, (y0 + t).min(y1), c);
            img.put_pixel(xx, y1.saturating_sub(t).max(y0), c);
        }
    }
    for yy in y0..=y1 {
        for t in 0..2 {
            img.put_pixel((x0 + t).min(x1), yy, c);
            img.put_pixel(x1.saturating_sub(t).max(x0), yy, c);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let pages = load(std::path::Path::new(&args[1])).unwrap();
    let a = analyze_page(&pages[0]).unwrap();
    // WMUCON_AI=modell.onnx: mit KI-Köpfen
    let r = match std::env::var("WMUCON_AI") {
        Ok(m) => {
            let cache = std::path::PathBuf::from(format!("{}.karte", args[1]));
            let map = omr_engine::ai::cached(&cache, || {
                let model = omr_engine::ai::SegModel::load(std::path::Path::new(&m)).unwrap();
                omr_engine::recognize::segment(&a, &model)
            });
            omr_engine::recognize::recognize_full(&a, &[], map.as_ref()).unwrap()
        }
        Err(_) => recognize(&a).unwrap(),
    };
    let mut img = image::DynamicImage::ImageLuma8(a.image.clone()).to_rgb8();
    for s in &r.symbols.overlay {
        let c = match s.category {
            "notes" => Rgb([0, 90, 255]),
            "stems" => Rgb([0, 180, 200]),
            "barlines" => Rgb([255, 120, 0]),
            "rests" => Rgb([0, 170, 0]),
            "accidentals" => Rgb([230, 0, 150]),
            "clefs" | "time" => Rgb([150, 0, 230]),
            "dots" => Rgb([200, 160, 0]),
            _ => Rgb([120, 120, 120]),
        };
        if s.w > 0.0 {
            rect(&mut img, s.x, s.y, s.w, s.h, c);
        }
    }
    img.save(&args[2]).unwrap();
    let il = a.scale.unwrap().interline;
    println!("interline {il:.1}, heads {}, stems {}, rests {}, barlines {}", r.symbols.heads.len(), r.symbols.stems.len(), r.symbols.rests.len(), r.symbols.barlines.len());
    for (k, h) in r.symbols.headers.iter().enumerate().take(2) { println!("header {k}: end {:.0} key {} time {}", h.end, h.key, h.time_sig); }
    for (k, st) in a.staves.iter().enumerate() {
        println!("staff {k}: top {:.0} bottom {:.0} left {:.0}", st.top, st.bottom, st.left);
    }
    for s in r.symbols.overlay.iter().filter(|s| s.category == "clefs" || s.kind == "key-alter" || s.category == "time" || (s.kind == "barline" && s.staff == Some(1))) {
        println!("{} {} x {:.0} y {:.0} w {:.0} h {:.0}", s.kind, s.shape, s.x, s.y, s.w, s.h);
    }
    for st in r.symbols.stems.iter().take(0) {
        println!("stem x {:.0} y {:.0}-{:.0} up {} flags {} beam {} heads {}", st.x, st.y0, st.y1, st.up, st.flags, st.beamed, st.heads.len());
    }
}
