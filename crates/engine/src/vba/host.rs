//! The Excel object model a VBA macro runs against: the workbook the macro belongs to, any
//! workbook it creates, and the dialogs and files around them.
//!
//! Every change goes through the engine's own commands, so a macro obeys sheet protection, keeps
//! formulas calculating and leaves one undo step. Cell writes wait in a buffer and go in as a few
//! blocks just before anything needs to see them: a loop that writes a table cell by cell costs one
//! command, not thousands.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use celdas_core::{CellError, CellRef, RangeRef, Value as Cv};
use celdas_vba::forms::{FormAction, FormView};
use celdas_vba::{CallArg, Disk, EventCall, Host, Memory, Obj, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::consts::excel_constant;
use super::dialogs::Dialog;
use super::events::Handlers;
use super::files::Files;
use super::fso::Streams;
use super::objects::{RangeObj, ShapeKey, SortId, Span, X, XObj};
use super::tape::Tape;
use crate::{EngineError, Session};

type Result<T> = std::result::Result<T, VbError>;

/// A `MsgBox` the macro showed: the run collects them for whoever started it.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub title: String,
    pub text: String,
    /// `stop`, `question`, `exclamation` or `information`.
    pub icon: Option<&'static str>,
}

impl Message {
    pub fn json(&self) -> Json {
        json!({"title": self.title, "text": self.text, "icon": self.icon})
    }
}

/// Most cells a macro may hold in its write buffer before it goes into the workbook.
const PENDING_LIMIT: usize = 400_000;
/// Most cells one assignment may write (a whole column of values is the practical largest).
pub(super) const WRITE_LIMIT: u64 = 2_000_000;

/// Buffered cell writes of one sheet, by (row, column).
type Cells = BTreeMap<(u32, u32), Json>;
/// A run of cell rows to write: the row and its runs of (first column, values).
type Row = (u32, Vec<(u32, Vec<Json>)>);

pub struct ExcelHost<'a> {
    pub(super) s: &'a mut Session,
    /// Workbooks the macro created (`Workbooks.Add`); book `n` is `books[n - 1]`. Book 0 is the
    /// workbook the macro lives in.
    pub(super) books: Vec<Option<Session>>,
    pub(super) active_book: usize,
    /// Cells written and not yet in the workbook: (book, sheet) → (row, col) → value.
    pending: BTreeMap<(usize, Rc<str>), Cells>,
    pending_cells: usize,
    pub messages: Vec<Message>,
    /// `Application.Caller`: the shape that was clicked.
    pub caller: Option<String>,
    /// Properties of `Application` a macro sets and reads back (`ScreenUpdating`…).
    pub(super) props: HashMap<String, Value>,
    /// The caption a value field of a PivotTable got after the one a macro holds it by (lower case).
    pub(super) pivot_captions: HashMap<(usize, u32, String), Rc<str>>,
    pub(super) files: Files,
    /// The text streams of its FileSystemObject.
    pub(super) streams: Streams,
    /// Charts the macro made with a smooth-line type, so the series it adds are smooth too.
    pub(super) smooth: std::collections::HashSet<(usize, Rc<str>, u32)>,
    /// Files the macro wrote, for the run's report.
    pub written: Vec<String>,
    /// The sorts it is setting up (`Worksheet.Sort`).
    pub(super) sorts: HashMap<SortId, super::sorting::SortState>,
    /// Sheets whose conditional formats changed their order of precedence.
    pub(super) reordered: std::collections::BTreeSet<(usize, Rc<str>)>,
    /// The chart the macro activated or selected.
    pub(super) active_chart: Option<ShapeKey>,
    /// `Application.EnableEvents`.
    pub(super) events_on: bool,
    /// The event procedures of the workbook, when they may run; `None` without any.
    pub(super) handlers: Option<std::sync::Arc<Handlers>>,
    /// Event procedures to run after the current statement.
    pub(super) events: VecDeque<EventCall>,
    /// What the run was answered and found out, when it may be run again ([`super::ask`]).
    pub(super) tape: Tape,
    /// What macros left to be run later; the session takes it when the run ends well.
    pub(super) hooks: super::hooks::Hooks,
    /// The button that started the macro (`CommandBars.ActionControl`).
    pub(super) action_control: Option<u32>,
    /// `Application.FileDialog`, by type.
    pub(super) dialogs: HashMap<i32, Dialog>,
}

pub(super) fn engine_err(e: EngineError) -> VbError {
    match e {
        EngineError::Other(m) => VbError::app(m),
        other => VbError::app(other.to_string()),
    }
}

/// Sheet and workbook names compare ignoring case in every script, accents included.
pub(super) fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// The VBA number of a cell error (`CVErr`).
pub(super) fn error_number(e: CellError) -> i32 {
    match e {
        CellError::Null => 2000,
        CellError::Div0 => 2007,
        CellError::Value => 2015,
        CellError::Ref => 2023,
        CellError::Name => 2029,
        CellError::Num => 2036,
        CellError::NA => 2042,
        _ => 2015,
    }
}

fn error_from_number(n: i32) -> CellError {
    match n {
        2000 => CellError::Null,
        2007 => CellError::Div0,
        2023 => CellError::Ref,
        2029 => CellError::Name,
        2036 => CellError::Num,
        2042 => CellError::NA,
        _ => CellError::Value,
    }
}

/// A cell's value as the macro sees it. A number in a date format is a date.
pub(super) fn to_vba(v: &Cv, date: bool) -> Value {
    match v {
        Cv::Empty => Value::Empty,
        Cv::Number(n) if date => Value::Date(*n),
        Cv::Number(n) => Value::Double(*n),
        Cv::Text(t) => Value::str(t),
        Cv::Bool(b) => Value::Bool(*b),
        Cv::Error(e) => Value::Error(error_number(*e)),
        Cv::Array(a) => a.get(0, 0).map_or(Value::Empty, |x| to_vba(x, false)),
    }
}

/// What the macro assigned, as the input a cell takes. Text goes through typed input (as typing
/// does), so `"1.5"` becomes a number and `"=A1"` a formula.
pub(super) fn to_json(v: &Value) -> Result<Json> {
    Ok(match v {
        Value::Empty | Value::Null | Value::Missing => Json::Null,
        Value::Bool(b) => Json::Bool(*b),
        Value::Byte(n) => json!(*n),
        Value::Int(n) => json!(*n),
        Value::Long(n) => json!(*n),
        Value::Single(n) => number_json(f64::from(*n)),
        Value::Double(n) | Value::Date(n) => number_json(*n),
        Value::Currency(_) => number_json(v.to_f64()?),
        Value::Str(s) => Json::String(s.to_string()),
        Value::Error(n) => Json::String(error_from_number(*n).as_str().to_string()),
        Value::Array(_) | Value::Object(_) => return Err(VbError::type_mismatch()),
    })
}

fn number_json(n: f64) -> Json {
    serde_json::Number::from_f64(n).map_or_else(|| Json::String("#NUM!".into()), Json::Number)
}

/// The 2-D shape of an array a macro assigned: rows of values. A one-dimensional array is a row.
pub(super) fn array_rows(v: &Value) -> Option<Vec<Vec<Value>>> {
    let Value::Array(a) = v else { return None };
    let a = a.borrow();
    match a.bounds.as_slice() {
        [(lo, hi)] => Some(vec![(*lo..=*hi).filter_map(|i| a.get(&[i]).ok()).collect()]),
        [(rl, rh), (cl, ch)] => Some((*rl..=*rh).map(|r| (*cl..=*ch).filter_map(|c| a.get(&[r, c]).ok()).collect()).collect()),
        _ => None,
    }
}

impl<'a> ExcelHost<'a> {
    pub fn new(s: &'a mut Session) -> ExcelHost<'a> {
        let (events_on, handlers) = (!s.vba_events_off, super::events::active(s));
        let hooks = s.vba_hooks.clone();
        ExcelHost {
            s,
            hooks,
            action_control: None,
            books: Vec::new(),
            active_book: 0,
            pending: BTreeMap::new(),
            pending_cells: 0,
            messages: Vec::new(),
            caller: None,
            props: HashMap::new(),
            pivot_captions: HashMap::new(),
            files: Files::default(),
            streams: Streams::default(),
            smooth: Default::default(),
            written: Vec::new(),
            sorts: HashMap::new(),
            reordered: Default::default(),
            active_chart: None,
            events_on,
            handlers,
            events: VecDeque::new(),
            tape: Tape::default(),
            dialogs: HashMap::new(),
        }
    }

    /// Takes over the variables of earlier runs, with what those used up: the workbooks they made
    /// are closed.
    pub(super) fn start_from(&mut self, (memory, books, streams): (Memory, usize, u32)) -> Memory {
        self.books.resize_with(books, || None);
        self.streams.next = streams;
        memory
    }

    /// How many workbooks were made and how many streams were opened, up to now.
    pub(super) fn used(&self) -> (usize, u32) {
        (self.books.len(), self.streams.next)
    }

    pub(super) fn session(&mut self, book: usize) -> Result<&mut Session> {
        if book == 0 {
            return Ok(&mut *self.s);
        }
        self.books.get_mut(book - 1).and_then(Option::as_mut).ok_or_else(|| VbError::app("That workbook is closed."))
    }

    fn session_ref(&self, book: usize) -> Result<&Session> {
        if book == 0 {
            return Ok(&*self.s);
        }
        self.books.get(book - 1).and_then(Option::as_ref).ok_or_else(|| VbError::app("That workbook is closed."))
    }

    /// Runs engine command `id` on workbook `book` after the buffered writes went in.
    pub(super) fn run(&mut self, book: usize, id: &str, params: Json) -> Result<Json> {
        self.flush()?;
        let watch = match self.handlers.clone() {
            Some(h) if self.tells(book) => super::events::Watch::start(self.session(book)?, &h, false),
            _ => None,
        };
        // What the macro may change anyway (`Protect UserInterfaceOnly:=True`) is open while its
        // command runs.
        let open = if ["review.", "file.", "sheet."].iter().any(|p| id.starts_with(p)) { Vec::new() } else { self.open_for_macro(book)? };
        let result = self.session(book)?.execute(id, params).map_err(engine_err);
        self.close_again(book, open)?;
        if let Some(watch) = watch {
            let happened = watch.finish(self.session(book)?);
            if result.is_ok() {
                self.queue_events(book, happened);
            }
        }
        result
    }

    /// Does something with the disk that a run that starts again must not do, or see, a second time.
    /// What opens a stream (`opens`) runs again: the parts of it that reach the disk are kept apart.
    fn on_disk<T: Clone + 'static>(&mut self, opens: bool, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if opens {
            return f(self);
        }
        if let Some(known) = self.tape.recall("files") {
            return known;
        }
        let r = f(self);
        self.tape.record("files", &r);
        r
    }

    /// `args` with each object as its value: a cell's value, a file's or folder's path.
    pub(super) fn plain_args(&mut self, args: &[CallArg]) -> Result<Vec<CallArg>> {
        let mut out = args.to_vec();
        for a in &mut out {
            match super::app::object_of(&a.value) {
                Some(XObj::Range(r)) => a.value = self.range_member(&r, "value", &[], None)?,
                Some(XObj::File(p) | XObj::Folder(p)) => a.value = Value::str(&p),
                _ => {}
            }
        }
        Ok(out)
    }

    /// The name `name` has in workbook `book` (found ignoring case), or an error that says there is no such sheet.
    pub(super) fn canonical_sheet(&self, book: usize, name: &str) -> Result<Rc<str>> {
        let d = self.session_ref(book)?.doc().map_err(engine_err)?;
        d.wb.sheets
            .iter()
            .find(|sh| same_name(&sh.name, name))
            .map(|sh| Rc::from(sh.name.as_str()))
            .ok_or_else(|| VbError::new(9, "Subscript out of range"))
    }

    /// What a code name stands for in the workbook the macro lives in: `ThisWorkbook` (or the
    /// name the file gave it) is the workbook, `Sheet1` the sheet that carries that code name,
    /// wherever it is now and whatever it is called. `name` is lower case.
    pub(super) fn code_name_object(&self, name: &str) -> Option<Value> {
        let d = self.session_ref(0).ok()?.doc().ok()?;
        if d.wb.code_name.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(name)) {
            return Some(X::value(XObj::Workbook(0)));
        }
        d.wb.sheets
            .iter()
            .find(|s| s.code_name.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(name)))
            .map(|s| X::value(XObj::Sheet(0, Rc::from(s.name.as_str()))))
    }

    pub(super) fn sheet_names(&self, book: usize) -> Result<Vec<String>> {
        Ok(self.session_ref(book)?.doc().map_err(engine_err)?.wb.sheets.iter().map(|s| s.name.clone()).collect())
    }

    pub(super) fn active_sheet_name(&self, book: usize) -> Result<Rc<str>> {
        let d = self.session_ref(book)?.doc().map_err(engine_err)?;
        d.wb.sheet(d.wb.active_sheet()).map(|s| Rc::from(s.name.as_str())).ok_or_else(|| VbError::app("The workbook has no sheets."))
    }

    /// Reads from sheet `sheet` of `book`: `f` sees the sheet as it is now.
    pub(super) fn with_sheet<R>(
        &mut self,
        book: usize,
        sheet: &str,
        f: impl FnOnce(&celdas_model::Sheet, &celdas_model::Workbook) -> R,
    ) -> Result<R> {
        let d = self.session_ref(book)?.doc().map_err(engine_err)?;
        let i = d.wb.sheets.iter().position(|sh| sh.name == sheet).ok_or_else(|| VbError::new(9, "Subscript out of range"))?;
        let sh = d.wb.sheet(i).ok_or_else(VbError::subscript)?;
        Ok(f(sh, &d.wb))
    }

    // ---- the write buffer

    pub(super) fn queue_write(&mut self, book: usize, sheet: &Rc<str>, at: CellRef, v: Json) -> Result<()> {
        let rows = self.pending.entry((book, sheet.clone())).or_default();
        if rows.insert((at.row, at.col), v).is_none() {
            self.pending_cells += 1;
        }
        if self.pending_cells > PENDING_LIMIT {
            self.flush()?;
        }
        Ok(())
    }

    /// The value waiting for a cell, when it is one a read can answer without the workbook.
    pub(super) fn pending_value(&self, book: usize, sheet: &Rc<str>, at: CellRef) -> Option<Value> {
        let v = self.pending.get(&(book, sheet.clone()))?.get(&(at.row, at.col))?;
        match v {
            Json::Null => Some(Value::Empty),
            Json::Bool(b) => Some(Value::Bool(*b)),
            Json::Number(n) => n.as_f64().map(Value::Double),
            _ => None,
        }
    }

    /// Puts the buffered writes into their workbooks as blocks of rows with the same columns.
    pub(super) fn flush(&mut self) -> Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let pending = std::mem::take(&mut self.pending);
        self.pending_cells = 0;
        for ((book, sheet), cells) in pending {
            for (start, rows) in blocks(&cells) {
                let params = json!({"sheet": &*sheet, "range": start.a1(), "values": rows});
                let open = self.open_for_macro(book)?;
                let result = self.session(book)?.execute("range.setValues", params).map_err(engine_err);
                self.close_again(book, open)?;
                result?;
            }
        }
        Ok(())
    }

    /// Closes everything the macro opened and puts the buffered writes in.
    pub fn finish(&mut self) -> Result<()> {
        self.flush()?;
        self.order_rules()?;
        self.s.vba_events_off = !self.events_on;
        self.close_streams()?;
        self.s.vba_hooks = std::mem::take(&mut self.hooks);
        Ok(())
    }

    pub(super) fn range_obj(&self, book: usize, sheet: Rc<str>, r: RangeRef, span: Span) -> Value {
        X::value(XObj::Range(RangeObj { book, sheet, r, span, more: None }))
    }

    /// The directory the workbook was opened from (`ThisWorkbook.Path`).
    pub(super) fn book_dir(&self, book: usize) -> String {
        let Some(path) = self.session_ref(book).ok().and_then(|s| s.doc().ok()).and_then(|d| d.path.clone()) else { return String::new() };
        let norm = path.replace('\\', "/");
        let dir = norm.rsplit_once('/').map_or("", |(d, _)| d);
        if cfg!(windows) { dir.replace('/', "\\") } else { dir.to_string() }
    }

    pub(super) fn book_file_name(&self, book: usize) -> String {
        let Ok(d) = self.session_ref(book).and_then(|s| s.doc().map_err(engine_err)) else { return String::new() };
        match &d.path {
            Some(p) => p.replace('\\', "/").rsplit('/').next().unwrap_or("").to_string(),
            None => d.display_title(),
        }
    }
}

/// Rectangles of the cells that have a value: consecutive rows with the same run of columns join.
fn blocks(cells: &BTreeMap<(u32, u32), Json>) -> Vec<(CellRef, Vec<Vec<Json>>)> {
    // Each row's runs of adjacent columns, as (first column, values).
    let mut rows: Vec<Row> = Vec::new();
    for (&(row, col), v) in cells {
        if rows.last().is_none_or(|(r, _)| *r != row) {
            rows.push((row, Vec::new()));
        }
        let Some((_, runs)) = rows.last_mut() else { continue };
        match runs.last_mut() {
            Some((first, vals)) if first.saturating_add(vals.len() as u32) == col => vals.push(v.clone()),
            _ => runs.push((col, vec![v.clone()])),
        }
    }
    let mut out: Vec<(CellRef, Vec<Vec<Json>>, u32, usize)> = Vec::new();
    for (row, runs) in rows {
        for (col, vals) in runs {
            // Joins the block just above when its last row is right above this one and it spans these columns.
            let joined = out.last_mut().filter(|(at, rows, c, w)| *c == col && *w == vals.len() && at.row.saturating_add(rows.len() as u32) == row);
            match joined {
                Some((_, rows, ..)) => rows.push(vals),
                None => {
                    let width = vals.len();
                    out.push((CellRef::new(row, col), vec![vals], col, width));
                }
            }
        }
    }
    out.into_iter().map(|(at, rows, ..)| (at, rows)).collect()
}

impl ExcelHost<'_> {
    /// What is left of `… = value` once a property answered: one that took the value answers
    /// nothing, one that gave cells (`Range("A1") = 1`, `c.Offset(1, 0) = 2`) has it written in
    /// them, and any other can only be read.
    fn assigned(&mut self, name: &str, got: Value, assign: Option<Value>) -> Result<Value> {
        let Some(value) = assign else { return Ok(got) };
        match super::app::object_of(&got) {
            _ if matches!(got, Value::Empty) => Ok(got),
            Some(XObj::Range(r)) => {
                let value = match super::app::object_of(&value) {
                    Some(XObj::Range(from)) => self.range_member(&from, "value", &[], None)?,
                    _ => value,
                };
                self.range_member(&r, "value", &[], Some(value))
            }
            _ if name.is_empty() => Err(VbError::no_member("=")),
            _ => Err(VbError::app(format!("The property '{name}' can only be read."))),
        }
    }

    fn member_of(&mut self, obj: &Obj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let Some(x) = obj.downcast::<X>() else { return Err(VbError::no_member(name)) };
        let x = x.0.clone();
        // A range assigned to a property stands for its value, except where the property takes the range itself.
        let takes_range = matches!(&x, XObj::Series(..)) && matches!(name, "xvalues" | "values" | "name");
        let assign = match assign {
            Some(Value::Object(Some(o))) if !takes_range => match o.downcast::<X>().map(|v| v.0.clone()) {
                Some(XObj::Range(src)) => Some(self.range_member(&src, "value", &[], None)?),
                _ => Some(Value::Object(Some(o))),
            },
            other => other,
        };
        // `Series.Values(3)`: the third of them.
        if matches!((&x, name), (XObj::Series(..), "values" | "xvalues") | (XObj::Filter(..), "criteria1" | "criteria2"))
            && assign.is_none()
            && let Some(i) = arg(args, 0, "index")
        {
            let i = i.to_i32()?;
            return match self.member(obj, name, &[], None)? {
                Value::Array(a) => {
                    let a = a.borrow();
                    let at = a.offset(&[i])?;
                    a.data.get(at).cloned().ok_or_else(VbError::subscript)
                }
                _ => Err(VbError::type_mismatch()),
            };
        }
        // `ListRows(2).Range(1, 2)`: the arguments are the range's, not the property's.
        let of_a_table = matches!(
            &x,
            XObj::ListObject(..) | XObj::ListColumn(..) | XObj::ListRow(..) | XObj::AutoFilter(..) | XObj::PivotTable(..) | XObj::PivotField(..)
        );
        if of_a_table && !args.is_empty() && (name.ends_with("range") || name.starts_with("tablerange") || name == "total") {
            return match super::app::object_of(&self.member(obj, name, &[], None)?) {
                Some(XObj::Range(r)) => self.range_member(&r, "item", args, assign),
                _ => Err(VbError::new(91, "Object variable or With block variable not set")),
            };
        }
        match x {
            XObj::AutoFilter(b, n, t) if name == "filters" && !args.is_empty() => self.filters_member(b, &n, t, "item", args),
            XObj::Application => self.application(name, args, assign),
            XObj::WorksheetFunction => self.function_member(name, args),
            XObj::Workbooks => self.workbooks_member(name, args),
            XObj::CommandBars => self.command_bars_member(name, args),
            XObj::CommandBar(b) => self.command_bar_member(&b, name, args, assign),
            XObj::CommandBarControls(b, parent) => self.bar_controls_member(&b, parent, name, args),
            XObj::CommandBarControl(id) => self.control_member(id, name, args, assign),
            XObj::Shell => self.shell_member(name, args),
            XObj::FileDialog(kind) => self.file_dialog_member(kind, name, args, assign),
            XObj::FileFilters(kind) => self.file_filters_member(kind, name, args),
            XObj::SelectedItems(kind) => self.selected_items_member(kind, name, args),
            XObj::FileSystem => {
                let args = self.plain_args(args)?;
                let opens = matches!(name, "createtextfile" | "opentextfile");
                self.on_disk(opens, |h| h.fso_member(name, &args))
            }
            XObj::File(_) | XObj::Folder(_) | XObj::Entries(..) | XObj::TextStream(_) => {
                let args = self.plain_args(args)?;
                let opens = matches!(x, XObj::TextStream(_)) || matches!(name, "createtextfile" | "openastextstream");
                self.on_disk(opens, |h| match x {
                    XObj::File(p) => h.entry_member(&p, false, name, &args, assign),
                    XObj::Folder(p) => h.entry_member(&p, true, name, &args, assign),
                    XObj::Entries(p, folders) => h.entries_member(&p, folders, name, &args),
                    XObj::TextStream(id) => h.stream_member(id, name, &args),
                    _ => Err(VbError::no_member(name)),
                })
            }
            XObj::Workbook(b) => self.workbook_member(b, name, args, assign),
            XObj::Sheets(b) => self.sheets_member(b, name, args),
            XObj::Sheet(b, n) => self.sheet_member(b, &n, name, args, assign),
            XObj::Range(r) => self.range_member(&r, name, args, assign),
            XObj::Areas(r) => self.areas_member(&r, name, args),
            XObj::AutoFilter(b, n, t) => self.auto_filter_member(b, &n, t, name),
            XObj::Filters(b, n, t) => self.filters_member(b, &n, t, name, args),
            XObj::Filter(b, n, t, i) => self.filter_member(b, &n, t, i, name),
            XObj::Tab(b, n) => self.tab_member(b, &n, name, assign),
            XObj::ListObjects(b, n) => self.list_objects_member(b, &n, name, args),
            XObj::ListObject(b, id) => self.list_object_member(b, id, name, args, assign),
            XObj::ListColumns(b, id) => self.list_columns_member(b, id, name, args),
            XObj::ListColumn(b, id, i) => self.list_column_member(b, id, i, name, assign),
            XObj::ListRows(b, id) => self.list_rows_member(b, id, name, args),
            XObj::ListRow(b, id, i) => self.list_row_member(b, id, i, name),
            XObj::PivotCaches(b) => self.pivot_caches_member(b, name, args),
            XObj::PivotCache(b, source) => self.pivot_cache_member(b, &source, name, args, assign),
            XObj::PivotTables(b, n) => self.pivot_tables_member(b, &n, name, args),
            XObj::PivotTable(b, id) => self.pivot_table_member(b, id, name, args, assign),
            XObj::PivotFields(b, id, set) => self.pivot_fields_member(b, id, set, name, args),
            XObj::PivotField(b, id, key) => self.pivot_field_member(b, id, &key, name, args, assign),
            XObj::PivotItems(b, id, f, shown) => self.pivot_items_member(b, id, &f, shown, name, args),
            XObj::PivotItem(b, id, f, label) => self.pivot_item_member(b, id, &f, &label, name, assign),
            XObj::Names(b, n) => self.names_member(b, n, name, args),
            XObj::Name(b, n, d) => self.name_member(b, n, &d, name, assign),
            XObj::Font(r) => self.font_member(&r, name, assign),
            XObj::Interior(r) => self.interior_member(&r, name, assign),
            XObj::Borders(r, i) => self.borders_member(&r, i, name, args, assign),
            XObj::Shapes(b, n) => self.shapes_member(b, &n, name, args),
            XObj::Shape(k) => self.shape_member(&k, name, args, assign),
            XObj::TextFrame(k) => self.text_frame_member(&k, name, args, assign),
            XObj::TextRange(k) => self.text_range_member(&k, name, args, assign),
            XObj::Chart(k) => self.chart_member(&k, name, args, assign),
            XObj::Rules(r) => self.rules_member(&r, name, args),
            XObj::Rule(k) => self.rule_member(&k, name, args, assign),
            XObj::Stops(k) => self.stops_member(&k, name, args),
            XObj::Stop(k, i) => self.stop_member(&k, i, name, args, assign),
            XObj::StopColor(k, i) => self.stop_color(&k, i, name, assign),
            XObj::IconSets(b) => self.icon_sets_member(b, name, args),
            XObj::IconSet(i) => super::rules::icon_set_member(i, name, args),
            XObj::Icon(set, i) => super::rules::icon_member(set, i, name),
            XObj::Validation(r) => self.validation_member(&r, name, args, assign),
            XObj::Sort(id) => self.sort_member(&id, name, args, assign),
            XObj::SortFields(id) => self.sort_fields_member(&id, name, args),
            XObj::SortField(id, i) => self.sort_field_member(&id, i, name, args, assign),
            XObj::SortOnValue(id, i) => self.sort_on_value(&id, i, name, assign),
            XObj::ChartObjects(b, n) => self.chart_objects_member(b, &n, name, args),
            XObj::Axis(k, x) => self.axis_member(&k, x, name, assign),
            XObj::AxisTitle(k, x) => self.axis_title_member(&k, x, name, assign),
            XObj::TickLabels(k, x) => self.tick_labels_member(&k, x, name, assign),
            XObj::Legend(k) => self.legend_member(&k, name, assign),
            XObj::Paint(k, i, part) => self.paint_member(&k, i, part, name, assign),
            XObj::SeriesCollection(k) => self.series_collection_member(&k, name, args),
            XObj::Series(k, i) => self.series_member(&k, i, name, assign),
            XObj::ChartTitle(k) => self.chart_title_member(&k, name, assign),
        }
    }
}

impl Host for ExcelHost<'_> {
    fn member(&mut self, obj: &Obj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let value = assign.clone();
        let got = self.member_of(obj, name, args, assign)?;
        self.assigned(name, got, value)
    }

    fn global(&mut self, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Option<Value>> {
        if args.is_empty()
            && assign.is_none()
            && let Some(c) = excel_constant(name)
        {
            return Ok(Some(Value::Long(c)));
        }
        let book = self.active_book;
        let v = match name {
            "application" => X::value(XObj::Application),
            "thisworkbook" => X::value(XObj::Workbook(0)),
            "activeworkbook" => X::value(XObj::Workbook(book)),
            "workbooks" if args.is_empty() => X::value(XObj::Workbooks),
            "workbooks" => self.workbooks_member("item", args)?,
            "activesheet" => {
                let n = self.active_sheet_name(book)?;
                X::value(XObj::Sheet(book, n))
            }
            "sheets" | "worksheets" if args.is_empty() => X::value(XObj::Sheets(book)),
            "sheets" | "worksheets" => self.sheets_member(book, "item", args)?,
            "range" | "cells" | "rows" | "columns" | "selection" | "activecell" | "usedrange" => {
                let n = self.active_sheet_name(book)?;
                let got = self.sheet_member(book, &n, name, args, None)?;
                return self.assigned(name, got, assign).map(Some);
            }
            _ => match self.code_name_object(name) {
                Some(v) => v,
                // Every member of Application can be written without `Application.`
                // (`WorksheetFunction.Sum`, `Evaluate("1+1")`, `Calculation = xlCalculationManual`).
                None => {
                    let got = match self.app_member(name, args, assign.clone()) {
                        Err(e) if e.number == 438 => return Ok(None),
                        r => r?,
                    };
                    return self.assigned(name, got, assign).map(Some);
                }
            },
        };
        if assign.is_some() {
            return Err(VbError::new(
                451,
                format!("Property let procedure not defined and property get procedure did not return an object: '{name}'"),
            ));
        }
        Ok(Some(v))
    }

    fn takes_value(&self, name: &str) -> bool {
        matches!(name, "activecell" | "selection" | "cells" | "rows" | "columns")
    }

    fn module_object(&mut self, module: &str) -> Option<Value> {
        self.code_name_object(&module.to_ascii_lowercase())
    }

    fn next_event(&mut self) -> Option<EventCall> {
        self.events.pop_front()
    }

    fn enumerate(&mut self, obj: &Obj) -> Result<Vec<Value>> {
        let Some(x) = obj.downcast::<X>() else { return Err(VbError::new(438, "This object cannot be enumerated")) };
        match x.0.clone() {
            XObj::Range(r) => self.range_cells(&r),
            XObj::Areas(r) => Ok(r.areas().into_iter().map(|a| X::value(XObj::Range(r.area(a)))).collect()),
            XObj::Names(b, n) => Ok(self.name_list(b, n.as_deref())?.into_iter().map(X::value).collect()),
            XObj::Sheets(b) => self.sheet_names(b)?.into_iter().map(|n| Ok(X::value(XObj::Sheet(b, Rc::from(n.as_str()))))).collect(),
            XObj::Shapes(b, n) => self.shape_list(b, &n),
            XObj::SeriesCollection(k) => self.series_list(&k),
            XObj::Rules(r) => Ok(self.rules_of(&r)?.into_iter().map(|k| X::value(XObj::Rule(k))).collect()),
            XObj::SortFields(id) => Ok(self.sort_field_list(&id)),
            XObj::ChartObjects(b, n) => Ok(self.charts_of(b, &n)?.into_iter().map(|(k, _)| X::value(XObj::Shape(k))).collect()),
            XObj::ListObjects(b, n) => Ok(self.table_ids(b, &n)?.into_iter().map(|id| X::value(XObj::ListObject(b, id))).collect()),
            XObj::ListColumns(b, id) => Ok((0..self.table(b, id, |_, t| t.range.width())?).map(|i| X::value(XObj::ListColumn(b, id, i))).collect()),
            XObj::ListRows(b, id) => Ok((0..self.table_rows(b, id)?).map(|i| X::value(XObj::ListRow(b, id, i))).collect()),
            XObj::PivotCaches(b) => Ok(self.cache_list(b)?.into_iter().map(|s| X::value(XObj::PivotCache(b, s))).collect()),
            XObj::PivotTables(b, n) => self.pivot_list(b, &n),
            XObj::PivotFields(b, id, set) => Ok(self.field_keys(b, id, set)?.into_iter().map(|k| X::value(XObj::PivotField(b, id, k))).collect()),
            XObj::PivotItems(b, id, f, shown) => {
                let items = self.item_list(b, id, &f, shown)?;
                Ok(items.into_iter().map(|l| X::value(XObj::PivotItem(b, id, f.clone(), l))).collect())
            }
            XObj::Entries(p, folders) => self.on_disk(false, |_| super::fso::entry_list(&p, folders)),
            XObj::SelectedItems(kind) => Ok(self.selected_items(kind)),
            XObj::CommandBars => Ok(self.bar_list()),
            XObj::CommandBarControls(b, parent) => Ok(self.control_list(&b, parent)),
            XObj::Workbooks => Ok(std::iter::once(0)
                .chain(self.books.iter().enumerate().filter(|(_, s)| s.is_some()).map(|(i, _)| i + 1))
                .map(|b| X::value(XObj::Workbook(b)))
                .collect()),
            _ => Err(VbError::new(438, "This object cannot be enumerated")),
        }
    }

    fn create_object(&mut self, prog_id: &str) -> Result<Value> {
        match prog_id {
            "wscript.shell" => Ok(X::value(XObj::Shell)),
            "filesystemobject" => Ok(X::value(XObj::FileSystem)),
            other => Err(VbError::new(429, format!("ActiveX component can't create object: '{other}'"))),
        }
    }

    fn msg_box(&mut self, prompt: &str, buttons: i32, title: &str) -> Result<i32> {
        self.message_box(prompt, buttons, title)
    }

    fn shows_forms(&self) -> bool {
        self.tape.can_ask()
    }

    fn show_form(&mut self, form: &FormView) -> Result<Vec<FormAction>> {
        if !self.tape.can_ask() {
            return Err(VbError::app(format!("The form {} needs somebody to answer it, and this macro runs unattended.", form.name)));
        }
        let question = super::forms::question(form);
        let answer = self.ask(question.clone(), || Json::Null)?;
        super::forms::actions(&question, &answer).map_err(VbError::app)
    }

    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Result<Option<String>> {
        let question = json!({"kind": "input", "text": prompt, "title": title, "default": default});
        let answer = self.ask(question, || Json::String(default.to_string()))?;
        Ok(answer.as_str().map(str::to_string))
    }

    fn now(&mut self) -> f64 {
        self.tape.now()
    }

    fn pausing(&mut self) {
        self.tape.pause();
    }

    fn read_file(&mut self, path: &str) -> Result<Vec<u8>> {
        self.files.read(&mut self.tape, path)
    }

    fn write_file(&mut self, path: &str, bytes: &[u8], done: bool) -> Result<()> {
        let path = self.files.write(&mut self.tape, path, bytes)?;
        if done {
            self.written.push(path);
        }
        Ok(())
    }

    fn disk(&mut self, what: Disk<'_>) -> Result<Value> {
        self.files.disk(&mut self.tape, what)
    }

    fn dir(&mut self, pattern: &str, attributes: i32) -> Result<String> {
        self.files.dir(&mut self.tape, pattern, attributes)
    }

    fn environ(&mut self, name: &str) -> String {
        super::files::environ(name)
    }
}

/// An optional argument as text.
pub(super) fn text_arg(args: &[CallArg], i: usize, name: &str) -> Result<Option<String>> {
    arg(args, i, name).map(Value::to_text).transpose()
}
