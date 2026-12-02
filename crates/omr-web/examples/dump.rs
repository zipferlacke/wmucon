//! Testhilfe: Browser-Sitzung nativ durchspielen und die Antworten ablegen (für Oberflächentests).
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let bytes = std::fs::read(&a[0]).unwrap();
    let out = std::path::PathBuf::from(&a[1]);
    std::fs::create_dir_all(&out).unwrap();
    let mut s = omr_web::Session::new(bytes, "lied.pdf".into()).map_err(|_| "Datei").unwrap();
    for i in 0..s.page_count() {
        println!("{}", s.analyze(i).map_err(|_| "Seite").unwrap());
        std::fs::write(out.join(format!("page{i}.png")), s.page_png(i).unwrap()).unwrap();
    }
    std::fs::write(out.join("result.json"), s.result().map_err(|_| "Ergebnis").unwrap()).unwrap();
    std::fs::write(out.join("recheck.json"), s.recheck(0, 0.0, 0.0, 10.0, 10.0, "nothing").map_err(|_| "Prüfen").unwrap()).unwrap();
    std::fs::write(out.join("score.musicxml"), s.musicxml(None).unwrap()).unwrap();
}
