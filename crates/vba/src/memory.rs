// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a VBA project remembers between one macro and the next: its module-level variables, the
//! `Static` ones of its procedures and where `Rnd` got to. A run starts from a [`Memory`] and
//! leaves it as it ended; `End`, or an error nobody handled, forgets everything, as in Excel.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};

use crate::ast::Name;
use crate::forms::FormState;
use crate::interp::{Var, VarKind};
use crate::native::{Collection, Dictionary};
use crate::objects::{Graveyard, Instance, Record};
use crate::regexp_objects::RegExp;
use crate::value::{HostObject, Obj, VArray, Value};

/// How deep a copy follows collections inside collections; what is deeper stays shared.
const MAX_COPY_DEPTH: usize = 200;

/// The variables of a project that outlive a run.
pub struct Memory {
    /// The module-level variables and constants of each module, by the module's place in the project.
    pub(crate) modules: Vec<HashMap<Name, Var>>,
    /// Which module a public name belongs to.
    pub(crate) public: HashMap<Name, usize>,
    /// `Static` variables: the object they belong to (0 for none), the module, the procedure and
    /// the variable.
    pub(crate) statics: HashMap<(u64, usize, Name, Name), Var>,
    /// The objects of the project's classes that are alive, by number.
    pub(crate) instances: BTreeMap<u64, Living>,
    pub(crate) last_instance: u64,
    pub(crate) graveyard: Graveyard,
    /// The object a class with `VB_PredeclaredId` has under its own name.
    pub(crate) predeclared: HashMap<usize, Obj>,
    /// The forms loaded, by the number of their object, in the order of `UserForms`.
    pub(crate) forms_loaded: Vec<u64>,
    pub(crate) rng: u64,
    pub(crate) last_rnd: f64,
    pub(crate) ready: bool,
}

/// An object of a class of the project.
pub(crate) struct Living {
    pub(crate) module: usize,
    pub(crate) vars: HashMap<Name, Var>,
    /// The controls, when it is a form.
    pub(crate) form: Option<Box<FormState>>,
    /// The object itself, without keeping it alive.
    pub(crate) me: Weak<dyn HostObject>,
}

impl Default for Memory {
    fn default() -> Memory {
        Memory {
            modules: Vec::new(),
            public: HashMap::new(),
            statics: HashMap::new(),
            instances: BTreeMap::new(),
            last_instance: 0,
            graveyard: Graveyard::default(),
            predeclared: HashMap::new(),
            forms_loaded: Vec::new(),
            rng: 0x2545_F491_4F6C_DD1D,
            last_rnd: 0.5,
            ready: false,
        }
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
        self.statics.retain(|(_, m, ..), _| *m < n);
    }

    /// Whether a `WithEvents` variable holds this object of the host.
    pub fn listens_to(&self, source: &Obj) -> bool {
        self.modules
            .iter()
            .chain(self.instances.values().map(|i| &i.vars))
            .flat_map(HashMap::values)
            .any(|v| v.kind == VarKind::Events && matches!(&v.value, Value::Object(Some(o)) if o.same(source)))
    }

    /// A copy that shares no array, collection or dictionary with this one, so a run that is
    /// taken back leaves the original as it was. Two variables that hold the same collection
    /// hold the same copy.
    pub fn snapshot(&self) -> Memory {
        let graveyard = Graveyard::default();
        let mut c = Copier { seen: HashMap::new(), graveyard: graveyard.clone() };
        let modules = self.modules.iter().map(|m| c.vars(m)).collect();
        let statics = self.statics.iter().map(|(k, v)| (k.clone(), c.var(v))).collect();
        let predeclared = self.predeclared.iter().filter_map(|(m, o)| Some((*m, as_object(c.object(o, 0))?))).collect();
        let mut instances = BTreeMap::new();
        for (id, i) in &self.instances {
            let Some(me) = i.me.upgrade() else { continue };
            let Some(me) = as_object(c.object(&Obj(me), 0)) else { continue };
            instances.insert(*id, Living { module: i.module, vars: c.vars(&i.vars), form: i.form.clone(), me: Rc::downgrade(&me.0) });
        }
        Memory {
            modules,
            statics,
            instances,
            predeclared,
            graveyard,
            forms_loaded: self.forms_loaded.clone(),
            public: self.public.clone(),
            last_instance: self.last_instance,
            rng: self.rng,
            last_rnd: self.last_rnd,
            ready: self.ready,
        }
    }
}

fn as_object(v: Value) -> Option<Obj> {
    match v {
        Value::Object(o) => o,
        _ => None,
    }
}

/// Copies values, each shared one once.
struct Copier {
    seen: HashMap<usize, Value>,
    graveyard: Graveyard,
}

impl Copier {
    fn vars(&mut self, vars: &HashMap<Name, Var>) -> HashMap<Name, Var> {
        vars.iter().map(|(n, v)| (n.clone(), self.var(v))).collect()
    }

    fn var(&mut self, v: &Var) -> Var {
        self.inner(v, 0)
    }

    fn inner(&mut self, v: &Var, depth: usize) -> Var {
        Var { value: self.value(&v.value, depth), ty: v.ty.clone(), kind: v.kind }
    }

    fn value(&mut self, v: &Value, depth: usize) -> Value {
        if depth > MAX_COPY_DEPTH {
            return v.clone();
        }
        match v {
            Value::Array(a) => {
                let key = Rc::as_ptr(a).cast::<()>() as usize;
                if let Some(done) = self.seen.get(&key) {
                    return done.clone();
                }
                let a = a.borrow();
                let new = Rc::new(RefCell::new(VArray { bounds: a.bounds.clone(), data: Vec::new(), ty: a.ty.clone(), fixed: a.fixed }));
                self.seen.insert(key, Value::Array(new.clone()));
                let data = a.data.iter().map(|x| self.value(x, depth + 1)).collect();
                new.borrow_mut().data = data;
                Value::Array(new)
            }
            Value::Object(Some(o)) => self.object(o, depth),
            other => other.clone(),
        }
    }

    fn object(&mut self, o: &Obj, depth: usize) -> Value {
        let key = Rc::as_ptr(&o.0).cast::<()>() as usize;
        if let Some(done) = self.seen.get(&key) {
            return done.clone();
        }
        if let Some(c) = o.downcast::<Collection>() {
            let new = Obj::new(Collection::default());
            self.seen.insert(key, Value::Object(Some(new.clone())));
            if let Some(n) = new.downcast::<Collection>() {
                c.copy_into(n, |v| self.value(v, depth + 1));
            }
            return Value::Object(Some(new));
        }
        if let Some(d) = o.downcast::<Dictionary>() {
            let new = Obj::new(Dictionary::default());
            self.seen.insert(key, Value::Object(Some(new.clone())));
            if let Some(n) = new.downcast::<Dictionary>() {
                d.copy_into(n, |v| self.value(v, depth + 1));
            }
            return Value::Object(Some(new));
        }
        if let Some(r) = o.downcast::<Record>() {
            let new = Obj::new(r.like(Vec::new()));
            self.seen.insert(key, Value::Object(Some(new.clone())));
            let fields = r.fields.borrow().iter().map(|(n, v)| (n.clone(), self.inner(v, depth + 1))).collect();
            if let Some(n) = new.downcast::<Record>() {
                *n.fields.borrow_mut() = fields;
            }
            return Value::Object(Some(new));
        }
        let new = if let Some(i) = o.downcast::<Instance>() {
            Value::object(Instance { id: i.id, module: i.module, name: i.name.clone(), graveyard: self.graveyard.clone() })
        } else if let Some(r) = o.downcast::<RegExp>() {
            Value::object(r.copy())
        } else {
            // The application's objects only name what they stand for.
            Value::Object(Some(o.clone()))
        };
        self.seen.insert(key, new.clone());
        new
    }
}
