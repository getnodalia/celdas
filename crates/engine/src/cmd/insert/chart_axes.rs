// SPDX-License-Identifier: MIT OR Apache-2.0
//! `chart.set` parameters for axis scaling and error bars. Parsed and validated up front so a bad
//! request leaves the chart untouched.

use celdas_model::{Chart, ChartAxis, ErrorBarDir, ErrorBarKind, ErrorBars};

use super::{Json, Result, bad};

/// A change to one axis: each field is `Keep`, `Auto` (JSON `null`) or a new value.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Field<T> {
    Keep,
    Auto,
    Set(T),
}

#[derive(Clone, Debug)]
pub(super) struct AxisEdit {
    min: Field<f64>,
    max: Field<f64>,
    major_unit: Field<f64>,
    log_base: Field<f64>,
    number_format: Field<String>,
}

/// What to do with the series' error bars.
#[derive(Clone, Debug)]
pub(super) enum ErrorEdit {
    Remove,
    Set { bars: ErrorBars, series: Option<usize> },
}

#[derive(Default)]
pub(super) struct AxisParams {
    pub value: Option<AxisEdit>,
    pub x: Option<AxisEdit>,
    pub error_bars: Option<ErrorEdit>,
}

fn number(cmd: &str, obj: &Json, key: &str) -> Result<Field<f64>> {
    match obj.get(key) {
        None => Ok(Field::Keep),
        Some(Json::Null) => Ok(Field::Auto),
        Some(v) => match v.as_f64() {
            Some(n) if n.is_finite() && n.abs() <= 1e300 => Ok(Field::Set(n)),
            _ => Err(bad(cmd, format!("`{key}` must be a finite number or null"))),
        },
    }
}

fn axis_edit(name: &str, v: &Json) -> Result<AxisEdit> {
    let cmd = "chart.set";
    if !v.is_object() {
        return Err(bad(cmd, format!("`{name}` must be an object")));
    }
    let number_format = match v.get("numberFormat") {
        None => Field::Keep,
        Some(Json::Null) => Field::Auto,
        Some(Json::String(s)) if s.len() <= 255 => Field::Set(s.clone()),
        Some(_) => return Err(bad(cmd, format!("`{name}.numberFormat` must be a string of at most 255 bytes or null"))),
    };
    let edit = AxisEdit {
        min: number(cmd, v, "min").map_err(|_| bad(cmd, format!("`{name}.min` must be a finite number or null")))?,
        max: number(cmd, v, "max").map_err(|_| bad(cmd, format!("`{name}.max` must be a finite number or null")))?,
        major_unit: number(cmd, v, "majorUnit").map_err(|_| bad(cmd, format!("`{name}.majorUnit` must be a finite number or null")))?,
        log_base: number(cmd, v, "logBase").map_err(|_| bad(cmd, format!("`{name}.logBase` must be a finite number or null")))?,
        number_format,
    };
    if let Field::Set(u) = edit.major_unit
        && u <= 0.0
    {
        return Err(bad(cmd, format!("`{name}.majorUnit` must be greater than zero")));
    }
    if let Field::Set(b) = edit.log_base
        && !(2.0..=1000.0).contains(&b)
    {
        return Err(bad(cmd, format!("`{name}.logBase` must be between 2 and 1000")));
    }
    Ok(edit)
}

fn error_edit(v: &Json) -> Result<ErrorEdit> {
    let cmd = "chart.set";
    if matches!(v, Json::Null | Json::Bool(false)) {
        return Ok(ErrorEdit::Remove);
    }
    if !v.is_object() {
        return Err(bad(cmd, "`errorBars` must be an object, null or false"));
    }
    let amount = |default: f64| -> Result<f64> {
        match v.get("value") {
            None => Ok(default),
            Some(n) => match n.as_f64() {
                Some(x) if (0.0..=1e300).contains(&x) => Ok(x),
                _ => Err(bad(cmd, "`errorBars.value` must be a finite number, zero or more")),
            },
        }
    };
    let range = |key: &str| -> Result<Option<String>> {
        match v.get(key) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::String(s)) if !s.trim().is_empty() && s.len() <= 4096 => Ok(Some(s.trim().to_string())),
            _ => Err(bad(cmd, format!("`errorBars.{key}` must be a non-empty range or list of numbers"))),
        }
    };
    let kind = match v.get("type").and_then(Json::as_str) {
        Some("fixed") => ErrorBarKind::Fixed(amount(1.0)?),
        Some("percent") => ErrorBarKind::Percent(amount(5.0)?),
        Some("stdDev") => ErrorBarKind::StdDev(amount(1.0)?),
        Some("stdErr") => ErrorBarKind::StdErr,
        Some("custom") => {
            let (plus, minus) = (range("plus")?, range("minus")?);
            if plus.is_none() && minus.is_none() {
                return Err(bad(cmd, "custom error bars need `plus` or `minus`"));
            }
            ErrorBarKind::Custom { plus, minus }
        }
        _ => return Err(bad(cmd, "`errorBars.type` must be fixed, percent, stdDev, stdErr or custom")),
    };
    let dir = match v.get("direction").and_then(Json::as_str) {
        None | Some("both") => ErrorBarDir::Both,
        Some("plus") => ErrorBarDir::Plus,
        Some("minus") => ErrorBarDir::Minus,
        Some(_) => return Err(bad(cmd, "`errorBars.direction` must be both, plus or minus")),
    };
    let cap = match v.get("cap") {
        None => true,
        Some(c) => c.as_bool().ok_or_else(|| bad(cmd, "`errorBars.cap` must be a boolean"))?,
    };
    let series = match v.get("series") {
        None | Some(Json::Null) => None,
        Some(s) => Some(s.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| bad(cmd, "`errorBars.series` must be a series index"))?),
    };
    Ok(ErrorEdit::Set { bars: ErrorBars { kind, dir, cap }, series })
}

pub(super) fn parse(p: &Json) -> Result<AxisParams> {
    Ok(AxisParams {
        value: p.get("valueAxis").map(|v| axis_edit("valueAxis", v)).transpose()?,
        x: p.get("xAxis").map(|v| axis_edit("xAxis", v)).transpose()?,
        error_bars: p.get("errorBars").map(error_edit).transpose()?,
    })
}

fn apply_field<T>(slot: &mut Option<T>, f: Field<T>) {
    match f {
        Field::Keep => {}
        Field::Auto => *slot = None,
        Field::Set(v) => *slot = Some(v),
    }
}

/// Applies the edit to a copy first so a combination that cannot be drawn (a minimum above the
/// maximum, a logarithmic axis reaching zero) is refused and the chart is left as it was.
fn merged(old: &ChartAxis, e: &AxisEdit, name: &str) -> Result<ChartAxis> {
    let mut a = old.clone();
    apply_field(&mut a.min, e.min.clone());
    apply_field(&mut a.max, e.max.clone());
    apply_field(&mut a.major_unit, e.major_unit.clone());
    apply_field(&mut a.log_base, e.log_base.clone());
    apply_field(&mut a.number_format, e.number_format.clone());
    if let (Some(lo), Some(hi)) = (a.min, a.max)
        && lo >= hi
    {
        return Err(bad("chart.set", format!("`{name}.min` must be below `{name}.max`")));
    }
    if a.log_base.is_some() && (a.min.is_some_and(|m| m <= 0.0) || a.max.is_some_and(|m| m <= 0.0)) {
        return Err(bad("chart.set", format!("a logarithmic `{name}` needs a minimum and maximum above zero")));
    }
    Ok(a)
}

/// Checks every change against the chart, then applies them all. Nothing is modified on error.
pub(super) fn validate(c: &Chart, a: &AxisParams) -> Result<()> {
    if let Some(e) = &a.value {
        merged(&c.axes.value, e, "valueAxis")?;
    }
    if let Some(e) = &a.x {
        merged(&c.axes.x, e, "xAxis")?;
    }
    if let Some(ErrorEdit::Set { series: Some(i), .. }) = &a.error_bars
        && *i >= c.series.len()
    {
        return Err(bad("chart.set", "`errorBars.series` is past the last series"));
    }
    Ok(())
}

pub(super) fn apply(c: &mut Chart, a: &AxisParams) -> Result<()> {
    validate(c, a)?;
    if let Some(e) = &a.value {
        c.axes.value = merged(&c.axes.value, e, "valueAxis")?;
    }
    if let Some(e) = &a.x {
        c.axes.x = merged(&c.axes.x, e, "xAxis")?;
    }
    match &a.error_bars {
        None => {}
        Some(ErrorEdit::Remove) => c.series.iter_mut().for_each(|s| s.error_bars = None),
        Some(ErrorEdit::Set { bars, series }) => {
            for (i, s) in c.series.iter_mut().enumerate() {
                if series.is_none_or(|only| only == i) {
                    s.error_bars = Some(bars.clone());
                }
            }
        }
    }
    Ok(())
}
