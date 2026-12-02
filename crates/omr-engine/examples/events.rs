//! Erkannte Ereignisse eines Systems ausgeben: events modell.onnx|- seite.pdf system
use omr_engine::music::EventKind;
use omr_engine::{input::load, page::analyze_page, recognize};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let pages = load(std::path::Path::new(&a[1])).unwrap();
    let p = analyze_page(&pages[0]).unwrap();
    let map = (a[0] != "-").then(|| {
        let cache = std::path::PathBuf::from(format!("{}.karte", a[1]));
        omr_engine::ai::cached(&cache, || {
            let m = omr_engine::ai::SegModel::load(std::path::Path::new(&a[0])).unwrap();
            recognize::segment(&p, &m)
        })
        .unwrap()
    });
    // Texte (WMUCON_MODELS) für Liedtext
    let texts = std::env::var("WMUCON_MODELS").ok().map(|d| {
        let d = std::path::PathBuf::from(d);
        omr_engine::ocr::Ocr::load(&d.join("PP-OCRv6_det_small.onnx"), &d.join("PP-OCRv6_rec_small.onnx"), None).unwrap().read(&p.image, &p.staves)
    }).unwrap_or_default();
    let r = recognize::recognize_full(&p, &texts, map.as_ref()).unwrap();
    let si: usize = a[2].parse().unwrap();
    let sys = &r.music.systems[si];
    for (mi, m) in sys.measures.iter().enumerate() {
        println!("Takt {mi} (Dauern {:?})", m.durations());
        for (j, ev) in m.staves.iter().enumerate() {
            let s: Vec<String> = ev
                .iter()
                .map(|e| match &e.kind {
                    EventKind::Note { pitches, .. } => format!("v{}:{}/{}{}", e.voice, pitches.iter().map(|p| format!("{}{}{}", p.step(), match p.alter { 1 => "#", -1 => "b", _ => "" }, p.octave())).collect::<Vec<_>>().join("+"), e.dur, format!("{}{}{}", if e.dot_hint { "•?" } else { "" }, e.arcs.iter().map(|a| match (a.tie, a.start) { (true, true) => "~", (true, false) => "~|", (false, true) => "(", (false, false) => ")" }).collect::<String>(), e.lyrics.iter().filter(|l| l.verse == 1).map(|l| format!("[{}]", l.text)).collect::<String>())),
                    EventKind::Rest => format!("v{}:R/{}", e.voice, e.dur),
                })
                .collect();
            println!("  Zeile {j}: {}", s.join(" "));
        }
    }
}
