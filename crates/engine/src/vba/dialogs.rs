// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a macro asks the person: `MsgBox`, `InputBox`, `Application.InputBox`,
//! `GetOpenFilename`, `GetSaveAsFilename` and `Application.FileDialog`.
//!
//! Each one is a question in JSON and an answer in JSON ([`check`] says which answers fit). Where
//! nobody can answer (the command line, a macro run by a script) it takes the default one.

use std::rc::Rc;

use celdas_core::RangeRef;
use celdas_vba::{CallArg, HOLD_SIGNAL, VArray, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::app::object_of;
use super::host::{ExcelHost, Message, text_arg};
use super::objects::{RangeObj, Span, X, XObj};
use crate::Session;

type Result<T> = std::result::Result<T, VbError>;

/// Most filters a file dialog takes.
const MAX_FILTERS: usize = 500;
/// The longest answer a person types.
const MAX_ANSWER: usize = 32_767;

/// The buttons of a `MsgBox`: the name in an answer and the number VBA gives it.
const BUTTONS: [(&str, i32); 7] = [("ok", 1), ("cancel", 2), ("abort", 3), ("retry", 4), ("ignore", 5), ("yes", 6), ("no", 7)];

fn button(code: i32) -> &'static str {
    BUTTONS.iter().find(|(_, n)| *n == code).map_or("ok", |(b, _)| b)
}

/// What `Application.FileDialog(type)` was set up with and what was picked in it.
#[derive(Clone, Default)]
pub struct Dialog {
    title: String,
    button: String,
    initial: String,
    multiple: bool,
    filter: i32,
    filters: Vec<(String, String)>,
    picked: Vec<String>,
}

/// What a typed answer stands for.
pub(super) enum Typed {
    Value(Value),
    Range(String, Vec<RangeRef>),
}

/// The answer of `Application.InputBox` for its `Type` (a sum of 0 formula, 1 number, 2 text,
/// 4 logical, 8 cells, 16 error, 64 array); `None` when it is none of them.
pub(super) fn typed(s: &Session, types: i32, text: &str) -> Option<Typed> {
    let wb = &s.doc().ok()?.wb;
    let at = wb.active_sheet();
    let t = text.trim();
    let formula = t.strip_prefix('=').map(str::trim);
    let cells = || {
        let (on, areas) = crate::cmd::edit::reference_areas(wb, at, formula.unwrap_or(t))?;
        (!areas.is_empty()).then_some(())?;
        Some((wb.sheet(on)?.name.clone(), areas))
    };
    if types == 0 {
        // The formula as text: what was typed becomes one.
        let entry = celdas_core::parse::parse_input(t, wb.date_system).value;
        return Some(Typed::Value(Value::string(match entry {
            _ if formula.is_some() => t.to_string(),
            celdas_core::Value::Text(x) => format!("=\"{}\"", x.replace('"', "\"\"")),
            _ => format!("={t}"),
        })));
    }
    if types & 8 != 0
        && let Some((sheet, areas)) = cells()
    {
        return Some(Typed::Range(sheet, areas));
    }
    if types & (1 | 4 | 16) != 0 {
        let v = match formula {
            Some(f) => celdas_calc::evaluate(wb, at, celdas_core::CellRef::default(), f),
            None => celdas_core::parse::parse_input(t, wb.date_system).value,
        };
        match v {
            celdas_core::Value::Number(n) if types & 1 != 0 => return Some(Typed::Value(Value::Double(n))),
            celdas_core::Value::Bool(b) if types & 4 != 0 => return Some(Typed::Value(Value::Bool(b))),
            v @ celdas_core::Value::Error(_) if types & 16 != 0 => return Some(Typed::Value(super::host::to_vba(&v, false))),
            _ => {}
        }
    }
    if types & 64 != 0
        && let Some((sheet, areas)) = cells()
    {
        return Some(Typed::Range(sheet, areas));
    }
    (types & 2 != 0).then(|| Typed::Value(Value::str(text)))
}

/// Whether `answer` is one `question` takes; what is wrong with it otherwise.
pub(super) fn check(s: &Session, question: &Json, answer: &Json) -> std::result::Result<(), String> {
    let text = answer.as_str();
    if text.is_some_and(|t| t.chars().count() > MAX_ANSWER) {
        return Err("the answer is too long".into());
    }
    let fits = |ok: bool, what: &str| if ok { Ok(()) } else { Err(what.to_string()) };
    match question["kind"].as_str().unwrap_or("") {
        "message" => {
            let buttons: Vec<&str> = question["buttons"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
            fits(text.is_some_and(|t| buttons.contains(&t)), &format!("answer with one of: {}", buttons.join(", ")))
        }
        "input" => fits(answer.is_null() || text.is_some(), "answer with text, or null to cancel"),
        "value" => {
            let types = question["type"].as_i64().and_then(|n| i32::try_from(n).ok()).unwrap_or(2);
            let ok = answer.is_null() || text.is_some_and(|t| typed(s, types, t).is_some());
            let what = match types {
                1 => "The number is not valid.",
                8 => "The reference is not valid.",
                _ => "The entry is not valid.",
            };
            fits(ok, what)
        }
        "openFile" => {
            let several = |list: &Vec<Json>| !list.is_empty() && list.iter().all(|x| x.as_str().is_some_and(|t| !t.is_empty()));
            let many = question["multiple"] == true && answer.as_array().is_some_and(several);
            fits(
                answer.is_null() || many || text.is_some_and(|t| !t.is_empty()),
                "answer with a path (or a list, if several can be picked), or null to cancel",
            )
        }
        _ => fits(answer.is_null() || text.is_some_and(|t| !t.is_empty()), "answer with a path, or null to cancel"),
    }
}

/// `"Text (*.txt),*.txt,All (*.*),*.*"` as names and patterns.
fn filter_list(text: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    parts.chunks(2).filter_map(|p| Some((p.first()?.to_string(), p.get(1)?.to_string()))).take(MAX_FILTERS).collect()
}

fn filters_json(list: &[(String, String)]) -> Json {
    let patterns = |p: &str| -> Vec<String> { p.split([';', ',']).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect() };
    Json::Array(list.iter().map(|(name, p)| json!({"name": name, "patterns": patterns(p)})).collect())
}

fn paths(answer: &Json) -> Vec<String> {
    match answer {
        Json::String(p) => vec![p.clone()],
        Json::Array(list) => list.iter().filter_map(|p| p.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

fn text_or_empty(args: &[CallArg], i: usize, name: &str) -> Result<String> {
    Ok(text_arg(args, i, name)?.unwrap_or_default())
}

impl ExcelHost<'_> {
    /// Puts a question to the person. Where nobody can answer, `default` does; when nobody has
    /// answered yet, the run ends here to start again with the answer.
    pub(super) fn ask(&mut self, question: Json, default: impl FnOnce() -> Json) -> Result<Json> {
        if !self.tape.can_ask() {
            return Ok(default());
        }
        if let Some(a) = self.tape.answer() {
            // The person has seen what the macro said up to here.
            self.tape.shown = self.tape.shown.max(self.messages.len());
            return Ok(a);
        }
        self.tape.question = Some(question);
        Err(VbError::new(HOLD_SIGNAL, "Waiting for an answer"))
    }

    pub(super) fn message_box(&mut self, text: &str, buttons: i32, title: &str) -> Result<i32> {
        let icon = match buttons & 0x70 {
            16 => Some("stop"),
            32 => Some("question"),
            48 => Some("exclamation"),
            64 => Some("information"),
            _ => None,
        };
        let answers: &[i32] = match buttons & 0xF {
            1 => &[1, 2],
            2 => &[3, 4, 5],
            3 => &[6, 7, 2],
            4 => &[6, 7],
            5 => &[4, 2],
            _ => &[1],
        };
        let default = usize::try_from((buttons >> 8) & 3).unwrap_or(0);
        let default = answers.get(default).or(answers.first()).copied().unwrap_or(1);
        // A message with only OK is told and the macro goes on: there is nothing to choose.
        if answers.len() == 1 || !self.tape.can_ask() {
            self.messages.push(Message { title: title.to_string(), text: text.to_string(), icon });
            return Ok(default);
        }
        let names: Vec<&str> = answers.iter().map(|n| button(*n)).collect();
        let question = json!({"kind": "message", "text": text, "title": title, "icon": icon, "buttons": names, "default": button(default)});
        let answer = self.ask(question, || Json::Null)?;
        Ok(BUTTONS.iter().find(|(b, _)| answer == *b).map_or(default, |(_, n)| *n))
    }

    /// `Application.InputBox(Prompt, Title, Default, Left, Top, HelpFile, HelpContextID, Type)`.
    pub(super) fn input_value(&mut self, args: &[CallArg]) -> Result<Value> {
        let text = text_arg(args, 0, "prompt")?.ok_or_else(VbError::invalid_call)?;
        let title = text_or_empty(args, 1, "title")?;
        let types = arg(args, 7, "type").map(Value::to_i32).transpose()?.unwrap_or(2);
        if types & !(1 | 2 | 4 | 8 | 16 | 64) != 0 {
            return Err(VbError::invalid_call());
        }
        // A range as the default is written as its address.
        let default = match arg(args, 2, "default") {
            Some(v) => match object_of(v) {
                Some(XObj::Range(r)) => Some(format!("{}!{}", celdas_core::quote_sheet(&r.sheet), r.r.a1())),
                _ => Some(v.to_text()?),
            },
            None => None,
        };
        let question = json!({"kind": "value", "text": text, "title": title, "default": default, "type": types});
        let answer = self.ask(question, || default.clone().map_or(Json::Null, Json::String))?;
        let Some(text) = answer.as_str() else { return Ok(Value::Bool(false)) };
        let book = self.active_book;
        self.flush()?;
        match typed(self.session(book)?, types, text) {
            Some(Typed::Value(v)) => Ok(v),
            Some(Typed::Range(sheet, areas)) => {
                let one = RangeObj { book, sheet: Rc::from(sheet.as_str()), r: RangeRef::default(), span: Span::Cells, more: None };
                let r = one.with_areas(areas).ok_or_else(VbError::type_mismatch)?;
                if types & 8 != 0 { Ok(X::value(XObj::Range(r))) } else { self.range_member(&r, "value", &[], None) }
            }
            None => Ok(Value::Bool(false)),
        }
    }

    /// `Application.GetOpenFilename(FileFilter, FilterIndex, Title, ButtonText, MultiSelect)`.
    pub(super) fn open_file_name(&mut self, args: &[CallArg]) -> Result<Value> {
        let multiple = arg(args, 4, "multiselect").map(Value::to_bool).transpose()?.unwrap_or(false);
        let question = json!({
            "kind": "openFile",
            "title": text_or_empty(args, 2, "title")?,
            "button": text_or_empty(args, 3, "buttontext")?,
            "filters": filters_json(&filter_list(&text_or_empty(args, 0, "filefilter")?)),
            "filter": arg(args, 1, "filterindex").map(Value::to_i32).transpose()?.unwrap_or(1),
            "folder": self.book_dir(0),
            "multiple": multiple,
        });
        let picked = paths(&self.ask(question, || Json::Null)?);
        let Some(first) = picked.first() else { return Ok(Value::Bool(false)) };
        if !multiple {
            return Ok(Value::str(first));
        }
        let last = i32::try_from(picked.len()).map_err(|_| VbError::new(7, "Out of memory"))?;
        let data = picked.iter().map(|p| Value::str(p)).collect();
        Ok(Value::Array(Rc::new(std::cell::RefCell::new(VArray { bounds: vec![(1, last)], data }))))
    }

    /// `Application.GetSaveAsFilename(InitialFilename, FileFilter, FilterIndex, Title, ButtonText)`.
    pub(super) fn save_file_name(&mut self, args: &[CallArg]) -> Result<Value> {
        let question = json!({
            "kind": "saveFile",
            "name": text_or_empty(args, 0, "initialfilename")?,
            "filters": filters_json(&filter_list(&text_or_empty(args, 1, "filefilter")?)),
            "filter": arg(args, 2, "filterindex").map(Value::to_i32).transpose()?.unwrap_or(1),
            "title": text_or_empty(args, 3, "title")?,
            "button": text_or_empty(args, 4, "buttontext")?,
            "folder": self.book_dir(0),
        });
        let picked = paths(&self.ask(question, || Json::Null)?);
        Ok(picked.first().map_or(Value::Bool(false), |p| Value::str(p)))
    }

    /// `Application.FileDialog(type)`: 1 open, 2 save as, 3 pick files, 4 pick a folder.
    pub(super) fn file_dialog(&mut self, args: &[CallArg]) -> Result<Value> {
        let kind = arg(args, 0, "filedialogtype").ok_or_else(VbError::invalid_call)?.to_i32()?;
        if !(1..=4).contains(&kind) {
            return Err(VbError::invalid_call());
        }
        self.dialogs.entry(kind).or_insert_with(|| Dialog {
            // Several can be picked unless the macro says otherwise, as in Excel.
            multiple: matches!(kind, 1 | 3),
            filter: 1,
            filters: vec![("All Files".into(), "*.*".into())],
            ..Dialog::default()
        });
        Ok(X::value(XObj::FileDialog(kind)))
    }

    fn dialog(&mut self, kind: i32) -> Result<&mut Dialog> {
        self.dialogs.get_mut(&kind).ok_or_else(|| VbError::new(91, "Object variable or With block variable not set"))
    }

    pub(super) fn file_dialog_member(&mut self, kind: i32, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let d = self.dialog(kind)?;
        if let Some(v) = assign {
            match name {
                "title" => d.title = v.to_text()?,
                "buttonname" => d.button = v.to_text()?,
                "initialfilename" => d.initial = v.to_text()?,
                "allowmultiselect" => d.multiple = v.to_bool()? && matches!(kind, 1 | 3),
                "filterindex" => d.filter = v.to_i32()?,
                // How the files are listed is the system's own dialog's business.
                "initialview" => {}
                _ => return Err(VbError::no_member(name)),
            }
            return Ok(Value::Empty);
        }
        match name {
            "title" => Ok(Value::str(&d.title)),
            "buttonname" => Ok(Value::str(&d.button)),
            "initialfilename" => Ok(Value::str(&d.initial)),
            "allowmultiselect" => Ok(Value::Bool(d.multiple)),
            "filterindex" => Ok(Value::Long(d.filter)),
            "dialogtype" => Ok(Value::Long(kind)),
            "filters" if args.is_empty() => Ok(X::value(XObj::FileFilters(kind))),
            "selecteditems" if args.is_empty() => Ok(X::value(XObj::SelectedItems(kind))),
            "selecteditems" => self.selected_items_member(kind, "item", args),
            "show" => {
                let what = match kind {
                    2 => "saveFile",
                    4 => "folder",
                    _ => "openFile",
                };
                let d = d.clone();
                // What it starts with is a folder, a file name or both.
                let (folder, file) = match d.initial.rfind(['/', '\\']) {
                    Some(i) => (d.initial.get(..=i).unwrap_or(""), d.initial.get(i + 1..).unwrap_or("")),
                    None => ("", d.initial.as_str()),
                };
                let folder = if folder.is_empty() { self.book_dir(0) } else { super::files::norm(folder) };
                let question = json!({
                    "kind": what, "title": d.title, "button": d.button, "name": file, "folder": folder,
                    "filters": filters_json(&d.filters), "filter": d.filter, "multiple": d.multiple,
                });
                let picked = paths(&self.ask(question, || Json::Null)?);
                let shown = !picked.is_empty();
                if shown {
                    self.dialog(kind)?.picked = picked;
                }
                Ok(Value::Long(if shown { -1 } else { 0 }))
            }
            "execute" => Err(VbError::new(70, "Permission denied: a macro can't open workbooks here")),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn file_filters_member(&mut self, kind: i32, name: &str, args: &[CallArg]) -> Result<Value> {
        let d = self.dialog(kind)?;
        match name {
            "count" => Ok(Value::Long(i32::try_from(d.filters.len()).unwrap_or(i32::MAX))),
            "clear" => {
                d.filters.clear();
                Ok(Value::Empty)
            }
            "add" => {
                let label = text_arg(args, 0, "description")?.ok_or_else(VbError::invalid_call)?;
                let patterns = text_arg(args, 1, "extensions")?.ok_or_else(VbError::invalid_call)?;
                if d.filters.len() >= MAX_FILTERS {
                    return Err(VbError::new(7, "Out of memory"));
                }
                let at = match arg(args, 2, "position") {
                    Some(p) => {
                        usize::try_from(p.to_i32()?.saturating_sub(1)).ok().filter(|i| *i <= d.filters.len()).ok_or_else(VbError::subscript)?
                    }
                    None => d.filters.len(),
                };
                d.filters.insert(at, (label, patterns));
                Ok(Value::Empty)
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn selected_items(&self, kind: i32) -> Vec<Value> {
        self.dialogs.get(&kind).into_iter().flat_map(|d| &d.picked).map(|p| Value::str(p)).collect()
    }

    pub(super) fn selected_items_member(&mut self, kind: i32, name: &str, args: &[CallArg]) -> Result<Value> {
        let items = self.selected_items(kind);
        match name {
            "count" => Ok(Value::Long(i32::try_from(items.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).and_then(|i| items.get(i)).cloned().ok_or_else(VbError::subscript)
            }
            _ => Err(VbError::no_member(name)),
        }
    }
}
