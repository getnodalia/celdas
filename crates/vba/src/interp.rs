//! The tree-walking interpreter: runs a [`Project`]'s procedures against a [`Host`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[allow(clippy::wildcard_imports)]
use crate::ast::*;
use crate::calls::Place;
use crate::errors::ErrState;
use crate::forms::{Part, Returned};
use crate::host::{CallArg, EventCall, Host};
use crate::memory::Memory;
use crate::native::{Collection, DebugObject, Dictionary, ErrObject};
use crate::objects::{self, Instance, Names, Record, as_record, fresh, object_of, put_element, retype};
use crate::ops;
use crate::project::{ModuleKind, Project};
use crate::regexp_objects::{self, RegExp};
use crate::value::{MAX_ARRAY_ELEMENTS, Obj, Result, VArray, Value, VbError};

/// Deepest nesting of procedure calls.
pub(crate) const MAX_CALL_DEPTH: u32 = 80;
/// Deepest nesting of event procedures: a `Worksheet_Change` that writes to its own sheet sets
/// itself off again. Past this the events are dropped, so such a handler ends instead of failing.
const MAX_EVENT_DEPTH: u32 = 24;
/// Event procedures a run may start from inside others: one that writes two cells sets itself off
/// twice each time, which the depth alone would not stop.
const MAX_NESTED_EVENTS: u32 = 10_000;
/// Statements a run may execute before it is stopped as runaway.
pub const DEFAULT_MAX_STEPS: u64 = 400_000_000;
/// The error number of `End`: it unwinds every procedure and cannot be caught.
const END_SIGNAL: i32 = i32::MIN + 1;
/// How deep a `Type` may hold others.
const MAX_TYPE_DEPTH: u32 = 32;

/// Whether an error number is one of the signals that unwind a run past every handler.
pub(crate) fn is_signal(number: i32) -> bool {
    matches!(number, END_SIGNAL | crate::debug::PAUSE_SIGNAL | crate::host::HOLD_SIGNAL)
}

/// What was said of a variable besides its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VarKind {
    Plain,
    Const,
    /// `Dim a() As T`: it only takes arrays.
    Array,
    /// `As New`: it makes its object when it is used and has none.
    New,
    /// `WithEvents`.
    Events,
}

#[derive(Clone)]
pub(crate) struct Var {
    pub(crate) value: Value,
    pub(crate) ty: VType,
    pub(crate) kind: VarKind,
}

impl Var {
    pub(crate) fn new(value: Value, ty: VType) -> Var {
        Var { value, ty, kind: VarKind::Plain }
    }

    fn constant(value: Value) -> Var {
        Var { value, ty: VType::Variant, kind: VarKind::Const }
    }

    /// `value` as this variable takes it, or `None` when it has taken it already
    /// ([`objects::fit`]).
    pub(crate) fn fit(&self, value: Value) -> Result<Option<Value>> {
        if self.kind == VarKind::Array { retype(&self.ty, fresh(value)).map(Some) } else { objects::fit(&self.ty, &self.value, value) }
    }
}

#[derive(Clone)]
pub(crate) enum OnErr {
    Off,
    ResumeNext,
    Goto(Name),
}

pub(crate) enum Flow {
    Next,
    Exit(ExitKind),
    Goto(Name),
    /// Out of an error handler.
    Resume(Resume),
    /// Out of a `GoSub`.
    Return,
}

pub(crate) struct Frame<'a> {
    pub(crate) vars: HashMap<Name, Var>,
    with: Vec<Value>,
    pub(crate) on_error: OnErr,
    /// An error handler is running.
    pub(crate) handling: bool,
    /// `GoSub`s it is in.
    pub(crate) subs: u32,
    /// The last numbered line it passed.
    pub(crate) line: i32,
    pub(crate) body: &'a [Stmt],
    pub(crate) module: usize,
    /// The object whose method runs, and its number (0 for none).
    pub(crate) me: Option<Obj>,
    pub(crate) id: u64,
    /// The procedure that runs in it, and its `Static` variables.
    pub(crate) procedure: Name,
    pub(crate) statics: Vec<Name>,
    pub(crate) all_static: bool,
    /// `Option Base` and `Option Compare Text` of its module.
    pub(crate) base: i32,
    pub(crate) text: bool,
}

impl<'a> Frame<'a> {
    pub(crate) fn new(module: usize, base: i32, text: bool) -> Frame<'a> {
        Frame {
            vars: HashMap::new(),
            with: Vec::new(),
            on_error: OnErr::Off,
            handling: false,
            subs: 0,
            line: 0,
            body: &[],
            module,
            me: None,
            id: 0,
            procedure: Rc::from(""),
            statics: Vec::new(),
            all_static: false,
            base,
            text,
        }
    }

    pub(crate) fn static_key(&self, n: &Name) -> (u64, usize, Name, Name) {
        (self.id, self.module, self.procedure.clone(), n.clone())
    }
}

/// Where a run stopped on an error.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorSite {
    pub module: String,
    pub procedure: String,
    pub line: u32,
}

pub struct Vm<'a> {
    pub(crate) host: &'a mut dyn Host,
    pub(crate) project: &'a Project,
    pub(crate) names: Names<'a>,
    pub(crate) memory: Memory,
    pub(crate) err: ErrState,
    /// What `Debug.Print` wrote.
    pub debug: Vec<String>,
    /// Whether the last line of `debug` goes on: its `Debug.Print` ended in `;` or `,`.
    pub(crate) debug_open: bool,
    /// How many characters the line being printed to each file has.
    print_columns: HashMap<i32, usize>,
    steps: u64,
    max_steps: u64,
    pub(crate) depth: u32,
    /// Error handlers and `GoSub`s running, which also nest.
    pub(crate) jumps: u32,
    /// `Option Compare Text` and `Option Base` where the built-in function being called is used.
    pub(crate) fold: bool,
    pub(crate) base: i32,
    /// Event procedures running, one inside the other.
    event_depth: u32,
    nested_events: u32,
    /// File numbers currently open.
    pub(crate) files: Vec<i32>,
    /// The procedure and line that raised the error that ended the run.
    pub(crate) site: Option<ErrorSite>,
    pub(crate) current: Vec<(usize, Name)>,
    /// Set while the run is debugged.
    pub(crate) dbg: Option<Box<crate::debug::State>>,
    /// Immediate-window statements compiled so far.
    pub(crate) snippets: usize,
}

impl<'a> Vm<'a> {
    pub fn new(project: &'a Project, host: &'a mut dyn Host) -> Vm<'a> {
        let names = Names::of(project, |module| host.module_object(module).is_some());
        Vm {
            host,
            project,
            names,
            memory: Memory::default(),
            err: ErrState::default(),
            debug: Vec::new(),
            debug_open: false,
            print_columns: HashMap::new(),
            steps: 0,
            max_steps: DEFAULT_MAX_STEPS,
            depth: 0,
            jumps: 0,
            fold: false,
            base: 0,
            event_depth: 0,
            nested_events: 0,
            files: Vec::new(),
            site: None,
            current: Vec::new(),
            dbg: None,
            snippets: 0,
        }
    }

    pub fn set_max_steps(&mut self, n: u64) {
        self.max_steps = n;
    }

    /// Where the error that ended the last run was raised.
    pub fn error_site(&self) -> Option<&ErrorSite> {
        self.site.as_ref()
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// Starts from what earlier runs of the same project left ([`Vm::into_memory`]).
    pub fn remember(&mut self, memory: Memory) {
        self.memory = memory;
    }

    /// What the project remembers after this run.
    pub fn into_memory(self) -> Memory {
        self.memory
    }

    /// The module-level variables, as a module of the project sees them.
    pub(crate) fn globals_iter(&self) -> impl Iterator<Item = (&Name, &Var)> {
        self.memory.modules.iter().flatten()
    }

    /// Runs the procedure `name` (`Proc` or `Module.Proc`) with `args`.
    pub fn run(&mut self, name: &str, args: Vec<Value>) -> Result<Value> {
        self.run_by_ref(name, args).map(|(v, _)| v)
    }

    /// [`Vm::run`], also returning what the procedure left in each of its parameters (the `Cancel`
    /// of `Workbook_BeforeSave`). A run that `End` stopped returns none.
    pub fn run_by_ref(&mut self, name: &str, args: Vec<Value>) -> Result<(Value, Vec<Value>)> {
        self.site = None;
        let project = self.project;
        let (module_hint, proc_name) = match name.rsplit_once('.') {
            Some((m, p)) => (Some(m), p),
            None => (None, name),
        };
        let wanted = proc_name.to_lowercase();
        let located = match module_hint {
            Some(m) => project
                .module_index(m)
                .and_then(|mi| project.find_proc(&wanted, Some(mi)))
                .filter(|(found, _)| project.module_index(module_hint.unwrap_or("")) == Some(*found)),
            None => project.find_proc(&wanted, None),
        };
        let Some((mi, p)) = located.filter(|(mi, _)| !self.names.is_class(*mi)) else {
            if let Some((module, e)) = project.syntax_errors().into_iter().next() {
                return Err(VbError::new(1004, format!("Compile error in {module}: {e}")));
            }
            return Err(VbError::not_defined(name));
        };
        self.init_globals()?;
        let argv = args.into_iter().map(CallArg::positional).collect();
        let ran = self.call_proc(mi, p, argv, None).and_then(|done| self.bury().and_then(|()| self.stay_with_forms()).map(|()| done));
        match ran {
            Ok(done) => Ok((done.value, done.params.into_iter().map(|(_, end)| end).collect())),
            Err(e) if e.number == END_SIGNAL => {
                // `End` clears every variable of the project.
                self.memory = Memory::default();
                Ok((Value::Empty, Vec::new()))
            }
            Err(e) => Err(e),
        }
    }

    fn init_globals(&mut self) -> Result<()> {
        let project = self.project;
        // A module added since (the Immediate window's own) has no variables yet.
        if self.memory.modules.len() < project.modules.len() {
            self.memory.modules.resize_with(project.modules.len(), HashMap::new);
        }
        if self.memory.ready {
            return Ok(());
        }
        // Public names first: a constant may be written with one of a later module.
        for (mi, m) in project.modules.iter().enumerate() {
            let Ok(parsed) = &m.parsed else { continue };
            // The variables of a class or a document need an object; its enumerations don't.
            let everyones = |n: &Name| m.kind == ModuleKind::Standard || parsed.decls.iter().any(|d| matches!(d, Decl::Const(c, _) if c == n));
            for n in parsed.shared.iter().filter(|n| everyones(n)) {
                self.memory.public.entry(n.clone()).or_insert(mi);
            }
        }
        for (mi, m) in project.modules.iter().enumerate() {
            let Ok(parsed) = &m.parsed else { continue };
            let mut f = self.frame(mi);
            for d in &parsed.decls {
                match d {
                    Decl::Const(n, e) => {
                        let v = self.eval_r(&mut f, e)?;
                        self.keep(mi, n, Var::constant(v));
                    }
                    // Those of a class are each object's.
                    Decl::Var(_) if self.names.is_class(mi) => {}
                    Decl::Var(item) => {
                        let var = self.declare(&mut f, item)?;
                        self.keep(mi, &item.name, var);
                    }
                }
            }
        }
        self.memory.ready = true;
        Ok(())
    }

    fn keep(&mut self, module: usize, name: &Name, var: Var) {
        if let Some(m) = self.memory.modules.get_mut(module) {
            m.entry(name.clone()).or_insert(var);
        }
    }

    // ---- statements ----

    pub(crate) fn exec_block(&mut self, f: &mut Frame<'a>, stmts: &'a [Stmt]) -> Result<Flow> {
        self.run_block(f, stmts, 0, false)
    }

    /// Runs `stmts` from the one at `i`. In a `handler` whose error is over, a jump is not
    /// followed here but where the error was.
    pub(crate) fn run_block(&mut self, f: &mut Frame<'a>, stmts: &'a [Stmt], mut i: usize, handler: bool) -> Result<Flow> {
        while let Some(s) = stmts.get(i) {
            match self.exec_stmt(f, s)? {
                Flow::Next => i += 1,
                Flow::Goto(label) if handler && !f.handling => return Ok(Flow::Goto(label)),
                Flow::Goto(label) => match stmts.iter().position(|t| matches!(&t.kind, StmtKind::Label(l) if *l == label)) {
                    Some(at) => i = at,
                    None => return Ok(Flow::Goto(label)),
                },
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    fn exec_stmt(&mut self, f: &mut Frame<'a>, s: &'a Stmt) -> Result<Flow> {
        loop {
            self.steps += 1;
            if self.steps > self.max_steps {
                return Err(VbError::new(1004, "The macro ran for too long and was stopped"));
            }
            if self.steps.is_multiple_of(2048) {
                self.host.tick()?;
            }
            if self.dbg.is_some()
                && let Some(e) = self.debug_hook(f, s)
            {
                return Err(e);
            }
            match self.exec_kind(f, s).and_then(|flow| self.settle().map(|()| flow)) {
                Ok(flow) => return Ok(flow),
                Err(e) => {
                    if let Some(flow) = self.on_error(f, s, e)? {
                        return Ok(flow);
                    }
                }
            }
        }
    }

    /// What a statement leaves to do: the events it set off and the objects it let go of.
    fn settle(&mut self) -> Result<()> {
        self.run_events()?;
        if self.memory.graveyard.borrow().is_empty() { Ok(()) } else { self.bury() }
    }

    /// Runs the event procedures the last statement set off. An error one of them doesn't handle
    /// is an error of that statement.
    fn run_events(&mut self) -> Result<()> {
        while let Some(event) = self.host.next_event() {
            if self.event_depth >= MAX_EVENT_DEPTH || self.depth >= MAX_CALL_DEPTH {
                continue;
            }
            if self.event_depth > 1 {
                self.nested_events += 1;
                if self.nested_events > MAX_NESTED_EVENTS {
                    return Err(VbError::new(
                        28,
                        "Out of stack space: an event procedure keeps setting itself off (Application.EnableEvents = False stops that)",
                    ));
                }
            }
            self.event_depth += 1;
            let done = self.call_event(event);
            self.event_depth -= 1;
            done?;
        }
        Ok(())
    }

    fn call_event(&mut self, event: EventCall) -> Result<()> {
        let project = self.project;
        let Some((module, proc)) = event.procedure.rsplit_once('.') else { return Ok(()) };
        let Some(mi) = project.module_index(module) else { return Ok(()) };
        let Some((found, p)) = project.find_proc(&proc.to_lowercase(), Some(mi)) else { return Ok(()) };
        if found != mi {
            return Ok(());
        }
        let args = event.args.into_iter().take(p.params.len()).map(CallArg::positional).collect();
        self.call_proc(mi, p, args, None).map(|_| ())
    }

    fn exec_kind(&mut self, f: &mut Frame<'a>, s: &'a Stmt) -> Result<Flow> {
        match &s.kind {
            StmtKind::If { .. }
            | StmtKind::For { .. }
            | StmtKind::ForEach { .. }
            | StmtKind::Do { .. }
            | StmtKind::While(..)
            | StmtKind::Select { .. }
            | StmtKind::With(..) => self.exec_control(f, &s.kind),
            StmtKind::Exit(k) => {
                if !matches!(k, ExitKind::For | ExitKind::Do) {
                    self.err = ErrState::default();
                }
                Ok(Flow::Exit(*k))
            }
            StmtKind::Goto(l) => Ok(Flow::Goto(l.clone())),
            StmtKind::Label(l) => {
                if let Ok(n) = l.parse() {
                    f.line = n;
                }
                Ok(Flow::Next)
            }
            StmtKind::Nop => Ok(Flow::Next),
            StmtKind::GoSub(l) => self.go_sub(f, l),
            StmtKind::Return => self.return_from(f),
            StmtKind::OnJump { selector, labels, gosub } => {
                let n = self.eval_r(f, selector)?.to_i32()?;
                self.on_jump(f, n, labels, *gosub)
            }
            StmtKind::End => Err(VbError::new(END_SIGNAL, "End")),
            StmtKind::Stop if self.dbg.is_some() => Ok(Flow::Next),
            StmtKind::Stop => Err(VbError::new(END_SIGNAL, "End")),
            StmtKind::Resume(r) => self.resume(f, r),
            StmtKind::OnError(o) => {
                match o {
                    OnError::ResumeNext => f.on_error = OnErr::ResumeNext,
                    OnError::Goto0 => f.on_error = OnErr::Off,
                    OnError::Goto(l) => f.on_error = OnErr::Goto(l.clone()),
                    OnError::Done => f.handling = false,
                }
                self.err = ErrState::default();
                Ok(Flow::Next)
            }
            other => {
                self.exec_simple(f, other)?;
                Ok(Flow::Next)
            }
        }
    }

    fn exec_simple(&mut self, f: &mut Frame<'a>, kind: &'a StmtKind) -> Result<()> {
        match kind {
            StmtKind::Dim { items, is_static } => {
                for item in items {
                    if *is_static || f.all_static {
                        self.declare_static(f, item)?;
                        continue;
                    }
                    if let Some(existing) = f.vars.get_mut(&item.name) {
                        existing.ty = self.names.resolve(&item.ty);
                        continue;
                    }
                    let var = self.declare(f, item)?;
                    f.vars.insert(item.name.clone(), var);
                }
                Ok(())
            }
            StmtKind::Const(items) => {
                for (n, e) in items {
                    let v = self.eval_r(f, e)?;
                    f.vars.insert(n.clone(), Var::constant(v));
                }
                Ok(())
            }
            StmtKind::ReDim { preserve, items } => items.iter().try_for_each(|i| self.redim(f, i, *preserve)),
            StmtKind::Assign(target, e) => {
                // A property of a host object takes the object itself (`series.Values = range`):
                // the host decides what that stands for. Anything else takes the default member.
                let v = if targets_member(target) { self.eval(f, e)? } else { self.eval_r(f, e)? };
                self.assign(f, target, v, false)
            }
            StmtKind::SetAssign(target, e) => {
                let v = self.eval(f, e)?;
                if !matches!(v, Value::Object(_)) {
                    return Err(VbError::object_required());
                }
                self.assign(f, target, v, true)
            }
            StmtKind::Align { target, value, right } => {
                let held = self.eval_r(f, target)?;
                let v = self.eval_r(f, value)?;
                if as_record(&held).is_some() {
                    return self.assign(f, target, v, false);
                }
                let room = held.to_text()?.chars().count();
                let text: String = v.to_text()?.chars().take(room).collect();
                let pad = " ".repeat(room.saturating_sub(text.chars().count()));
                self.assign(f, target, Value::string(if *right { pad + &text } else { text + &pad }), false)
            }
            StmtKind::RaiseEvent(name, args) => self.raise_event(f, name, args),
            StmtKind::Call(e) => self.eval(f, e).map(|_| ()),
            StmtKind::Erase(targets) => {
                for t in targets {
                    if let Some((Value::Array(a), _)) = self.follow(f, t)? {
                        self.erase(f.module, &a)?;
                    }
                }
                Ok(())
            }
            StmtKind::Open { path, mode, number } => {
                let path = self.eval_r(f, path)?.to_text()?;
                let n = self.eval_r(f, number)?.to_i32()?;
                if self.files.contains(&n) {
                    return Err(VbError::new(55, "File already open"));
                }
                self.host.file_open(&path, *mode, n)?;
                self.print_columns.remove(&n);
                self.files.push(n);
                Ok(())
            }
            StmtKind::Close(numbers) => {
                if numbers.is_empty() {
                    self.files.clear();
                    return self.host.file_close(None);
                }
                for e in numbers {
                    let n = self.eval_r(f, e)?.to_i32()?;
                    self.files.retain(|x| *x != n);
                    self.host.file_close(Some(n))?;
                }
                Ok(())
            }
            StmtKind::Print { number: Some(n), items, quoted } => self.exec_print(f, n, items, *quoted),
            StmtKind::Print { number: None, items, .. } => self.exec_debug_print(f, items),
            StmtKind::LineInput { number, target } => {
                let n = self.eval_r(f, number)?.to_i32()?;
                match self.host.file_read_line(n)? {
                    Some(line) => self.assign(f, target, Value::string(line), false),
                    None => Err(VbError::new(62, "Input past end of file")),
                }
            }
            _ => Ok(()),
        }
    }

    fn exec_print(&mut self, f: &mut Frame<'a>, number: &Expr, items: &[PrintItem], quoted: bool) -> Result<()> {
        let n = self.eval_r(f, number)?.to_i32()?;
        let mut column = self.print_columns.get(&n).copied().unwrap_or(0);
        let mut text = String::new();
        let mut first = true;
        for item in items {
            let from = text.len();
            match item {
                PrintItem::Value(e) => {
                    let v = self.eval_r(f, e)?;
                    if quoted && !first {
                        text.push(',');
                    }
                    first = false;
                    text.push_str(&print_text(&v, quoted)?);
                }
                PrintItem::Zone if !quoted => text.extend(std::iter::repeat_n(' ', PRINT_ZONE - column % PRINT_ZONE)),
                PrintItem::Join | PrintItem::Zone => {}
                PrintItem::Spaces(e) => text.extend(std::iter::repeat_n(' ', self.print_count(f, e)?)),
                PrintItem::Column(e) => {
                    let to = self.print_count(f, e)?.saturating_sub(1);
                    if to < column {
                        text.push_str("\r\n");
                        column = 0;
                    }
                    text.extend(std::iter::repeat_n(' ', to - column));
                    column = to;
                    continue;
                }
            }
            let added = text.get(from..).unwrap_or_default();
            column = match added.rfind('\n') {
                Some(i) => added.get(i + 1..).unwrap_or_default().chars().count(),
                None => column + added.chars().count(),
            };
        }
        if !matches!(items.last(), Some(PrintItem::Join | PrintItem::Zone)) {
            text.push_str("\r\n");
            column = 0;
        }
        self.print_columns.insert(n, column);
        self.host.file_write(n, &text)
    }

    /// The number in `Spc(n)` or `Tab(n)`.
    fn print_count(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<usize> {
        Ok(usize::try_from(self.eval_r(f, e)?.to_i32()?).unwrap_or(0).min(MAX_PRINT_SPACES))
    }

    /// `Debug.Print`: `,` is a tab in the Immediate window. Numbers keep the space for their sign
    /// only between `;`, where it is what tells them apart.
    fn exec_debug_print(&mut self, f: &mut Frame<'a>, items: &[PrintItem]) -> Result<()> {
        let joined = items.iter().any(|i| matches!(i, PrintItem::Join));
        let mut text = String::new();
        for item in items {
            match item {
                PrintItem::Value(e) => {
                    let v = self.eval_r(f, e)?;
                    text.push_str(&if joined { print_text(&v, false)? } else { v.to_text()? });
                }
                PrintItem::Zone => text.push('\t'),
                PrintItem::Join => {}
                PrintItem::Spaces(e) => text.extend(std::iter::repeat_n(' ', self.print_count(f, e)?)),
                PrintItem::Column(e) => {
                    let to = self.print_count(f, e)?.saturating_sub(1);
                    let before = if self.debug_open { self.debug.last().map_or(0, |l| l.chars().count()) } else { 0 };
                    text.extend(std::iter::repeat_n(' ', to.saturating_sub(before + text.chars().count())));
                }
            }
        }
        match self.debug.last_mut().filter(|_| self.debug_open) {
            Some(line) => line.push_str(&text),
            None => self.debug.push(text),
        }
        self.debug_open = matches!(items.last(), Some(PrintItem::Join | PrintItem::Zone));
        Ok(())
    }

    fn exec_control(&mut self, f: &mut Frame<'a>, kind: &'a StmtKind) -> Result<Flow> {
        match kind {
            StmtKind::If { branches, otherwise } => {
                for (cond, body) in branches {
                    if self.holds(f, cond)? {
                        return self.exec_block(f, body);
                    }
                }
                match otherwise {
                    Some(body) => self.exec_block(f, body),
                    None => Ok(Flow::Next),
                }
            }
            StmtKind::For { var, from, to, step, body } => self.exec_for(f, var, from, to, step.as_ref(), body),
            StmtKind::ForEach { var, collection, body } => self.exec_for_each(f, var, collection, body),
            StmtKind::Do { cond, until, post, body } => self.exec_do(f, cond.as_ref(), *until, *post, body),
            StmtKind::While(cond, body) => {
                while self.eval_r(f, cond)?.to_bool()? {
                    self.steps += 1;
                    match self.exec_block(f, body)? {
                        Flow::Next => {}
                        Flow::Exit(ExitKind::Do) => break,
                        other => return Ok(other),
                    }
                }
                Ok(Flow::Next)
            }
            StmtKind::Select { subject, cases, otherwise } => {
                let v = self.eval_r(f, subject)?;
                for (tests, body) in cases {
                    for t in tests {
                        if self.case_matches(f, &v, t)? {
                            return self.exec_block(f, body);
                        }
                    }
                }
                match otherwise {
                    Some(body) => self.exec_block(f, body),
                    None => Ok(Flow::Next),
                }
            }
            StmtKind::With(target, body) => {
                let v = self.eval(f, target)?;
                f.with.push(v);
                let r = self.exec_block(f, body);
                f.with.pop();
                r
            }
            _ => Ok(Flow::Next),
        }
    }

    /// The condition of an `If`. One that fails under `On Error Resume Next` goes on with the next
    /// statement, which is the first of that branch.
    fn holds(&mut self, f: &mut Frame<'a>, cond: &Expr) -> Result<bool> {
        match self.eval_r(f, cond).and_then(|v| v.to_bool()) {
            Err(e) if !is_signal(e.number) && !f.handling && matches!(f.on_error, OnErr::ResumeNext) => {
                let source = e.source.as_deref().unwrap_or("VBAProject").to_string();
                self.err = ErrState { number: e.number, description: e.description, source, line: f.line, ..ErrState::default() };
                Ok(true)
            }
            r => r,
        }
    }

    fn case_matches(&mut self, f: &mut Frame<'a>, v: &Value, t: &CaseTest) -> Result<bool> {
        Ok(match t {
            CaseTest::Value(e) => {
                let x = self.eval_r(f, e)?;
                ops::compare(v, &x, f.text)? == Some(std::cmp::Ordering::Equal)
            }
            CaseTest::Range(a, b) => {
                let (lo, hi) = (self.eval_r(f, a)?, self.eval_r(f, b)?);
                ops::compare(v, &lo, f.text)?.is_some_and(|o| o.is_ge()) && ops::compare(v, &hi, f.text)?.is_some_and(|o| o.is_le())
            }
            CaseTest::Is(op, e) => {
                let x = self.eval_r(f, e)?;
                matches!(ops::comparison(*op, v, &x, f.text)?, Value::Bool(true))
            }
        })
    }

    fn exec_for(&mut self, f: &mut Frame<'a>, var: &Expr, from: &Expr, to: &Expr, step: Option<&Expr>, body: &'a [Stmt]) -> Result<Flow> {
        let start = self.eval_r(f, from)?;
        let end = self.eval_r(f, to)?;
        let stp = match step {
            Some(e) => self.eval_r(f, e)?,
            None => Value::Int(1),
        };
        let kinds = [&start, &end, &stp];
        let (mut i, limit, inc) = (start.to_f64()?, end.to_f64()?, stp.to_f64()?);
        if inc == 0.0 {
            return Err(VbError::invalid_call());
        }
        let counter = |i: f64| ops::counter(&kinds, i);
        loop {
            if (inc > 0.0 && i > limit) || (inc < 0.0 && i < limit) {
                break;
            }
            self.steps += 1;
            self.assign(f, var, counter(i), false)?;
            match self.exec_block(f, body)? {
                Flow::Next => {}
                Flow::Exit(ExitKind::For) => return Ok(Flow::Next),
                other => return Ok(other),
            }
            // The counter may have been changed by the body.
            i = self.eval_r(f, var)?.to_f64()? + inc;
            if self.steps > self.max_steps {
                return Err(VbError::new(1004, "The macro ran for too long and was stopped"));
            }
        }
        // After a completed loop the counter holds the first value past the limit.
        self.assign(f, var, counter(i), false)?;
        Ok(Flow::Next)
    }

    fn exec_for_each(&mut self, f: &mut Frame<'a>, var: &Expr, collection: &Expr, body: &'a [Stmt]) -> Result<Flow> {
        let items = match self.eval(f, collection)? {
            Value::Array(a) if !a.borrow().bounds.is_empty() => a.borrow().in_turn(),
            Value::Object(Some(o)) => self.enumerate(&o)?,
            _ => return Err(VbError::new(92, "For loop not initialized")),
        };
        for item in items {
            self.steps += 1;
            let set = matches!(item, Value::Object(_));
            self.assign(f, var, item, set)?;
            match self.exec_block(f, body)? {
                Flow::Next => {}
                Flow::Exit(ExitKind::For) => return Ok(Flow::Next),
                other => return Ok(other),
            }
        }
        Ok(Flow::Next)
    }

    fn exec_do(&mut self, f: &mut Frame<'a>, cond: Option<&Expr>, until: bool, post: bool, body: &'a [Stmt]) -> Result<Flow> {
        loop {
            self.steps += 1;
            if self.steps > self.max_steps {
                return Err(VbError::new(1004, "The macro ran for too long and was stopped"));
            }
            if !post && !self.do_continues(f, cond, until)? {
                return Ok(Flow::Next);
            }
            match self.exec_block(f, body)? {
                Flow::Next => {}
                Flow::Exit(ExitKind::Do) => return Ok(Flow::Next),
                other => return Ok(other),
            }
            if post && !self.do_continues(f, cond, until)? {
                return Ok(Flow::Next);
            }
        }
    }

    fn do_continues(&mut self, f: &mut Frame<'a>, cond: Option<&Expr>, until: bool) -> Result<bool> {
        match cond {
            None => Ok(true),
            Some(c) => {
                let v = self.eval_r(f, c)?.to_bool()?;
                Ok(v != until)
            }
        }
    }

    // ---- variables ----

    pub(crate) fn declare(&mut self, f: &mut Frame<'a>, item: &DimItem) -> Result<Var> {
        self.declare_in(f, item, 0, &mut MAX_ARRAY_ELEMENTS.clone())
    }

    /// [`Vm::declare`] for a variable or a field `deep` records inside one; `room` is how many
    /// more values it may hold.
    fn declare_in(&mut self, f: &mut Frame<'a>, item: &DimItem, deep: u32, room: &mut usize) -> Result<Var> {
        let ty = self.names.resolve(&item.ty);
        if let Some(bounds) = &item.bounds {
            let dims = self.bounds(f, bounds)?;
            let mut a = self.new_array(f.module, dims, &ty, deep, room)?;
            a.fixed = true;
            return Ok(Var { value: Value::array(a), ty, kind: VarKind::Array });
        }
        if item.dynamic {
            return Ok(Var { value: Value::array(VArray::unallocated(ty.clone())), ty, kind: VarKind::Array });
        }
        let kind = if item.is_new {
            VarKind::New
        } else if item.with_events {
            VarKind::Events
        } else {
            VarKind::Plain
        };
        Ok(Var { value: self.blank_in(f.module, &ty, deep, room)?, ty, kind })
    }

    fn bounds(&mut self, f: &mut Frame<'a>, bounds: &[(Option<Expr>, Expr)]) -> Result<Vec<(i32, i32)>> {
        let mut dims = Vec::with_capacity(bounds.len());
        for (lo, hi) in bounds {
            let lo = match lo {
                Some(e) => self.eval_r(f, e)?.to_i32()?,
                None => f.base,
            };
            dims.push((lo, self.eval_r(f, hi)?.to_i32()?));
        }
        Ok(dims)
    }

    /// An array of `ty` as `module` sees it: each element of a `Type` is a record of its own.
    fn new_array(&mut self, module: usize, dims: Vec<(i32, i32)>, ty: &VType, deep: u32, room: &mut usize) -> Result<VArray> {
        let mut a = VArray::new(dims, ops::default_value(ty))?;
        *room = room.checked_sub(a.data.len()).ok_or_else(|| VbError::new(7, "Out of memory"))?;
        a.ty = ty.clone();
        if matches!(ty, VType::Object(n) if self.names.record(module, n).is_some()) {
            for x in &mut a.data {
                *x = self.blank_in(module, ty, deep, room)?;
            }
        }
        Ok(a)
    }

    /// What a variable of type `ty` holds before it is assigned.
    pub(crate) fn blank(&mut self, module: usize, ty: &VType) -> Result<Value> {
        self.blank_in(module, ty, 0, &mut MAX_ARRAY_ELEMENTS.clone())
    }

    fn blank_in(&mut self, module: usize, ty: &VType, deep: u32, room: &mut usize) -> Result<Value> {
        let VType::Object(n) = ty else { return Ok(ops::default_value(ty)) };
        let Some((owner, def)) = self.names.record(module, n) else { return Ok(Value::nothing()) };
        if deep >= MAX_TYPE_DEPTH {
            return Err(VbError::new(28, "Out of stack space"));
        }
        let mut f = self.frame(owner);
        let mut fields = Vec::with_capacity(def.fields.len());
        for item in &def.fields {
            *room = room.checked_sub(1).ok_or_else(|| VbError::new(7, "Out of memory"))?;
            fields.push((item.name.clone(), self.declare_in(&mut f, item, deep + 1, room)?));
        }
        Ok(Value::object(Record::new((owner, def.name.clone()), &def.display, fields)))
    }

    fn redim(&mut self, f: &mut Frame<'a>, item: &ReDimItem, preserve: bool) -> Result<()> {
        let dims = self.bounds(f, &item.bounds)?;
        let held = match &item.target {
            Expr::Name(n) => self.var(f, n).cloned(),
            other => match self.follow(f, other)? {
                Some((_, Some(Place::Field(o, n)))) => o.downcast::<Record>().map(|r| r.field(&n)).transpose()?,
                Some((value @ Value::Array(_), _)) => Some(Var::new(value, VType::Variant)),
                _ => return Err(VbError::type_mismatch()),
            },
        };
        let old = match held.as_ref().map(|v| (&v.value, v)) {
            Some((Value::Array(a), _)) if a.borrow().fixed => return Err(VbError::new(10, "This array is fixed or temporarily locked")),
            Some((Value::Array(a), _)) => Some(a.clone()),
            Some((_, v)) if !matches!(v.ty, VType::Variant) => return Err(VbError::type_mismatch()),
            _ => None,
        };
        let ty = match (&item.ty, &old) {
            (VType::Variant, Some(a)) => a.borrow().ty.clone(),
            (ty, _) => self.names.resolve(ty),
        };
        let mut new = self.new_array(f.module, dims, &ty, 0, &mut MAX_ARRAY_ELEMENTS.clone())?;
        if preserve && let Some(old) = &old {
            let old = old.borrow();
            if !old.bounds.is_empty() {
                if !only_the_end_differs(&old.bounds, &new.bounds) {
                    return Err(VbError::subscript());
                }
                copy_overlap(&old, &mut new);
            }
        }
        match (&item.target, held) {
            (Expr::Name(n), None) => {
                f.vars.insert(n.clone(), Var { value: Value::array(new), ty, kind: VarKind::Array });
            }
            (Expr::Name(n), Some(_)) => {
                if let Some(v) = self.var_mut(f, n) {
                    v.value = Value::array(new);
                }
            }
            (other, _) => match self.follow(f, other)? {
                Some((Value::Array(a), _)) => *a.borrow_mut() = new,
                Some((_, Some(Place::Field(o, n)))) => o.downcast::<Record>().map_or(Ok(()), |r| r.put(&n, Value::array(new)))?,
                _ => {}
            },
        }
        Ok(())
    }

    /// `Erase`: a fixed array is cleared, another freed.
    fn erase(&mut self, module: usize, a: &Rc<RefCell<VArray>>) -> Result<()> {
        let (dims, ty, fixed) = {
            let a = a.borrow();
            (a.bounds.clone(), a.ty.clone(), a.fixed)
        };
        let mut new = if fixed { self.new_array(module, dims, &ty, 0, &mut MAX_ARRAY_ELEMENTS.clone())? } else { VArray::unallocated(ty) };
        new.fixed = fixed;
        // Dropped once the array is no longer borrowed: what it held may be freed now.
        let old = std::mem::replace(&mut *a.borrow_mut(), new);
        drop(old);
        Ok(())
    }

    fn var_mut<'x>(&'x mut self, f: &'x mut Frame<'a>, n: &Name) -> Option<&'x mut Var> {
        if f.vars.contains_key(n) {
            return f.vars.get_mut(n);
        }
        if f.statics.contains(n) {
            return self.memory.statics.get_mut(&f.static_key(n));
        }
        if f.id != 0 && self.memory.instances.get(&f.id).is_some_and(|i| i.vars.contains_key(n)) {
            return self.memory.instances.get_mut(&f.id).and_then(|i| i.vars.get_mut(n));
        }
        self.memory.get_mut(f.module, n)
    }

    /// The variable `n` as code in `f` sees it: a local one, a `Static` one, the object's or the
    /// module's.
    pub(crate) fn var<'x>(&'x self, f: &'x Frame<'a>, n: &Name) -> Option<&'x Var> {
        if let Some(v) = f.vars.get(n) {
            return Some(v);
        }
        if f.statics.contains(n) {
            return self.memory.statics.get(&f.static_key(n));
        }
        if f.id != 0
            && let Some(v) = self.memory.instances.get(&f.id).and_then(|i| i.vars.get(n))
        {
            return Some(v);
        }
        self.memory.get(f.module, n)
    }

    /// `Static n`: declared the first time the procedure gets here, and kept from then on.
    fn declare_static(&mut self, f: &mut Frame<'a>, item: &DimItem) -> Result<()> {
        let key = f.static_key(&item.name);
        if !self.memory.statics.contains_key(&key) {
            let var = self.declare(f, item)?;
            self.memory.statics.insert(key, var);
        }
        if !f.statics.contains(&item.name) {
            f.statics.push(item.name.clone());
        }
        Ok(())
    }

    /// What the variable `n` holds, or `None` when there is none by that name.
    pub(crate) fn read_var(&mut self, f: &mut Frame<'a>, n: &Name) -> Result<Option<Value>> {
        let made = match self.var(f, n) {
            None => return Ok(None),
            Some(v) if v.kind != VarKind::New => return Ok(Some(v.value.clone())),
            Some(v) => v.clone(),
        };
        let Some(o) = self.made(&made)? else { return Ok(Some(made.value)) };
        if let Some(v) = self.var_mut(f, n) {
            v.value = o.clone();
        }
        Ok(Some(o))
    }

    /// `n = value`, or `Set` it.
    pub(crate) fn assign_var(&mut self, f: &mut Frame<'a>, n: &Name, value: Value, set: bool) -> Result<()> {
        let Some(held) = self.var(f, n) else {
            let want: fn(ProcKind) -> bool = if set { |k| k == ProcKind::PropertySet } else { |k| k == ProcKind::PropertyLet };
            if self.is_form_word(f, n) {
                let value = if set { value } else { self.rvalue(value)? };
                return self.form_word(f, n, &[], Some(value)).unwrap_or_else(|| Err(VbError::not_defined(n))).map(|_| ());
            }
            if let Some((mi, p)) = self.find(n, f.module, want) {
                let me = f.me.clone().filter(|_| mi == f.module);
                return self.call_setter(mi, p, &[], value, me);
            }
            f.vars.insert(n.clone(), Var::new(fresh(value), VType::Variant));
            return Ok(());
        };
        // Without `Set`, what an object variable holds takes the value (`cell = 5`).
        if !set
            && matches!(held.ty, VType::Object(_))
            && !matches!(value, Value::Object(_))
            && let Value::Object(Some(o)) = &held.value
            && o.downcast::<Record>().is_none()
        {
            let o = o.clone();
            return self.assign_member(&o, "", &[], value, false);
        }
        // The common case, without a copy of what it holds.
        if matches!(held.kind, VarKind::Plain | VarKind::Const)
            && matches!(held.ty, VType::Variant)
            && !matches!(value, Value::Array(_) | Value::Object(_))
        {
            if let Some(v) = self.var_mut(f, n) {
                v.value = value;
            }
            return Ok(());
        }
        let held = held.clone();
        self.check_class(f.module, &held.ty, &value)?;
        if let Some(value) = held.fit(value)? {
            drop(held);
            if let Some(v) = self.var_mut(f, n) {
                v.value = value;
            }
        }
        Ok(())
    }

    fn assign(&mut self, f: &mut Frame<'a>, target: &Expr, value: Value, set: bool) -> Result<()> {
        match target {
            Expr::Name(n) => self.assign_var(f, n, value, set),
            Expr::Call(base, args) => self.assign_call(f, base, args, value, set),
            Expr::Member(base, name) => self.assign_to(f, base, name, &[], value, set),
            Expr::WithMember(name) => {
                let obj = self.with_object(f)?;
                self.put_member(f, &obj, name, &[], value, set)
            }
            _ => Err(VbError::new(451, crate::errors::message(451))),
        }
    }

    /// `base.name(args) = value`.
    fn assign_to(&mut self, f: &mut Frame<'a>, base: &Expr, name: &Name, args: &[Arg], value: Value, set: bool) -> Result<()> {
        if let Some((v, _)) = self.follow(f, base)? {
            return self.put_member(f, &object_of(v)?, name, args, value, set);
        }
        if let Expr::Name(m) = base
            && let Some(mi) = self.project.module_index(m).filter(|mi| !self.names.is_class(*mi))
        {
            let want = if set { ProcKind::PropertySet } else { ProcKind::PropertyLet };
            if let Some(p) = self.parsed(mi).and_then(|m| m.procs.iter().find(|p| p.name == *name && p.kind == want)) {
                let argv = self.eval_args(f, args)?;
                return self.call_setter(mi, p, &argv, value, None);
            }
            if let Some(held) = self.memory.modules.get(mi).and_then(|m| m.get(name)).cloned() {
                if !args.is_empty() {
                    let argv = self.eval_args(f, args)?;
                    return self.set_at(held.value, &argv, value);
                }
                if let Some(value) = held.fit(value)?
                    && let Some(v) = self.memory.modules.get_mut(mi).and_then(|m| m.get_mut(name))
                {
                    v.value = value;
                }
                return Ok(());
            }
        }
        let obj = object_of(self.eval(f, base)?)?;
        self.put_member(f, &obj, name, args, value, set)
    }

    fn put_member(&mut self, f: &mut Frame<'a>, obj: &Obj, name: &Name, args: &[Arg], value: Value, set: bool) -> Result<()> {
        if let Some(r) = obj.downcast::<Record>() {
            if args.is_empty() {
                let value = if set { value } else { self.rvalue(value)? };
                return r.put(name, value);
            }
            let argv = self.eval_args(f, args)?;
            return self.set_at(r.field(name)?.value, &argv, value);
        }
        let argv = self.eval_args(f, args)?;
        self.assign_member(obj, name, &argv, value, set)
    }

    /// Sets a property. The interpreter's own objects take the value of an object assigned to
    /// them; a host object gets it as it is.
    pub(crate) fn assign_member(&mut self, obj: &Obj, name: &str, args: &[CallArg], value: Value, set: bool) -> Result<()> {
        if let Some(i) = obj.downcast::<Instance>() {
            let value = if set { value } else { self.rvalue(value)? };
            return self.set_instance_member(obj, i, name, args, value, set);
        }
        let native = obj.downcast::<ErrObject>().is_some()
            || obj.downcast::<DebugObject>().is_some()
            || obj.downcast::<Collection>().is_some()
            || obj.downcast::<Dictionary>().is_some()
            || obj.downcast::<RegExp>().is_some();
        // A dictionary keeps the object that `Set` gives it.
        let value = if native && !set { fresh(self.rvalue(value)?) } else { value };
        self.member(obj, name, args, Some(value)).map(|_| ())
    }

    fn assign_call(&mut self, f: &mut Frame<'a>, base: &Expr, args: &[Arg], value: Value, set: bool) -> Result<()> {
        let held = match base {
            Expr::Member(b, name) => return self.assign_to(f, b, name, args, value, set),
            Expr::WithMember(name) => {
                let obj = self.with_object(f)?;
                return self.put_member(f, &obj, name, args, value, set);
            }
            Expr::Name(n) => match self.read_var(f, n)? {
                Some(v) => v,
                None => return self.assign_free(f, n, args, value, set),
            },
            other => self.eval(f, other)?,
        };
        let argv = self.eval_args(f, args)?;
        match &held {
            Value::Array(a) => {
                let idx = self.indexes(&argv)?;
                put_element(a, &idx, value)
            }
            Value::Object(Some(o)) => self.assign_member(o, "", &argv, value, set),
            Value::Object(None) => Err(VbError::not_set()),
            _ => Err(VbError::subscript()),
        }
    }

    /// `n(args) = value` where `n` is no variable: a property, `Mid` or a name of the host's.
    fn assign_free(&mut self, f: &mut Frame<'a>, n: &Name, args: &[Arg], value: Value, set: bool) -> Result<()> {
        let want: fn(ProcKind) -> bool = if set { |k| k == ProcKind::PropertySet } else { |k| k == ProcKind::PropertyLet };
        if let Some((mi, p)) = self.find(n, f.module, want) {
            let me = f.me.clone().filter(|_| mi == f.module);
            let argv = self.eval_args(f, args)?;
            return self.call_setter(mi, p, &argv, value, me);
        }
        let argv = self.eval_args(f, args)?;
        if self.is_form_word(f, n) {
            return self.form_word(f, n, &argv, Some(value)).unwrap_or_else(|| Err(VbError::not_defined(n))).map(|_| ());
        }
        if &**n == "mid"
            && let Some(Expr::Name(_) | Expr::Member(..) | Expr::WithMember(_) | Expr::Call(..)) = args.first().and_then(|a| a.value.as_ref())
            && let Some(target) = args.first().and_then(|a| a.value.as_ref())
        {
            let mut v = Vec::with_capacity(argv.len());
            for a in argv {
                v.push(self.rvalue(a.value)?);
            }
            let text = crate::builtins::replace_mid(&v, &value.to_text()?)?;
            return self.assign(f, target, Value::string(text), false);
        }
        match self.host.global(n, &argv, Some(value))? {
            Some(_) => Ok(()),
            None => Err(VbError::not_defined(n)),
        }
    }

    pub(crate) fn with_object(&mut self, f: &Frame<'a>) -> Result<Obj> {
        match f.with.last() {
            Some(Value::Object(Some(o))) => Ok(o.clone()),
            Some(Value::Object(None)) | None => Err(VbError::not_set()),
            Some(_) => Err(VbError::object_required()),
        }
    }

    // ---- expressions ----

    /// The value of `e` for use as an operand: an object stands for its default member.
    pub(crate) fn eval_r(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<Value> {
        let v = self.eval(f, e)?;
        self.rvalue(v)
    }

    pub(crate) fn rvalue(&mut self, v: Value) -> Result<Value> {
        match v {
            Value::Object(Some(o)) => {
                if o.downcast::<Collection>().is_some()
                    || o.downcast::<Dictionary>().is_some()
                    || regexp_objects::has_no_value(&o)
                    || o.downcast::<Record>().is_some()
                {
                    return Ok(Value::Object(Some(o)));
                }
                let d = self.member(&o, "", &[], None)?;
                // A default member that is itself an object (a Range's Item) is not unwrapped twice.
                Ok(d)
            }
            Value::Object(None) => Err(VbError::not_set()),
            other => Ok(other),
        }
    }

    pub(crate) fn eval(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<Value> {
        match e {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Name(n) => match self.read_var(f, n)? {
                Some(v) => Ok(v),
                None => match self.eval_free_name(f, n) {
                    // Without `Option Explicit` a name that was never declared is an empty Variant, as
                    // in Excel (`total = total + x` as the first use of `total`).
                    Err(e) if e.number == 35 && self.module_is_lenient(f) => Ok(Value::Empty),
                    r => r,
                },
            },
            Expr::Member(..) | Expr::WithMember(_) | Expr::Call(..) => {
                if let Some((v, _)) = self.follow(f, e)? {
                    return Ok(v);
                }
                match e {
                    Expr::Member(b, n) => self.free_member(f, b, n, &[]),
                    Expr::Call(b, args) => match &**b {
                        Expr::Name(n) => self.call_name(f, n, args),
                        Expr::Member(x, n) => self.free_member(f, x, n, args),
                        other => {
                            let v = self.eval(f, other)?;
                            self.at(f, v, args).map(|(v, _)| v)
                        }
                    },
                    _ => Err(VbError::not_set()),
                }
            }
            // By value: a copy, or what the object stands for.
            Expr::Paren(x) => {
                let v = self.eval(f, x)?;
                match &v {
                    Value::Object(Some(o)) if o.downcast::<Record>().is_none() => {
                        let stands = self.rvalue(v.clone());
                        stands.or_else(|e| if e.number == 438 { Ok(v) } else { Err(e) })
                    }
                    _ => Ok(fresh(v)),
                }
            }
            Expr::Unary(op, x) => {
                let v = self.eval_r(f, x)?;
                ops::unary(*op, &v)
            }
            Expr::Binary(op, a, b) => self.eval_binary(f, *op, a, b),
            Expr::New(c) => self.new_object(c),
            Expr::TypeOf(x, class) => {
                let v = self.eval(f, x)?;
                Ok(Value::Bool(match v {
                    Value::Object(Some(o)) => self.is_a(&o, class),
                    _ => false,
                }))
            }
        }
    }

    fn eval_binary(&mut self, f: &mut Frame<'a>, op: Bin, a: &Expr, b: &Expr) -> Result<Value> {
        if op == Bin::Is {
            let (x, y) = (self.eval(f, a)?, self.eval(f, b)?);
            return Ok(Value::Bool(match (&x, &y) {
                (Value::Object(p), Value::Object(q)) => match (p, q) {
                    (None, None) => true,
                    (Some(p), Some(q)) => p.same(q),
                    _ => false,
                },
                _ => return Err(VbError::object_required()),
            }));
        }
        let x = self.eval_r(f, a)?;
        let y = self.eval_r(f, b)?;
        match op {
            Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::IntDiv | Bin::Mod | Bin::Pow => {
                let r = ops::arith(op, &x, &y)?;
                if ops::overflows(&x, &y, &r) && op != Bin::Div && op != Bin::Pow && self.is_typed(f, a) && self.is_typed(f, b) {
                    return Err(VbError::overflow());
                }
                Ok(r)
            }
            Bin::Concat => ops::concat(&x, &y),
            Bin::Eq | Bin::Ne | Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge => ops::comparison(op, &x, &y, f.text),
            Bin::Like => Ok(Value::Bool(ops::like(&x.to_text()?, &y.to_text()?, f.text))),
            _ => ops::logic(op, &x, &y),
        }
    }

    /// Whether the type of `e` is known before it runs. Arithmetic on two such whole numbers has
    /// their type, and is an overflow past it; on a Variant it moves to a wider one.
    fn is_typed(&self, f: &Frame<'a>, e: &Expr) -> bool {
        match e {
            Expr::Lit(_) => true,
            Expr::Name(n) => self.var(f, n).is_some_and(|v| v.kind == VarKind::Const || !matches!(v.ty, VType::Variant)),
            Expr::Call(b, _) => {
                matches!(&**b, Expr::Name(n) if self.var(f, n).is_some_and(|v| v.kind == VarKind::Array && !matches!(v.ty, VType::Variant)))
            }
            Expr::Paren(x) | Expr::Unary(_, x) => self.is_typed(f, x),
            Expr::Binary(_, a, b) => self.is_typed(f, a) && self.is_typed(f, b),
            _ => false,
        }
    }

    /// Whether the module running in `f` lacks `Option Explicit`.
    pub(crate) fn module_is_lenient(&self, f: &Frame<'a>) -> bool {
        self.project.modules.get(f.module).and_then(|m| m.parsed.as_ref().ok()).is_some_and(|m| !m.explicit)
    }

    /// A name that is not a variable: a constant, a procedure, a built-in or a host name.
    pub(crate) fn eval_free_name(&mut self, f: &mut Frame<'a>, n: &Name) -> Result<Value> {
        match &**n {
            "nothing" => return Ok(Value::nothing()),
            "empty" => return Ok(Value::Empty),
            "null" => return Ok(Value::Null),
            "err" => return Ok(Value::object(ErrObject)),
            "erl" => return Ok(Value::Long(self.err.line)),
            "debug" => return Ok(Value::object(DebugObject)),
            "me" => {
                if let Some(o) = &f.me {
                    return Ok(Value::Object(Some(o.clone())));
                }
                if let Some(v) = self.project.modules.get(f.module).and_then(|m| self.host.module_object(&m.name)) {
                    return Ok(v);
                }
            }
            _ => {}
        }
        if let Some(v) = crate::builtins::vb_constant(n) {
            return Ok(v);
        }
        if self.is_form_word(f, n)
            && let Some(r) = self.form_word(f, n, &[], None)
        {
            return r;
        }
        if let Some((mi, p)) = self.find(n, f.module, |k| matches!(k, ProcKind::Sub | ProcKind::Function | ProcKind::PropertyGet)) {
            let me = f.me.clone().filter(|_| mi == f.module);
            return self.call_proc(mi, p, Vec::new(), me).map(|c| c.value);
        }
        if let Some(r) = self.predeclared(n) {
            return r;
        }
        if &**n == "userforms" {
            return Ok(Vm::user_forms());
        }
        self.free_value(f, n, &[])
    }

    fn free_value(&mut self, f: &Frame<'a>, n: &Name, args: &[CallArg]) -> Result<Value> {
        if let Some(r) = self.builtin_in(f, n, args) {
            return r;
        }
        match self.host.global(n, args, None)? {
            Some(v) => Ok(v),
            None => Err(VbError::not_defined(n)),
        }
    }

    /// A built-in function, with the options of the module that calls it.
    fn builtin_in(&mut self, f: &Frame<'a>, n: &str, args: &[CallArg]) -> Option<Result<Value>> {
        (self.fold, self.base) = (f.text, f.base);
        self.builtin(n, args)
    }

    pub(crate) fn eval_args(&mut self, f: &mut Frame<'a>, args: &[Arg]) -> Result<Vec<CallArg>> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            let value = match &a.value {
                Some(e) => self.eval(f, e)?,
                None => Value::Missing,
            };
            out.push(CallArg { name: a.name.as_ref().map(|n| n.to_string()), value });
        }
        Ok(out)
    }

    fn call_name(&mut self, f: &mut Frame<'a>, n: &Name, args: &[Arg]) -> Result<Value> {
        if self.is_form_word(f, n) && (&**n != "left" || args.is_empty()) {
            let argv = self.eval_args(f, args)?;
            if let Some(r) = self.form_word(f, n, &argv, None) {
                return r;
            }
        }
        if let Some((mi, p)) = self.find(n, f.module, |k| matches!(k, ProcKind::Sub | ProcKind::Function | ProcKind::PropertyGet)) {
            let me = f.me.clone().filter(|_| mi == f.module);
            return self.call_or_index(f, mi, p, args, me);
        }
        if let Some(r) = self.predeclared(n) {
            let v = r?;
            return self.at(f, v, args).map(|(v, _)| v);
        }
        let argv = self.eval_args(f, args)?;
        if let ("load" | "unload", [form]) = (&**n, argv.as_slice())
            && let Some(r) = self.load_word(n, &form.value)
        {
            return r;
        }
        if &**n == "userforms" {
            return self.index_value(Vm::user_forms(), &argv);
        }
        self.free_value(f, n, &argv)
    }

    /// `value(args)` for a value that is not a procedure: an array element or an object's
    /// default member.
    pub(crate) fn index_value(&mut self, v: Value, args: &[CallArg]) -> Result<Value> {
        match v {
            Value::Array(a) => {
                let idx = self.indexes(args)?;
                a.borrow().get(&idx)
            }
            Value::Object(Some(o)) => self.member(&o, "", args, None),
            Value::Object(None) => Err(VbError::not_set()),
            _ => Err(VbError::new(13, "Type mismatch")),
        }
    }

    /// `Application.Run`: a procedure named by text (`Proc`, `Module.Proc` or `'Book.xlsm'!Proc`).
    fn application_run(&mut self, args: &[CallArg]) -> Result<Value> {
        let mut vals = Vec::new();
        for a in args.iter().filter(|a| a.name.is_none()) {
            vals.push(self.rvalue(a.value.clone())?);
        }
        let mut it = vals.into_iter();
        let name = match it.next() {
            Some(Value::Str(s)) => s.to_string(),
            _ => return Err(VbError::invalid_call()),
        };
        let name = name.rsplit_once('!').map_or(name.as_str(), |(_, n)| n).trim_matches('\'').to_string();
        self.run(&name, it.collect())
    }

    /// `base.name(args)` where `base` does not start at a variable: `Module.Procedure`,
    /// `Enum.member`, `VBA.Function` or a member of an object.
    fn free_member(&mut self, f: &mut Frame<'a>, base: &Expr, name: &Name, args: &[Arg]) -> Result<Value> {
        // `E.member` and `Module.E.member`.
        let list = match base {
            Expr::Name(e) => Some(e),
            Expr::Member(m, e) if matches!(&**m, Expr::Name(m) if self.project.module_index(m).is_some()) => Some(e),
            _ => None,
        };
        if list.is_some_and(|e| self.names.enums.contains(e))
            && let Some(v) = self.memory.get(f.module, name)
        {
            return Ok(v.value.clone());
        }
        if let Expr::Name(m) = base {
            if let Some(mi) = self.project.module_index(m).filter(|mi| !self.names.is_class(*mi))
                && let Some(r) = self.module_member(f, mi, name, args)
            {
                return r;
            }
            // `Application.Run "Name", args`: another procedure of the project, by name.
            if &**m == "application" && &**name == "run" {
                let argv = self.eval_args(f, args)?;
                return self.application_run(&argv);
            }
            if matches!(
                &**m,
                "vba" | "vbmath" | "strings" | "conversion" | "interaction" | "information" | "datetime" | "filesystem" | "math" | "financial"
            ) {
                if args.is_empty()
                    && let Some(v) = crate::builtins::vb_constant(name)
                {
                    return Ok(v);
                }
                let argv = self.eval_args(f, args)?;
                if let Some(r) = self.builtin_in(f, name, &argv) {
                    return r;
                }
            }
        }
        let obj = object_of(self.eval(f, base)?)?;
        self.step(f, &obj, name, args).map(|(v, _)| v)
    }

    /// A member of an object: VBA's own objects here, everything else the host's.
    pub(crate) fn member(&mut self, obj: &Obj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        if obj.downcast::<ErrObject>().is_some() {
            return self.err_member(name, args, assign);
        }
        if obj.downcast::<DebugObject>().is_some() {
            return self.debug_member(name);
        }
        if let Some(i) = obj.downcast::<Instance>() {
            return self.instance_member(obj, i, name, args, assign);
        }
        if let Some(c) = obj.downcast::<Collection>() {
            // What `For Each` goes through, for a class that hands it on as its own.
            if name == "_newenum" {
                return Ok(Value::Object(Some(obj.clone())));
            }
            return c.member(name, args);
        }
        if let Some(d) = obj.downcast::<Dictionary>() {
            return d.member(name, args, assign);
        }
        if let Some(p) = obj.downcast::<Part>() {
            return self.part_member(p, name, args, assign);
        }
        if let Some(r) = obj.downcast::<Returned>() {
            return r.member(name, assign);
        }
        if let Some(r) = regexp_objects::member(obj, name, args, assign.as_ref()) {
            return r;
        }
        self.host.member(obj, name, args, assign)
    }

    pub(crate) fn enumerate(&mut self, obj: &Obj) -> Result<Vec<Value>> {
        if let Some(i) = obj.downcast::<Instance>() {
            return self.enumerate_instance(obj, i);
        }
        if let Some(c) = obj.downcast::<Collection>() {
            return Ok(c.items());
        }
        if let Some(d) = obj.downcast::<Dictionary>() {
            return Ok(d.keys());
        }
        if let Some(p) = obj.downcast::<Part>() {
            return self.part_items(p);
        }
        if let Some(items) = regexp_objects::items(obj) {
            return Ok(items);
        }
        self.host.enumerate(obj)
    }

    fn debug_member(&mut self, name: &str) -> Result<Value> {
        match name {
            "assert" => Ok(Value::Empty),
            other => Err(VbError::no_member(other)),
        }
    }

    pub(crate) fn new_object(&mut self, class: &str) -> Result<Value> {
        match class {
            "collection" => Ok(Value::object(Collection::default())),
            "dictionary" => Ok(Value::object(Dictionary::default())),
            "regexp" | "vbscript.regexp" => Ok(Value::object(RegExp::default())),
            other => match self.names.classes.get(other) {
                Some(module) => self.instantiate(*module),
                None => self.host.create_object(other),
            },
        }
    }
}

/// The width of the zones `,` moves to in `Print`.
const PRINT_ZONE: usize = 14;
/// The most spaces one `Spc` or `Tab` writes.
const MAX_PRINT_SPACES: usize = 32_767;

/// The text `Print #`/`Write #` writes for a value.
fn print_text(v: &Value, quoted: bool) -> Result<String> {
    Ok(match v {
        Value::Str(s) => {
            if quoted {
                format!("\"{s}\"")
            } else {
                s.to_string()
            }
        }
        Value::Bool(b) if quoted => if *b { "#TRUE#" } else { "#FALSE#" }.to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Null => if quoted { "#NULL#" } else { "Null" }.to_string(),
        Value::Empty | Value::Missing => String::new(),
        other => {
            let t = other.to_text()?;
            if quoted || matches!(other, Value::Date(_)) {
                t
            } else if other.as_number().is_some_and(|n| n >= 0.0) {
                format!(" {t} ")
            } else {
                format!("{t} ")
            }
        }
    })
}

/// Whether an array of these bounds can keep its elements: only the upper bound of the last
/// dimension may change.
fn only_the_end_differs(old: &[(i32, i32)], new: &[(i32, i32)]) -> bool {
    let Some(((last_old, old), (last_new, new))) = old.split_last().zip(new.split_last()) else { return false };
    old == new && last_old.0 == last_new.0
}

/// Moves on the elements two arrays share (same indexes) from `old` into `new`.
fn copy_overlap(old: &VArray, new: &mut VArray) {
    if old.bounds.len() != new.bounds.len() {
        return;
    }
    let mut idx: Vec<i32> = new.bounds.iter().map(|b| b.0).collect();
    loop {
        if let Ok(v) = old.get(&idx) {
            let _ = new.set(&idx, v);
        }
        // Advance the odometer, last dimension fastest.
        let mut d = idx.len();
        loop {
            if d == 0 {
                return;
            }
            d -= 1;
            let Some(&(_, hi)) = new.bounds.get(d) else { return };
            let Some(slot) = idx.get_mut(d) else { return };
            if *slot < hi {
                *slot += 1;
                break;
            }
            *slot = new.bounds.get(d).map_or(0, |b| b.0);
        }
    }
}

/// Whether an assignment target is a property of an object (`a.b = …`, `.b = …`, `a.b(1) = …`).
fn targets_member(target: &Expr) -> bool {
    match target {
        Expr::Member(..) | Expr::WithMember(_) => true,
        Expr::Call(base, _) => matches!(**base, Expr::Member(..) | Expr::WithMember(_)),
        _ => false,
    }
}
