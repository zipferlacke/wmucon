//! Parser für Audiveris-Projektdateien (`.omr`).
//!
//! Aufbau laut Audiveris (`schemas/README.md` + JAXB-Annotationen im Quellcode):
//!
//! ```text
//! book.xml
//! sheet#1/
//!   BINARY.png          Schwarz-Weiß-Bild der Seite
//!   GRAY.png            Graustufenbild (nur mit keepGrayImages=true)
//!   sheet#1.xml         <sheet>
//!                         <picture width=".." height=".."/>
//!                         <scale><interline min main max/>…</scale>
//!                         <page>
//!                           <system id="1">
//!                             <stack id="1" left=".." right=".."/>…
//!                             <part id="1">
//!                               <staff id="1" left=".." right="..">
//!                                 <lines><line thickness=".."><point x y/>…</line>…</lines>
//!                               </staff>
//!                             </part>
//!                             <sig><inters>
//!                               <head id="12" shape="NOTEHEAD_BLACK" grade="0.81" staff="1">
//!                                 <bounds x y w h/>
//!                               </head>…
//!                             </inters></sig>
//! ```
//!
//! Der Parser ist bewusst tolerant: unbekannte Elemente werden ignoriert, damit
//! neue Audiveris-Versionen nicht sofort alles kaputt machen.

use crate::category::category_of;
use crate::xml::{attrs, get_bool, get_f64, get_i64, local_name};
use crate::{Error, Result};
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::Serialize;
use std::io::{Cursor, Read};

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OmrBook {
    pub sheets: Vec<OmrSheet>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OmrSheet {
    /// Seitennummer aus dem Ordnernamen `sheet#N` (1-basiert).
    pub number: u32,
    /// Koordinatensystem aller Boxen (aus `<picture>`).
    pub width: u32,
    pub height: u32,
    /// Linienabstand in Pixel (häufigster Wert), falls ermittelt.
    pub interline: Option<i64>,
    pub staves: Vec<Staff>,
    pub systems: Vec<System>,
    pub symbols: Vec<Symbol>,
    /// Welches Bild im Archiv lag: `"gray"`, `"binary"` oder `None`.
    pub image_kind: Option<String>,
    #[serde(skip)]
    pub image_png: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Staff {
    pub id: i64,
    pub system_id: i64,
    pub left: f64,
    pub right: f64,
    /// Oberkante/Unterkante aus den Linienpunkten.
    pub top: f64,
    pub bottom: f64,
    /// Jede Notenlinie als Polylinie `[x, y]`.
    pub lines: Vec<Vec<[f64; 2]>>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct System {
    pub id: i64,
    pub staff_ids: Vec<i64>,
    pub stacks: Vec<Stack>,
    pub top: f64,
    pub bottom: f64,
}

/// Ein „Measure Stack“ = ein Takt über alle Systeme-Notenzeilen hinweg.
#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stack {
    pub id: Option<i64>,
    pub left: f64,
    pub right: f64,
    /// Von Audiveris als rhythmisch fehlerhaft markiert.
    pub abnormal: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Symbol {
    pub id: i64,
    /// XML-Elementname, z. B. `head`, `rest`, `clef`.
    pub kind: String,
    /// Audiveris-Shape, z. B. `NOTEHEAD_BLACK`.
    pub shape: String,
    pub category: &'static str,
    /// Eigene Konfidenz (0..1).
    pub grade: Option<f64>,
    /// Konfidenz im Kontext (0..1) – meist aussagekräftiger.
    pub ctx_grade: Option<f64>,
    pub staff: Option<i64>,
    pub system_id: i64,
    pub abnormal: bool,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Erkannter Text (Wörter, Liedtext-Silben, Sätze, Akkordsymbole)
    pub text: Option<String>,
    /// Rolle eines Satzes laut Audiveris (z. B. `Title`, `Lyrics`, `Direction`)
    pub role: Option<String>,
}

/// Liest eine komplette `.omr`-Datei.
pub fn parse_omr(bytes: &[u8]) -> Result<OmrBook> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|n| n.into_owned()))
        .collect();

    // sheet#N/sheet#N.xml sammeln
    let mut sheet_numbers: Vec<u32> = names
        .iter()
        .filter_map(|n| {
            let (dir, file) = n.split_once('/')?;
            let num = dir.strip_prefix("sheet#")?.parse::<u32>().ok()?;
            (file == format!("{dir}.xml")).then_some(num)
        })
        .collect();
    sheet_numbers.sort_unstable();
    sheet_numbers.dedup();

    if sheet_numbers.is_empty() {
        return Err(Error::Format(
            "Die .omr-Datei enthält keine erkannten Seiten (sheet#N.xml fehlt).".into(),
        ));
    }

    let mut book = OmrBook::default();
    for num in sheet_numbers {
        let xml = read_entry(&mut zip, &format!("sheet#{num}/sheet#{num}.xml"))?;
        let mut sheet = parse_sheet_xml(&xml)?;
        sheet.number = num;

        for (file, kind) in [("GRAY.png", "gray"), ("BINARY.png", "binary")] {
            let path = format!("sheet#{num}/{file}");
            if names.iter().any(|n| n == &path) {
                sheet.image_png = Some(read_entry(&mut zip, &path)?);
                sheet.image_kind = Some(kind.to_string());
                break;
            }
        }
        // Falls <picture> fehlt: Größe aus dem PNG nehmen
        if (sheet.width == 0 || sheet.height == 0) && sheet.image_png.is_some() {
            if let Some((w, h)) = png_size(sheet.image_png.as_deref().unwrap()) {
                sheet.width = w;
                sheet.height = h;
            }
        }
        book.sheets.push(sheet);
    }
    Ok(book)
}

fn read_entry(zip: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Vec<u8>> {
    let mut f = zip.by_name(name)?;
    let mut buf = Vec::with_capacity(f.size() as usize);
    f.read_to_end(&mut buf)?;
    Ok(buf)
}

/// Breite/Höhe aus dem PNG-IHDR-Chunk.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(png[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(png[20..24].try_into().ok()?);
    Some((w, h))
}

/// Liest den Inhalt einer `sheet#N.xml`.
pub fn parse_sheet_xml(xml: &[u8]) -> Result<OmrSheet> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);

    let mut sheet = OmrSheet::default();
    let mut path: Vec<String> = Vec::new();
    let mut buf = Vec::new();

    let mut cur_system: Option<usize> = None;
    let mut cur_staff: Option<usize> = None;
    let mut cur_line: Option<usize> = None;
    // Index des aktuell offenen Inter-Symbols + Tiefe, auf der es liegt
    let mut cur_inter: Option<(usize, usize)> = None;

    loop {
        let ev = reader
            .read_event_into(&mut buf)
            .map_err(|e| Error::Xml(format!("Position {}: {e}", reader.buffer_position())))?;
        let (e, is_empty) = match &ev {
            Event::Start(e) => (e.clone(), false),
            Event::Empty(e) => (e.clone(), true),
            Event::End(_) => {
                let depth = path.len();
                if let Some((_, d)) = cur_inter {
                    if d == depth {
                        cur_inter = None;
                    }
                }
                if let Some(name) = path.pop() {
                    match name.as_str() {
                        "system" if path.last().map(|p| p == "page").unwrap_or(false) => {
                            cur_system = None
                        }
                        "staff" | "one-line-staff" | "tablature" => cur_staff = None,
                        "line" => cur_line = None,
                        _ => {}
                    }
                }
                buf.clear();
                continue;
            }
            Event::Eof => break,
            _ => {
                buf.clear();
                continue;
            }
        };

        let name = local_name(&e);
        let a = attrs(&e);
        let parent = path.last().map(|s| s.as_str()).unwrap_or("");
        let depth = path.len() + 1; // Tiefe dieses Elements

        // 1) Kind eines Inter-Symbols (nur die direkte <bounds> interessiert)
        if let Some((idx, d)) = cur_inter {
            if depth == d + 1 && name == "bounds" {
                let s = &mut sheet.symbols[idx];
                s.x = get_f64(&a, "x").unwrap_or(0.0);
                s.y = get_f64(&a, "y").unwrap_or(0.0);
                s.w = get_f64(&a, "w").unwrap_or(0.0);
                s.h = get_f64(&a, "h").unwrap_or(0.0);
            }
        }
        // 2) Neues Inter-Symbol: direktes Kind von <sig><inters>
        else if parent == "inters"
            && path.len() >= 2
            && path[path.len() - 2] == "sig"
        {
            let system_id = cur_system.map(|i| sheet.systems[i].id).unwrap_or(0);
            sheet.symbols.push(Symbol {
                id: get_i64(&a, "id").unwrap_or(0),
                category: category_of(&name),
                shape: a.get("shape").cloned().unwrap_or_default(),
                kind: name.clone(),
                grade: get_f64(&a, "grade"),
                ctx_grade: get_f64(&a, "ctx-grade"),
                staff: get_i64(&a, "staff"),
                system_id,
                abnormal: get_bool(&a, "abnormal"),
                text: a.get("value").filter(|v| !v.trim().is_empty()).cloned(),
                role: a.get("role").cloned(),
                ..Default::default()
            });
            if !is_empty {
                cur_inter = Some((sheet.symbols.len() - 1, depth));
            }
        } else {
            match name.as_str() {
                "picture" if parent == "sheet" => {
                    sheet.width = get_i64(&a, "width").unwrap_or(0).max(0) as u32;
                    sheet.height = get_i64(&a, "height").unwrap_or(0).max(0) as u32;
                }
                "interline" if parent == "scale" => {
                    sheet.interline = get_i64(&a, "main");
                }
                "system" if parent == "page" => {
                    sheet.systems.push(System {
                        id: get_i64(&a, "id").unwrap_or(sheet.systems.len() as i64 + 1),
                        ..Default::default()
                    });
                    cur_system = Some(sheet.systems.len() - 1);
                }
                "stack" if parent == "system" => {
                    if let Some(si) = cur_system {
                        sheet.systems[si].stacks.push(Stack {
                            id: get_i64(&a, "id"),
                            left: get_f64(&a, "left").unwrap_or(0.0),
                            right: get_f64(&a, "right").unwrap_or(0.0),
                            abnormal: get_bool(&a, "abnormal"),
                        });
                    }
                }
                "staff" | "one-line-staff" | "tablature" if parent == "part" => {
                    let system_id = cur_system.map(|i| sheet.systems[i].id).unwrap_or(0);
                    let id = get_i64(&a, "id").unwrap_or(0);
                    sheet.staves.push(Staff {
                        id,
                        system_id,
                        left: get_f64(&a, "left").unwrap_or(0.0),
                        right: get_f64(&a, "right").unwrap_or(0.0),
                        top: f64::MAX,
                        bottom: f64::MIN,
                        lines: Vec::new(),
                    });
                    if let Some(si) = cur_system {
                        sheet.systems[si].staff_ids.push(id);
                    }
                    if !is_empty {
                        cur_staff = Some(sheet.staves.len() - 1);
                    }
                }
                "line" if parent == "lines" => {
                    if let Some(st) = cur_staff {
                        sheet.staves[st].lines.push(Vec::new());
                        if !is_empty {
                            cur_line = Some(sheet.staves[st].lines.len() - 1);
                        }
                    }
                }
                "point" if parent == "line" => {
                    if let (Some(st), Some(li)) = (cur_staff, cur_line) {
                        if let (Some(x), Some(y)) = (get_f64(&a, "x"), get_f64(&a, "y")) {
                            let staff = &mut sheet.staves[st];
                            staff.lines[li].push([x, y]);
                            staff.top = staff.top.min(y);
                            staff.bottom = staff.bottom.max(y);
                        }
                    }
                }
                _ => {}
            }
        }

        if !is_empty {
            path.push(name);
        }
        buf.clear();
    }

    finish_geometry(&mut sheet);
    assemble_sentences(&mut sheet);
    Ok(sheet)
}

/// Sätze (`sentence`, `lyric-line`) tragen keinen eigenen Text, sondern bestehen aus
/// Wörtern. Den Satztext setzen wir aus den Wörtern innerhalb seiner Box zusammen.
fn assemble_sentences(sheet: &mut OmrSheet) {
    let words: Vec<(f64, f64, f64, f64, String)> = sheet
        .symbols
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "word" | "lyric-item" | "music-word"))
        .filter_map(|s| s.text.clone().map(|t| (s.x, s.y, s.w, s.h, t)))
        .collect();
    for s in sheet.symbols.iter_mut() {
        if !matches!(s.kind.as_str(), "sentence" | "lyric-line") || s.text.is_some() || s.w <= 0.0 {
            continue;
        }
        let mut inside: Vec<&(f64, f64, f64, f64, String)> = words
            .iter()
            .filter(|(x, y, w, h, _)| {
                let cx = x + w / 2.0;
                let cy = y + h / 2.0;
                cx >= s.x && cx <= s.x + s.w && cy >= s.y && cy <= s.y + s.h
            })
            .collect();
        inside.sort_by(|a, b| a.0.total_cmp(&b.0));
        if !inside.is_empty() {
            s.text = Some(inside.iter().map(|w| w.4.as_str()).collect::<Vec<_>>().join(" "));
        }
    }
}

/// Ergänzt abgeleitete Geometrie (Staff-Ober-/Unterkante, System-Höhe).
fn finish_geometry(sheet: &mut OmrSheet) {
    for st in &mut sheet.staves {
        if st.top == f64::MAX {
            st.top = 0.0;
            st.bottom = 0.0;
        }
        // Staff-left/right fehlen? → aus den Linien ableiten
        if st.left == 0.0 && st.right == 0.0 {
            let xs = st.lines.iter().flatten().map(|p| p[0]);
            st.left = xs.clone().fold(f64::MAX, f64::min);
            st.right = xs.fold(f64::MIN, f64::max);
            if st.left == f64::MAX {
                st.left = 0.0;
                st.right = 0.0;
            }
        }
    }
    for sys in &mut sheet.systems {
        let staves: Vec<&Staff> = sheet
            .staves
            .iter()
            .filter(|s| s.system_id == sys.id && s.bottom > s.top)
            .collect();
        sys.top = staves.iter().map(|s| s.top).fold(f64::MAX, f64::min);
        sys.bottom = staves.iter().map(|s| s.bottom).fold(f64::MIN, f64::max);
        if sys.top == f64::MAX {
            sys.top = 0.0;
            sys.bottom = 0.0;
        }
    }
}

impl OmrSheet {
    /// Alle Takte der Seite in Lesereihenfolge (System für System, links nach rechts).
    pub fn stacks_in_order(&self) -> Vec<(&System, &Stack)> {
        let mut out = Vec::new();
        for sys in &self.systems {
            let mut stacks: Vec<&Stack> = sys.stacks.iter().collect();
            stacks.sort_by(|a, b| a.left.total_cmp(&b.left));
            for st in stacks {
                out.push((sys, st));
            }
        }
        out
    }
}
