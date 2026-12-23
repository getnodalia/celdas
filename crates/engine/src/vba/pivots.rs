// SPDX-License-Identifier: MIT OR Apache-2.0
//! PivotTables for a macro: `PivotCaches`, `PivotTables`, their fields and their items.

use std::rc::Rc;

use celdas_core::{CellRef, RangeRef};
use celdas_model::{PivotDataCell, PivotField, PivotLayout, PivotTable, Workbook};
use celdas_vba::{CallArg, VArray, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::app::{Item, item_arg, object_of};
use super::host::{ExcelHost, engine_err, text_arg};
use super::objects::{PivotKey, PivotSet, RangeObj, Span, X, XObj};
use crate::pivot as pv;

type Result<T> = std::result::Result<T, VbError>;

/// The most items of a field a macro goes through.
const MAX_ITEMS: usize = 100_000;

/// What a macro finds in the settings Celdas keeps at one value, because they would change what
/// the report shows and it has no other way to draw it.
const FIXED: [(&str, Fixed); 13] = [
    ("displayerrorstring", Fixed::Is(false)),
    ("errorstring", Fixed::Text("")),
    ("displaynullstring", Fixed::Is(true)),
    ("nullstring", Fixed::Text("")),
    ("mergelabels", Fixed::Is(false)),
    ("pagefieldwrapcount", Fixed::Number(0)),
    ("printtitles", Fixed::Is(false)),
    ("repeatitemsoneachprintedpage", Fixed::Is(true)),
    ("ingriddropzones", Fixed::Is(false)),
    ("viewcalculatedmembers", Fixed::Is(true)),
    ("calculatedmembersinfilters", Fixed::Is(false)),
    ("visualtotals", Fixed::Is(true)),
    ("allowmultiplefilters", Fixed::Is(false)),
];

/// Settings of how the report is edited or saved: they change nothing in it, so a macro reads
/// back what it wrote.
const REMEMBERED: [(&str, Fixed); 29] = [
    ("hasautoformat", Fixed::Is(true)),
    ("preserveformatting", Fixed::Is(true)),
    ("savedata", Fixed::Is(true)),
    ("manualupdate", Fixed::Is(false)),
    ("pagefieldorder", Fixed::Number(2)),
    ("showvaluesrow", Fixed::Is(false)),
    ("compactrowindent", Fixed::Number(1)),
    ("showdrillindicators", Fixed::Is(true)),
    ("printdrillindicators", Fixed::Is(false)),
    ("displaycontexttooltips", Fixed::Is(true)),
    ("displaymemberpropertytooltips", Fixed::Is(false)),
    ("displayemptyrow", Fixed::Is(false)),
    ("displayemptycolumn", Fixed::Is(false)),
    ("displayimmediateitems", Fixed::Is(true)),
    ("enablewizard", Fixed::Is(true)),
    ("enablefieldlist", Fixed::Is(true)),
    ("enablefielddialog", Fixed::Is(true)),
    ("enabledatavalueediting", Fixed::Is(false)),
    ("enablewriteback", Fixed::Is(false)),
    ("fieldlistsortascending", Fixed::Is(false)),
    ("sortusingcustomlists", Fixed::Is(true)),
    ("subtotalhiddenpageitems", Fixed::Is(false)),
    ("totalsannotation", Fixed::Is(false)),
    ("showpagemultipleitemlabel", Fixed::Is(true)),
    ("showtablestylerowheaders", Fixed::Is(true)),
    ("showtablestylecolumnheaders", Fixed::Is(true)),
    ("alternativetext", Fixed::Text("")),
    ("summary", Fixed::Text("")),
    ("tag", Fixed::Text("")),
];

#[derive(Clone, Copy)]
enum Fixed {
    Is(bool),
    Number(i32),
    Text(&'static str),
}

impl Fixed {
    fn value(self) -> Value {
        match self {
            Fixed::Is(b) => Value::Bool(b),
            Fixed::Number(n) => Value::Long(n),
            Fixed::Text(t) => Value::str(t),
        }
    }

    fn is(self, v: &Value) -> bool {
        match self {
            Fixed::Is(b) => v.to_bool().is_ok_and(|x| x == b),
            Fixed::Number(n) => v.to_i32().is_ok_and(|x| x == n),
            Fixed::Text(t) => v.to_text().is_ok_and(|x| x == t),
        }
    }
}

/// `XlConsolidationFunction` and the name the commands have for each.
const FUNCTIONS: [(i32, &str); 12] = [
    (-4157, "sum"),
    (-4112, "count"),
    (-4106, "average"),
    (-4136, "max"),
    (-4139, "min"),
    (-4149, "product"),
    (-4113, "countNumbers"),
    (-4155, "stdDev"),
    (-4156, "stdDevP"),
    (-4164, "var"),
    (-4165, "varP"),
    (11, "distinctCount"),
];

/// `XlPivotFieldCalculation` and the name the commands have for each.
const SHOW_AS: [(i32, &str); 6] =
    [(-4143, "normal"), (5, "runningTotal"), (6, "percentOfRowTotal"), (7, "percentOfColumnTotal"), (8, "percentOfGrandTotal"), (15, "rank")];

/// `XlSortOrder` and the name `pivot.sort` has for each.
const ORDERS: [(i32, &str); 3] = [(1, "asc"), (2, "desc"), (-4135, "none")];

fn name_of(list: &[(i32, &'static str)], v: &Value, what: &str) -> Result<&'static str> {
    let n = v.to_i32()?;
    let found = list.iter().find(|(k, _)| *k == n).map(|(_, name)| *name);
    found.ok_or_else(|| VbError::app(format!("Celdas doesn't have this {what} for a PivotTable ({n}).")))
}

fn number_of(list: &[(i32, &str)], name: &Json) -> Value {
    Value::Long(list.iter().find(|(_, n)| Some(*n) == name.as_str()).map_or(0, |(k, _)| *k))
}

fn cannot(verb: &str, property: &str, class: &str) -> VbError {
    VbError::app(format!("Unable to {verb} the {property} property of the {class} class"))
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn on_axis<'a>(pt: &'a PivotTable, field: &str) -> Option<&'a PivotField> {
    pt.rows.iter().chain(&pt.columns).find(|f| same(&f.source_col, field))
}

/// The report filters: the filters whose field is not in the rows or the columns.
fn pages(pt: &PivotTable) -> impl Iterator<Item = &str> {
    pt.filters.iter().map(|f| f.source_col.as_str()).filter(|f| on_axis(pt, f).is_none())
}

/// The area a source field is in (not counting Values) and its place there, from 0.
fn area_of(pt: &PivotTable, field: &str) -> Option<(&'static str, usize)> {
    let at = |list: &[PivotField]| list.iter().position(|f| same(&f.source_col, field));
    at(&pt.rows)
        .map(|i| ("rows", i))
        .or_else(|| at(&pt.columns).map(|i| ("columns", i)))
        .or_else(|| pages(pt).position(|f| same(f, field)).map(|i| ("filters", i)))
}

/// Σ Values shows only with two value fields or more.
fn has_values_field(pt: &PivotTable) -> bool {
    pt.values.len() > 1
}

fn is_values_name(name: &str) -> bool {
    ["Data", "Values", "Σ Values"].iter().any(|n| same(n, name))
}

/// The report below its filters (`TableRange1`).
fn body(pt: &PivotTable) -> Option<RangeRef> {
    let r = pt.last_range?;
    let above = match u32::try_from(pages(pt).count()).ok()? {
        0 => 0,
        n => n.saturating_add(1),
    };
    let top = r.start.row.saturating_add(above).min(r.end.row);
    Some(RangeRef::new(CellRef::new(top, r.start.col), r.end))
}

/// The block around the value cells `cells` picks.
fn around(pt: &PivotTable, cells: &[PivotDataCell], pick: impl Fn(&PivotDataCell) -> bool) -> Option<RangeRef> {
    let r = pt.last_range?;
    let mut found: Option<RangeRef> = None;
    for c in cells.iter().filter(|c| pick(c)) {
        let at = CellRef::new(r.start.row.saturating_add(c.row), r.start.col.saturating_add(c.col));
        found = Some(match found {
            None => RangeRef::cell(at),
            Some(f) => RangeRef::new(
                CellRef::new(f.start.row.min(at.row), f.start.col.min(at.col)),
                CellRef::new(f.end.row.max(at.row), f.end.col.max(at.col)),
            ),
        });
    }
    found
}

/// Whether the part of a reference after the sheet is written in R1C1: `R1C1:R9C5`, `C1:C5`.
fn is_r1c1(body: &str) -> bool {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let cell = |t: &str| t.split_once('C').is_some_and(|(r, c)| r.strip_prefix('R').is_some_and(digits) && digits(c));
    let line = |t: &str, k: char| t.strip_prefix(k).is_some_and(digits);
    let t = body.trim().to_ascii_uppercase();
    match t.split_once(':') {
        Some((a, b)) => (cell(a) && cell(b)) || ['R', 'C'].iter().any(|k| line(a, *k) && line(b, *k)),
        None => cell(&t),
    }
}

/// A reference a macro wrote as text, in A1 and without what names this workbook.
fn reference(text: &str) -> Result<String> {
    let t = text.trim().trim_start_matches('=');
    let Some((sheet, body)) = t.rsplit_once('!') else {
        return if is_r1c1(t) {
            Ok(super::r1c1::to_a1(&format!("={t}"), CellRef::default())?.trim_start_matches('=').to_string())
        } else {
            Ok(t.to_string())
        };
    };
    // `[Book1.xlsx]Sheet1`, `'[Book 1.xlsx]Sheet 1'`.
    let sheet = match sheet.split_once(']') {
        Some((book, rest)) if book.starts_with('\'') => format!("'{rest}"),
        Some((_, rest)) => rest.to_string(),
        None => sheet.to_string(),
    };
    let body = if is_r1c1(body) { super::r1c1::to_a1(&format!("={body}"), CellRef::default())? } else { body.to_string() };
    Ok(format!("{sheet}!{}", body.trim_start_matches('=')))
}

/// The text `SourceData` gives: a reference in R1C1, or the name of a table.
fn source_text(source: &str) -> String {
    let Some((sheet, body)) = source.rsplit_once('!') else { return source.to_string() };
    let Some(r) = RangeRef::parse(body) else { return source.to_string() };
    if r.is_full_cols() {
        return format!("{sheet}!C{}:C{}", r.start.col + 1, r.end.col + 1);
    }
    format!("{sheet}!R{}C{}:R{}C{}", r.start.row + 1, r.start.col + 1, r.end.row + 1, r.end.col + 1)
}

/// The names in an argument that takes a field, or an array of them.
fn field_names(v: &Value) -> Result<Vec<String>> {
    match v {
        Value::Array(a) => a.borrow().data.iter().map(field_name).collect(),
        v => Ok(vec![field_name(v)?]),
    }
}

fn field_name(v: &Value) -> Result<String> {
    match object_of(v) {
        Some(XObj::PivotField(_, _, PivotKey::Source(n) | PivotKey::Data(n))) => Ok(n.to_string()),
        Some(XObj::PivotField(_, _, PivotKey::Values)) => Ok("Σ Values".into()),
        _ => v.to_text(),
    }
}

impl ExcelHost<'_> {
    /// Reads PivotTable `id` as it is now, with its workbook and the place of its sheet.
    pub(super) fn pivot<R>(&mut self, book: usize, id: u32, f: impl FnOnce(&Workbook, usize, &PivotTable) -> R) -> Result<R> {
        self.flush()?;
        let wb = &self.session(book)?.doc().map_err(engine_err)?.wb;
        let found = wb.sheets.iter().enumerate().find_map(|(i, sh)| sh.pivots.iter().find(|p| p.id == id).map(|p| (i, p)));
        found.map(|(i, p)| f(wb, i, p)).ok_or_else(|| VbError::new(424, "Object required: the PivotTable is gone"))
    }

    fn pivot_ids(&mut self, book: usize, sheet: &str) -> Result<Vec<(u32, String)>> {
        self.with_sheet(book, sheet, |sh, _| sh.pivots.iter().map(|p| (p.id, p.name.clone())).collect())
    }

    /// Runs `command` on the PivotTable. Its report takes the cells it needs when the macro turned
    /// the warnings off, as the answer Excel then gives itself.
    fn run_on_pivot(&mut self, book: usize, id: u32, command: &str, mut p: Json) -> Result<Json> {
        self.pivot(book, id, |_, _, _| ())?;
        p["pivot"] = json!(id);
        p["replace"] = json!(self.alerts_off());
        self.run(book, command, p)
    }

    fn set_on_pivot(&mut self, book: usize, id: u32, command: &str, p: Json) -> Result<Value> {
        self.run_on_pivot(book, id, command, p).map(|_| Value::Empty)
    }

    fn alerts_off(&self) -> bool {
        self.props.get("displayalerts").is_some_and(|v| v.to_bool().is_ok_and(|on| !on))
    }

    fn pivot_range(&mut self, book: usize, id: u32, f: impl FnOnce(&PivotTable) -> Option<RangeRef>) -> Result<Value> {
        let (sheet, r) = self.pivot(book, id, |wb, i, pt| (wb.sheet(i).map(|s| Rc::from(s.name.as_str())), f(pt)))?;
        Ok(match (sheet, r) {
            (Some(sheet), Some(r)) => self.range_obj(book, sheet, r, Span::Cells),
            _ => Value::nothing(),
        })
    }

    /// The value cells of the report, which a file doesn't list: they are found on first use.
    fn data_cells(&mut self, book: usize, id: u32) -> Result<Vec<PivotDataCell>> {
        self.pivot(book, id, |wb, i, pt| match pt.data_index.cells() {
            Some(cells) => Ok(cells.to_vec()),
            None => pv::index_cells(wb, i, pt),
        })?
        .map_err(VbError::app)
    }

    /// `Range.PivotTable`.
    pub(super) fn pivot_at(&mut self, r: &RangeObj) -> Result<Value> {
        let at = r.r.start;
        let id = self.with_sheet(r.book, &r.sheet, |sh, _| sh.pivots.iter().find(|p| p.last_range.is_some_and(|x| x.contains(at))).map(|p| p.id))?;
        id.map(|id| X::value(XObj::PivotTable(r.book, id))).ok_or_else(|| cannot("get", "PivotTable", "Range"))
    }

    // ---- caches

    /// Where the data of a cache is, as the commands take it.
    fn cache_source(&mut self, book: usize, v: &Value) -> Result<Rc<str>> {
        match object_of(v) {
            Some(XObj::Range(r)) if r.book == book && r.more.is_none() => Ok(Rc::from(pv::range_text(&r.sheet, r.r))),
            Some(XObj::Range(_)) => Err(VbError::app("Celdas makes PivotTables from one block of cells of the same workbook.")),
            Some(XObj::ListObject(b, id)) if b == book => Ok(Rc::from(self.table(book, id, |_, t| t.name.clone())?)),
            Some(_) => Err(VbError::type_mismatch()),
            None => {
                let text = reference(&v.to_text()?)?;
                match RangeRef::parse(&text) {
                    Some(r) => Ok(Rc::from(pv::range_text(&self.active_sheet_name(book)?, r))),
                    None => Ok(Rc::from(text)),
                }
            }
        }
    }

    /// The sources of the workbook's PivotTables, each once.
    pub(super) fn cache_list(&mut self, book: usize) -> Result<Vec<Rc<str>>> {
        self.flush()?;
        let wb = &self.session(book)?.doc().map_err(engine_err)?.wb;
        let mut out: Vec<Rc<str>> = Vec::new();
        for p in wb.sheets.iter().flat_map(|sh| &sh.pivots) {
            if !out.iter().any(|s| same(s, &p.source)) {
                out.push(Rc::from(p.source.as_str()));
            }
        }
        Ok(out)
    }

    pub(super) fn pivot_caches_member(&mut self, book: usize, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(i32::try_from(self.cache_list(book)?.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let Item::Index(i) = item_arg(args)? else { return Err(VbError::type_mismatch()) };
                let found = self.cache_list(book)?.into_iter().nth(i - 1);
                found.map(|s| X::value(XObj::PivotCache(book, s))).ok_or_else(VbError::subscript)
            }
            "create" | "add" => {
                self.check_from_cells(args)?;
                let source = arg(args, 1, "sourcedata").ok_or_else(VbError::invalid_call)?;
                Ok(X::value(XObj::PivotCache(book, self.cache_source(book, source)?)))
            }
            "parent" => Ok(X::value(XObj::Workbook(book))),
            _ => Err(VbError::no_member(name)),
        }
    }

    fn check_from_cells(&self, args: &[CallArg]) -> Result<()> {
        match arg(args, 0, "sourcetype").map(Value::to_i32).transpose()?.unwrap_or(1) {
            1 => Ok(()),
            _ => Err(VbError::app("Celdas makes PivotTables from a macro only from cells (xlDatabase).")),
        }
    }

    pub(super) fn pivot_cache_member(&mut self, book: usize, source: &Rc<str>, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "createpivottable" => self.create_pivot(book, source, arg(args, 0, "tabledestination").cloned(), text_arg(args, 1, "tablename")?),
            "refresh" => {
                self.flush()?;
                let wb = &self.session(book)?.doc().map_err(engine_err)?.wb;
                let ids: Vec<u32> = wb.sheets.iter().flat_map(|sh| &sh.pivots).filter(|p| same(&p.source, source)).map(|p| p.id).collect();
                for id in ids {
                    self.run_on_pivot(book, id, "pivot.refresh", json!({}))?;
                }
                Ok(Value::Empty)
            }
            "recordcount" => {
                let active = self.session(book)?.doc().map_err(engine_err)?;
                let read = pv::read_source(&active.wb, source, active.wb.active_sheet()).map_err(VbError::app)?;
                Ok(Value::Long(i32::try_from(read.rows.len()).unwrap_or(i32::MAX)))
            }
            "sourcedata" if assign.is_none() => Ok(Value::string(source_text(source))),
            "sourcetype" => Ok(Value::Long(1)),
            "index" => {
                let at = self.cache_list(book)?.iter().position(|s| same(s, source));
                Ok(Value::Long(at.map_or(0, |i| i32::try_from(i + 1).unwrap_or(i32::MAX))))
            }
            "parent" => Ok(X::value(XObj::Workbook(book))),
            "missingitemslimit" => self.remembered(format!("cache {book} {source} {name}"), Fixed::Number(-1), assign),
            "refreshonfileopen" | "optimizecache" | "backgroundquery" => {
                self.remembered(format!("cache {book} {source} {name}"), Fixed::Is(false), assign)
            }
            "enablerefresh" => self.remembered(format!("cache {book} {source} {name}"), Fixed::Is(true), assign),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// A setting that changes nothing Celdas shows: what the macro wrote, or its usual value.
    fn remembered(&mut self, key: String, usual: Fixed, assign: Option<Value>) -> Result<Value> {
        match assign {
            Some(v) => {
                self.props.insert(key, v);
                Ok(Value::Empty)
            }
            None => Ok(self.props.get(&key).cloned().unwrap_or_else(|| usual.value())),
        }
    }

    fn create_pivot(&mut self, book: usize, source: &str, dest: Option<Value>, name: Option<String>) -> Result<Value> {
        let dest = match dest.as_ref().map(|v| (object_of(v), v)) {
            Some((Some(XObj::Range(r)), _)) if r.book == book => pv::range_text(&r.sheet, RangeRef::cell(r.r.start)),
            Some((Some(XObj::Range(_)), _)) => return Err(VbError::app("Celdas puts a PivotTable in the workbook of its data.")),
            Some((Some(_), _)) => return Err(VbError::type_mismatch()),
            Some((None, v)) => reference(&v.to_text()?)?,
            None => String::new(),
        };
        let mut p = json!({"source": source, "destination": dest, "activate": false, "replace": self.alerts_off()});
        if let Some(name) = name.filter(|n| !n.trim().is_empty()) {
            p["name"] = json!(name);
        }
        let made = self.run(book, "insert.pivotTable", p)?;
        let id =
            made["id"].as_u64().and_then(|id| u32::try_from(id).ok()).ok_or_else(|| VbError::app("Application-defined or object-defined error"))?;
        Ok(X::value(XObj::PivotTable(book, id)))
    }

    /// `Worksheet.PivotTableWizard(SourceType, SourceData, TableDestination, TableName…)`.
    pub(super) fn pivot_wizard(&mut self, book: usize, args: &[CallArg]) -> Result<Value> {
        self.check_from_cells(args)?;
        let source = match arg(args, 1, "sourcedata") {
            Some(v) => self.cache_source(book, v)?,
            None => {
                let sheet = self.active_sheet_name(book)?;
                let at = self.session(book)?.doc().map_err(engine_err)?.selection.active;
                let r = self.with_sheet(book, &sheet, |sh, _| crate::selection::current_region(sh, at))?;
                Rc::from(pv::range_text(&sheet, r))
            }
        };
        self.create_pivot(book, &source, arg(args, 2, "tabledestination").cloned(), text_arg(args, 3, "tablename")?)
    }

    // ---- the tables of a sheet

    pub(super) fn pivot_list(&mut self, book: usize, sheet: &str) -> Result<Vec<Value>> {
        Ok(self.pivot_ids(book, sheet)?.into_iter().map(|(id, _)| X::value(XObj::PivotTable(book, id))).collect())
    }

    pub(super) fn pivot_tables_member(&mut self, book: usize, sheet: &Rc<str>, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(i32::try_from(self.pivot_ids(book, sheet)?.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let ids = self.pivot_ids(book, sheet)?;
                let id = match item_arg(args)? {
                    Item::Index(i) => ids.get(i - 1).map(|(id, _)| *id),
                    Item::Name(n) => ids.iter().find(|(_, name)| same(name, &n)).map(|(id, _)| *id),
                };
                id.map(|id| X::value(XObj::PivotTable(book, id))).ok_or_else(|| cannot("get", "PivotTables", "Worksheet"))
            }
            "add" => match arg(args, 0, "pivotcache").and_then(object_of) {
                Some(XObj::PivotCache(b, source)) if b == book => {
                    self.create_pivot(book, &source, arg(args, 1, "tabledestination").cloned(), text_arg(args, 2, "tablename")?)
                }
                _ => Err(VbError::type_mismatch()),
            },
            "parent" => Ok(X::value(XObj::Sheet(book, sheet.clone()))),
            _ => Err(VbError::no_member(name)),
        }
    }

    // ---- a table

    pub(super) fn pivot_table_member(&mut self, book: usize, id: u32, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let set = match name {
            "pivotfields" => PivotSet::All,
            "rowfields" => PivotSet::Row,
            "columnfields" => PivotSet::Column,
            "pagefields" => PivotSet::Page,
            "datafields" => PivotSet::Data,
            "visiblefields" => PivotSet::Visible,
            "hiddenfields" => PivotSet::Hidden,
            "calculatedfields" => PivotSet::Calculated,
            _ => return self.pivot_part(book, id, name, args, assign),
        };
        if args.is_empty() { Ok(X::value(XObj::PivotFields(book, id, set))) } else { self.pivot_fields_member(book, id, set, "item", args) }
    }

    /// The members of a PivotTable that are not its fields: its ranges first.
    fn pivot_part(&mut self, book: usize, id: u32, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "tablerange1" => self.pivot_range(book, id, body),
            "tablerange2" => self.pivot_range(book, id, |pt| pt.last_range),
            "pagerange" => self.pivot_range(book, id, |pt| {
                let r = pt.last_range?;
                let n = u32::try_from(pages(pt).count()).ok().filter(|n| *n > 0)?;
                let end = CellRef::new(r.start.row.saturating_add(n - 1), r.start.col.saturating_add(1).min(r.end.col));
                Some(RangeRef::new(r.start, end))
            }),
            "databodyrange" => {
                let cells = self.data_cells(book, id)?;
                self.pivot_range(book, id, |pt| around(pt, &cells, |_| true))
            }
            "rowrange" | "columnrange" => {
                let cells = self.data_cells(book, id)?;
                self.pivot_range(book, id, |pt| {
                    let (table, data) = (body(pt)?, around(pt, &cells, |_| true)?);
                    if name == "rowrange" {
                        let end = CellRef::new(data.end.row, data.start.col.checked_sub(1)?);
                        Some(RangeRef::new(CellRef::new(data.start.row.checked_sub(1)?, table.start.col), end))
                    } else {
                        Some(RangeRef::new(CellRef::new(table.start.row, data.start.col), CellRef::new(data.start.row.checked_sub(1)?, data.end.col)))
                    }
                })
            }
            "location" if assign.is_none() => {
                let at = self
                    .pivot(book, id, |wb, i, pt| pt.last_range.zip(wb.sheet(i)).map(|(r, sh)| pv::range_text(&sh.name, RangeRef::cell(r.start))))?;
                Ok(Value::string(at.and_then(|t| t.split(':').next().map(str::to_string)).unwrap_or_default()))
            }
            "getpivotdata" => self.pivot_data(book, id, args),
            "datapivotfield" => Ok(X::value(XObj::PivotField(book, id, PivotKey::Values))),
            "parent" => {
                let sheet = self.pivot(book, id, |wb, i, _| wb.sheet(i).map(|s| Rc::from(s.name.as_str())))?;
                Ok(sheet.map_or(Value::nothing(), |s| X::value(XObj::Sheet(book, s))))
            }
            "application" => Ok(X::value(XObj::Application)),
            "pivotcache" => Ok(X::value(XObj::PivotCache(book, self.pivot(book, id, |_, _, pt| Rc::from(pt.source.as_str()))?))),
            "cacheindex" if assign.is_none() => {
                let source = self.pivot(book, id, |_, _, pt| pt.source.clone())?;
                self.pivot_cache_member(book, &Rc::from(source), "index", &[], None)
            }
            _ => self.pivot_action(book, id, name, args, assign),
        }
    }

    /// `GetPivotData(DataField, Field1, Item1…)`: the cell of that value.
    fn pivot_data(&mut self, book: usize, id: u32, args: &[CallArg]) -> Result<Value> {
        let words: Vec<String> = args.iter().map(|a| field_name(&a.value)).collect::<Result<_>>()?;
        let field = match words.first() {
            Some(f) => f.clone(),
            None => {
                let first = self.pivot(book, id, |_, _, pt| pt.values.first().map(|v| v.name.clone()))?;
                first.ok_or_else(|| cannot("get", "GetPivotData", "PivotTable"))?
            }
        };
        let items: Vec<(&str, &str)> = words.get(1..).unwrap_or_default().as_chunks::<2>().0.iter().map(|[a, b]| (a.as_str(), b.as_str())).collect();
        let cells = self.data_cells(book, id)?;
        let hit = cells.into_iter().find(|c| {
            (same(&c.data_field, &field) || same(&c.source_col, &field))
                && c.items.len() == items.len()
                && c.items.iter().all(|it| items.iter().any(|(f, l)| same(f, &it.field) && same(l, &it.label)))
        });
        let hit = hit.ok_or_else(|| VbError::app("Application-defined or object-defined error"))?;
        self.pivot_range(book, id, |pt| around(pt, std::slice::from_ref(&hit), |_| true))
    }

    /// What a macro does to a PivotTable.
    fn pivot_action(&mut self, book: usize, id: u32, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "refreshtable" | "update" => {
                self.run_on_pivot(book, id, "pivot.refresh", json!({}))?;
                Ok(Value::Bool(true))
            }
            "changepivotcache" => match arg(args, 0, "pivotcache").and_then(object_of) {
                Some(XObj::PivotCache(b, source)) if b == book => self.set_on_pivot(book, id, "pivot.changeSource", json!({"source": &*source})),
                Some(XObj::PivotTable(b, other)) if b == book => {
                    let source = self.pivot(book, other, |_, _, pt| pt.source.clone())?;
                    self.set_on_pivot(book, id, "pivot.changeSource", json!({"source": source}))
                }
                _ => Err(VbError::type_mismatch()),
            },
            "sourcedata" => match assign {
                None => Ok(Value::string(source_text(&self.pivot(book, id, |_, _, pt| pt.source.clone())?))),
                Some(v) => {
                    let source = self.cache_source(book, &v)?;
                    self.set_on_pivot(book, id, "pivot.changeSource", json!({"source": &*source}))
                }
            },
            "adddatafield" => self.add_data_field(book, id, args),
            "addfields" => self.add_fields(book, id, args),
            "clearallfilters" => {
                for field in self.pivot(book, id, |_, _, pt| pt.filters.iter().map(|f| f.source_col.clone()).collect::<Vec<_>>())? {
                    self.run_on_pivot(book, id, "pivot.filter", json!({"field": field, "selected": null}))?;
                }
                Ok(Value::Empty)
            }
            "cleartable" => {
                self.clear_areas(book, id, true)?;
                Ok(Value::Empty)
            }
            "pivotselect" => {
                if text_arg(args, 0, "name")?.is_some_and(|n| !n.trim().is_empty()) {
                    return Err(VbError::app("Celdas selects a whole PivotTable from a macro (PivotSelect \"\")."));
                }
                match object_of(&self.pivot_range(book, id, |pt| pt.last_range)?) {
                    Some(XObj::Range(r)) => self.range_member(&r, "select", &[], None),
                    _ => Ok(Value::Empty),
                }
            }
            "rowaxislayout" => {
                let kind = arg(args, 0, "rowlayout").ok_or_else(VbError::invalid_call)?;
                let layout = name_of(&[(0, "compact"), (1, "tabular"), (2, "outline")], kind, "layout")?;
                self.set_on_pivot(book, id, "pivot.layout", json!({"layout": layout}))
            }
            "repeatalllabels" => {
                let on = arg(args, 0, "repeat").map(Value::to_i32).transpose()?.unwrap_or(2) == 2;
                self.set_on_pivot(book, id, "pivot.layout", json!({"repeatLabels": on}))
            }
            "subtotallocation" => {
                let at = arg(args, 0, "location").ok_or_else(VbError::invalid_call)?;
                let at = name_of(&[(1, "top"), (2, "bottom")], at, "place for the subtotals")?;
                // Where they go, not whether they show.
                match self.pivot(book, id, |_, _, pt| pt.subtotals)? {
                    true => self.keep_fields_without(book, id, at),
                    false => Ok(Value::Empty),
                }
            }
            _ => self.pivot_setting(book, id, name, assign),
        }
    }

    /// Moves the subtotals and leaves the fields that have none without them.
    fn keep_fields_without(&mut self, book: usize, id: u32, at: &str) -> Result<Value> {
        let field = self.pivot(book, id, |_, _, pt| pt.rows.iter().chain(&pt.columns).find(|f| !f.no_subtotal).map(|f| f.source_col.clone()))?;
        match field {
            Some(field) => self.set_on_pivot(book, id, "pivot.subtotals", json!({"mode": at, "field": field})),
            None => Ok(Value::Empty),
        }
    }

    fn pivot_setting(&mut self, book: usize, id: u32, name: &str, assign: Option<Value>) -> Result<Value> {
        type Switch = (&'static str, &'static str, fn(&PivotTable) -> bool);
        const SWITCHES: [Switch; 4] = [
            ("rowgrand", "grandTotalsRows", |pt| pt.grand_totals_rows),
            ("columngrand", "grandTotalsCols", |pt| pt.grand_totals_cols),
            ("displayfieldcaptions", "showHeaders", |pt| pt.show_headers),
            ("enabledrilldown", "enableShowDetails", |pt| pt.enable_show_details),
        ];
        if let Some((_, param, get)) = SWITCHES.iter().find(|(n, ..)| *n == name) {
            let Some(v) = assign else { return Ok(Value::Bool(self.pivot(book, id, |_, _, pt| get(pt))?)) };
            let command = if *param == "enableShowDetails" { "pivot.options" } else { "pivot.layout" };
            return self.set_on_pivot(book, id, command, json!({*param: v.to_bool()?}));
        }
        match name {
            "" | "name" | "value" => match assign {
                None => Ok(Value::string(self.pivot(book, id, |_, _, pt| pt.name.clone())?)),
                Some(v) => self.set_on_pivot(book, id, "pivot.options", json!({"name": v.to_text()?})),
            },
            "tablestyle2" | "tablestyle" => match assign {
                None => Ok(Value::string(self.pivot(book, id, |_, _, pt| pt.style.clone())?)),
                Some(v) => self.set_on_pivot(book, id, "pivot.style", json!({"style": v.to_text()?})),
            },
            "version" | "pivottableversion" => Ok(Value::Long(8)),
            _ => self.pivot_fixed(book, id, name, assign),
        }
    }

    fn pivot_fixed(&mut self, book: usize, id: u32, name: &str, assign: Option<Value>) -> Result<Value> {
        if let Some((_, usual)) = REMEMBERED.iter().find(|(n, _)| *n == name) {
            return self.remembered(format!("pivot {book} {id} {name}"), *usual, assign);
        }
        let Some((_, only)) = FIXED.iter().find(|(n, _)| *n == name) else { return Err(VbError::no_member(name)) };
        match assign {
            None => Ok(only.value()),
            Some(v) if only.is(&v) => Ok(Value::Empty),
            Some(_) => Err(VbError::app(format!("Celdas doesn't change this setting of a PivotTable: {name}"))),
        }
    }

    /// Takes the fields out of the rows, columns and filters, and the values too when asked.
    fn clear_areas(&mut self, book: usize, id: u32, values: bool) -> Result<()> {
        let all = self.pivot(book, id, |_, _, pt| {
            let mut all: Vec<(&str, String)> = pt.rows.iter().map(|f| ("rows", f.source_col.clone())).collect();
            all.extend(pt.columns.iter().map(|f| ("columns", f.source_col.clone())));
            all.extend(pages(pt).map(|f| ("filters", f.to_string())));
            if values {
                all.extend(pt.values.iter().map(|v| ("values", v.name.clone())));
            }
            all
        })?;
        for (area, field) in all {
            self.run_on_pivot(book, id, "pivot.removeField", json!({"field": field, "area": area}))?;
        }
        Ok(())
    }

    /// `AddFields(RowFields, ColumnFields, PageFields, AddToTable)`.
    fn add_fields(&mut self, book: usize, id: u32, args: &[CallArg]) -> Result<Value> {
        let mut places: Vec<(&str, Vec<String>)> = Vec::new();
        for (i, (name, area)) in [("rowfields", "rows"), ("columnfields", "columns"), ("pagefields", "filters")].iter().enumerate() {
            if let Some(v) = arg(args, i, name) {
                places.push((area, field_names(v)?));
            }
        }
        if !arg(args, 3, "addtotable").map(Value::to_bool).transpose()?.unwrap_or(false) {
            self.clear_areas(book, id, false)?;
        }
        for (area, names) in places {
            for n in names {
                match self.field_key(book, id, PivotSet::All, &n)? {
                    PivotKey::Values => self.place_values(book, id, area)?,
                    _ => self.set_on_pivot(book, id, "pivot.addField", json!({"field": n, "area": area}))?,
                };
            }
        }
        Ok(Value::Bool(true))
    }

    fn place_values(&mut self, book: usize, id: u32, area: &str) -> Result<Value> {
        let from = if self.pivot(book, id, |_, _, pt| pt.values_on_rows)? { "rows" } else { "columns" };
        self.set_on_pivot(book, id, "pivot.moveField", json!({"field": "Σ Values", "from": from, "to": area}))
    }

    /// `AddDataField(Field, Caption, Function)`.
    fn add_data_field(&mut self, book: usize, id: u32, args: &[CallArg]) -> Result<Value> {
        let field = field_name(arg(args, 0, "field").ok_or_else(VbError::invalid_call)?)?;
        let mut p = json!({"field": field, "area": "values"});
        if let Some(caption) = text_arg(args, 1, "caption")? {
            p["name"] = json!(caption);
        }
        if let Some(f) = arg(args, 2, "function") {
            p["func"] = json!(name_of(&FUNCTIONS, f, "function")?);
        }
        self.run_on_pivot(book, id, "pivot.addField", p)?;
        let name = self.pivot(book, id, |_, _, pt| pt.values.last().map(|v| Rc::from(v.name.as_str())))?;
        name.map(|n| X::value(XObj::PivotField(book, id, PivotKey::Data(n)))).ok_or_else(|| cannot("get", "PivotFields", "PivotTable"))
    }

    // ---- fields

    /// The fields of a set, in the order the PivotTable has them.
    pub(super) fn field_keys(&mut self, book: usize, id: u32, set: PivotSet) -> Result<Vec<PivotKey>> {
        self.pivot(book, id, |wb, i, pt| {
            let source = |n: &str| PivotKey::Source(Rc::from(n));
            let headers = || pv::read_source(wb, &pt.source, i).map(|s| s.headers).map_err(VbError::app);
            let axis = |list: &[PivotField], values: bool, at: Option<usize>| {
                let mut out: Vec<PivotKey> = list.iter().map(|f| source(&f.source_col)).collect();
                if values && has_values_field(pt) {
                    out.insert(at.unwrap_or(out.len()).min(out.len()), PivotKey::Values);
                }
                out
            };
            let used = |n: &str| area_of(pt, n).is_some() || pt.values.iter().any(|v| same(&v.source_col, n));
            Ok(match set {
                PivotSet::Row => axis(&pt.rows, pt.values_on_rows, pt.values_position),
                PivotSet::Column => axis(&pt.columns, !pt.values_on_rows, None),
                PivotSet::Page => pages(pt).map(source).collect(),
                PivotSet::Data => pt.values.iter().map(|v| PivotKey::Data(Rc::from(v.name.as_str()))).collect(),
                PivotSet::Calculated => pt.calculated_fields.iter().map(|c| source(&c.name)).collect(),
                PivotSet::All => headers()?.iter().chain(pt.calculated_fields.iter().map(|c| &c.name)).map(|h| source(h)).collect(),
                PivotSet::Visible => headers()?.iter().filter(|h| used(h)).map(|h| source(h)).collect(),
                PivotSet::Hidden => headers()?.iter().filter(|h| !used(h)).map(|h| source(h)).collect(),
            })
        })?
    }

    /// The field called `name` in a set. All the fields answer to the captions of the values too.
    fn field_key(&mut self, book: usize, id: u32, set: PivotSet, name: &str) -> Result<PivotKey> {
        let named = |k: &PivotKey| match k {
            PivotKey::Source(n) | PivotKey::Data(n) => same(n, name),
            PivotKey::Values => is_values_name(name),
        };
        if let Some(k) = self.field_keys(book, id, set)?.into_iter().find(named) {
            return Ok(k);
        }
        if set == PivotSet::All {
            if let Some(k) = self.field_keys(book, id, PivotSet::Data)?.into_iter().find(named) {
                return Ok(k);
            }
            if is_values_name(name) {
                return Ok(PivotKey::Values);
            }
        }
        Err(cannot("get", "PivotFields", "PivotTable"))
    }

    pub(super) fn pivot_fields_member(&mut self, book: usize, id: u32, set: PivotSet, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(i32::try_from(self.field_keys(book, id, set)?.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let key = match item_arg(args)? {
                    Item::Index(i) => {
                        self.field_keys(book, id, set)?.into_iter().nth(i - 1).ok_or_else(|| cannot("get", "PivotFields", "PivotTable"))?
                    }
                    Item::Name(n) => self.field_key(book, id, set, &n)?,
                };
                Ok(X::value(XObj::PivotField(book, id, key)))
            }
            "add" if set == PivotSet::Calculated => {
                let field = text_arg(args, 0, "name")?.ok_or_else(VbError::invalid_call)?;
                let formula = text_arg(args, 1, "formula")?.ok_or_else(VbError::invalid_call)?;
                let made = self.run_on_pivot(book, id, "pivot.calculatedField", json!({"name": field, "formula": formula, "values": false}))?;
                Ok(X::value(XObj::PivotField(book, id, PivotKey::Source(Rc::from(made["name"].as_str().unwrap_or(&field))))))
            }
            "parent" => Ok(X::value(XObj::PivotTable(book, id))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// The caption the value field a macro holds has now: the macro may have changed it since.
    fn caption_now(&mut self, book: usize, id: u32, caption: &Rc<str>) -> Result<Rc<str>> {
        let names = self.pivot(book, id, |_, _, pt| pt.values.iter().map(|v| v.name.clone()).collect::<Vec<_>>())?;
        let mut now = caption.clone();
        for _ in 0..=self.pivot_captions.len() {
            if names.iter().any(|n| same(n, &now)) {
                return Ok(now);
            }
            match self.pivot_captions.get(&(book, id, now.to_lowercase())) {
                Some(next) => now = next.clone(),
                None => break,
            }
        }
        Err(VbError::new(424, "Object required: the field is no longer in the values"))
    }

    pub(super) fn pivot_field_member(
        &mut self,
        book: usize,
        id: u32,
        key: &PivotKey,
        name: &str,
        args: &[CallArg],
        assign: Option<Value>,
    ) -> Result<Value> {
        match name {
            "parent" => return Ok(X::value(XObj::PivotTable(book, id))),
            "application" => return Ok(X::value(XObj::Application)),
            _ => {}
        }
        match key {
            PivotKey::Values => self.values_member(book, id, name, assign),
            PivotKey::Data(caption) => {
                let caption = self.caption_now(book, id, caption)?;
                self.data_field_member(book, id, &caption, name, assign)
            }
            PivotKey::Source(field) => {
                // `PivotFields("Sales").Function` once Sales is only in the values.
                let of_value = matches!(name, "function" | "numberformat" | "calculation" | "totallevels")
                    || (matches!(name, "caption" | "name" | "") && assign.is_some());
                if of_value {
                    let caption = self.pivot(book, id, |_, _, pt| {
                        let last = pt.values.iter().rev().find(|v| same(&v.source_col, field));
                        last.filter(|_| area_of(pt, field).is_none()).map(|v| Rc::from(v.name.as_str()))
                    })?;
                    if let Some(caption) = caption {
                        return self.data_field_member(book, id, &caption, name, assign);
                    }
                }
                self.source_field_member(book, id, field, name, args, assign)
            }
        }
    }

    /// Σ Values, the field that holds the values when there are several.
    fn values_member(&mut self, book: usize, id: u32, name: &str, assign: Option<Value>) -> Result<Value> {
        let (on_rows, shown, at) = self.pivot(book, id, |_, _, pt| {
            let n = if pt.values_on_rows { pt.rows.len() } else { pt.columns.len() };
            (pt.values_on_rows, has_values_field(pt), pt.values_position.unwrap_or(n))
        })?;
        match (name, assign) {
            ("" | "name" | "caption" | "value" | "sourcename", None) => Ok(Value::str("Values")),
            ("orientation", None) => Ok(Value::Long(if !shown {
                0
            } else if on_rows {
                1
            } else {
                2
            })),
            ("orientation", Some(v)) => match v.to_i32()? {
                1 => self.place_values(book, id, "rows"),
                2 => self.place_values(book, id, "columns"),
                _ => Err(cannot("set", "Orientation", "PivotField")),
            },
            ("position", None) => Ok(Value::Long(i32::try_from(at + 1).unwrap_or(i32::MAX))),
            ("position", Some(v)) => {
                let to = usize::try_from(v.to_i32()?).ok().and_then(|n| n.checked_sub(1)).ok_or_else(|| cannot("set", "Position", "PivotField"))?;
                let area = if on_rows { "rows" } else { "columns" };
                self.set_on_pivot(book, id, "pivot.moveField", json!({"field": "Σ Values", "from": area, "to": area, "position": to}))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    /// A field of the values, by its caption.
    fn data_field_member(&mut self, book: usize, id: u32, caption: &Rc<str>, name: &str, assign: Option<Value>) -> Result<Value> {
        let change = |h: &mut Self, mut p: Json| {
            p["field"] = json!(&**caption);
            h.run_on_pivot(book, id, "pivot.valueSettings", p)
        };
        let Some(v) = assign else { return self.read_data_field(book, id, caption, name) };
        match name {
            "" | "name" | "caption" | "value" => {
                let made = change(self, json!({"name": v.to_text()?}))?;
                self.follow_caption(book, id, caption, &made);
            }
            "function" => {
                // The caption Celdas gave it follows the function.
                let made = change(self, json!({"func": name_of(&FUNCTIONS, &v, "function")?}))?;
                self.follow_caption(book, id, caption, &made);
            }
            "numberformat" => {
                change(self, json!({"numberFormat": v.to_text()?}))?;
            }
            "calculation" => {
                change(self, json!({"showAs": name_of(&SHOW_AS, &v, "calculation")?}))?;
            }
            "orientation" => return self.move_data_field(book, id, caption, v.to_i32()?),
            "position" => {
                let n = self.pivot(book, id, |_, _, pt| pt.values.len())?;
                let to = place(&v, n)?;
                self.run_on_pivot(book, id, "pivot.moveField", json!({"field": &**caption, "from": "values", "to": "values", "position": to}))?;
            }
            _ => return Err(VbError::no_member(name)),
        }
        Ok(Value::Empty)
    }

    fn read_data_field(&mut self, book: usize, id: u32, caption: &str, name: &str) -> Result<Value> {
        if name == "datarange" {
            let cells = self.data_cells(book, id)?;
            return self.pivot_range(book, id, |pt| around(pt, &cells, |c| same(&c.data_field, caption)));
        }
        let (i, v) = self
            .pivot(book, id, |_, _, pt| pt.values.iter().enumerate().find(|(_, v)| same(&v.name, caption)).map(|(i, v)| (i, v.clone())))?
            .ok_or_else(|| cannot("get", "PivotFields", "PivotTable"))?;
        Ok(match name {
            "" | "name" | "caption" | "value" => Value::string(v.name),
            "sourcename" => Value::string(v.source_col),
            "orientation" => Value::Long(4),
            "position" => Value::Long(i32::try_from(i + 1).unwrap_or(i32::MAX)),
            "function" => number_of(&FUNCTIONS, &json!(crate::cmd::pivot::func_name(v.func))),
            "calculation" => number_of(&SHOW_AS, &json!(crate::cmd::pivot::show_as_name(v.show_as))),
            "numberformat" => Value::string(v.number_format.unwrap_or_else(|| "General".into())),
            "datatype" => Value::Long(-4145),
            _ => return Err(VbError::no_member(name)),
        })
    }

    fn follow_caption(&mut self, book: usize, id: u32, was: &Rc<str>, made: &Json) {
        if let Some(now) = made["name"].as_str().filter(|n| !same(n, was)) {
            // A caption that comes back must not lead away from itself.
            self.pivot_captions.remove(&(book, id, now.to_lowercase()));
            self.pivot_captions.insert((book, id, was.to_lowercase()), Rc::from(now));
        }
    }

    /// `Orientation` of a value field: out of the values, and to another area of the report.
    fn move_data_field(&mut self, book: usize, id: u32, caption: &str, to: i32) -> Result<Value> {
        let area = match to {
            0 => return self.set_on_pivot(book, id, "pivot.removeField", json!({"field": caption, "area": "values"})),
            1 => "rows",
            2 => "columns",
            3 => "filters",
            4 => return Ok(Value::Empty),
            _ => return Err(cannot("set", "Orientation", "PivotField")),
        };
        self.set_on_pivot(book, id, "pivot.moveField", json!({"field": caption, "from": "values", "to": area}))
    }

    /// A field of the source: what the rows, the columns and the filters hold.
    fn source_field_member(&mut self, book: usize, id: u32, field: &Rc<str>, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let items = |shown| X::value(XObj::PivotItems(book, id, field.clone(), shown));
        match (name, assign) {
            ("" | "name" | "caption" | "value" | "sourcename", None) => Ok(Value::str(field)),
            ("" | "name" | "caption" | "value", Some(v)) => match same(&v.to_text()?, field) {
                true => Ok(Value::Empty),
                false => {
                    Err(VbError::app("Celdas shows the fields of the rows, columns and filters of a PivotTable under the name of their column."))
                }
            },
            ("orientation", None) => {
                let area = self.pivot(book, id, |_, _, pt| area_of(pt, field))?;
                Ok(Value::Long(match area.map(|(a, _)| a) {
                    Some("rows") => 1,
                    Some("columns") => 2,
                    Some(_) => 3,
                    None => 0,
                }))
            }
            ("orientation", Some(v)) => self.orient(book, id, field, v.to_i32()?),
            ("position", None) => {
                let at = self.pivot(book, id, |_, _, pt| area_of(pt, field))?.ok_or_else(|| cannot("get", "Position", "PivotField"))?;
                Ok(Value::Long(i32::try_from(at.1 + 1).unwrap_or(i32::MAX)))
            }
            ("position", Some(v)) => self.set_position(book, id, field, &v),
            ("pivotitems" | "visibleitems" | "hiddenitems", None) => {
                let shown = [("pivotitems", None), ("visibleitems", Some(true)), ("hiddenitems", Some(false))];
                let shown = shown.iter().find(|(n, _)| *n == name).and_then(|(_, s)| *s);
                if args.is_empty() { Ok(items(shown)) } else { self.pivot_items_member(book, id, field, shown, "item", args) }
            }
            ("clearallfilters" | "clearmanualfilter", _) => self.set_on_pivot(book, id, "pivot.filter", json!({"field": &**field, "selected": null})),
            ("clearlabelfilters" | "clearvaluefilters", _) => Ok(Value::Empty),
            ("currentpage", assign) => self.current_page(book, id, field, assign),
            ("autosort", _) => self.auto_sort(book, id, field, args),
            ("iscalculated", None) => Ok(Value::Bool(self.pivot(book, id, |_, _, pt| pt.calculated_fields.iter().any(|c| same(&c.name, field)))?)),
            ("formula", assign) => self.field_formula(book, id, field, assign),
            ("delete", _) => self.set_on_pivot(book, id, "pivot.calculatedField", json!({"name": &**field, "delete": true})),
            (_, assign) => self.axis_field_member(book, id, field, name, args, assign),
        }
    }

    fn field_formula(&mut self, book: usize, id: u32, field: &str, assign: Option<Value>) -> Result<Value> {
        let now = self.pivot(book, id, |_, _, pt| pt.calculated_fields.iter().find(|c| same(&c.name, field)).map(|c| c.formula.clone()))?;
        match (now, assign) {
            (None, _) => Err(cannot("get", "Formula", "PivotField")),
            (Some(f), None) => Ok(Value::string(f)),
            (Some(_), Some(v)) => {
                self.set_on_pivot(book, id, "pivot.calculatedField", json!({"name": field, "formula": v.to_text()?, "values": false}))
            }
        }
    }

    /// What only a field of the rows or columns has.
    fn axis_field_member(&mut self, book: usize, id: u32, field: &str, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let class = "PivotField";
        let (f, layout, on, top, repeat) = self
            .pivot(book, id, |_, _, pt| on_axis(pt, field).map(|f| (f.clone(), pt.layout, pt.subtotals, pt.subtotals_top, pt.repeat_labels)))?
            .ok_or_else(|| {
                if AXIS_MEMBERS.contains(&name) {
                    cannot(if assign.is_some() { "set" } else { "get" }, name, class)
                } else {
                    VbError::no_member(name)
                }
            })?;
        let only = |now: Value, wanted: Option<Value>, all: &str| match wanted {
            None => Ok(now),
            Some(v) if v.to_i32()? == now.to_i32()? => Ok(Value::Empty),
            Some(_) => Err(VbError::app(format!("Celdas sets this for the whole PivotTable: use PivotTable.{all}."))),
        };
        match name {
            "subtotals" => self.field_subtotals(book, id, field, on && !f.no_subtotal, args, assign),
            "autosortorder" if assign.is_none() => Ok(number_of(&ORDERS, &json!(crate::cmd::pivot::sort_name(f.sort)))),
            "autosortfield" if assign.is_none() => Ok(Value::string(f.sort_by.unwrap_or(f.source_col))),
            "showdetail" | "drilleddown" => match assign {
                None => Ok(Value::Bool(f.collapsed_items.is_empty())),
                Some(v) => self.set_on_pivot(book, id, "pivot.collapse", json!({"field": field, "collapse": !v.to_bool()?})),
            },
            "layoutform" => only(Value::Long(i32::from(layout != PivotLayout::Tabular)), assign, "RowAxisLayout"),
            "layoutcompactrow" => only(Value::Bool(layout == PivotLayout::Compact), assign, "RowAxisLayout"),
            "layoutsubtotallocation" => only(Value::Long(if top { 1 } else { 2 }), assign, "SubtotalLocation"),
            "repeatlabels" => only(Value::Bool(repeat), assign, "RepeatAllLabels"),
            "layoutblankline" | "layoutpagebreak" | "showallitems" => only(Value::Bool(false), assign, "RowAxisLayout"),
            "includenewitemsinfilter" | "enableitemselection" => {
                self.remembered(format!("pivot {book} {id} {field} {name}"), Fixed::Is(true), assign)
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    fn orient(&mut self, book: usize, id: u32, field: &str, to: i32) -> Result<Value> {
        let (area, valued) =
            self.pivot(book, id, |_, _, pt| (area_of(pt, field).map(|(a, _)| a), pt.values.iter().any(|v| same(&v.source_col, field))))?;
        let target = match to {
            0 => {
                let from: &[&str] = match area {
                    Some(a) => &[a],
                    None if valued => &["values"],
                    None => &[],
                };
                for a in from {
                    self.run_on_pivot(book, id, "pivot.removeField", json!({"field": field, "area": a}))?;
                }
                return Ok(Value::Empty);
            }
            1 => "rows",
            2 => "columns",
            3 => "filters",
            4 => "values",
            _ => return Err(cannot("set", "Orientation", "PivotField")),
        };
        if area == Some(target) {
            return Ok(Value::Empty);
        }
        self.set_on_pivot(book, id, "pivot.addField", json!({"field": field, "area": target}))
    }

    fn set_position(&mut self, book: usize, id: u32, field: &str, v: &Value) -> Result<Value> {
        let found = self.pivot(book, id, |_, _, pt| {
            area_of(pt, field).map(|(a, _)| {
                (
                    a,
                    if a == "rows" {
                        pt.rows.len()
                    } else if a == "columns" {
                        pt.columns.len()
                    } else {
                        pages(pt).count()
                    },
                )
            })
        })?;
        let (area, n) = found.ok_or_else(|| cannot("set", "Position", "PivotField"))?;
        let to = place(v, n)?;
        self.set_on_pivot(book, id, "pivot.moveField", json!({"field": field, "from": area, "to": area, "position": to}))
    }

    /// `AutoSort Order, Field`: by its labels, or by the values of a field.
    fn auto_sort(&mut self, book: usize, id: u32, field: &str, args: &[CallArg]) -> Result<Value> {
        let order = name_of(&ORDERS, arg(args, 0, "order").ok_or_else(VbError::invalid_call)?, "order")?;
        let mut p = json!({"field": field, "order": order});
        if let Some(by) = text_arg(args, 1, "field")?.filter(|by| !same(by, field)) {
            p["by"] = json!(by);
        }
        self.set_on_pivot(book, id, "pivot.sort", p)
    }

    /// `Subtotals`: twelve switches, of which Celdas has the first (the function of the values).
    fn field_subtotals(&mut self, book: usize, id: u32, field: &str, now: bool, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let index = arg(args, 0, "index").map(Value::to_i32).transpose()?;
        if index.is_some_and(|i| !(1..=12).contains(&i)) {
            return Err(VbError::subscript());
        }
        let Some(v) = assign else {
            return Ok(match index {
                Some(i) => Value::Bool(i == 1 && now),
                None => Value::array(VArray::from_vec((1..=12).map(|i| Value::Bool(i == 1 && now)).collect(), 1)),
            });
        };
        let wanted: Vec<bool> = match (index, &v) {
            (Some(1), v) => vec![v.to_bool()?],
            (Some(_), v) => vec![now, v.to_bool()?],
            (None, Value::Array(a)) => a.borrow().data.iter().map(Value::to_bool).collect::<Result<_>>()?,
            (None, _) => return Err(VbError::type_mismatch()),
        };
        if wanted.iter().skip(1).any(|on| *on) {
            return Err(VbError::app("Celdas has only the automatic subtotals of a PivotTable (Subtotals(1))."));
        }
        let on = wanted.first().copied().unwrap_or(false);
        let top = self.pivot(book, id, |_, _, pt| if pt.subtotals { pt.subtotals_top } else { pt.layout != PivotLayout::Tabular })?;
        let mode = match (on, top) {
            (false, _) => "none",
            (true, true) => "top",
            (true, false) => "bottom",
        };
        self.set_on_pivot(book, id, "pivot.subtotals", json!({"field": field, "mode": mode}))
    }

    /// `CurrentPage`: the item a report filter shows, or `(All)`.
    fn current_page(&mut self, book: usize, id: u32, field: &Rc<str>, assign: Option<Value>) -> Result<Value> {
        let selected = self.pivot(book, id, |_, _, pt| {
            pages(pt).any(|f| same(f, field)).then(|| pt.filters.iter().find(|f| same(&f.source_col, field)).and_then(|f| f.selected.clone()))
        })?;
        let Some(selected) = selected else { return Err(cannot(if assign.is_some() { "set" } else { "get" }, "CurrentPage", "PivotField")) };
        match assign {
            None => {
                let page = match selected.as_deref() {
                    Some([one]) => Rc::from(one.as_str()),
                    _ => Rc::from("(All)"),
                };
                Ok(X::value(XObj::PivotItem(book, id, field.clone(), page)))
            }
            Some(v) => {
                let page = match object_of(&v) {
                    Some(XObj::PivotItem(_, _, _, label)) => label.to_string(),
                    _ => v.to_text()?,
                };
                if same(&page, "(All)") {
                    return self.set_on_pivot(book, id, "pivot.filter", json!({"field": &**field, "selected": null}));
                }
                let label = self
                    .item_labels(book, id, field)?
                    .into_iter()
                    .find(|l| same(l, &page))
                    .ok_or_else(|| cannot("set", "CurrentPage", "PivotField"))?;
                self.set_on_pivot(book, id, "pivot.filter", json!({"field": &**field, "selected": [label]}))
            }
        }
    }

    // ---- items

    /// The items of a field, in the order of its labels.
    fn item_labels(&mut self, book: usize, id: u32, field: &str) -> Result<Vec<String>> {
        self.pivot(book, id, |wb, i, pt| {
            let src = pv::read_source(wb, &pt.source, i).map_err(VbError::app)?;
            let col = src.col(field).ok_or_else(|| cannot("get", "PivotItems", "PivotField"))?;
            let f = on_axis(pt, field);
            let mut labels = pv::distinct_labels(wb, &src, col, f.map(|f| f.date_group).unwrap_or_default(), MAX_ITEMS);
            if f.is_some_and(|f| f.sort == celdas_model::PivotSort::Desc && f.sort_by.is_none()) {
                labels.reverse();
            }
            Ok(labels)
        })?
    }

    /// The labels that show, or `None` when they all do.
    fn shown_items(&mut self, book: usize, id: u32, field: &str) -> Result<Option<Vec<String>>> {
        self.pivot(book, id, |_, _, pt| pt.filters.iter().find(|f| same(&f.source_col, field)).and_then(|f| f.selected.clone()))
    }

    pub(super) fn item_list(&mut self, book: usize, id: u32, field: &Rc<str>, shown: Option<bool>) -> Result<Vec<Rc<str>>> {
        let picked = self.shown_items(book, id, field)?.map(|v| v.iter().map(|l| l.to_lowercase()).collect::<std::collections::HashSet<_>>());
        let is_shown = |l: &str| picked.as_ref().is_none_or(|p| p.contains(&l.to_lowercase()));
        Ok(self.item_labels(book, id, field)?.into_iter().filter(|l| shown.is_none_or(|s| s == is_shown(l))).map(Rc::from).collect())
    }

    pub(super) fn pivot_items_member(
        &mut self,
        book: usize,
        id: u32,
        field: &Rc<str>,
        shown: Option<bool>,
        name: &str,
        args: &[CallArg],
    ) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(i32::try_from(self.item_list(book, id, field, shown)?.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let list = self.item_list(book, id, field, shown)?;
                let found = match item_arg(args)? {
                    Item::Index(i) => list.get(i - 1).cloned(),
                    Item::Name(n) => list.into_iter().find(|l| same(l, &n)),
                };
                found.map(|l| X::value(XObj::PivotItem(book, id, field.clone(), l))).ok_or_else(|| cannot("get", "PivotItems", "PivotField"))
            }
            "parent" => Ok(X::value(XObj::PivotField(book, id, PivotKey::Source(field.clone())))),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn pivot_item_member(
        &mut self,
        book: usize,
        id: u32,
        field: &Rc<str>,
        label: &Rc<str>,
        name: &str,
        assign: Option<Value>,
    ) -> Result<Value> {
        match (name, assign) {
            ("" | "name" | "caption" | "value" | "sourcename", None) => Ok(Value::str(label)),
            ("parent", None) => Ok(X::value(XObj::PivotField(book, id, PivotKey::Source(field.clone())))),
            ("visible", None) => Ok(Value::Bool(self.shown_items(book, id, field)?.is_none_or(|v| v.iter().any(|l| same(l, label))))),
            ("visible", Some(v)) => {
                let on = v.to_bool()?;
                self.show_item(book, id, field, label, on)
            }
            ("position", None) => {
                let at =
                    self.item_labels(book, id, field)?.iter().position(|l| same(l, label)).ok_or_else(|| cannot("get", "Position", "PivotItem"))?;
                Ok(Value::Long(i32::try_from(at + 1).unwrap_or(i32::MAX)))
            }
            ("showdetail" | "drilleddown", assign) => {
                let folded = self.pivot(book, id, |_, _, pt| on_axis(pt, field).map(|f| f.collapsed_items.iter().any(|l| same(l, label))))?;
                let folded = folded.ok_or_else(|| cannot("get", "ShowDetail", "PivotItem"))?;
                match assign {
                    None => Ok(Value::Bool(!folded)),
                    Some(v) => {
                        self.set_on_pivot(book, id, "pivot.collapse", json!({"field": &**field, "items": [&**label], "collapse": !v.to_bool()?}))
                    }
                }
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    fn show_item(&mut self, book: usize, id: u32, field: &str, label: &str, on: bool) -> Result<Value> {
        let shown = self.shown_items(book, id, field)?;
        if shown.as_ref().is_none_or(|v| v.iter().any(|l| same(l, label))) == on {
            return Ok(Value::Empty);
        }
        let all = self.item_labels(book, id, field)?;
        let mut picked = shown.unwrap_or_else(|| all.clone());
        if on {
            picked.push(label.to_string());
        } else {
            picked.retain(|l| !same(l, label));
        }
        let kept: std::collections::HashSet<String> = picked.iter().map(|l| l.to_lowercase()).collect();
        let left = all.iter().filter(|l| kept.contains(&l.to_lowercase())).count();
        if left == 0 {
            // One item has to stay, as in Excel.
            return Err(cannot("set", "Visible", "PivotItem"));
        }
        let selected = if left == all.len() { Json::Null } else { json!(picked) };
        self.set_on_pivot(book, id, "pivot.filter", json!({"field": field, "selected": selected}))
    }
}

/// The members only a field of the rows or columns answers to.
const AXIS_MEMBERS: [&str; 10] = [
    "subtotals",
    "autosortorder",
    "autosortfield",
    "showdetail",
    "layoutform",
    "layoutcompactrow",
    "layoutsubtotallocation",
    "layoutblankline",
    "repeatlabels",
    "showallitems",
];

/// The place, from 0, that a 1-based `Position` names among `n`.
fn place(v: &Value, n: usize) -> Result<usize> {
    let at = usize::try_from(v.to_i32()?).ok().filter(|i| (1..=n).contains(i));
    at.map(|i| i - 1).ok_or_else(|| cannot("set", "Position", "PivotField"))
}
