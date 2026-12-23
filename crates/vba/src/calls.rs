// SPDX-License-Identifier: MIT OR Apache-2.0
//! Procedures and objects of the project: what an expression that starts at a variable leads to,
//! arguments given by reference, the members of class modules and their events.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use crate::ast::{Arg, Decl, Expr, Module, Name, Param, Proc, ProcKind, VType};
use crate::forms::{FormState, Part, What};
use crate::host::CallArg;
use crate::interp::{Flow, Frame, MAX_CALL_DEPTH, Var, VarKind, Vm};
use crate::memory::Living;
use crate::native::{Collection, Dictionary};
use crate::objects::{Instance, Record, as_record, fresh, object_of, put_element};
use crate::ops;
use crate::project::ModuleKind;
use crate::value::{HostObject, Obj, Result, VArray, Value, VbError};

/// Most objects of the project's classes alive at once.
const MAX_INSTANCES: usize = 2_000_000;

/// Where an argument came from, for a procedure that changes it.
pub(crate) enum Place {
    Var(Name),
    Element(Rc<RefCell<VArray>>, Vec<i32>),
    /// A field of the record this object is.
    Field(Obj, Name),
}

/// What a call left: the result, and each parameter as it was when the procedure began and when
/// it ended.
pub(crate) struct Called {
    pub(crate) value: Value,
    pub(crate) params: Vec<(Value, Value)>,
}

/// A member of an object of the project.
enum Member<'a> {
    Proc(&'a Proc),
    Var(Name),
}

/// The object that listens to an event, or `None` for a standard module.
pub(crate) type Listener = Option<Weak<dyn HostObject>>;

fn readable(k: ProcKind) -> bool {
    matches!(k, ProcKind::Sub | ProcKind::Function | ProcKind::PropertyGet)
}

/// Whether a parameter still has the value it began with.
fn unchanged(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(Some(a)), Value::Object(Some(b))) => Rc::ptr_eq(&a.0, &b.0),
        _ => std::mem::discriminant(a) == std::mem::discriminant(b) && a == b,
    }
}

fn wrong_arguments() -> VbError {
    VbError::new(450, "Wrong number of arguments or invalid property assignment")
}

impl<'a> Vm<'a> {
    pub(crate) fn parsed(&self, module: usize) -> Option<&'a Module> {
        self.project.modules.get(module)?.parsed.as_ref().ok()
    }

    /// A frame for code of `module`.
    pub(crate) fn frame(&self, module: usize) -> Frame<'a> {
        let (base, text) = self.parsed(module).map_or((0, false), |m| (m.base, m.text_compare));
        Frame::new(module, base, text)
    }

    /// The procedure `name` as code of `module` sees it. Those of a class need an object, so only
    /// the class itself finds them by name.
    pub(crate) fn find(&self, name: &str, module: usize, want: fn(ProcKind) -> bool) -> Option<(usize, &'a Proc)> {
        let find_in = |mi: usize| self.parsed(mi)?.procs.iter().find(|p| &*p.name == name && want(p.kind)).map(|p| (mi, p));
        if let Some(hit) = find_in(module) {
            return Some(hit);
        }
        let modules = &self.project.modules;
        let among = |standard: bool, public: bool| {
            (0..modules.len())
                .filter(|mi| {
                    modules.get(*mi).is_some_and(|m| (m.kind == ModuleKind::Standard) == standard) && (standard || !self.names.is_class(*mi))
                })
                .find_map(|mi| find_in(mi).filter(|(_, p)| p.public == public))
        };
        among(true, true).or_else(|| among(false, true)).or_else(|| among(true, false)).or_else(|| among(false, false))
    }

    // ---- paths ----

    /// The value of an expression that starts at a variable (`a`, `a.b(1).c`, `.x`), and where it
    /// is kept when a procedure could change it there. `None`, with nothing evaluated, when it
    /// starts at anything else.
    pub(crate) fn follow(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<Option<(Value, Option<Place>)>> {
        match e {
            Expr::Name(n) => Ok(self.read_var(f, n)?.map(|v| (v, Some(Place::Var(n.clone()))))),
            Expr::WithMember(n) => {
                let obj = self.with_object(f)?;
                self.step(f, &obj, n, &[]).map(Some)
            }
            Expr::Member(b, n) => match self.follow(f, b)? {
                Some((v, _)) => self.step(f, &object_of(v)?, n, &[]).map(Some),
                None => Ok(None),
            },
            Expr::Call(b, args) => match &**b {
                Expr::WithMember(n) => {
                    let obj = self.with_object(f)?;
                    self.step(f, &obj, n, args).map(Some)
                }
                Expr::Member(x, n) => match self.follow(f, x)? {
                    Some((v, _)) => self.step(f, &object_of(v)?, n, args).map(Some),
                    None => Ok(None),
                },
                // A variable that is not an array or an object cannot be indexed: a function calling
                // itself (`Fact = n * Fact(n - 1)`) names its own return variable.
                Expr::Name(n) => match self.read_var(f, n)? {
                    Some(v @ (Value::Array(_) | Value::Object(_))) => self.at(f, v, args).map(Some),
                    _ => Ok(None),
                },
                other => match self.follow(f, other)? {
                    Some((v, _)) => self.at(f, v, args).map(Some),
                    None => Ok(None),
                },
            },
            _ => Ok(None),
        }
    }

    /// `obj.name(args)`.
    pub(crate) fn step(&mut self, f: &mut Frame<'a>, obj: &Obj, name: &Name, args: &[Arg]) -> Result<(Value, Option<Place>)> {
        let Some(r) = obj.downcast::<Record>() else { return Ok((self.object_call(f, obj, name, args)?, None)) };
        let mut var = r.field(name)?;
        if let Some(v) = self.made(&var)? {
            r.put(name, v.clone())?;
            var.value = v;
        }
        if args.is_empty() { Ok((var.value, Some(Place::Field(obj.clone(), name.clone())))) } else { self.at(f, var.value, args) }
    }

    /// `v(args)`: an array's element, or an object's default member.
    pub(crate) fn at(&mut self, f: &mut Frame<'a>, v: Value, args: &[Arg]) -> Result<(Value, Option<Place>)> {
        if let Value::Object(Some(o)) = &v
            && o.downcast::<Instance>().is_some()
        {
            let o = o.clone();
            return Ok((self.object_call(f, &o, &Rc::from(""), args)?, None));
        }
        let argv = self.eval_args(f, args)?;
        match v {
            // `a()` is the whole array.
            Value::Array(a) if argv.is_empty() => Ok((Value::Array(a), None)),
            Value::Array(a) => {
                let idx = self.indexes(&argv)?;
                let v = a.borrow().get(&idx)?;
                Ok((v, Some(Place::Element(a, idx))))
            }
            other => Ok((self.index_value(other, &argv)?, None)),
        }
    }

    pub(crate) fn indexes(&mut self, args: &[CallArg]) -> Result<Vec<i32>> {
        args.iter().map(|a| self.rvalue(a.value.clone()).and_then(|v| v.to_i32())).collect()
    }

    /// `obj.name(args)`, giving the arguments by reference when the object is one of the
    /// project's.
    fn object_call(&mut self, f: &mut Frame<'a>, obj: &Obj, name: &Name, args: &[Arg]) -> Result<Value> {
        let Some(inst) = obj.downcast::<Instance>() else {
            let mut argv = self.eval_args(f, args)?;
            if obj.downcast::<Collection>().is_some() || obj.downcast::<Dictionary>().is_some() {
                // They keep what they are given.
                for a in &mut argv {
                    a.value = fresh(std::mem::replace(&mut a.value, Value::Missing));
                }
            }
            return self.member(obj, name, &argv, None);
        };
        let Some(found) = self.member_of(inst, name) else {
            let argv = self.eval_args(f, args)?;
            return self.form_member(obj, inst, name, &argv, None).unwrap_or_else(|| Err(VbError::no_member(name)));
        };
        match found {
            Member::Proc(p) => self.call_or_index(f, inst.module, p, args, Some(obj.clone())),
            Member::Var(n) => {
                let v = self.instance_var(inst.id, &n)?;
                if args.is_empty() { Ok(v) } else { self.at(f, v, args).map(|(v, _)| v) }
            }
        }
    }

    // ---- calling ----

    /// Calls `p` with `args`; the ones it takes by reference get what it leaves in them.
    pub(crate) fn call_with(&mut self, f: &mut Frame<'a>, module: usize, p: &'a Proc, args: &[Arg], me: Option<Obj>) -> Result<Value> {
        let mut given = Vec::with_capacity(args.len());
        let mut places = Vec::with_capacity(args.len());
        for a in args {
            let (value, place) = match &a.value {
                Some(e) => self.argument(f, e)?,
                None => (Value::Missing, None),
            };
            given.push(CallArg { name: a.name.as_ref().map(|n| n.to_string()), value });
            places.push(place);
        }
        let done = self.call_proc(module, p, given, me)?;
        for (i, (a, place)) in args.iter().zip(places).enumerate() {
            if let Some(place) = place {
                self.give_back(f, p, &done.params, i, a.name.as_ref(), place)?;
            }
        }
        Ok(done.value)
    }

    /// [`Vm::call_with`], or, for a function without parameters, an element of what it returns
    /// (`Items(2)` with `Property Get Items() As Collection`).
    pub(crate) fn call_or_index(&mut self, f: &mut Frame<'a>, module: usize, p: &'a Proc, args: &[Arg], me: Option<Obj>) -> Result<Value> {
        if args.is_empty() || !p.params.is_empty() || p.kind == ProcKind::Sub {
            return self.call_with(f, module, p, args, me);
        }
        let v = self.call_proc(module, p, Vec::new(), me)?.value;
        self.at(f, v, args).map(|(v, _)| v)
    }

    /// An argument: its value, and its place when it has one. In parentheses it is given by value.
    fn argument(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<(Value, Option<Place>)> {
        if let Some(hit) = self.follow(f, e)? {
            return Ok(hit);
        }
        if let Expr::Name(n) = e {
            return match self.eval_free_name(f, n) {
                Err(e) if e.number == 35 && self.module_is_lenient(f) => Ok((Value::Empty, Some(Place::Var(n.clone())))),
                r => r.map(|v| (v, None)),
            };
        }
        Ok((self.eval(f, e)?, None))
    }

    fn give_back(&mut self, f: &mut Frame<'a>, p: &Proc, params: &[(Value, Value)], i: usize, name: Option<&Name>, place: Place) -> Result<()> {
        let at = match name {
            Some(n) => p.params.iter().position(|q| q.name == *n),
            None => Some(i),
        };
        let last = p.params.len().saturating_sub(1);
        let array = p.params.last().is_some_and(|q| q.param_array) && at.is_some_and(|at| at >= last);
        let (start, end) = if array {
            let Some((_, Value::Array(rest))) = params.last() else { return Ok(()) };
            let Some(end) = rest.borrow().data.get(i.saturating_sub(last)).cloned() else { return Ok(()) };
            let start = match &place {
                Place::Var(n) => self.var(f, n).map(|v| v.value.clone()).unwrap_or(Value::Missing),
                Place::Element(a, idx) => a.borrow().get(idx)?,
                Place::Field(o, n) => o.downcast::<Record>().map_or(Ok(Value::Missing), |r| r.field(n).map(|v| v.value))?,
            };
            (start, end)
        } else {
            let Some((q, v)) = at.and_then(|at| Some((p.params.get(at)?, params.get(at)?))) else { return Ok(()) };
            if q.by_val {
                return Ok(());
            }
            v.clone()
        };
        if unchanged(&start, &end) {
            return Ok(());
        }
        match place {
            Place::Var(n) => self.assign_var(f, &n, end, true),
            Place::Element(a, idx) => put_element(&a, &idx, end),
            Place::Field(o, n) => o.downcast::<Record>().map_or(Ok(()), |r| r.put(&n, end)),
        }
    }

    pub(crate) fn call_proc(&mut self, module: usize, p: &'a Proc, args: Vec<CallArg>, me: Option<Obj>) -> Result<Called> {
        if self.depth + self.jumps >= MAX_CALL_DEPTH {
            return Err(VbError::new(28, "Out of stack space"));
        }
        let mut f = self.frame(module);
        f.id = me.as_ref().and_then(|o| o.downcast::<Instance>()).map_or(0, |i| i.id);
        f.me = me;
        f.procedure = p.name.clone();
        f.all_static = p.is_static;
        f.body = &p.body;
        let starts = self.bind_params(&mut f, p, args)?;
        let returns = matches!(p.kind, ProcKind::Function | ProcKind::PropertyGet);
        if returns {
            let ty = self.names.resolve(&p.returns);
            let var = if p.returns_array {
                Var { value: Value::array(VArray::unallocated(ty.clone())), ty, kind: VarKind::Array }
            } else {
                Var::new(self.blank(module, &ty)?, ty)
            };
            f.vars.insert(p.name.clone(), var);
        }
        self.depth += 1;
        self.current.push((module, p.name.clone()));
        if let Some(st) = self.dbg.as_mut() {
            st.lines.push(p.line);
        }
        let flow = self.exec_block(&mut f, &p.body);
        if flow.as_ref().is_err_and(|e| e.number == crate::debug::PAUSE_SIGNAL) {
            self.debug_frame(&f, &p.display);
        }
        if let Some(st) = self.dbg.as_mut() {
            st.lines.pop();
        }
        self.current.pop();
        self.depth -= 1;
        if let Flow::Goto(label) = flow? {
            return Err(VbError::new(35, format!("Label not defined: '{label}'")));
        }
        let mut value = Value::Empty;
        if returns && let Some(v) = f.vars.remove(&p.name) {
            value = v.value;
        }
        let ends = p.params.iter().map(|q| f.vars.remove(&q.name).map_or(Value::Empty, |v| v.value));
        Ok(Called { value, params: starts.into_iter().zip(ends).collect() })
    }

    /// Declares the parameters with what they are given, and says what that was.
    fn bind_params(&mut self, f: &mut Frame<'a>, p: &'a Proc, args: Vec<CallArg>) -> Result<Vec<Value>> {
        let takes_rest = p.params.last().is_some_and(|q| q.param_array);
        let (named, positional): (Vec<CallArg>, Vec<CallArg>) = args.into_iter().partition(|a| a.name.is_some());
        if !takes_rest && positional.len() > p.params.len() {
            return Err(wrong_arguments());
        }
        if let Some(n) = named.iter().filter_map(|a| a.name.as_deref()).find(|n| !p.params.iter().any(|q| &*q.name == *n)) {
            return Err(VbError::new(448, format!("Named argument not found: '{n}'")));
        }
        let mut positional = positional.into_iter().map(|a| a.value);
        let mut starts = Vec::with_capacity(p.params.len());
        for param in &p.params {
            let ty = self.names.resolve(&param.ty);
            let value = if param.param_array {
                Value::array(VArray::from_vec(positional.by_ref().collect(), 0))
            } else {
                let given = named.iter().find(|a| a.name.as_deref() == Some(&*param.name)).map(|a| a.value.clone());
                match given.or_else(|| positional.next()).filter(|v| !matches!(v, Value::Missing)) {
                    Some(v) => self.bind(f.module, param, &ty, v)?,
                    None => self.omitted(f, param, &ty)?,
                }
            };
            starts.push(value.clone());
            let kind = if matches!(value, Value::Array(_)) && !matches!(ty, VType::Variant) { VarKind::Array } else { VarKind::Plain };
            f.vars.insert(param.name.clone(), Var { value, ty, kind });
        }
        Ok(starts)
    }

    fn bind(&mut self, module: usize, param: &Param, ty: &VType, v: Value) -> Result<Value> {
        // An object given to a Variant stays the object (`Sub Mark(cell)`: `Mark Range("A1")`).
        let v = if matches!(ty, VType::Object(_) | VType::Variant) { v } else { self.rvalue(v)? };
        if matches!(v, Value::Array(_)) || as_record(&v).is_some() {
            return Ok(if param.by_val { fresh(v) } else { v });
        }
        self.check_class(module, ty, &v)?;
        if matches!(v, Value::Object(_)) { Ok(v) } else { ops::coerce(ty, v) }
    }

    fn omitted(&mut self, f: &mut Frame<'a>, param: &Param, ty: &VType) -> Result<Value> {
        match &param.default {
            Some(e) => {
                let d = self.eval_r(f, e)?;
                ops::coerce(ty, d)
            }
            None if !param.optional => Err(VbError::new(449, "Argument not optional")),
            None if matches!(ty, VType::Variant) => Ok(Value::Missing),
            None => self.blank(f.module, ty),
        }
    }

    // ---- objects of the project's classes ----

    /// An object given to something declared as a class of the project must be one of it.
    pub(crate) fn check_class(&self, _module: usize, ty: &VType, v: &Value) -> Result<()> {
        if let (VType::Object(n), Value::Object(Some(o))) = (ty, v)
            && self.names.classes.contains_key(n)
            && !self.is_a(o, n)
        {
            return Err(VbError::type_mismatch());
        }
        Ok(())
    }

    /// `TypeOf o Is class`.
    pub(crate) fn is_a(&self, o: &Obj, class: &str) -> bool {
        class == "object"
            || o.class().to_lowercase() == class
            || (class == "control" && o.downcast::<Part>().is_some_and(|p| matches!(p.what, What::Control(_))))
            || o.downcast::<Instance>().and_then(|i| self.parsed(i.module)).is_some_and(|m| m.implements.iter().any(|n| &**n == class))
    }

    /// `New` for a class module of the project.
    pub(crate) fn instantiate(&mut self, module: usize) -> Result<Value> {
        let Some(parsed) = self.parsed(module) else {
            return Err(VbError::new(429, "ActiveX component can't create object"));
        };
        if self.memory.instances.len() >= MAX_INSTANCES {
            return Err(VbError::new(7, "Out of memory"));
        }
        self.memory.last_instance += 1;
        let id = self.memory.last_instance;
        let name = self.project.modules.get(module).map_or("", |m| &m.name);
        let me = Obj::new(Instance { id, module, name: Rc::from(name), graveyard: self.memory.graveyard.clone() });
        let mut f = self.frame(module);
        let mut vars = HashMap::new();
        for d in &parsed.decls {
            if let Decl::Var(item) = d {
                vars.insert(item.name.clone(), self.declare(&mut f, item)?);
            }
        }
        let form = self.design_of(module).map(|d| Box::new(FormState::new(d)));
        let is_form = form.is_some();
        self.memory.instances.insert(id, Living { module, vars, form, me: Rc::downgrade(&me.0) });
        if is_form {
            self.load_form(&me, id, module)?
        } else {
            self.life_event(&me, module, "class_initialize")?
        }
        Ok(Value::Object(Some(me)))
    }

    pub(crate) fn life_event(&mut self, me: &Obj, module: usize, name: &str) -> Result<()> {
        match self.parsed(module).and_then(|m| m.procs.iter().find(|p| &*p.name == name && p.params.is_empty())) {
            Some(p) => self.call_proc(module, p, Vec::new(), Some(me.clone())).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Runs the `Class_Terminate` of the objects nothing holds any more, and forgets them.
    pub(crate) fn bury(&mut self) -> Result<()> {
        loop {
            let next = self.memory.graveyard.borrow_mut().pop();
            let Some(id) = next else { return Ok(()) };
            let dead = self.memory.instances.get(&id).filter(|i| i.me.strong_count() == 0);
            let Some((module, form)) = dead.map(|i| (i.module, i.form.is_some())) else { continue };
            let name = self.project.modules.get(module).map_or("", |m| &m.name);
            let me = Obj::new(Instance { id, module, name: Rc::from(name), graveyard: self.memory.graveyard.clone() });
            let done = self.life_event(&me, module, if form { "userform_terminate" } else { "class_terminate" });
            drop(me);
            self.memory.statics.retain(|k, _| k.0 != id);
            self.memory.forms_loaded.retain(|i| *i != id);
            // What it held may be free now too: that joins the queue.
            drop(self.memory.instances.remove(&id));
            done?;
        }
    }

    /// The object a class with `VB_PredeclaredId` has under its own name.
    pub(crate) fn predeclared(&mut self, name: &str) -> Option<Result<Value>> {
        let module = *self.names.classes.get(name)?;
        if !self.parsed(module)?.predeclared && self.design_of(module).is_none() {
            return None;
        }
        if let Some(o) = self.memory.predeclared.get(&module) {
            return Some(Ok(Value::Object(Some(o.clone()))));
        }
        let made = self.instantiate(module);
        if let Ok(Value::Object(Some(o))) = &made {
            self.memory.predeclared.insert(module, o.clone());
        }
        Some(made)
    }

    /// The member `name` of an object as code outside it sees it; `""` is the default one.
    fn member_of(&self, inst: &Instance, name: &str) -> Option<Member<'a>> {
        let m = self.parsed(inst.module)?;
        let name = if name.is_empty() { m.default_member.as_deref()? } else { name };
        self.class_proc(m, name, readable)
            .map(Member::Proc)
            .or_else(|| m.shared.iter().find(|n| &***n == name).map(|n| Member::Var(n.clone())))
            .or_else(|| self.interface_proc(m, name, readable).map(Member::Proc))
    }

    fn class_proc(&self, m: &'a Module, name: &str, want: fn(ProcKind) -> bool) -> Option<&'a Proc> {
        m.procs.iter().find(|p| p.public && &*p.name == name && want(p.kind))
    }

    /// `Private Function IShape_Area()`: how a class writes the members of what it `Implements`.
    fn interface_proc(&self, m: &'a Module, name: &str, want: fn(ProcKind) -> bool) -> Option<&'a Proc> {
        m.procs.iter().find(|p| {
            want(p.kind) && p.name.strip_suffix(name).and_then(|i| i.strip_suffix('_')).is_some_and(|i| m.implements.iter().any(|n| &**n == i))
        })
    }

    fn instance_var(&mut self, id: u64, n: &Name) -> Result<Value> {
        let var = self.memory.instances.get(&id).and_then(|i| i.vars.get(n)).cloned().ok_or_else(|| VbError::no_member(n))?;
        let Some(v) = self.made(&var)? else { return Ok(var.value) };
        if let Some(var) = self.memory.instances.get_mut(&id).and_then(|i| i.vars.get_mut(n)) {
            var.value = v.clone();
        }
        Ok(v)
    }

    /// The object a variable declared `As New` gets when it is used and has none.
    pub(crate) fn made(&mut self, var: &Var) -> Result<Option<Value>> {
        match (&var.ty, &var.value) {
            (VType::Object(class), Value::Object(None)) if var.kind == VarKind::New => self.new_object(class).map(Some),
            _ => Ok(None),
        }
    }

    /// A member of one of the project's objects, for callers with the arguments at hand.
    pub(crate) fn instance_member(&mut self, obj: &Obj, inst: &Instance, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        if let Some(value) = assign {
            let set = matches!(value, Value::Object(_));
            return self.set_instance_member(obj, inst, name, args, value, set).map(|()| Value::Empty);
        }
        let Some(found) = self.member_of(inst, name) else {
            return self.form_member(obj, inst, name, args, None).unwrap_or_else(|| Err(VbError::no_member(name)));
        };
        match found {
            Member::Proc(p) if p.params.is_empty() && !args.is_empty() && p.kind != ProcKind::Sub => {
                let v = self.call_proc(inst.module, p, Vec::new(), Some(obj.clone()))?.value;
                self.index_value(v, args)
            }
            Member::Proc(p) => self.call_proc(inst.module, p, args.to_vec(), Some(obj.clone())).map(|c| c.value),
            Member::Var(n) => {
                let v = self.instance_var(inst.id, &n)?;
                if args.is_empty() { Ok(v) } else { self.index_value(v, args) }
            }
        }
    }

    /// `obj.name(args) = value`, or `Set` it.
    pub(crate) fn set_instance_member(&mut self, obj: &Obj, inst: &Instance, name: &str, args: &[CallArg], value: Value, set: bool) -> Result<()> {
        let Some(m) = self.parsed(inst.module) else { return Err(VbError::no_member(name)) };
        let name = if name.is_empty() { m.default_member.as_deref().ok_or_else(|| VbError::no_member("="))? } else { name };
        let want: fn(ProcKind) -> bool = if set { |k| k == ProcKind::PropertySet } else { |k| k == ProcKind::PropertyLet };
        if let Some(p) = self.class_proc(m, name, want).or_else(|| self.interface_proc(m, name, want)) {
            return self.call_setter(inst.module, p, args, value, Some(obj.clone()));
        }
        if let Some(n) = m.shared.iter().find(|n| &***n == name) {
            if args.is_empty() {
                let Some(held) = self.memory.instances.get(&inst.id).and_then(|i| i.vars.get(n)).cloned() else {
                    return Err(VbError::no_member(name));
                };
                self.check_class(inst.module, &held.ty, &value)?;
                if let Some(v) = held.fit(value)?
                    && let Some(var) = self.memory.instances.get_mut(&inst.id).and_then(|i| i.vars.get_mut(n))
                {
                    var.value = v;
                }
                return Ok(());
            }
            let held = self.instance_var(inst.id, n)?;
            return self.set_at(held, args, value);
        }
        // What the property returns takes it (`obj.Items(1) = x`).
        if self.class_proc(m, name, readable).is_some() && !args.is_empty() {
            let held = self.instance_member(obj, inst, name, &[], None)?;
            return self.set_at(held, args, value);
        }
        self.form_member(obj, inst, name, args, Some(value)).unwrap_or_else(|| Err(VbError::no_member(name))).map(|_| ())
    }

    /// Runs a `Property Let` or `Property Set`: the value is its last parameter.
    pub(crate) fn call_setter(&mut self, module: usize, p: &'a Proc, args: &[CallArg], value: Value, me: Option<Obj>) -> Result<()> {
        let mut argv = args.to_vec();
        // Optional parameters in between that were left out.
        while argv.iter().filter(|a| a.name.is_none()).count() + argv.iter().filter(|a| a.name.is_some()).count() + 1 < p.params.len() {
            argv.push(CallArg::positional(Value::Missing));
        }
        argv.push(CallArg::positional(value));
        self.call_proc(module, p, argv, me).map(|_| ())
    }

    /// `held(args) = value`.
    pub(crate) fn set_at(&mut self, held: Value, args: &[CallArg], value: Value) -> Result<()> {
        match held {
            Value::Array(a) => {
                let idx = self.indexes(args)?;
                put_element(&a, &idx, value)
            }
            Value::Object(Some(o)) => self.assign_member(&o, "", args, value, false),
            Value::Object(None) => Err(VbError::not_set()),
            _ => Err(VbError::subscript()),
        }
    }

    /// `RaiseEvent name(args)`: runs `variable_name` wherever a `WithEvents` variable holds this
    /// object.
    pub(crate) fn raise_event(&mut self, f: &mut Frame<'a>, name: &Name, args: &[Arg]) -> Result<()> {
        let Some(me) = f.me.clone() else { return Err(VbError::invalid_call()) };
        for (module, owner, name) in self.listeners(&me, name) {
            if let Some((p, owner)) = self.listener(module, owner, &name) {
                self.call_with(f, module, p, args, owner)?;
            }
        }
        Ok(())
    }

    /// The procedure of a listener and the object it belongs to (`None` in a document module), or
    /// nothing when a handler before it let go of that object.
    pub(crate) fn listener(&self, module: usize, owner: Listener, name: &str) -> Option<(&'a Proc, Option<Obj>)> {
        let owner = match owner {
            Some(weak) => Some(Obj(weak.upgrade()?)),
            None => None,
        };
        let p = self.parsed(module)?.procs.iter().find(|p| *p.name == *name && p.kind == ProcKind::Sub)?;
        Some((p, owner))
    }

    /// The procedures that answer to the event `name` of `me`: those of the `WithEvents` variables
    /// that hold it.
    pub(crate) fn listeners(&self, me: &Obj, name: &str) -> Vec<(usize, Listener, Name)> {
        let listens = |vars: &HashMap<Name, Var>| -> Vec<Name> {
            let mut found: Vec<Name> = vars
                .iter()
                .filter(|(_, v)| v.kind == VarKind::Events && matches!(&v.value, Value::Object(Some(o)) if o.same(me)))
                .map(|(n, _)| Rc::from(format!("{n}_{name}")))
                .collect();
            found.sort();
            found
        };
        let mut handlers: Vec<(usize, Listener, Name)> = Vec::new();
        for (mi, vars) in self.memory.modules.iter().enumerate() {
            handlers.extend(listens(vars).into_iter().map(|n| (mi, None, n)));
        }
        for i in self.memory.instances.values() {
            handlers.extend(listens(&i.vars).into_iter().map(|n| (i.module, Some(i.me.clone()), n)));
        }
        handlers.retain(|(module, _, name)| self.parsed(*module).is_some_and(|m| m.procs.iter().any(|p| p.name == *name)));
        handlers
    }

    /// The items `For Each` goes through when a class says how (`VB_UserMemId = -4`).
    pub(crate) fn enumerate_instance(&mut self, obj: &Obj, inst: &Instance) -> Result<Vec<Value>> {
        let name = self.parsed(inst.module).and_then(|m| m.enumerator.clone()).ok_or_else(|| VbError::no_member("For Each"))?;
        let Some(p) = self.parsed(inst.module).and_then(|m| m.procs.iter().find(|p| p.name == name && readable(p.kind))) else {
            return Err(VbError::no_member("For Each"));
        };
        match self.call_proc(inst.module, p, Vec::new(), Some(obj.clone()))?.value {
            Value::Object(Some(o)) if o.downcast::<Instance>().is_none() => self.enumerate(&o),
            Value::Array(a) => Ok(a.borrow().data.clone()),
            _ => Err(VbError::new(92, "For loop not initialized")),
        }
    }

    /// `Module.name(args)`: `None` when the module has nothing by that name.
    pub(crate) fn module_member(&mut self, f: &mut Frame<'a>, module: usize, name: &Name, args: &[Arg]) -> Option<Result<Value>> {
        if let Some(p) = self.parsed(module)?.procs.iter().find(|p| p.name == *name && readable(p.kind)) {
            return Some(self.call_or_index(f, module, p, args, None));
        }
        let var = self.memory.modules.get(module)?.get(name)?.clone();
        Some(self.made(&var).and_then(|made| {
            let v = match made {
                Some(v) => {
                    if let Some(var) = self.memory.modules.get_mut(module).and_then(|m| m.get_mut(name)) {
                        var.value = v.clone();
                    }
                    v
                }
                None => var.value,
            };
            if args.is_empty() { Ok(v) } else { self.at(f, v, args).map(|(v, _)| v) }
        }))
    }

    /// `CallByName(object, name, how, args…)`.
    pub(crate) fn call_by_name(&mut self, args: &[CallArg]) -> Result<Value> {
        let obj = object_of(args.first().map(|a| a.value.clone()).ok_or_else(wrong_arguments)?)?;
        let given = |i: usize| args.get(i).map(|a| a.value.clone()).ok_or_else(wrong_arguments);
        let name = self.rvalue(given(1)?)?.to_text()?.to_lowercase();
        let how = self.rvalue(given(2)?)?.to_i32()?;
        let rest = args.get(3..).unwrap_or(&[]);
        match how {
            // VbMethod, VbGet, and both.
            1..=3 => self.member(&obj, &name, rest, None),
            4 | 8 => {
                let (value, rest) = rest.split_last().ok_or_else(wrong_arguments)?;
                self.assign_member(&obj, &name, rest, value.value.clone(), how == 8).map(|()| Value::Empty)
            }
            _ => Err(VbError::invalid_call()),
        }
    }
}
