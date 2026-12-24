// SPDX-License-Identifier: MIT OR Apache-2.0
//! Event procedures: the code behind ThisWorkbook and the sheets that runs on its own
//! (`Worksheet_Change`, `Workbook_Open`…).
//!
//! They are set off from two places. While a macro runs, what each of its statements did is turned
//! into calls the interpreter makes before the next statement ([`ExcelHost::queue_events`]). When a
//! person (or a script, or an agent) runs a command, [`begin`] and [`after`] around it do the same,
//! and the changes the procedures make join that command's undo step.
//!
//! A macro can write files, so nothing here runs in a workbook opened from a file until the person
//! allowed that workbook's macros to run on their own (`vba.enableEvents`). That is a permission of
//! its own: having allowed one macro from the Macros dialog doesn't grant it, and changing the
//! project's code ends it until its macros are allowed again.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use celdas_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};
use celdas_formula::adjust::{Axis, Edit};
use celdas_model::Workbook;
use celdas_vba::{EventCall, ModuleKind, Obj, Project, Value};
use serde_json::{Value as Json, json};

use super::ask::{self, Calls, Then, Work};
use super::host::ExcelHost;
use super::objects::{RangeObj, Span, X, XObj};
use crate::cmd::{bool_param, str_param};
use crate::macros::run::content_differs;
use crate::{EngineError, HistoryEntry, Result, Selection, Session, Trust, UiRequest};

/// Statements the event procedures of one command may run: they start without being asked for, so
/// a runaway one is stopped much sooner than a macro.
const MAX_STEPS: u64 = 20_000_000;
/// Areas a `Target` keeps; a change scattered over more cells is given as the block around it.
const MAX_TARGET_AREAS: usize = 2_000;
/// Cells looked at to work out a `Target`; past this it is the block around the change.
const MAX_TARGET_CELLS: usize = 200_000;

/// Marks, in [`Session::macro_approvals`], a workbook whose macros may run on their own.
const APPROVAL: &str = "vba-events";

/// The event procedures of a project, as (module, procedure) in lower case.
#[derive(Debug, Default)]
pub(crate) struct Handlers {
    procs: HashSet<(String, String)>,
    /// The same as `Module.Procedure`, spelled as in the code, in project order.
    names: Vec<String>,
    /// `Auto_Open` of a standard module, as `Module.Procedure`.
    auto_open: Option<String>,
    /// The events, in lower case, that a `WithEvents` variable of the project answers to.
    heard: HashSet<String>,
}

impl Handlers {
    fn read(bytes: &[u8]) -> Handlers {
        let mut out = Handlers::default();
        let Ok(project) = Project::from_bin(bytes) else { return out };
        let is_class = |module: &str| project.modules.iter().any(|m| m.name == module && m.kind == ModuleKind::Class);
        for p in project.procedures().into_iter().filter(|p| !p.is_function) {
            let (name, full) = (p.name.to_ascii_lowercase(), format!("{}.{}", p.module, p.name));
            if is_class(&p.module) {
                if name.starts_with("workbook_") || name.starts_with("worksheet_") {
                    out.procs.insert((p.module.to_ascii_lowercase(), name));
                    out.names.push(full);
                }
            } else if name == "auto_open" && !p.has_params && out.auto_open.is_none() {
                out.names.push(full.clone());
                out.auto_open = Some(full);
            }
        }
        for (module, procedure, event) in project.event_listeners() {
            out.names.push(format!("{module}.{procedure}"));
            out.heard.insert(event);
        }
        out
    }

    fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Whether a procedure of that name is behind any sheet or the workbook.
    fn any(&self, procedures: [&str; 2]) -> bool {
        self.procs.iter().any(|(_, p)| procedures.contains(&p.as_str()))
            || procedures.iter().any(|p| p.split_once('_').is_some_and(|(_, event)| self.heard.contains(event)))
    }

    /// Whether anything answers to the events of a workbook that is not the macro's own.
    fn hears_others(&self) -> bool {
        !self.heard.is_empty()
    }

    fn calculates(&self) -> bool {
        self.any(["worksheet_calculate", "workbook_sheetcalculate"])
    }

    /// `Module.procedure` when the module has it.
    fn find(&self, module: Option<&str>, procedure: &str) -> Option<String> {
        let module = module?.to_ascii_lowercase();
        let key = (module, procedure.to_string());
        self.procs.contains(&key).then(|| format!("{}.{}", key.0, key.1))
    }
}

/// [`Handlers`] of the project whose bytes these are, with the fingerprint approvals go by.
pub(crate) struct Cached {
    bytes: Arc<Vec<u8>>,
    fingerprint: u64,
    handlers: Arc<Handlers>,
}

/// The event procedures of the active workbook and its project's fingerprint; `None` without any.
fn handlers(s: &mut Session) -> Option<(Arc<Handlers>, u64)> {
    let bytes = s.active()?.wb.vba_project.clone()?;
    if s.vba_handlers.as_ref().is_none_or(|c| !Arc::ptr_eq(&c.bytes, &bytes)) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        s.vba_handlers = Some(Cached { fingerprint: h.finish(), handlers: Arc::new(Handlers::read(&bytes)), bytes });
    }
    let c = s.vba_handlers.as_ref()?;
    (!c.handlers.is_empty()).then(|| (c.handlers.clone(), c.fingerprint))
}

fn allowed(s: &Session, fingerprint: u64) -> bool {
    s.active().is_some_and(|d| {
        d.trust == Trust::Local
            || (s.macro_approvals.contains(&(d.uid, APPROVAL.to_string())) && s.macro_approvals.contains(&(d.uid, format!("vba:{fingerprint:x}"))))
    })
}

/// The event procedures of the active workbook that may run now.
pub(super) fn active(s: &mut Session) -> Option<Arc<Handlers>> {
    let (h, fingerprint) = handlers(s)?;
    allowed(s, fingerprint).then_some(h)
}

/// What `vba.list` says about them.
pub(super) fn describe(s: &mut Session) -> Json {
    let Some((h, fingerprint)) = handlers(s) else { return json!({"handlers": [], "on": false}) };
    json!({"handlers": h.names, "on": allowed(s, fingerprint) && !s.vba_events_off})
}

/// Something event procedures answer to.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Happened {
    NewSheet(String),
    Deactivate(String),
    Activate(String),
    Change(String, Vec<RangeRef>),
    Select(String, Vec<RangeRef>),
    /// Formulas of the sheet have a new result.
    Calculate(String),
    /// A double click (or a right click, when `right`) on these cells, before its usual effect.
    Click {
        sheet: String,
        right: bool,
        areas: Vec<RangeRef>,
    },
    /// Something about the whole workbook (`beforesave`), and what its procedures are given.
    Book(&'static str, Vec<bool>),
}

/// The undo and redo history of a workbook.
pub(super) type History = (Vec<HistoryEntry>, Vec<HistoryEntry>);

/// The active workbook before a command, to see what the command did.
pub(crate) struct Watch {
    doc: u64,
    wb: Arc<Workbook>,
    selection: Selection,
    /// The active sheet: a workbook switches sheets in place, so `wb` doesn't keep it.
    sheet: String,
    /// The log of written cells is this watch's to take back.
    logging: bool,
    /// So is the log of the rows, columns and cells that were inserted or deleted.
    shifting: bool,
    /// The command is Undo or Redo, which write no cells: the workbooks are compared.
    history: bool,
    /// Whether anything answers to a calculation, which takes looking at every formula it changed.
    calculates: bool,
}

fn active_name(wb: &Workbook) -> String {
    wb.active().map(|sh| sh.name.clone()).unwrap_or_default()
}

impl Watch {
    pub(super) fn start(s: &mut Session, h: &Handlers, history: bool) -> Option<Watch> {
        let d = s.active_mut()?;
        let logging = d.touched.is_none();
        if logging {
            d.touched = Some(Vec::new());
        }
        let shifting = d.edits.is_none();
        if shifting {
            d.edits = Some(Vec::new());
        }
        let (wb, selection, sheet) = (d.wb.clone(), d.selection.clone(), active_name(&d.wb));
        Some(Watch { doc: d.uid, wb, selection, sheet, logging, shifting, history, calculates: h.calculates() })
    }

    /// What happened since the watch started, in the order Excel tells it.
    pub(super) fn finish(self, s: &mut Session) -> Vec<Happened> {
        let active = s.active().map(|d| d.uid);
        let Some(d) = s.docs.iter_mut().find(|d| d.uid == self.doc) else { return Vec::new() };
        let log = if self.logging { d.touched.take() } else { None };
        let edits = if self.shifting { d.edits.take().unwrap_or_default() } else { Vec::new() };
        // Another workbook came to the front: this one's sheets were left as they are.
        if active != Some(self.doc) {
            return Vec::new();
        }
        let (before, after) = (&self.wb, &d.wb);
        let mut out = Vec::new();
        if !Arc::ptr_eq(before, after) {
            let log = log.filter(|l| !self.history && l.len() < crate::cmd::TOUCH_LOG_LIMIT);
            out.extend(changes(before, after, log.as_deref(), &edits));
            if self.calculates {
                out.extend(calculated(before, after));
            }
        }
        let (from, to) = (self.sheet, active_name(after));
        let gone = after.sheet_index(&from).is_none();
        if after.sheets.len() > before.sheets.len() {
            out.extend(after.sheets.iter().filter(|sh| before.sheet_index(&sh.name).is_none()).map(|sh| Happened::NewSheet(sh.name.clone())));
        }
        // A sheet that was only renamed is still the active one.
        if from != to && !(gone && after.sheets.len() == before.sheets.len()) {
            if !gone {
                out.push(Happened::Deactivate(from));
            }
            out.push(Happened::Activate(to));
        } else if self.selection.ranges != d.selection.ranges {
            out.push(Happened::Select(to, d.selection.ranges.clone()));
        }
        out
    }
}

/// The sheets with a formula that has a new result, or a new formula.
fn calculated(before: &Workbook, after: &Workbook) -> Vec<Happened> {
    let new_result = |old: &celdas_model::Sheet, sh: &celdas_model::Sheet| {
        old.cells.diff(&sh.cells).into_iter().any(|c| {
            let (b, a) = (old.cells.get(c), sh.cells.get(c));
            a.is_some_and(|a| a.formula.is_some() && b.is_none_or(|b| b.value != a.value || b.formula != a.formula))
        })
    };
    let old = |name: &str| before.sheet_index(name).and_then(|i| before.sheets.get(i));
    after
        .sheets
        .iter()
        .filter(|sh| old(&sh.name).is_some_and(|o| !Arc::ptr_eq(o, sh) && new_result(o, sh)))
        .map(|sh| Happened::Calculate(sh.name.clone()))
        .collect()
}

/// The rows, columns or cells a structural edit put in or took out.
fn shifted(e: &Edit) -> Option<RangeRef> {
    match e {
        Edit::Insert { axis, at, count } | Edit::Delete { axis, at, count } => {
            let last = at.checked_add(count.checked_sub(1)?)?;
            Some(match axis {
                Axis::Rows => RangeRef::rows(*at, last.min(MAX_ROWS - 1)),
                Axis::Cols => RangeRef::cols(*at, last.min(MAX_COLS - 1)),
            })
        }
        Edit::InsertCells { range, .. } | Edit::DeleteCells { range, .. } => Some(*range),
        _ => None,
    }
}

/// The cells a command wrote, one [`Happened::Change`] per sheet. A formula that only calculated
/// again, or a cell that only changed its format, has not changed.
fn changes(before: &Workbook, after: &Workbook, log: Option<&[(String, CellRef)]>, edits: &[(String, Edit)]) -> Vec<Happened> {
    let mut out = Vec::new();
    for sh in &after.sheets {
        let Some(old) = before.sheet_index(&sh.name).and_then(|i| before.sheets.get(i)) else { continue };
        if Arc::ptr_eq(old, sh) {
            continue;
        }
        let mut cells: Vec<CellRef> = match log {
            // Typing the value a cell already has is a change too; formatting it is not.
            Some(log) => log
                .iter()
                .filter(|(n, _)| *n == sh.name)
                .map(|(_, c)| *c)
                .filter(|c| {
                    let (b, a) = (old.cells.get(*c), sh.cells.get(*c));
                    content_differs(b, a) || content_differs(a, b) || old.style_id(*c) == sh.style_id(*c)
                })
                .collect(),
            None => old
                .cells
                .diff(&sh.cells)
                .into_iter()
                .filter(|c| {
                    let (b, a) = (old.cells.get(*c), sh.cells.get(*c));
                    content_differs(b, a) || content_differs(a, b)
                })
                .collect(),
        };
        cells.sort_unstable_by_key(|c| (c.row, c.col));
        cells.dedup();
        // Moving cells opens and closes a gap for them: only what moved counts then.
        let on_sheet = || edits.iter().filter(|(n, _)| *n == sh.name).map(|(_, e)| e);
        let mut areas: Vec<RangeRef> =
            if on_sheet().any(|e| matches!(e, Edit::Move { .. })) { Vec::new() } else { on_sheet().filter_map(shifted).collect() };
        areas.sort_unstable_by_key(|r| (r.start.row, r.start.col));
        areas.truncate(MAX_TARGET_AREAS);
        cells.retain(|c| !areas.iter().any(|r| r.contains(*c)));
        areas.extend(areas_of(&cells));
        if !areas.is_empty() {
            out.push(Happened::Change(sh.name.clone(), areas));
        }
    }
    out
}

/// Sorted cells as rectangles: runs in a row, joined with the same run of the row above.
fn areas_of(cells: &[CellRef]) -> Vec<RangeRef> {
    let around = || cells.iter().map(|c| RangeRef::cell(*c)).reduce(|a, b| a.union(&b)).into_iter().collect::<Vec<_>>();
    if cells.len() > MAX_TARGET_CELLS {
        return around();
    }
    let mut runs: Vec<RangeRef> = Vec::new();
    for c in cells {
        match runs.last_mut() {
            Some(r) if r.end.row == c.row && r.end.col.saturating_add(1) == c.col => r.end.col = c.col,
            _ => runs.push(RangeRef::cell(*c)),
        }
    }
    let mut out: Vec<RangeRef> = Vec::new();
    // Rectangles still growing, by their columns.
    let mut open: std::collections::HashMap<(u32, u32), usize> = std::collections::HashMap::new();
    for r in runs {
        let key = (r.start.col, r.end.col);
        let above = open.get(&key).copied().and_then(|i| out.get_mut(i)).filter(|a| a.end.row.saturating_add(1) == r.start.row);
        if let Some(a) = above {
            a.end.row = r.end.row;
        } else {
            if out.len() >= MAX_TARGET_AREAS {
                return around();
            }
            open.insert(key, out.len());
            out.push(r);
        }
    }
    out
}

impl ExcelHost<'_> {
    /// A macro assigned the cells of `r`: what `Worksheet_Change` answers to.
    pub(super) fn wrote(&mut self, r: &RangeObj) -> vba_result::Result<()> {
        // A protected sheet refuses at the assignment, where `On Error` looks.
        if self.with_sheet(r.book, &r.sheet, |sh, _| sh.protection.is_some())? {
            self.flush()?;
        }
        if self.tells(r.book) {
            self.queue_events(r.book, vec![Happened::Change(r.sheet.to_string(), r.areas())]);
        }
        Ok(())
    }

    /// Whether what happens in a workbook may set off a procedure: the ones behind the sheets are
    /// those of the macro's own workbook, and only a `WithEvents` variable hears another.
    pub(super) fn tells(&self, book: usize) -> bool {
        self.events_on && self.handlers.as_ref().is_some_and(|h| book == 0 || h.hears_others())
    }

    /// Puts the procedures that answer to what happened in the queue the interpreter empties.
    pub(super) fn queue_events(&mut self, book: usize, happened: Vec<Happened>) {
        let Some(h) = self.handlers.clone() else { return };
        for x in happened {
            self.queue_event(&h, book, x);
        }
    }

    /// `Workbooks.Add`: only the application tells about it.
    pub(super) fn queue_new_book(&mut self, book: usize) {
        if self.tells(book) {
            self.queue_heard(XObj::Application, "newworkbook", vec![X::value(XObj::Workbook(book))]);
        }
    }

    /// An event of an object for the `WithEvents` variables that hold it.
    fn queue_heard(&mut self, source: XObj, event: &str, args: Vec<Value>) {
        if self.handlers.as_ref().is_some_and(|h| h.heard.contains(event)) {
            self.events.push_back(EventCall { source: Some(Obj::new(X(source))), procedure: event.to_string(), args });
        }
    }

    /// The procedure of ThisWorkbook, then the variables that hold the workbook, then those that
    /// hold the application, whose events have the workbook as well.
    fn queue_book_event(&mut self, h: &Handlers, book: usize, event: &str, args: Vec<Value>) {
        if book == 0 {
            let module = self.s.active().and_then(|d| d.wb.code_name.clone());
            if let Some(procedure) = h.find(Some(module.as_deref().unwrap_or("ThisWorkbook")), &format!("workbook_{event}")) {
                self.events.push_back(EventCall { source: None, procedure, args: args.clone() });
            }
        }
        self.queue_heard(XObj::Workbook(book), event, args.clone());
        // `SheetChange` is the same for both; the others carry the workbook's name.
        if event.starts_with("sheet") {
            self.queue_heard(XObj::Application, event, args);
        } else {
            let args = std::iter::once(X::value(XObj::Workbook(book))).chain(args).collect();
            self.queue_heard(XObj::Application, &format!("workbook{event}"), args);
        }
    }

    fn queue_event(&mut self, h: &Handlers, book: usize, x: Happened) {
        let mut cancel = None;
        let (on_sheet, on_workbook, sheet, areas) = match x {
            Happened::Book(event, args) => return self.queue_book_event(h, book, event, args.into_iter().map(Value::Bool).collect()),
            Happened::NewSheet(n) => ("", "workbook_newsheet", n, None),
            Happened::Deactivate(n) => ("worksheet_deactivate", "workbook_sheetdeactivate", n, None),
            Happened::Activate(n) => ("worksheet_activate", "workbook_sheetactivate", n, None),
            Happened::Change(n, a) => ("worksheet_change", "workbook_sheetchange", n, Some(a)),
            Happened::Select(n, a) => ("worksheet_selectionchange", "workbook_sheetselectionchange", n, Some(a)),
            Happened::Calculate(n) => ("worksheet_calculate", "workbook_sheetcalculate", n, None),
            Happened::Click { sheet, right, areas } => {
                let [on_sheet, on_workbook] = click_procedures(right);
                cancel = Some(Value::Bool(false));
                (on_sheet, on_workbook, sheet, Some(areas))
            }
        };
        let name: Rc<str> = Rc::from(sheet.as_str());
        let target = areas.and_then(|a| {
            RangeObj { book, sheet: name.clone(), r: RangeRef::default(), span: Span::Cells, more: None }
                .with_areas(a)
                .map(|r| X::value(XObj::Range(r)))
        });
        let given: Vec<Value> = target.into_iter().chain(cancel).collect();
        let event = |procedure: &'static str| procedure.split_once('_').map_or("", |(_, event)| event);
        if !on_sheet.is_empty() {
            let module = self.s.active().filter(|_| book == 0).and_then(|d| {
                let wb = &d.wb;
                wb.sheet_index(&sheet).and_then(|i| wb.sheet(i)).and_then(|sh| sh.code_name.clone())
            });
            if let Some(procedure) = h.find(module.as_deref(), on_sheet) {
                self.events.push_back(EventCall { source: None, procedure, args: given.clone() });
            }
            self.queue_heard(XObj::Sheet(book, name.clone()), event(on_sheet), given.clone());
        }
        let args = std::iter::once(X::value(XObj::Sheet(book, name))).chain(given).collect();
        self.queue_book_event(h, book, event(on_workbook), args);
    }
}

mod vba_result {
    pub type Result<T> = std::result::Result<T, celdas_vba::VbError>;
}

/// The run of the event procedures of `calls`, as one undo step of the active workbook. When one
/// fails, what they all changed is put back.
fn work(calls: Calls, then: Then) -> Work {
    Work { max_steps: Some(MAX_STEPS), ..Work::new("Run VBA: events", calls, then) }
}

/// Whether what command `id` does can set off event procedures: the VBA commands run their own,
/// and opening a file is not an edit.
fn sets_off(id: &str) -> bool {
    !(id.starts_with("vba.") || id.starts_with("file.") || id == "macro.debug")
}

/// Whether event procedures may run around a top-level command.
fn ready(s: &mut Session) -> Option<Arc<Handlers>> {
    let doc = s.active()?.uid;
    if s.vba_events_off || s.vba_debug.is_some() || s.vba_asking.is_some() || s.in_group(doc) {
        return None;
    }
    active(s)
}

/// Starts watching a top-level command, when the workbook has event procedures that may run.
pub(crate) fn begin(s: &mut Session, id: &str) -> Option<(Watch, Arc<Handlers>)> {
    s.active()?.wb.vba_project.as_ref()?;
    if !sets_off(id) || !crate::find_command(id).is_some_and(|c| c.journal || c.undoable) {
        return None;
    }
    let h = ready(s)?;
    s.moved_macro_step = false;
    Some((Watch::start(s, &h, matches!(id, "edit.undo" | "edit.redo"))?, h))
}

/// Stops watching a command that failed.
pub(crate) fn drop_watch(s: &mut Session, (watch, _): (Watch, Arc<Handlers>)) {
    let _ = watch.finish(s);
}

/// Runs what a finished top-level command set off. Its answer tells about it in `vbaEvents`. The
/// command stands whatever happens here; the procedures' changes are undone with it.
pub(crate) fn after(s: &mut Session, (watch, h): (Watch, Arc<Handlers>), answer: &mut Json) {
    let (doc, before, undoing) = (watch.doc, watch.wb.clone(), watch.history);
    let mut happened = watch.finish(s);
    // A step that holds what the procedures did brings that back too: they don't run again.
    if undoing && s.moved_macro_step {
        happened.retain(|x| !matches!(x, Happened::Change(..)));
    }
    if happened.is_empty() || s.in_group(doc) {
        return;
    }
    {
        // Most commands set nothing off; only then is the project read again.
        let mut host = ExcelHost::new(s);
        host.handlers = Some(h);
        host.queue_events(0, happened.clone());
        let queued = std::mem::take(&mut host.events);
        if !queued.iter().any(|e| answered(s, doc, e)) {
            return;
        }
    }
    // What a procedure changes after an Undo is no step of its own: Redo still works, and the next
    // Undo goes further back.
    let history = s.docs.iter().find(|d| undoing && d.uid == doc).map(|d| Box::new((d.undo.clone(), d.redo.clone())));
    let told =
        ask::go(s, work(Calls::Happened(happened), Then::After { doc, before, history }), None).unwrap_or_else(|e| json!({"error": e.to_string()}));
    if let Some(o) = answer.as_object_mut() {
        o.insert("vbaEvents".into(), told);
    }
}

/// Makes the step the procedures left part of the command's own, so one Undo takes both back.
pub(super) fn join_steps(s: &mut Session, doc: u64, before: &Arc<Workbook>) {
    let Some(d) = s.docs.iter_mut().find(|d| d.uid == doc) else { return };
    let Some(at) = d.undo.len().checked_sub(2) else { return };
    // The command's step is the one before the procedures' and starts where the command did.
    if d.undo.get(at).is_some_and(|e| Arc::ptr_eq(&e.wb, before)) {
        d.undo.truncate(at + 1);
        if let Some(e) = d.undo.pop() {
            crate::push_entry(&mut d.undo, e.label, e.wb, &d.wb, e.selection);
            crate::mark_by_macro(&mut d.undo, true);
        }
    }
}

/// Whether a procedure answers to this event: one behind the workbook, or that of a variable that
/// still holds what it happened to after the last macro.
fn answered(s: &Session, doc: u64, e: &EventCall) -> bool {
    e.source.as_ref().is_none_or(|source| s.vba_kept.get(&doc).is_some_and(|k| k.listens_to(source)))
}

/// Whether a procedure that may run now answers to this event of the active workbook.
fn of_workbook(s: &mut Session, event: &'static str) -> bool {
    let Some(h) = ready(s) else { return false };
    let Some(doc) = s.active().map(|d| d.uid) else { return false };
    let mut host = ExcelHost::new(s);
    host.handlers = Some(h);
    host.queue_events(0, vec![Happened::Book(event, Vec::new())]);
    let queued = std::mem::take(&mut host.events);
    queued.iter().any(|e| answered(s, doc, e))
}

/// Runs the procedures that come before `command`: an error when one cancels it, or when it waits
/// for an answer.
fn comes_before(
    s: &mut Session,
    (event, args): (&'static str, Vec<bool>),
    command: Option<(String, Json)>,
    refusal: (&'static str, &'static str),
    closing: Option<u64>,
) -> Result<()> {
    let told = ask::go(s, work(Calls::Happened(vec![Happened::Book(event, args)]), Then::Before { command, refusal, closing }), None)?;
    if told.get("asking").is_some() { Err(EngineError::Asking) } else { Ok(()) }
}

/// The procedures that come before a command that saves, prints or closes. Their changes stand;
/// `Cancel = True`, or an error in one, stops the command.
pub(crate) fn before(s: &mut Session, id: &str, params: &Json) -> Result<()> {
    if crate::find_command(id).is_none_or(|c| !c.journal && !c.undoable) {
        return Ok(());
    }
    // The procedure already ran, asked something and let this command go on.
    if s.vba_pass.take().is_some_and(|pass| pass == id) {
        return Ok(());
    }
    let command = || Some((id.to_string(), params.clone()));
    match id {
        "file.save" | "file.saveAs" if saves(s, id, params) => {
            if !of_workbook(s, "beforesave") {
                return Ok(());
            }
            let args = vec![id == "file.saveAs", false];
            comes_before(s, ("beforesave", args), command(), ("The workbook was not saved", "Workbook_BeforeSave"), None)
        }
        "file.print" => {
            if !of_workbook(s, "beforeprint") {
                return Ok(());
            }
            comes_before(s, ("beforeprint", vec![false]), command(), ("The workbook was not printed", "Workbook_BeforePrint"), None)
        }
        "file.close" | "window.close" => {
            let Some(doc) = closes(s, id, params) else { return Ok(()) };
            // Closing for good after the question about unsaved changes is the same close.
            if bool_param(params, "force") != Some(true) {
                s.vba_closing.remove(&doc);
            }
            before_close(s, doc, command())
        }
        _ => Ok(()),
    }
}

/// Whether a save is about to write a file, rather than ask for its name.
fn saves(s: &Session, id: &str, params: &Json) -> bool {
    str_param(params, "path").is_some() || (id == "file.save" && s.active().is_some_and(|d| d.path.is_some()))
}

/// The workbook a close command closes, when it is not only one of its windows.
fn closes(s: &Session, id: &str, params: &Json) -> Option<u64> {
    let window = match id {
        "window.close" => crate::cmd::extra::window_param(s, "window.close", params).ok()?,
        _ => s.active_window()?,
    };
    let doc = s.window(window)?.doc_uid;
    let whole = id == "file.close" && bool_param(params, "document") == Some(true);
    (whole || s.windows().iter().filter(|w| w.doc_uid == doc).count() == 1).then_some(doc)
}

/// `Workbook_BeforeClose(Cancel)` of an open workbook, once for each time it is about to close.
pub(crate) fn before_close(s: &mut Session, doc: u64, command: Option<(String, Json)>) -> Result<()> {
    if s.vba_closing.contains(&doc) {
        return Ok(());
    }
    let Some(at) = s.documents().iter().position(|d| d.uid == doc) else { return Ok(()) };
    if s.documents().get(at).is_none_or(|d| d.wb.vba_project.is_none()) {
        return Ok(());
    }
    // The procedure runs in its workbook; what was in front comes back unless it stays open.
    let front = s.active_window();
    s.set_active(at);
    if !of_workbook(s, "beforeclose") {
        restore_front(s, front);
        return Ok(());
    }
    comes_before(s, ("beforeclose", vec![false]), command, ("The workbook was not closed", "Workbook_BeforeClose"), Some(doc))?;
    restore_front(s, front);
    Ok(())
}

pub(super) fn restore_front(s: &mut Session, front: Option<u64>) {
    if let Some(w) = front.filter(|w| s.active_window() != Some(*w)) {
        s.activate_window(w);
    }
}

/// `Workbook_AfterSave(Success)`, after a save that wrote its file or failed to.
pub(crate) fn after_save(s: &mut Session, id: &str, params: &Json, success: bool) {
    if !matches!(id, "file.save" | "file.saveAs") || !saves(s, id, params) {
        return;
    }
    if !of_workbook(s, "aftersave") {
        return;
    }
    // The file is written whatever happens here.
    if let Err(e) = ask::go(s, work(Calls::Happened(vec![Happened::Book("aftersave", vec![success])]), Then::AfterSave), None) {
        s.ui_requests.push(UiRequest::Message(e.to_string()));
    }
}

fn click_procedures(right: bool) -> [&'static str; 2] {
    if right {
        ["worksheet_beforerightclick", "workbook_sheetbeforerightclick"]
    } else {
        ["worksheet_beforedoubleclick", "workbook_sheetbeforedoubleclick"]
    }
}

/// Whether the active workbook has a procedure for a double click (or a right click) that may run.
pub(crate) fn answers_click(s: &mut Session, right: bool) -> bool {
    s.active().is_some_and(|d| d.wb.vba_project.is_some()) && ready(s).is_some_and(|h| h.any(click_procedures(right)))
}

/// `vba.cellClick`.
pub(super) fn cell_click(s: &mut Session, p: &Json) -> Result<Json> {
    let right = match str_param(p, "button").unwrap_or("double") {
        "double" => false,
        "right" => true,
        other => return Err(crate::cmd::bad("vba.cellClick", format!("unknown `button` `{other}`; use double or right"))),
    };
    let (sheet, area) = {
        let d = s.doc()?;
        let area = match str_param(p, "range") {
            Some(t) => RangeRef::parse(t).ok_or_else(|| crate::cmd::bad("vba.cellClick", format!("`{t}` is not a range")))?,
            None => d.selection.current(),
        };
        let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
        // One cell of a merged block is the whole block.
        let area = if area.start == area.end { sh.merge_at(area.start).unwrap_or(area) } else { area };
        (sh.name.clone(), area)
    };
    let happened = vec![Happened::Click { sheet, right, areas: vec![area] }];
    let Some(h) = active(s).filter(|_| !s.vba_events_off && s.vba_debug.is_none() && s.vba_asking.is_none()) else {
        return Ok(json!({"ran": [], "cancel": false, "messages": []}));
    };
    if !h.any(click_procedures(right)) {
        return Ok(json!({"ran": [], "cancel": false, "messages": []}));
    }
    ask::go(s, work(Calls::Happened(happened), Then::Click { right }), bool_param(p, "ask"))
}

/// `vba.enableEvents`.
pub(super) fn enable(s: &mut Session, p: &Json) -> Result<Json> {
    let Some((h, fingerprint)) = handlers(s) else { return Ok(json!({"handlers": [], "ran": [], "messages": []})) };
    let (doc, name, module) = {
        let d = s.doc()?;
        (d.uid, d.display_title(), d.wb.code_name.clone().unwrap_or_else(|| "ThisWorkbook".into()))
    };
    if !allowed(s, fingerprint) {
        if bool_param(p, "approve") != Some(true) {
            return Err(EngineError::Approve(format!(
                "Turn on the macros of '{name}' that run on their own? They can change this workbook and read and write files on this computer."
            )));
        }
        s.macro_approvals.insert((doc, format!("vba:{fingerprint:x}")));
    }
    // Opening happens once: a second call finds the workbook already open.
    let first = s.macro_approvals.insert((doc, APPROVAL.to_string()));
    let opening: Vec<String> = h.find(Some(&module), "workbook_open").into_iter().chain(h.auto_open.clone()).collect();
    if !first || opening.is_empty() || s.vba_events_off {
        return Ok(json!({"handlers": h.names, "ran": [], "messages": []}));
    }
    let calls = Calls::Named(opening.into_iter().map(|procedure| (procedure, Vec::new())).collect());
    ask::go(s, work(calls, Then::Enable { handlers: h.names.clone() }), bool_param(p, "ask"))
}
