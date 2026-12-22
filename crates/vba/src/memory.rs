// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a VBA project remembers between one macro and the next: its module-level variables, the
//! `Static` ones of its procedures and where `Rnd` got to. A run starts from a [`Memory`] and
//! leaves it as it ended; `End`, or an error nobody handled, forgets everything, as in Excel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::ast::Name;
use crate::interp::Var;
use crate::native::{Collection, Dictionary};
use crate::regexp_objects::RegExp;
use crate::value::{Obj, VArray, Value};

/// How deep a copy follows collections inside collections; what is deeper stays shared.
const MAX_COPY_DEPTH: usize = 200;

/// The variables of a project that outlive a run.
pub struct Memory {
    /// The module-level variables and constants of each module, by the module's place in the project.
    pub(crate) modules: Vec<HashMap<Name, Var>>,
    /// Which module a public name belongs to.
    pub(crate) public: HashMap<Name, usize>,
    /// `Static` variables: the module, the procedure and the variable.
    pub(crate) statics: HashMap<(usize, Name, Name), Var>,
    pub(crate) rng: u64,
    pub(crate) last_rnd: f64,
    pub(crate) ready: bool,
}

impl Default for Memory {
    fn default() -> Memory {
        Memory { modules: Vec::new(), public: HashMap::new(), statics: HashMap::new(), rng: 0x2545_F491_4F6C_DD1D, last_rnd: 0.5, ready: false }
    }
}

impl Memory {
    /// The module whose variable `name` is, seen from `module`: its own come first, then the
    /// public ones of the others.
    pub(crate) fn owner(&self, module: usize, name: &Name) -> Option<usize> {
        if self.modules.get(module).is_some_and(|m| m.contains_key(name)) {
            return Some(module);
        }
        self.public.get(name).copied()
    }

    pub(crate) fn get(&self, module: usize, name: &Name) -> Option<&Var> {
        self.modules.get(self.owner(module, name)?)?.get(name)
    }

    pub(crate) fn get_mut(&mut self, module: usize, name: &Name) -> Option<&mut Var> {
        let owner = self.owner(module, name)?;
        self.modules.get_mut(owner)?.get_mut(name)
    }

    /// Forgets the modules after the first `n`: one that was only there for a run (the Immediate
    /// window's own).
    pub fn keep_modules(&mut self, n: usize) {
        self.modules.truncate(n);
        self.public.retain(|_, m| *m < n);
        self.statics.retain(|(m, ..), _| *m < n);
    }

    /// A copy that shares no array, collection or dictionary with this one, so a run that is
    /// taken back leaves the original as it was. Two variables that hold the same collection
    /// hold the same copy.
    pub fn snapshot(&self) -> Memory {
        let mut seen = HashMap::new();
        let mut var = |v: &Var| Var { value: copy(&v.value, &mut seen, 0), ty: v.ty.clone() };
        Memory {
            modules: self.modules.iter().map(|m| m.iter().map(|(n, v)| (n.clone(), var(v))).collect()).collect(),
            statics: self.statics.iter().map(|(k, v)| (k.clone(), var(v))).collect(),
            public: self.public.clone(),
            ..*self
        }
    }
}

fn copy(v: &Value, seen: &mut HashMap<usize, Value>, depth: usize) -> Value {
    if depth > MAX_COPY_DEPTH {
        return v.clone();
    }
    match v {
        Value::Array(a) => {
            let key = Rc::as_ptr(a).cast::<()>() as usize;
            if let Some(done) = seen.get(&key) {
                return done.clone();
            }
            let new = Rc::new(RefCell::new(VArray { bounds: a.borrow().bounds.clone(), data: Vec::new() }));
            seen.insert(key, Value::Array(new.clone()));
            let data = a.borrow().data.iter().map(|x| copy(x, seen, depth + 1)).collect();
            new.borrow_mut().data = data;
            Value::Array(new)
        }
        Value::Object(Some(o)) => copy_object(o, seen, depth),
        other => other.clone(),
    }
}

fn copy_object(o: &Obj, seen: &mut HashMap<usize, Value>, depth: usize) -> Value {
    let key = Rc::as_ptr(&o.0).cast::<()>() as usize;
    if let Some(done) = seen.get(&key) {
        return done.clone();
    }
    if let Some(c) = o.downcast::<Collection>() {
        let new = Obj::new(Collection::default());
        seen.insert(key, Value::Object(Some(new.clone())));
        if let Some(n) = new.downcast::<Collection>() {
            c.copy_into(n, |v| copy(v, seen, depth + 1));
        }
        return Value::Object(Some(new));
    }
    if let Some(d) = o.downcast::<Dictionary>() {
        let new = Obj::new(Dictionary::default());
        seen.insert(key, Value::Object(Some(new.clone())));
        if let Some(n) = new.downcast::<Dictionary>() {
            d.copy_into(n, |v| copy(v, seen, depth + 1));
        }
        return Value::Object(Some(new));
    }
    let new = match o.downcast::<RegExp>() {
        Some(r) => Value::object(r.copy()),
        // The application's objects only name what they stand for.
        None => Value::Object(Some(o.clone())),
    };
    seen.insert(key, new.clone());
    new
}
