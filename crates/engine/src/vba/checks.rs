// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Range.Validation` and `Range.GoalSeek`.

use celdas_core::RangeRef;
use celdas_model::{CfOperator, ErrorStyle, Validation, ValidationKind};
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::json;

use super::app::object_of;
use super::host::ExcelHost;
use super::objects::{RangeObj, X, XObj};
use super::rules::{formula_text, operator, operator_number};
use crate::cmd::data::{list_source, move_rule_formula, remove_validation_cells};

type Result<T> = std::result::Result<T, VbError>;

/// `XlDVType`, from 0.
const KINDS: [ValidationKind; 8] = [
    ValidationKind::Any,
    ValidationKind::Whole,
    ValidationKind::Decimal,
    ValidationKind::List,
    ValidationKind::Date,
    ValidationKind::Time,
    ValidationKind::TextLength,
    ValidationKind::Custom,
];

/// `XlDVAlertStyle`, from 1.
const ALERTS: [ErrorStyle; 3] = [ErrorStyle::Stop, ErrorStyle::Warning, ErrorStyle::Information];

/// What Excel says of a cell without a rule, or of a rule it can't make.
fn no_rule() -> VbError {
    VbError::app("Application-defined or object-defined error")
}

/// The rule of `Add` and `Modify`: Type, AlertStyle, Operator, Formula1, Formula2. What `old` says
/// stays where the call says nothing.
fn described(args: &[CallArg], old: Option<Validation>) -> Result<Validation> {
    let modify = old.is_some();
    let mut dv = old.unwrap_or_default();
    match arg(args, 0, "type") {
        Some(t) => dv.kind = usize::try_from(t.to_i32()?).ok().and_then(|n| KINDS.get(n)).copied().ok_or_else(no_rule)?,
        None if modify => {}
        None => return Err(VbError::invalid_call()),
    }
    if let Some(v) = arg(args, 1, "alertstyle") {
        let n = usize::try_from(v.to_i32()?).ok().and_then(|n| n.checked_sub(1));
        dv.error_style = n.and_then(|n| ALERTS.get(n)).copied().ok_or_else(no_rule)?;
    }
    if let Some(op) = operator(arg(args, 2, "operator"))? {
        dv.op = op;
    }
    let clean = |f: String, kind| if kind == ValidationKind::List { list_source(&f) } else { f.trim_start_matches('=').to_string() };
    if let Some(f) = formula_text(arg(args, 3, "formula1"))? {
        dv.f1 = clean(f, dv.kind);
    }
    if let Some(f) = formula_text(arg(args, 4, "formula2"))? {
        dv.f2 = Some(clean(f, ValidationKind::Any));
    }
    let compares = !matches!(dv.kind, ValidationKind::Any | ValidationKind::List | ValidationKind::Custom);
    let two = compares && matches!(dv.op, CfOperator::Between | CfOperator::NotBetween);
    if dv.kind != ValidationKind::Any && dv.f1.trim().is_empty() || two && dv.f2.is_none() {
        return Err(no_rule());
    }
    if !two {
        dv.f2 = None;
    }
    Ok(dv)
}

impl ExcelHost<'_> {
    /// The rule of the first cell of `r`, its formulas written for that cell.
    fn check_of(&mut self, r: &RangeObj) -> Result<Option<Validation>> {
        self.flush()?;
        let at = r.r.start;
        self.with_sheet(r.book, &r.sheet, |sh, _| {
            let mut dv = sh.validations.iter().find(|d| d.ranges.iter().any(|x| x.contains(at)))?.clone();
            let from = RangeRef::top_left(&dv.ranges)?;
            dv.f1 = move_rule_formula(&dv.f1, from, at);
            dv.f2 = dv.f2.map(|f| move_rule_formula(&f, from, at));
            Some(dv)
        })
    }

    /// Gives the cells of `r` the rule `dv`, its formulas written for `base`.
    fn put_check(&mut self, r: &RangeObj, mut dv: Validation, base: celdas_core::CellRef) -> Result<()> {
        dv.ranges = r.areas();
        if let Some(first) = RangeRef::top_left(&dv.ranges) {
            dv.f1 = move_rule_formula(&dv.f1, base, first);
            dv.f2 = dv.f2.map(|f| move_rule_formula(&f, base, first));
        }
        self.edit_sheet(r.book, &r.sheet, |sh, _| {
            remove_validation_cells(&mut sh.validations, &dv.ranges);
            sh.validations.push(dv);
            Ok(())
        })
    }

    pub(super) fn validation_member(&mut self, r: &RangeObj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "add" => {
                let areas = r.areas();
                self.flush()?;
                if self.with_sheet(r.book, &r.sheet, |sh, _| {
                    sh.validations.iter().any(|d| d.ranges.iter().any(|x| areas.iter().any(|a| a.intersects(x))))
                })? {
                    // Excel wants the old rule deleted first.
                    return Err(no_rule());
                }
                let dv = described(args, None)?;
                let base = self.formula_base()?;
                return self.put_check(r, dv, base).map(|()| Value::Empty);
            }
            "modify" => {
                let base = self.formula_base()?;
                let mut old = self.check_of(r)?.ok_or_else(no_rule)?;
                old.f1 = move_rule_formula(&old.f1, r.r.start, base);
                old.f2 = old.f2.map(|f| move_rule_formula(&f, r.r.start, base));
                let dv = described(args, Some(old))?;
                return self.put_check(r, dv, base).map(|()| Value::Empty);
            }
            "delete" => {
                let areas = r.areas();
                self.edit_sheet(r.book, &r.sheet, |sh, _| {
                    remove_validation_cells(&mut sh.validations, &areas);
                    Ok(())
                })?;
                return Ok(Value::Empty);
            }
            "parent" => return Ok(X::value(XObj::Range(r.clone()))),
            "value" if assign.is_none() => {
                // Whether every cell holds what its rule allows.
                for a in r.areas() {
                    let ok = self.with_sheet(r.book, &r.sheet, |sh, _| a.intersection(&sh.used_range().unwrap_or_default()))?;
                    for c in ok.iter().flat_map(RangeRef::iter).take(100_000) {
                        let text = self.with_sheet(r.book, &r.sheet, |sh, _| sh.value(c).canonical_text())?;
                        let answer = self.run(r.book, "data.validate", json!({"sheet": &*r.sheet, "cell": c.a1(), "input": text}))?;
                        if answer["ok"] == json!(false) {
                            return Ok(Value::Bool(false));
                        }
                    }
                }
                return Ok(Value::Bool(true));
            }
            _ => {}
        }
        let mut dv = self.check_of(r)?.ok_or_else(no_rule)?;
        let Some(v) = assign else {
            let base = self.formula_base()?;
            let moved = |f: &str| {
                let f = move_rule_formula(f, r.r.start, base);
                // A list and a number are told as they were typed.
                match f.strip_prefix('"').and_then(|x| x.strip_suffix('"')).filter(|_| dv.kind == ValidationKind::List) {
                    Some(list) => list.replace("\"\"", "\""),
                    None if celdas_core::parse::parse_canonical_number(&f).is_some() => f,
                    None => format!("={f}"),
                }
            };
            return Ok(match name {
                "type" => Value::Long(KINDS.iter().position(|k| *k == dv.kind).unwrap_or(0) as i32),
                "alertstyle" => Value::Long(ALERTS.iter().position(|k| *k == dv.error_style).map_or(1, |i| i as i32 + 1)),
                "operator" => Value::Long(operator_number(dv.op)),
                "formula1" => Value::string(if dv.f1.is_empty() { String::new() } else { moved(&dv.f1) }),
                "formula2" => Value::string(dv.f2.as_deref().map(moved).unwrap_or_default()),
                "ignoreblank" => Value::Bool(dv.allow_blank),
                "incelldropdown" => Value::Bool(dv.in_cell_dropdown),
                "inputtitle" => Value::string(dv.input_title),
                "inputmessage" => Value::string(dv.input_message),
                "errortitle" => Value::string(dv.error_title),
                "errormessage" => Value::string(dv.error_message),
                "showinput" => Value::Bool(dv.show_input),
                "showerror" => Value::Bool(dv.show_error),
                _ => return Err(VbError::no_member(name)),
            });
        };
        match name {
            "ignoreblank" => dv.allow_blank = v.to_bool()?,
            "incelldropdown" => dv.in_cell_dropdown = v.to_bool()?,
            "inputtitle" => dv.input_title = short(&v, 32)?,
            "inputmessage" => dv.input_message = short(&v, 255)?,
            "errortitle" => dv.error_title = short(&v, 32)?,
            "errormessage" => dv.error_message = short(&v, 255)?,
            "showinput" => dv.show_input = v.to_bool()?,
            "showerror" => dv.show_error = v.to_bool()?,
            _ => return Err(VbError::no_member(name)),
        }
        self.put_check(r, dv, r.r.start).map(|()| Value::Empty)
    }

    /// `Range.GoalSeek(Goal, ChangingCell)`: whether it found the value.
    pub(super) fn goal_seek(&mut self, r: &RangeObj, args: &[CallArg]) -> Result<Value> {
        let goal = arg(args, 0, "goal").ok_or_else(VbError::invalid_call)?.to_f64()?;
        let Some(XObj::Range(cell)) = arg(args, 1, "changingcell").and_then(object_of) else { return Err(VbError::type_mismatch()) };
        if cell.book != r.book {
            return Err(VbError::app("Reference is not valid."));
        }
        let at = |r: &RangeObj| format!("{}!{}", celdas_core::quote_sheet(&r.sheet), r.r.start.a1());
        let answer = self.run(r.book, "data.goalSeek", json!({"set": at(r), "to": goal, "changing": at(&cell)}))?;
        Ok(Value::Bool(answer["converged"] == json!(true)))
    }
}

/// Text no longer than the box of the Data Validation dialog takes.
fn short(v: &Value, most: usize) -> Result<String> {
    let t = v.to_text()?;
    if t.chars().count() > most { Err(no_rule()) } else { Ok(t) }
}
