// SPDX-License-Identifier: MIT OR Apache-2.0
//! `VBScript.RegExp` and what it finds: the matches, a match and its submatches.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::host::{CallArg, arg};
use crate::regexp::{Flags, Groups, PatternError, Regex, expand};
use crate::value::{HostObject, Obj, Result, Value, VbError};

/// Most matches one `Execute` returns.
const MAX_MATCHES: usize = 2_000_000;

/// `RegExp`: a pattern with its three switches, all off at first.
#[derive(Default)]
pub struct RegExp {
    pattern: RefCell<String>,
    global: Cell<bool>,
    ignore_case: Cell<bool>,
    multiline: Cell<bool>,
    /// The pattern as last compiled, kept until something about it changes.
    compiled: RefCell<Option<Rc<Regex>>>,
}

impl RegExp {
    /// Another object with the same pattern and switches.
    pub(crate) fn copy(&self) -> RegExp {
        RegExp {
            pattern: self.pattern.clone(),
            global: self.global.clone(),
            ignore_case: self.ignore_case.clone(),
            multiline: self.multiline.clone(),
            compiled: self.compiled.clone(),
        }
    }
}

/// One match: what it is, where, and its groups (`Empty` for one that took no part).
#[derive(Debug)]
struct Match {
    value: Rc<str>,
    index: usize,
    length: usize,
    groups: Rc<[Value]>,
}

struct MatchObject(Rc<Match>);
struct Matches(Vec<Rc<Match>>);
struct SubMatches(Rc<[Value]>);

macro_rules! object {
    ($t:ty, $name:literal) => {
        impl HostObject for $t {
            fn class(&self) -> String {
                $name.into()
            }
            fn as_any(&self) -> &dyn Any {
                self
            }
            fn same(&self, _other: &dyn HostObject) -> bool {
                false
            }
        }
    };
}
object!(RegExp, "IRegExp2");
object!(MatchObject, "IMatch2");
object!(Matches, "IMatchCollection2");
object!(SubMatches, "ISubMatches");

fn pattern_error(PatternError(number, text): PatternError) -> VbError {
    VbError::new(number, text)
}

impl RegExp {
    fn regex(&self) -> Result<Rc<Regex>> {
        if let Some(r) = &*self.compiled.borrow() {
            return Ok(r.clone());
        }
        let flags = Flags { ignore_case: self.ignore_case.get(), multiline: self.multiline.get() };
        let r = Rc::new(Regex::new(&self.pattern.borrow(), flags).map_err(pattern_error)?);
        *self.compiled.borrow_mut() = Some(r.clone());
        Ok(r)
    }

    /// Every match in `text`, or only the first when `Global` is off.
    fn all(&self, text: &[char]) -> Result<Vec<Groups>> {
        let regex = self.regex()?;
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(g) = regex.find(text, from).map_err(pattern_error)? {
            let (start, end) = g.first().copied().flatten().unwrap_or((from, from));
            out.push(g);
            if !self.global.get() || end >= text.len() && start == end {
                break;
            }
            if out.len() >= MAX_MATCHES {
                return Err(VbError::new(7, "Out of memory"));
            }
            // After a match of nothing the search goes on one character later.
            from = if start == end { end + 1 } else { end };
        }
        Ok(out)
    }

    fn switch(&self, which: &Cell<bool>, assign: Option<&Value>) -> Result<Value> {
        let Some(v) = assign else { return Ok(Value::Bool(which.get())) };
        which.set(v.to_bool()?);
        *self.compiled.borrow_mut() = None;
        Ok(Value::Empty)
    }

    fn member(&self, name: &str, args: &[CallArg], assign: Option<&Value>) -> Result<Value> {
        let text = || -> Result<Vec<char>> {
            Ok(arg(args, 0, "string").or(arg(args, 0, "sourcestring")).ok_or_else(VbError::invalid_call)?.to_text()?.chars().collect())
        };
        match name {
            "pattern" => match assign {
                None => Ok(Value::string(self.pattern.borrow().clone())),
                Some(v) => {
                    *self.pattern.borrow_mut() = v.to_text()?;
                    *self.compiled.borrow_mut() = None;
                    Ok(Value::Empty)
                }
            },
            "global" => self.switch(&self.global, assign),
            "ignorecase" => self.switch(&self.ignore_case, assign),
            "multiline" => self.switch(&self.multiline, assign),
            "test" => Ok(Value::Bool(self.regex()?.find(&text()?, 0).map_err(pattern_error)?.is_some())),
            "execute" => {
                let text = text()?;
                let piece = |(a, b): (usize, usize)| text.get(a..b).unwrap_or(&[]).iter().collect::<String>();
                let found = self.all(&text)?;
                Ok(Value::object(Matches(
                    found
                        .into_iter()
                        .map(|g| {
                            let (start, end) = g.first().copied().flatten().unwrap_or((0, 0));
                            let groups = g.iter().skip(1).map(|r| r.map_or(Value::Empty, |r| Value::string(piece(r)))).collect();
                            Rc::new(Match { value: piece((start, end)).into(), index: start, length: end - start, groups })
                        })
                        .collect(),
                )))
            }
            "replace" => {
                let text = text()?;
                let with = arg(args, 1, "replacevar").or(arg(args, 1, "replacestring")).ok_or_else(VbError::invalid_call)?.to_text()?;
                let mut out = String::new();
                let mut at = 0;
                for g in self.all(&text)? {
                    let (start, end) = g.first().copied().flatten().unwrap_or((at, at));
                    out.extend(text.get(at..start).unwrap_or(&[]));
                    expand(&with, &text, &g, &mut out);
                    at = end;
                }
                out.extend(text.get(at..).unwrap_or(&[]));
                Ok(Value::string(out))
            }
            other => Err(VbError::no_member(other)),
        }
    }
}

fn long(n: usize) -> Value {
    Value::Long(i32::try_from(n).unwrap_or(i32::MAX))
}

/// The position an index names in a list that starts at 0.
fn at(args: &[CallArg]) -> Result<usize> {
    let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
    usize::try_from(i).map_err(|_| VbError::invalid_call())
}

/// A member of one of the objects of this module; `None` for any other object.
pub fn member(obj: &Obj, name: &str, args: &[CallArg], assign: Option<&Value>) -> Option<Result<Value>> {
    if let Some(r) = obj.downcast::<RegExp>() {
        return Some(r.member(name, args, assign));
    }
    if let Some(m) = obj.downcast::<Matches>() {
        return Some(match name {
            "count" => Ok(long(m.0.len())),
            "" | "item" => at(args).and_then(|i| m.0.get(i).map(|m| Value::object(MatchObject(m.clone()))).ok_or_else(VbError::invalid_call)),
            other => Err(VbError::no_member(other)),
        });
    }
    if let Some(MatchObject(m)) = obj.downcast::<MatchObject>() {
        return Some(match name {
            "" | "value" => Ok(Value::str(&m.value)),
            "firstindex" => Ok(long(m.index)),
            "length" => Ok(long(m.length)),
            "submatches" if args.is_empty() => Ok(Value::object(SubMatches(m.groups.clone()))),
            "submatches" => at(args).and_then(|i| m.groups.get(i).cloned().ok_or_else(VbError::invalid_call)),
            other => Err(VbError::no_member(other)),
        });
    }
    let s = obj.downcast::<SubMatches>()?;
    Some(match name {
        "count" => Ok(long(s.0.len())),
        "" | "item" => at(args).and_then(|i| s.0.get(i).cloned().ok_or_else(VbError::invalid_call)),
        other => Err(VbError::no_member(other)),
    })
}

/// What `For Each` visits in one of the lists of this module.
pub fn items(obj: &Obj) -> Option<Vec<Value>> {
    if let Some(m) = obj.downcast::<Matches>() {
        return Some(m.0.iter().map(|m| Value::object(MatchObject(m.clone()))).collect());
    }
    obj.downcast::<SubMatches>().map(|s| s.0.to_vec())
}

/// Whether the object stands for itself where a value is expected: all but a match, which is its text.
pub fn has_no_value(obj: &Obj) -> bool {
    obj.downcast::<RegExp>().is_some() || obj.downcast::<Matches>().is_some() || obj.downcast::<SubMatches>().is_some()
}
