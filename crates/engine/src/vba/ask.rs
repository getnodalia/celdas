// SPDX-License-Identifier: MIT OR Apache-2.0
//! Running a macro that may ask something, and `vba.answer`.
//!
//! Every way a macro starts (the Macros dialog, the Immediate window, an event) goes through
//! [`go`]. When the macro asks and nobody has answered yet, the run ends there: what it changed so
//! far shows, inside an undo group that stays open, and the [`Asking`] waits on the session. An
//! answer takes those changes back and runs the macro again from the start with every answer so far
//! ([`super::tape`]), so nothing is applied twice. Until then the workbook is locked, as while a
//! macro is debugged.
//!
//! Between one macro and the next a project keeps its module-level variables ([`Kept`]).

use std::sync::Arc;

use celdas_model::Workbook;
use celdas_vba::{EventCall, Memory, ModuleKind, Obj, Project, SourceModule, Value, Vm};
use serde_json::{Value as Json, json};

use super::events::{Happened, History};
use super::host::{ExcelHost, Message};
use super::tape::Tape;
use super::{IMMEDIATE_MODULE, dialogs, modules_of, project_of};
use crate::cmd::bool_param;
use crate::{EngineError, GroupToken, Result, Session, UiRequest};

/// The most questions one run asks; each answer runs all of it again.
const MAX_ANSWERS: usize = 10_000;

/// What a run calls.
pub(super) enum Calls {
    /// Procedures by name, with their arguments.
    Named(Vec<(String, Vec<bool>)>),
    /// Whatever event procedures answer to this.
    Happened(Vec<Happened>),
}

/// What the end of a run is for: who started it and how it is told.
pub(super) enum Then {
    Run {
        procedure: String,
    },
    Immediate,
    /// `vba.trigger`: a procedure that waited for its time, a key or a button.
    Trigger {
        procedure: String,
    },
    /// `vba.enableEvents`: the opening procedures.
    Enable {
        handlers: Vec<String>,
    },
    /// `vba.cellClick`.
    Click {
        right: bool,
    },
    /// The procedures a finished command set off, and the workbook as it was before the command.
    After {
        doc: u64,
        before: Arc<Workbook>,
        /// The history as Undo or Redo left it, when that was the command.
        history: Option<Box<History>>,
    },
    /// A procedure that comes before a command and may cancel it.
    Before {
        command: Option<(String, Json)>,
        refusal: (&'static str, &'static str),
        closing: Option<u64>,
    },
    AfterSave,
}

impl Then {
    /// The command an answer belongs to.
    fn command(&self) -> &str {
        match self {
            Then::Run { .. } => "vba.run",
            Then::Immediate => "vba.immediate",
            Then::Trigger { .. } => "vba.trigger",
            Then::Enable { .. } => "vba.enableEvents",
            Then::Click { .. } => "vba.cellClick",
            Then::After { .. } | Then::AfterSave => "events",
            Then::Before { command, .. } => command.as_ref().map_or("events", |(id, _)| id),
        }
    }
}

/// A run, as many times as it takes.
pub(super) struct Work {
    pub label: String,
    pub calls: Calls,
    pub caller: Option<String>,
    /// The button of a command bar that was clicked.
    pub control: Option<u32>,
    /// The code of the Immediate window's own module.
    pub immediate: Option<String>,
    pub max_steps: Option<u64>,
    pub then: Then,
}

impl Work {
    pub(super) fn new(label: impl Into<String>, calls: Calls, then: Then) -> Work {
        Work { label: label.into(), calls, caller: None, control: None, immediate: None, max_steps: None, then }
    }
}

/// What a run did.
#[derive(Default)]
struct Report {
    procedures: Vec<String>,
    /// What each procedure left in its last parameter: `Cancel`, in the events that have one.
    last: Vec<Option<Value>>,
    /// What it said since the last question.
    messages: Vec<Json>,
    files: Vec<String>,
    output: Vec<String>,
    steps: u64,
}

impl Report {
    /// Whether a procedure said `Cancel = True`.
    fn cancelled(&self) -> bool {
        self.last.iter().flatten().any(|v| v.to_bool().unwrap_or(false))
    }
}

/// A macro that waits for an answer.
pub struct Asking {
    pub doc: u64,
    token: GroupToken,
    work: Work,
    tape: Tape,
    /// `Application.EnableEvents` before the run.
    events_off: bool,
    pub question: Json,
}

/// The variables a workbook's project keeps between macros.
pub struct Kept {
    fingerprint: u64,
    memory: Memory,
    /// How many workbooks its macros made and how many streams they opened, so that a variable
    /// that still holds one finds it closed and never another.
    books: usize,
    streams: u32,
}

impl Kept {
    /// Whether a `WithEvents` variable that stayed holds this object.
    pub(super) fn listens_to(&self, source: &Obj) -> bool {
        self.memory.listens_to(source)
    }
}

impl Session {
    /// What a macro asks and nobody has answered: `vba.answer` takes the answer.
    pub fn vba_question(&self) -> Option<&Json> {
        self.vba_asking.as_ref().map(|a| &a.question).or_else(|| self.vba_debug.as_ref().and_then(|d| d.question()))
    }

    /// The command to run again, now that the macro that comes before it let it go on.
    pub fn take_vba_goes_on(&mut self) -> Option<(String, Json)> {
        self.vba_goes_on.take()
    }
}

/// Whether command `id` runs on a workbook whose macro waits for an answer.
pub(crate) fn runs_while_asking(id: &str, query: bool) -> bool {
    query || id == "vba.answer" || crate::macros::debug::LOOKS_AROUND.contains(&id)
}

/// Forgets a question whose undo group something else closed (`automate.stopAction`).
pub(crate) fn drop_if_ended(s: &mut Session) {
    if s.vba_asking.as_ref().is_some_and(|a| !s.group_is_open(&a.token))
        && let Some(a) = s.vba_asking.take()
    {
        s.vba_events_off = a.events_off;
        s.vba_kept.remove(&a.doc);
    }
}

/// The variables the active workbook's project starts from, with the workbooks and streams its
/// macros used up. A copy when `copy`, for a run that may start again.
pub(super) fn recall(s: &mut Session, doc: u64, fingerprint: u64, copy: bool) -> (Memory, usize, u32) {
    if s.vba_kept.get(&doc).is_some_and(|k| k.fingerprint != fingerprint) {
        s.vba_kept.remove(&doc);
    }
    if copy {
        return s.vba_kept.get(&doc).map(|k| (k.memory.snapshot(), k.books, k.streams)).unwrap_or_default();
    }
    s.vba_kept.remove(&doc).map(|k| (k.memory, k.books, k.streams)).unwrap_or_default()
}

/// Keeps the variables a run left.
pub(super) fn keep(s: &mut Session, doc: u64, fingerprint: u64, (memory, books, streams): (Memory, usize, u32)) {
    if s.documents().iter().any(|d| d.uid == doc) {
        s.vba_kept.insert(doc, Kept { fingerprint, memory, books, streams });
    }
}

/// Runs `work` and answers for the command that started it. `{"asking": question}` when the macro
/// waits for an answer: that is asked of a person only in a run of its own (never a step of a
/// script), where somebody said they are there (`ask`, or the session's own setting).
pub(super) fn go(s: &mut Session, work: Work, ask: Option<bool>) -> Result<Json> {
    let doc = s.doc()?.uid;
    let asks = ask.unwrap_or(s.vba_interactive) && s.depth() <= 1 && s.vba_asking.is_none() && !s.in_group(doc);
    let events_off = s.vba_events_off;
    attempt(s, work, Tape::new(asks, false), events_off, false)
}

fn attempt(s: &mut Session, work: Work, mut tape: Tape, events_off: bool, again: bool) -> Result<Json> {
    s.vba_events_off = events_off;
    tape.rewind();
    let doc = s.doc()?.uid;
    let requests = s.ui_requests.len();
    let start = s.doc()?.wb.clone();
    let token = s.group_begin(&work.label)?;
    // Nested, so that the commands the procedures run set off nothing here a second time.
    s.depth = s.depth.saturating_add(1);
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| perform(s, &work, &mut tape)))
        .unwrap_or_else(|_| Err(EngineError::Internal(work.then.command().into(), "panic".into())));
    if let (Ok(_), Some(mut question)) = (&ran, tape.question.take()) {
        s.depth = s.depth.saturating_sub(1);
        // What it asked the front end for will be asked again.
        s.ui_requests.truncate(requests);
        if let (Some(q), Ok(report)) = (question.as_object_mut(), &ran) {
            q.insert("messages".into(), json!(report.messages));
            q.insert("command".into(), json!(work.then.command()));
        }
        s.vba_asking = Some(Asking { doc, token, work, tape, events_off, question: question.clone() });
        return Ok(json!({"asking": question}));
    }
    let ended = match ran {
        Ok(report) => match s.group_end(token) {
            Ok(_) => {
                if let Some(d) = s.active_mut()
                    && d.undo.last().is_some_and(|e| Arc::ptr_eq(&e.wb, &start) && !Arc::ptr_eq(&d.wb, &start))
                {
                    crate::mark_by_macro(&mut d.undo, true);
                }
                Ok(report)
            }
            // The workbook closed with the group: there is nothing left to undo.
            Err(_) if !s.documents().iter().any(|d| d.uid == doc) => Ok(report),
            Err(e) => Err(e),
        },
        Err(e) => {
            // The run's error is the one to tell. An error nobody handled clears the variables.
            let _ = s.group_rollback(token);
            s.vba_kept.remove(&doc);
            Err(e)
        }
    };
    s.depth = s.depth.saturating_sub(1);
    if s.depth == 0 {
        s.trim_history();
        s.group_step = None;
    }
    tell(s, work.then, ended, again)
}

/// One run from the start. A question it stops at is left in the tape.
fn perform(s: &mut Session, work: &Work, tape: &mut Tape) -> Result<Report> {
    let (project, fingerprint) = match (project_of(s)?, &work.immediate) {
        (Some((p, f)), None) => (p, f),
        (Some((p, f)), Some(code)) => (with_immediate(modules_of(&p), code).with_forms(p.forms), f),
        (None, Some(code)) => (with_immediate(Vec::new(), code), 0),
        (None, None) => return Err(EngineError::Other("The workbook has no VBA project.".into())),
    };
    let doc = s.doc()?.uid;
    let start = recall(s, doc, fingerprint, tape.keeps());
    let mut host = ExcelHost::new(s);
    host.caller = work.caller.clone();
    host.action_control = work.control;
    host.tape = std::mem::take(tape);
    let memory = host.start_from(start);
    let calls: Vec<EventCall> = match &work.calls {
        Calls::Named(list) => {
            let call = |(p, args): &(String, Vec<bool>)| EventCall {
                source: None,
                procedure: p.clone(),
                args: args.iter().map(|b| Value::Bool(*b)).collect(),
            };
            list.iter().map(call).collect()
        }
        Calls::Happened(what) => {
            host.queue_events(0, what.clone());
            host.events.drain(..).collect()
        }
    };
    let mut report = Report::default();
    let (result, site, mut memory) = {
        let mut vm = Vm::new(&project, &mut host);
        vm.remember(memory);
        if let Some(n) = work.max_steps {
            vm.set_max_steps(n);
        }
        let mut result = Ok(());
        for c in calls {
            match vm.run_event(c) {
                Ok(ran) => {
                    for (procedure, finals) in ran {
                        report.procedures.push(procedure);
                        report.last.push(finals.into_iter().next_back());
                    }
                }
                Err(e) => {
                    result = Err(e);
                    break;
                }
            }
        }
        report.steps = vm.steps();
        report.output = vm.debug.clone();
        let site = vm.error_site().cloned();
        (result, site, vm.into_memory())
    };
    let asks = host.tape.question.is_some();
    let landed = if asks {
        // Only for the person to see it: the run will write it again, and fail there if it must.
        let _ = host.flush();
        Ok(())
    } else {
        match result {
            Ok(()) => host.finish().map_err(|e| EngineError::Other(e.to_string())),
            Err(e) => {
                let at = site
                    .filter(|x| !x.module.eq_ignore_ascii_case(IMMEDIATE_MODULE))
                    .map(|x| super::debug::site_text(&project, &x))
                    .unwrap_or_default();
                Err(EngineError::Other(format!("{e}{at}")))
            }
        }
    };
    let used = host.used();
    report.messages = host.messages.get(host.tape.shown..).unwrap_or(&[]).iter().map(Message::json).collect();
    report.files = std::mem::take(&mut host.written);
    *tape = std::mem::take(&mut host.tape);
    landed?;
    if !asks {
        if work.immediate.is_some() {
            memory.keep_modules(project.modules.len().saturating_sub(1));
        }
        keep(s, doc, fingerprint, (memory, used.0, used.1));
    }
    Ok(report)
}

fn with_immediate(mut sources: Vec<SourceModule>, code: &str) -> Project {
    sources.retain(|m| !m.name.eq_ignore_ascii_case(IMMEDIATE_MODULE));
    sources.push(SourceModule { name: IMMEDIATE_MODULE.into(), kind: ModuleKind::Standard, source: code.into() });
    Project::from_sources(sources)
}

/// Shows what procedures nobody asked for said with `MsgBox`.
fn show(s: &mut Session, messages: &[Json]) {
    s.ui_requests.extend(messages.iter().cloned().map(UiRequest::Said));
}

/// The answer of a run that ended, for the command that started it. `again` after an answer, when
/// that command is over and has to be run once more to go on.
fn tell(s: &mut Session, then: Then, ran: Result<Report>, again: bool) -> Result<Json> {
    match then {
        Then::Run { procedure } => {
            let r = ran?;
            Ok(json!({"procedure": procedure, "messages": r.messages, "files": r.files, "steps": r.steps, "output": r.output}))
        }
        Then::Trigger { procedure } => {
            let r = ran?;
            Ok(json!({"ran": procedure, "messages": r.messages, "files": r.files, "steps": r.steps, "output": r.output}))
        }
        Then::Immediate => {
            let r = ran?;
            Ok(json!({"output": r.output, "messages": r.messages, "files": r.files, "steps": r.steps}))
        }
        // The macros stay on when one of them fails; the answer says what went wrong.
        Then::Enable { handlers } => Ok(match ran {
            Ok(r) => json!({"handlers": handlers, "ran": r.procedures, "messages": r.messages}),
            Err(e) => json!({"handlers": handlers, "ran": [], "messages": [], "error": e.to_string()}),
        }),
        Then::Click { right } => {
            let r = ran?;
            show(s, &r.messages);
            Ok(json!({"ran": r.procedures, "cancel": r.cancelled(), "messages": r.messages, "button": if right { "right" } else { "double" }}))
        }
        // The command stands whatever its procedures did.
        Then::After { doc, before, history } => Ok(match ran {
            Ok(r) => {
                show(s, &r.messages);
                match (history, s.docs.iter_mut().find(|d| d.uid == doc)) {
                    (Some(h), Some(d)) => (d.undo, d.redo) = *h,
                    (Some(_), None) => {}
                    (None, _) => super::events::join_steps(s, doc, &before),
                }
                json!({"ran": r.procedures, "messages": r.messages})
            }
            Err(e) => {
                s.ui_requests.push(UiRequest::Message(e.to_string()));
                json!({"error": e.to_string()})
            }
        }),
        Then::Before { command, refusal: (what, event), closing } => {
            let r = ran?;
            show(s, &r.messages);
            if r.cancelled() {
                return Err(EngineError::Other(format!("{what}: its {event} macro cancelled it.")));
            }
            s.vba_closing.extend(closing);
            let mut out = json!({"ran": r.procedures, "messages": r.messages});
            if again && let Some((id, params)) = command {
                out["goesOn"] = json!(id);
                s.vba_pass = closing.is_none().then(|| id.clone());
                s.vba_goes_on = Some((id, params));
            }
            Ok(out)
        }
        Then::AfterSave => match ran {
            Ok(r) => {
                show(s, &r.messages);
                Ok(json!({"ran": r.procedures, "messages": r.messages}))
            }
            Err(e) => {
                s.ui_requests.push(UiRequest::Message(e.to_string()));
                Ok(json!({"error": e.to_string()}))
            }
        },
    }
}

fn bad(msg: impl Into<String>) -> EngineError {
    crate::cmd::bad("vba.answer", msg)
}

/// `vba.answer`.
pub(super) fn answer(s: &mut Session, p: &Json) -> Result<Json> {
    if s.depth() > 1 {
        return Err(EngineError::Disabled(
            "vba.answer".into(),
            "A macro's question is answered on its own, not as a step of a script or macro.".into(),
        ));
    }
    drop_if_ended(s);
    let question = s.vba_question().cloned().ok_or_else(|| EngineError::Other("No macro is asking anything.".into()))?;
    let stop = bool_param(p, "stop") == Some(true);
    let answer = p.get("answer").cloned();
    if !stop {
        let a = answer.as_ref().ok_or_else(|| bad("missing `answer`"))?;
        dialogs::check(s, &question, a).map_err(bad)?;
    }
    if s.vba_asking.is_none() {
        return super::debug::answered(s, answer.filter(|_| !stop));
    }
    let Some(asking) = s.vba_asking.take() else { return Err(EngineError::Other("No macro is asking anything.".into())) };
    let Asking { doc, token, work, mut tape, events_off, .. } = asking;
    if let Some(at) = s.document_index(doc) {
        s.set_active(at);
    }
    s.group_rollback(token)?;
    s.vba_events_off = events_off;
    let command = work.then.command().to_string();
    if stop || tape.answers.len() >= MAX_ANSWERS {
        // As `End` does: the run is taken back and the variables are cleared.
        s.vba_kept.remove(&doc);
        return if stop {
            Ok(json!({"command": command, "stopped": true}))
        } else {
            Err(EngineError::Other("The macro asked too many times.".into()))
        };
    }
    tape.answers.extend(answer);
    let mut out = attempt(s, work, tape, events_off, true)?;
    out["command"] = json!(command);
    Ok(out)
}
