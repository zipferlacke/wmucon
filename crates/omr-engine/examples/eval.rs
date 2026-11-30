//! Trefferquote über beliebig viele Seiten: cargo run --release --example eval -- bild1 lösung1.json [bild2 lösung2.json …]
#[path = "../tests/eval_common.rs"]
mod eval_common;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut t, mut f, mut d, mut lt, mut lo, mut so, mut n) = (0, 0, 0, 0, 0, 0, 0);
    for p in a.chunks(2) {
        let s = eval_common::evaluate_paths(std::path::Path::new(&p[0]), std::path::Path::new(&p[1]));
        t += s.truth;
        f += s.full;
        d += s.found;
        lt += s.lyr_truth;
        lo += s.lyr_ok;
        so += s.systems_ok as usize;
        n += 1;
    }
    println!(
        "GESAMT: {:.1} % richtig (Tonhöhe+Dauer), Präzision {:.1} % | Systeme richtig gruppiert {so}/{n} | Liedtext-Silben {:.1} % ({lo}/{lt})",
        100.0 * f as f64 / t as f64,
        100.0 * f as f64 / d as f64,
        100.0 * lo as f64 / lt.max(1) as f64
    );
}
