//! Value-axis scaling ("nice numbers") and label formatting.

use celdas_core::{DateSystem, Value, number_to_text};
use celdas_model::ChartAxis;
use celdas_numfmt::{NumberFormat, format_value};

/// Largest magnitude we plot; bigger values are clamped so ranges stay finite.
pub(crate) const MAX_ABS: f64 = 1e300;

/// A linear axis scale: `min..=max` with gridlines every `step`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// Logarithmic axis with this base: `min` and `max` are positive and `step` is unused.
    pub log: Option<f64>,
}

impl Scale {
    /// A linear scale.
    pub const fn linear(min: f64, max: f64, step: f64) -> Scale {
        Scale { min, max, step, log: None }
    }
    /// The step General-format labels take their decimals from: none on a logarithmic axis,
    /// whose labels are powers of the base.
    pub fn label_step(&self) -> Option<f64> {
        self.log.is_none().then_some(self.step)
    }
    /// Tick values from `min` to `max` (at most 51).
    pub fn ticks(&self) -> Vec<f64> {
        if let Some(base) = self.log {
            return self.log_ticks(base);
        }
        let span = self.max - self.min;
        if !(span.is_finite() && self.step.is_finite() && self.step > 0.0 && span > 0.0) {
            return vec![self.min];
        }
        let n = ((span / self.step).round() as i64).clamp(1, 50);
        (0..=n)
            .map(|i| {
                let v = self.min + i as f64 * self.step;
                // Snap away accumulated float error, but only onto a multiple of the step that is
                // really that close: a `min` off the step grid must keep its own ticks.
                let snapped = (v / self.step).round() * self.step;
                let v = if (snapped - v).abs() < self.step * 1e-9 { snapped } else { v };
                if v.abs() < self.step * 1e-9 { 0.0 } else { v }
            })
            .collect()
    }
    /// Powers of `base` inside the axis; the two ends when none falls inside.
    fn log_ticks(&self, base: f64) -> Vec<f64> {
        let k0 = (self.min.ln() / base.ln() - 1e-9).ceil();
        let k1 = (self.max.ln() / base.ln() + 1e-9).floor();
        if !(k0.is_finite() && k1.is_finite()) || k1 < k0 {
            return vec![self.min, self.max];
        }
        let k1 = k1.min(k0 + 50.0);
        (0..=((k1 - k0) as i64)).map(|i| base.powf(k0 + i as f64)).collect()
    }
    /// Position of `v` along the axis, 0 at `min`, 1 at `max` (clamped to a sane band).
    pub fn frac(&self, v: f64) -> f32 {
        if self.log.is_some() {
            let (lo, hi) = (self.min.ln(), self.max.ln());
            let span = hi - lo;
            // Zero and negatives have no logarithm: they sit on the axis's lower end.
            if !(span.is_finite() && span > 0.0 && v.is_finite() && v > 0.0) {
                return 0.0;
            }
            return (((v.ln() - lo) / span).clamp(0.0, 1.5)) as f32;
        }
        let span = self.max - self.min;
        if !(span.is_finite() && span > 0.0 && v.is_finite()) {
            return 0.0;
        }
        (((v - self.min) / span).clamp(-0.5, 1.5)) as f32
    }
}

pub(crate) fn clean(v: f64) -> f64 {
    if v.is_finite() { v.clamp(-MAX_ABS, MAX_ABS) } else { 0.0 }
}

/// Picks a "nice" scale (steps of 1, 2 or 5 × 10ⁿ, 4–9 gridlines) covering `lo..=hi`.
///
/// `force_zero` always includes 0 (columns, bars, areas). Otherwise 0 is still included when the
/// data sits reasonably close to it (min below 5/6 of max), like common spreadsheet behaviour.
/// A little headroom is added past the data so the extreme value doesn't touch the frame.
pub fn nice_scale(lo: f64, hi: f64, force_zero: bool) -> Scale {
    let (mut lo, mut hi) = (clean(lo), clean(hi));
    if lo > hi {
        std::mem::swap(&mut lo, &mut hi);
    }
    if force_zero || (lo > 0.0 && lo < hi * 5.0 / 6.0) || lo == hi {
        lo = lo.min(0.0);
    }
    if force_zero || (hi < 0.0 && hi > lo * 5.0 / 6.0) || lo == hi {
        hi = hi.max(0.0);
    }
    if lo == hi {
        // Both zero.
        return Scale::linear(0.0, 1.0, 0.2);
    }
    let range = hi - lo;
    if hi > 0.0 {
        hi += range * 0.05;
    }
    if lo < 0.0 {
        lo -= range * 0.05;
    }
    let range = hi - lo;
    if !range.is_finite() || range <= 0.0 {
        return Scale::linear(0.0, 1.0, 0.2);
    }
    let e = (range / 8.0).log10().floor();
    let mut chosen = None;
    'outer: for k in [e - 1.0, e, e + 1.0, e + 2.0] {
        let p = 10f64.powf(k);
        for m in [1.0, 2.0, 5.0] {
            let s = m * p;
            if !(s.is_finite() && s > 0.0) {
                continue;
            }
            let intervals = (hi / s - 1e-9).ceil() - (lo / s + 1e-9).floor();
            if intervals <= 8.0 {
                chosen = Some(s);
                break 'outer;
            }
        }
    }
    let step = chosen.unwrap_or(range);
    let mut min = (lo / step + 1e-9).floor() * step;
    let mut max = (hi / step - 1e-9).ceil() * step;
    if min.abs() < step * 1e-9 {
        min = 0.0;
    }
    if max.abs() < step * 1e-9 {
        max = 0.0;
    }
    if !(min.is_finite() && max.is_finite()) || max <= min {
        return Scale::linear(lo, hi, range);
    }
    Scale::linear(min, max, step)
}

/// The smallest 1, 2 or 5 × 10ⁿ step that splits `range` into at most eight intervals.
fn nice_step(range: f64) -> f64 {
    if !(range.is_finite() && range > 0.0) {
        return 1.0;
    }
    let e = (range / 8.0).log10().floor();
    for k in [e - 1.0, e, e + 1.0, e + 2.0] {
        for m in [1.0, 2.0, 5.0] {
            let s = m * 10f64.powf(k);
            if s.is_finite() && s > 0.0 && range / s <= 8.0 + 1e-9 {
                return s;
            }
        }
    }
    range
}

/// Axis scale for data spanning `lo..=hi` honouring the chart's axis options: fixed minimum,
/// maximum and major unit, and a logarithmic scale. Options that can't apply (a minimum at or
/// above the maximum, a unit that is not positive, a log axis over data with no positive value)
/// fall back to the automatic scale rather than drawing nothing.
pub fn scale_for(lo: f64, hi: f64, force_zero: bool, ax: &ChartAxis) -> Scale {
    let finite = |v: &Option<f64>| v.filter(|v| v.is_finite());
    if let Some(base) = finite(&ax.log_base).filter(|b| (2.0..=1000.0).contains(b))
        && let Some(sc) = log_scale(lo, hi, base, ax)
    {
        return sc;
    }
    let auto = nice_scale(lo, hi, force_zero);
    let (min_o, max_o) = (finite(&ax.min), finite(&ax.max));
    let unit = finite(&ax.major_unit).filter(|u| *u > 0.0);
    if min_o.is_none() && max_o.is_none() && unit.is_none() {
        return auto;
    }
    let mut min = min_o.unwrap_or(auto.min);
    let mut max = max_o.unwrap_or(auto.max);
    if max.is_nan() || min.is_nan() || max <= min {
        return auto;
    }
    let step = match unit {
        Some(u) if (max - min) / u <= 1000.0 => u,
        _ if min_o.is_some() || max_o.is_some() => nice_step(max - min),
        _ => auto.step,
    };
    // An automatic end stays on the step grid, as Excel keeps it when only the unit changes.
    if min_o.is_none() {
        min = (min / step + 1e-9).floor() * step;
    }
    if max_o.is_none() {
        max = (max / step - 1e-9).ceil() * step;
    }
    if !(min.is_finite() && max.is_finite() && max > min) {
        return auto;
    }
    Scale::linear(clean(min), clean(max), step)
}

/// Logarithmic scale: powers of `base` around the data unless an end is fixed (a fixed end must
/// be positive). `None` when the data has no positive value to anchor it.
fn log_scale(lo: f64, hi: f64, base: f64, ax: &ChartAxis) -> Option<Scale> {
    let (lo, hi) = (clean(lo), clean(hi));
    let pos = |v: Option<f64>| v.filter(|v| v.is_finite() && *v > 0.0);
    let log = |v: f64| v.ln() / base.ln();
    let min = pos(ax.min).or_else(|| {
        let anchor = if lo > 0.0 {
            lo
        } else if hi > 0.0 {
            hi / base.powi(3)
        } else {
            return None;
        };
        Some(base.powf(log(anchor).floor()))
    })?;
    let max = pos(ax.max).or_else(|| (hi > 0.0).then(|| base.powf(log(hi).ceil())))?;
    let max = if max > min { max } else { min * base };
    (min.is_finite() && max.is_finite()).then_some(Scale { min, max, step: min, log: Some(base) })
}

/// A number format prepared once and reused for many labels.
pub(crate) struct Fmt {
    general: bool,
    fmt: NumberFormat,
}

impl Fmt {
    pub fn new(code: &str) -> Fmt {
        let t = code.trim();
        let general = t.is_empty() || t.eq_ignore_ascii_case("general");
        Fmt { general, fmt: NumberFormat::parse_cached(if general { "General" } else { t }) }
    }
    /// Formats `v`; `step` (axis labels) fixes the decimals for General.
    pub fn format(&self, v: f64, step: Option<f64>) -> String {
        let mut v = clean(v);
        if let Some(s) = step
            && s > 0.0
            && (v / s).abs() < 1e-9
        {
            v = 0.0;
        }
        if self.general {
            return celdas_core::localize_number(general_text(v, step));
        }
        let mut t = format_value(&Value::Number(v), &self.fmt, DateSystem::D1900).text;
        if t.chars().count() > 40 {
            t = t.chars().take(40).collect();
        }
        t
    }
}

fn general_text(v: f64, step: Option<f64>) -> String {
    if v == 0.0 {
        return "0".into();
    }
    match step {
        Some(s) if s.is_finite() && s > 0.0 && v.abs() < 1e11 && v.abs() >= 1e-9 => {
            let d = (-s.log10().floor()).clamp(0.0, 10.0) as usize;
            let t = format!("{:.*}", d, v);
            if t.trim_start_matches('-').chars().all(|c| c == '0' || c == '.') { "0".into() } else { t }
        }
        _ => number_to_text(v),
    }
}

/// Formats a number with a format code (General shows up to the precision implied by `step`).
pub fn format_number(v: f64, code: &str, step: Option<f64>) -> String {
    Fmt::new(code).format(v, step)
}
