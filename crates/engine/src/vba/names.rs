// SPDX-License-Identifier: MIT OR Apache-2.0
//! Defined names for a macro: `Names` (of a workbook or a sheet), `Name` and `Range.Name`.

use std::rc::Rc;

use celdas_core::{CellRef, RangeRef, col_to_letters, quote_sheet, split_sheet};
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::json;

use super::app::object_of;
use super::host::{ExcelHost, engine_err, text_arg};
use super::objects::{RangeObj, X, XObj};

type Result<T> = std::result::Result<T, VbError>;

/// `Sheet1!$A$1:$B$2`, the way a name refers to a range.
fn absolute(sheet: &str, r: &RangeRef) -> String {
    let cell = |c: CellRef| format!("${}${}", col_to_letters(c.col), c.row + 1);
    let body = if r.is_full_cols() {
        format!("${}:${}", col_to_letters(r.start.col), col_to_letters(r.end.col))
    } else if r.is_full_rows() {
        format!("${}:${}", r.start.row + 1, r.end.row + 1)
    } else if r.is_single() {
        cell(r.start)
    } else {
        format!("{}:{}", cell(r.start), cell(r.end))
    };
    format!("{}!{body}", quote_sheet(sheet))
}

fn refers_to(r: &RangeObj) -> String {
    let areas: Vec<String> = r.areas().iter().map(|a| absolute(&r.sheet, a)).collect();
    format!("={}", areas.join(","))
}

fn no_name() -> VbError {
    VbError::app("Application-defined or object-defined error")
}

impl ExcelHost<'_> {
    /// The names of workbook `book` a macro sees, in alphabetical order: all of them, or the ones
    /// that belong to `sheet`. The names Celdas keeps its own data in are not the macro's.
    pub(super) fn name_list(&mut self, book: usize, sheet: Option<&str>) -> Result<Vec<XObj>> {
        let wb = &self.session(book)?.doc().map_err(engine_err)?.wb;
        let mut out: Vec<(String, XObj)> = Vec::new();
        for n in &wb.names {
            let owner = n.scope.and_then(|i| wb.sheet(i)).map(|s| s.name.as_str());
            if (sheet.is_some() && owner != sheet) || crate::cmd::formulas::holds_celdas_data(wb, &n.name) {
                continue;
            }
            out.push((n.name.to_lowercase(), XObj::Name(book, owner.map(Rc::from), Rc::from(n.name.as_str()))));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out.into_iter().map(|(_, x)| x).collect())
    }

    /// `Names`, or `Names("Total")`.
    pub(super) fn names_or_item(&mut self, book: usize, sheet: Option<Rc<str>>, args: &[CallArg]) -> Result<Value> {
        if args.is_empty() { Ok(X::value(XObj::Names(book, sheet))) } else { self.names_member(book, sheet, "item", args) }
    }

    pub(super) fn names_member(&mut self, book: usize, sheet: Option<Rc<str>>, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(i32::try_from(self.name_list(book, sheet.as_deref())?.len()).unwrap_or(i32::MAX))),
            "" | "item" => {
                let list = self.name_list(book, sheet.as_deref())?;
                match arg(args, 0, "index").ok_or_else(VbError::invalid_call)? {
                    Value::Str(s) => {
                        let (owner, wanted) = split_sheet(s);
                        let owner = owner.map(|o| self.canonical_sheet(book, &o)).transpose()?;
                        let fits = |x: &&XObj, scope: Option<&Rc<str>>| matches!(x, XObj::Name(_, o, n) if super::host::same_name(n, wanted) && o.as_ref() == scope);
                        // Without a sheet, the workbook's name comes before a sheet's.
                        let found = match (&owner, &sheet) {
                            (Some(o), _) | (None, Some(o)) => list.iter().find(|x| fits(x, Some(o))),
                            (None, None) => list
                                .iter()
                                .find(|x| fits(x, None))
                                .or_else(|| list.iter().find(|x| matches!(x, XObj::Name(_, _, n) if super::host::same_name(n, wanted)))),
                        };
                        found.cloned().map(X::value).ok_or_else(no_name)
                    }
                    v => {
                        let i = usize::try_from(v.to_i32()?).ok().and_then(|i| i.checked_sub(1)).ok_or_else(no_name)?;
                        list.get(i).cloned().map(X::value).ok_or_else(no_name)
                    }
                }
            }
            "add" => self.add_name(book, sheet, args),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `Names.Add(Name, RefersTo, Visible, …, RefersToR1C1)`.
    fn add_name(&mut self, book: usize, sheet: Option<Rc<str>>, args: &[CallArg]) -> Result<Value> {
        let text = text_arg(args, 0, "name")?.ok_or_else(VbError::invalid_call)?;
        let hidden = !arg(args, 2, "visible").map(Value::to_bool).transpose()?.unwrap_or(true);
        let refers = match (arg(args, 1, "refersto"), arg(args, 7, "referstolocal"), arg(args, 9, "referstor1c1")) {
            (Some(v), ..) | (None, Some(v), _) => self.name_formula(v)?,
            (None, None, Some(v)) => {
                let at = self.session(book)?.doc().map_err(engine_err)?.selection.active;
                super::r1c1::to_a1(&self.name_formula(v)?, at)?
            }
            _ => return Err(VbError::invalid_call()),
        };
        self.define(book, sheet, &text, &refers, hidden)
    }

    /// Defines `text` (a name, or `Sheet1!Name` for one of a sheet) as the formula `refers`.
    fn define(&mut self, book: usize, sheet: Option<Rc<str>>, text: &str, refers: &str, hidden: bool) -> Result<Value> {
        let (owner, name) = split_sheet(text.trim());
        let owner = match owner {
            Some(o) => Some(self.canonical_sheet(book, &o)?),
            None => sheet,
        };
        let mut p = json!({"name": name, "refersTo": refers, "hidden": hidden});
        if let Some(o) = &owner {
            p["scope"] = json!(&**o);
        }
        self.run(book, "formulas.defineName", p)?;
        Ok(X::value(XObj::Name(book, owner, Rc::from(name))))
    }

    /// What a name is given to refer to: a range, a formula (`"=Sheet1!$A$1"`), or a constant. Text
    /// without `=` is a text constant, as in Excel.
    fn name_formula(&self, v: &Value) -> Result<String> {
        if let Some(XObj::Range(r)) = object_of(v) {
            return Ok(refers_to(&r));
        }
        Ok(match v {
            Value::Str(s) if s.starts_with('=') => s.to_string(),
            Value::Str(s) => format!("=\"{}\"", s.replace('"', "\"\"")),
            Value::Bool(b) => if *b { "=TRUE" } else { "=FALSE" }.into(),
            Value::Object(_) | Value::Array(_) => return Err(VbError::type_mismatch()),
            other => format!("={}", celdas_vba::value::number_text(other.to_f64()?, 15)),
        })
    }

    pub(super) fn name_member(&mut self, book: usize, sheet: Option<Rc<str>>, defined: &str, name: &str, assign: Option<Value>) -> Result<Value> {
        let (formula, hidden, comment) = {
            let wb = &self.session(book)?.doc().map_err(engine_err)?.wb;
            let scope = match &sheet {
                Some(s) => Some(wb.sheet_index(s).ok_or_else(no_name)?),
                None => None,
            };
            let n = wb.names.iter().find(|n| n.scope == scope && super::host::same_name(&n.name, defined)).ok_or_else(no_name)?;
            (format!("={}", n.formula.trim_start_matches('=')), n.hidden, n.comment.clone())
        };
        let scope = sheet.as_deref().unwrap_or("Workbook").to_string();
        match (name, assign) {
            ("name" | "namelocal", None) => {
                Ok(Value::string(sheet.as_ref().map_or_else(|| defined.to_string(), |s| format!("{}!{defined}", quote_sheet(s)))))
            }
            ("name" | "namelocal", Some(v)) => {
                let to = v.to_text()?;
                let p = json!({"name": split_sheet(&to).1, "refersTo": formula, "scope": scope, "comment": comment, "hidden": hidden, "oldName": defined, "oldScope": scope});
                self.run(book, "formulas.defineName", p)?;
                Ok(Value::Empty)
            }
            ("" | "refersto" | "referstolocal" | "value", None) => Ok(Value::string(formula)),
            ("" | "refersto" | "referstolocal" | "value", Some(v)) => {
                let refers = self.name_formula(&v)?;
                let p = json!({"name": defined, "refersTo": refers, "scope": scope, "comment": comment, "hidden": hidden});
                self.run(book, "formulas.defineName", p)?;
                Ok(Value::Empty)
            }
            ("referstorange", None) => {
                let from = match &sheet {
                    Some(s) => s.clone(),
                    None => self.active_sheet_name(book)?,
                };
                let r = self.reference(book, &from, formula.trim_start_matches('='))?.ok_or_else(no_name)?;
                Ok(X::value(XObj::Range(r)))
            }
            ("visible", None) => Ok(Value::Bool(!hidden)),
            ("comment", None) => Ok(Value::string(comment)),
            ("visible" | "comment", Some(v)) => {
                let (hidden, comment) = if name == "visible" { (!v.to_bool()?, comment) } else { (hidden, v.to_text()?) };
                let p = json!({"name": defined, "refersTo": formula, "scope": scope, "comment": comment, "hidden": hidden});
                self.run(book, "formulas.defineName", p)?;
                Ok(Value::Empty)
            }
            ("delete", None) => {
                self.run(book, "formulas.deleteName", json!({"name": defined, "scope": scope}))?;
                Ok(Value::Empty)
            }
            ("parent", None) => Ok(X::value(match sheet {
                Some(s) => XObj::Sheet(book, s),
                None => XObj::Workbook(book),
            })),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `Range.Name`: setting it names the range; reading it finds the name that refers to it.
    pub(super) fn range_name(&mut self, r: &RangeObj, assign: Option<Value>) -> Result<Value> {
        if let Some(v) = assign {
            self.define(r.book, None, &v.to_text()?, &refers_to(r), false)?;
            return Ok(Value::Empty);
        }
        for x in self.name_list(r.book, None)? {
            let XObj::Name(b, s, n) = &x else { continue };
            let found = self.name_member(*b, s.clone(), n, "referstorange", None);
            if let Ok(v) = found
                && let Some(XObj::Range(o)) = object_of(&v)
                && o.sheet == r.sheet
                && o.areas() == r.areas()
            {
                return Ok(X::value(x));
            }
        }
        Err(no_name())
    }
}
