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

use celdas_core::{CellRef, RangeRef};
use celdas_model::Workbook;
use celdas_vba::{EventCall, ModuleKind, Project, Value, Vm};
use serde_json::{Value as Json, json};

use super::host::ExcelHost;
use super::objects::{RangeObj, Span, X, XObj};
use crate::cmd::{bool_param, str_param};
use crate::macros::run::content_differs;
use crate::{EngineError, Result, Selection, Session, Trust, UiRequest};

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
        out
    }

    fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Whether a procedure of that name is behind any sheet or the workbook.
    fn any(&self, procedures: [&str; 2]) -> bool {
        self.procs.iter().any(|(_, p)| procedures.contains(&p.as_str()))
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
}

/// The active workbook before a command, to see what the command did.
pub(crate) struct Watch {
    doc: u64,
    wb: Arc<Workbook>,
    selection: Selection,
    /// The active sheet: a workbook switches sheets in place, so `wb` doesn't keep it.
    sheet: String,
    /// The log of written cells is this watch's to take back.
    logging: bool,
    /// Whether anything answers to a calculation, which takes looking at every formula it changed.
    calculates: bool,
}

fn active_name(wb: &Workbook) -> String {
    wb.active().map(|sh| sh.name.clone()).unwrap_or_default()
}

impl Watch {
    pub(super) fn start(s: &mut Session, h: &Handlers) -> Option<Watch> {
        let d = s.active_mut()?;
        let logging = d.touched.is_none();
        if logging {
            d.touched = Some(Vec::new());
        }
        Some(Watch { doc: d.uid, wb: d.wb.clone(), selection: d.selection.clone(), sheet: active_name(&d.wb), logging, calculates: h.calculates() })
    }

    /// What happened since the watch started, in the order Excel tells it.
    pub(super) fn finish(self, s: &mut Session) -> Vec<Happened> {
        let active = s.active().map(|d| d.uid);
        let Some(d) = s.docs.iter_mut().find(|d| d.uid == self.doc) else { return Vec::new() };
        let log = if self.logging { d.touched.take() } else { None };
        // Another workbook came to the front: this one's sheets were left as they are.
        if active != Some(self.doc) {
            return Vec::new();
        }
        let (before, after) = (&self.wb, &d.wb);
        let mut out = Vec::new();
        if !Arc::ptr_eq(before, after) {
            let log = log.filter(|l| l.len() < crate::cmd::TOUCH_LOG_LIMIT);
            out.extend(changes(before, after, log.as_deref()));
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

/// The cells a command wrote, one [`Happened::Change`] per sheet. A formula that only calculated
/// again, or a cell that only changed its format, has not changed.
fn changes(before: &Workbook, after: &Workbook, log: Option<&[(String, CellRef)]>) -> Vec<Happened> {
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
        let areas = areas_of(&cells);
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
        if r.book == 0 && self.events_on && self.handlers.is_some() {
            self.queue_events(vec![Happened::Change(r.sheet.to_string(), r.areas())]);
        }
        Ok(())
    }

    /// Puts the procedures that answer to what happened in the queue the interpreter empties.
    pub(super) fn queue_events(&mut self, happened: Vec<Happened>) {
        let Some(h) = self.handlers.clone() else { return };
        for x in happened {
            self.queue_event(&h, x);
        }
    }

    fn queue_event(&mut self, h: &Handlers, x: Happened) {
        let mut cancel = None;
        let (on_sheet, on_workbook, sheet, areas) = match x {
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
        let (sheet_module, book_module) = match self.s.active() {
            Some(d) => {
                let wb = &d.wb;
                (wb.sheet_index(&sheet).and_then(|i| wb.sheet(i)).and_then(|sh| sh.code_name.clone()), wb.code_name.clone())
            }
            None => return,
        };
        let name: Rc<str> = Rc::from(sheet.as_str());
        let target = areas.and_then(|a| {
            RangeObj { book: 0, sheet: name.clone(), r: RangeRef::default(), span: Span::Cells, more: None }
                .with_areas(a)
                .map(|r| X::value(XObj::Range(r)))
        });
        if let Some(procedure) = h.find(sheet_module.as_deref(), on_sheet) {
            self.events.push_back(EventCall { procedure, args: target.iter().cloned().chain(cancel.clone()).collect() });
        }
        if let Some(procedure) = h.find(Some(book_module.as_deref().unwrap_or("ThisWorkbook")), on_workbook) {
            let args = std::iter::once(X::value(XObj::Sheet(0, name))).chain(target).chain(cancel).collect();
            self.events.push_back(EventCall { procedure, args });
        }
    }
}

mod vba_result {
    pub type Result<T> = std::result::Result<T, celdas_vba::VbError>;
}

/// What a run of event procedures did.
#[derive(Default)]
struct Ran {
    procedures: Vec<String>,
    messages: Vec<Json>,
    /// What each procedure left in its last parameter: `Cancel`, in the events that have one.
    last: Vec<Option<Value>>,
}

impl Ran {
    /// Whether a procedure said `Cancel = True`.
    fn cancelled(&self) -> bool {
        self.last.iter().flatten().any(|v| v.to_bool().unwrap_or(false))
    }
}

/// Runs event procedures as one undo step of the active workbook: the calls `queue` puts in the
/// host's queue, and those they set off. When one fails, what they all changed is put back.
fn run_events(s: &mut Session, queue: impl FnOnce(&mut ExcelHost)) -> Result<Ran> {
    let Some((project, _)) = super::project_of(s)? else { return Ok(Ran::default()) };
    // Nested, so that the commands the procedures run set off nothing here a second time.
    s.depth = s.depth.saturating_add(1);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        s.grouped("Run VBA: events", |s| {
            let mut host = ExcelHost::new(s);
            queue(&mut host);
            let calls: Vec<EventCall> = host.events.drain(..).collect();
            let mut ran = Ran::default();
            let (result, site) = {
                let mut vm = Vm::new(&project, &mut host);
                vm.set_max_steps(MAX_STEPS);
                let mut result = Ok(());
                for c in calls {
                    match vm.run_by_ref(&c.procedure, c.args) {
                        Ok((_, finals)) => {
                            ran.procedures.push(c.procedure);
                            ran.last.push(finals.into_iter().next_back());
                        }
                        Err(e) => {
                            result = Err(e);
                            break;
                        }
                    }
                }
                (result, vm.error_site().cloned())
            };
            if let Err(e) = result {
                let at = site.map(|x| super::debug::site_text(&project, &x)).unwrap_or_default();
                return Err(EngineError::Other(format!("{e}{at}")));
            }
            host.finish().map_err(|e| EngineError::Other(e.to_string()))?;
            ran.messages = host.messages.iter().map(|m| json!({"title": m.title, "text": m.text})).collect();
            Ok(ran)
        })
    }));
    s.depth = s.depth.saturating_sub(1);
    if s.depth == 0 {
        s.trim_history();
        s.group_step = None;
    }
    result.unwrap_or_else(|_| Err(EngineError::Internal("vba events".into(), "panic".into())))
}

/// Shows what the procedures said with `MsgBox`.
fn show(s: &mut Session, messages: &[Json]) {
    let texts: Vec<&str> = messages.iter().filter_map(|m| m["text"].as_str()).collect();
    if !texts.is_empty() {
        s.ui_requests.push(UiRequest::Message(texts.join("\n\n")));
    }
}

/// Whether what command `id` does can set off event procedures: the VBA commands run their own,
/// and undoing or opening a file is not an edit.
fn sets_off(id: &str) -> bool {
    !(id.starts_with("vba.") || id.starts_with("file.") || matches!(id, "edit.undo" | "edit.redo" | "macro.debug"))
}

/// Whether event procedures may run around a top-level command.
fn ready(s: &mut Session) -> Option<Arc<Handlers>> {
    let doc = s.active()?.uid;
    if s.vba_events_off || s.vba_debug.is_some() || s.in_group(doc) {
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
    Some((Watch::start(s, &h)?, h))
}

/// Runs what a finished top-level command set off. Its answer tells about it in `vbaEvents`. The
/// command stands whatever happens here; the procedures' changes are undone with it.
pub(crate) fn after(s: &mut Session, (watch, h): (Watch, Arc<Handlers>), answer: &mut Json) {
    let (doc, before) = (watch.doc, watch.wb.clone());
    let happened = watch.finish(s);
    if happened.is_empty() || s.in_group(doc) {
        return;
    }
    let result = {
        // Most commands set nothing off; only then is the project read again.
        let mut host = ExcelHost::new(s);
        host.handlers = Some(h);
        host.queue_events(happened.clone());
        if host.events.is_empty() {
            return;
        }
        run_events(s, |host| host.queue_events(happened))
    };
    let told = match result {
        Ok(ran) => {
            show(s, &ran.messages);
            join_steps(s, doc, &before);
            json!({"ran": ran.procedures, "messages": ran.messages})
        }
        Err(e) => {
            s.ui_requests.push(UiRequest::Message(e.to_string()));
            json!({"error": e.to_string()})
        }
    };
    if let Some(o) = answer.as_object_mut() {
        o.insert("vbaEvents".into(), told);
    }
}

/// Makes the step the procedures left part of the command's own, so one Undo takes both back.
fn join_steps(s: &mut Session, doc: u64, before: &Arc<Workbook>) {
    let Some(d) = s.docs.iter_mut().find(|d| d.uid == doc) else { return };
    let Some(at) = d.undo.len().checked_sub(2) else { return };
    // The command's step is the one before the procedures' and starts where the command did.
    if d.undo.get(at).is_some_and(|e| Arc::ptr_eq(&e.wb, before)) {
        d.undo.truncate(at + 1);
        if let Some(e) = d.undo.pop() {
            crate::push_entry(&mut d.undo, e.label, e.wb, &d.wb, e.selection);
        }
    }
}

/// The procedure of ThisWorkbook with this (lower-case) name, when it may run now.
fn of_workbook(s: &mut Session, procedure: &str) -> Option<String> {
    let h = ready(s)?;
    let module = s.active()?.wb.code_name.clone().unwrap_or_else(|| "ThisWorkbook".into());
    h.find(Some(&module), procedure)
}

/// Runs a procedure of ThisWorkbook that comes before something, and says whether it lets it go on.
fn goes_on(s: &mut Session, procedure: String, args: Vec<Value>) -> Result<bool> {
    let ran = run_events(s, |host| host.events.push_back(EventCall { procedure, args }))?;
    show(s, &ran.messages);
    Ok(!ran.cancelled())
}

fn stopped(what: &str, event: &str) -> EngineError {
    EngineError::Other(format!("{what}: its {event} macro cancelled it."))
}

/// The procedures that come before a command that saves, prints or closes. Their changes stand;
/// `Cancel = True`, or an error in one, stops the command.
pub(crate) fn before(s: &mut Session, id: &str, params: &Json) -> Result<()> {
    match id {
        "file.save" | "file.saveAs" if saves(s, id, params) => {
            let Some(procedure) = of_workbook(s, "workbook_beforesave") else { return Ok(()) };
            let args = vec![Value::Bool(id == "file.saveAs"), Value::Bool(false)];
            if goes_on(s, procedure, args)? { Ok(()) } else { Err(stopped("The workbook was not saved", "Workbook_BeforeSave")) }
        }
        "file.print" => {
            let Some(procedure) = of_workbook(s, "workbook_beforeprint") else { return Ok(()) };
            if goes_on(s, procedure, vec![Value::Bool(false)])? {
                Ok(())
            } else {
                Err(stopped("The workbook was not printed", "Workbook_BeforePrint"))
            }
        }
        "file.close" | "window.close" => {
            let Some(doc) = closes(s, id, params) else { return Ok(()) };
            // Closing for good after the question about unsaved changes is the same close.
            if bool_param(params, "force") != Some(true) {
                s.vba_closing.remove(&doc);
            }
            before_close(s, doc)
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
pub(crate) fn before_close(s: &mut Session, doc: u64) -> Result<()> {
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
    let Some(procedure) = of_workbook(s, "workbook_beforeclose") else {
        restore_front(s, front);
        return Ok(());
    };
    if !goes_on(s, procedure, vec![Value::Bool(false)])? {
        return Err(stopped("The workbook was not closed", "Workbook_BeforeClose"));
    }
    s.vba_closing.insert(doc);
    restore_front(s, front);
    Ok(())
}

fn restore_front(s: &mut Session, front: Option<u64>) {
    if let Some(w) = front.filter(|w| s.active_window() != Some(*w)) {
        s.activate_window(w);
    }
}

/// `Workbook_AfterSave(Success)`, after a save that wrote its file or failed to.
pub(crate) fn after_save(s: &mut Session, id: &str, params: &Json, success: bool) {
    if !matches!(id, "file.save" | "file.saveAs") || !saves(s, id, params) {
        return;
    }
    let Some(procedure) = of_workbook(s, "workbook_aftersave") else { return };
    // The file is written whatever happens here.
    if let Err(e) = goes_on(s, procedure, vec![Value::Bool(success)]) {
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
    let Some(h) = active(s).filter(|_| !s.vba_events_off && s.vba_debug.is_none()) else {
        return Ok(json!({"ran": [], "cancel": false, "messages": []}));
    };
    if !h.any(click_procedures(right)) {
        return Ok(json!({"ran": [], "cancel": false, "messages": []}));
    }
    let ran = run_events(s, |host| host.queue_events(happened))?;
    show(s, &ran.messages);
    Ok(json!({"ran": ran.procedures, "cancel": ran.cancelled(), "messages": ran.messages}))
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
    let result = run_events(s, |host| host.events.extend(opening.into_iter().map(|procedure| EventCall { procedure, args: Vec::new() })));
    // The macros stay on when one of them fails; the answer says what went wrong.
    Ok(match result {
        Ok(ran) => json!({"handlers": h.names, "ran": ran.procedures, "messages": ran.messages}),
        Err(e) => json!({"handlers": h.names, "ran": [], "messages": [], "error": e.to_string()}),
    })
}
