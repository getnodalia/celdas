// SPDX-License-Identifier: MIT OR Apache-2.0
//! Run-time errors: the handlers `On Error` names, `Resume`, `GoSub`, and the `Err` object.

use crate::ast::{ExitKind, Name, Resume, Stmt, StmtKind};
use crate::host::CallArg;
use crate::interp::{ErrorSite, Flow, Frame, MAX_CALL_DEPTH, OnErr, Vm, is_signal};
use crate::value::{Result, Value, VbError};

/// What `Err` tells of the last error.
#[derive(Default)]
pub(crate) struct ErrState {
    pub(crate) number: i32,
    pub(crate) description: String,
    pub(crate) source: String,
    pub(crate) help_file: String,
    pub(crate) help_context: i32,
    /// `Erl`: the last numbered line the procedure had passed.
    pub(crate) line: i32,
}

const UNKNOWN: &str = "Application-defined or object-defined error";

/// The text of a run-time error, as `Error(n)` gives it.
pub(crate) fn message(number: i32) -> &'static str {
    match number {
        3 => "Return without GoSub",
        5 => "Invalid procedure call or argument",
        6 => "Overflow",
        7 => "Out of memory",
        9 => "Subscript out of range",
        10 => "This array is fixed or temporarily locked",
        11 => "Division by zero",
        13 => "Type mismatch",
        14 => "Out of string space",
        16 => "Expression too complex",
        17 => "Can't perform requested operation",
        18 => "User interrupt occurred",
        20 => "Resume without error",
        28 => "Out of stack space",
        35 => "Sub or Function not defined",
        48 => "Error in loading DLL",
        49 => "Bad DLL calling convention",
        51 => "Internal error",
        52 => "Bad file name or number",
        53 => "File not found",
        54 => "Bad file mode",
        55 => "File already open",
        57 => "Device I/O error",
        58 => "File already exists",
        59 => "Bad record length",
        61 => "Disk full",
        62 => "Input past end of file",
        63 => "Bad record number",
        67 => "Too many files",
        68 => "Device unavailable",
        70 => "Permission denied",
        71 => "Disk not ready",
        74 => "Can't rename with different drive",
        75 => "Path/File access error",
        76 => "Path not found",
        91 => "Object variable or With block variable not set",
        92 => "For loop not initialized",
        93 => "Invalid pattern string",
        94 => "Invalid use of Null",
        321 => "Invalid file format",
        380 => "Invalid property value",
        424 => "Object required",
        429 => "ActiveX component can't create object",
        430 => "Class does not support Automation or does not support expected interface",
        438 => "Object doesn't support this property or method",
        440 => "Automation error",
        445 => "Object doesn't support this action",
        446 => "Object doesn't support named arguments",
        448 => "Named argument not found",
        449 => "Argument not optional",
        450 => "Wrong number of arguments or invalid property assignment",
        451 => "Property let procedure not defined and property get procedure did not return an object",
        457 => "This key is already associated with an element of this collection",
        458 => "Variable uses an Automation type not supported in Visual Basic",
        460 => "Invalid Clipboard format",
        461 => "Method or data member not found",
        462 => "The remote server machine does not exist or is unavailable",
        481 => "Invalid picture",
        _ => UNKNOWN,
    }
}

impl<'a> Vm<'a> {
    /// What a procedure does about an error in `s`: how it goes on, or `None` to run the statement
    /// again.
    pub(crate) fn on_error(&mut self, f: &mut Frame<'a>, s: &Stmt, e: VbError) -> Result<Option<Flow>> {
        if is_signal(e.number) {
            return Err(e);
        }
        let source = e.source.as_deref().unwrap_or("VBAProject").to_string();
        self.err = ErrState { number: e.number, description: e.description.clone(), source, line: f.line, ..ErrState::default() };
        let label = match &f.on_error {
            // While the handler runs, a new error is not caught by it.
            _ if f.handling => None,
            OnErr::Off => None,
            OnErr::ResumeNext => {
                self.site = None;
                return Ok(Some(Flow::Next));
            }
            OnErr::Goto(label) => Some(label.clone()),
        };
        let Some(label) = label else {
            if self.site.is_none() {
                let module = self.project.modules.get(f.module).map(|m| m.name.clone()).unwrap_or_default();
                let procedure = self.current.last().map(|(_, n)| n.to_string()).unwrap_or_default();
                self.site = Some(ErrorSite { module, procedure, line: s.line });
            }
            return Err(e);
        };
        self.site = None;
        f.handling = true;
        // The handler runs from here, with the loops around the statement still going: `Resume`
        // comes back to them.
        Ok(match self.exec_from(f, &label, true)? {
            Flow::Resume(Resume::Same) => None,
            Flow::Resume(Resume::Next) => Some(Flow::Next),
            Flow::Resume(Resume::Label(l)) => Some(Flow::Goto(l)),
            Flow::Next => Some(Flow::Exit(ExitKind::Sub)),
            other => Some(other),
        })
    }

    pub(crate) fn resume(&mut self, f: &mut Frame<'a>, r: &Resume) -> Result<Flow> {
        if !f.handling {
            return Err(VbError::new(20, message(20)));
        }
        f.handling = false;
        self.err = ErrState::default();
        Ok(Flow::Resume(r.clone()))
    }

    /// Runs the procedure from `label` on. A handler that said its error is over
    /// (`On Error GoTo -1`) hands a jump back to where the error was.
    fn exec_from(&mut self, f: &mut Frame<'a>, label: &Name, handler: bool) -> Result<Flow> {
        let body = f.body;
        let Some(at) = body.iter().position(|t| matches!(&t.kind, StmtKind::Label(l) if l == label)) else {
            return Err(VbError::new(35, format!("Label not defined: '{label}'")));
        };
        if self.depth + self.jumps >= MAX_CALL_DEPTH {
            return Err(VbError::new(28, message(28)));
        }
        self.jumps += 1;
        let r = self.run_block(f, body, at, handler);
        self.jumps -= 1;
        r
    }

    pub(crate) fn go_sub(&mut self, f: &mut Frame<'a>, label: &Name) -> Result<Flow> {
        f.subs += 1;
        let r = self.exec_from(f, label, false);
        f.subs = f.subs.saturating_sub(1);
        Ok(match r? {
            Flow::Return => Flow::Next,
            Flow::Next => Flow::Exit(ExitKind::Sub),
            other => other,
        })
    }

    pub(crate) fn return_from(&mut self, f: &Frame<'a>) -> Result<Flow> {
        if f.subs == 0 { Err(VbError::new(3, message(3))) } else { Ok(Flow::Return) }
    }

    /// `On n GoTo a, b`: the label at place `n`, or none when there are fewer.
    pub(crate) fn on_jump(&mut self, f: &mut Frame<'a>, n: i32, labels: &[Name], gosub: bool) -> Result<Flow> {
        if !(0..=255).contains(&n) {
            return Err(VbError::invalid_call());
        }
        match usize::try_from(n - 1).ok().and_then(|i| labels.get(i)) {
            Some(l) if gosub => self.go_sub(f, l),
            Some(l) => Ok(Flow::Goto(l.clone())),
            None => Ok(Flow::Next),
        }
    }

    pub(crate) fn err_member(&mut self, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let text = |held: &mut String, assign: Option<Value>| match assign {
            Some(v) => v.to_text().map(|t| {
                *held = t;
                Value::Empty
            }),
            None => Ok(Value::string(held.clone())),
        };
        let number = |held: &mut i32, assign: Option<Value>| match assign {
            Some(v) => v.to_i32().map(|n| {
                *held = n;
                Value::Empty
            }),
            None => Ok(Value::Long(*held)),
        };
        match name {
            "" | "number" => number(&mut self.err.number, assign),
            "helpcontext" => number(&mut self.err.help_context, assign),
            "description" => text(&mut self.err.description, assign),
            "source" => text(&mut self.err.source, assign),
            "helpfile" => text(&mut self.err.help_file, assign),
            "lastdllerror" => Ok(Value::Long(0)),
            "clear" => {
                self.err = ErrState::default();
                Ok(Value::Empty)
            }
            "raise" => {
                let mut given = Vec::with_capacity(args.len());
                for a in args {
                    given.push(CallArg { name: a.name.clone(), value: self.rvalue(a.value.clone())? });
                }
                let number = crate::host::arg(&given, 0, "number").map(Value::to_i32).transpose()?.unwrap_or(0);
                let number = if number == 0 || is_signal(number) { 5 } else { number };
                let description = match crate::host::arg(&given, 2, "description") {
                    Some(d) => d.to_text()?,
                    // Raised again (`Err.Raise Err.Number`), it keeps what it said.
                    None if number == self.err.number && !self.err.description.is_empty() => self.err.description.clone(),
                    None => message(number).to_string(),
                };
                let source = crate::host::arg(&given, 1, "source").map(Value::to_text).transpose()?;
                Err(VbError { number, description, source: source.map(String::into_boxed_str) })
            }
            other => Err(VbError::no_member(other)),
        }
    }
}
