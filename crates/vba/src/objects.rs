// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a project declares itself: the records of its `Type`s and the objects of its class
//! modules. The variables of an object live in the [`Memory`](crate::memory::Memory), under the
//! object's number; the value a variable holds is only a handle to them.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::{Name, TypeDef, VType};
use crate::interp::Var;
use crate::ops;
use crate::project::{ModuleKind, Project};
use crate::value::{HostObject, Obj, Result, VArray, Value, VbError};

/// Numbers of objects nothing holds any more, waiting for their `Class_Terminate`.
pub(crate) type Graveyard = Rc<RefCell<Vec<u64>>>;

/// A variable of a `Type`: assigning one to another copies its fields.
pub(crate) struct Record {
    /// The module that declares the type, and its name.
    pub(crate) def: (usize, Name),
    display: Rc<str>,
    pub(crate) fields: RefCell<Vec<(Name, Var)>>,
}

impl Record {
    pub(crate) fn new(def: (usize, Name), display: &str, fields: Vec<(Name, Var)>) -> Record {
        Record { def, display: Rc::from(display), fields: RefCell::new(fields) }
    }

    /// Another record of the same type, with these fields.
    pub(crate) fn like(&self, fields: Vec<(Name, Var)>) -> Record {
        Record { def: self.def.clone(), display: self.display.clone(), fields: RefCell::new(fields) }
    }

    pub(crate) fn field(&self, name: &str) -> Result<Var> {
        self.fields.borrow().iter().find(|(n, _)| &**n == name).map(|(_, v)| v.clone()).ok_or_else(|| VbError::no_member(name))
    }

    /// Assigns a field.
    pub(crate) fn put(&self, name: &str, value: Value) -> Result<()> {
        let held = self.field(name)?;
        let Some(value) = held.fit(value)? else { return Ok(()) };
        if let Some((_, v)) = self.fields.borrow_mut().iter_mut().find(|(n, _)| &**n == name) {
            v.value = value;
        }
        Ok(())
    }

    /// Takes the value of every field of `other`.
    fn take(&self, other: &Record) -> Result<()> {
        if self.def != other.def {
            return Err(VbError::type_mismatch());
        }
        // Out of the way before this one is written: they may be the same record.
        let fields = other.copied();
        *self.fields.borrow_mut() = fields;
        Ok(())
    }

    fn copied(&self) -> Vec<(Name, Var)> {
        self.fields.borrow().iter().map(|(n, v)| (n.clone(), Var { value: fresh(v.value.clone()), ..v.clone() })).collect()
    }
}

impl HostObject for Record {
    fn class(&self) -> String {
        self.display.to_string()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, _other: &dyn HostObject) -> bool {
        false
    }
}

/// An object of a class module of the project.
pub(crate) struct Instance {
    pub(crate) id: u64,
    pub(crate) module: usize,
    pub(crate) name: Rc<str>,
    pub(crate) graveyard: Graveyard,
}

impl Drop for Instance {
    fn drop(&mut self) {
        if let Ok(mut g) = self.graveyard.try_borrow_mut() {
            g.push(self.id);
        }
    }
}

impl HostObject for Instance {
    fn class(&self) -> String {
        self.name.to_string()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn HostObject) -> bool {
        other.as_any().downcast_ref::<Instance>().is_some_and(|o| o.id == self.id)
    }
}

pub(crate) fn as_record(v: &Value) -> Option<&Record> {
    match v {
        Value::Object(Some(o)) => o.downcast::<Record>(),
        _ => None,
    }
}

/// `v` as an assignment without `Set` stores it: arrays and records are copied, whatever they
/// hold included.
pub(crate) fn fresh(v: Value) -> Value {
    match v {
        Value::Array(a) => {
            let mut new = Rc::try_unwrap(a).map_or_else(|shared| shared.borrow().clone(), RefCell::into_inner);
            for x in &mut new.data {
                if matches!(x, Value::Array(_)) || as_record(x).is_some() {
                    *x = fresh(std::mem::replace(x, Value::Empty));
                }
            }
            Value::array(new)
        }
        Value::Object(Some(o)) => match o.downcast::<Record>() {
            Some(r) => Value::object(r.like(r.copied())),
            None => Value::Object(Some(o)),
        },
        other => other,
    }
}

/// `value` as a place declared `ty` that holds `held` takes it. `None` when `held` is a record,
/// which has been given the fields: whoever else holds it (a `With`, a parameter) sees them.
pub(crate) fn fit(ty: &VType, held: &Value, value: Value) -> Result<Option<Value>> {
    if let Some(r) = as_record(held)
        && !matches!(ty, VType::Variant)
    {
        r.take(as_record(&value).ok_or_else(VbError::type_mismatch)?)?;
        return Ok(None);
    }
    let bytes_as_text = matches!((&value, ty), (Value::Array(a), VType::String | VType::FixedString(_)) if a.borrow().ty == VType::Byte)
        && !matches!(held, Value::Array(_));
    if bytes_as_text {
        return ops::coerce(ty, Value::string(value.to_text()?)).map(Some);
    }
    if matches!(value, Value::Array(_)) || as_record(&value).is_some() {
        return if matches!(ty, VType::Variant) || matches!(held, Value::Array(_)) { Ok(Some(fresh(value))) } else { Err(VbError::type_mismatch()) };
    }
    ops::coerce(ty, value).map(Some)
}

/// Assigns the element `idx`.
pub(crate) fn put_element(a: &Rc<RefCell<VArray>>, idx: &[i32], value: Value) -> Result<()> {
    let (held, ty) = {
        let a = a.borrow();
        (a.get(idx)?, a.ty.clone())
    };
    // Dropped before the array is borrowed again: `a(1) = a`.
    let Some(value) = fit(&ty, &held, value)? else { return Ok(()) };
    a.borrow_mut().set(idx, value)
}

/// An array assigned to one declared with elements of type `ty`.
pub(crate) fn retype(ty: &VType, a: Value) -> Result<Value> {
    if let (VType::Byte, Value::Str(s)) = (ty, &a) {
        let bytes: Vec<u8> = s.encode_utf16().flat_map(u16::to_le_bytes).collect();
        return Ok(crate::files::byte_array(&bytes));
    }
    let Value::Array(rc) = &a else { return Err(VbError::new(13, "Type mismatch: an array is expected")) };
    {
        let mut inner = rc.borrow_mut();
        inner.fixed = false;
        if inner.ty != *ty {
            if !matches!(ty, VType::Variant) {
                for x in &mut inner.data {
                    *x = ops::coerce(ty, std::mem::replace(x, Value::Empty))?;
                }
            }
            inner.ty = ty.clone();
        }
    }
    Ok(a)
}

/// The names a project gives to types.
#[derive(Default)]
pub(crate) struct Names<'a> {
    pub(crate) types: HashMap<Name, Vec<(usize, &'a TypeDef)>>,
    pub(crate) enums: HashSet<Name>,
    /// The class modules whose objects a macro makes with `New`.
    pub(crate) classes: HashMap<Name, usize>,
}

impl<'a> Names<'a> {
    /// `is_document` says whether a class module is the code behind an object of the application.
    pub(crate) fn of(project: &'a Project, mut is_document: impl FnMut(&str) -> bool) -> Names<'a> {
        let mut names = Names::default();
        for (mi, m) in project.modules.iter().enumerate() {
            let Ok(parsed) = &m.parsed else { continue };
            for t in &parsed.types {
                names.types.entry(t.name.clone()).or_default().push((mi, t));
            }
            names.enums.extend(parsed.enums.iter().cloned());
            if m.kind == ModuleKind::Class && (parsed.document != Some(true) || project.form(&m.name).is_some()) && !is_document(&m.name) {
                names.classes.insert(Rc::from(m.name.to_lowercase()), mi);
            }
        }
        names
    }

    pub(crate) fn is_class(&self, module: usize) -> bool {
        self.classes.values().any(|m| *m == module)
    }

    /// The type `name` as `module` sees it: its own comes first.
    pub(crate) fn record(&self, module: usize, name: &str) -> Option<(usize, &'a TypeDef)> {
        let all = self.types.get(name)?;
        all.iter().find(|(m, _)| *m == module).or_else(|| all.first()).copied()
    }

    /// A declared type, with the project's enumerations as what they are: Long.
    pub(crate) fn resolve(&self, ty: &VType) -> VType {
        match ty {
            VType::Object(n) if self.enums.contains(n) => VType::Long,
            other => other.clone(),
        }
    }
}

/// The object a member is asked of.
pub(crate) fn object_of(v: Value) -> Result<Obj> {
    match v {
        Value::Object(Some(o)) => Ok(o),
        Value::Object(None) => Err(VbError::not_set()),
        _ => Err(VbError::object_required()),
    }
}
