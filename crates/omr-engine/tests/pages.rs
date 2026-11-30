//! Erkennung der Notenlinien auf drei Testseiten (gleicher Inhalt, 7 Notenzeilen):
//! * page.pdf     – Vektor-PDF (über hayro gerendert)
//! * scan150.png  – Scan mit nur 150 DPI → muss automatisch vergrößert werden
//! * photo.jpg    – „Handyfoto“: 2,3° schief, Schattenverlauf, Rauschen, unscharf

use omr_engine::input::load;
use omr_engine::page::{analyze_page, recheck_region, Hint, Region};
use std::path::PathBuf;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn check(name: &str) -> omr_engine::PageAnalysis {
    let pages = load(&fixture(name)).expect("laden");
    assert_eq!(pages.len(), 1);
    let a = analyze_page(&pages[0]).expect("analyse");
    let s = a.scale.expect("Maßstab");
    eprintln!(
        "{name}: {}x{} interline {:.1} line {:.1} skew {:.2}° staves {} notes {:?}",
        a.image.width(), a.image.height(), s.interline, s.line, a.skew, a.staves.len(), a.notes
    );
    for st in &a.staves {
        eprintln!("   staff {} y {:.0}..{:.0} x {:.0}..{:.0}", st.id, st.top, st.bottom, st.left, st.right);
    }
    assert_eq!(a.staves.len(), 7, "{name}: 7 Notenzeilen erwartet");
    // Jede Notenzeile ~ 4 Linienabstände hoch und fast seitenbreit
    for st in &a.staves {
        let h = st.bottom - st.top;
        assert!((h - 4.0 * s.interline as f64).abs() < s.interline as f64 * 0.8, "{name}: Höhe {h}");
        assert!(st.right - st.left > a.image.width() as f64 * 0.6, "{name}: Breite");
    }
    a
}

#[test]
fn pdf_page() {
    let a = check("page.pdf");
    // 6 pt Linienabstand bei 300 DPI = 25 px
    assert!((a.scale.unwrap().interline - 25.0).abs() < 1.5);
}

#[test]
fn low_res_scan_is_upscaled() {
    let a = check("scan150.png");
    assert!(a.notes.iter().any(|n| n.contains("vergrößert")), "{:?}", a.notes);
    assert!(a.scale.unwrap().interline >= 18.0);
}

#[test]
fn skewed_photo() {
    let a = check("photo.jpg");
    assert!((a.skew.abs() - 2.3).abs() < 0.4, "Schräglage {}", a.skew);
}

/// „Hier ist ein Notensystem“: Notenzeile entfernen und im Bereich gezielt wiederfinden.
#[test]
fn recheck_finds_staff_in_region() {
    let pages = load(&fixture("page.pdf")).unwrap();
    let a = analyze_page(&pages[0]).unwrap();
    let target = a.staves[3].clone();
    let region = Region {
        x: target.left - 20.0,
        y: target.top - 30.0,
        w: target.right - target.left + 40.0,
        h: target.bottom - target.top + 60.0,
    };
    let r = recheck_region(&a.image, region, Hint::Staff, a.scale);
    assert_eq!(r.staves.len(), 1, "genau eine Notenzeile im Bereich");
    let s = &r.staves[0];
    assert!((s.top - target.top).abs() < 3.0 && (s.bottom - target.bottom).abs() < 3.0);
    assert!(recheck_region(&a.image, region, Hint::Nothing, a.scale).staves.is_empty());
}

/// Blasse, dünne Notenzeile (schlechter Kopierer): normal oft übersehen, mit Hinweis gefunden.
#[test]
fn recheck_finds_faint_staff() {
    let mut img = image::GrayImage::from_pixel(900, 300, image::Luma([255]));
    // Linien: hellgrau, teils unterbrochen
    for l in 0..5 {
        let y = 100 + l * 20;
        for x in 50..850 {
            if (x / 37) % 5 != 0 || l == 2 {
                img.put_pixel(x, y, image::Luma([175]));
            }
        }
    }
    let region = Region { x: 40.0, y: 80.0, w: 820.0, h: 120.0 };
    let scale = Some(omr_engine::scale::Scale { line: 1.0, interline: 20.0 });
    let r = recheck_region(&img, region, Hint::Staff, scale);
    assert_eq!(r.staves.len(), 1);
    assert!((r.staves[0].top - 100.0).abs() < 2.0);
}
