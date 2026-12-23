// SPDX-License-Identifier: MIT OR Apache-2.0
//! Running a form: its code, the events of its controls and the conversation with the person in
//! front of it. The host shows the form ([`FormView`]) and says what the person did
//! ([`FormAction`]); everything that follows from it happens here.

use std::rc::Rc;

use super::design::{Control, ControlKind, Design};
use super::parts::{Part, Returned, What};
use super::state::{Effect, FormState, Input, MAX_CONTROLS, Shown, Widget};
use crate::ast::Name;
use crate::host::{CallArg, arg};
use crate::interp::{Frame, Vm};
use crate::objects::{Instance, object_of};
use crate::value::{Obj, Result, Value, VbError};

/// A form as a person sees it now.
#[derive(Clone, Debug, PartialEq)]
pub struct FormView {
    pub name: String,
    /// The form itself first; each control after its container.
    pub controls: Vec<ControlView>,
    /// The place of the control with the keyboard in `controls`.
    pub focus: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ControlView {
    pub control: Control,
    /// Its container's place in the view.
    pub parent: Option<usize>,
    pub shown: Shown,
    pub column_widths: Vec<f64>,
    /// It and what it is in are enabled and in sight.
    pub usable: bool,
    /// Its events that some code answers to, in lower case.
    pub events: Vec<&'static str>,
}

/// Something the person did in a form.
#[derive(Clone, Debug, PartialEq)]
pub enum FormAction {
    /// Put this in a control.
    Set(String, Input),
    /// Went to a control.
    Focus(String),
    Click(String),
    DoubleClick(String),
    /// The arrow up (or right) of a spin button, or the other one.
    Spin(String, bool),
    /// A key went down: its code and Shift (1), Ctrl (2) and Alt (4).
    KeyDown(String, i32, i32),
    KeyUp(String, i32, i32),
    /// Typed a character with the caret at a place and so many characters selected.
    KeyPress(String, char, (i32, i32)),
    /// The close button of the window.
    Close,
}

impl FormAction {
    pub fn control(&self) -> Option<&str> {
        match self {
            FormAction::Set(c, _)
            | FormAction::Focus(c)
            | FormAction::Click(c)
            | FormAction::DoubleClick(c)
            | FormAction::Spin(c, _)
            | FormAction::KeyDown(c, ..)
            | FormAction::KeyUp(c, ..)
            | FormAction::KeyPress(c, ..) => Some(c),
            FormAction::Close => None,
        }
    }
}

/// The events a view says are answered to.
const EVENTS: [&str; 14] = [
    "click",
    "dblclick",
    "change",
    "enter",
    "exit",
    "beforeupdate",
    "afterupdate",
    "keydown",
    "keypress",
    "keyup",
    "spinup",
    "spindown",
    "scroll",
    "dropbuttonclick",
];

/// What of a form its own code may write without `Me.`; other names are what they are anywhere.
const OWN: [&str; 25] = [
    "activecontrol",
    "backcolor",
    "bordercolor",
    "borderstyle",
    "caption",
    "controls",
    "enabled",
    "font",
    "forecolor",
    "height",
    "hide",
    "insideheight",
    "insidewidth",
    "keepscrollbarsvisible",
    "left",
    "move",
    "name",
    "repaint",
    "scrollbars",
    "show",
    "startupposition",
    "tag",
    "top",
    "visible",
    "width",
];

fn no_control() -> VbError {
    VbError::new(-2_147_024_809, "Could not find the specified object.")
}

fn gone() -> VbError {
    VbError::new(-2_147_418_105, "The object invoked has disconnected from its clients.")
}

impl<'a> Vm<'a> {
    pub(crate) fn design_of(&self, module: usize) -> Option<&'a Design> {
        let name = &self.project.modules.get(module)?.name;
        self.project.forms.iter().find(|d| d.name().eq_ignore_ascii_case(name))
    }

    pub(super) fn form(&self, id: u64) -> Option<&FormState> {
        self.memory.instances.get(&id)?.form.as_deref()
    }

    pub(super) fn form_mut(&mut self, id: u64) -> Option<&mut FormState> {
        self.memory.instances.get_mut(&id)?.form.as_deref_mut()
    }

    pub(super) fn widget(&mut self, id: u64, at: usize) -> Result<&mut Widget> {
        self.form_mut(id).and_then(|f| f.widgets.get_mut(at)).filter(|w| !w.removed).ok_or_else(gone)
    }

    /// The form `id` as an object.
    pub(super) fn form_object(&self, id: u64) -> Result<Obj> {
        self.memory.instances.get(&id).and_then(|i| i.me.upgrade()).map(Obj).ok_or_else(gone)
    }

    pub(super) fn control(&self, id: u64, at: usize) -> Value {
        let kind = self.form(id).and_then(|f| f.widgets.get(at)).map_or(ControlKind::Other, |w| w.d.kind);
        Value::object(Part { form: id, at, what: What::Control(kind) })
    }

    // ---- loading and closing ----

    /// What a form does when it is made, or shown after it was unloaded.
    pub(crate) fn load_form(&mut self, me: &Obj, id: u64, module: usize) -> Result<()> {
        if let Some(f) = self.form_mut(id) {
            f.loaded = true;
        }
        self.memory.forms_loaded.push(id);
        let sources: Vec<usize> = self.form(id).map(|f| f.live().map(|(i, _)| i).collect()).unwrap_or_default();
        for at in sources {
            self.load_rows(id, at)?;
            self.read_source(id, at)?;
        }
        self.life_event(me, module, "userform_initialize")
    }

    fn reload(&mut self, me: &Obj, inst: &Instance) -> Result<()> {
        if self.form(inst.id).is_none_or(|f| f.loaded) {
            return Ok(());
        }
        let Some(design) = self.design_of(inst.module) else { return Ok(()) };
        if let Some(f) = self.form_mut(inst.id) {
            *f = FormState::new(design);
        }
        self.load_form(me, inst.id, inst.module)
    }

    /// `Unload`, or the close button (`mode` 0). Whether it closed: `QueryClose` may cancel it.
    fn unload(&mut self, me: &Obj, id: u64, mode: i16) -> Result<bool> {
        if self.form(id).is_none_or(|f| !f.loaded) {
            return Ok(true);
        }
        let ends = self.fire(id, 0, "queryclose", vec![Value::Int(0), Value::Int(mode)])?;
        if ends.first().is_some_and(|c| c.to_bool().unwrap_or(false)) {
            return Ok(false);
        }
        if let Some(f) = self.form_mut(id) {
            (f.loaded, f.visible) = (false, false);
        }
        self.memory.forms_loaded.retain(|i| *i != id);
        // The next use of the form's name makes another one.
        self.memory.predeclared.retain(|_, o| !o.same(me));
        Ok(true)
    }

    /// `Load form` and `Unload form`: `None` when that is not what the name says here.
    pub(crate) fn load_word(&mut self, name: &str, given: &Value) -> Option<Result<Value>> {
        let Value::Object(Some(me)) = given else { return None };
        let inst = me.downcast::<Instance>()?;
        self.form(inst.id)?;
        Some(if name == "load" { self.reload(me, inst) } else { self.unload(me, inst.id, 1).map(|_| ()) }.map(|()| Value::Empty))
    }

    // ---- showing ----

    fn show(&mut self, me: &Obj, inst: &Instance, modal: bool) -> Result<()> {
        self.reload(me, inst)?;
        let id = inst.id;
        let Some(f) = self.form_mut(id) else { return Ok(()) };
        if f.visible {
            return if modal { Err(VbError::new(400, "Form already displayed; can't show modally")) } else { Ok(()) };
        }
        (f.visible, f.modal) = (true, modal);
        self.fire(id, 0, "activate", Vec::new())?;
        if let Some(to) = self.form(id).filter(|f| f.focus.is_none()).and_then(FormState::first_stop) {
            self.move_focus(id, to)?;
        }
        while modal && self.form(id).is_some_and(|f| f.visible) {
            self.converse(id)?;
        }
        Ok(())
    }

    /// One turn: shows the form and does what the person did.
    fn converse(&mut self, id: u64) -> Result<()> {
        let view = self.view(id).ok_or_else(gone)?;
        for action in self.host.show_form(&view)? {
            if self.form(id).is_none_or(|f| !f.visible) || !self.act(id, action)? {
                break;
            }
        }
        Ok(())
    }

    /// The forms left open with `vbModeless` when the macro ends: the person goes on with them.
    pub(crate) fn stay_with_forms(&mut self) -> Result<()> {
        while self.depth == 0 {
            let open: Vec<u64> =
                self.memory.instances.iter().filter(|(_, i)| i.form.as_ref().is_some_and(|f| f.visible)).map(|(id, _)| *id).collect();
            let Some(last) = open.last().copied() else { break };
            if !self.host.shows_forms() {
                // Nobody is there to see them.
                for id in open {
                    if let Some(f) = self.form_mut(id) {
                        f.visible = false;
                    }
                }
                break;
            }
            self.converse(last)?;
            self.bury()?;
        }
        Ok(())
    }

    fn view(&self, id: u64) -> Option<FormView> {
        let f = self.form(id)?;
        let module = self.memory.instances.get(&id)?.module;
        let places: Vec<usize> = f.live().map(|(i, _)| i).collect();
        let place = |at: usize| places.binary_search(&at).ok();
        let procs = self.parsed(module).map_or(&[][..], |m| &m.procs);
        let controls = f
            .live()
            .map(|(at, w)| {
                let name = if at == 0 { "userform".to_string() } else { w.d.name.to_lowercase() };
                let own = |event: &str| procs.iter().any(|p| p.name.strip_prefix(name.as_str()).and_then(|r| r.strip_prefix('_')) == Some(event));
                let part = Obj::new(Part { form: id, at, what: What::Control(w.d.kind) });
                let events = EVENTS.iter().copied().filter(|e| own(e) || !self.listeners(&part, e).is_empty()).collect();
                ControlView {
                    control: w.d.clone(),
                    parent: w.d.parent.and_then(place),
                    shown: w.shown(),
                    column_widths: w.column_widths(),
                    usable: f.usable(at),
                    events,
                }
            })
            .collect();
        Some(FormView { name: f.widgets.first()?.d.name.clone(), controls, focus: f.focus.and_then(place) })
    }

    // ---- events ----

    /// Runs the procedures that answer to `event` of the control `at` (0 for the form); gives what
    /// the form's own one left in its parameters.
    pub(super) fn fire(&mut self, id: u64, at: usize, event: &str, args: Vec<Value>) -> Result<Vec<Value>> {
        let Some(name) = self.form(id).and_then(|f| f.widgets.get(at)).map(|w| w.d.name.to_lowercase()) else { return Ok(Vec::new()) };
        let Some(module) = self.memory.instances.get(&id).map(|i| i.module) else { return Ok(Vec::new()) };
        let me = self.form_object(id)?;
        let wanted = format!("{}_{event}", if at == 0 { "userform" } else { name.as_str() });
        let mut ends = Vec::new();
        if let Some(p) = self.parsed(module).and_then(|m| m.procs.iter().find(|p| *p.name == *wanted)) {
            let given = args.iter().take(p.params.len()).cloned().map(CallArg::positional).collect();
            ends = self.call_proc(module, p, given, Some(me))?.params.into_iter().map(|(_, end)| end).collect();
        }
        if at > 0
            && let Value::Object(Some(part)) = self.control(id, at)
        {
            for (module, owner, name) in self.listeners(&part, event) {
                let owner = match owner {
                    Some(weak) => match weak.upgrade() {
                        Some(o) => Some(Obj(o)),
                        None => continue,
                    },
                    None => None,
                };
                if let Some(p) = self.parsed(module).and_then(|m| m.procs.iter().find(|p| p.name == name)) {
                    let given = args.iter().take(p.params.len()).cloned().map(CallArg::positional).collect();
                    self.call_proc(module, p, given, owner)?;
                }
            }
        }
        Ok(ends)
    }

    /// An event that can be called off: whether it was.
    fn called_off(&mut self, id: u64, at: usize, event: &str) -> Result<bool> {
        let cancel = Obj::new(Returned::new("ReturnBoolean", Value::Bool(false)));
        self.fire(id, at, event, vec![Value::Object(Some(cancel.clone()))])?;
        cancel.downcast::<Returned>().map_or(Ok(false), |r| r.get().to_bool())
    }

    /// Tells what a change in the control `at` sets off, whoever made it.
    pub(super) fn follow_change(&mut self, id: u64, at: usize, effect: Effect) -> Result<()> {
        if effect == Effect::Nothing {
            return Ok(());
        }
        let Some((kind, on)) = self.form(id).and_then(|f| Some((f.widgets.get(at)?.d.kind, f.is_on(at)))) else { return Ok(()) };
        if kind == ControlKind::CommandButton {
            return self.fire(id, at, "click", Vec::new()).map(|_| ());
        }
        if kind == ControlKind::OptionButton && on {
            for other in self.form(id).map(|f| f.rivals(at)).unwrap_or_default() {
                self.widget(id, other)?.set_value(&Value::Bool(false))?;
                self.fire(id, other, "change", Vec::new())?;
            }
        }
        self.fire(id, at, "change", Vec::new())?;
        // An option that goes off was not clicked.
        if effect == Effect::Click && (kind != ControlKind::OptionButton || on) {
            self.fire(id, at, "click", Vec::new())?;
        }
        Ok(())
    }

    /// Takes the focus to `to`; `false` when the control that has it keeps it.
    pub(super) fn move_focus(&mut self, id: u64, to: usize) -> Result<bool> {
        let Some(from) = self.form(id).map(|f| f.focus) else { return Ok(false) };
        if from == Some(to) {
            return Ok(true);
        }
        if let Some(from) = from.filter(|at| self.widget(id, *at).is_ok()) {
            if !self.update(id, from)? || self.called_off(id, from, "exit")? {
                return Ok(false);
            }
            // The code that ran may have taken the focus somewhere else.
            if self.form(id).is_none_or(|f| f.focus != Some(from)) {
                return Ok(false);
            }
        }
        if let Some(f) = self.form_mut(id) {
            f.focus = Some(to);
        }
        self.widget(id, to)?.enter();
        self.fire(id, to, "enter", Vec::new())?;
        Ok(true)
    }

    /// Takes what a control holds as final: `BeforeUpdate` may refuse it.
    fn update(&mut self, id: u64, at: usize) -> Result<bool> {
        if !self.widget(id, at)?.changed_since_entered() {
            return Ok(true);
        }
        if self.called_off(id, at, "beforeupdate")? {
            return Ok(false);
        }
        self.widget(id, at)?.enter();
        self.write_source(id, at)?;
        self.fire(id, at, "afterupdate", Vec::new())?;
        Ok(true)
    }

    // ---- what the person does ----

    /// Does one thing; `false` when what came after it no longer applies.
    fn act(&mut self, id: u64, action: FormAction) -> Result<bool> {
        if action == FormAction::Close {
            let me = self.form_object(id)?;
            return self.unload(&me, id, 0).map(|closed| !closed);
        }
        let name = action.control().unwrap_or_default();
        let Some(at) = self.form(id).and_then(|f| f.at(name).or_else(|| name.eq_ignore_ascii_case("userform").then_some(0))) else {
            return Ok(false);
        };
        let Some(w) = self.form(id).filter(|f| f.usable(at)).and_then(|f| f.widgets.get(at)) else { return Ok(false) };
        let (kind, locked) = (w.d.kind, w.d.locked);
        // Whatever a person does in a control takes the focus to it.
        if w.takes_focus() && !self.move_focus(id, at)? {
            return Ok(false);
        }
        match action {
            FormAction::Set(..) | FormAction::Spin(..) | FormAction::KeyPress(..) if locked => {}
            FormAction::Set(_, input) => self.put(id, at, &input)?,
            FormAction::Click(_) => self.click(id, at, kind, locked)?,
            FormAction::DoubleClick(_) => {
                self.called_off(id, at, "dblclick")?;
            }
            FormAction::Spin(_, up) => self.spin(id, at, up)?,
            FormAction::KeyDown(_, code, shift) => return Ok(self.key(id, at, "keydown", code, Some(shift))? != 0),
            FormAction::KeyUp(_, code, shift) => {
                self.key(id, at, "keyup", code, Some(shift))?;
            }
            FormAction::KeyPress(_, c, sel) => {
                let code = self.key(id, at, "keypress", i32::try_from(u32::from(c)).unwrap_or(0), None)?;
                if let Some(c) = u32::try_from(code).ok().filter(|c| *c >= 32).and_then(char::from_u32) {
                    let w = self.widget(id, at)?;
                    w.sel = sel;
                    let effect = w.replace_selection(c.encode_utf8(&mut [0; 4]));
                    self.follow_change(id, at, effect)?;
                }
            }
            FormAction::Focus(_) | FormAction::Close => {}
        }
        Ok(true)
    }

    fn put(&mut self, id: u64, at: usize, input: &Input) -> Result<()> {
        let w = self.widget(id, at)?;
        let effect = w.take(input);
        // What is typed is taken when the focus leaves; what is picked, at once.
        let typed = matches!(input, Input::Text(_));
        self.follow_change(id, at, effect)?;
        if !typed && self.widget(id, at).is_ok() {
            self.update(id, at)?;
        }
        Ok(())
    }

    fn click(&mut self, id: u64, at: usize, kind: ControlKind, locked: bool) -> Result<()> {
        match kind {
            ControlKind::CheckBox | ControlKind::ToggleButton | ControlKind::OptionButton => {
                let on = kind == ControlKind::OptionButton || !self.form(id).is_some_and(|f| f.is_on(at));
                if locked { Ok(()) } else { self.put(id, at, &Input::Flag(on)) }
            }
            _ => self.fire(id, at, "click", Vec::new()).map(|_| ()),
        }
    }

    fn spin(&mut self, id: u64, at: usize, up: bool) -> Result<()> {
        let w = self.widget(id, at)?;
        if w.d.kind != ControlKind::SpinButton {
            return Ok(());
        }
        let (low, high) = (w.d.min.min(w.d.max), w.d.min.max(w.d.max));
        // Up goes towards Max, also where Max is the smaller one.
        let step = if up == (w.d.max >= w.d.min) { w.d.small_change } else { w.d.small_change.saturating_neg() };
        let to = w.value()?.to_i32()?.saturating_add(step).clamp(low, high);
        self.put(id, at, &Input::Number(to))?;
        self.fire(id, at, if up { "spinup" } else { "spindown" }, Vec::new()).map(|_| ())
    }

    /// A key event; gives the key the code left (0 for none).
    fn key(&mut self, id: u64, at: usize, event: &str, code: i32, shift: Option<i32>) -> Result<i32> {
        let key = Obj::new(Returned::new("ReturnInteger", Value::Int(i16::try_from(code).unwrap_or(0))));
        let mut args = vec![Value::Object(Some(key.clone()))];
        args.extend(shift.map(|s| Value::Int(i16::try_from(s).unwrap_or(0))));
        self.fire(id, at, event, args)?;
        let left = key.downcast::<Returned>().map_or(Ok(code), |r| r.get().to_i32())?;
        // A character past what an Integer holds went by untouched.
        Ok(if left == 0 && i16::try_from(code).is_err() { code } else { left })
    }

    // ---- the workbook ----

    fn source_range(&mut self, address: &str) -> Result<Option<Obj>> {
        if address.trim().is_empty() {
            return Ok(None);
        }
        let given = [CallArg::positional(Value::str(address.trim_start_matches('=')))];
        match self.host.global("range", &given, None)? {
            Some(v) => object_of(v).map(Some),
            None => Ok(None),
        }
    }

    /// Fills a list from the range its `RowSource` names.
    pub(super) fn load_rows(&mut self, id: u64, at: usize) -> Result<()> {
        let w = self.widget(id, at)?;
        if !w.is_list() || w.d.row_source.is_empty() {
            return Ok(());
        }
        let source = w.d.row_source.clone();
        let wrong = || VbError::new(380, "Could not set the RowSource property. Invalid property value.");
        let range = self.source_range(&source).map_err(|_| wrong())?.ok_or_else(wrong)?;
        let rows = match self.host.member(&range, "value", &[], None)? {
            Value::Array(a) => Widget::rows_of(&a.borrow(), false)?,
            one => vec![vec![one]],
        };
        self.widget(id, at)?.set_rows(rows);
        Ok(())
    }

    /// Takes the value of the cell its `ControlSource` names.
    pub(super) fn read_source(&mut self, id: u64, at: usize) -> Result<()> {
        let source = self.widget(id, at)?.d.control_source.clone();
        if let Some(range) = self.source_range(&source)? {
            let v = self.host.member(&range, "value", &[], None)?;
            // A value that doesn't fit leaves the control as it was.
            let _ = self.widget(id, at)?.set_value(&v);
        }
        Ok(())
    }

    fn write_source(&mut self, id: u64, at: usize) -> Result<()> {
        let w = self.widget(id, at)?;
        let (source, v) = (w.d.control_source.clone(), w.value());
        if let (Some(range), Ok(v)) = (self.source_range(&source)?, v) {
            self.host.member(&range, "value", &[], Some(v))?;
        }
        Ok(())
    }

    // ---- members ----

    /// A member a form has besides those its code declares; `None` when `inst` is no form.
    pub(crate) fn form_member(&mut self, me: &Obj, inst: &Instance, name: &str, args: &[CallArg], assign: Option<Value>) -> Option<Result<Value>> {
        let form = self.form(inst.id)?;
        if let Some(at) = form.at(name) {
            let Value::Object(Some(control)) = self.control(inst.id, at) else { return None };
            return Some(if args.is_empty() && assign.is_none() {
                Ok(Value::Object(Some(control)))
            } else {
                self.member(&control, "", args, assign)
            });
        }
        Some(self.form_own(me, inst, if name.is_empty() { "controls" } else { name }, args, assign))
    }

    fn form_own(&mut self, me: &Obj, inst: &Instance, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "show" => {
                let modal = arg(args, 0, "modal").map(Value::to_i32).transpose()?.unwrap_or(1) != 0;
                self.show(me, inst, modal).map(|()| Value::Empty)
            }
            "hide" => {
                if let Some(f) = self.form_mut(inst.id) {
                    f.visible = false;
                }
                Ok(Value::Empty)
            }
            "visible" if assign.is_none() => Ok(Value::Bool(self.form(inst.id).is_some_and(|f| f.visible))),
            "repaint" | "setdefaulttaborder" => Ok(Value::Empty),
            "printform" => Err(VbError::new(482, "Printer error")),
            "activecontrol" => Ok(match self.form(inst.id).and_then(|f| f.focus) {
                Some(at) => self.control(inst.id, at),
                None => Value::nothing(),
            }),
            _ => self.control_member(inst.id, 0, name, args, assign),
        }
    }

    /// `name` in the code of a form where nothing nearer has that name: a control of the form or
    /// one of its own properties.
    pub(crate) fn form_word(&mut self, f: &Frame<'a>, name: &Name, args: &[CallArg], assign: Option<Value>) -> Option<Result<Value>> {
        let form = self.form(f.id)?;
        let left = &**name == "left" && !args.is_empty();
        if left || (form.at(name).is_none() && !OWN.contains(&&**name)) {
            return None;
        }
        let me = f.me.clone()?;
        let inst = me.downcast::<Instance>()?;
        self.form_member(&me, inst, name, args, assign)
    }

    /// Whether `name` is that in the module running in `f`: its own procedures come first.
    pub(crate) fn is_form_word(&self, f: &Frame<'a>, name: &Name) -> bool {
        f.id != 0
            && self.form(f.id).is_some_and(|s| OWN.contains(&&**name) || s.at(name).is_some())
            && self.parsed(f.module).is_some_and(|m| m.procs.iter().all(|p| p.name != *name))
    }

    /// `Controls.Add("Forms.TextBox.1", "Name", Visible)`.
    pub(super) fn add_control(&mut self, id: u64, inside: usize, args: &[CallArg]) -> Result<Value> {
        let class = arg(args, 0, "bstrprogid").ok_or_else(VbError::invalid_call)?.to_text()?.to_lowercase();
        let word = class.strip_prefix("forms.").and_then(|c| c.split('.').next()).unwrap_or("");
        let kind = ControlKind::ALL
            .into_iter()
            .find(|k| k.class().to_lowercase() == word && !matches!(k, ControlKind::Form | ControlKind::Page | ControlKind::Other))
            .ok_or_else(|| VbError::new(-2_147_221_005, "Invalid class string"))?;
        let state = self.form(id).ok_or_else(gone)?;
        if state.widgets.len() >= MAX_CONTROLS {
            return Err(VbError::new(7, "Out of memory"));
        }
        let name = match arg(args, 1, "name") {
            Some(n) => n.to_text()?,
            None => (1..).map(|n| format!("{}{n}", kind.class())).find(|n| state.at(n).is_none()).unwrap_or_default(),
        };
        if name.is_empty() || state.at(&name).is_some() {
            return Err(VbError::new(-2_147_319_764, format!("Ambiguous name: {name}")));
        }
        let mut c = Control::new(kind, &name);
        c.parent = Some(inside);
        c.visible = arg(args, 2, "visible").map(Value::to_bool).transpose()?.unwrap_or(true);
        let next = state.live().filter(|(_, w)| w.d.parent == Some(inside)).map(|(_, w)| w.d.tab_index).max();
        c.tab_index = next.map_or(0, |n| n.saturating_add(1));
        if matches!(kind, ControlKind::Label | ControlKind::CheckBox | ControlKind::OptionButton) {
            c.caption = String::new();
        }
        let Some(f) = self.form_mut(id) else { return Err(gone()) };
        f.widgets.push(Widget::new(c));
        let at = f.widgets.len() - 1;
        Ok(self.control(id, at))
    }

    /// The place of the control an index or a name stands for, among those at `list`.
    pub(super) fn pick(&self, id: u64, list: &[usize], key: &Value) -> Result<usize> {
        let f = self.form(id).ok_or_else(gone)?;
        match key {
            Value::Str(name) => {
                let named = |at: &&usize| f.widgets.get(**at).is_some_and(|w| w.d.name.eq_ignore_ascii_case(name));
                list.iter().find(named).copied().ok_or_else(no_control)
            }
            n => usize::try_from(n.to_i32()?).ok().and_then(|i| list.get(i)).copied().ok_or_else(VbError::invalid_call),
        }
    }

    /// `UserForms.Add("Name")`.
    pub(super) fn add_form(&mut self, args: &[CallArg]) -> Result<Value> {
        let name = args.first().ok_or_else(VbError::invalid_call)?.value.to_text()?;
        let wanted: Rc<str> = Rc::from(name.to_lowercase());
        let module = self.names.classes.get(&wanted).copied().filter(|m| self.design_of(*m).is_some());
        self.instantiate(module.ok_or_else(|| VbError::new(424, "Object required"))?)
    }
}
