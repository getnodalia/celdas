// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Range.FormatConditions`: conditional formats made, read and changed by a macro.
//!
//! As in Excel, the relative references of a formula are written for the active cell, a rule made
//! here goes after the ones there are, and it stops the ones below unless the macro says no.

use celdas_core::{CellRef, RangeRef};
use celdas_model::{CfOperator, CfRule, CfValueKind, Color, CondFormat, NumFmt, Style, default_icon_thresholds};
use celdas_vba::{CallArg, Value, VbError, arg};

use super::app::object_of;
use super::colors::{Paint, read_color};
use super::host::{ExcelHost, engine_err};
use super::objects::{RangeObj, RuleKey, Span, Styled, X, XObj};
use crate::EngineError;
use crate::cmd::data::move_rule_formula;
use crate::cmd::insert::{check_cf_rule, comparison_value, rebase_cf_formulas};

type Result<T> = std::result::Result<T, VbError>;

/// `xlBetween`… in the order of their numbers, from 1.
pub(super) const OPERATORS: [CfOperator; 8] = [
    CfOperator::Between,
    CfOperator::NotBetween,
    CfOperator::Equal,
    CfOperator::NotEqual,
    CfOperator::Greater,
    CfOperator::Less,
    CfOperator::GreaterOrEqual,
    CfOperator::LessOrEqual,
];

/// `XlTimePeriods`, from 0.
const PERIODS: [&str; 10] =
    ["today", "yesterday", "last7Days", "thisWeek", "lastWeek", "lastMonth", "tomorrow", "nextWeek", "nextMonth", "thisMonth"];

/// `XlIconSet`, from 1.
const ICON_SETS: [&str; 17] = [
    "3Arrows",
    "3ArrowsGray",
    "3Flags",
    "3TrafficLights1",
    "3TrafficLights2",
    "3Signs",
    "3Symbols",
    "3Symbols2",
    "4Arrows",
    "4ArrowsGray",
    "4RedToBlack",
    "4Rating",
    "4TrafficLights",
    "5Arrows",
    "5ArrowsGray",
    "5Rating",
    "5Quarters",
];

pub(super) fn operator(v: Option<&Value>) -> Result<Option<CfOperator>> {
    let Some(v) = v.filter(|v| !matches!(v, Value::Missing)) else { return Ok(None) };
    let n = usize::try_from(v.to_i32()?).ok().and_then(|n| n.checked_sub(1));
    n.and_then(|n| OPERATORS.get(n)).copied().map(Some).ok_or_else(VbError::invalid_call)
}

pub(super) fn operator_number(op: CfOperator) -> i32 {
    OPERATORS.iter().position(|o| *o == op).map_or(1, |i| i as i32 + 1)
}

/// The text a formula argument is: a number, a formula, or the text itself.
pub(super) fn formula_text(v: Option<&Value>) -> Result<Option<String>> {
    v.filter(|v| !matches!(v, Value::Missing | Value::Empty)).map(Value::to_text).transpose()
}

pub(super) fn icon_set_member(i: usize, name: &str, args: &[CallArg]) -> Result<Value> {
    match name {
        "" | "item" => {
            let n = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
            let icons = ICON_SETS.get(i).map_or(3, |s| celdas_model::icon_count(s));
            let n = usize::try_from(n).ok().filter(|n| (1..=icons).contains(n)).ok_or_else(VbError::subscript)?;
            Ok(X::value(XObj::Icon(i, n as u32 - 1)))
        }
        "id" => Ok(Value::Long(i as i32 + 1)),
        "count" => Ok(Value::Long(ICON_SETS.get(i).map_or(3, |s| celdas_model::icon_count(s)) as i32)),
        _ => Err(VbError::no_member(name)),
    }
}

pub(super) fn icon_member(set: usize, i: u32, name: &str) -> Result<Value> {
    match name {
        "" | "index" => Ok(Value::Long(i as i32 + 1)),
        "parent" => Ok(X::value(XObj::IconSet(set))),
        _ => Err(VbError::no_member(name)),
    }
}

/// The set with this place, by its name in files.
pub(super) fn icon_set_name(set: usize) -> &'static str {
    ICON_SETS.get(set).copied().unwrap_or("3Arrows")
}

/// The icon `id` (from 0) of the set a file names; none for "no icon" or a set VBA has no number for.
pub(super) fn icon_of(set: &str, id: Option<u32>) -> Option<Value> {
    let set = ICON_SETS.iter().position(|s| *s == set)?;
    id.map(|id| X::value(XObj::Icon(set, id)))
}

fn unsupported(what: &str) -> VbError {
    VbError::app(format!("This conditional format has no {what}."))
}

/// The number Excel gives the kind of a rule.
fn kind_number(r: &CfRule) -> i32 {
    match r {
        CfRule::CellIs { .. } => 1,
        CfRule::Expression { .. } => 2,
        CfRule::ColorScale { .. } => 3,
        CfRule::DataBar { .. } => 4,
        CfRule::Top10 { .. } => 5,
        CfRule::IconSet { .. } => 6,
        CfRule::Duplicate { .. } | CfRule::Unique { .. } => 8,
        CfRule::ContainsText { .. } | CfRule::NotContainsText { .. } | CfRule::BeginsWith { .. } | CfRule::EndsWith { .. } => 9,
        CfRule::Blanks { .. } => 10,
        CfRule::TimePeriod { .. } => 11,
        CfRule::AboveAverage { .. } => 12,
        CfRule::NoBlanks { .. } => 13,
        CfRule::Errors { .. } => 16,
        CfRule::NoErrors { .. } => 17,
    }
}

fn style_mut(r: &mut CfRule) -> Option<&mut Style> {
    match r {
        CfRule::CellIs { style, .. }
        | CfRule::Expression { style, .. }
        | CfRule::ContainsText { style, .. }
        | CfRule::NotContainsText { style, .. }
        | CfRule::BeginsWith { style, .. }
        | CfRule::EndsWith { style, .. }
        | CfRule::Blanks { style }
        | CfRule::NoBlanks { style }
        | CfRule::Errors { style }
        | CfRule::NoErrors { style }
        | CfRule::Duplicate { style }
        | CfRule::Unique { style }
        | CfRule::Top10 { style, .. }
        | CfRule::AboveAverage { style, .. }
        | CfRule::TimePeriod { style, .. } => Some(style),
        CfRule::ColorScale { .. } | CfRule::DataBar { .. } | CfRule::IconSet { .. } => None,
    }
}

fn text_rule(op: i32, text: String, style: Box<Style>) -> Result<CfRule> {
    Ok(match op {
        0 => CfRule::ContainsText { text, style },
        1 => CfRule::NotContainsText { text, style },
        2 => CfRule::BeginsWith { text, style },
        3 => CfRule::EndsWith { text, style },
        _ => return Err(VbError::invalid_call()),
    })
}

/// `XlConditionValueTypes` of a stop, and its value.
fn stop_parts(k: &CfValueKind) -> (i32, Value) {
    match k {
        CfValueKind::Min => (1, Value::Empty),
        CfValueKind::Max => (2, Value::Empty),
        CfValueKind::Number(n) => (0, Value::Double(*n)),
        CfValueKind::Percent(n) => (3, Value::Double(*n)),
        CfValueKind::Percentile(n) => (5, Value::Double(*n)),
        CfValueKind::Formula(f) => (4, Value::string(format!("={f}"))),
    }
}

fn make_stop(kind: i32, v: Option<&Value>, low: bool) -> Result<CfValueKind> {
    let number = || v.map_or(Ok(0.0), Value::to_f64);
    Ok(match kind {
        0 => CfValueKind::Number(number()?),
        1 | 6 => CfValueKind::Min,
        2 | 7 => CfValueKind::Max,
        3 => CfValueKind::Percent(number()?),
        4 => CfValueKind::Formula(v.ok_or_else(VbError::invalid_call)?.to_text()?.trim_start_matches('=').to_string()),
        5 => CfValueKind::Percentile(number()?),
        _ if low => CfValueKind::Min,
        _ => CfValueKind::Max,
    })
}

/// The stops a rule has: a colour scale's, a bar's two ends, or the steps of its icons.
fn stop_kinds(r: &CfRule) -> Vec<CfValueKind> {
    match r {
        CfRule::ColorScale { stops } => stops.iter().map(|s| s.0.clone()).collect(),
        CfRule::DataBar { min, max, .. } => vec![min.clone(), max.clone()],
        CfRule::IconSet { set, thresholds, .. } if thresholds.is_empty() => default_icon_thresholds(set),
        CfRule::IconSet { thresholds, .. } => thresholds.clone(),
        _ => Vec::new(),
    }
}

fn set_stop(r: &mut CfRule, i: usize, to: CfValueKind) {
    match r {
        CfRule::ColorScale { stops } => {
            if let Some(s) = stops.get_mut(i) {
                s.0 = to;
            }
        }
        CfRule::DataBar { min, max, .. } => *(if i == 0 { min } else { max }) = to,
        CfRule::IconSet { set, thresholds, .. } => {
            if thresholds.is_empty() {
                *thresholds = default_icon_thresholds(set);
            }
            if let Some(t) = thresholds.get_mut(i) {
                *t = to;
            }
        }
        _ => {}
    }
}

impl ExcelHost<'_> {
    /// The cell a formula of the macro is written for.
    pub(super) fn formula_base(&mut self) -> Result<CellRef> {
        let book = self.active_book;
        Ok(self.session(book)?.doc().map_err(engine_err)?.selection.active)
    }

    /// The conditional formats that reach the cells of `r`, in order of precedence.
    pub(super) fn rules_of(&mut self, r: &RangeObj) -> Result<Vec<RuleKey>> {
        self.flush()?;
        let areas = r.areas();
        let mut found = self.with_sheet(r.book, &r.sheet, |sh, _| {
            sh.cond_formats
                .iter()
                .enumerate()
                .filter(|(_, c)| c.ranges.iter().any(|x| areas.iter().any(|a| a.intersects(x))))
                .map(|(i, c)| (c.priority, i))
                .collect::<Vec<_>>()
        })?;
        found.sort_unstable();
        Ok(found.into_iter().map(|(_, at)| RuleKey { book: r.book, sheet: r.sheet.clone(), at }).collect())
    }

    fn rule<R>(&mut self, k: &RuleKey, f: impl FnOnce(&CondFormat) -> R) -> Result<R> {
        self.flush()?;
        self.with_sheet(k.book, &k.sheet, |sh, _| sh.cond_formats.get(k.at).map(f))?
            .ok_or_else(|| VbError::new(424, "Object required: the conditional format is gone"))
    }

    fn edit_rule(&mut self, k: &RuleKey, f: impl FnOnce(&mut CondFormat)) -> Result<()> {
        let at = k.at;
        self.edit_sheet(k.book, &k.sheet, |sh, _| {
            let c = sh.cond_formats.get_mut(at).ok_or_else(|| EngineError::Other("The conditional format is gone.".into()))?;
            f(c);
            check_cf_rule(&c.rule)
        })
    }

    pub(super) fn rule_style(&mut self, k: &RuleKey) -> Result<Style> {
        self.rule(k, |c| c.rule.style().cloned())?.ok_or_else(|| unsupported("font, fill or borders of its own"))
    }

    pub(super) fn edit_rule_style(&mut self, k: &RuleKey, f: impl Fn(&mut Style)) -> Result<()> {
        self.rule_style(k)?;
        self.edit_rule(k, |c| {
            if let Some(st) = style_mut(&mut c.rule) {
                f(st);
            }
        })
    }

    fn add_rule(&mut self, r: &RangeObj, mut rule: CfRule, stop_if_true: bool) -> Result<Value> {
        let base = self.formula_base()?;
        let areas = r.areas();
        if let Some(first) = RangeRef::top_left(&areas) {
            rebase_cf_formulas(&mut rule, base, first);
        }
        let at = self.edit_sheet(r.book, &r.sheet, |sh, _| {
            check_cf_rule(&rule)?;
            let priority = sh.cond_formats.iter().map(|c| c.priority).max().unwrap_or(0).saturating_add(1);
            sh.cond_formats.push(CondFormat { ranges: areas, rule, priority, stop_if_true });
            Ok(sh.cond_formats.len() - 1)
        })?;
        Ok(X::value(XObj::Rule(RuleKey { book: r.book, sheet: r.sheet.clone(), at })))
    }

    /// The rule `Add` and `Modify` describe: Type, Operator, Formula1, Formula2, then String,
    /// TextOperator and DateOperator by name.
    fn described(args: &[CallArg], style: Box<Style>) -> Result<CfRule> {
        let kind = arg(args, 0, "type").ok_or_else(VbError::invalid_call)?.to_i32()?;
        let named = |n: &str| arg(args, usize::MAX, n).filter(|v| !matches!(v, Value::Missing));
        let formula = |i: usize, n: &str| formula_text(arg(args, i, n));
        Ok(match kind {
            1 => {
                let op = operator(arg(args, 1, "operator"))?.unwrap_or(CfOperator::Between);
                let a = formula(2, "formula1")?.ok_or_else(VbError::invalid_call)?;
                let b = formula(3, "formula2")?;
                if matches!(op, CfOperator::Between | CfOperator::NotBetween) && b.is_none() {
                    return Err(VbError::invalid_call());
                }
                CfRule::CellIs { op, a: comparison_value(a), b: b.map(comparison_value), style }
            }
            2 => {
                let f = formula(2, "formula1")?.ok_or_else(VbError::invalid_call)?;
                CfRule::Expression { formula: f.trim_start_matches('=').to_string(), style }
            }
            9 => {
                let text = named("string").ok_or_else(VbError::invalid_call)?.to_text()?;
                text_rule(named("textoperator").map(Value::to_i32).transpose()?.unwrap_or(0), text, style)?
            }
            10 => CfRule::Blanks { style },
            11 => {
                let n = named("dateoperator").map(Value::to_i32).transpose()?.unwrap_or(0);
                let period = usize::try_from(n).ok().and_then(|n| PERIODS.get(n)).ok_or_else(VbError::invalid_call)?;
                CfRule::TimePeriod { period: (*period).to_string(), style }
            }
            12 => CfRule::AboveAverage { below: false, equal: false, std_dev: 0, style },
            13 => CfRule::NoBlanks { style },
            16 => CfRule::Errors { style },
            17 => CfRule::NoErrors { style },
            _ => return Err(VbError::invalid_call()),
        })
    }

    pub(super) fn rules_member(&mut self, r: &RangeObj, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(self.rules_of(r)?.len() as i32)),
            "" | "item" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let i = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).ok_or_else(VbError::subscript)?;
                self.rules_of(r)?.into_iter().nth(i).map(|k| X::value(XObj::Rule(k))).ok_or_else(VbError::subscript)
            }
            "add" => {
                let rule = Self::described(args, Box::default())?;
                self.add_rule(r, rule, true)
            }
            "addcolorscale" => {
                let n = arg(args, 0, "colorscaletype").map(Value::to_i32).transpose()?.unwrap_or(3);
                let stop = |k, r, g, b| (k, Color::rgb(r, g, b));
                let stops = match n {
                    2 => vec![stop(CfValueKind::Min, 0xFF, 0x71, 0x28), stop(CfValueKind::Max, 0xFF, 0xEF, 0x9C)],
                    3 => vec![
                        stop(CfValueKind::Min, 0xF8, 0x69, 0x6B),
                        stop(CfValueKind::Percentile(50.0), 0xFF, 0xEB, 0x84),
                        stop(CfValueKind::Max, 0x63, 0xBE, 0x7B),
                    ],
                    _ => return Err(VbError::invalid_call()),
                };
                self.add_rule(r, CfRule::ColorScale { stops }, false)
            }
            "adddatabar" => {
                let color = Color::rgb(0x63, 0x8E, 0xC6);
                self.add_rule(r, CfRule::DataBar { min: CfValueKind::Min, max: CfValueKind::Max, color, gradient: true, show_value: true }, false)
            }
            "addiconsetcondition" => {
                let set = "3TrafficLights1".to_string();
                self.add_rule(r, CfRule::IconSet { set, thresholds: Vec::new(), reverse: false, show_value: true }, false)
            }
            "addtop10" => self.add_rule(r, CfRule::Top10 { bottom: false, percent: false, rank: 10, style: Box::default() }, true),
            "adduniquevalues" => self.add_rule(r, CfRule::Unique { style: Box::default() }, true),
            "addaboveaverage" => self.add_rule(r, CfRule::AboveAverage { below: false, equal: false, std_dev: 0, style: Box::default() }, true),
            // The rules lose these cells, not the others they are on.
            "delete" => {
                for a in r.areas() {
                    self.simple(&r.area(a), "home.clearRules")?;
                }
                Ok(Value::Empty)
            }
            "parent" => Ok(X::value(XObj::Range(r.clone()))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// Gives a rule the first place, or the last.
    fn rank_rule(&mut self, k: &RuleKey, to: u32) -> Result<()> {
        let at = k.at;
        self.edit_sheet(k.book, &k.sheet, |sh, _| {
            let mut order: Vec<(u32, usize)> = sh.cond_formats.iter().enumerate().filter(|(i, _)| *i != at).map(|(i, c)| (c.priority, i)).collect();
            order.sort_unstable();
            let place = (to.max(1) as usize - 1).min(order.len());
            order.insert(place, (0, at));
            for (p, (_, i)) in order.into_iter().enumerate() {
                if let Some(c) = sh.cond_formats.get_mut(i) {
                    c.priority = p as u32 + 1;
                }
            }
            Ok(())
        })?;
        self.reordered.insert((k.book, k.sheet.clone()));
        Ok(())
    }

    /// Leaves the lists of rules in their order of precedence, as the rest of Celdas keeps them. Not
    /// while the macro runs: it may hold rules by their place.
    pub(super) fn order_rules(&mut self) -> Result<()> {
        for (book, sheet) in std::mem::take(&mut self.reordered) {
            if book == 0 && self.with_sheet(book, &sheet, |_, _| ()).is_ok() {
                self.edit_sheet(book, &sheet, |sh, _| {
                    sh.cond_formats.sort_by_key(|c| c.priority);
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    pub(super) fn rule_member(&mut self, k: &RuleKey, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let done = Ok(Value::Empty);
        match name {
            "font" | "interior" => {
                self.rule_style(k)?;
                return Ok(self.look(Styled::Rule(k.clone()), name));
            }
            "borders" => {
                self.rule_style(k)?;
                let side = arg(args, 0, "index").map(Value::to_i32).transpose()?;
                return Ok(X::value(XObj::Borders(Styled::Rule(k.clone()), side)));
            }
            "numberformat" => {
                return match assign {
                    None => Ok(Value::string(self.rule_style(k)?.num_fmt.as_str().to_string())),
                    Some(v) => {
                        let code = v.to_text()?;
                        self.edit_rule_style(k, |st| st.num_fmt = NumFmt(code.as_str().into())).map(|()| Value::Empty)
                    }
                };
            }
            "delete" => {
                let at = k.at;
                self.edit_sheet(k.book, &k.sheet, |sh, _| {
                    if at < sh.cond_formats.len() {
                        sh.cond_formats.remove(at);
                    }
                    Ok(())
                })?;
                return done;
            }
            "setfirstpriority" => return self.rank_rule(k, 1).map(|()| Value::Empty),
            "setlastpriority" => return self.rank_rule(k, u32::MAX).map(|()| Value::Empty),
            "appliesto" => {
                let ranges = self.rule(k, |c| c.ranges.clone())?;
                let one = RangeObj { book: k.book, sheet: k.sheet.clone(), r: RangeRef::default(), span: Span::Cells, more: None };
                return one.with_areas(ranges).map(|r| X::value(XObj::Range(r))).ok_or_else(|| unsupported("cells"));
            }
            "modifyappliestorange" => {
                let Some(XObj::Range(r)) = arg(args, 0, "range").and_then(object_of) else { return Err(VbError::type_mismatch()) };
                if r.sheet != k.sheet || r.book != k.book {
                    return Err(VbError::app("The range has to be on the sheet of the conditional format."));
                }
                let to = r.areas();
                self.edit_rule(k, |c| {
                    if let (Some(from), Some(first)) = (RangeRef::top_left(&c.ranges), RangeRef::top_left(&to)) {
                        rebase_cf_formulas(&mut c.rule, from, first);
                    }
                    c.ranges = to;
                })?;
                return done;
            }
            "modify" => {
                let style = Box::new(self.rule_style(k)?);
                let mut rule = Self::described(args, style)?;
                let base = self.formula_base()?;
                self.edit_rule(k, |c| {
                    if let Some(first) = RangeRef::top_left(&c.ranges) {
                        rebase_cf_formulas(&mut rule, base, first);
                    }
                    c.rule = rule;
                })?;
                return done;
            }
            "colorscalecriteria" | "iconcriteria" => {
                let stops = X(XObj::Stops(k.clone()));
                return match arg(args, 0, "index") {
                    None => Ok(Value::object(stops)),
                    Some(_) => self.stops_member(k, "item", args),
                };
            }
            "minpoint" | "maxpoint" => return Ok(X::value(XObj::Stop(k.clone(), usize::from(name == "maxpoint")))),
            "barcolor" => return Ok(X::value(XObj::StopColor(k.clone(), None))),
            _ => {}
        }
        match assign {
            Some(v) => self.set_rule_property(k, name, &v),
            None => {
                let base = self.formula_base()?;
                self.rule(k, |c| read_property(c, name, base))?
            }
        }
    }

    fn set_rule_property(&mut self, k: &RuleKey, name: &str, v: &Value) -> Result<Value> {
        if name == "iconset" {
            let Some(XObj::IconSet(i)) = object_of(v) else { return Err(VbError::type_mismatch()) };
            let name = ICON_SETS.get(i).ok_or_else(VbError::subscript)?;
            return self
                .edit_rule(k, |c| {
                    if let CfRule::IconSet { set, thresholds, .. } = &mut c.rule {
                        *set = (*name).to_string();
                        thresholds.clear();
                    }
                })
                .map(|()| Value::Empty);
        }
        if name == "priority" {
            let to = u32::try_from(v.to_i32()?).ok().filter(|n| *n > 0).ok_or_else(VbError::invalid_call)?;
            return self.rank_rule(k, to).map(|()| Value::Empty);
        }
        // The formulas are read-only in Excel too: `Modify` changes them.
        let mut c = self.rule(k, Clone::clone)?;
        let missing = || Err(VbError::no_member(name));
        match (name, &mut c.rule) {
            ("stopiftrue", _) => c.stop_if_true = v.to_bool()?,
            ("rank", CfRule::Top10 { rank, .. }) => {
                *rank = u32::try_from(v.to_i32()?).ok().filter(|n| (1..=1000).contains(n)).ok_or_else(VbError::invalid_call)?;
            }
            ("percent", CfRule::Top10 { percent, .. }) => *percent = v.to_bool()?,
            ("topbottom", CfRule::Top10 { bottom, .. }) => *bottom = v.to_i32()? == 0,
            ("abovebelow", CfRule::AboveAverage { below, equal, std_dev, .. }) => {
                let n = v.to_i32()?;
                if !(0..=5).contains(&n) {
                    return Err(VbError::invalid_call());
                }
                *below = n % 2 == 1;
                *equal = n == 2 || n == 3;
                *std_dev = if n >= 4 { (*std_dev).max(1) } else { 0 };
            }
            ("numstddev", CfRule::AboveAverage { std_dev, .. }) => {
                *std_dev = u8::try_from(v.to_i32()?).ok().filter(|n| (1..=3).contains(n)).ok_or_else(VbError::invalid_call)?;
            }
            ("dupeunique", rule @ (CfRule::Duplicate { .. } | CfRule::Unique { .. })) => {
                let style = Box::new(rule.style().cloned().unwrap_or_default());
                *rule = if v.to_i32()? == 1 { CfRule::Duplicate { style } } else { CfRule::Unique { style } };
            }
            (
                "text",
                CfRule::ContainsText { text, .. }
                | CfRule::NotContainsText { text, .. }
                | CfRule::BeginsWith { text, .. }
                | CfRule::EndsWith { text, .. },
            ) => *text = v.to_text()?,
            ("textoperator", rule) => {
                let text = match &*rule {
                    CfRule::ContainsText { text, .. }
                    | CfRule::NotContainsText { text, .. }
                    | CfRule::BeginsWith { text, .. }
                    | CfRule::EndsWith { text, .. } => text.clone(),
                    _ => return missing(),
                };
                *rule = text_rule(v.to_i32()?, text, Box::new(rule.style().cloned().unwrap_or_default()))?;
            }
            ("dateoperator", CfRule::TimePeriod { period, .. }) => {
                let p = usize::try_from(v.to_i32()?).ok().and_then(|n| PERIODS.get(n)).ok_or_else(VbError::invalid_call)?;
                *period = (*p).to_string();
            }
            ("barfilltype", CfRule::DataBar { gradient, .. }) => *gradient = v.to_i32()? == 1,
            ("showvalue", CfRule::DataBar { show_value, .. }) => *show_value = v.to_bool()?,
            ("showicononly", CfRule::IconSet { show_value, .. }) => *show_value = !v.to_bool()?,
            ("reverseorder", CfRule::IconSet { reverse, .. }) => *reverse = v.to_bool()?,
            _ => return missing(),
        }
        self.edit_rule(k, |old| *old = c).map(|()| Value::Empty)
    }

    pub(super) fn stops_member(&mut self, k: &RuleKey, name: &str, args: &[CallArg]) -> Result<Value> {
        let n = self.rule(k, |c| stop_kinds(&c.rule).len())?;
        match name {
            "count" => Ok(Value::Long(n as i32)),
            "" | "item" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let i = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).filter(|i| *i < n).ok_or_else(VbError::subscript)?;
                Ok(X::value(XObj::Stop(k.clone(), i)))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn stop_member(&mut self, k: &RuleKey, i: usize, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let kind = self.rule(k, |c| stop_kinds(&c.rule).get(i).cloned())?.ok_or_else(|| unsupported("such step"))?;
        let (number, value) = stop_parts(&kind);
        let to = match (name, assign) {
            ("type", None) => return Ok(Value::Long(number)),
            ("value", None) => return Ok(value),
            ("index", None) => return Ok(Value::Long(i as i32 + 1)),
            // xlGreaterEqual: the only comparison the steps of an icon set have here.
            ("operator", None) => return Ok(Value::Long(7)),
            ("operator", Some(v)) if v.to_i32()? == 7 => return Ok(Value::Empty),
            ("operator", Some(_)) => return Err(VbError::app("The steps of an icon set take \"greater than or equal\" here.")),
            ("formatcolor", None) => return Ok(X::value(XObj::StopColor(k.clone(), Some(i)))),
            ("type", Some(v)) => {
                let same = matches!(value, Value::Double(_)).then_some(&value);
                make_stop(v.to_i32()?, same, i == 0)?
            }
            ("value", Some(v)) => {
                // A value given to an end that had none is a number.
                let number = if matches!(number, 1 | 2) { 0 } else { number };
                make_stop(number, Some(&v), i == 0)?
            }
            ("modify", None) => {
                let kind = arg(args, 0, "newtype").ok_or_else(VbError::invalid_call)?.to_i32()?;
                make_stop(kind, arg(args, 1, "newvalue").filter(|v| !matches!(v, Value::Missing)), i == 0)?
            }
            _ => return Err(VbError::no_member(name)),
        };
        self.edit_rule(k, |c| set_stop(&mut c.rule, i, to)).map(|()| Value::Empty)
    }

    /// `ColorScaleCriteria(i).FormatColor` and `Databar.BarColor`.
    pub(super) fn stop_color(&mut self, k: &RuleKey, i: Option<usize>, name: &str, assign: Option<Value>) -> Result<Value> {
        if !super::colors::is_color(name) {
            return Err(VbError::no_member(name));
        }
        let old = self
            .rule(k, |c| match (&c.rule, i) {
                (CfRule::ColorScale { stops }, Some(i)) => stops.get(i).map(|s| s.1),
                (CfRule::DataBar { color, .. }, None) => Some(*color),
                _ => None,
            })?
            .ok_or_else(|| unsupported("colour of its own"))?;
        let Some(v) = assign else {
            let theme = self.theme(k.book)?;
            return Ok(read_color(name, old, &theme, (0, -4105)));
        };
        let new = Paint::read(name, &v)?.apply(old, None);
        self.edit_rule(k, |c| match (&mut c.rule, i) {
            (CfRule::ColorScale { stops }, Some(i)) => {
                if let Some(s) = stops.get_mut(i) {
                    s.1 = new;
                }
            }
            (CfRule::DataBar { color, .. }, _) => *color = new,
            _ => {}
        })
        .map(|()| Value::Empty)
    }

    pub(super) fn icon_sets_member(&mut self, _book: usize, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(ICON_SETS.len() as i32)),
            "" | "item" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let i = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).filter(|i| *i < ICON_SETS.len());
                i.map(|i| X::value(XObj::IconSet(i))).ok_or_else(|| VbError::app("Celdas has the icon sets from xl3Arrows (1) to xl5Quarters (17)."))
            }
            _ => Err(VbError::no_member(name)),
        }
    }
}

/// A property of a rule that is read. The formulas come back written for `base`, the active cell.
fn read_property(c: &CondFormat, name: &str, base: CellRef) -> Result<Value> {
    let first = RangeRef::top_left(&c.ranges).unwrap_or(base);
    let formula = |f: &str| Value::string(format!("={}", move_rule_formula(f, first, base)));
    let of = |i: usize| ICON_SETS.get(i).map(|_| X::value(XObj::IconSet(i)));
    Ok(match (name, &c.rule) {
        ("type", r) => Value::Long(kind_number(r)),
        ("priority", _) => Value::Long(i32::try_from(c.priority).unwrap_or(i32::MAX)),
        ("stopiftrue", _) => Value::Bool(c.stop_if_true),
        ("operator", CfRule::CellIs { op, .. }) => Value::Long(operator_number(*op)),
        ("formula1", CfRule::CellIs { a, .. }) => formula(a),
        ("formula1", CfRule::Expression { formula: f, .. }) => formula(f),
        ("formula2", CfRule::CellIs { b: Some(b), .. }) => formula(b),
        (
            "text",
            CfRule::ContainsText { text, .. }
            | CfRule::NotContainsText { text, .. }
            | CfRule::BeginsWith { text, .. }
            | CfRule::EndsWith { text, .. },
        ) => Value::string(text.clone()),
        ("textoperator", CfRule::ContainsText { .. }) => Value::Long(0),
        ("textoperator", CfRule::NotContainsText { .. }) => Value::Long(1),
        ("textoperator", CfRule::BeginsWith { .. }) => Value::Long(2),
        ("textoperator", CfRule::EndsWith { .. }) => Value::Long(3),
        ("dateoperator", CfRule::TimePeriod { period, .. }) => Value::Long(PERIODS.iter().position(|p| p == period).unwrap_or(0) as i32),
        ("rank", CfRule::Top10 { rank, .. }) => Value::Long(i32::try_from(*rank).unwrap_or(i32::MAX)),
        ("percent", CfRule::Top10 { percent, .. }) => Value::Bool(*percent),
        ("topbottom", CfRule::Top10 { bottom, .. }) => Value::Long(i32::from(!*bottom)),
        ("abovebelow", CfRule::AboveAverage { below, equal, std_dev, .. }) => {
            let base = if *std_dev > 0 {
                4
            } else if *equal {
                2
            } else {
                0
            };
            Value::Long(base + i32::from(*below))
        }
        ("numstddev", CfRule::AboveAverage { std_dev, .. }) => Value::Long(i32::from(*std_dev)),
        ("dupeunique", CfRule::Duplicate { .. }) => Value::Long(1),
        ("dupeunique", CfRule::Unique { .. }) => Value::Long(0),
        ("barfilltype", CfRule::DataBar { gradient, .. }) => Value::Long(i32::from(*gradient)),
        ("showvalue", CfRule::DataBar { show_value, .. }) => Value::Bool(*show_value),
        ("showicononly", CfRule::IconSet { show_value, .. }) => Value::Bool(!show_value),
        ("reverseorder", CfRule::IconSet { reverse, .. }) => Value::Bool(*reverse),
        ("iconset", CfRule::IconSet { set, .. }) => {
            ICON_SETS.iter().position(|s| s == set).and_then(of).ok_or_else(|| unsupported("icon set a macro can name"))?
        }
        _ => return Err(VbError::no_member(name)),
    })
}
