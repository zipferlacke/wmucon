//! Testhilfe: unbekannte Stellen klassifizieren und die Vorschläge als Korrektur übernehmen –
//! bleibt die Korrektur nach dem Neuberechnen erhalten?
use serde_json::Value;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut s = omr_web::Session::new(std::fs::read(&a[0]).unwrap(), "lied.pdf".into()).map_err(|_| "Datei").unwrap();
    s.analyze(0).map_err(|_| "Seite").unwrap();
    if std::env::var("MANUAL").is_ok() {
        manual(&mut s);
        return;
    }
    let res: Value = serde_json::from_str(&s.result().map_err(|_| "x").unwrap()).unwrap();
    let page = &res["report"]["pages"][0];
    let checks = page["checks"].as_array().unwrap().clone();
    for c in &checks {
        if c["kind"] == "auto" {
            let (x, y, w) = (c["x"].as_f64().unwrap(), c["y"].as_f64().unwrap(), c["w"].as_f64().unwrap());
            println!("auto {x:.0},{y:.0} → {:?}", notes_near(page, x, y, w));
        }
    }
    let mut n = 0;
    for c in &checks {
        let kind = c["kind"].as_str().unwrap_or("");
        if kind != "unknown" && kind != "ink" {
            continue;
        }
        let (x, y, w, h) = (c["x"].as_f64().unwrap(), c["y"].as_f64().unwrap(), c["w"].as_f64().unwrap(), c["h"].as_f64().unwrap());
        let g: Vec<(String, f32)> = serde_json::from_str(&s.classify_region(0, x, y, w, h).map_err(|_| "k").unwrap()).unwrap();
        let top = g.first().cloned().unwrap_or_default();
        println!("{kind} {x:.0},{y:.0} {w:.0}x{h:.0} → {:?}", &g[..g.len().min(3)]);
        if (top.0 == "flat" || top.0 == "sharp" || top.0 == "natural") && top.1 > 0.5 && n < 3 {
            n += 1;
            let before = notes_near(page, x, y, w);
            let out: Value = serde_json::from_str(&s.recheck(0, x, y, w, h, &top.0).map_err(|_| "r").unwrap()).unwrap();
            let p2 = &out["report"]["pages"][0];
            println!("   vorher {before:?}\n   nachher {:?}\n   Prüfstelle noch da: {}", notes_near(p2, x, y, w), p2["checks"].as_array().unwrap().iter().any(|c| (c["x"].as_f64().unwrap() - x).abs() < 3.0 && (c["y"].as_f64().unwrap() - y).abs() < 3.0));
            let syms: Vec<String> = p2["symbols"].as_array().unwrap().iter().filter(|s| { let (sx, sy, sw, sh) = (s["x"].as_f64().unwrap(), s["y"].as_f64().unwrap(), s["w"].as_f64().unwrap(), s["h"].as_f64().unwrap()); sx < x + w + 5.0 && sx + sw > x - 5.0 && sy < y + h && sy + sh > y }).map(|s| format!("{}", s["shape"])).collect();
            println!("   Symbole dort: {syms:?}");
        }
    }
}

#[allow(dead_code)]
fn manual(s: &mut omr_web::Session) {
    let res: Value = serde_json::from_str(&s.result().map_err(|_| "x").unwrap()).unwrap();
    let page = &res["report"]["pages"][0];
    let n = page["notes"].as_array().unwrap().iter().find(|n| n["rest"] != true && n["accs"].as_array().is_some_and(|a| a.iter().all(|v| v.is_null())) && n["measure"].as_u64() == Some(4)).unwrap().clone();
    let b = n["bbox"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>();
    println!("Note angeklickt: {} {} bbox {:?}", n["names"], n["accs"], b);
    let out: Value = serde_json::from_str(&s.recheck(0, b[0], b[1], b[2], b[3], "flat").map_err(|_| "r").unwrap()).unwrap();
    let p2 = &out["report"]["pages"][0];
    let after = p2["notes"].as_array().unwrap().iter().find(|m| (m["x"].as_f64().unwrap() - n["x"].as_f64().unwrap()).abs() < 1.0 && m["staff"] == n["staff"]).unwrap();
    let drawn = p2["symbols"].as_array().unwrap().iter().filter(|s| s["shape"] == "FLAT" && (s["x"].as_f64().unwrap() - b[0]).abs() < 80.0 && (s["y"].as_f64().unwrap() - b[1]).abs() < 80.0).count();
    println!("  nachher {} {} – added {} – ♭ gezeichnet: {drawn}", after["names"], after["accs"], out["added"]);
    // leere Stelle am Zeilenanfang (vor dem Schlüssel gibt es keine Note links davon … rechts schon weit weg)
    let st = &page["staves"][0];
    let (x, y) = (st["right"].as_f64().unwrap() - 30.0, st["top"].as_f64().unwrap());
    let out: Value = serde_json::from_str(&s.recheck(0, x, y, 20.0, 40.0, "flat").map_err(|_| "r").unwrap()).unwrap();
    println!("  ♭ ohne Note: added {} (0 erwartet), Korrekturen gemerkt? Prüfstellen gleich: {}", out["added"], out["report"]["pages"][0]["checks"].as_array().unwrap().len());
}

fn notes_near(page: &Value, x: f64, y: f64, w: f64) -> Vec<String> {
    page["notes"].as_array().unwrap().iter().filter(|n| {
        let nx = n["x"].as_f64().unwrap();
        nx > x - 5.0 && nx < x + w + 80.0 && n["ys"].as_array().map(|ys| ys.iter().any(|v| (v.as_f64().unwrap() - y).abs() < 60.0)).unwrap_or(false)
    }).map(|n| format!("x{:.0} {} {}", n["x"].as_f64().unwrap(), n["names"], n["accs"])).collect()
}
