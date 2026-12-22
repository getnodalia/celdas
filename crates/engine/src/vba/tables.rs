// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tables for a macro: `ListObjects`, `ListObject`, their columns and rows, and `Range.ListObject`.

use std::rc::Rc;

use celdas_core::{CellRef, RangeRef};
use celdas_model::{Sheet, Table, TotalsFn};
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::json;

use super::app::{Item, item_arg, object_of};
use super::host::{ExcelHost, engine_err, text_arg};
use super::objects::{RangeObj, SortId, SortOf, Span, X, XObj};
use crate::cmd::insert::row_count;

type Result<T> = std::result::Result<T, VbError>;

/// `XlTotalsCalculation` and the name `table.totalFunction` has for each.
const TOTALS: [(i32, TotalsFn, &str); 9] = [
    (0, TotalsFn::None, "none"),
    (1, TotalsFn::Sum, "sum"),
    (2, TotalsFn::Average, "average"),
    (3, TotalsFn::Count, "count"),
    (4, TotalsFn::CountNums, "countNums"),
    (5, TotalsFn::Min, "min"),
    (6, TotalsFn::Max, "max"),
    (7, TotalsFn::StdDev, "stdDev"),
    (8, TotalsFn::Var, "var"),
];

/// The place, from 0, that a 1-based index names among `count`.
fn place(i: usize, count: u32) -> Result<u32> {
    u32::try_from(i).ok().filter(|i| (1..=count).contains(i)).map(|i| i - 1).ok_or_else(VbError::subscript)
}

/// Column `i` of the block `r`.
fn column_of(r: RangeRef, i: u32) -> RangeRef {
    let col = r.start.col.saturating_add(i).min(r.end.col);
    RangeRef::new(CellRef::new(r.start.row, col), CellRef::new(r.end.row, col))
}

impl ExcelHost<'_> {
    /// Reads table `id` as it is now.
    pub(super) fn table<R>(&mut self, book: usize, id: u32, f: impl FnOnce(&Sheet, &Table) -> R) -> Result<R> {
        self.flush()?;
        let d = self.session(book)?.doc().map_err(engine_err)?;
        let found = d.wb.sheets.iter().find_map(|sh| sh.tables.iter().find(|t| t.id == id).map(|t| (sh, t)));
        found.map(|(sh, t)| f(sh, t)).ok_or_else(|| VbError::new(424, "Object required: the table is gone"))
    }

    pub(super) fn table_ids(&mut self, book: usize, sheet: &str) -> Result<Vec<u32>> {
        self.with_sheet(book, sheet, |sh, _| sh.tables.iter().map(|t| t.id).collect())
    }

    pub(super) fn table_rows(&mut self, book: usize, id: u32) -> Result<u32> {
        self.table(book, id, row_count)
    }

    /// `Range.ListObject`: the table the first cell is in, or Nothing.
    pub(super) fn table_at(&mut self, r: &RangeObj) -> Result<Value> {
        let at = r.r.start;
        let id = self.with_sheet(r.book, &r.sheet, |sh, _| sh.table_at(at).map(|t| t.id))?;
        Ok(id.map_or(Value::nothing(), |id| X::value(XObj::ListObject(r.book, id))))
    }

    /// A block of the table as a range, or Nothing.
    fn part(&mut self, book: usize, id: u32, f: impl FnOnce(&Sheet, &Table) -> Option<RangeRef>) -> Result<Value> {
        let (sheet, r) = self.table(book, id, |sh, t| (Rc::from(sh.name.as_str()), f(sh, t)))?;
        Ok(r.map_or(Value::nothing(), |r| self.range_obj(book, sheet, r, Span::Cells)))
    }

    fn run_on_table(&mut self, book: usize, id: u32, command: &str, mut p: serde_json::Value) -> Result<serde_json::Value> {
        p["table"] = json!(self.table(book, id, |_, t| t.name.clone())?);
        self.run(book, command, p)
    }

    pub(super) fn list_objects_member(&mut self, book: usize, sheet: &Rc<str>, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(i32::try_from(self.table_ids(book, sheet)?.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let ids = self.table_ids(book, sheet)?;
                let id = match item_arg(args)? {
                    Item::Index(i) => ids.get(i - 1).copied(),
                    Item::Name(n) => {
                        self.with_sheet(book, sheet, |sh, _| sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(&n)).map(|t| t.id))?
                    }
                };
                id.map(|id| X::value(XObj::ListObject(book, id))).ok_or_else(VbError::subscript)
            }
            "add" => self.add_table(book, sheet, args),
            "parent" => Ok(X::value(XObj::Sheet(book, sheet.clone()))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `ListObjects.Add(SourceType, Source, LinkSource, XlListObjectHasHeaders, Destination, TableStyleName)`.
    fn add_table(&mut self, book: usize, sheet: &Rc<str>, args: &[CallArg]) -> Result<Value> {
        if arg(args, 0, "sourcetype").map(Value::to_i32).transpose()?.unwrap_or(1) != 1 {
            return Err(VbError::app("Celdas makes tables from a macro only from cells (xlSrcRange)."));
        }
        self.flush()?;
        let source = match arg(args, 1, "source").map(object_of) {
            Some(Some(XObj::Range(r))) if r.sheet == *sheet && r.more.is_none() => r.r,
            Some(Some(XObj::Range(_)) | Some(_)) => return Err(VbError::app("Application-defined or object-defined error")),
            Some(None) if arg(args, 1, "source").is_some_and(|v| !matches!(v, Value::Missing)) => return Err(VbError::type_mismatch()),
            _ => self.session(book)?.doc().map_err(engine_err)?.selection.current(),
        };
        let source =
            if source.is_single() { self.with_sheet(book, sheet, |sh, _| crate::selection::current_region(sh, source.start))? } else { source };
        let mut p = json!({"sheet": &**sheet, "range": source.a1()});
        match arg(args, 3, "xllistobjecthasheaders").map(Value::to_i32).transpose()? {
            Some(1) => p["header"] = json!(true),
            // Without the argument Excel takes the first row as data.
            Some(2) | None => p["header"] = json!(false),
            _ => {}
        }
        if let Some(style) = text_arg(args, 5, "tablestylename")? {
            p["style"] = json!(style);
        }
        let made = self.run(book, "insert.table", p)?;
        let name = made["table"].as_str().unwrap_or_default().to_string();
        let id = self.with_sheet(book, sheet, |sh, _| sh.tables.iter().find(|t| t.name == name).map(|t| t.id))?;
        id.map(|id| X::value(XObj::ListObject(book, id))).ok_or_else(|| VbError::app("Application-defined or object-defined error"))
    }

    /// Reads a switch of the table, or sets it with `command`.
    fn table_switch(&mut self, book: usize, id: u32, command: &str, assign: Option<Value>, get: fn(&Table) -> bool) -> Result<Value> {
        match assign {
            None => Ok(Value::Bool(self.table(book, id, |_, t| get(t))?)),
            Some(v) => {
                let on = v.to_bool()?;
                self.run_on_table(book, id, command, json!({"on": on})).map(|_| Value::Empty)
            }
        }
    }

    pub(super) fn list_object_member(&mut self, book: usize, id: u32, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "" | "name" | "displayname" => match assign {
                None => Ok(Value::string(self.table(book, id, |_, t| t.name.clone())?)),
                Some(v) => {
                    let to = v.to_text()?;
                    self.run_on_table(book, id, "table.rename", json!({"name": to})).map(|_| Value::Empty)
                }
            },
            "range" => self.part(book, id, |_, t| Some(t.range)),
            "databodyrange" => self.part(book, id, |sh, t| t.data_range().filter(|_| row_count(sh, t) > 0)),
            "headerrowrange" => self.part(book, id, |_, t| t.header_range()),
            "totalsrowrange" => self.part(book, id, |_, t| t.totals_range()),
            // The blank row an empty table shows.
            "insertrowrange" => self.part(book, id, |sh, t| t.data_range().filter(|_| row_count(sh, t) == 0)),
            "listcolumns" if args.is_empty() => Ok(X::value(XObj::ListColumns(book, id))),
            "listcolumns" => self.list_columns_member(book, id, "item", args),
            "listrows" if args.is_empty() => Ok(X::value(XObj::ListRows(book, id))),
            "listrows" => self.list_rows_member(book, id, "item", args),
            "showtotals" => self.table_switch(book, id, "table.totalRow", assign, |t| t.totals_row),
            "showtablestylerowstripes" => self.table_switch(book, id, "table.bandedRows", assign, |t| t.banded_rows),
            "showtablestylecolumnstripes" => self.table_switch(book, id, "table.bandedColumns", assign, |t| t.banded_cols),
            "showtablestylefirstcolumn" => self.table_switch(book, id, "table.firstColumn", assign, |t| t.first_col),
            "showtablestylelastcolumn" => self.table_switch(book, id, "table.lastColumn", assign, |t| t.last_col),
            "showautofilter" | "showautofilterdropdown" => {
                let sheet = self.table(book, id, |sh, _| Rc::<str>::from(sh.name.as_str()))?;
                // Its rows show again before the filter goes.
                if name == "showautofilter" && assign.as_ref().is_some_and(|v| matches!(v.to_bool(), Ok(false))) {
                    self.show_all_data(book, &sheet, Some(id))?;
                }
                self.table_switch(book, id, "table.headerRow", assign, |t| t.filter_button)
            }
            "showheaders" => match assign {
                None => Ok(Value::Bool(self.table(book, id, |_, t| t.header_row)?)),
                Some(v) if v.to_bool()? => Ok(Value::Empty),
                Some(_) => Err(VbError::app("Celdas can't hide the header row of a table yet.")),
            },
            "tablestyle" => match assign {
                None => Ok(Value::string(self.table(book, id, |_, t| t.style.clone())?)),
                Some(v) => {
                    let style = v.to_text()?;
                    self.run_on_table(book, id, "table.style", json!({"style": style})).map(|_| Value::Empty)
                }
            },
            "autofilter" => {
                let (sheet, on) = self.table(book, id, |sh, t| (Rc::from(sh.name.as_str()), t.filter_button))?;
                Ok(if on { X::value(XObj::AutoFilter(book, sheet, Some(id))) } else { Value::nothing() })
            }
            "sort" => {
                let sheet = self.table(book, id, |sh, _| Rc::from(sh.name.as_str()))?;
                Ok(X::value(XObj::Sort(SortId { book, sheet, of: SortOf::Table(id) })))
            }
            "resize" => match arg(args, 0, "range").and_then(object_of) {
                Some(XObj::Range(r)) => {
                    if r.sheet != self.table(book, id, |sh, _| Rc::<str>::from(sh.name.as_str()))? {
                        return Err(VbError::app("Application-defined or object-defined error"));
                    }
                    self.run_on_table(book, id, "table.resize", json!({"range": r.r.a1()})).map(|_| Value::Empty)
                }
                _ => Err(VbError::type_mismatch()),
            },
            "unlist" => self.run_on_table(book, id, "table.convertToRange", json!({})).map(|_| Value::Empty),
            "delete" => {
                let (sheet, r) = self.table(book, id, |sh, t| (sh.name.clone(), t.range))?;
                self.show_all_data(book, &Rc::from(sheet.as_str()), Some(id))?;
                self.run_on_table(book, id, "table.convertToRange", json!({}))?;
                self.run_value(book, "edit.clearAll", json!({"sheet": sheet, "range": r.a1()}))
            }
            // xlSrcRange
            "sourcetype" => Ok(Value::Long(1)),
            "parent" => {
                let sheet = self.table(book, id, |sh, _| Rc::from(sh.name.as_str()))?;
                Ok(X::value(XObj::Sheet(book, sheet)))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn list_columns_member(&mut self, book: usize, id: u32, name: &str, args: &[CallArg]) -> Result<Value> {
        let count = self.table(book, id, |_, t| t.range.width())?;
        match name {
            "count" => Ok(Value::Long(count as i32)),
            "" | "item" => {
                let i = match item_arg(args)? {
                    Item::Index(i) => place(i, count)?,
                    Item::Name(n) => {
                        let i = self.table(book, id, |_, t| t.columns.iter().position(|c| c.name.to_lowercase() == n.to_lowercase()))?;
                        i.and_then(|i| u32::try_from(i).ok()).ok_or_else(VbError::subscript)?
                    }
                };
                Ok(X::value(XObj::ListColumn(book, id, i)))
            }
            "add" => {
                let at = arg(args, 0, "position").filter(|v| !matches!(v, Value::Missing)).map(Value::to_i32).transpose()?;
                let made = self.run_on_table(book, id, "table.insertColumn", at.map_or(json!({}), |n| json!({"position": n})))?;
                let at = made["position"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(1);
                Ok(X::value(XObj::ListColumn(book, id, at.saturating_sub(1))))
            }
            "parent" => Ok(X::value(XObj::ListObject(book, id))),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn list_column_member(&mut self, book: usize, id: u32, i: u32, name: &str, assign: Option<Value>) -> Result<Value> {
        let column = self.table(book, id, |_, t| t.columns.get(i as usize).cloned())?.ok_or_else(VbError::subscript)?;
        match name {
            "" | "name" => match assign {
                None => Ok(Value::string(column.name)),
                Some(v) => {
                    let to = v.to_text()?;
                    let (sheet, at) = self.table(book, id, |sh, t| (sh.name.clone(), CellRef::new(t.range.start.row, t.range.start.col + i)))?;
                    self.run_value(book, "range.setValues", json!({"sheet": sheet, "range": at.a1(), "values": [[format!("'{to}")]]}))
                }
            },
            "index" => Ok(Value::Long(i as i32 + 1)),
            "range" => self.part(book, id, |_, t| Some(column_of(t.range, i))),
            "databodyrange" => self.part(book, id, |sh, t| t.data_range().filter(|_| row_count(sh, t) > 0).map(|r| column_of(r, i))),
            "total" => self.part(book, id, |_, t| t.totals_range().map(|r| column_of(r, i))),
            "totalscalculation" => match assign {
                None => Ok(Value::Long(TOTALS.iter().find(|(_, f, _)| *f == column.totals).map_or(9, |(n, ..)| *n))),
                Some(v) => {
                    let n = v.to_i32()?;
                    let f = TOTALS.iter().find(|(k, ..)| *k == n).ok_or_else(VbError::invalid_call)?.2;
                    self.run_on_table(book, id, "table.totalFunction", json!({"column": column.name, "function": f})).map(|_| Value::Empty)
                }
            },
            "delete" => self.run_on_table(book, id, "table.deleteColumn", json!({"position": i + 1})).map(|_| Value::Empty),
            "parent" => Ok(X::value(XObj::ListObject(book, id))),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn list_rows_member(&mut self, book: usize, id: u32, name: &str, args: &[CallArg]) -> Result<Value> {
        let count = self.table_rows(book, id)?;
        match name {
            "count" => Ok(Value::Long(i32::try_from(count).unwrap_or(i32::MAX))),
            "" | "item" => match item_arg(args)? {
                Item::Index(i) => Ok(X::value(XObj::ListRow(book, id, place(i, count)?))),
                Item::Name(_) => Err(VbError::type_mismatch()),
            },
            "add" => {
                let at = arg(args, 0, "position").filter(|v| !matches!(v, Value::Missing)).map(Value::to_i32).transpose()?;
                let made = self.run_on_table(book, id, "table.insertRow", at.map_or(json!({}), |n| json!({"position": n})))?;
                let at = made["position"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(1);
                Ok(X::value(XObj::ListRow(book, id, at.saturating_sub(1))))
            }
            "parent" => Ok(X::value(XObj::ListObject(book, id))),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn list_row_member(&mut self, book: usize, id: u32, i: u32, name: &str) -> Result<Value> {
        match name {
            "" | "range" => self.part(book, id, |_, t| {
                let r = t.data_range()?;
                let row = r.start.row.checked_add(i).filter(|row| *row <= r.end.row)?;
                Some(RangeRef::new(CellRef::new(row, r.start.col), CellRef::new(row, r.end.col)))
            }),
            "index" => Ok(Value::Long(i as i32 + 1)),
            "delete" => self.run_on_table(book, id, "table.deleteRow", json!({"position": i + 1})).map(|_| Value::Empty),
            "parent" => Ok(X::value(XObj::ListObject(book, id))),
            _ => Err(VbError::no_member(name)),
        }
    }
}
