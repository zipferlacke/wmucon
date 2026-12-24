//! Erkannte Noten vieler Bilder als JSON-Zeilen (für den Vergleich mit echten Scans, tools/train/olimpic.py):
//!   cargo run --release --example noten -- bild1 bild2 …
use omr_engine::{input::load, page::analyze_page, session};

fn main() {
    for p in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        let run = std::panic::catch_unwind(|| {
            let pages = load(std::path::Path::new(&p)).ok()?;
            let a = analyze_page(&pages[0]).ok()?;
            let st = session::recognize_page(&a, None, omr_engine::ocr::TextLang::Auto);
            let keys: Vec<_> = st.music.systems.iter().map(|s| serde_json::json!([s.keys, s.clefs.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>()])).collect();
            let mut v = serde_json::to_value(session::make_report(&[st])).ok()?;
            v["keys"] = keys.into();
            // STREIFEN=ordner: Notenzeilen-Streifen und rohe Funde fürs Nachtrainieren (tools/train/echte_streifen.py)
            if let Ok(dir) = std::env::var("STREIFEN") {
                let tag: String = p.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
                let mut out = Vec::new();
                for (k, s) in a.staves.iter().enumerate() {
                    let (l, r) = (s.left - 10.0, s.right + 10.0);
                    let Some(st) = omr_engine::detect::strip(&a.image, &a.staves, k, l, r) else { continue };
                    let f = format!("{tag}_{k}.png");
                    image::GrayImage::from_raw(st.w as u32, (st.px.len() / st.w) as u32, st.px.clone())?.save(std::path::Path::new(&dir).join(&f)).ok()?;
                    let dets: Vec<_> = omr_engine::detect::detect_range(&a.image, &a.staves, k, l, r).iter().map(|d| serde_json::json!([d.class, d.prob, d.x, d.y, d.w, d.h])).collect();
                    out.push(serde_json::json!({ "img": f, "x0": st.x0, "k": st.k_px, "mids": st.mids.iter().map(|m| (m * 10.0).round() / 10.0).collect::<Vec<_>>(), "left": s.left, "right": s.right, "dets": dets }));
                }
                v["streifen"] = out.into();
            }
            Some(v)
        });
        let r = run.ok().flatten().unwrap_or_default();
        println!("{}", serde_json::json!({ "img": p, "keys": r["keys"], "streifen": r["streifen"], "sek": t.elapsed().as_secs_f64(), "notes": r["pages"][0]["notes"], "measures": r["pages"][0]["measures"] }));
    }
}
