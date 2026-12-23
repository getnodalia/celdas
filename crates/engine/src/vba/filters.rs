// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Range.AutoFilter` with its criteria, the `AutoFilter` object and `Range.SpecialCells`.

use std::collections::BTreeMap;
use std::rc::Rc;

use celdas_core::date::datetime_from_serial;
use celdas_core::{CellRef, DateSystem, RangeRef, Value as Cv};
use celdas_model::{Color, DATE_PERIODS, FilterCriterion, Sheet, Theme};
use celdas_vba::{CallArg, VArray, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::app::object_of;
use super::areas::MAX_AREAS;
use super::colors::{color_of, vba_color};
use super::host::{ExcelHost, array_rows};
use super::objects::{RangeObj, SortId, SortOf, Span, X, XObj};

type Result<T> = std::result::Result<T, VbError>;

/// What `SpecialCells` says when it finds nothing.
pub(super) const NO_CELLS: &str = "No cells were found.";
/// The largest block `SpecialCells` looks for blank cells in.
const MAX_BLANK_SEARCH: u64 = 20_000_000;

/// A criterion as text, with dates as the numbers the cells hold.
fn criterion_text(v: &Value) -> Result<String> {
    match v {
        Value::Date(_) => Ok(v.to_f64()?.to_string()),
        _ => v.to_text(),
    }
}

/// `">=10"` as its operator and what it compares with; text alone is `=`.
fn comparison(text: &str) -> (&'static str, String) {
    for op in ["<>", ">=", "<=", ">", "<", "="] {
        if let Some(rest) = text.strip_prefix(op) {
            return (op, rest.to_string());
        }
    }
    ("=", text.to_string())
}

fn failed() -> VbError {
    VbError::app("AutoFilter method of Range class failed")
}

/// The items of an array, or the only one.
fn items(v: &Value) -> Vec<Value> {
    array_rows(v).map_or_else(|| vec![v.clone()], |rows| rows.into_iter().flatten().collect())
}

/// `Criteria1:=Array("Norte", "=")` with `xlFilterValues`.
fn listed(list: &Value) -> Result<Json> {
    let mut values = Vec::new();
    let mut blanks = false;
    for v in &items(list) {
        let text = v.to_text()?;
        match text.strip_prefix('=').unwrap_or(&text) {
            "" => blanks = true,
            t => values.push(t.to_string()),
        }
    }
    Ok(json!({"values": values, "blanks": blanks}))
}

/// `Criteria2:=Array(1, "3/15/2026", 0, "1/1/2024")` with `xlFilterValues`: how much of each date
/// counts (0 the year, 1 the month… 5 the second) and the date, written as month/day/year.
fn date_groups(list: &Value) -> Result<Vec<String>> {
    let items = items(list);
    let pairs = items.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return Err(failed());
    }
    let group = |pair: &[Value]| -> Result<String> {
        let [level, date] = pair else { return Err(failed()) };
        let level = usize::try_from(level.to_i32()?).ok().filter(|l| *l < 6).ok_or_else(failed)?;
        let parts = match date {
            Value::Date(_) => {
                let d = datetime_from_serial(DateSystem::D1900, date.to_f64()?).ok_or_else(failed)?;
                vec![u32::try_from(d.year).map_err(|_| failed())?, d.month, d.day, d.hour, d.minute, d.second]
            }
            _ => {
                let text = date.to_text()?;
                let n: Vec<u32> = text.split(['/', ' ', ':']).map(str::parse).collect::<std::result::Result<_, _>>().map_err(|_| failed())?;
                let [month, day, year, time @ ..] = n.as_slice() else { return Err(failed()) };
                [*year, *month, *day].into_iter().chain((0..3).map(|i| time.get(i).copied().unwrap_or(0))).collect()
            }
        };
        let text = |i: usize, sep: &str| parts.get(i).filter(|_| i <= level).map_or_else(String::new, |n| format!("{sep}{n}"));
        Ok([text(0, ""), text(1, "-"), text(2, "-"), text(3, " "), text(4, ":"), text(5, ":")].concat())
    };
    pairs.map(group).collect()
}

/// What a filter shows, as `data.filterBy` takes it: `Criteria1`, `Operator` and `Criteria2`.
fn criterion(first: Option<&Value>, operator: i32, second: Option<&Value>) -> Result<Json> {
    let color = |v: Option<&Value>| -> Result<String> {
        let n = v.ok_or_else(VbError::invalid_call)?.to_f64()? as i64;
        Ok(match color_of(n) {
            Color::Rgb(rgb) => format!("#{rgb:06X}"),
            _ => "auto".into(),
        })
    };
    Ok(match (operator, first) {
        (12, _) => json!({"fillColor": "auto"}),
        (13, _) => json!({"fontColor": "auto"}),
        (7, first) if second.is_some() => {
            let mut p = first.map_or_else(|| Ok(json!({"values": [], "blanks": false})), listed)?;
            p["dates"] = json!(second.map(date_groups).transpose()?);
            p
        }
        (_, None) => json!({"clear": true}),
        (1 | 2, Some(first)) => {
            let first = comparison(&criterion_text(first)?);
            match second {
                None if first == ("=", String::new()) => json!({"values": [], "blanks": true}),
                None => json!({"custom": {"op": first.0, "value": first.1}}),
                Some(second) => {
                    let second = comparison(&criterion_text(second)?);
                    json!({"custom": {"op": first.0, "value": first.1, "op2": second.0, "value2": second.1, "and": operator == 1}})
                }
            }
        }
        (3..=6, Some(first)) => {
            let count = first.to_i32()?;
            if !(1..=500).contains(&count) {
                return Err(VbError::app("AutoFilter method of Range class failed"));
            }
            json!({"top": {"count": count, "bottom": matches!(operator, 4 | 6), "percent": matches!(operator, 5 | 6)}})
        }
        (7, Some(first)) => listed(first)?,
        (8, first) => json!({"fillColor": color(first)?}),
        (9, first) => json!({"fontColor": color(first)?}),
        (11, Some(first)) => match first.to_i32()? {
            33 => json!({"aboveAverage": true}),
            34 => json!({"aboveAverage": false}),
            n => {
                let period = usize::try_from(n).ok().and_then(|n| DATE_PERIODS.get(n.checked_sub(1)?)).ok_or_else(failed)?;
                json!({"period": period})
            }
        },
        (10, Some(first)) => {
            let Some(XObj::Icon(set, i)) = object_of(first) else { return Err(failed()) };
            json!({"icon": {"set": super::rules::icon_set_name(set), "id": i}})
        }
        _ => return Err(VbError::app("AutoFilter method of Range class failed: Celdas doesn't have that Operator.")),
    })
}

/// `Criteria1`, `Operator` and `Criteria2` of what a column shows.
fn described(c: &FilterCriterion, theme: &Theme) -> (Option<Value>, i32, Option<Value>) {
    let array = |items| Value::array(VArray::from_vec(items, 1));
    let list = |values: &[String], blanks: bool| {
        let items = values.iter().map(|v| format!("={v}")).chain(blanks.then(|| "=".to_string())).map(Value::string).collect();
        Some(array(items)).filter(|_| blanks || !values.is_empty())
    };
    match c {
        FilterCriterion::Values { values, blanks } if values.len() + usize::from(*blanks) <= 1 => {
            (Some(Value::string(format!("={}", values.first().map_or("", String::as_str)))), 0, None)
        }
        FilterCriterion::Values { values, blanks } => (list(values, *blanks), 7, None),
        FilterCriterion::Dates { groups, values, blanks } => {
            let part = |g: &[u32], i: usize, blank: u32| g.get(i).copied().unwrap_or(blank);
            let date = |g: &[u32]| {
                let time = if g.len() > 3 { format!(" {}:{}:{}", part(g, 3, 0), part(g, 4, 0), part(g, 5, 0)) } else { String::new() };
                format!("{}/{}/{}{time}", part(g, 1, 1), part(g, 2, 1), part(g, 0, 1900))
            };
            let pairs = groups.iter().flat_map(|g| [Value::Long(g.len().saturating_sub(1) as i32), Value::string(date(g))]).collect();
            (list(values, *blanks), 7, Some(array(pairs)))
        }
        FilterCriterion::Custom { a, b, and } => {
            let text = |(op, v): &(String, String)| Value::string(format!("{op}{v}"));
            (
                Some(text(a)),
                if b.is_none() {
                    0
                } else if *and {
                    1
                } else {
                    2
                },
                b.as_ref().map(text),
            )
        }
        FilterCriterion::Top10 { bottom, percent, count } => {
            (Some(Value::string(count.to_string())), 3 + i32::from(*bottom) + 2 * i32::from(*percent), None)
        }
        FilterCriterion::AboveAverage(above) => (Some(Value::Long(if *above { 33 } else { 34 })), 11, None),
        FilterCriterion::Period(p) => (DATE_PERIODS.iter().position(|x| x == p).map(|i| Value::Long(i as i32 + 1)), 11, None),
        FilterCriterion::FillColor(c) => (Some(vba_color(*c, theme, 0)), 8, None),
        FilterCriterion::FontColor(c) => (Some(vba_color(*c, theme, 0)), 9, None),
        FilterCriterion::Icon { set, id } => (super::rules::icon_of(set, *id), 10, None),
    }
}

/// The runs of `first..=last` that `hidden` (in order) leaves out.
fn shown(first: u32, last: u32, hidden: impl Iterator<Item = u32>) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    let mut from = first;
    for h in hidden {
        if h > from {
            out.push((from, h - 1));
        }
        from = h.saturating_add(1);
    }
    if from <= last {
        out.push((from, last));
    }
    out
}

/// The blocks that cover `cells`: runs along each row, joined to the same run of the row above.
fn blocks_of(cells: impl Iterator<Item = CellRef>) -> Option<Vec<RangeRef>> {
    let mut rows: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for c in cells {
        rows.entry(c.row).or_default().push(c.col);
    }
    let mut out: Vec<RangeRef> = Vec::new();
    // The blocks that reach the row before: (first column, last column) → place in `out`.
    let mut open: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    let mut before = None;
    for (row, mut cols) in rows {
        cols.sort_unstable();
        let above = if before == row.checked_sub(1) { std::mem::take(&mut open) } else { BTreeMap::new() };
        open.clear();
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for c in cols {
            match runs.last_mut() {
                Some((_, end)) if *end + 1 == c => *end = c,
                _ => runs.push((c, c)),
            }
        }
        for run in runs {
            let i = match above.get(&run) {
                Some(i) => *i,
                None => {
                    out.push(RangeRef::new(CellRef::new(row, run.0), CellRef::new(row, run.1)));
                    out.len() - 1
                }
            };
            if let Some(r) = out.get_mut(i) {
                r.end.row = row;
            }
            open.insert(run, i);
        }
        if out.len() > MAX_AREAS {
            return None;
        }
        before = Some(row);
    }
    Some(out)
}

/// Whether the filter of `sh` is the one of the table over `range`.
fn is_filter_of(sh: &Sheet, range: RangeRef) -> bool {
    sh.autofilter.as_ref().is_some_and(|af| range.contains_range(&af.range))
}

impl ExcelHost<'_> {
    /// The cells `Range.AutoFilter` filters: the filter that is there, the table, the region
    /// around one cell, the list under a row of headers, or the range itself.
    fn filter_range(&mut self, r: &RangeObj) -> Result<RangeRef> {
        self.flush()?;
        let area = r.r;
        self.with_sheet(r.book, &r.sheet, |sh, _| {
            if let Some(af) = sh.autofilter.as_ref().filter(|af| af.range.intersects(&area)) {
                return af.range;
            }
            if let Some(t) = sh.table_at(area.start) {
                return t.data_range().map_or(t.range, |d| RangeRef::new(t.range.start, d.end));
            }
            if area.is_single() {
                return crate::selection::current_region(sh, area.start);
            }
            if area.height() == 1 {
                let end = crate::selection::current_region(sh, area.start).end.row.max(area.end.row);
                return RangeRef::new(area.start, CellRef::new(end, area.end.col));
            }
            let used = sh.used_range().unwrap_or(RangeRef::cell(area.start)).union(&RangeRef::cell(area.start));
            area.intersection(&used).unwrap_or(area)
        })
    }

    /// `Range.AutoFilter(Field, Criteria1, Operator, Criteria2, VisibleDropDown)`.
    pub(super) fn auto_filter(&mut self, r: &RangeObj, args: &[CallArg]) -> Result<Value> {
        let args = self.plain_args(args)?;
        let given = |i: usize, name: &str| arg(&args, i, name).filter(|v| !matches!(v, Value::Missing | Value::Empty));
        let Some(field) = given(0, "field") else {
            let at = r.r.start;
            let table = self.with_sheet(r.book, &r.sheet, |sh, _| sh.table_at(at).is_some_and(|t| is_filter_of(sh, t.range)))?;
            // Turning a table's filter off shows its rows again.
            if table {
                self.run(r.book, "data.clearFilter", json!({"sheet": &*r.sheet}))?;
            }
            self.simple(r, "data.filter")?;
            return Ok(Value::Bool(true));
        };
        let field = field.to_i32()?;
        let operator = given(2, "operator").map(Value::to_i32).transpose()?.unwrap_or(1);
        let mut p = criterion(given(1, "criteria1"), operator, given(3, "criteria2"))?;
        let range = self.filter_range(r)?;
        if field < 1 || i64::from(field) > i64::from(range.width()) {
            return Err(VbError::app("AutoFilter method of Range class failed"));
        }
        p["sheet"] = json!(&*r.sheet);
        p["range"] = json!(range.a1());
        p["field"] = json!(field);
        self.run(r.book, "data.filterBy", p)?;
        Ok(Value::Bool(true))
    }

    /// Whether a filter hides rows of the sheet now (of its table `table`, when there is one).
    fn is_filtering(&mut self, book: usize, sheet: &str, table: Option<u32>) -> Result<bool> {
        self.with_sheet(book, sheet, |sh, _| {
            let mine = |id: u32| sh.tables.iter().any(|t| t.id == id && is_filter_of(sh, t.range));
            sh.autofilter.as_ref().is_some_and(|af| !af.criteria.is_empty()) && table.is_none_or(mine)
        })
    }

    pub(super) fn show_all_data(&mut self, book: usize, sheet: &Rc<str>, table: Option<u32>) -> Result<bool> {
        let on = self.is_filtering(book, sheet, table)?;
        if on {
            self.run(book, "data.clearFilter", json!({"sheet": &**sheet}))?;
        }
        Ok(on)
    }

    /// `Worksheet.AutoFilter`: the sheet's filter, or Nothing.
    pub(super) fn sheet_filter(&mut self, book: usize, sheet: &Rc<str>) -> Result<Option<RangeRef>> {
        self.with_sheet(book, sheet, |sh, _| {
            let of_a_table = sh.tables.iter().any(|t| is_filter_of(sh, t.range));
            sh.autofilter.as_ref().filter(|_| !of_a_table).map(|af| af.range)
        })
    }

    /// The members of a sheet about its filter, or `None` when `name` is not one of them.
    pub(super) fn sheet_filter_member(&mut self, book: usize, sheet: &Rc<str>, name: &str, assign: Option<&Value>) -> Result<Option<Value>> {
        Ok(Some(match name {
            "autofilter" => {
                let on = self.sheet_filter(book, sheet)?.is_some();
                if on { X::value(XObj::AutoFilter(book, sheet.clone(), None)) } else { Value::nothing() }
            }
            "autofiltermode" => {
                let filter = self.sheet_filter(book, sheet)?;
                match assign {
                    None => Value::Bool(filter.is_some()),
                    // A macro can only turn it off: `Range.AutoFilter` turns it on.
                    Some(v) if v.to_bool()? => return Err(VbError::app("Unable to set the AutoFilterMode property of the Worksheet class")),
                    Some(_) => {
                        if let Some(r) = filter {
                            self.run(book, "data.filter", json!({"sheet": &**sheet, "range": r.a1()}))?;
                        }
                        Value::Empty
                    }
                }
            }
            "filtermode" => Value::Bool(self.is_filtering(book, sheet, None)?),
            "showalldata" => {
                if !self.show_all_data(book, sheet, None)? {
                    return Err(VbError::app("ShowAllData method of Worksheet class failed"));
                }
                Value::Empty
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn auto_filter_member(&mut self, book: usize, sheet: &Rc<str>, table: Option<u32>, name: &str) -> Result<Value> {
        match name {
            "range" => {
                let r = match table {
                    Some(id) => Some(self.table(book, id, |_, t| t.data_range().map_or(t.range, |d| RangeRef::new(t.range.start, d.end)))?),
                    None => self.sheet_filter(book, sheet)?,
                };
                Ok(r.map_or(Value::nothing(), |r| self.range_obj(book, sheet.clone(), r, Span::Cells)))
            }
            "filtermode" => Ok(Value::Bool(self.is_filtering(book, sheet, table)?)),
            "showalldata" => self.show_all_data(book, sheet, table).map(|_| Value::Empty),
            "sort" => {
                let of = table.map_or(SortOf::Filter, SortOf::Table);
                Ok(X::value(XObj::Sort(SortId { book, sheet: sheet.clone(), of })))
            }
            "filters" => Ok(X::value(XObj::Filters(book, sheet.clone(), table))),
            "applyfilter" => self.run_value(book, "data.reapply", json!({"sheet": &**sheet})),
            "parent" => Ok(X::value(table.map_or_else(|| XObj::Sheet(book, sheet.clone()), |id| XObj::ListObject(book, id)))),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn filters_member(&mut self, book: usize, sheet: &Rc<str>, table: Option<u32>, name: &str, args: &[CallArg]) -> Result<Value> {
        let parent = X::value(XObj::AutoFilter(book, sheet.clone(), table));
        let columns = self.with_sheet(book, sheet, |sh, _| sh.autofilter.as_ref().map_or(0, |af| af.range.width()))?;
        match name {
            "count" => Ok(Value::Long(i32::try_from(columns).unwrap_or(i32::MAX))),
            "parent" => Ok(parent),
            "" | "item" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let i = u32::try_from(i).ok().and_then(|i| i.checked_sub(1)).filter(|i| *i < columns).ok_or_else(VbError::subscript)?;
                Ok(X::value(XObj::Filter(book, sheet.clone(), table, i)))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `AutoFilter.Filters(1).Criteria1`: what a column shows, as `Range.AutoFilter` would take it.
    pub(super) fn filter_member(&mut self, book: usize, sheet: &Rc<str>, table: Option<u32>, column: u32, name: &str) -> Result<Value> {
        let on = self.with_sheet(book, sheet, |sh, wb| {
            let af = sh.autofilter.as_ref()?;
            af.criteria.iter().find(|(o, _)| *o == column).map(|(_, c)| described(c, &wb.theme))
        })?;
        match name {
            "on" => return Ok(Value::Bool(on.is_some())),
            "parent" => return Ok(X::value(XObj::AutoFilter(book, sheet.clone(), table))),
            "criteria1" | "criteria2" | "operator" | "count" => {}
            _ => return Err(VbError::no_member(name)),
        }
        let Some((first, operator, second)) = on else {
            return if matches!(name, "operator" | "count") { Ok(Value::Long(0)) } else { Err(VbError::app("The column has no filter.")) };
        };
        match name {
            "operator" => Ok(Value::Long(operator)),
            "count" => Ok(Value::Long(if second.is_some() { 2 } else { 1 })),
            "criteria1" => first.ok_or_else(|| VbError::app("The filter has no first condition.")),
            _ => second.ok_or_else(|| VbError::app("The filter has no second condition.")),
        }
    }

    /// `Range.SpecialCells(Type, Value)`: the visible, blank, constant or formula cells, or the
    /// last one in use. From one cell it looks at the whole sheet.
    pub(super) fn special_cells(&mut self, r: &RangeObj, args: &[CallArg]) -> Result<Value> {
        let kind = arg(args, 0, "type").ok_or_else(VbError::invalid_call)?.to_i32()?;
        let kinds = arg(args, 1, "value").map(Value::to_i32).transpose()?.unwrap_or(23);
        self.flush()?;
        let asked = r.r;
        let found = self.with_sheet(r.book, &r.sheet, |sh, _| {
            let used = sh.used_range().unwrap_or_default();
            let area = if asked.is_single() { used } else { asked };
            let inside = area.intersection(&used);
            let wanted = |formula: bool, v: &Cv| {
                formula == (kind == -4123)
                    && match v {
                        Cv::Number(_) => kinds & 1 != 0,
                        Cv::Text(_) => kinds & 2 != 0,
                        Cv::Bool(_) => kinds & 4 != 0,
                        Cv::Error(_) => kinds & 16 != 0,
                        // A formula without a result yet, or an array's.
                        _ => formula,
                    }
            };
            match kind {
                12 => {
                    let rows =
                        shown(area.start.row, area.end.row, sh.rows.range(area.start.row..=area.end.row).filter(|(_, l)| l.hidden).map(|(i, _)| *i));
                    let cols =
                        shown(area.start.col, area.end.col, sh.cols.range(area.start.col..=area.end.col).filter(|(_, l)| l.hidden).map(|(i, _)| *i));
                    if rows.len().saturating_mul(cols.len()) > MAX_AREAS {
                        return Err(VbError::new(7, "Out of memory"));
                    }
                    let block = |r: &(u32, u32), c: &(u32, u32)| RangeRef::new(CellRef::new(r.0, c.0), CellRef::new(r.1, c.1));
                    Ok(rows.iter().flat_map(|r| cols.iter().map(move |c| block(r, c))).collect())
                }
                11 => Ok(vec![RangeRef::cell(used.end)]),
                4 => {
                    let Some(area) = inside else { return Ok(Vec::new()) };
                    if area.count() > MAX_BLANK_SEARCH {
                        return Err(VbError::new(7, "Out of memory"));
                    }
                    let full: std::collections::HashSet<CellRef> =
                        sh.cells.iter_range(area).filter(|(_, c)| c.has_content()).map(|(c, _)| c).collect();
                    blocks_of(area.iter().filter(|c| !full.contains(c))).ok_or_else(|| VbError::new(7, "Out of memory"))
                }
                2 | -4123 => {
                    let Some(area) = inside else { return Ok(Vec::new()) };
                    let cells = sh.cells.iter_range(area).filter(|(_, c)| c.has_content() && wanted(c.formula.is_some(), &c.value)).map(|(c, _)| c);
                    blocks_of(cells).ok_or_else(|| VbError::new(7, "Out of memory"))
                }
                _ => Err(VbError::app("Unable to get the SpecialCells property of the Range class")),
            }
        })??;
        let found = r.with_areas(found).map(|r| RangeObj { span: Span::Cells, ..r });
        found.map(|r| X::value(XObj::Range(r))).ok_or_else(|| VbError::app(NO_CELLS))
    }
}
