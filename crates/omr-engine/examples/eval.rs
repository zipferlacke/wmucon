//! Trefferquote über beliebig viele Seiten: cargo run --release --example eval -- bild1 lösung1.json [bild2 lösung2.json …]
#[path = "../tests/eval_common.rs"]
mod eval_common;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (mut t, mut f, mut d, mut lt, mut lo, mut so, mut n) = (0, 0, 0, 0, 0, 0, 0);
    let (mut mt, mut mo, mut mf) = (0, 0, 0);
    let mut by: Vec<(i64, usize, usize)> = vec![];
    for p in a.chunks(2) {
        let s = eval_common::evaluate_paths(std::path::Path::new(&p[0]), std::path::Path::new(&p[1]));
        t += s.truth;
        f += s.full;
        d += s.found;
        lt += s.lyr_truth;
        lo += s.lyr_ok;
        so += s.systems_ok as usize;
        n += 1;
        mt += s.marks_truth;
        mo += s.marks_ok;
        mf += s.marks_found;
        for (du, a, b) in s.by_dur {
            match by.iter_mut().find(|e| e.0 == du) {
                Some(e) => { e.1 += a; e.2 += b; }
                None => by.push((du, a, b)),
            }
        }
    }
    by.sort();
    let names = |du: i64| match du { 1 => "16tel", 2 => "Achtel", 3 => "punkt. Achtel", 4 => "Viertel", 6 => "punkt. Viertel", 8 => "Halbe", 12 => "punkt. Halbe", 16 => "Ganze", _ => "?" };
    let parts: Vec<String> = by.iter().map(|(du, a, b)| format!("{} {:.0} % ({b}/{a})", names(*du), 100.0 * *b as f64 / *a as f64)).collect();
    println!("Nach Notenwert (Noten+Pausen): {}", parts.join(" | "));
    println!("Wiederholungen/Sprünge: {mo}/{mt} richtig, {mf} gefunden");
    println!(
        "GESAMT: {:.1} % richtig (Tonhöhe+Dauer), Präzision {:.1} % | Systeme richtig gruppiert {so}/{n} | Liedtext-Silben {:.1} % ({lo}/{lt})",
        100.0 * f as f64 / t as f64,
        100.0 * f as f64 / d as f64,
        100.0 * lo as f64 / lt.max(1) as f64
    );
}
