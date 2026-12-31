// SPDX-License-Identifier: MIT OR Apache-2.0
//! What typed, pasted or imported text becomes: a number, date or time with the format the cell
//! takes on, a boolean, an error, or the text itself.

use crate::date::{self, DateSystem};
use crate::region::{self, DateOrder, Region};
use crate::value::{CellError, Value};

/// The value of some text, and the number format a cell holding it takes on.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub value: Value,
    pub format: Option<&'static str>,
}

type Number = (f64, Option<&'static str>);

/// Longer text than this is never a date or a time.
const MAX_DATE_LEN: usize = 255;

/// Reads text as US English.
pub fn parse_input(s: &str, sys: DateSystem) -> Parsed {
    parse_input_in(s, sys, region::default_region())
}

/// Reads text in the region set for typed input.
pub fn parse_entry(s: &str, sys: DateSystem) -> Parsed {
    parse_input_in(s, sys, region::entry())
}

/// Reads text in a region.
pub fn parse_input_in(s: &str, sys: DateSystem, region: &Region) -> Parsed {
    let plain = |value| Parsed { value, format: None };
    if s.is_empty() {
        return plain(Value::Empty);
    }
    if let Some(rest) = s.strip_prefix('\'') {
        return plain(Value::text(rest));
    }
    let t = s.trim();
    if t.eq_ignore_ascii_case("true") {
        return plain(Value::Bool(true));
    }
    if t.eq_ignore_ascii_case("false") {
        return plain(Value::Bool(false));
    }
    if let Some(error) = CellError::parse(t) {
        return plain(Value::Error(error));
    }
    match numeric(t, sys, region) {
        Some((n, format)) => Parsed { value: Value::Number(n), format },
        None => plain(Value::text(s)),
    }
}

/// A number, time, date or fraction in trimmed text.
fn numeric(t: &str, sys: DateSystem, r: &Region) -> Option<Number> {
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    number(t, r).or_else(|| time(t, r).map(with_time_format)).or_else(|| date_value(t, sys, r)).or_else(|| fraction(t))
}

fn entry_value(p: Parsed) -> Option<f64> {
    match p.value {
        Value::Number(n) => Some(n),
        _ => None,
    }
}

/// The number typed text stands for, in the region set for typed input.
pub fn parse_entry_number(s: &str) -> Option<f64> {
    entry_value(parse_entry(s, DateSystem::D1900))
}

/// The number some text stands for in US English.
pub fn parse_canonical_number(s: &str) -> Option<f64> {
    entry_value(parse_input(s, DateSystem::D1900))
}

/// The number some text stands for in the current region.
pub fn parse_number_text(s: &str) -> Option<f64> {
    parse_number_text_in(s, DateSystem::D1900)
}

/// Like [`parse_number_text`], with dates counted in the given system.
pub fn parse_number_text_in(s: &str, sys: DateSystem) -> Option<f64> {
    entry_value(parse_input_in(s, sys, region::current()))
}

/// The number in a text cell that holds a plain number, percentage, amount or `(n)`; dates,
/// times and fractions do not count.
pub fn number_stored_as_text(s: &str) -> Option<f64> {
    number(s.trim(), region::current()).map(|(n, _)| n)
}

/// This year, in UTC.
pub fn current_year() -> i64 {
    let days = date::unix_now_ms().map_or(0, |ms| (ms / 86_400_000.0).floor() as i64);
    i64::from(date::civil_from_days(days).0)
}

/// What surrounds the digits of a number.
#[derive(Default)]
struct Marks {
    negative: bool,
    currency: bool,
    percent: bool,
}

/// `12`, `-$1,234.50`, `12.5%`, `(5)`, `1e-3`.
fn number(t: &str, r: &Region) -> Option<Number> {
    let mut marks = Marks::default();
    let body = if t.contains('(') { accounting(t, r, &mut marks)? } else { signed(t, r, &mut marks)? };
    if marks.currency && marks.percent {
        return None;
    }
    let digits = digits_of(body, r)?;
    let format = if marks.currency {
        Some(if digits.decimals { r.currency_format } else { r.currency_format_int })
    } else if marks.percent {
        Some(if digits.decimals { "0.00%" } else { "0%" })
    } else if digits.exponent {
        Some("0.00E+00")
    } else if digits.grouped {
        Some(if digits.decimals { "#,##0.00" } else { "#,##0" })
    } else {
        None
    };
    let mut n = digits.value;
    if marks.percent {
        n /= 100.0;
    }
    if marks.negative {
        n = -n;
    }
    // A negative zero is zero.
    n.is_finite().then_some((if n == 0.0 { 0.0 } else { n }, format))
}

/// Removes the sign, currency symbol and percent sign around a number.
fn signed<'a>(t: &'a str, r: &Region, marks: &mut Marks) -> Option<&'a str> {
    let minus = ['-', '\u{2212}'];
    let mut s = t;
    let mut signed = false;
    if let Some(rest) = s.strip_prefix(minus) {
        (s, marks.negative, signed) = (rest, true, true);
    } else if let Some(rest) = s.strip_prefix('+') {
        (s, signed) = (rest, true);
    }
    if !r.currency.is_empty()
        && let Some(rest) = s.strip_prefix(r.currency)
    {
        (s, marks.currency) = (rest.trim_start(), true);
        if !signed && let Some(rest) = s.strip_prefix(minus) {
            (s, marks.negative) = (rest, true);
        }
    }
    if let Some(rest) = s.strip_suffix('%') {
        (s, marks.percent) = (rest.trim_end(), true);
    }
    if !marks.currency
        && !r.currency_first()
        && !r.currency.is_empty()
        && let Some(rest) = s.strip_suffix(r.currency)
    {
        (s, marks.currency) = (rest.trim_end(), true);
    }
    Some(s)
}

/// The inside of a negative amount written in parentheses.
fn accounting<'a>(t: &'a str, r: &Region, marks: &mut Marks) -> Option<&'a str> {
    let mut s = t;
    if !r.currency.is_empty()
        && let Some(rest) = s.strip_prefix(r.currency)
    {
        (s, marks.currency) = (rest.trim_start(), true);
    }
    let (inner, after) = s.strip_prefix('(')?.rsplit_once(')')?;
    let mut after = after.trim();
    while !after.is_empty() {
        if let Some(rest) = after.strip_prefix('%')
            && !marks.percent
        {
            (after, marks.percent) = (rest.trim_start(), true);
        } else if let Some(rest) = after.strip_prefix(r.currency)
            && !marks.currency
            && !r.currency_first()
        {
            (after, marks.currency) = (rest.trim_start(), true);
        } else {
            return None;
        }
    }
    marks.negative = true;
    let mut inner = inner.trim();
    if let Some(rest) = inner.strip_suffix('%') {
        if marks.percent {
            return None;
        }
        (inner, marks.percent) = (rest.trim_end(), true);
    }
    Some(inner)
}

struct Digits {
    value: f64,
    grouped: bool,
    decimals: bool,
    exponent: bool,
}

const POWERS: [f64; 16] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15];

/// Digits with group marks in the region's places, decimals and an exponent; no sign.
fn digits_of(s: &str, r: &Region) -> Option<Digits> {
    if !s.starts_with(|c: char| c.is_ascii_digit() || c == r.decimal) {
        return None;
    }
    // The value of the first 15 digits, exact in a double.
    let (mut mantissa, mut count, mut fraction) = (0u64, 0usize, 0usize);
    let (mut grouped, mut point, mut exponent) = (false, false, None);
    let mut whole_end = s.len();
    for (i, c) in s.char_indices() {
        if let Some(d) = c.to_digit(10) {
            count += 1;
            fraction += usize::from(point);
            if count <= 15 {
                mantissa = mantissa * 10 + u64::from(d);
            }
        } else if c == r.decimal && !point {
            point = true;
            whole_end = whole_end.min(i);
        } else if !point && r.is_group(c) {
            grouped = true;
        } else if c == 'e' || c == 'E' {
            whole_end = whole_end.min(i);
            exponent = Some(i);
            break;
        } else {
            return None;
        }
    }
    if count == 0 || (grouped && !well_grouped(s.get(..whole_end)?, r)) {
        return None;
    }
    if let Some(at) = exponent {
        let power = s.get(at + 1..)?;
        let power = power.strip_prefix(['+', '-']).unwrap_or(power);
        if power.is_empty() || !power.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let value = match POWERS.get(fraction) {
        Some(scale) if exponent.is_none() && count <= 15 => mantissa as f64 / scale,
        _ => {
            let canonical: String = s.chars().filter(|&c| c == r.decimal || !r.is_group(c)).map(|c| if c == r.decimal { '.' } else { c }).collect();
            canonical.parse().ok()?
        }
    };
    Some(Digits { value, grouped, decimals: fraction > 0, exponent: exponent.is_some() })
}

/// Whether the whole part has a group mark in every place the region puts one, and nowhere else.
fn well_grouped(whole: &str, r: &Region) -> bool {
    let (mut digits, mut group, mut marked) = (0usize, 0usize, true);
    for c in whole.chars().rev() {
        if c.is_ascii_digit() {
            if !marked && r.group_before(digits) {
                return false;
            }
            digits += 1;
            group += 1;
            marked = false;
        } else {
            // No two marks in a row, none at the end, and only where one belongs.
            if marked || !r.group_before(digits) {
                return false;
            }
            (marked, group) = (true, 0);
        }
    }
    // The leading group starts with a digit and is at most three long.
    !marked && (1..=3).contains(&group)
}

/// Whole number of 1 to `max` digits.
fn unsigned(s: &str, max: usize) -> Option<u32> {
    let ok = (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if ok { s.parse().ok() } else { None }
}

/// `1 3/4`.
fn fraction(t: &str) -> Option<Number> {
    let mut words = t.split_whitespace();
    let (whole, part) = (words.next()?, words.next()?);
    if words.next().is_some() {
        return None;
    }
    let (negative, whole) = match whole.strip_prefix(['-', '\u{2212}']) {
        Some(rest) => (true, rest),
        None => (false, whole.strip_prefix('+').unwrap_or(whole)),
    };
    let (numerator, denominator) = part.split_once('/')?;
    let (whole, numerator, denominator) = (unsigned(whole, 9)?, unsigned(numerator, 9)?, unsigned(denominator, 9)?);
    if denominator == 0 {
        return None;
    }
    let n = f64::from(whole) + f64::from(numerator) / f64::from(denominator);
    Some((if negative && n != 0.0 { -n } else { n }, Some("# ?/?")))
}

#[derive(Clone, Copy)]
struct Time {
    /// The fraction of a day; a day or more from 24 hours up.
    days: f64,
    seconds: bool,
    suffix: bool,
}

fn with_time_format(t: Time) -> Number {
    let format = match (t.days >= 1.0, t.suffix, t.seconds) {
        (true, ..) => "[h]:mm:ss",
        (false, true, true) => "h:mm:ss AM/PM",
        (false, true, false) => "h:mm AM/PM",
        (false, false, true) => "h:mm:ss",
        (false, false, false) => "h:mm",
    };
    (t.days, Some(format))
}

/// `s` without `word` at its end, ignoring case.
fn strip_word<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let mut rest = s.chars();
    for w in word.chars().rev() {
        if !rest.next_back()?.to_lowercase().eq(w.to_lowercase()) {
            return None;
        }
    }
    (!word.is_empty()).then_some(rest.as_str())
}

/// Splits off an AM or PM suffix; true for PM.
fn half_day<'a>(t: &'a str, r: &Region) -> (&'a str, Option<bool>) {
    // Only a letter or a period can end a suffix.
    if t.ends_with(|c: char| c.is_ascii_digit()) {
        return (t, None);
    }
    let [am, pm] = r.am_pm;
    for (word, after_noon) in [(am, false), (pm, true), ("am", false), ("pm", true), ("a", false), ("p", true)] {
        if let Some(rest) = strip_word(t, word) {
            return (rest.trim_end(), Some(after_noon));
        }
    }
    (t, None)
}

/// `13:45`, `1:02:03.5`, `3 PM`.
fn time(t: &str, r: &Region) -> Option<Time> {
    if t.len() > MAX_DATE_LEN || !t.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let (clock, suffix) = half_day(t, r);
    let mut parts = clock.split(':');
    let hour = parts.next()?;
    let minute = parts.next();
    let second = parts.next();
    if parts.next().is_some() || (minute.is_none() && suffix.is_none()) {
        return None;
    }
    let below_sixty = |s: &str| unsigned(s, 2).filter(|&n| n < 60);
    let hour = unsigned(hour, 4)?;
    let minutes = match minute {
        Some(m) => below_sixty(m)?,
        None => 0,
    };
    let seconds = match second {
        Some(s) => {
            let (whole, rest) = s.split_once(['.', r.decimal]).map_or((s, None), |(w, f)| (w, Some(f)));
            let part = match rest {
                Some(f) if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) => format!("0.{f}").parse().ok()?,
                Some(_) => return None,
                None => 0.0,
            };
            f64::from(below_sixty(whole)?) + part
        }
        None => 0.0,
    };
    let hour = match suffix {
        Some(_) if hour > 12 => return None,
        Some(after_noon) => hour % 12 + if after_noon { 12 } else { 0 },
        None => hour,
    };
    let days = date::time_fraction(f64::from(hour), f64::from(minutes), seconds);
    Some(Time { days, seconds: second.is_some(), suffix: suffix.is_some() })
}

/// A date, or a date followed by a time.
fn date_value(t: &str, sys: DateSystem, r: &Region) -> Option<Number> {
    if t.len() > MAX_DATE_LEN {
        return None;
    }
    if let Some((serial, format)) = date(t, sys, r) {
        return Some((serial, Some(format)));
    }
    if !t.contains(':') && half_day(t, r).1.is_none() {
        return None;
    }
    t.char_indices().filter(|(_, c)| c.is_whitespace()).find_map(|(at, _)| {
        let (day, clock) = t.split_at_checked(at)?;
        let clock = time(clock.trim_start(), r)?;
        let (serial, _) = date(day.trim_end(), sys, r)?;
        Some((serial + clock.days, Some("m/d/yyyy h:mm")))
    })
}

/// The serial of a date that exists, and its format.
fn date(t: &str, sys: DateSystem, r: &Region) -> Option<(f64, &'static str)> {
    let t = t.strip_suffix(',').unwrap_or(t);
    let t = if r.date_sep == '.' || r.date_order == DateOrder::Ymd { t.strip_suffix('.').unwrap_or(t) } else { t };
    let (year, month, day, format) = numeric_date(t, r).or_else(|| east_asian_date(t)).or_else(|| worded_date(t, r))?;
    if day == 0 || day > date::days_in_month_in(sys, year as i32, month) {
        return None;
    }
    Some((date::serial_from_ymd(sys, i64::from(year), i64::from(month), i64::from(day))?, format))
}

/// Year, month, day and the format the cell takes on.
type Civil = (u32, u32, u32, &'static str);

/// A year as typed: two digits are within 1930 to 2029.
fn year_of(s: &str) -> Option<u32> {
    let n = unsigned(s, 4)?;
    let n = match s.len() {
        1 | 2 if n < 30 => 2000 + n,
        1 | 2 => 1900 + n,
        _ => n,
    };
    (n >= 1900).then_some(n)
}

fn this_year() -> Option<u32> {
    u32::try_from(current_year()).ok()
}

/// `13/1/2026`, `2026-01-13`, `1/5`, `9/2026`.
fn numeric_date(t: &str, r: &Region) -> Option<Civil> {
    let sep = t.chars().find(|c| !c.is_ascii_digit())?;
    if !(matches!(sep, '/' | '-' | '.') || sep == r.date_sep) {
        return None;
    }
    let mut parts = t.split(sep);
    let (a, b, c) = (parts.next()?, parts.next()?, parts.next());
    if parts.next().is_some() {
        return None;
    }
    let Some(c) = c else {
        // A dot also marks decimals, so two numbers with one are a date only where dates use it.
        if sep == '.' && r.date_sep != '.' {
            return None;
        }
        if b.len() == 4 {
            return Some((year_of(b)?, unsigned(a, 2)?, 1, "mmm-yy"));
        }
        let (a, b) = (unsigned(a, 2)?, unsigned(b, 2)?);
        let (month, day) = if r.date_order == DateOrder::Dmy { (b, a) } else { (a, b) };
        return Some((this_year()?, month, day, "d-mmm"));
    };
    if a.len() == 4 {
        let format = if r.date_order == DateOrder::Ymd && (sep == r.date_sep || sep == '.') {
            "m/d/yyyy"
        } else if matches!(sep, '-' | '/') {
            "yyyy-mm-dd"
        } else {
            return None;
        };
        return Some((year_of(a)?, unsigned(b, 2)?, unsigned(c, 2)?, format));
    }
    let (year, month, day) = match r.date_order {
        DateOrder::Mdy => (c, a, b),
        DateOrder::Dmy => (c, b, a),
        DateOrder::Ymd => (a, b, c),
    };
    Some((year_of(year)?, unsigned(month, 2)?, unsigned(day, 2)?, "m/d/yyyy"))
}

/// `2026年9月25日`.
fn east_asian_date(t: &str) -> Option<Civil> {
    let (year, rest) = t.strip_suffix('日')?.split_once('年')?;
    let (month, day) = rest.split_once('月')?;
    Some((year_of(year.trim())?, unsigned(month.trim(), 2)?, unsigned(day.trim(), 2)?, "m/d/yyyy"))
}

#[derive(Clone, Copy)]
enum Word {
    Number(u32, usize),
    Month(u32),
}

/// Whether `full` starts with `stem`, ignoring case.
fn starts_with_ignoring_case(full: &str, stem: &str) -> bool {
    let mut full = full.chars().flat_map(char::to_lowercase);
    stem.chars().flat_map(char::to_lowercase).all(|c| full.next() == Some(c))
}

fn same_ignoring_case(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// The month a word names, in the region's language or English.
fn month_named(word: &str, r: &Region) -> Option<u32> {
    let dotted = r.months_abbr.iter().any(|a| a.ends_with('.'));
    let stem = if dotted { word.trim_end_matches('.') } else { word };
    if stem.is_empty() {
        return None;
    }
    let long = stem.chars().count() >= 3;
    let named = |name: &str| same_ignoring_case(word, name) || (long && starts_with_ignoring_case(name, stem));
    let local = (0..12).find(|&i| {
        let abbr = r.months_abbr.get(i).copied().unwrap_or_default();
        r.months.get(i).is_some_and(|m| named(m))
            || r.months_genitive.as_ref().and_then(|g| g.get(i)).is_some_and(|g| named(g))
            || same_ignoring_case(word, abbr)
            || same_ignoring_case(stem, abbr.trim_end_matches('.'))
    });
    let english = || date::MONTHS.iter().position(|m| long && starts_with_ignoring_case(m, stem));
    local.or_else(english).map(|i| i as u32 + 1)
}

/// `7-Oct-26`, `Oct 7, 2026`, `4 de marzo de 2026`, `5-Mar`, `Mar-26`.
fn worded_date(t: &str, r: &Region) -> Option<Civil> {
    let filler = matches!(r.language(), "es" | "pt" | "ca" | "gl");
    let mut words = [Word::Month(0); 3];
    let mut len = 0;
    // Whether the words are joined by `-` or `/`, not only spaces.
    let mut joined = false;
    let mut rest = t;
    while !rest.is_empty() {
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '-' | '/' | ',')).unwrap_or(rest.len());
        let (word, after) = rest.split_at_checked(end)?;
        let after = after.trim_start();
        let mut chars = after.chars();
        rest = match chars.next() {
            Some(c @ ('-' | '/' | ',')) => {
                joined |= c != ',';
                let next = chars.as_str().trim_start();
                if next.is_empty() {
                    return None;
                }
                next
            }
            _ => after,
        };
        if filler && word.eq_ignore_ascii_case("de") {
            continue;
        }
        let digits = word.strip_suffix('.').unwrap_or(word);
        let parsed = match unsigned(digits, 4) {
            Some(n) => Word::Number(n, digits.len()),
            None => Word::Month(month_named(word, r)?),
        };
        *words.get_mut(len)? = parsed;
        len += 1;
    }
    let year = |n: u32, digits: usize| match digits {
        1 | 2 if n < 30 => Some(2000 + n),
        1 | 2 => Some(1900 + n),
        _ => Some(n).filter(|&n| n >= 1900),
    };
    match words.get(..len)? {
        [Word::Number(d, 1 | 2), Word::Month(m), Word::Number(y, n)] | [Word::Month(m), Word::Number(d, 1 | 2), Word::Number(y, n)] => {
            Some((year(*y, *n)?, *m, *d, "d-mmm-yy"))
        }
        [Word::Number(d, 1 | 2), Word::Month(m)] => Some((this_year()?, *m, *d, "d-mmm")),
        [Word::Month(m), Word::Number(y, n)] if *n == 4 || (*n == 2 && joined) => Some((year(*y, *n)?, *m, 1, "mmm-yy")),
        _ => None,
    }
}
