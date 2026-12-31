//! Original ODS packages assembled in Rust, not files from another spreadsheet application.

use celdas_core::{CellRef, RangeRef, Value};

use super::make_zip;
use crate::{Format, IoError, read_ods, read_ods_with_formulas, read_xlsx, sniff, write_xlsx};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &[u8] = br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;

fn content(tables: &str) -> String {
    format!(
        r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2"><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>"#
    )
}
fn ods(tables: &str) -> Vec<u8> {
    make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", content(tables).as_bytes())])
}
fn row(cells: &str) -> Vec<u8> {
    ods(&format!(r#"<table:table table:name="Data"><table:table-row>{cells}</table:table-row></table:table>"#))
}
fn text(s: &str) -> Value {
    Value::Text(s.into())
}

/// A start tag with thousands of `xmlns:` declarations is refused instead of allocated
/// (RUSTSEC-2026-0195: the resolver kept a binding per declaration, with no cap).
#[test]
fn ods_namespace_declaration_bomb_is_rejected() {
    let bomb = |n: usize| -> String { (0..n).map(|i| format!(" xmlns:p{i}=\"urn:p{i}\"")).collect() };
    let doc = |decls: &str| {
        format!(
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"{decls}><office:body><office:spreadsheet><table:table table:name="Data"><table:table-row><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell></table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#
        )
    };
    let build = |decls: &str| make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", MANIFEST), ("content.xml", doc(decls).as_bytes())]);
    let ok = read_ods(&build(&bomb(8)));
    assert!(ok.is_ok(), "a handful of namespaces still reads: {:?}", ok.err());
    assert!(read_ods(&build(&bomb(10_000))).is_err(), "a tag with thousands of declarations is refused");
}

#[test]
fn ods_typed_values_and_formula_caches_are_constants_and_survive_xlsx() {
    let bytes = row(r#"
        <table:table-cell office:value-type="float" office:value="42.5"/>
        <table:table-cell office:value-type="boolean" office:boolean-value="true"/>
        <table:table-cell office:value-type="percentage" office:value="0.25"/>
        <table:table-cell office:value-type="currency" office:currency="USD" office:value="19.99"/>
        <table:table-cell office:value-type="string" office:string-value="literal =1+1"/>
        <table:table-cell table:formula="of:=A1*2" office:value-type="float" office:value="85"><text:p>85</text:p></table:table-cell>
        <table:table-cell table:formula="of:=1/0" office:value-type="string"><text:p>#DIV/0!</text:p></table:table-cell>
        <table:table-cell table:formula="of:=UNKNOWN()"/>
        <table:table-cell office:value-type="float" office:value="NaN"><text:p>unavailable</text:p></table:table-cell>
        <table:table-cell office:value-type="boolean" office:boolean-value="0"/>
    "#);
    let (wb, report) = read_ods(&bytes).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("data-only") && w.contains("will not recalculate")));
    assert!(report.warnings.iter().any(|w| w.contains("unsupported or missing")));
    let expected = [
        Value::Number(42.5),
        Value::Bool(true),
        Value::Number(0.25),
        Value::Number(19.99),
        text("literal =1+1"),
        Value::Number(85.0),
        text("#DIV/0!"),
        text("[Unavailable ODS formula result]"),
        text("unavailable"),
        Value::Bool(false),
    ];
    for (c, value) in expected.iter().enumerate() {
        assert_eq!(&wb.sheets[0].value(CellRef::new(0, c as u32)), value);
        assert!(wb.sheets[0].cell(CellRef::new(0, c as u32)).unwrap().formula.is_none());
    }
    let (reopened, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    for (c, value) in expected.iter().enumerate() {
        assert_eq!(&reopened.sheets[0].value(CellRef::new(0, c as u32)), value);
    }
}

#[test]
fn ods_ordered_text_preserves_paragraphs_runs_entities_spaces_tabs_and_breaks() {
    let bytes = row(
        r#"<table:table-cell office:value-type="string"><text:p>one <text:span>two &amp; three</text:span> four<text:s text:c="3"/><text:a>five</text:a><text:tab/>six<text:line-break/>seven&#33;<![CDATA[<eight>]]></text:p><text:p>nine</text:p><office:annotation><text:p>not cell text</text:p></office:annotation></table:table-cell>"#,
    );
    let (wb, _) = read_ods(&bytes).unwrap();
    assert_eq!(wb.sheets[0].value(CellRef::new(0, 0)), text("one two & three four   five\tsix\nseven!<eight>\nnine"));
    let bytes = row(r#"<table:table-cell office:value-type="string"><text:p>  one
        <text:span> two  </text:span>  three <text:s text:c="0"/>four<text:s text:c="2"/>  </text:p><text:p><text:s/>  five  </text:p></table:table-cell>"#);
    assert_eq!(read_ods(&bytes).unwrap().0.sheets[0].value(CellRef::new(0, 0)), text("one two three four  \n  five"));
}

#[test]
fn ods_repeats_merges_sheet_names_and_empty_tail_remain_sparse() {
    let bytes = ods(r#"
      <table:table table:name="First &amp; Second">
        <table:table-header-rows><table:table-row><table:table-cell table:number-columns-spanned="2" table:number-rows-spanned="2" office:value-type="string"><text:p>merged</text:p></table:table-cell><table:covered-table-cell office:value-type="float" office:value="99"/></table:table-row></table:table-header-rows>
        <table:table-row><table:covered-table-cell table:number-columns-repeated="2"/></table:table-row>
        <table:table-row-group><table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="3" office:value-type="float" office:value="7"/></table:table-row></table:table-row-group>
        <table:table-row table:number-rows-repeated="1048572"><table:table-cell table:number-columns-repeated="16384"/></table:table-row>
      </table:table>
      <table:table table:name="Another"><table:table-row><table:table-cell office:value-type="string" office:string-value="second sheet"/></table:table-row></table:table>
    "#);
    let (wb, _) = read_ods(&bytes).unwrap();
    assert_eq!(wb.sheets.len(), 2);
    assert_eq!(wb.sheets[0].name, "First & Second");
    assert_eq!(wb.sheets[0].cells.len(), 8);
    assert_eq!(wb.sheets[0].value(CellRef::new(0, 1)), Value::Number(99.0));
    assert_eq!(wb.sheets[0].merges, vec![RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 1))]);
    assert_eq!(wb.sheets[0].value(CellRef::new(3, 2)), Value::Number(7.0));
    assert_eq!(wb.sheets[1].value(CellRef::new(0, 0)), text("second sheet"));
}

#[test]
fn ods_dates_and_durations_use_formats_and_unsupported_values_stay_text() {
    let bytes = row(r#"
        <table:table-cell office:value-type="date" office:date-value="1900-02-28"/>
        <table:table-cell office:value-type="date" office:date-value="2026-10-07T18:30:00.125"/>
        <table:table-cell office:value-type="time" office:time-value="P1DT2H3M4.5S"/>
        <table:table-cell office:value-type="time" office:time-value="-PT2H"/>
        <table:table-cell office:value-type="date" office:date-value="1900-02-29"/>
        <table:table-cell office:value-type="date" office:date-value="2026-10-07T18:00:00Z"/>
        <table:table-cell office:value-type="time" office:time-value="P1M"/>
        <table:table-cell office:value-type="time" office:time-value="PT2M1H"/>
    "#);
    let (wb, report) = read_ods(&bytes).unwrap();
    let s = &wb.sheets[0];
    assert_eq!(s.value(CellRef::new(0, 0)), Value::Number(59.0));
    assert_eq!(s.value(CellRef::new(0, 1)), Value::Number(46302.0 + 66600.125 / 86400.0));
    assert_eq!(s.value(CellRef::new(0, 2)), Value::Number(1.0 + 7384.5 / 86400.0));
    assert_eq!(s.value(CellRef::new(0, 3)), Value::Number(-2.0 / 24.0));
    for (c, value) in [(4, "1900-02-29"), (5, "2026-10-07T18:00:00Z"), (6, "P1M"), (7, "PT2M1H")] {
        assert_eq!(s.value(CellRef::new(0, c)), text(value));
    }
    assert_eq!(wb.styles.get(s.cell(CellRef::new(0, 0)).unwrap().style).num_fmt.0.as_ref(), "yyyy-mm-dd");
    assert_eq!(wb.styles.get(s.cell(CellRef::new(0, 2)).unwrap().style).num_fmt.0.as_ref(), "[h]:mm:ss.000");
    assert_eq!(report.warnings.len(), 2);
}

#[test]
fn ods_namespaces_are_resolved_not_inferred_from_prefix_or_local_name() {
    let xml = content(r#"<table:table table:name="Actual"><table:table-row><table:table-cell office:value-type="float" office:value="9"/></table:table-row></table:table>"#)
        .replace("<office:", "<o:").replace("</office:", "</o:").replace(" office:", " o:").replace("xmlns:office=", "xmlns:o=")
        .replace("<table:", "<t:").replace("</table:", "</t:").replace(" table:", " t:").replace("xmlns:table=", "xmlns:t=");
    let bytes = make_zip(&[("mimetype", MIME), ("content.xml", xml.as_bytes())]);
    assert_eq!(read_ods(&bytes).unwrap().0.sheets[0].value(CellRef::new(0, 0)), Value::Number(9.0));
    let spoofed = xml.replace("urn:oasis:names:tc:opendocument:xmlns:table:1.0", "wrong-namespace");
    assert!(read_ods(&make_zip(&[("mimetype", MIME), ("content.xml", spoofed.as_bytes())])).is_err());
    let bytes =
        row(r#"<table:table-cell xmlns:fake="wrong-namespace" fake:value-type="float" fake:value="123"><text:p>kept</text:p></table:table-cell>"#);
    assert_eq!(read_ods(&bytes).unwrap().0.sheets[0].value(CellRef::new(0, 0)), text("kept"));
}

#[test]
fn ods_rejects_bad_packages_encryption_and_truncated_xml() {
    assert!(read_ods(b"not zip").is_err());
    let xml = content(r#"<table:table table:name="Data"/>"#);
    for mime in [b"application/zip".as_slice(), b"application/vnd.oasis.opendocument.spreadsheet "] {
        assert!(read_ods(&make_zip(&[("mimetype", mime), ("content.xml", xml.as_bytes())])).is_err());
    }
    let encrypted =
        br#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><manifest:encryption-data/></manifest:manifest>"#;
    assert!(
        read_ods(&make_zip(&[("mimetype", MIME), ("META-INF/manifest.xml", encrypted), ("content.xml", xml.as_bytes())]))
            .unwrap_err()
            .to_string()
            .contains("encrypted")
    );
    for bad in [
        xml.trim_end_matches("</office:document-content>").to_owned(),
        xml.replace("</office:spreadsheet>", "</office:wrong>"),
        "<root/>".to_owned(),
        format!("{xml}{xml}"),
    ] {
        assert!(read_ods(&make_zip(&[("mimetype", MIME), ("content.xml", bad.as_bytes())])).is_err(), "{bad}");
    }
    let deep = content(&format!("{}{}", "<x>".repeat(300), "</x>".repeat(300)));
    assert!(read_ods(&make_zip(&[("mimetype", MIME), ("content.xml", deep.as_bytes())])).is_err());
}

#[test]
fn ods_expansion_bounds_stop_small_repeat_bombs() {
    for cells in [
        r#"<table:table-cell table:number-columns-repeated="4294967296"/>"#,
        r#"<table:table-cell table:number-columns-repeated="4294967295" office:value-type="float" office:value="1"/>"#,
        r#"<table:table-cell table:number-columns-repeated="0"/>"#,
        r#"<table:table-cell table:number-columns-repeated="16384"/><table:table-cell office:value-type="float" office:value="1"/>"#,
        r#"<table:table-cell table:number-columns-repeated="16384"/><table:table-cell table:number-columns-spanned="2"/>"#,
        r#"<table:table-cell table:number-columns-repeated="16384" table:number-columns-spanned="2" office:value-type="float" office:value="1"/>"#,
        r#"<table:table-cell office:value-type="string"><text:p><text:s text:c="4294967295"/></text:p></table:table-cell>"#,
    ] {
        assert!(read_ods(&row(cells)).is_err(), "{cells}");
    }
    let cells = ods(
        r#"<table:table table:name="Data"><table:table-row table:number-rows-repeated="1048576"><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>"#,
    );
    assert!(matches!(read_ods(&cells), Err(IoError::TooLarge(_))));
    let text = format!(
        r#"<table:table table:name="Data"><table:table-row table:number-rows-repeated="100000"><table:table-cell office:value-type="string" office:string-value="{}"/></table:table-row></table:table>"#,
        "x".repeat(1024)
    );
    assert!(matches!(read_ods(&ods(&text)), Err(IoError::TooLarge(_))));
    // One row of cells each just under the 1 MiB cell limit, past 64 MiB in all: refused while
    // the row is read, before it holds them all. The row's end is never reached.
    let long = format!(r#"<table:table-cell office:value-type="string" office:string-value="{}"/>"#, "x".repeat(1024 * 1024 - 1));
    let cells = ods(&format!(r#"<table:table table:name="Data"><table:table-row>{}"#, long.repeat(65)));
    assert!(matches!(read_ods(&cells), Err(IoError::TooLarge(_))));
    // A row repeated once more than its cells' text allows is refused too, and one that fits reads.
    let cell = format!(r#"<table:table-cell office:value-type="string" office:string-value="{}"/>"#, "y".repeat(1024));
    let rows = |n: u32| {
        ods(&format!(r#"<table:table table:name="Data"><table:table-row table:number-rows-repeated="{n}">{cell}</table:table-row></table:table>"#))
    };
    assert!(read_ods(&rows(65_536)).is_ok());
    assert!(matches!(read_ods(&rows(65_537)), Err(IoError::TooLarge(_))));
}

#[test]
fn ods_sniff_requires_exact_bounded_mimetype() {
    assert_eq!(sniff(&row("")), Format::Ods);
    assert_eq!(sniff(&make_zip(&[("mimetype", b"application/zip")])), Format::Xlsx);
    assert_eq!(sniff(&make_zip(&[("elsewhere", MIME)])), Format::Xlsx);
    assert_eq!(sniff(&make_zip(&[("mimetype", &vec![b'x'; 1_000_000])])), Format::Xlsx);
    assert_eq!(sniff(b"a,b\n1,2"), Format::Csv);
}

#[test]
fn ods_invalid_sheet_names_are_made_safe_for_xlsx() {
    let long = "A".repeat(50);
    let bytes = ods(&format!(
        r#"<table:table table:name="{long}"/><table:table table:name="{long}"/><table:table table:name="'History'"/><table:table table:name="[]:*?"/>"#
    ));
    let (wb, report) = read_ods(&bytes).unwrap();
    for (i, sheet) in wb.sheets.iter().enumerate() {
        assert!(wb.check_sheet_name(&sheet.name, Some(i)).is_ok());
    }
    assert!(report.warnings.iter().any(|w| w.contains("sheet names")));
    assert_eq!(read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0.sheets.len(), 4);
}

#[test]
fn ods_extension_error_cache_never_imports_its_placeholder_zero() {
    let bytes = row(
        r#"<table:table-cell xmlns:calcext="urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0" calcext:value-type="error" office:value-type="float" office:value="0" table:formula="of:=1/0"><text:p>#DIV/0!</text:p></table:table-cell>"#,
    );
    let (wb, report) = read_ods(&bytes).unwrap();
    assert_eq!(wb.sheets[0].value(CellRef::new(0, 0)), text("#DIV/0!"));
    assert!(report.warnings.iter().any(|w| w.contains("unsupported or missing")));
}

#[test]
fn ods_blank_repeats_past_the_sheet_edge_are_clipped() {
    // Writers with larger sheets pad to their own edge; blank padding past ours carries no data.
    let bytes = ods(r#"<table:table table:name="Data">
        <table:table-row><table:table-cell office:value-type="float" office:value="1"/><table:table-cell table:number-columns-repeated="4294967295"/><table:table-cell/></table:table-row>
        <table:table-row table:number-rows-repeated="16777215"><table:table-cell table:number-columns-repeated="16777216"/></table:table-row>
        <table:table-row table:number-rows-repeated="5"><table:table-cell/></table:table-row>
      </table:table>"#);
    let (wb, _) = read_ods(&bytes).unwrap();
    assert_eq!(wb.sheets[0].cells.len(), 1);
    assert_eq!(wb.sheets[0].value(CellRef::new(0, 0)), Value::Number(1.0));
    // Data after the clipped edge is still an error, never silently dropped.
    let late = ods(
        r#"<table:table table:name="Data"><table:table-row table:number-rows-repeated="1048576"><table:table-cell/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row></table:table>"#,
    );
    assert!(matches!(read_ods(&late), Err(IoError::TooLarge(_))));
}

fn styled_ods(common: &str) -> Vec<u8> {
    let automatic = r##"<office:automatic-styles xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:f="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0">
    <s:style s:name="detail" s:family="table-cell" s:parent-style-name="base">
        <s:text-properties f:font-weight="normal" f:font-style="italic"/>
        <s:table-cell-properties f:wrap-option="no-wrap" s:vertical-align="middle"/>
        <s:paragraph-properties f:text-align="center"/>
    </s:style>
    <s:style s:name="reset" s:family="table-cell" s:parent-style-name="base">
        <s:table-cell-properties f:background-color="transparent"/>
    </s:style></office:automatic-styles><office:body>"##;
    let xml = content(r#"<table:table table:name="Data"><table:table-row>
      <table:table-cell table:style-name="detail" office:value-type="date" office:date-value="2026-12-28"/>
      <table:table-cell table:style-name="detail" table:number-columns-repeated="2" office:value-type="string"><text:p>same</text:p></table:table-cell>
      <table:table-cell table:style-name="base" office:value-type="float" office:value="3" table:formula="of:=1+2"/>
      <table:table-cell table:style-name="reset" office:value-type="float" office:value="4"/>
      <table:table-cell table:number-columns-repeated="16379"/>
    </table:table-row></table:table>"#).replace("<office:body>",automatic);
    make_zip(&[("mimetype", MIME), ("styles.xml", common.as_bytes()), ("content.xml", xml.as_bytes())])
}

#[test]
fn ods_common_and_automatic_styles_survive_xlsx_with_number_formats() {
    use celdas_model::{Color, Fill, HAlign, VAlign};
    let common = r##"<o:document-styles xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:s="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:f="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0">
        <o:styles>
        <s:default-style s:family="table-cell"><s:text-properties f:color="#113355"/></s:default-style>
        <s:style s:name="base" s:family="paragraph"><s:text-properties f:color="#ff0000"/></s:style>
        <s:style s:name="base" s:family="table-cell">
            <s:text-properties f:font-weight="bold"/>
            <s:table-cell-properties f:background-color="#336699" f:wrap-option="wrap"/>
        </s:style>
        </o:styles></o:document-styles>"##;
    let (book, _) = read_ods(&styled_ods(common)).unwrap();
    let (xlsx, _) = read_xlsx(&write_xlsx(&book).unwrap()).unwrap();
    for wb in [&book, &xlsx] {
        let sheet = &wb.sheets[0];
        let style = |c| wb.styles.get(sheet.cell(CellRef::new(0, c)).unwrap().style);
        assert_eq!(sheet.cells.len(), 5);
        assert!(style(0).font.italic && !style(0).font.bold && !style(0).align.wrap);
        assert_eq!(style(0).font.color, Color::Rgb(0x113355));
        assert_eq!(style(0).fill.fg, Color::Rgb(0x336699));
        assert_eq!(style(0).align.h, HAlign::Center);
        assert_eq!(style(0).align.v, VAlign::Center);
        assert_eq!(style(0).num_fmt.as_str(), "yyyy-mm-dd");
        assert_ne!(style(0).num_fmt, style(1).num_fmt);
        assert_eq!(style(1), style(2));
        assert!(style(3).font.bold && style(3).align.wrap);
        assert_eq!(sheet.value(CellRef::new(0, 3)), Value::Number(3.0));
        assert!(sheet.cell(CellRef::new(0, 3)).unwrap().formula.is_none());
        assert_eq!(style(4).fill, Fill::default());
    }
}

#[test]
fn broken_optional_styles_do_not_hide_data_or_automatic_formatting() {
    let (book, report) = read_ods(&styled_ods("<broken>")).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("styles.xml")));
    let cell = book.sheets[0].cell(CellRef::new(0, 1)).unwrap();
    assert_eq!(cell.value, text("same"));
    assert!(book.styles.get(cell.style).font.italic);
}

#[test]
fn live_ods_shares_only_invariant_formulas_and_checks_both_branches() {
    let bytes = row(r#"
        <table:table-cell table:number-columns-repeated="3" table:formula="of:=IF([.$F1]&gt;0;[.$F1];0)" office:value-type="float" office:value="7"/>
        <table:table-cell table:number-columns-repeated="2" table:formula="of:=IF([.A1]&gt;0;[.A1];0)" office:value-type="float" office:value="7"/>
        <table:table-cell office:value-type="float" office:value="7"/>
        <table:table-cell table:formula="of:=IF(1=1;7;[Other.A1])" office:value-type="float" office:value="7"/>
    "#);
    let (book, report) = read_ods_with_formulas(&bytes).unwrap();
    let sheet = &book.sheets[0];
    let formula = |c| sheet.cell(CellRef::new(0, c)).unwrap().formula.as_ref().unwrap();
    assert!(std::sync::Arc::ptr_eq(formula(0), formula(2)));
    assert_eq!(formula(0).text, "IF($F1>0,$F1,0)");
    assert_eq!(formula(3).text, "IF(A1>0,A1,0)");
    assert_eq!(formula(4).text, "IF(B1>0,B1,0)");
    assert!(sheet.cell(CellRef::new(0, 6)).unwrap().formula.is_none());
    assert_eq!(sheet.value(CellRef::new(0, 6)), Value::Number(7.0));
    assert!(report.warnings.iter().any(|w| w.contains("remain constants")));
}

#[test]
fn live_ods_moves_mixed_references_across_each_repeat_and_keeps_caches() {
    let bytes = ods(r#"<table:table table:name="Data" xmlns:f="urn:oasis:names:tc:opendocument:xmlns:of:1.2">
      <table:table-row table:number-rows-repeated="2">
        <table:table-cell table:number-columns-repeated="2" table:formula="f:=SUM([.$E1:.F$4];2)" office:value-type="float" office:value="12"/>
      </table:table-row></table:table>"#);
    let (book, _) = read_ods_with_formulas(&bytes).unwrap();
    let (xlsx, _) = read_xlsx(&write_xlsx(&book).unwrap()).unwrap();
    for wb in [&book, &xlsx] {
        let sheet = &wb.sheets[0];
        let expr = |r, c| sheet.cell(CellRef::new(r, c)).unwrap().formula.as_ref().unwrap().text.as_str();
        assert_eq!(expr(0, 0), "SUM($E1:F$4,2)");
        assert_eq!(expr(0, 1), "SUM($E1:G$4,2)");
        assert_eq!(expr(1, 0), "SUM($E2:F$4,2)");
        assert_eq!(expr(1, 1), "SUM($E2:G$4,2)");
    }
    assert_eq!(book.sheets[0].value(CellRef::new(1, 1)), Value::Number(12.0));
    let (cached, _) = read_ods(&bytes).unwrap();
    assert!(cached.sheets[0].cell(CellRef::new(0, 0)).unwrap().formula.is_none());
}

#[test]
fn live_ods_leaves_unknown_dialects_external_links_and_matrices_inert() {
    let bytes = row(r#"
        <table:table-cell xmlns:of="urn:other" table:formula="of:=1+2" office:value-type="float" office:value="3"/>
        <table:table-cell table:formula="of:=[Other.A1]" office:value-type="float" office:value="3"/>
        <table:table-cell table:formula="of:=UNKNOWN()" office:value-type="float" office:value="3"/>
        <table:table-cell table:formula="of:=1+2" table:number-matrix-columns-spanned="2" office:value-type="float" office:value="3"/>
        <table:table-cell table:formula="of:=1+2" office:value-type="float" office:value="3"/>
    "#);
    let (book, report) = read_ods_with_formulas(&bytes).unwrap();
    for col in 0..5 {
        let cell = book.sheets[0].cell(CellRef::new(0, col)).unwrap();
        assert_eq!(cell.value, Value::Number(3.0));
        assert_eq!(cell.formula.is_some(), col == 4);
    }
    assert!(report.warnings.iter().any(|w| w.contains("remain constants")));
}

#[test]
fn stored_ods_type_needs_an_unambiguous_name_and_verified_bytes() {
    use nodalia_zip::{Compression, Writer};

    let mut writer = Writer::new();
    writer.add("mimetype", MIME, Compression::Stored).unwrap();
    writer.add("mimetyp2", b"other", Compression::Stored).unwrap();
    let mut bytes = writer.finish().unwrap();
    assert_eq!(sniff(&bytes), Format::Ods);
    let at = bytes.windows(MIME.len()).position(|field| field == MIME).unwrap();
    bytes[at] ^= 1;
    assert_ne!(sniff(&bytes), Format::Ods);
    bytes[at] ^= 1;
    // Create a second entry with the same spelling in both headers.
    for at in 0..=bytes.len() - 8 {
        if &bytes[at..at + 8] == b"mimetyp2" {
            bytes[at + 7] = b'e';
        }
    }
    assert_ne!(sniff(&bytes), Format::Ods);
}
