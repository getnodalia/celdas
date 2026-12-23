//! What the interpreter needs from the program around it: the application's object model, dialogs
//! and files. A host implements [`Host`]; everything else about VBA lives in this crate.

use crate::forms::{FormAction, FormView};
use crate::value::{Obj, Result, Value, VbError};

/// One argument of a call into the host: positional, or `Name:=value` (the name in lower case).
#[derive(Clone, Debug)]
pub struct CallArg {
    pub name: Option<String>,
    pub value: Value,
}

impl CallArg {
    pub fn positional(value: Value) -> CallArg {
        CallArg { name: None, value }
    }
}

/// The argument `index` of a call, whether given by position or by `name` (lower case).
pub fn arg<'a>(args: &'a [CallArg], index: usize, name: &str) -> Option<&'a Value> {
    if let Some(a) = args.iter().find(|a| a.name.as_deref() == Some(name)) {
        return Some(&a.value).filter(|v| !matches!(v, Value::Missing));
    }
    args.iter().filter(|a| a.name.is_none()).nth(index).map(|a| &a.value).filter(|v| !matches!(v, Value::Missing))
}

/// An event the host asks to answer: the procedures to run and what they are given.
#[derive(Clone, Debug)]
pub struct EventCall {
    /// The object it happened to, when it is for the `WithEvents` variables that hold it.
    pub source: Option<Obj>,
    /// `Module.Procedure`; with a `source`, the name of the event, in lower case.
    pub procedure: String,
    pub args: Vec<Value>,
}

/// The error number a host answers with to hold the run: it unwinds every procedure and no
/// `On Error` catches it. The host ran out of answers to what the macro asks (a `MsgBox` nobody
/// has seen yet) and will run it again once it has one.
pub const HOLD_SIGNAL: i32 = i32::MIN + 3;

fn unsupported(what: &str) -> VbError {
    VbError::new(70, format!("{what} is not available here"))
}

pub trait Host {
    /// A property or method of `obj`. `name` is lower case. With `assign`, a property is being set
    /// (`obj.name(args) = value`); an empty `name` asks for the object's default member.
    fn member(&mut self, obj: &Obj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value>;

    /// A name that is not a variable or procedure of the macro: `Application`, `ActiveSheet`,
    /// `Range(...)`, `xlCenter`… `Ok(None)` means the host does not know it either.
    fn global(&mut self, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Option<Value>>;

    /// Whether `name = value`, where the macro has no such variable, writes in the host
    /// (`ActiveCell = 5`) instead of making the variable.
    fn takes_value(&self, name: &str) -> bool {
        let _ = name;
        false
    }

    /// `Me` inside the module `module` (its real name): the object a document module stands for,
    /// ThisWorkbook or a sheet. `None` for a module that is not behind an object.
    fn module_object(&mut self, module: &str) -> Option<Value> {
        let _ = module;
        None
    }

    /// The next event procedure to run because of what the last statement did (`Worksheet_Change`
    /// after a write). Asked after every statement until there is none; the procedure runs before
    /// the statement after it, as in the application.
    fn next_event(&mut self) -> Option<EventCall> {
        None
    }

    /// The items of an object for `For Each`.
    fn enumerate(&mut self, obj: &Obj) -> Result<Vec<Value>> {
        let _ = obj;
        Err(VbError::new(438, "This object cannot be enumerated"))
    }

    /// `CreateObject("Prog.Id")`.
    fn create_object(&mut self, prog_id: &str) -> Result<Value> {
        Err(VbError::new(429, format!("ActiveX component can't create object: '{prog_id}'")))
    }

    /// `MsgBox`: the button pressed (`vbOK` is 1).
    fn msg_box(&mut self, prompt: &str, buttons: i32, title: &str) -> Result<i32> {
        let _ = (prompt, buttons, title);
        Ok(1)
    }

    /// `InputBox`: the text typed, or `None` when it was cancelled.
    fn input_box(&mut self, prompt: &str, title: &str, default: &str) -> Result<Option<String>> {
        let _ = (prompt, title);
        Ok(Some(default.to_string()))
    }

    /// Whether somebody can answer to a form.
    fn shows_forms(&self) -> bool {
        false
    }

    /// Shows a UserForm: what the person did in it, in order. Asked again until the form closes.
    fn show_form(&mut self, form: &FormView) -> Result<Vec<FormAction>> {
        Err(VbError::new(1004, format!("The form {} needs somebody to answer it, and this macro runs unattended", form.name)))
    }

    /// The bytes of a file; error 53 when there is none.
    fn read_file(&mut self, path: &str) -> Result<Vec<u8>> {
        let _ = path;
        Err(unsupported("File access"))
    }

    /// Writes a file whole. Not `done`: the macro only opened it, and will write it again when it
    /// closes it.
    fn write_file(&mut self, path: &str, bytes: &[u8], done: bool) -> Result<()> {
        let _ = (path, bytes, done);
        Err(unsupported("File access"))
    }

    /// Everything else that is done with the disk.
    fn disk(&mut self, what: Disk<'_>) -> Result<Value> {
        let _ = what;
        Err(unsupported("File access"))
    }

    /// `Dir(pattern, attributes)`; an empty pattern continues the previous search.
    fn dir(&mut self, pattern: &str, attributes: i32) -> Result<String> {
        let _ = (pattern, attributes);
        Err(unsupported("File access"))
    }

    /// `Environ(name)`.
    fn environ(&mut self, name: &str) -> String {
        let _ = name;
        String::new()
    }

    /// Called now and then while a macro runs; an error stops it (a Cancel button, a time limit).
    fn tick(&mut self) -> Result<()> {
        Ok(())
    }

    /// A debugged run is about to pause: what it runs from here on (the watches) is not part of it.
    fn pausing(&mut self) {}

    /// The current local time as a serial number (the 1900 date system).
    fn now(&mut self) -> f64 {
        celdas_core::date::unix_now_ms().map_or(0.0, celdas_core::date::local_serial_from_unix_ms)
    }
}

/// What a macro does with the disk besides reading and writing files.
#[derive(Clone, Copy, Debug)]
pub enum Disk<'p> {
    /// `Kill`, which takes `*` and `?`.
    Delete(&'p str),
    /// `FileCopy from, to`
    Copy(&'p str, &'p str),
    /// `Name from As to`
    Rename(&'p str, &'p str),
    /// `FileLen`
    Length(&'p str),
    /// `FileDateTime`
    Changed(&'p str),
    /// `GetAttr`
    Attributes(&'p str),
    /// `SetAttr`
    SetAttributes(&'p str, i32),
    MakeFolder(&'p str),
    /// `RmDir`: only an empty one.
    RemoveFolder(&'p str),
    /// `CurDir`
    Folder,
    /// `ChDir`
    GoTo(&'p str),
}

/// A host that knows nothing: for running pure VBA code (and the tests of it).
pub struct NoHost;

impl Host for NoHost {
    fn member(&mut self, obj: &Obj, name: &str, _args: &[CallArg], _assign: Option<Value>) -> Result<Value> {
        let _ = obj;
        Err(VbError::no_member(name))
    }
    fn global(&mut self, _name: &str, _args: &[CallArg], _assign: Option<Value>) -> Result<Option<Value>> {
        Ok(None)
    }
}
