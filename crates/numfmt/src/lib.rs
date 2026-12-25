// SPDX-License-Identifier: MIT OR Apache-2.0
//! Excel number format codes: how a value shows in a cell, the General format and `TEXT`.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod code;
mod datetime;
mod dec;
mod general;
mod local;
mod number;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use celdas_core::date::DateSystem;
use celdas_core::parse::parse_number_text_in;
use celdas_core::region::{self, Region};
use celdas_core::{CellError, Value};

use crate::code::{Item, Section, System};
use crate::dec::Dec;
use crate::general::push_general;
use crate::number::Out;

pub use crate::general::{format_general_fit, general_width};
pub use crate::local::code_from_local;

/// The longest format code, in characters.
pub const MAX_FORMAT_CODE_CHARS: usize = 255;

/// The longest result `TEXT` gives, in UTF-16 units.
const MAX_TEXT_UNITS: usize = 32_767;
const CACHE_ENTRIES: usize = 64;
const CACHE_CODE_BYTES: usize = 256;

/// A colour named by a format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormatColor {
    Black,
    Blue,
    Cyan,
    Green,
    Magenta,
    Red,
    White,
    Yellow,
    /// `[Color n]` of the legacy palette.
    Indexed(u8),
}

impl FormatColor {
    pub fn rgb(self) -> Option<[u8; 3]> {
        Some(match self {
            FormatColor::Black => [0, 0, 0],
            FormatColor::Blue => [0, 0, 255],
            FormatColor::Cyan => [0, 255, 255],
            FormatColor::Green => [0, 255, 0],
            FormatColor::Magenta => [255, 0, 255],
            FormatColor::Red => [255, 0, 0],
            FormatColor::White => [255, 255, 255],
            FormatColor::Yellow => [255, 255, 0],
            FormatColor::Indexed(n) => return celdas_core::color::indexed_color(n),
        })
    }
}

/// The category a format belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormatKind {
    General,
    Number,
    Currency,
    Accounting,
    Date,
    Time,
    Percentage,
    Fraction,
    Scientific,
    Text,
    Special,
    Custom,
}

/// What a cell shows.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Formatted {
    pub text: String,
    pub color: Option<FormatColor>,
    /// A character to repeat to the column width, and the byte position it goes at.
    pub fill: Option<(char, usize)>,
    pub numeric: bool,
}

#[derive(Debug)]
enum Shape {
    General,
    /// Too long, or not a code at all.
    Invalid,
    Sections {
        sections: Vec<Section>,
        /// How many of them are for numbers; the text section, if any, is the next one.
        numeric: usize,
    },
}

struct Inner {
    code: Box<str>,
    shape: Shape,
}

/// A parsed format code.
#[derive(Clone)]
pub struct NumberFormat(Arc<Inner>);

impl fmt::Debug for NumberFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("NumberFormat").field(&self.0.code).finish()
    }
}

impl PartialEq for NumberFormat {
    fn eq(&self, other: &Self) -> bool {
        self.0.code == other.0.code
    }
}

impl Default for NumberFormat {
    fn default() -> Self {
        NumberFormat::general()
    }
}

fn shape(code: &str) -> Shape {
    if code.chars().nth(MAX_FORMAT_CODE_CHARS).is_some() {
        return Shape::Invalid;
    }
    let trimmed = code.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("general") || code == "checkbox" {
        return Shape::General;
    }
    match code::sections(code) {
        Ok(sections) => {
            let text = sections.len() == 4 || sections.last().is_some_and(|s| s.at);
            let numeric = (sections.len() - usize::from(text)).min(3);
            Shape::Sections { sections, numeric }
        }
        Err(code::Invalid) => Shape::Invalid,
    }
}

/// A quick hash for the cache's short keys. The cache never holds more than [`CACHE_ENTRIES`], so
/// colliding codes from a hostile file cannot make lookups slow.
#[derive(Default)]
struct CodeHasher(u64);

impl CodeHasher {
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl Hasher for CodeHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            self.mix(rest.iter().fold(0, |word, &b| (word << 8) | u64::from(b)));
        }
    }

    /// The byte `str` hashes after its text.
    fn write_u8(&mut self, b: u8) {
        self.mix(u64::from(b));
    }

    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

type Cache = HashMap<Box<str>, NumberFormat, BuildHasherDefault<CodeHasher>>;

thread_local! {
    static CACHE: RefCell<Cache> = const { RefCell::new(HashMap::with_hasher(BuildHasherDefault::new())) };
}

/// Which numeric section shows a value, and whether it needs a minus sign.
struct Choice<'a> {
    section: Option<&'a Section>,
    minus: bool,
}

fn choose(numeric: &[Section], n: f64) -> Choice<'_> {
    let (first, second) = (numeric.first(), numeric.get(1));
    let condition = |s: Option<&Section>| s.and_then(|s| s.condition);
    let (c1, c2) = (condition(first), condition(second));
    if c1.is_some() || c2.is_some() {
        let section = if c1.is_some_and(|c| c.holds(n)) {
            first
        } else if c2.is_some_and(|c| c.holds(n)) {
            second
        } else if c1.is_some() && c2.is_some() {
            numeric.get(2)
        } else if c1.is_some() {
            second
        } else {
            first
        };
        // With two or more sections no minus sign is added.
        return Choice { section, minus: n < 0.0 && (numeric.len() < 2 || section.is_none()) };
    }
    match numeric.len() {
        2.. if n < 0.0 => Choice { section: second, minus: false },
        3.. if n == 0.0 => Choice { section: numeric.get(2), minus: false },
        _ => Choice { section: first, minus: n < 0.0 },
    }
}

/// The General display of a number.
fn general_display(n: f64, region: &Region) -> String {
    let mut text = String::with_capacity(24);
    if n < 0.0 {
        text.push('-');
    }
    push_general(&mut text, n.abs(), 11, region.decimal);
    text
}

/// The text a region shows for a system date or time format, if it differs from the code.
fn system_code(code: &str, section: &Section, region: &'static Region) -> Option<&'static str> {
    if region.tag == region::default_region().tag {
        return None;
    }
    match section.system {
        Some(System::LongDate) => Some(region.long_date),
        Some(System::LongTime) => Some(region.long_time),
        None if code.eq_ignore_ascii_case("m/d/yyyy") => Some(region.short_date),
        None if code.eq_ignore_ascii_case("m/d/yyyy h:mm") || code.eq_ignore_ascii_case("m/d/yy h:mm") => Some(region.datetime),
        None => None,
    }
}

/// A number as one section shows it. False when a date is outside what it can show.
fn render(out: &mut Out, code: &str, section: &Section, n: f64, sys: DateSystem, region: &'static Region) -> (bool, bool) {
    if section.is_date() {
        let shown = match system_code(code, section, region) {
            Some(own) => {
                let format = NumberFormat::parse_cached(own);
                match &format.0.shape {
                    Shape::Sections { sections, .. } => sections.first().and_then(|s| datetime::date(out, s, n, sys, region)),
                    _ => None,
                }
            }
            None => datetime::date(out, section, n, sys, region),
        };
        // Elapsed time keeps its minus even when it rounds to nothing.
        return (shown.is_some(), false);
    }
    if section.general || section.at {
        number::general(out, section, n.abs(), region);
        return (true, n == 0.0);
    }
    let zero = number::number(out, section, n.abs(), region);
    (true, zero)
}

/// A number as a whole format shows it; the flag is true when it only fits as `########`.
fn format_number(fmt: &NumberFormat, n: f64, sys: DateSystem) -> (Formatted, bool) {
    let region = region::current();
    let shown = |text| Formatted { text, color: None, fill: None, numeric: true };
    if !n.is_finite() {
        return (Formatted { text: CellError::Num.as_str().to_string(), ..Formatted::default() }, false);
    }
    let Shape::Sections { sections, numeric } = &fmt.0.shape else {
        return (shown(general_display(n, region)), false);
    };
    let numeric = sections.get(..*numeric).unwrap_or_default();
    let choice = choose(numeric, n);
    let Some(section) = choice.section else {
        return (shown(general_display(n, region)), false);
    };
    let mut out = Out { text: String::with_capacity(32), fill: None };
    let (fits, zero) = render(&mut out, &fmt.0.code, section, n, sys, region);
    if !fits {
        return (Formatted { color: section.color, ..shown("########".to_string()) }, true);
    }
    if choice.minus && !zero {
        out.text.insert(0, '-');
        if let Some((_, at)) = &mut out.fill {
            *at += 1;
        }
    }
    (Formatted { text: out.text, color: section.color, fill: out.fill, numeric: true }, false)
}

/// The section for text, if the format has one.
fn text_section(fmt: &NumberFormat) -> Option<&Section> {
    match &fmt.0.shape {
        Shape::Sections { sections, numeric } => sections.get(*numeric),
        _ => None,
    }
}

/// Text as a format shows it.
fn format_text(fmt: &NumberFormat, text: &str) -> Formatted {
    let Some(section) = text_section(fmt) else {
        return Formatted { text: text.to_string(), ..Formatted::default() };
    };
    let mut out = String::with_capacity(text.len() + 8);
    let mut fill = None;
    let mut chars = section.source.chars();
    // A result this long is past what a cell holds, whatever the code still says.
    while out.len() <= 4 * MAX_TEXT_UNITS {
        let Some(c) = chars.next() else { break };
        let rest = chars.as_str();
        match c {
            '"' => {
                let (quoted, after) = rest.split_once('"').unwrap_or((rest, ""));
                out.push_str(quoted);
                chars = after.chars();
            }
            '\\' => out.extend(chars.next()),
            '_' => {
                if chars.next().is_some() {
                    out.push(' ');
                }
            }
            '*' => {
                if let Some(x) = chars.next() {
                    fill = Some((x, out.len()));
                }
            }
            '[' => match rest.split_once(']') {
                Some((item, after)) => {
                    if let Some(tag) = item.strip_prefix('$') {
                        out.push_str(tag.split_once('-').map_or(tag, |t| t.0));
                    }
                    chars = after.chars();
                }
                None => out.push('['),
            },
            '@' => out.push_str(text),
            'g' | 'G' if rest.get(..6).is_some_and(|r| r.eq_ignore_ascii_case("eneral")) => {
                out.push_str(text);
                chars = rest.get(6..).unwrap_or_default().chars();
            }
            ';' => break,
            _ => out.push(c),
        }
    }
    Formatted { text: out, color: section.color, fill, numeric: false }
}

/// How a value shows under a format.
pub fn format_value(v: &Value, fmt: &NumberFormat, sys: DateSystem) -> Formatted {
    let plain = |text: &str| Formatted { text: text.to_string(), ..Formatted::default() };
    match v {
        Value::Empty => Formatted::default(),
        Value::Number(n) => format_number(fmt, *n, sys).0,
        Value::Bool(b) => plain(if *b { "TRUE" } else { "FALSE" }),
        Value::Error(e) => plain(e.as_str()),
        Value::Text(t) => format_text(fmt, t),
        Value::Array(a) => match a.get(0, 0) {
            Some(Value::Array(_)) | None => Formatted::default(),
            Some(first) => format_value(first, fmt, sys),
        },
    }
}

/// The `TEXT` function.
pub fn text_function(v: &Value, code: &str, sys: DateSystem) -> Result<String, CellError> {
    if code.is_empty() {
        return Ok(String::new());
    }
    if let Value::Error(e) = v {
        return Err(*e);
    }
    let fmt = NumberFormat::parse_cached(code);
    if matches!(fmt.0.shape, Shape::Invalid) {
        return Err(CellError::Value);
    }
    let number = |n: f64| {
        if !n.is_finite() {
            return Err(CellError::Num);
        }
        match format_number(&fmt, n, sys) {
            (_, true) => Err(CellError::Value),
            (shown, false) => Ok(shown.text),
        }
    };
    let text = match v {
        Value::Empty => number(0.0)?,
        Value::Number(n) => number(*n)?,
        Value::Bool(b) => format_text(&fmt, if *b { "TRUE" } else { "FALSE" }).text,
        Value::Error(e) => return Err(*e),
        Value::Text(t) => match parse_number_text_in(t, sys) {
            Some(n) => number(n)?,
            None => format_text(&fmt, t).text,
        },
        Value::Array(a) => match a.get(0, 0) {
            Some(Value::Array(_)) | None => String::new(),
            Some(first) => return text_function(first, code, sys),
        },
    };
    // A UTF-16 unit is never more than three bytes of UTF-8.
    if text.len() > MAX_TEXT_UNITS && text.encode_utf16().count() > MAX_TEXT_UNITS {
        return Err(CellError::Value);
    }
    Ok(text)
}

/// `TEXT` with a code written the way the current region writes it.
pub fn text_function_local(v: &Value, code: &str, sys: DateSystem) -> Result<String, CellError> {
    text_function(v, &code_from_local(code, region::current()), sys)
}

impl NumberFormat {
    /// Reads a format code. A code that makes no sense shows as General.
    pub fn parse(code: &str) -> NumberFormat {
        NumberFormat(Arc::new(Inner { code: code.into(), shape: shape(code) }))
    }

    /// Like [`NumberFormat::parse`], remembering recent codes of this thread.
    pub fn parse_cached(code: &str) -> NumberFormat {
        if code.len() > CACHE_CODE_BYTES {
            return NumberFormat::parse(code);
        }
        CACHE.with(|cache| {
            if let Some(found) = cache.borrow().get(code) {
                return found.clone();
            }
            let parsed = NumberFormat::parse(code);
            let mut cache = cache.borrow_mut();
            if cache.len() >= CACHE_ENTRIES {
                cache.clear();
            }
            cache.insert(code.into(), parsed.clone());
            parsed
        })
    }

    pub fn general() -> NumberFormat {
        NumberFormat::parse_cached("General")
    }

    /// The code as given.
    pub fn code(&self) -> &str {
        &self.0.code
    }

    pub fn is_general(&self) -> bool {
        !matches!(self.0.shape, Shape::Sections { .. })
    }

    fn numeric(&self) -> &[Section] {
        match &self.0.shape {
            Shape::Sections { sections, numeric } => sections.get(..*numeric).unwrap_or_default(),
            _ => &[],
        }
    }

    /// Whether any numeric section shows parts of a date or time.
    pub fn is_date(&self) -> bool {
        self.numeric().iter().any(Section::is_date)
    }

    /// Whether the section showing `value` has a calendar part and a time part; `None` when it
    /// is not a date or time of day.
    pub fn date_shape(&self, value: f64) -> Option<(bool, bool)> {
        let section = choose(self.numeric(), value).section?;
        (section.is_date() && !section.elapsed).then_some((section.calendar_parts, section.time_parts))
    }

    pub fn is_percent(&self) -> bool {
        self.numeric().iter().any(Section::has_percent)
    }

    /// Whether the format has only a text section.
    pub fn is_text(&self) -> bool {
        matches!(&self.0.shape, Shape::Sections { numeric: 0, .. })
    }

    pub fn kind(&self) -> FormatKind {
        if self.is_general() {
            return FormatKind::General;
        }
        if self.is_text() {
            return FormatKind::Text;
        }
        const SPECIAL: [&str; 4] = ["00000", "00000-0000", "[<=9999999]###-####;(###) ###-####", "000-00-0000"];
        if SPECIAL.contains(&self.code()) {
            return FormatKind::Special;
        }
        let Some(s) = self.numeric().first() else { return FormatKind::Custom };
        if s.general {
            FormatKind::General
        } else if s.at {
            FormatKind::Text
        } else if s.calendar_parts {
            FormatKind::Date
        } else if s.time_parts {
            FormatKind::Time
        } else if s.layout.fraction.is_some() {
            FormatKind::Fraction
        } else if s.layout.scientific {
            FormatKind::Scientific
        } else if s.has_percent() {
            FormatKind::Percentage
        } else if !s.items.iter().any(|i| matches!(i, Item::Digit(_))) {
            FormatKind::Custom
        } else if s.has_fill() {
            FormatKind::Accounting
        } else if s.currency {
            FormatKind::Currency
        } else {
            FormatKind::Number
        }
    }

    /// The number the format shows, as a number: Excel's "precision as displayed".
    pub fn round_as_displayed(&self, n: f64) -> f64 {
        let Shape::Sections { sections, numeric: count } = &self.0.shape else { return n };
        if !n.is_finite() {
            return n;
        }
        let numeric = sections.get(..*count).unwrap_or_default();
        // A lone conditional section says nothing about negatives.
        if n < 0.0 && sections.len() == 1 && numeric.first().is_some_and(|s| s.condition.is_some()) {
            return n;
        }
        let by_sign = match numeric.len() {
            2.. if n < 0.0 => 1,
            3.. if n == 0.0 => 2,
            _ => 0,
        };
        // An empty section passes to the next.
        let Some(section) = numeric.iter().skip(by_sign).find(|s| !s.items.is_empty()) else { return n };
        let layout = &section.layout;
        if section.is_date() || section.general || section.at || !layout.digits || (layout.scientific && section.has_percent()) {
            return n;
        }
        let rounded = if let Some(f) = layout.fraction {
            number::round_fraction(f, layout.integers > 0, n.abs(), 2 * layout.percent - 3 * layout.scale)
        } else {
            let mut value = Dec::new(n.abs());
            if layout.scientific {
                let figures = 1 + layout.decimals.min(20) as i32;
                value.round(figures - 1 - value.exponent());
            } else {
                let by = 2 * layout.percent - 3 * layout.scale;
                value.shift(by);
                value.round(layout.decimals.min(400) as i32);
                value.shift(-by);
            }
            value.to_f64()
        };
        // Rounding the largest numbers up can overflow.
        match rounded {
            0.0 => 0.0,
            r if r.is_finite() => r.copysign(n),
            _ => n,
        }
    }
}
