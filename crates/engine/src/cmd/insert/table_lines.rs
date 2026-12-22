// SPDX-License-Identifier: MIT OR Apache-2.0
//! Rows and columns of a table: adding and taking out one, with what the table does around it (its
//! calculated columns, its look, the total row, the filter).

use celdas_model::{Table, TableColumn};

use super::table::find_table;
use super::{CellRef, EngineError, Json, MAX_COLS, MAX_ROWS, RangeRef, Result, Session, Sheet, bad, edit, json, str_param, u32_param};

/// How many data rows a table has. A table always keeps one on the sheet; while that one is blank it
/// has none, and the next row added is that one.
pub(crate) fn row_count(sh: &Sheet, t: &Table) -> u32 {
    let Some(data) = t.data_range() else { return 0 };
    if data.height() == 1 && !sh.cells.iter_range(data).any(|(_, c)| c.has_content()) { 0 } else { data.height() }
}

/// Whether the table can grow over `r`: nothing in it, and no other table.
fn is_free(sh: &Sheet, r: RangeRef) -> bool {
    !sh.cells.iter_range(r).any(|(_, c)| c.has_content())
        && !sh.tables.iter().any(|t| t.range.intersects(&r))
        && !sh.merges.iter().any(|m| m.intersects(&r))
}

fn table_of(s: &Session, si: usize, ti: usize) -> Result<Table> {
    s.doc()?.wb.sheet(si).and_then(|sh| sh.tables.get(ti)).cloned().ok_or(EngineError::NoDocument)
}

/// Gives the table `range`, and the sheet's filter with it when it is the table's.
fn set_range(sh: &mut Sheet, ti: usize, range: RangeRef) {
    let Some(t) = sh.tables.get_mut(ti) else { return };
    let old = t.range;
    t.range = range;
    let last = CellRef::new(range.end.row.saturating_sub(u32::from(t.totals_row)), range.end.col);
    if let Some(af) = sh.autofilter.as_mut().filter(|af| old.contains_range(&af.range) || range.contains_range(&af.range)) {
        af.range = RangeRef::new(range.start, last);
    }
}

/// The 1-based `position` of a call, up to `last`; `default` when there is none.
fn position(p: &Json, command: &str, last: u32, default: Option<u32>) -> Result<u32> {
    let n = match (p.get("position"), default) {
        (None | Some(Json::Null), Some(d)) => d,
        _ => u32_param(p, "position").ok_or_else(|| bad(command, "missing `position`: 1 is the first"))?,
    };
    if n == 0 || n > last { Err(bad(command, format!("`position` goes from 1 to {last}"))) } else { Ok(n) }
}

pub(super) fn insert_row(s: &mut Session, p: &Json) -> Result<Json> {
    let (si, ti) = find_table(s, p)?;
    let t = table_of(s, si, ti)?;
    let sh = s.doc()?.wb.sheet(si).ok_or(EngineError::NoDocument)?;
    let data = t.data_range().ok_or_else(|| EngineError::Other("The table has no room for rows.".into()))?;
    let count = row_count(sh, &t);
    let at = position(p, "table.insertRow", count + 1, Some(count + 1))?;
    if count == 0 {
        return Ok(json!({"position": 1, "range": data.a1()}));
    }
    let row = data.start.row + (at - 1);
    let line = RangeRef::new(CellRef::new(row, data.start.col), CellRef::new(row, data.end.col));
    let last = at > count;
    // The row the new one takes its look and its calculated columns from.
    let model = if at > 1 { row - 1 } else { row + 1 };
    let calculated: Vec<u32> = (data.start.col..=data.end.col)
        .filter(|c| {
            let col = RangeRef::new(CellRef::new(data.start.row, *c), CellRef::new(data.end.row, *c));
            sh.cells.iter_range(col).filter(|(_, x)| x.formula.is_some()).count() as u64 == col.count()
        })
        .collect();
    let grows = last && !t.totals_row && row < MAX_ROWS && is_free(sh, line);
    if row >= MAX_ROWS {
        return Err(EngineError::Other("There's no room below the table for another row.".into()));
    }
    s.grouped("Insert Table Row", |s| {
        if !grows {
            s.execute("home.insertCells", json!({"sheet": si, "range": line.a1(), "shift": "down"}))?;
        }
        edit(s, |cx| {
            let sh = cx.sheet_mut(si)?;
            let end = if t.range.end.row < MAX_ROWS - 1 { t.range.end.row + 1 } else { t.range.end.row };
            set_range(sh, ti, RangeRef::new(t.range.start, CellRef::new(end, t.range.end.col)));
            for c in data.start.col..=data.end.col {
                let style = sh.style_id(CellRef::new(model, c));
                sh.set_style(CellRef::new(row, c), style);
            }
            cx.structural = true;
            Ok(Json::Null)
        })?;
        for c in calculated {
            let both = RangeRef::new(CellRef::new(row.min(model), c), CellRef::new(row.max(model), c));
            s.execute(if model < row { "edit.fillDown" } else { "edit.fillUp" }, json!({"sheet": si, "range": both.a1()}))?;
        }
        Ok(json!({"position": at, "range": line.a1()}))
    })
}

pub(super) fn delete_row(s: &mut Session, p: &Json) -> Result<Json> {
    let (si, ti) = find_table(s, p)?;
    let t = table_of(s, si, ti)?;
    let sh = s.doc()?.wb.sheet(si).ok_or(EngineError::NoDocument)?;
    let count = row_count(sh, &t);
    let Some(data) = t.data_range().filter(|_| count > 0) else { return Err(EngineError::Other("The table has no rows.".into())) };
    let at = position(p, "table.deleteRow", count, None)?;
    let row = data.start.row + (at - 1);
    let line = RangeRef::new(CellRef::new(row, data.start.col), CellRef::new(row, data.end.col)).a1();
    // A table keeps a row on the sheet: the last one is emptied.
    if count == 1 {
        return s.execute("edit.clearContents", json!({"sheet": si, "range": line}));
    }
    s.execute("home.deleteCells", json!({"sheet": si, "range": line, "shift": "up"}))
}

pub(super) fn insert_column(s: &mut Session, p: &Json) -> Result<Json> {
    let (si, ti) = find_table(s, p)?;
    let t = table_of(s, si, ti)?;
    let sh = s.doc()?.wb.sheet(si).ok_or(EngineError::NoDocument)?;
    let count = t.range.width();
    let at = position(p, "table.insertColumn", count + 1, Some(count + 1))?;
    let col = t.range.start.col + (at - 1);
    if col >= MAX_COLS {
        return Err(EngineError::Other("There's no room beside the table for another column.".into()));
    }
    let strip = RangeRef::new(CellRef::new(t.range.start.row, col), CellRef::new(t.range.end.row, col));
    let grows = at > count && is_free(sh, strip);
    let free = |n: &str| t.column_index(n).is_none();
    let name = match str_param(p, "name").filter(|n| !n.trim().is_empty()) {
        Some(n) if free(n) => n.to_string(),
        Some(_) => return Err(EngineError::Other("The table already has a column with that name.".into())),
        None => (1..=count + 1).map(|n| format!("Column{n}")).find(|n| free(n)).unwrap_or_else(|| "Column".into()),
    };
    let model = if at > 1 { col - 1 } else { col + 1 };
    s.grouped("Insert Table Column", |s| {
        if !grows {
            s.execute("home.insertCells", json!({"sheet": si, "range": strip.a1(), "shift": "right"}))?;
        }
        edit(s, |cx| {
            let sh = cx.sheet_mut(si)?;
            let mut columns = t.columns.clone();
            let new = TableColumn { name: name.clone(), totals: Default::default(), totals_label: None, formula: None, unique_name: None, xml: None };
            columns.insert((at as usize - 1).min(columns.len()), new);
            if let Some(x) = sh.tables.get_mut(ti) {
                x.columns = columns;
            }
            set_range(sh, ti, RangeRef::new(t.range.start, CellRef::new(t.range.end.row, (t.range.end.col + 1).min(MAX_COLS - 1))));
            for row in t.range.start.row..=t.range.end.row {
                let style = sh.style_id(CellRef::new(row, model));
                if style != sh.style_id(CellRef::new(row, col)) {
                    sh.set_style(CellRef::new(row, col), style);
                }
            }
            if t.header_row {
                sh.set_value(strip.start, celdas_core::Value::text(name.as_str()));
            }
            cx.structural = true;
            Ok(Json::Null)
        })?;
        Ok(json!({"position": at, "name": name, "range": strip.a1()}))
    })
}

pub(super) fn delete_column(s: &mut Session, p: &Json) -> Result<Json> {
    let (si, ti) = find_table(s, p)?;
    let t = table_of(s, si, ti)?;
    let at = position(p, "table.deleteColumn", t.range.width(), None)?;
    if t.range.width() == 1 {
        return Err(EngineError::Other("A table needs one column at least: delete the table instead.".into()));
    }
    let col = t.range.start.col + (at - 1);
    let strip = RangeRef::new(CellRef::new(t.range.start.row, col), CellRef::new(t.range.end.row, col));
    s.execute("home.deleteCells", json!({"sheet": si, "range": strip.a1(), "shift": "left"}))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value as Json, json};

    use crate::Session;

    fn table(rows: Json) -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "B2", "values": rows})).unwrap();
        let n = 1 + rows.as_array().unwrap().len();
        s.execute("insert.table", json!({"range": format!("B2:D{n}"), "header": true, "name": "Ventas"})).unwrap();
        s
    }

    fn cell(s: &Session, at: &str) -> String {
        let sh = s.doc().unwrap().wb.active().unwrap();
        sh.value(celdas_core::CellRef::parse(at).unwrap()).display()
    }

    fn range(s: &Session) -> String {
        s.doc().unwrap().wb.active().unwrap().tables[0].range.a1()
    }

    fn sales() -> Session {
        table(json!([["Mes", "Uds", "Doble"], ["ene", 1, "=C3*2"], ["feb", 2, "=C4*2"]]))
    }

    #[test]
    fn a_row_takes_the_calculated_columns_and_undoes_as_one_step() {
        let mut s = sales();
        s.execute("range.setValues", json!({"range": "B5", "values": [["debajo"]]})).unwrap();
        s.execute("table.insertRow", json!({"table": "Ventas"})).unwrap();
        assert_eq!(range(&s), "B2:D5");
        assert_eq!((cell(&s, "D5"), cell(&s, "B6")), ("0".into(), "debajo".into()), "what was below moves down");
        s.execute("table.insertRow", json!({"table": "Ventas", "position": 1})).unwrap();
        s.execute("range.setValues", json!({"range": "C3", "values": [[5]]})).unwrap();
        assert_eq!((range(&s), cell(&s, "D3"), cell(&s, "B4")), ("B2:D6".into(), "10".into(), "ene".into()));
        s.execute("edit.undo", json!({})).unwrap();
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!((range(&s), cell(&s, "B3")), ("B2:D5".into(), "ene".into()));
    }

    #[test]
    fn rows_go_above_the_total_row() {
        let mut s = sales();
        s.execute("table.totalRow", json!({"table": "Ventas", "on": true})).unwrap();
        s.execute("table.insertRow", json!({"table": "Ventas"})).unwrap();
        s.execute("range.setValues", json!({"range": "C5", "values": [[10]]})).unwrap();
        assert_eq!((range(&s), cell(&s, "B6"), cell(&s, "D6")), ("B2:D6".into(), "Total".into(), "26".into()));
    }

    #[test]
    fn the_last_row_is_emptied_and_used_again() {
        let mut s = sales();
        s.execute("table.deleteRow", json!({"table": "Ventas", "position": 1})).unwrap();
        assert_eq!((range(&s), cell(&s, "B3")), ("B2:D3".into(), "feb".into()));
        s.execute("table.deleteRow", json!({"table": "Ventas", "position": 1})).unwrap();
        assert_eq!((range(&s), cell(&s, "B3")), ("B2:D3".into(), String::new()));
        assert!(s.execute("table.deleteRow", json!({"table": "Ventas", "position": 1})).is_err());
        let r = s.execute("table.insertRow", json!({"table": "Ventas"})).unwrap();
        assert_eq!((range(&s), r["range"].as_str()), ("B2:D3".into(), Some("B3:D3")));
    }

    #[test]
    fn columns_go_in_and_out_with_their_names() {
        let mut s = sales();
        s.execute("range.setValues", json!({"range": "E3", "values": [["al lado"]]})).unwrap();
        s.execute("table.insertColumn", json!({"table": "Ventas", "name": "Nota"})).unwrap();
        s.execute("table.insertColumn", json!({"table": "Ventas", "position": 1})).unwrap();
        s.execute("table.insertColumn", json!({"table": "Ventas", "position": 3})).unwrap();
        let names = |s: &Session| s.doc().unwrap().wb.active().unwrap().tables[0].columns.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&s), ["Column1", "Mes", "Column2", "Uds", "Doble", "Nota"]);
        assert_eq!((range(&s), cell(&s, "D2"), cell(&s, "F4"), cell(&s, "H3")), ("B2:G4".into(), "Column2".into(), "4".into(), "al lado".into()));
        s.execute("table.deleteColumn", json!({"table": "Ventas", "position": 1})).unwrap();
        assert_eq!((names(&s).len(), range(&s), cell(&s, "B2")), (5, "B2:F4".into(), "Mes".into()));
        assert!(s.execute("table.insertColumn", json!({"table": "Ventas", "name": "mes"})).is_err());
    }

    #[test]
    fn positions_outside_the_table_are_errors() {
        let mut s = sales();
        for (id, position) in [
            ("table.insertRow", json!(0)),
            ("table.insertRow", json!(4)),
            ("table.deleteRow", json!(3)),
            ("table.deleteRow", Json::Null),
            ("table.insertColumn", json!(4_294_967_295u32)),
            ("table.deleteColumn", json!(4)),
        ] {
            assert!(s.execute(id, json!({"table": "Ventas", "position": position})).is_err(), "{id} {position}");
        }
    }

    #[test]
    fn a_resized_table_keeps_its_total_row_last_and_is_found_on_any_sheet() {
        let mut s = sales();
        s.execute("table.totalRow", json!({"table": "Ventas", "on": true})).unwrap();
        s.execute("home.insertSheet", json!({})).unwrap();
        s.execute("table.resize", json!({"table": "Ventas", "range": "B2:E7"})).unwrap();
        let sheet = s.doc().unwrap().wb.sheets.iter().find(|x| !x.tables.is_empty()).unwrap().name.clone();
        s.execute("sheet.activate", json!({"sheet": sheet})).unwrap();
        assert_eq!((range(&s), cell(&s, "B5"), cell(&s, "B7"), cell(&s, "D7")), ("B2:E7".into(), String::new(), "Total".into(), "6".into()));
        assert_eq!(cell(&s, "E2"), "Column4");
    }
}
