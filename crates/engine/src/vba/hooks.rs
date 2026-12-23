// SPDX-License-Identifier: MIT OR Apache-2.0
//! What macros leave in the application to be run later: procedures at a time
//! (`Application.OnTime`), on a key (`Application.OnKey`) and from the buttons they put in menus
//! ([`super::bars`]).
//!
//! They belong to the session and to the workbook whose macro set them: closing it drops them.
//! `vba.trigger` runs one. A front end calls it when [`Session::vba_next_due`] says it is time,
//! when a key [`Session::vba_answers_key`] knows is pressed, and when a button is clicked.

use celdas_core::date::{DateSystem, datetime_from_serial};
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::ask::{self, Calls, Then, Work};
use super::bars::Bars;
use super::host::{ExcelHost, text_arg};
use crate::cmd::{bad, bool_param, str_param};
use crate::{EngineError, Result, Session};

/// Most procedures that wait for their time, and most keys, in a session.
const MAX_HOOKS: usize = 1_000;
/// Two times this close are the same one (half a millisecond, in days).
const SAME_TIME: f64 = 0.5 / 86_400_000.0;
/// The last day a date can hold (31 December 9999).
const MAX_DATE: f64 = 2_958_466.0;

/// A procedure that waits for its time.
#[derive(Clone, Debug)]
struct Timer {
    doc: u64,
    procedure: String,
    /// The time the macro gave, which it repeats to take it back.
    asked: f64,
    /// When it runs, and when it is too late to.
    due: f64,
    latest: Option<f64>,
}

/// What a key does instead of its own work: runs a procedure, or nothing (`None`).
#[derive(Clone, Debug)]
struct KeyHook {
    doc: u64,
    key: Combo,
    procedure: Option<String>,
}

/// A key with its modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Combo {
    ctrl: bool,
    shift: bool,
    alt: bool,
    /// The character, or the name of the key, in lower case.
    key: String,
}

impl Combo {
    /// Reads `^+k`, `%{F4}`, `{DEL}`, `~`: Excel's way to write a key.
    fn parse(text: &str) -> Option<Combo> {
        let mut out = Combo { ctrl: false, shift: false, alt: false, key: String::new() };
        let mut rest = text;
        loop {
            let c = rest.chars().next()?;
            match c {
                '^' => out.ctrl = true,
                '+' => out.shift = true,
                '%' => out.alt = true,
                _ => break,
            }
            rest = rest.get(c.len_utf8()..)?;
        }
        if let Some(name) = rest.strip_prefix('{').and_then(|r| r.strip_suffix('}')) {
            let name = name.to_lowercase();
            out.key = match name.as_str() {
                "bs" => "backspace",
                "del" => "delete",
                "ins" => "insert",
                "esc" => "escape",
                "return" => "enter",
                n if n.chars().count() == 1 || KEYS.contains(&n) || function_key(n) => n,
                _ => return None,
            }
            .to_string();
        } else if rest == "~" {
            out.key = "enter".into();
        } else if rest.chars().count() == 1 && !rest.contains(['{', '}', '(', ')', '[', ']']) {
            out.key = rest.to_lowercase();
        } else {
            return None;
        }
        Some(out)
    }

    fn text(&self) -> String {
        let mut out = String::new();
        for (on, sign) in [(self.ctrl, '^'), (self.shift, '+'), (self.alt, '%')] {
            if on {
                out.push(sign);
            }
        }
        if self.key.chars().count() > 1 || self.key.contains(['^', '+', '%', '~', '{', '}', '(', ')', '[', ']']) {
            out.push_str(&format!("{{{}}}", self.key.to_uppercase()));
        } else {
            out.push_str(&self.key);
        }
        out
    }
}

/// The keys Excel names.
const KEYS: &[&str] = &[
    "backspace",
    "break",
    "capslock",
    "clear",
    "delete",
    "down",
    "end",
    "enter",
    "escape",
    "help",
    "home",
    "insert",
    "left",
    "numlock",
    "pgdn",
    "pgup",
    "right",
    "scrolllock",
    "tab",
    "up",
];

fn function_key(name: &str) -> bool {
    name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (1..=15).contains(&n))
}

/// Everything the macros of the open workbooks left.
#[derive(Clone, Debug, Default)]
pub struct Hooks {
    timers: Vec<Timer>,
    keys: Vec<KeyHook>,
    pub(super) bars: Bars,
}

impl Hooks {
    /// Drops what the macros of a workbook that closed left.
    pub(crate) fn forget(&mut self, doc: u64) {
        self.timers.retain(|t| t.doc != doc);
        self.keys.retain(|k| k.doc != doc);
        self.bars.forget(doc);
    }

    /// The next procedure to run by its time.
    fn next(&self) -> Option<usize> {
        self.timers.iter().enumerate().min_by(|a, b| a.1.due.total_cmp(&b.1.due)).map(|(i, _)| i)
    }

    /// The last macro that took a key keeps it.
    fn key(&self, combo: &Combo) -> Option<&KeyHook> {
        self.keys.iter().rev().find(|k| k.key == *combo)
    }
}

fn failed(what: &str) -> VbError {
    VbError::app(format!("Method '{what}' of object '_Application' failed"))
}

/// A procedure's name as a macro writes it (`'Book 1.xlsm'!Module1.Later`).
fn procedure_arg(text: &str) -> String {
    super::procedure_name(text).to_string()
}

impl ExcelHost<'_> {
    fn time(&self, v: &Value) -> std::result::Result<f64, VbError> {
        let t = match v {
            Value::Str(s) => celdas_vba::parse_date_literal(s).ok_or_else(VbError::type_mismatch)?,
            v => v.to_f64()?,
        };
        if t.is_finite() && (0.0..MAX_DATE).contains(&t) { Ok(t) } else { Err(failed("OnTime")) }
    }

    /// `Application.OnTime EarliestTime, Procedure, [LatestTime], [Schedule]`.
    pub(super) fn on_time(&mut self, args: &[CallArg]) -> std::result::Result<Value, VbError> {
        let asked = self.time(arg(args, 0, "earliesttime").ok_or_else(VbError::invalid_call)?)?;
        let procedure = procedure_arg(&text_arg(args, 1, "procedure")?.ok_or_else(VbError::invalid_call)?);
        let schedule = arg(args, 3, "schedule").map_or(Ok(true), Value::to_bool)?;
        let doc = self.s.doc().map_err(super::host::engine_err)?.uid;
        if !schedule {
            let same = |t: &Timer| t.doc == doc && (t.asked - asked).abs() < SAME_TIME && t.procedure.eq_ignore_ascii_case(&procedure);
            let at = self.hooks.timers.iter().position(same).ok_or_else(|| failed("OnTime"))?;
            self.hooks.timers.remove(at);
            return Ok(Value::Empty);
        }
        if procedure.is_empty() || self.hooks.timers.len() >= MAX_HOOKS {
            return Err(failed("OnTime"));
        }
        // A time without a day is the next time the clock shows it.
        let now = self.tape.now();
        let on_day = |t: f64| if t >= 1.0 { t } else { now.floor() + t + if now.fract() > t + SAME_TIME { 1.0 } else { 0.0 } };
        let latest = arg(args, 2, "latesttime").map(|v| self.time(v)).transpose()?.map(on_day);
        self.hooks.timers.push(Timer { doc, procedure, asked, due: on_day(asked), latest });
        Ok(Value::Empty)
    }

    /// `Application.OnKey Key, [Procedure]`: a procedure, `""` for a key that does nothing, or no
    /// procedure to give the key back its own work.
    pub(super) fn on_key(&mut self, args: &[CallArg]) -> std::result::Result<Value, VbError> {
        let key = text_arg(args, 0, "key")?.and_then(|k| Combo::parse(&k)).ok_or_else(|| failed("OnKey"))?;
        let procedure = text_arg(args, 1, "procedure")?.map(|p| procedure_arg(&p));
        let doc = self.s.doc().map_err(super::host::engine_err)?.uid;
        self.hooks.keys.retain(|k| k.key != key);
        if let Some(p) = procedure {
            if self.hooks.keys.len() >= MAX_HOOKS {
                return Err(failed("OnKey"));
            }
            self.hooks.keys.push(KeyHook { doc, key, procedure: Some(p).filter(|p| !p.is_empty()) });
        }
        Ok(Value::Empty)
    }
}

fn now() -> f64 {
    celdas_core::date::unix_now_ms().map_or(0.0, celdas_core::date::local_serial_from_unix_ms)
}

impl Session {
    /// Seconds until the next procedure a macro scheduled (0 when it is due); `None` without any.
    pub fn vba_next_due(&self) -> Option<f64> {
        let t = self.vba_hooks.timers.get(self.vba_hooks.next()?)?;
        Some(((t.due - now()) * 86_400.0).max(0.0))
    }

    /// Whether a macro took a key (written as Excel does: `^+k`, `{F5}`), also to disable it.
    pub fn vba_answers_key(&self, key: &str) -> bool {
        !self.vba_hooks.keys.is_empty() && Combo::parse(key).is_some_and(|k| self.vba_hooks.key(&k).is_some())
    }

    /// Whether any macro took a key.
    pub fn vba_takes_keys(&self) -> bool {
        !self.vba_hooks.keys.is_empty()
    }
}

/// What `vba.list` says about them, for every open workbook.
pub(super) fn describe(s: &Session) -> Json {
    let book = |doc: u64| s.documents().iter().find(|d| d.uid == doc).map(|d| d.display_title()).unwrap_or_default();
    let when = |t: f64| {
        let d = datetime_from_serial(DateSystem::D1900, t);
        d.map(|d| format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", d.year, d.month, d.day, d.hour, d.minute, d.second)).unwrap_or_default()
    };
    let h = &s.vba_hooks;
    let timers: Vec<Json> =
        h.timers.iter().map(|t| json!({"procedure": t.procedure, "at": when(t.due), "until": t.latest.map(when), "workbook": book(t.doc)})).collect();
    let keys: Vec<Json> = h.keys.iter().map(|k| json!({"key": k.key.text(), "procedure": k.procedure, "workbook": book(k.doc)})).collect();
    json!({"scheduled": timers, "keys": keys, "menus": h.bars.describe(&book)})
}

/// What `vba.trigger` was asked to run.
struct Wanted {
    doc: u64,
    procedure: String,
    /// The button that was clicked, for `CommandBars.ActionControl`.
    control: Option<u32>,
    /// Nobody asked for it now, so it can't ask for an approval either.
    alone: bool,
}

/// `vba.trigger`.
pub(super) fn trigger(s: &mut Session, p: &Json) -> Result<Json> {
    if s.depth() > 1 {
        return Err(EngineError::Disabled("vba.trigger".into(), "It runs on its own, not as a step of a script or macro.".into()));
    }
    if s.vba_asking.is_some() || s.vba_debug.is_some() {
        return Err(EngineError::Disabled("vba.trigger".into(), "Another macro is running.".into()));
    }
    let nothing = || Ok(json!({"ran": Json::Null}));
    let wanted = if let Some(key) = str_param(p, "key") {
        let combo =
            Combo::parse(key).ok_or_else(|| bad("vba.trigger", format!("`{key}` is not a key: write it as OnKey does, like ^+k or {{F5}}")))?;
        let Some(k) = s.vba_hooks.key(&combo) else { return nothing() };
        let Some(procedure) = k.procedure.clone() else { return nothing() };
        Wanted { doc: k.doc, procedure, control: None, alone: false }
    } else if let Some(id) = p.get("control") {
        let id = id.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad("vba.trigger", "`control` is a number from vba.list"))?;
        let (doc, procedure) = s.vba_hooks.bars.action(id).ok_or_else(|| bad("vba.trigger", format!("no button {id}")))?;
        if procedure.is_empty() {
            return nothing();
        }
        Wanted { doc, procedure, control: Some(id), alone: false }
    } else {
        let Some(i) = s.vba_hooks.next() else { return nothing() };
        let at = now();
        let Some(t) = s.vba_hooks.timers.get(i).filter(|t| t.due <= at || bool_param(p, "early") == Some(true)).cloned() else { return nothing() };
        // It runs once, whatever becomes of it.
        s.vba_hooks.timers.remove(i);
        if t.latest.is_some_and(|l| l < at) {
            return Ok(json!({"ran": Json::Null, "missed": t.procedure}));
        }
        Wanted { doc: t.doc, procedure: t.procedure, control: None, alone: true }
    };
    run_in_its_workbook(s, wanted, p)
}

/// Runs a procedure in the workbook its macro belongs to; what was in front comes back, unless the
/// macro waits for an answer.
fn run_in_its_workbook(s: &mut Session, w: Wanted, p: &Json) -> Result<Json> {
    let at = s.document_index(w.doc).ok_or_else(|| EngineError::Other("That workbook is closed.".into()))?;
    let front = s.active_window();
    s.set_active(at);
    let ran = run_here(s, w, p);
    if ran.as_ref().map_or(true, |v| v.get("asking").is_none()) {
        super::events::restore_front(s, front);
    }
    ran
}

fn run_here(s: &mut Session, w: Wanted, p: &Json) -> Result<Json> {
    let mut asked = json!({"procedure": w.procedure});
    if !w.alone && bool_param(p, "approve") == Some(true) {
        asked["approve"] = json!(true);
    }
    let name = match super::target(s, &asked, "vba.trigger") {
        Ok((_, name)) => name,
        Err(EngineError::Approve(_)) if w.alone => {
            return Err(EngineError::Other(format!(
                "The macro '{}' was scheduled, but the macros of its workbook changed since: run one of them to allow them again.",
                w.procedure
            )));
        }
        Err(e) => return Err(e),
    };
    let mut work = Work::new(format!("Run VBA: {name}"), Calls::Named(vec![(name.clone(), Vec::new())]), Then::Trigger { procedure: name });
    work.control = w.control;
    ask::go(s, work, bool_param(p, "ask"))
}
