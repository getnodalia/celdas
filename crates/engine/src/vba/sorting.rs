// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Worksheet.Sort`, `ListObject.Sort` and `AutoFilter.Sort`: keys gathered in `SortFields` and
//! put to work by `Apply`, the way Excel records a sort.
//!
//! Excel keeps the last sort of a sheet with the workbook; here it lasts for the run.

use celdas_core::{RangeRef, col_to_letters};
use celdas_model::Color;
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::app::object_of;
use super::colors::{Paint, vba_color};
use super::host::ExcelHost;
use super::objects::{RangeObj, SortId, SortOf, Span, X, XObj};

type Result<T> = std::result::Result<T, VbError>;

/// Excel's limit of sort levels.
const MAX_KEYS: usize = 64;

/// One key of a sort.
#[derive(Clone, Debug)]
pub(super) struct Field {
    key: RangeRef,
    /// xlSortOnValues 0, xlSortOnCellColor 1, xlSortOnFontColor 2.
    on: i32,
    desc: bool,
    list: Option<Vec<String>>,
    /// xlSortNormal 0, xlSortTextAsNumbers 1.
    option: i32,
    color: Option<Color>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct SortState {
    fields: Vec<Field>,
    range: Option<RangeRef>,
    /// xlGuess 0, xlYes 1, xlNo 2; `None` when the macro didn't say.
    header: Option<i32>,
    match_case: bool,
    /// Left to right: the keys are rows.
    by_rows: bool,
}

/// `CustomOrder`: the list as text, its entries separated by commas.
fn custom_list(v: &Value) -> Result<Option<Vec<String>>> {
    let text = match v {
        Value::Missing | Value::Empty | Value::Null => return Ok(None),
        // A number names one of Excel's stored lists, which this workbook doesn't have.
        Value::Int(_) | Value::Long(_) | Value::Double(_) => {
            return Err(VbError::app("Celdas sorts by a custom order given as text, such as \"Low,Medium,High\"."));
        }
        other => other.to_text()?,
    };
    let list: Vec<String> = text.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
    Ok((!list.is_empty()).then_some(list))
}

fn descending(v: Option<&Value>) -> Result<bool> {
    match v.filter(|v| !matches!(v, Value::Missing)).map(Value::to_i32).transpose()? {
        None | Some(1) => Ok(false),
        Some(2) => Ok(true),
        Some(_) => Err(VbError::invalid_call()),
    }
}

impl ExcelHost<'_> {
    fn sort_state(&mut self, id: &SortId) -> &mut SortState {
        self.sorts.entry(id.clone()).or_default()
    }

    fn sort_key(id: &SortId, v: Option<&Value>) -> Result<RangeRef> {
        match v.map(object_of) {
            Some(Some(XObj::Range(r))) if r.book == id.book && r.sheet == id.sheet => Ok(r.r),
            Some(Some(XObj::Range(_))) => {
                Err(VbError::app("The sort reference is not valid. Make sure that it's within the data you want to sort, on the same sheet."))
            }
            _ => Err(VbError::type_mismatch()),
        }
    }

    pub(super) fn sort_member(&mut self, id: &SortId, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "sortfields" if args.is_empty() => Ok(X::value(XObj::SortFields(id.clone()))),
            "sortfields" => self.sort_fields_member(id, "item", args),
            "setrange" => {
                let r = Self::sort_key(id, arg(args, 0, "rng"))?;
                self.sort_state(id).range = Some(r);
                Ok(Value::Empty)
            }
            "rng" => {
                let r = self.sort_range(id)?;
                Ok(self.range_obj(id.book, id.sheet.clone(), r, Span::Cells))
            }
            "header" => match assign {
                Some(v) => {
                    let n = v.to_i32()?;
                    if !(0..=2).contains(&n) {
                        return Err(VbError::invalid_call());
                    }
                    self.sort_state(id).header = Some(n);
                    Ok(Value::Empty)
                }
                None => {
                    let of = id.of;
                    Ok(Value::Long(self.sort_state(id).header.unwrap_or(if of == SortOf::Sheet { 2 } else { 1 })))
                }
            },
            "matchcase" => match assign {
                Some(v) => {
                    self.sort_state(id).match_case = v.to_bool()?;
                    Ok(Value::Empty)
                }
                None => Ok(Value::Bool(self.sort_state(id).match_case)),
            },
            "orientation" => match assign {
                Some(v) => {
                    // xlTopToBottom 1, xlLeftToRight 2.
                    self.sort_state(id).by_rows = v.to_i32()? == 2;
                    Ok(Value::Empty)
                }
                None => Ok(Value::Long(if self.sort_state(id).by_rows { 2 } else { 1 })),
            },
            // Only Chinese text sorts by strokes or by pinyin: the choice changes nothing here.
            "sortmethod" => Ok(assign.map_or(Value::Long(1), |_| Value::Empty)),
            "apply" => self.apply_sort(id),
            "parent" => Ok(X::value(XObj::Sheet(id.book, id.sheet.clone()))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// The cells the sort works on: what `SetRange` said, or the table's or filter's.
    fn sort_range(&mut self, id: &SortId) -> Result<RangeRef> {
        let own = match id.of {
            SortOf::Sheet => None,
            SortOf::Table(t) => {
                Some(self.table(id.book, t, |_, t| match t.totals_range() {
                    // The totals stay where they are.
                    Some(_) if t.range.end.row > t.range.start.row => {
                        RangeRef::new(t.range.start, celdas_core::CellRef::new(t.range.end.row - 1, t.range.end.col))
                    }
                    _ => t.range,
                })?)
            }
            SortOf::Filter => self.with_sheet(id.book, &id.sheet, |sh, _| sh.autofilter.as_ref().map(|f| f.range))?,
        };
        own.or(self.sort_state(id).range).ok_or_else(|| VbError::app("The sort has no range: call SetRange first."))
    }

    fn apply_sort(&mut self, id: &SortId) -> Result<Value> {
        let r = self.sort_range(id)?;
        let st = self.sort_state(id).clone();
        if st.fields.is_empty() {
            return Err(VbError::app("The sort has no keys: add one with SortFields.Add."));
        }
        let mut keys: Vec<Json> = Vec::new();
        for f in &st.fields {
            let inside = if st.by_rows {
                f.key.start.row.clamp(r.start.row, r.end.row) == f.key.start.row
            } else {
                f.key.start.col.clamp(r.start.col, r.end.col) == f.key.start.col
            };
            if !inside {
                return Err(VbError::app("The sort reference is not valid. Make sure that it's within the data you want to sort."));
            }
            let mut k = json!({"order": if f.desc { "desc" } else { "asc" }});
            if st.by_rows {
                k["row"] = json!(f.key.start.row + 1);
            } else {
                k["column"] = json!(col_to_letters(f.key.start.col));
            }
            if f.on != 0 {
                k["by"] = json!(if f.on == 1 { "cellColor" } else { "fontColor" });
                k["color"] = match f.color {
                    Some(Color::Rgb(v)) => json!(format!("#{v:06X}")),
                    _ => json!("auto"),
                };
            }
            if let Some(list) = &f.list {
                k["customList"] = json!(list);
            }
            keys.push(k);
        }
        let mut p = json!({
            "sheet": &*id.sheet, "range": r.a1(), "keys": keys, "matchCase": st.match_case,
            "orientation": if st.by_rows { "columns" } else { "rows" },
        });
        match (id.of, st.header) {
            (SortOf::Sheet, None | Some(2)) => p["header"] = json!(false),
            (SortOf::Sheet, Some(0)) => {}
            _ => p["header"] = json!(true),
        }
        self.run_value(id.book, "data.sort", p)
    }

    pub(super) fn sort_fields_member(&mut self, id: &SortId, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(self.sort_state(id).fields.len() as i32)),
            "clear" => {
                self.sort_state(id).fields.clear();
                Ok(Value::Empty)
            }
            // Add(Key, SortOn, Order, CustomOrder, DataOption); Add2 has SubField at the end.
            "add" | "add2" => {
                if arg(args, 5, "subfield").is_some_and(|v| !matches!(v, Value::Missing)) {
                    return Err(VbError::app("Celdas has no data types with fields to sort by."));
                }
                let key = Self::sort_key(id, arg(args, 0, "key"))?;
                let given = |i: usize, n: &str| arg(args, i, n).filter(|v| !matches!(v, Value::Missing));
                let on = given(1, "sorton").map(Value::to_i32).transpose()?.unwrap_or(0);
                if !(0..=2).contains(&on) {
                    return Err(VbError::app("Celdas doesn't sort by the icon of a cell."));
                }
                let desc = descending(given(2, "order"))?;
                let list = given(3, "customorder").map(custom_list).transpose()?.flatten();
                let option = given(4, "dataoption").map(Value::to_i32).transpose()?.unwrap_or(0);
                let fields = &mut self.sort_state(id).fields;
                if fields.len() >= MAX_KEYS {
                    return Err(VbError::app("A sort can have 64 levels at most."));
                }
                fields.push(Field { key, on, desc, list, option, color: None });
                Ok(X::value(XObj::SortField(id.clone(), fields.len() - 1)))
            }
            "" | "item" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let n = self.sort_state(id).fields.len();
                let i = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).filter(|i| *i < n).ok_or_else(VbError::subscript)?;
                Ok(X::value(XObj::SortField(id.clone(), i)))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn sort_field_list(&mut self, id: &SortId) -> Vec<Value> {
        (0..self.sort_state(id).fields.len()).map(|i| X::value(XObj::SortField(id.clone(), i))).collect()
    }

    pub(super) fn sort_field_member(&mut self, id: &SortId, i: usize, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let gone = || VbError::new(424, "Object required: the sort field is gone");
        if name == "delete" {
            let fields = &mut self.sort_state(id).fields;
            if i >= fields.len() {
                return Err(gone());
            }
            fields.remove(i);
            return Ok(Value::Empty);
        }
        if name == "modifykey" {
            let key = Self::sort_key(id, arg(args, 0, "key"))?;
            self.sort_state(id).fields.get_mut(i).ok_or_else(gone)?.key = key;
            return Ok(Value::Empty);
        }
        let f = self.sort_state(id).fields.get_mut(i).ok_or_else(gone)?;
        match (name, assign) {
            ("key", None) => {
                let r = f.key;
                Ok(self.range_obj(id.book, id.sheet.clone(), r, Span::Cells))
            }
            ("order", None) => Ok(Value::Long(if f.desc { 2 } else { 1 })),
            ("order", Some(v)) => {
                f.desc = descending(Some(&v))?;
                Ok(Value::Empty)
            }
            ("sorton", None) => Ok(Value::Long(f.on)),
            ("sorton", Some(v)) => {
                f.on = Some(v.to_i32()?).filter(|n| (0..=2).contains(n)).ok_or_else(|| VbError::app("Celdas doesn't sort by the icon of a cell."))?;
                Ok(Value::Empty)
            }
            ("customorder", None) => Ok(Value::string(f.list.as_ref().map(|l| l.join(",")).unwrap_or_default())),
            ("customorder", Some(v)) => {
                f.list = custom_list(&v)?;
                Ok(Value::Empty)
            }
            ("dataoption", None) => Ok(Value::Long(f.option)),
            ("dataoption", Some(v)) => {
                f.option = v.to_i32()?;
                Ok(Value::Empty)
            }
            ("sortonvalue", None) => Ok(X::value(XObj::SortOnValue(id.clone(), i))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `SortField.SortOnValue`: the colour that goes on top.
    pub(super) fn sort_on_value(&mut self, id: &SortId, i: usize, name: &str, assign: Option<Value>) -> Result<Value> {
        if !matches!(name, "color" | "colorindex") {
            return Err(VbError::no_member(name));
        }
        let theme = self.theme(id.book)?;
        let f = self.sort_state(id).fields.get_mut(i).ok_or_else(VbError::subscript)?;
        match assign {
            Some(v) => {
                let Paint::Fixed(c) = Paint::read(name, &v)? else { return Err(VbError::invalid_call()) };
                f.color = Some(c);
                Ok(Value::Empty)
            }
            None => Ok(vba_color(f.color.unwrap_or_default(), &theme, 0)),
        }
    }

    /// `Range.Sort(Key1, Order1, Key2, Type, Order2, Key3, Order3, Header, OrderCustom, MatchCase, Orientation)`.
    pub(super) fn range_sort(&mut self, r: &RangeObj, args: &[CallArg]) -> Result<Value> {
        let given = |i: usize, n: &str| arg(args, i, n).filter(|v| !matches!(v, Value::Missing));
        let by_rows = given(10, "orientation").map(Value::to_i32).transpose()?.unwrap_or(1) == 2;
        let mut keys = Vec::new();
        for (n, (key_at, order_at)) in [(0, 1), (2, 4), (5, 6)].into_iter().enumerate() {
            let Some(k) = given(key_at, &format!("key{}", n + 1)) else { continue };
            let at = match object_of(k) {
                Some(XObj::Range(k)) => k.r.start,
                // A key can be the name of a range.
                _ => self.range_from_args(r.book, &r.sheet, &[CallArg { name: None, value: k.clone() }])?.r.start,
            };
            let order = if descending(given(order_at, &format!("order{}", n + 1)))? { "desc" } else { "asc" };
            keys.push(if by_rows { json!({"row": at.row + 1, "order": order}) } else { json!({"column": col_to_letters(at.col), "order": order}) });
        }
        if keys.is_empty() {
            // Without a key the first column (or row) decides.
            let at = r.r.start;
            keys.push(if by_rows { json!({"row": at.row + 1}) } else { json!({"column": col_to_letters(at.col)}) });
        }
        let case = given(9, "matchcase").map(Value::to_bool).transpose()?.unwrap_or(false);
        let mut p = json!({
            "sheet": &*r.sheet, "range": r.r.a1(), "keys": keys, "matchCase": case, "orientation": if by_rows { "columns" } else { "rows" },
        });
        // xlGuess (0) lets the command see whether the first row is a header; xlNo is the default.
        let header = given(7, "header").map(Value::to_i32).transpose()?.unwrap_or(2);
        if header != 0 {
            p["header"] = json!(header == 1);
        }
        self.run_value(r.book, "data.sort", p)
    }
}
