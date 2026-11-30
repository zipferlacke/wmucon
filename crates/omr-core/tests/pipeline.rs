//! Ende-zu-Ende-Test mit einer nachgebauten .omr-Datei (Struktur laut Audiveris-JAXB-Klassen).

use omr_core::homr::parse_staff_positions;
use omr_core::musicxml::parse_musicxml_any;
use omr_core::omr::parse_omr;
use omr_core::report::{build_report, HomrPage};
use std::io::Write;

const SHEET_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sheet last-persistent-id="40">
  <picture width="1000" height="1400"><tables/></picture>
  <scale>
    <line min="2" main="3" max="4"/>
    <interline min="19" main="20" max="21"/>
  </scale>
  <page>
    <system id="1">
      <stack id="1" left="120" right="500"/>
      <stack id="2" left="500" right="900" abnormal="true"/>
      <part id="1">
        <staff id="1" left="100" right="900">
          <lines>
            <line thickness="3.0"><point x="100.0" y="200.0"/><point x="900.0" y="201.0"/></line>
            <line thickness="3.0"><point x="100.0" y="220.0"/><point x="900.0" y="221.0"/></line>
            <line thickness="3.0"><point x="100.0" y="240.0"/><point x="900.0" y="241.0"/></line>
            <line thickness="3.0"><point x="100.0" y="260.0"/><point x="900.0" y="261.0"/></line>
            <line thickness="3.0"><point x="100.0" y="280.0"/><point x="900.0" y="281.0"/></line>
          </lines>
          <barlines>5</barlines>
        </staff>
      </part>
      <sig>
        <inters>
          <clef id="3" shape="G_CLEF" grade="0.9" staff="1"><bounds x="105" y="180" w="30" h="110"/></clef>
          <head id="4" shape="NOTEHEAD_BLACK" grade="0.82" ctx-grade="0.91" staff="1"><bounds x="200" y="250" w="22" h="20"/><info>x</info></head>
          <stem id="6" shape="STEM" grade="0.7" staff="1"><bounds x="220" y="190" w="3" h="70"/></stem>
          <rest id="7" shape="QUARTER_REST" grade="0.5" staff="1" abnormal="true"><bounds x="600" y="220" w="15" h="40"/></rest>
          <head-chord id="8"/>
          <sentence id="9" role="Title" grade="0.8"><bounds x="300" y="40" w="400" h="50"/></sentence>
          <word id="10" value="Kleines" grade="0.8"><bounds x="310" y="45" w="150" h="40"/></word>
          <word id="11" value="Menuett" grade="0.8"><bounds x="480" y="45" w="150" h="40"/></word>
        </inters>
        <relations><relation source="4" target="6"><head-stem/></relation></relations>
      </sig>
    </system>
  </page>
</sheet>"#;

const AUD_XML: &str = r#"<score-partwise><part id="P1">
<measure number="1"><attributes><divisions>1</divisions></attributes>
<note><pitch><step>G</step><octave>4</octave></pitch><duration>4</duration></note></measure>
<measure number="2"><note><rest/><duration>4</duration></note></measure>
</part></score-partwise>"#;

const HOMR_XML: &str = r#"<score-partwise><part id="P1">
<measure number="1"><attributes><divisions>4</divisions></attributes>
<note><pitch><step>G</step><octave>4</octave></pitch><duration>16</duration></note></measure>
<measure number="2"><note><pitch><step>A</step><octave>4</octave></pitch><duration>16</duration></note></measure>
</part></score-partwise>"#;

fn make_omr() -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opt = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        z.start_file("book.xml", opt).unwrap();
        z.write_all(b"<book><sheet number=\"1\"/></book>").unwrap();
        z.start_file("sheet#1/sheet#1.xml", opt).unwrap();
        z.write_all(SHEET_XML.as_bytes()).unwrap();
        z.start_file("sheet#1/BINARY.png", opt).unwrap();
        // minimaler PNG-Header mit 1000x1400
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend_from_slice(&1000u32.to_be_bytes());
        png.extend_from_slice(&1400u32.to_be_bytes());
        z.write_all(&png).unwrap();
        z.finish().unwrap();
    }
    buf.into_inner()
}

#[test]
fn full_pipeline() {
    let book = parse_omr(&make_omr()).unwrap();
    assert_eq!(book.sheets.len(), 1);
    let s = &book.sheets[0];
    assert_eq!((s.width, s.height), (1000, 1400));
    assert_eq!(s.interline, Some(20));
    assert_eq!(s.image_kind.as_deref(), Some("binary"));
    assert_eq!(s.staves.len(), 1);
    assert_eq!(s.staves[0].lines.len(), 5);
    assert_eq!(s.staves[0].top, 200.0);
    assert_eq!(s.staves[0].bottom, 281.0);
    assert_eq!(s.systems[0].stacks.len(), 2);
    assert!(s.systems[0].stacks[1].abnormal);
    // head-chord hat keine Bounds, zählt aber als Symbol
    assert_eq!(s.symbols.len(), 8);
    let title = s.symbols.iter().find(|x| x.kind == "sentence").unwrap();
    assert_eq!(title.text.as_deref(), Some("Kleines Menuett"));
    assert_eq!(title.role.as_deref(), Some("Title"));
    assert_eq!(title.category, "text");
    let head = s.symbols.iter().find(|x| x.kind == "head").unwrap();
    assert_eq!(head.category, "notes");
    assert_eq!(head.ctx_grade, Some(0.91));
    assert_eq!((head.x, head.y, head.w, head.h), (200.0, 250.0, 22.0, 20.0));
    assert!(s.symbols.iter().find(|x| x.kind == "rest").unwrap().abnormal);

    let aud = parse_musicxml_any(AUD_XML.as_bytes()).unwrap();
    let homr_score = parse_musicxml_any(HOMR_XML.as_bytes()).unwrap();
    // zweite Zeile: Notensystem, das Audiveris nicht hat
    let boxes = parse_staff_positions("0 0.5 0.172 0.8 0.06\n0 0.5 0.6 0.8 0.06\n", 1000.0, 1400.0);

    let report = build_report(
        book,
        Some(&aud),
        vec![Some(HomrPage { score: Some(homr_score), staves: boxes })],
    );
    let p = &report.pages[0];
    assert_eq!(p.measures.len(), 2);
    assert_eq!(p.measures[0].number.as_deref(), Some("1"));
    assert_eq!(p.measures[0].status, "agree");
    assert_eq!(p.measures[1].status, "differ"); // Pause vs. A4
    assert!(p.homr_staves[0].found_by_audiveris);
    assert!(!p.homr_staves[1].found_by_audiveris);
    assert_eq!(report.summary.missing_staves, 1);
    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains("\"homrStaves\""));
}
