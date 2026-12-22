// SPDX-License-Identifier: MIT OR Apache-2.0
//! What code holds of a form: its controls, their collections and fonts. Each one only says which
//! it is; what they are like is in the form's state, so two of them never disagree.

use std::any::Any;
use std::cell::RefCell;

use super::design::ControlKind;
use super::state::Effect;
use crate::host::{CallArg, arg};
use crate::interp::Vm;
use crate::value::{HostObject, Obj, Result, Value, VbError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum What {
    Control(ControlKind),
    /// What is inside a form, a frame or a page.
    Controls,
    /// The pages of a MultiPage.
    Pages,
    /// The tabs of a TabStrip, and one of them.
    Tabs,
    Tab(usize),
    Font,
    /// `UserForms`: every form loaded.
    Forms,
}

pub(crate) struct Part {
    /// The number of the form's instance.
    pub(crate) form: u64,
    /// The control's place in it.
    pub(crate) at: usize,
    pub(crate) what: What,
}

impl HostObject for Part {
    fn class(&self) -> String {
        match self.what {
            What::Control(k) => k.class(),
            What::Controls => "Controls",
            What::Pages => "Pages",
            What::Tabs => "Tabs",
            What::Tab(_) => "Tab",
            What::Font => "Font",
            What::Forms => "UserForms",
        }
        .into()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn HostObject) -> bool {
        other.as_any().downcast_ref::<Part>().is_some_and(|o| (o.form, o.at, o.what) == (self.form, self.at, self.what))
    }
}

/// `MSForms.ReturnBoolean` and `ReturnInteger`: how an event procedure answers.
pub(crate) struct Returned {
    class: &'static str,
    value: RefCell<Value>,
}

impl Returned {
    pub(crate) fn new(class: &'static str, value: Value) -> Returned {
        Returned { class, value: RefCell::new(value) }
    }

    pub(crate) fn get(&self) -> Value {
        self.value.borrow().clone()
    }

    pub(crate) fn member(&self, name: &str, assign: Option<Value>) -> Result<Value> {
        if !matches!(name, "" | "value") {
            return Err(VbError::no_member(name));
        }
        match assign {
            Some(v) => {
                *self.value.borrow_mut() = v;
                Ok(Value::Empty)
            }
            None => Ok(self.get()),
        }
    }
}

impl HostObject for Returned {
    fn class(&self) -> String {
        self.class.into()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, _other: &dyn HostObject) -> bool {
        false
    }
}

fn count(n: usize) -> Value {
    Value::Long(i32::try_from(n).unwrap_or(i32::MAX))
}

impl Vm<'_> {
    pub(crate) fn part_member(&mut self, part: &Part, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let (id, at) = (part.form, part.at);
        match part.what {
            What::Control(_) => self.control_member(id, at, name, args, assign),
            What::Font => {
                let w = self.widget(id, at)?;
                match assign {
                    Some(v) => match w.set_font(name, &v)? {
                        true => Ok(Value::Empty),
                        false => Err(VbError::no_member(name)),
                    },
                    None => w.font(name).ok_or_else(|| VbError::no_member(name)),
                }
            }
            What::Controls => {
                let list = self.form(id).map(|f| f.controls_in(at)).unwrap_or_default();
                match name {
                    "add" => self.add_control(id, at, args),
                    "remove" => {
                        let gone = self.pick(id, &list, &args.first().ok_or_else(VbError::invalid_call)?.value)?;
                        self.remove_control(id, gone)
                    }
                    "clear" => list.into_iter().try_for_each(|c| self.remove_control(id, c).map(|_| ())).map(|()| Value::Empty),
                    _ => self.among(id, &list, name, args, assign),
                }
            }
            What::Pages => {
                let list = self.form(id).map(|f| f.pages_of(at)).unwrap_or_default();
                self.among(id, &list, name, args, assign)
            }
            What::Tabs | What::Tab(_) => self.tab_member(part, name, args, assign),
            What::Forms => match name {
                "add" => self.add_form(args),
                "count" => Ok(count(self.memory.forms_loaded.len())),
                "" | "item" => {
                    let i = args.first().ok_or_else(VbError::invalid_call)?.value.to_i32()?;
                    let id = usize::try_from(i).ok().and_then(|i| self.memory.forms_loaded.get(i)).copied().ok_or_else(VbError::subscript)?;
                    self.form_object(id).map(|o| Value::Object(Some(o)))
                }
                _ => Err(VbError::no_member(name)),
            },
        }
    }

    /// A member of a collection of controls.
    fn among(&mut self, id: u64, list: &[usize], name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "count" => Ok(count(list.len())),
            "" | "item" => {
                let key = arg(args, 0, "varg").ok_or_else(VbError::invalid_call)?;
                let control = self.control(id, self.pick(id, list, key)?);
                match (assign, &control) {
                    (Some(v), Value::Object(Some(o))) => self.member(o, "", &[], Some(v)),
                    _ => Ok(control),
                }
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    fn remove_control(&mut self, id: u64, at: usize) -> Result<Value> {
        let inside = self.form(id).map(|f| f.controls_in(at)).unwrap_or_default();
        for c in inside.into_iter().chain([at]) {
            if let Some(f) = self.form_mut(id) {
                if f.focus == Some(c) {
                    f.focus = None;
                }
                if let Some(w) = f.widgets.get_mut(c) {
                    w.removed = true;
                }
            }
        }
        Ok(Value::Empty)
    }

    fn tab_member(&mut self, part: &Part, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let w = self.widget(part.form, part.at)?;
        let tab = |i: usize| Value::object(Part { form: part.form, at: part.at, what: What::Tab(i) });
        if let What::Tab(i) = part.what {
            return match (name, assign) {
                ("caption", Some(v)) => {
                    let text = v.to_text()?;
                    if let Some(t) = w.d.tabs.get_mut(i) {
                        *t = text;
                    }
                    Ok(Value::Empty)
                }
                ("caption" | "name", None) => w.d.tabs.get(i).map(|t| Value::str(t)).ok_or_else(VbError::subscript),
                ("index", None) => Ok(count(i)),
                ("visible" | "enabled", None) => Ok(Value::Bool(true)),
                _ => Err(VbError::no_member(name)),
            };
        }
        match name {
            "count" => Ok(count(w.d.tabs.len())),
            "add" => {
                if w.d.tabs.len() >= super::state::MAX_CONTROLS {
                    return Err(VbError::new(7, "Out of memory"));
                }
                let caption = arg(args, 1, "bstrcaption").or(arg(args, 0, "bstrname")).map(Value::to_text).transpose()?;
                w.d.tabs.push(caption.unwrap_or_else(|| format!("Tab{}", w.d.tabs.len() + 1)));
                Ok(tab(w.d.tabs.len() - 1))
            }
            "clear" => {
                w.d.tabs.clear();
                Ok(Value::Empty)
            }
            "" | "item" | "remove" => {
                let i = match &args.first().ok_or_else(VbError::invalid_call)?.value {
                    Value::Str(t) => w.d.tabs.iter().position(|x| **x == **t),
                    n => usize::try_from(n.to_i32()?).ok().filter(|i| *i < w.d.tabs.len()),
                }
                .ok_or_else(VbError::invalid_call)?;
                if name == "remove" {
                    w.d.tabs.remove(i);
                    return Ok(Value::Empty);
                }
                Ok(tab(i))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    /// The items of a collection for `For Each`.
    pub(crate) fn part_items(&self, part: &Part) -> Result<Vec<Value>> {
        let f = self.form(part.form);
        let list = match part.what {
            What::Controls => f.map(|f| f.controls_in(part.at)),
            What::Pages => f.map(|f| f.pages_of(part.at)),
            What::Tabs => {
                let n = f.and_then(|f| f.widgets.get(part.at)).map_or(0, |w| w.d.tabs.len());
                return Ok((0..n).map(|i| Value::object(Part { form: part.form, at: part.at, what: What::Tab(i) })).collect());
            }
            What::Forms => return self.memory.forms_loaded.iter().map(|id| self.form_object(*id).map(|o| Value::Object(Some(o)))).collect(),
            _ => return Err(VbError::new(438, "This object cannot be enumerated")),
        };
        Ok(list.unwrap_or_default().into_iter().map(|at| self.control(part.form, at)).collect())
    }

    /// A member of the control `at` of the form `id`, or of the form itself (0).
    pub(super) fn control_member(&mut self, id: u64, at: usize, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let w = self.widget(id, at)?;
        let name = if name.is_empty() { w.default_member() } else { name };
        let kind = w.d.kind;
        let part = |what: What| Value::object(Part { form: id, at, what });
        match assign {
            None => match name {
                "controls" if kind.is_container() && kind != ControlKind::MultiPage => self.of_list(part(What::Controls), args),
                "pages" if kind == ControlKind::MultiPage => self.of_list(part(What::Pages), args),
                "tabs" if kind == ControlKind::TabStrip => self.of_list(part(What::Tabs), args),
                "selecteditem" if kind == ControlKind::MultiPage => {
                    let on = w.value()?;
                    self.of_list(part(What::Pages), &[CallArg::positional(on)])
                }
                "selecteditem" if kind == ControlKind::TabStrip => {
                    let on = w.value()?;
                    self.of_list(part(What::Tabs), &[CallArg::positional(on)])
                }
                "font" => Ok(part(What::Font)),
                "object" => Ok(part(What::Control(kind))),
                "parent" => {
                    let up = w.d.parent.unwrap_or(0);
                    if up == 0 { self.form_object(id).map(|o| Value::Object(Some(o))) } else { Ok(self.control(id, up)) }
                }
                "setfocus" => {
                    if !self.form(id).is_some_and(|f| f.usable(at)) || !self.widget(id, at)?.takes_focus() {
                        return Err(VbError::new(
                            -2_147_467_259,
                            "Can't move focus to the control because it is invisible, not enabled, or of a type that does not accept the focus.",
                        ));
                    }
                    self.move_focus(id, at).map(|_| Value::Empty)
                }
                "zorder" | "scroll" | "undoaction" | "redoaction" => Ok(Value::Empty),
                "move" => {
                    for (i, side) in ["left", "top", "width", "height"].into_iter().enumerate() {
                        if let Some(v) = arg(args, i, side) {
                            self.widget(id, at)?.set(side, &[], v)?;
                        }
                    }
                    Ok(Value::Empty)
                }
                _ => w.get(name, args),
            },
            Some(v) => self.set_control(id, at, name, args, v),
        }
    }

    fn of_list(&mut self, list: Value, args: &[CallArg]) -> Result<Value> {
        if args.is_empty() { Ok(list) } else { self.index_value(list, args) }
    }

    fn set_control(&mut self, id: u64, at: usize, name: &str, args: &[CallArg], v: Value) -> Result<Value> {
        // A picture stays the object it is; anywhere else a control or a cell gives its value.
        let v = if matches!(name, "picture" | "mouseicon" | "font") { v } else { self.rvalue(v)? };
        match name {
            "name" => return Err(VbError::new(382, "Could not set the Name property. Can't set property at run time.")),
            "rowsource" => {
                let source = v.to_text()?;
                let w = self.widget(id, at)?;
                if !w.is_list() {
                    return Err(VbError::no_member(name));
                }
                w.d.row_source = source;
                w.set_rows(Vec::new());
                self.load_rows(id, at)?;
                return Ok(Value::Empty);
            }
            "controlsource" => {
                self.widget(id, at)?.d.control_source = v.to_text()?;
                self.read_source(id, at)?;
                return Ok(Value::Empty);
            }
            _ => {}
        }
        let effect = self.widget(id, at)?.set(name, args, &v)?;
        if effect != Effect::Nothing {
            self.follow_change(id, at, effect)?;
        }
        Ok(Value::Empty)
    }

    /// `UserForms`.
    pub(crate) fn user_forms() -> Value {
        Value::Object(Some(Obj::new(Part { form: 0, at: 0, what: What::Forms })))
    }
}
