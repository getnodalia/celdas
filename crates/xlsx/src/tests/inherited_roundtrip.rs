//! Round-trip checks for faults other spreadsheet apps shipped fixes for: a table that contains
//! merged cells (Excel repairs the file), a hidden totals row and filtered SUBTOTAL rows.

use celdas_core::{CellRef, RangeRef, Value};
use celdas_model::{Cell, Formula, LineInfo, Sheet, Table, TableColumn, TotalsFn, Workbook};

use crate::package::Package;
use crate::{read_xlsx, write_xlsx};

fn at(s: &str) -> CellRef {
    CellRef::parse(s).unwrap()
}
fn rr(s: &str) -> RangeRef {
    RangeRef::parse(s).unwrap()
}
fn col(name: &str, totals: TotalsFn) -> TableColumn {
    TableColumn { name: name.into(), totals, totals_label: None, formula: None, unique_name: None, xml: None }
}
fn formula(text: &str, value: f64) -> Cell {
    let mut c = Cell::formula(Formula::new(text));
    c.value = Value::Number(value);
    c
}

fn book() -> Workbook {
    let mut wb = Workbook::default();
    wb.sheets.clear();
    let mut sh = Sheet::new("S");
    sh.cells.set(at("A1"), Cell::value(Value::text("Item")));
    sh.cells.set(at("B1"), Cell::value(Value::text("Amount")));
    for (i, v) in [10.0, 20.0, 30.0].iter().enumerate() {
        sh.cells.set(CellRef::new(i as u32 + 1, 0), Cell::value(Value::text(format!("r{i}"))));
        sh.cells.set(CellRef::new(i as u32 + 1, 1), Cell::value(Value::number(*v)));
    }
    sh.cells.set(at("A5"), Cell::value(Value::text("Total")));
    sh.cells.set(at("B5"), formula("=SUBTOTAL(109,[Amount])", 60.0));
    sh.tables.push(Table {
        id: 1,
        name: "T".into(),
        range: rr("A1:B5"),
        header_row: true,
        totals_row: true,
        columns: vec![col("Item", TotalsFn::None), col("Amount", TotalsFn::Sum)],
        style: "TableStyleMedium2".into(),
        banded_rows: true,
        banded_cols: false,
        first_col: false,
        last_col: false,
        filter_button: true,
        filter: vec![],
        table_type: None,
        connection_id: None,
    });
    wb.sheets.push(std::sync::Arc::new(sh));
    wb
}

fn sheet_xml(bytes: &[u8]) -> String {
    let mut pkg = Package::open(bytes).unwrap();
    String::from_utf8(pkg.read("xl/worksheets/sheet1.xml").unwrap().unwrap()).unwrap()
}

/// Excel reports a table whose range overlaps a merged range as corrupt and repairs it.
#[test]
fn a_merge_inside_a_table_is_not_written() {
    let mut wb = book();
    let sh = wb.sheet_mut(0).unwrap();
    sh.merges.push(rr("A2:A3"));
    sh.merges.push(rr("D1:E1"));
    let xml = sheet_xml(&write_xlsx(&wb).unwrap());
    assert!(!xml.contains("A2:A3"), "merge overlapping the table was written: {xml}");
    assert!(xml.contains("D1:E1"), "an unrelated merge must stay");
}

#[test]
fn a_hidden_totals_row_keeps_its_formula() {
    let mut wb = book();
    wb.sheet_mut(0).unwrap().rows.insert(4, LineInfo { hidden: true, ..Default::default() });
    let bytes = write_xlsx(&wb).unwrap();
    let (back, _) = read_xlsx(&bytes).unwrap();
    let sh = back.sheet(0).unwrap();
    let c = sh.cells.get(at("B5")).unwrap();
    assert!(c.formula.is_some(), "totals formula lost");
    assert_eq!(c.value, Value::number(60.0));
    assert!(sh.rows.get(&4).is_some_and(|r| r.hidden));
}

/// SUBTOTAL over rows hidden by a filter keeps its value and its formula through save and reopen.
#[test]
fn filtered_subtotal_keeps_value_and_formula() {
    let mut wb = Workbook::default();
    wb.sheets.clear();
    let mut sh = Sheet::new("S");
    for (i, v) in [1.0, 2.0, 3.0].iter().enumerate() {
        sh.cells.set(CellRef::new(i as u32, 0), Cell::value(Value::number(*v)));
    }
    sh.cells.set(at("B1"), formula("=SUBTOTAL(109,A1:A3)", 4.0));
    sh.rows.insert(1, LineInfo { hidden: true, ..Default::default() });
    wb.sheets.push(std::sync::Arc::new(sh));
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    let c = back.sheet(0).unwrap().cells.get(at("B1")).unwrap();
    assert_eq!(c.value, Value::number(4.0));
    assert!(c.formula.is_some());
}
