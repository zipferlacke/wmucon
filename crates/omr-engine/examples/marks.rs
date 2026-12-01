//! Takte und Wiederholungszeichen einer Seite ausgeben: cargo run --release --example marks -- seite.pdf
use omr_engine::{input::load, page::analyze_page, recognize::recognize};
fn main() {
    let p = std::env::args().nth(1).expect("Datei");
    let pages = load(std::path::Path::new(&p)).unwrap();
    let a = analyze_page(&pages[0]).unwrap();
    let r = recognize(&a).unwrap();
    let il = a.scale.unwrap().interline as f64;
    for (k, s) in a.staves.iter().enumerate() {
        println!("Zeile {k}: x {:.0}-{:.0} y {:.0}-{:.0}", s.left, s.right, s.top, s.bottom);
    }
    for g in &r.symbols.bar_groups {
        println!("Gruppe x {:.0} Zeilen {}..{} {} Punkte l{} r{}", g.x, g.first, g.last, g.style, g.dots_left, g.dots_right);
    }
    for v in &r.symbols.nav.voltas {
        println!("Volta {:?}", v);
    }
    for s in &r.symbols.nav.signs {
        println!("Zeichen {:?}", s);
    }
    println!("Faulenzer {:?}", r.symbols.similes);
    if let Ok(rg) = std::env::var("OMR_STEMS") {
        let (a, b) = rg.split_once('-').unwrap();
        let (a, b): (f64, f64) = (a.parse().unwrap(), b.parse().unwrap());
        for st in r.symbols.stems.iter().filter(|s| s.x >= a && s.x <= b) {
            println!("Hals x {:.0} y {:.0}-{:.0} up {} flags {} beamed {}", st.x, st.y0, st.y1, st.up, st.flags, st.beamed);
        }
        for re in r.symbols.rests.iter().filter(|s| s.x >= a && s.x <= b) {
            println!("Pause x {:.0} dur {} bbox {:?}", re.x, re.dur, re.bbox);
        }
    }
    for (si, s) in r.music.systems.iter().enumerate() {
        let m: Vec<String> = s.measures.iter().map(|m| format!("[{:.0}-{:.0} {:.1}IL {:?}]", m.left, m.right, (m.right - m.left) / il, m.marks)).collect();
        println!("System {si} Zeilen {:?}: {}", s.staves, m.join(" "));
    }
}
// (Hilfe) OMR_STEMS=x0-x1 gibt Hälse und Pausen in diesem Bereich aus
#[allow(dead_code)]
fn _unused() {}
