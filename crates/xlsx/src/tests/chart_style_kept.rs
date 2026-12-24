//! Charts keep the styling the model doesn't hold (text properties, shape properties, theme
//! colours, style and colour parts), and an edit changes only what was edited.

use std::io::{Read, Write};
use std::sync::Arc;

use celdas_core::{CellRef, Value};
use celdas_model::{Anchor, Chart, ChartKind, LegendPos, Series, Sheet, Workbook};

use crate::package::Package;
use crate::{read_xlsx, write_xlsx};

fn part_text(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Package::open(bytes).unwrap().read(name).unwrap().unwrap()).unwrap()
}

/// `bytes` with the parts in `set` replaced, or added when the package has no such part.
fn with_parts(bytes: &[u8], set: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut seen = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let file = f.name().unwrap().into_owned();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        out.start_file(file.as_str(), zip::write::SimpleFileOptions::default()).unwrap();
        match set.iter().find(|(n, _)| *n == file) {
            Some((_, text)) => out.write_all(text.as_bytes()).unwrap(),
            None => out.write_all(&data).unwrap(),
        }
        seen.push(file);
    }
    for (name, text) in set.iter().filter(|(n, _)| !seen.iter().any(|s| s == n)) {
        out.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        out.write_all(text.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn series(name: &str, col: &str) -> Series {
    Series { name: Some(name.into()), values: format!("Data!${col}$2:${col}$4"), categories: Some("Data!$A$2:$A$4".into()), ..Series::default() }
}

fn book() -> Workbook {
    let mut s = Sheet::new("Data");
    for row in 1..4u32 {
        s.set_value(CellRef::new(row, 0), Value::Text(format!("r{row}").into()));
        s.set_value(CellRef::new(row, 1), Value::Number(f64::from(row)));
        s.set_value(CellRef::new(row, 2), Value::Number(f64::from(row) * 2.0));
    }
    s.charts.push(Chart {
        legend_hidden: Vec::new(),
        axes: Default::default(),
        id: 1,
        kind: ChartKind::ColumnClustered,
        anchor: Anchor { cell: CellRef::new(6, 1), width: 480.0, height: 300.0, ..Anchor::default() },
        title: Some("Sales".into()),
        series: vec![series("North", "B"), series("South", "C")],
        legend: LegendPos::Bottom,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: 2,
        hole_size: 75,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        name: String::new(),
        kept: Default::default(),
    });
    Workbook { sheets: vec![Arc::new(s)], ..Workbook::default() }
}

const TXPR: &str = r#"<c:txPr><a:bodyPr rot="-60000000"/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="900"><a:solidFill><a:schemeClr val="tx1"><a:lumMod val="65000"/></a:schemeClr></a:solidFill></a:defRPr></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr>"#;
const SERIES_FILL: &str = r#"<c:spPr><a:solidFill><a:schemeClr val="accent6"><a:lumMod val="75000"/></a:schemeClr></a:solidFill></c:spPr>"#;
const GRID: &str = r#"<c:majorGridlines><c:spPr><a:ln w="9525" cap="flat"><a:solidFill><a:schemeClr val="bg1"><a:lumMod val="85000"/></a:schemeClr></a:solidFill></a:ln></c:spPr></c:majorGridlines>"#;

/// The part Celdas writes, styled the way Excel styles its charts.
fn styled(plain: &str) -> String {
    let mut x = plain.to_string();
    // The first series takes a theme fill in place of the one Celdas wrote.
    let tx = x.find("</c:tx><c:invertIfNegative").map(|i| i + "</c:tx>".len());
    x.insert_str(tx.expect("a series with a name"), SERIES_FILL);
    x = x.replacen("<c:majorGridlines/>", GRID, 1);
    x = x.replacen("<a:r>", r#"<a:r><a:rPr sz="1400" b="1" spc="40"/>"#, 1);
    x = x.replacen("</c:chart></c:chartSpace>", &format!("</c:chart>{TXPR}</c:chartSpace>"), 1);
    x
}

fn opened() -> (Workbook, String) {
    let bytes = write_xlsx(&book()).unwrap();
    let styled = styled(&part_text(&bytes, "xl/charts/chart1.xml"));
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2011/relationships/chartStyle" Target="style1.xml"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2011/relationships/chartColorStyle" Target="colors1.xml"/></Relationships>"#;
    let file = with_parts(
        &bytes,
        &[
            ("xl/charts/chart1.xml", &styled),
            ("xl/charts/_rels/chart1.xml.rels", rels),
            ("xl/charts/style1.xml", "<styleMarker/>"),
            ("xl/charts/colors1.xml", "<colorsMarker/>"),
        ],
    );
    (read_xlsx(&file).unwrap().0, styled)
}

#[test]
fn an_unedited_chart_keeps_its_styling_and_parts() {
    let (wb, styled) = opened();
    let out = write_xlsx(&wb).unwrap();
    assert_eq!(part_text(&out, "xl/charts/chart1.xml"), styled);
    assert_eq!(part_text(&out, "xl/charts/style1.xml"), "<styleMarker/>");
    assert_eq!(part_text(&out, "xl/charts/colors1.xml"), "<colorsMarker/>");
    let rels = part_text(&out, "xl/charts/_rels/chart1.xml.rels");
    assert!(rels.contains("chartStyle") && rels.contains("chartColorStyle"), "{rels}");
    // The styled chart reads back and saves again unchanged.
    let again = write_xlsx(&read_xlsx(&out).unwrap().0).unwrap();
    assert_eq!(part_text(&again, "xl/charts/chart1.xml"), styled);
}

#[test]
fn a_new_title_keeps_the_text_styling() {
    let (mut wb, _) = opened();
    Arc::make_mut(&mut wb.sheets[0]).charts[0].title = Some("Revenue".into());
    let x = part_text(&write_xlsx(&wb).unwrap(), "xl/charts/chart1.xml");
    assert!(x.contains("Revenue") && !x.contains("Sales"), "{x}");
    for kept in [r#"spc="40""#, TXPR, SERIES_FILL, GRID] {
        assert!(x.contains(kept), "lost {kept}: {x}");
    }
}

#[test]
fn an_edit_replaces_only_the_styling_it_changes() {
    let (mut wb, _) = opened();
    let ch = &mut Arc::make_mut(&mut wb.sheets[0]).charts[0];
    ch.series[0].color = Some(celdas_model::Color::Rgb(0x00FF0000));
    ch.gridlines = false;
    let out = write_xlsx(&wb).unwrap();
    let x = part_text(&out, "xl/charts/chart1.xml");
    assert!(x.contains(r#"<a:srgbClr val="FF0000"/>"#) && !x.contains("accent6"), "{x}");
    assert!(!x.contains("majorGridlines"), "{x}");
    assert!(x.contains(TXPR), "{x}");
    let (back, _) = read_xlsx(&out).unwrap();
    assert!(!back.sheets[0].charts[0].gridlines);
    assert_eq!(back.sheets[0].charts[0].series.len(), 2);
}

#[test]
fn a_removed_series_takes_its_styling_with_it() {
    let (mut wb, _) = opened();
    Arc::make_mut(&mut wb.sheets[0]).charts[0].series.remove(0);
    let x = part_text(&write_xlsx(&wb).unwrap(), "xl/charts/chart1.xml");
    assert_eq!(x.matches("<c:ser>").count(), 1, "{x}");
    assert!(!x.contains("accent6") && x.contains("South"), "{x}");
    assert!(x.contains(TXPR) && x.contains(GRID), "{x}");
}

#[test]
fn changed_cells_refresh_the_cached_values() {
    let (mut wb, _) = opened();
    Arc::make_mut(&mut wb.sheets[0]).set_value(CellRef::new(1, 1), Value::Number(42.0));
    let x = part_text(&write_xlsx(&wb).unwrap(), "xl/charts/chart1.xml");
    assert!(x.contains("<c:v>42</c:v>"), "{x}");
    assert!(x.contains(TXPR) && x.contains(SERIES_FILL), "{x}");
}
