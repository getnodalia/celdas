//! Shapes keep what the model doesn't hold while nobody edits them, and what it does hold once
//! someone has.

use std::io::{Read, Write};
use std::sync::Arc;

use celdas_core::CellRef;
use celdas_model::{Anchor, Color, Shape, ShapeFormat, ShapeKind, Sheet, TextRun, Workbook};

use crate::package::Package;
use crate::{read_xlsx, write_xlsx};

const ROOT: &str = r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">"#;
const FROM_TO: &str = "<xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>5</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>";
const BOX: &str = r#"<xdr:sp macro="" textlink="$A$1"><xdr:nvSpPr><xdr:cNvPr id="7" name="Box"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="lt1"/></a:solidFill></xdr:spPr><xdr:txBody><a:bodyPr lIns="91440"/><a:lstStyle/><a:p><a:pPr algn="l"/><a:r><a:rPr sz="1100"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>one</a:t></a:r></a:p><a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="1100" b="1"><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:rPr><a:t>two</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#;

fn part_text(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Package::open(bytes).unwrap().read(name).unwrap().unwrap()).unwrap()
}

/// `bytes` with the part `name` holding `text`.
fn replace_part(bytes: &[u8], name: &str, text: &str) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let file = f.name().unwrap().into_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        out.start_file(file.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(if file == name { text.as_bytes() } else { &data }).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn shape(kind: ShapeKind, text: &str) -> Shape {
    Shape {
        id: 1,
        kind,
        anchor: Anchor { cell: CellRef::new(1, 1), width: 200.0, height: 100.0, ..Anchor::default() },
        fill: Color::Theme(4, 400),
        line: Color::Rgb(0),
        text: text.into(),
        format: ShapeFormat::default(),
        math: Default::default(),
        source: Default::default(),
        name: String::new(),
        macro_name: String::new(),
    }
}

fn book(s: Sheet) -> Workbook {
    Workbook { sheets: vec![Arc::new(s)], ..Workbook::default() }
}

/// A workbook whose drawing holds these anchors' contents.
fn opened(objects: &[&str]) -> Workbook {
    let mut s = Sheet::new("Data");
    s.shapes.push(shape(ShapeKind::Rectangle, "x"));
    let anchors: String = objects.iter().map(|o| format!("<xdr:twoCellAnchor>{FROM_TO}{o}<xdr:clientData/></xdr:twoCellAnchor>")).collect();
    let bytes = replace_part(&write_xlsx(&book(s)).unwrap(), "xl/drawings/drawing1.xml", &format!("{ROOT}{anchors}</xdr:wsDr>"));
    read_xlsx(&bytes).unwrap().0
}

fn drawing(wb: &Workbook) -> String {
    part_text(&write_xlsx(wb).unwrap(), "xl/drawings/drawing1.xml")
}

#[test]
fn an_unedited_shape_keeps_each_paragraph() {
    let x = drawing(&opened(&[BOX]));
    for kept in [
        r#"<a:pPr algn="l"/>"#,
        r#"<a:pPr algn="ctr"/>"#,
        r#"val="00FF00""#,
        r#"<a:schemeClr val="lt1"/>"#,
        r#"lIns="91440""#,
        r#"textlink="""#,
        r#"<xdr:cNvPr id="2" name="Box"/>"#,
    ] {
        assert!(x.contains(kept), "{kept} in {x}");
    }
    crate::xml::parse(x.as_bytes()).unwrap();
}

#[test]
fn a_moved_shape_keeps_its_xml_and_an_edited_one_its_runs() {
    let mut wb = opened(&[BOX]);
    let sh = Arc::make_mut(&mut wb.sheets[0]);
    sh.shapes[0].anchor.cell = CellRef::new(9, 3);
    let x = drawing(&wb);
    assert!(x.contains("<xdr:row>9</xdr:row>") && x.contains(r#"algn="ctr""#), "{x}");
    let sh = Arc::make_mut(&mut wb.sheets[0]);
    sh.shapes[0].fill = Color::Rgb(0x123456);
    let x = drawing(&wb);
    assert!(x.contains("123456") && !x.contains(r#"val="lt1""#), "{x}");
    assert!(x.contains(r#" b="1""#) && x.contains("FF0000") && x.contains("00FF00") && x.contains(r#"lIns="91440""#), "{x}");
}

#[test]
fn a_connector_follows_the_shapes_it_joins() {
    let link = |to: u32| {
        format!(
            r#"<xdr:cxnSp macro=""><xdr:nvCxnSpPr><xdr:cNvPr id="9" name="Link"/><xdr:cNvCxnSpPr><a:stCxn id="{to}" idx="2"/></xdr:cNvCxnSpPr></xdr:nvCxnSpPr><xdr:spPr><a:prstGeom prst="line"><a:avLst/></a:prstGeom></xdr:spPr></xdr:cxnSp>"#
        )
    };
    let x = drawing(&opened(&[BOX, &link(7)]));
    assert!(x.contains(r#"<a:stCxn id="2" idx="2"/>"#) && x.contains(r#"<xdr:cNvPr id="3" name="Link"/>"#), "{x}");
    // Tied to a shape that is not there: written as a plain line.
    let x = drawing(&opened(&[BOX, &link(40)]));
    assert!(!x.contains("stCxn") && x.contains(r#"name="Link""#), "{x}");
}

#[test]
fn a_shape_that_needs_another_part_is_written_from_the_model() {
    let linked = BOX.replace(
        r#"name="Box"/>"#,
        r#"name="Box"><a:hlinkClick xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:id="rId9"/></xdr:cNvPr>"#,
    );
    let x = drawing(&opened(&[&linked]));
    assert!(!x.contains("rId9") && x.contains("one") && x.contains("two"), "{x}");
}

#[test]
fn runs_split_at_line_breaks_and_theme_colours_stay() {
    let mut s = Sheet::new("Data");
    let mut b = shape(ShapeKind::TextBox, "añb\n\ncd<");
    b.format.runs = vec![
        TextRun { chars: 2, bold: true, ..Default::default() },
        TextRun { chars: 3, underline: true, ..Default::default() },
        TextRun { chars: 3, strike: true, color: Some(Color::Theme(5, -250)), ..Default::default() },
    ];
    s.shapes.push(b.clone());
    // Runs that no longer cover the text are left alone.
    b.text.push_str(" more");
    s.shapes.push(b);
    let (back, _) = read_xlsx(&write_xlsx(&book(s.clone())).unwrap()).unwrap();
    let read = &back.sheets[0].shapes;
    assert_eq!(read[0].text, s.shapes[0].text);
    assert_eq!(read[0].fill, Color::Theme(4, 400));
    let looks: Vec<_> = read[0].format.runs.iter().map(|r| (r.chars, r.bold, r.underline, r.strike, r.color)).collect();
    assert_eq!(looks, [(2, true, false, false, None), (3, false, true, false, None), (3, false, false, true, Some(Color::Theme(5, -250)))]);
    assert_eq!(read[1].text, s.shapes[1].text);
    assert!(read[1].format.runs.is_empty());
}
