// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a cell holds, how it converts, and how two values compare.

mod collate;

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

pub use collate::compare_text;

use crate::date::DateSystem;
use crate::digits::{Tie, digits15, write_digits};
use crate::{parse, region};

/// An Excel error value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CellError {
    Null,
    Div0,
    Value,
    Ref,
    Name,
    Num,
    NA,
    GettingData,
    Spill,
    Calc,
    Circ,
    Python,
    Busy,
    Timeout,
    Blocked,
}

impl CellError {
    /// Every error a formula can name: all of them but `#CIRC!`.
    pub const ALL: [CellError; 14] = [
        CellError::Null,
        CellError::Div0,
        CellError::Value,
        CellError::Ref,
        CellError::Name,
        CellError::Num,
        CellError::NA,
        CellError::GettingData,
        CellError::Spill,
        CellError::Calc,
        CellError::Python,
        CellError::Busy,
        CellError::Timeout,
        CellError::Blocked,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            CellError::Null => "#NULL!",
            CellError::Div0 => "#DIV/0!",
            CellError::Value => "#VALUE!",
            CellError::Ref => "#REF!",
            CellError::Name => "#NAME?",
            CellError::Num => "#NUM!",
            CellError::NA => "#N/A",
            CellError::GettingData => "#GETTING_DATA",
            CellError::Spill => "#SPILL!",
            CellError::Calc => "#CALC!",
            CellError::Circ => "#CIRC!",
            CellError::Python => "#PYTHON!",
            CellError::Busy => "#BUSY!",
            CellError::Timeout => "#TIMEOUT!",
            CellError::Blocked => "#BLOCKED!",
        }
    }

    /// The `ERROR.TYPE` number.
    pub fn code(&self) -> u32 {
        match self {
            CellError::Null => 1,
            CellError::Div0 => 2,
            CellError::Value => 3,
            CellError::Ref => 4,
            CellError::Name => 5,
            CellError::Num => 6,
            CellError::NA => 7,
            CellError::GettingData => 8,
            CellError::Spill => 9,
            CellError::Blocked => 11,
            CellError::Calc => 14,
            CellError::Circ => 15,
            CellError::Python => 19,
            CellError::Busy => 20,
            CellError::Timeout => 21,
        }
    }

    /// The error with this name, in any ASCII case.
    pub fn parse(s: &str) -> Option<CellError> {
        if !s.starts_with('#') {
            return None;
        }
        Self::ALL.into_iter().chain([CellError::Circ]).find(|e| e.as_str().eq_ignore_ascii_case(s))
    }
}

impl fmt::Display for CellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A rectangle of values, row by row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Array {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<Value>,
}

impl Array {
    /// `None` for a zero dimension or when `data` is not `rows * cols` long.
    pub fn new(rows: usize, cols: usize, data: Vec<Value>) -> Option<Array> {
        let len = rows.checked_mul(cols)?;
        (len != 0 && len == data.len()).then_some(Array { rows, cols, data })
    }

    pub fn filled(rows: usize, cols: usize, v: Value) -> Array {
        let (rows, cols) = (rows.max(1), cols.max(1));
        Array { rows, cols, data: vec![v; rows.saturating_mul(cols)] }
    }

    pub fn scalar(v: Value) -> Array {
        Array { rows: 1, cols: 1, data: vec![v] }
    }

    /// One column; an empty one is a single `#CALC!`.
    pub fn column(v: Vec<Value>) -> Array {
        if v.is_empty() {
            return Array::scalar(Value::Error(CellError::Calc));
        }
        Array { rows: v.len(), cols: 1, data: v }
    }

    /// One row; an empty one is a single `#CALC!`.
    pub fn row(v: Vec<Value>) -> Array {
        if v.is_empty() {
            return Array::scalar(Value::Error(CellError::Calc));
        }
        Array { rows: 1, cols: v.len(), data: v }
    }

    pub fn get(&self, r: usize, c: usize) -> Option<&Value> {
        if r >= self.rows || c >= self.cols {
            return None;
        }
        self.data.get(r.checked_mul(self.cols)?.checked_add(c)?)
    }

    /// Like [`Array::get`], but a single row or column repeats. Outside is `#N/A`.
    pub fn get_broadcast(&self, r: usize, c: usize) -> Value {
        let r = if self.rows == 1 { 0 } else { r };
        let c = if self.cols == 1 { 0 } else { c };
        self.get(r, c).cloned().unwrap_or(Value::Error(CellError::NA))
    }

    pub fn transpose(&self) -> Array {
        let mut data = Vec::with_capacity(self.data.len());
        for c in 0..self.cols {
            data.extend(self.data.iter().skip(c).step_by(self.cols.max(1)).take(self.rows).cloned());
        }
        Array { rows: self.cols, cols: self.rows, data }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Value> {
        self.data.iter()
    }
}

/// The content of a cell, or what a formula returns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v")]
pub enum Value {
    #[default]
    Empty,
    Number(f64),
    Text(Arc<str>),
    Bool(bool),
    Error(CellError),
    Array(Arc<Array>),
}

impl From<f64> for Value {
    fn from(v: f64) -> Value {
        Value::Number(v)
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Value {
        Value::Bool(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Value {
        Value::text(v)
    }
}

impl From<String> for Value {
    fn from(v: String) -> Value {
        Value::text(v)
    }
}

impl From<CellError> for Value {
    fn from(v: CellError) -> Value {
        Value::Error(v)
    }
}

impl From<Array> for Value {
    fn from(v: Array) -> Value {
        Value::Array(Arc::new(v))
    }
}

impl Value {
    /// A number result: non-finite is `#NUM!`, `-0` is `0`.
    pub fn number(v: f64) -> Value {
        if !v.is_finite() {
            Value::Error(CellError::Num)
        } else if v == 0.0 {
            Value::Number(0.0)
        } else {
            Value::Number(v)
        }
    }

    pub fn text(s: impl Into<Arc<str>>) -> Value {
        Value::Text(s.into())
    }

    pub fn is_empty(&self) -> bool {
        matches!(self, Value::Empty)
    }

    pub fn is_error(&self) -> bool {
        matches!(self, Value::Error(_))
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Number(_))
    }

    pub fn is_text(&self) -> bool {
        matches!(self, Value::Text(_))
    }

    pub fn as_error(&self) -> Option<CellError> {
        match self {
            Value::Error(e) => Some(*e),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The top-left element of an array, any other value itself.
    pub fn scalar(&self) -> Value {
        match self {
            Value::Array(a) => a.data.first().cloned().unwrap_or_default(),
            other => other.clone(),
        }
    }

    /// The value a conversion reads: arrays stand for their first element.
    fn first(&self) -> &Value {
        let mut v = self;
        while let Value::Array(a) = v {
            v = a.data.first().unwrap_or(&Value::Empty);
        }
        v
    }

    pub fn to_number(&self) -> Result<f64, CellError> {
        self.to_number_in(DateSystem::D1900)
    }

    /// Like [`Value::to_number`], with dates in text read in the given date system.
    pub fn to_number_in(&self, sys: DateSystem) -> Result<f64, CellError> {
        match self.first() {
            Value::Number(n) => Ok(*n),
            Value::Text(t) => parse::parse_number_text_in(t, sys).ok_or(CellError::Value),
            Value::Bool(b) => Ok(f64::from(*b)),
            Value::Error(e) => Err(*e),
            Value::Empty | Value::Array(_) => Ok(0.0),
        }
    }

    pub fn to_text(&self) -> Result<String, CellError> {
        match self.first() {
            Value::Number(n) => Ok(number_to_local_text(*n)),
            Value::Text(t) => Ok(t.to_string()),
            Value::Bool(b) => Ok(bool_text(*b).to_string()),
            Value::Error(e) => Err(*e),
            Value::Empty | Value::Array(_) => Ok(String::new()),
        }
    }

    pub fn to_bool(&self) -> Result<bool, CellError> {
        match self.first() {
            Value::Number(n) => Ok(*n != 0.0),
            Value::Text(t) if t.eq_ignore_ascii_case("true") => Ok(true),
            Value::Text(t) if t.eq_ignore_ascii_case("false") => Ok(false),
            Value::Text(_) => Err(CellError::Value),
            Value::Bool(b) => Ok(*b),
            Value::Error(e) => Err(*e),
            Value::Empty | Value::Array(_) => Ok(false),
        }
    }

    /// [`Value::display`] as US English writes it, whatever the current region.
    pub fn canonical_text(&self) -> String {
        match self {
            Value::Number(n) => number_to_text(*n),
            Value::Array(_) => region::with(region::default_region(), || self.display()),
            _ => self.display(),
        }
    }

    /// The text to show: an error's name, else [`Value::to_text`].
    pub fn display(&self) -> String {
        match self {
            Value::Error(e) => e.as_str().to_string(),
            _ => self.to_text().unwrap_or_default(),
        }
    }
}

fn bool_text(b: bool) -> &'static str {
    if b { "TRUE" } else { "FALSE" }
}

/// Numbers that agree to fifteen significant digits are equal.
pub fn compare_numbers(a: f64, b: f64) -> Ordering {
    let order = if a < b {
        Ordering::Less
    } else if a > b {
        Ordering::Greater
    } else if a == b {
        return Ordering::Equal;
    } else {
        a.total_cmp(&b)
    };
    let scale = a.abs().max(b.abs());
    // Far enough apart that rounding cannot bring them together.
    if (a - b).abs() > scale * 1e-13 && scale > 1e-290 {
        return order;
    }
    compare_close(a, b, order)
}

/// `order`, unless the two agree to fifteen significant digits.
#[inline(never)]
fn compare_close(a: f64, b: f64, order: Ordering) -> Ordering {
    let same = a.is_finite() && b.is_finite() && (a < 0.0) == (b < 0.0) && digits15(a, Tie::Even) == digits15(b, Tie::Even);
    if same { Ordering::Equal } else { order }
}

fn rank(v: &Value) -> u8 {
    match v {
        Value::Empty => 0,
        Value::Number(_) => 1,
        Value::Text(_) => 2,
        Value::Bool(_) => 3,
        Value::Error(_) => 4,
        Value::Array(_) => 5,
    }
}

/// The order formulas use: numbers, text, logicals, errors. An empty cell stands for `0`, `""` or
/// `FALSE`, whichever the other side is.
pub fn compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => compare_numbers(*x, *y),
        (Value::Text(x), Value::Text(y)) => compare_text(x, y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Error(x), Value::Error(y)) => x.code().cmp(&y.code()),
        (Value::Empty, Value::Number(y)) => compare_numbers(0.0, *y),
        (Value::Number(x), Value::Empty) => compare_numbers(*x, 0.0),
        (Value::Empty, Value::Text(y)) => compare_text("", y),
        (Value::Text(x), Value::Empty) => compare_text(x, ""),
        (Value::Empty, Value::Bool(y)) => false.cmp(y),
        (Value::Bool(x), Value::Empty) => x.cmp(&false),
        _ => rank(a).cmp(&rank(b)),
    }
}

/// The order a sort uses: blanks last and all errors alike.
pub fn sort_compare(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Empty, Value::Empty) | (Value::Error(_), Value::Error(_)) => Ordering::Equal,
        (Value::Empty, _) => Ordering::Greater,
        (_, Value::Empty) => Ordering::Less,
        _ => compare(a, b),
    }
}

/// The text of a number in a formula (`=A1&""`): at most fifteen significant digits.
pub fn number_to_text(n: f64) -> String {
    if !n.is_finite() || n == 0.0 {
        return "0".to_string();
    }
    let a = n.abs();
    if a < 1e15 && n.fract() == 0.0 {
        return (n as i64).to_string();
    }
    let (d, x) = digits15(a, Tie::Even);
    let mut buf = [0u8; 15];
    let len = write_digits(d, &mut buf);
    let digits = buf.get(..len).unwrap_or_default();
    let mut out = String::with_capacity(24);
    if n < 0.0 {
        out.push('-');
    }
    if x >= 15 || a < 1e-9 {
        push_scientific(&mut out, digits, x);
    } else if x >= 0 {
        let point = x as usize + 1;
        out.extend((0..point).map(|i| char::from(*digits.get(i).unwrap_or(&b'0'))));
        if len > point {
            out.push('.');
            out.extend(digits.iter().skip(point).map(|&b| char::from(b)));
        }
    } else {
        out.push_str("0.");
        out.extend((1..-x).map(|_| '0'));
        out.extend(digits.iter().map(|&b| char::from(b)));
    }
    out
}

/// `d.ddd` then `E`, the sign and at least two exponent digits.
fn push_scientific(out: &mut String, digits: &[u8], exponent: i32) {
    for (i, &b) in digits.iter().enumerate() {
        if i == 1 {
            out.push('.');
        }
        out.push(char::from(b));
    }
    out.push('E');
    out.push(if exponent < 0 { '-' } else { '+' });
    let e = exponent.unsigned_abs();
    if e < 10 {
        out.push('0');
    }
    out.push_str(&e.to_string());
}

/// Removes trailing zeros and then a trailing point from a decimal string; `-0` becomes `0`.
pub fn trim_decimal(s: &str) -> String {
    let t = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s };
    if t == "-0" { "0".to_string() } else { t.to_string() }
}

/// `n` in scientific notation with up to `sig` significant digits, as `1.5E+15`.
pub fn sci_text(n: f64, sig: usize) -> String {
    let text = format!("{n:.*e}", sig.clamp(1, 100) - 1);
    let Some((mantissa, exponent)) = text.split_once('e') else { return text };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{}E{sign}{:02}", trim_decimal(mantissa), exponent.unsigned_abs())
}

/// Writes the point of a number's text the current region's way.
pub fn localize_number(text: String) -> String {
    let decimal = region::current().decimal;
    if decimal == '.' || !text.contains('.') { text } else { text.replace('.', decimal.encode_utf8(&mut [0; 4])) }
}

pub fn number_to_local_text(n: f64) -> String {
    localize_number(number_to_text(n))
}
