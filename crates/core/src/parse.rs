//! Parsing what people type into a cell (and numeric text in formulas).
//!
//! Recognises numbers with thousands separators, percentages, currency, scientific notation,
//! fractions (`1 1/2`), dates (`3/4/2026`, `2026-03-04`, `4-Mar-2026`, `Mar 4, 2026`), times
//! (`10:30`, `10:30:15 PM`) and date-times, as a [`Region`] writes them: in Spain `1.234,5`,
//! `3 €` and `25/9/2026`.

use crate::date::{DateSystem, MONTHS, serial_from_ymd, time_fraction};
use crate::region::{DateOrder, Region, current, default_region, entry};
use crate::value::{CellError, Value};

/// A parsed entry: its value and the number format Excel would apply automatically.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub value: Value,
    pub format: Option<&'static str>,
}

/// [`parse_input_in`] with the canonical (United States) formats: what commands and files spell.
pub fn parse_input(s: &str, sys: DateSystem) -> Parsed {
    parse_input_in(s, sys, default_region())
}

/// [`parse_input_in`] for the text of a command: canonical, or as the person typed it.
pub fn parse_entry(s: &str, sys: DateSystem) -> Parsed {
    parse_input_in(s, sys, entry())
}

/// Interprets cell input (not formulas) typed in a region. Text that isn't a number, date, boolean or error
/// stays text. A leading apostrophe forces text.
pub fn parse_input_in(s: &str, sys: DateSystem, region: &Region) -> Parsed {
    if s.is_empty() {
        return Parsed { value: Value::Empty, format: None };
    }
    if let Some(rest) = s.strip_prefix('\'') {
        return Parsed { value: Value::text(rest), format: None };
    }
    let t = s.trim();
    if t.eq_ignore_ascii_case("TRUE") {
        return Parsed { value: Value::Bool(true), format: None };
    }
    if t.eq_ignore_ascii_case("FALSE") {
        return Parsed { value: Value::Bool(false), format: None };
    }
    if let Some(e) = CellError::parse(t) {
        return Parsed { value: Value::Error(e), format: None };
    }
    if let Some((n, f)) = parse_numeric(t, sys, region) {
        return Parsed { value: Value::number(n), format: f };
    }
    Parsed { value: Value::text(s), format: None }
}

/// Numeric text of a command: canonical, or as the person typed it.
pub fn parse_entry_number(s: &str) -> Option<f64> {
    parse_numeric(s.trim(), DateSystem::D1900, entry()).map(|(n, _)| n)
}

/// Numeric text in its canonical spelling, whatever the region: a value a command or a file gives.
pub fn parse_canonical_number(s: &str) -> Option<f64> {
    parse_numeric(s.trim(), DateSystem::D1900, default_region()).map(|(n, _)| n)
}

/// Numeric text as arithmetic coerces it in the current region ("1,000", "50%", "$3",
/// "1/2/2020", "10:00").
pub fn parse_number_text(s: &str) -> Option<f64> {
    parse_number_text_in(s, DateSystem::D1900)
}

/// Like [`parse_number_text`], with date text read in the given workbook date system.
pub fn parse_number_text_in(s: &str, sys: DateSystem) -> Option<f64> {
    parse_numeric(s.trim(), sys, current()).map(|(n, _)| n)
}

/// Text that Excel's "Number Stored as Text" check flags: it would be a number if typed (signs,
/// thousands separators, currency, percent, exponent, a parenthesised negative). Dates, times and
/// fractions kept as text are not flagged, as in Excel.
pub fn number_stored_as_text(s: &str) -> Option<f64> {
    let (t, region) = (s.trim(), current());
    // The same parentheses typed entry reads, accounting forms included: `$(5)`, `(5)%`.
    match parenthesized(t, region) {
        Some(inner) if inner.strip_prefix(region.currency).map_or(inner.as_str(), str::trim_start).starts_with(['-', '+', '(']) => None,
        Some(inner) => parse_plain(&inner, region).map(|(n, _)| -n),
        None => parse_plain(t, region).map(|(n, _)| n),
    }
}

fn parse_numeric(t: &str, sys: DateSystem, region: &Region) -> Option<(f64, Option<&'static str>)> {
    // Parenthesised negatives: (100) = -100, and the accounting forms `$(100)` and `(5)%`.
    if let Some(inner) = parenthesized(t, region) {
        // Excel reads no sign and no nested parentheses inside: `(-5)`, `($-5)`, `((5))`.
        if inner.strip_prefix(region.currency).map_or(inner.as_str(), str::trim_start).starts_with(['-', '+', '(']) {
            return None;
        }
        let r = parse_plain(&inner, region).or_else(|| parse_fraction(&inner).map(|n| (n, Some("# ?/?"))));
        return r.map(|(n, f)| (-n, f));
    }
    parse_unparenthesised(t, sys, region)
}

fn parse_unparenthesised(t: &str, sys: DateSystem, region: &Region) -> Option<(f64, Option<&'static str>)> {
    if t.is_empty() {
        return None;
    }
    if let Some(r) = parse_plain(t, region) {
        return Some(r);
    }
    if let Some(r) = parse_fraction(t) {
        return Some((r, Some("# ?/?")));
    }
    if let Some(r) = parse_datetime(t, sys, region) {
        return Some(r);
    }
    None
}

/// The number inside accounting parentheses, as plain text: `(5)` gives `5`. The currency may
/// stand before them (`$(5)` reads as `($5)`) and a percent sign after them (`(5)%` reads as
/// `(5%)`), with spaces around either. The caller reads only a plain number or a fraction from it.
fn parenthesized(t: &str, region: &Region) -> Option<String> {
    if !t.contains('(') {
        return None;
    }
    // Where the symbol follows the number it may also follow the parentheses: `(5) €`.
    let after = if region.currency_first() { None } else { t.strip_suffix(region.currency).map(str::trim_end) };
    let (currency, rest) = match after.or_else(|| t.strip_prefix(region.currency)) {
        Some(r) => (region.currency, r.trim_start()),
        None => ("", t),
    };
    let rest = rest.strip_prefix('(')?;
    let (body, percent) = match rest.strip_suffix(')') {
        Some(b) => (b, ""),
        None => (rest.strip_suffix('%')?.trim_end().strip_suffix(')')?, "%"),
    };
    Some(format!("{currency}{}{percent}", body.trim()))
}

/// Signs, currency, thousands separators, percent, exponent.
fn parse_plain(t: &str, region: &Region) -> Option<(f64, Option<&'static str>)> {
    // Every number has a digit; most text a document holds is told apart here.
    if !t.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut s = t;
    let mut neg = false;
    let mut currency = false;
    let mut percent = false;
    if let Some(r) = s.strip_prefix(['-', '\u{2212}']) {
        neg = true;
        s = r.trim_start();
    } else if let Some(r) = s.strip_prefix('+') {
        s = r.trim_start();
    }
    if let Some(r) = s.strip_prefix(region.currency) {
        currency = true;
        s = r.trim_start();
        if !neg && let Some(r2) = s.strip_prefix('-') {
            neg = true;
            s = r2;
        }
    } else if !region.currency_first()
        && let Some(r) = s.strip_suffix(region.currency)
    {
        currency = true;
        s = r.trim_end();
    }
    if let Some(r) = s.strip_suffix('%') {
        percent = true;
        s = r.trim_end();
    }
    // Excel reads `$5` and `5%` but not `$5%`.
    if s.is_empty() || currency && percent {
        return None;
    }
    if !s.starts_with(|c: char| c.is_ascii_digit() || c == region.decimal) {
        return None;
    }
    // Groups in the wrong places make it text.
    let mut n: f64 = region.canonical_number(s)?.parse().ok()?;
    if !n.is_finite() {
        return None;
    }
    let has_sep = s.contains(|c| region.is_group(c));
    let has_point = s.contains(region.decimal);
    let sci = s.contains(['e', 'E']);
    if percent {
        n /= 100.0;
    }
    if neg {
        n = -n;
    }
    let fmt = if currency {
        Some(if has_point { region.currency_format } else { region.currency_format_int })
    } else if percent {
        Some(if has_point { "0.00%" } else { "0%" })
    } else if sci {
        Some("0.00E+00")
    } else if has_sep {
        Some(if has_point { "#,##0.00" } else { "#,##0" })
    } else {
        None
    };
    Some((n, fmt))
}

/// A plain ASCII number: digits, with an optional `.digits` fraction when `frac` is set. Rejects
/// `nan`, `inf`, signs and exponents that `f64::from_str` would accept, and digits too many for a
/// finite number (#2163).
fn plain_number(s: &str, frac: bool) -> Option<f64> {
    let (int, dec) = match s.split_once('.') {
        Some((i, d)) if frac => (i, Some(d)),
        _ => (s, None),
    };
    let digits = |x: &str| !x.is_empty() && x.bytes().all(|c| c.is_ascii_digit());
    if !digits(int) || dec.is_some_and(|d| !digits(d)) {
        return None;
    }
    s.parse().ok().filter(|x: &f64| x.is_finite())
}

/// `1/2` (only with a whole part, else it's a date), `1 1/2`, `0 3/4`.
fn parse_fraction(t: &str) -> Option<f64> {
    let (whole, frac) = t.split_once(' ')?;
    let neg = whole.starts_with('-');
    let w = plain_number(whole.trim_start_matches('-'), false)?;
    let (a, b) = frac.trim().split_once('/')?;
    let a = plain_number(a, false)?;
    let b = plain_number(b, false)?;
    if b == 0.0 || !w.is_finite() {
        return None;
    }
    let v = w + a / b;
    if !v.is_finite() {
        return None;
    }
    Some(if neg { -v } else { v })
}

/// A month as the region or English writes it.
fn month_from_name(s: &str, region: &Region) -> Option<u32> {
    region.month_from_name(s).or_else(|| english_month(s))
}

fn english_month(s: &str) -> Option<u32> {
    let l = s.to_ascii_lowercase();
    if l.len() < 3 {
        return None;
    }
    MONTHS.iter().position(|m| m.to_ascii_lowercase().starts_with(&l)).map(|i| i as u32 + 1)
}

/// Time part: `h:mm`, `h:mm:ss`, `h:mm:ss.000`, `h AM`, with optional AM/PM.
fn parse_time(t: &str, region: &Region) -> Option<(f64, bool, bool)> {
    let t = t.trim();
    if !t.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let lower = t.to_lowercase();
    // The region's own halves of the day (`5:05 p. m.`), then the English ones.
    let half = |i: usize| region.am_pm.get(i).filter(|h| !h.is_empty()).and_then(|h| lower.strip_suffix(h.to_lowercase().as_str()));
    let (body, ampm) = if let Some(b) = half(0) {
        (b.trim().to_string(), Some(false))
    } else if let Some(b) = half(1) {
        (b.trim().to_string(), Some(true))
    } else if let Some(b) = lower.strip_suffix("am").or_else(|| lower.strip_suffix('a')) {
        (b.trim().to_string(), Some(false))
    } else if let Some(b) = lower.strip_suffix("pm").or_else(|| lower.strip_suffix('p')) {
        (b.trim().to_string(), Some(true))
    } else {
        (lower.clone(), None)
    };
    let parts: Vec<&str> = body.split(':').collect();
    if parts.len() == 1 && ampm.is_none() {
        return None;
    }
    if parts.len() > 3 || parts.iter().any(|p| p.is_empty() || p.starts_with('+')) {
        return None;
    }
    let mut h = plain_number(parts.first()?, false)?;
    let m = parts.get(1).map_or(Some(0.0), |p| plain_number(p, false))?;
    let s = parts.get(2).map_or(Some(0.0), |p| plain_number(&p.replace(region.decimal, "."), true))?;
    if m >= 60.0 || s >= 60.0 || h < 0.0 || m < 0.0 || s < 0.0 {
        return None;
    }
    if let Some(pm) = ampm {
        if !(0.0..=12.0).contains(&h) {
            return None;
        }
        if h == 12.0 {
            h = 0.0;
        }
        if pm {
            h += 12.0;
        }
    } else if h >= 10000.0 {
        return None;
    }
    Some((time_fraction(h, m, s), parts.len() == 3, ampm.is_some()))
}

/// A typed year: two digits follow the 2029 rule.
fn full_year(text: &str, y: i64) -> i64 {
    match text.trim().len() {
        0..=2 if y < 30 => 2000 + y,
        0..=2 => 1900 + y,
        _ => y,
    }
}

fn parse_date(t: &str, sys: DateSystem, region: &Region) -> Option<(f64, &'static str)> {
    // `2026. 9. 25.`, as Korean and Hungarian write it, ends with its separator.
    let t = t.trim().trim_end_matches(|c| c == ',' || (c == '.' && (region.date_sep == '.' || region.date_order == DateOrder::Ymd)));
    // `2026年9月25日`
    let marked;
    let t = if t.contains('年') {
        marked = t.replace(['年', '月'], "/").replace('日', "");
        marked.trim_end_matches('/')
    } else {
        t
    };
    let num = |s: &str| {
        let s = s.trim();
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<i64>().ok()
    };
    // ISO yyyy-mm-dd or yyyy/mm/dd
    let seps: &[char] = &['/', '-', '.'];
    let parts: Vec<&str> = t.splitn(4, seps).map(str::trim).collect();
    if let [a, b, c] = parts.as_slice() {
        if a.len() == 4
            && let (Some(y), Some(m), Some(d)) = (num(a), num(b), num(c))
        {
            // In the region's own spelling it is the short date, like any other typed date.
            let short = region.date_order == DateOrder::Ymd && (t.contains(region.date_sep) || t.contains('.'));
            return valid_ymd(sys, y, m, d).map(|s| (s, if short { "m/d/yyyy" } else { "yyyy-mm-dd" }));
        }
        if let (Some(x), Some(y), Some(z)) = (num(a), num(b), num(c)) {
            let (y, m, d) = match region.date_order {
                DateOrder::Mdy => (full_year(c, z), x, y),
                DateOrder::Dmy => (full_year(c, z), y, x),
                // A year at the end can only be the other order.
                DateOrder::Ymd if c.len() == 4 => (z, y, x),
                DateOrder::Ymd => (full_year(a, x), y, z),
            };
            return valid_ymd(sys, y, m, d).map(|s| (s, "m/d/yyyy"));
        }
        // 4-Mar-2026
        if let (Some(d), Some(m), Some(y)) = (num(a), month_from_name(b, region), num(c)) {
            return valid_ymd(sys, full_year(c, y), m as i64, d).map(|s| (s, "d-mmm-yy"));
        }
    }
    // Two numbers around a point are a date only where dates are written so; elsewhere `1.5` is
    // more likely a decimal typed the wrong way, and it stays text for the person to see.
    let point = t.contains('.') && region.date_sep != '.';
    if let [a, b] = parts.as_slice() {
        // Without a year, Excel uses the current one.
        if let (Some(x), Some(y)) = (num(a), num(b))
            && !point
        {
            let (m, d) = if region.date_order == DateOrder::Dmy { (y, x) } else { (x, y) };
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                return valid_ymd(sys, current_year(), m, d).map(|s| (s, "d-mmm"));
            }
            // m/yyyy
            if (1..=12).contains(&x) && b.len() == 4 {
                return valid_ymd(sys, y, x, 1).map(|s| (s, "mmm-yy"));
            }
        }
        if let (Some(d), Some(m)) = (num(a), month_from_name(b, region)) {
            return valid_ymd(sys, current_year(), m as i64, d).map(|s| (s, "d-mmm"));
        }
        if let (Some(m), Some(y)) = (month_from_name(a, region), num(b)) {
            return valid_ymd(sys, full_year(b, y), m as i64, 1).map(|s| (s, "mmm-yy"));
        }
    }
    // "Mar 4, 2026" / "4 March 2026" / "4 de marzo de 2026" / "4. März 2026"
    let joins = |w: &&str| !w.is_empty() && !matches!(*w, "de" | "del" | "d’" | "d'");
    let words: Vec<&str> = t.split([' ', ',', '\u{a0}']).filter(joins).take(4).collect();
    if let [a, b, c] = words.as_slice() {
        if let (Some(m), Some(d), Some(y)) = (month_from_name(a, region), num(b), num(c)) {
            return valid_ymd(sys, full_year(c, y), m as i64, d).map(|s| (s, "d-mmm-yy"));
        }
        let day = if region.date_sep == '.' { a.trim_end_matches('.') } else { a };
        if let (Some(d), Some(m), Some(y)) = (num(day), month_from_name(b, region), num(c)) {
            return valid_ymd(sys, full_year(c, y), m as i64, d).map(|s| (s, "d-mmm-yy"));
        }
    }
    None
}

fn valid_ymd(sys: DateSystem, y: i64, m: i64, d: i64) -> Option<f64> {
    // Dates before 1900 stay text (`DATE()` would add 1900 to such a year).
    if !(1..=12).contains(&m) || d < 1 || y < 1900 {
        return None;
    }
    let max = crate::date::days_in_month_in(sys, y as i32, m as u32) as i64;
    if d > max {
        return None;
    }
    serial_from_ymd(sys, y, m, d)
}

/// The year used for dates typed without one, from the system clock (browser clock on wasm).
/// Falls back to 2026 only when no clock is available.
pub fn current_year() -> i64 {
    if let Some(ms) = crate::date::unix_now_ms() {
        let days = (ms / 86_400_000.0).floor() as i64;
        return crate::date::civil_from_days(days).0 as i64;
    }
    2026
}

fn parse_datetime(t: &str, sys: DateSystem, region: &Region) -> Option<(f64, Option<&'static str>)> {
    if let Some((tf, secs, ampm)) = parse_time(t, region) {
        let f = match (secs, ampm) {
            // 24 hours or more: elapsed hours, so 25:00 shows as 25:00:00, not 1:00.
            _ if tf >= 1.0 => "[h]:mm:ss",
            (false, false) => "h:mm",
            (true, false) => "h:mm:ss",
            (false, true) => "h:mm AM/PM",
            (true, true) => "h:mm:ss AM/PM",
        };
        return Some((tf, Some(f)));
    }
    if let Some((d, f)) = parse_date(t, sys, region) {
        return Some((d, Some(f)));
    }
    // date + time: split at the last space(s) before a time-looking tail. Only splits where the
    // tail could be a time are tried: a long tail can't parse, so this stays linear in the text
    // instead of reparsing every prefix for every space (one long text field quadratic).
    for (i, _) in t.match_indices(' ') {
        let Some(b) = t.get(i + 1..) else { continue };
        let bytes = b.as_bytes();
        if b.len() > 36 || !bytes.first().is_some_and(u8::is_ascii_digit) || !b.contains(':') {
            continue;
        }
        if let (Some((d, _)), Some((tf, _, _))) = (t.get(..i).and_then(|a| parse_date(a, sys, region)), parse_time(b, region)) {
            return Some((d + tf, Some("m/d/yyyy h:mm")));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local(tag: &str, s: &str) -> Parsed {
        parse_input_in(s, DateSystem::D1900, crate::region::lookup(tag))
    }

    /// What people type in each region: the value, and the canonical format it gets.
    #[test]
    fn regional_entry() {
        let day = 46290.0; // 25 September 2026
        for (tag, typed, value, format) in [
            ("es-ES", "1,5", 1.5, None),
            ("es-ES", "-0,25", -0.25, None),
            ("es-ES", "1.234", 1234.0, Some("#,##0")),
            ("es-ES", "1.234.567,89", 1234567.89, Some("#,##0.00")),
            ("es-ES", "12,5%", 0.125, Some("0.00%")),
            ("es-ES", "12,5 %", 0.125, Some("0.00%")),
            ("es-ES", "1,5e3", 1500.0, Some("0.00E+00")),
            ("es-ES", "25/9/2026", day, Some("m/d/yyyy")),
            ("es-ES", "25-9-26", day, Some("m/d/yyyy")),
            ("es-ES", "2026-09-25", day, Some("yyyy-mm-dd")),
            ("es-ES", "25 de septiembre de 2026", day, Some("d-mmm-yy")),
            ("es-ES", "25-sep-2026", day, Some("d-mmm-yy")),
            ("es-ES", "25/9/2026 18:00", day + 0.75, Some("m/d/yyyy h:mm")),
            ("es-MX", "1,234.5", 1234.5, Some("#,##0.00")),
            ("es-MX", "25/9/2026", day, Some("m/d/yyyy")),
            ("es-MX", "6:00 p.m.", 0.75, Some("h:mm AM/PM")),
            ("en-GB", "25/9/2026", day, Some("m/d/yyyy")),
            ("en-US", "9/25/2026", day, Some("m/d/yyyy")),
            ("de-DE", "25.9.2026", day, Some("m/d/yyyy")),
            ("de-DE", "25. September 2026", day, Some("d-mmm-yy")),
            ("de-CH", "1’234.5", 1234.5, Some("#,##0.00")),
            ("fr-FR", "1 234,5", 1234.5, Some("#,##0.00")),
            ("fr-FR", "1\u{202f}234,5", 1234.5, Some("#,##0.00")),
            ("en-IN", "12,34,567", 1234567.0, Some("#,##0")),
            ("sv-SE", "2026-09-25", day, Some("m/d/yyyy")),
            ("ja-JP", "2026年9月25日", day, Some("m/d/yyyy")),
            ("ko-KR", "2026. 9. 25.", day, Some("m/d/yyyy")),
        ] {
            assert_eq!(local(tag, typed), Parsed { value: Value::Number(value), format }, "{tag} {typed}");
        }
        let es = crate::region::lookup("es-ES");
        for typed in ["3,50 €", "€3,50", "3,50€"] {
            assert_eq!(local("es-ES", typed), Parsed { value: Value::Number(3.5), format: Some(es.currency_format) }, "{typed}");
        }
        assert_eq!(local("es-ES", "(1.234 €)").value, Value::Number(-1234.0));
        assert_eq!(local("es-ES", "(5) €").value, Value::Number(-5.0));
    }

    /// Another region's spelling stays text rather than becoming a different number.
    #[test]
    fn foreign_spellings_stay_text() {
        for (tag, typed) in [
            ("es-ES", "1.5"),
            ("es-ES", "1,234.5"),
            ("es-ES", "$5"),
            ("es-ES", "9/25/2026"),
            ("en-US", "25/9/2026"),
            ("en-US", "3 €"),
            ("de-DE", "1.23456"),
        ] {
            assert_eq!(local(tag, typed).value, Value::text(typed), "{tag} {typed}");
        }
    }

    /// Text turned into a number by a formula follows the current region; commands don't.
    #[test]
    fn coercion_follows_the_current_region() {
        assert_eq!(parse_number_text("1,5"), None);
        crate::region::with(crate::region::lookup("es-ES"), || {
            assert_eq!(parse_number_text("1,5"), Some(1.5));
            assert_eq!(parse_canonical_number("1.5"), Some(1.5));
            assert_eq!(Value::Number(1.5).to_text().unwrap(), "1,5");
            assert_eq!(number_stored_as_text("1.234,5"), Some(1234.5));
            assert_eq!(parse_input("1.5", DateSystem::D1900).value, Value::Number(1.5));
        });
    }

    /// Hostile text in every region: no panic, and a number shown is a number read.
    #[test]
    fn every_region_reads_what_it_writes() {
        for r in crate::region::all() {
            let read = |s: &str| parse_input_in(s, DateSystem::D1900, r).value;
            for s in [
                "",
                " ",
                "(",
                ")",
                "()",
                "%",
                "-",
                "e",
                r.currency,
                "年",
                "年月日",
                ".",
                "..",
                "1:",
                ":",
                "1/",
                "é9",
                "9é",
                "0/0/0",
                "99999999999999999999/1/1",
            ] {
                read(s);
            }
            for n in [0.5, 1234.5, 1234567.25, -7.0] {
                assert_eq!(read(&r.format_number(n, 2)), Value::Number(n), "{} {n}", r.tag);
            }
            let date = r.format_date(2026, 9, 25);
            assert_eq!(read(&date), Value::Number(46290.0), "{} {date}", r.tag);
        }
    }

    fn p(s: &str) -> Parsed {
        parse_input(s, DateSystem::D1900)
    }

    /// #2163: digits too many for a finite number don't make one (∞/∞ was NaN).
    #[test]
    fn overlong_digits_stay_text() {
        let big = "9".repeat(400);
        for s in [format!("1 {big}/{big}"), format!("1 {big}/2"), format!("1 1/{big}0"), format!("{big}:00"), format!("1:00:{big}.5")] {
            assert_eq!(p(&s).value, Value::text(s.as_str()), "{s}");
            assert_eq!(parse_number_text(&s), None, "{s}");
        }
        assert_eq!(parse_number_text("1 1/2"), Some(1.5));
    }

    #[test]
    fn overlong_time_fields_stay_text() {
        // #2168: all-digit field lengths are gated before allocation/derivation,
        // so hostile strings never spin the time-derivation machinery.
        let big = "9".repeat(500);
        for s in [format!("{big}:00"), format!("1:00:{big}"), format!("{big}:{big}:{big}"), format!("1:0{big}"), format!("00:00:{big}.1")] {
            assert_eq!(p(&s).value, Value::text(s.as_str()), "{s}");
            assert_eq!(parse_number_text(&s), None, "{s}");
        }
        // Within the gate, times still work.
        assert_eq!(p("01:02:03").value, Value::number(3.0 / 86_400.0 + 1.0 / 24.0 + 2.0 / 1440.0));
        assert_eq!(parse_number_text("13:14:15"), Some(0.5515625));
    }

    #[test]
    fn non_digit_time_and_fraction_parts_stay_text() {
        for s in ["1:nan", "nan:30", "1:30:NaN", "1 nan/2", "1 1/nan", "inf:00", "1e1:00", "+5:00"] {
            assert_eq!(p(s).value, Value::text(s), "{s}");
        }
    }

    #[test]
    fn signed_date_parts_stay_text() {
        for s in ["+3/4/2026", "3/+4/2026", "3/4/+2026", "1/1/2020 +5:00"] {
            assert_eq!(p(s).value, Value::text(s), "{s}");
        }
        assert_eq!(p("3/4/2026").value, Value::Number(46085.0));
    }

    #[test]
    fn month_name_short_year() {
        for s in ["Mar 4, 26", "Mar 4 26", "March 4 26", "4 March 26", "Mar 4, 2026"] {
            assert_eq!(p(s).value, Value::Number(46085.0), "{s}");
        }
        assert_eq!(p("Mar 4, 99").value, p("Mar 4, 1999").value);
        assert_eq!(p("Mar 4, 1776").value, Value::text("Mar 4, 1776"));
        assert_eq!(p("Feb 30, 26").value, Value::text("Feb 30, 26"));
    }

    #[test]
    fn numbers() {
        assert_eq!(p("42").value, Value::Number(42.0));
        assert_eq!(p("-3.5").value, Value::Number(-3.5));
        assert_eq!(p("1,234").format, Some("#,##0"));
        assert_eq!(p("1,234").value, Value::Number(1234.0));
        assert_eq!(p("1,23").value, Value::text("1,23"));
        assert_eq!(p("12%").value, Value::Number(0.12));
        assert_eq!(p("$1,200.50").value, Value::Number(1200.5));
        assert_eq!(p("$1,200.50").format, Some("\"$\"#,##0.00"));
        assert_eq!(p("(100)").value, Value::Number(-100.0));
        assert_eq!(p("1e3").value, Value::Number(1000.0));
        assert_eq!(p("1 1/2").value, Value::Number(1.5));
        assert_eq!(p(".5").value, Value::Number(0.5));
    }

    /// Observed in Excel 365 (en-US): typed entry, VALUE and `--"text"` agree.
    #[test]
    fn accounting_parentheses() {
        let accepted: [(&str, f64, Option<&str>); 22] = [
            ("$(5)", -5.0, Some("\"$\"#,##0")),
            ("$ (5)", -5.0, Some("\"$\"#,##0")),
            ("$( 5 )", -5.0, Some("\"$\"#,##0")),
            ("$ ( 1,234 )", -1234.0, Some("\"$\"#,##0")),
            ("$(1,234)", -1234.0, Some("\"$\"#,##0")),
            ("$(1,000.50)", -1000.5, Some("\"$\"#,##0.00")),
            ("$(1,234.)", -1234.0, Some("\"$\"#,##0.00")),
            ("$(.5)", -0.5, Some("\"$\"#,##0.00")),
            ("$(0)", 0.0, Some("\"$\"#,##0")),
            (" $(5) ", -5.0, Some("\"$\"#,##0")),
            ("($5)", -5.0, Some("\"$\"#,##0")),
            ("( $ 1,234 )", -1234.0, Some("\"$\"#,##0")),
            ("(5)", -5.0, None),
            ("( 5 )", -5.0, None),
            ("(1,234.5)", -1234.5, Some("#,##0.00")),
            ("(1e-3)", -0.001, Some("0.00E+00")),
            ("(5)%", -0.05, Some("0%")),
            ("( 5 ) %", -0.05, Some("0%")),
            ("(5%)", -0.05, Some("0%")),
            ("(5.)%", -0.05, Some("0.00%")),
            ("(1,234)%", -12.34, Some("0%")),
            ("(1 1/2)", -1.5, Some("# ?/?")),
        ];
        for (s, n, f) in accepted {
            assert_eq!(p(s), Parsed { value: Value::Number(n), format: f }, "{s}");
            assert_eq!(parse_number_text(s), Some(n), "{s}");
        }
        for s in [
            "$5%",
            "$(5%)",
            "$(5)%",
            "($5%)",
            "($5)%",
            "$ ( 5 ) %",
            "(5)%%",
            "(5%)%",
            "((5))",
            "(-5)",
            "(+5)",
            "($-5)",
            "($ -5)",
            "($+5)",
            "(-$5)",
            "$(-5)",
            "$ (-5)",
            "$(+5)",
            "-(5)",
            "-$(5)",
            "+$(5)",
            "$+(5)",
            "$$(5)",
            "$ $(5)",
            "$((5))",
            "($(5))",
            "(-1 1/2)",
            "()",
            "$()",
            "(5)$",
            "$(5)$",
            "(5)(5)",
            "$(5)0",
            "(5)e3",
            "(5)-",
            "(5-)",
            "$(5-)",
            "$(5",
            "$5)",
            "(5",
            "$(1,23)",
            "$(,5)",
            "(5e)",
            "(1/2)",
            "$(1/2)",
            "(3/4/2026)",
            "$(3/4/2026)",
            "(10:30)",
            "$(10:30)",
        ] {
            assert_eq!(p(s).value, Value::text(s), "{s}");
            assert_eq!(parse_number_text(s), None, "{s}");
        }
    }

    #[test]
    fn deeply_nested_parentheses_do_not_overflow() {
        // #2180: coercion used to recurse once per parenthesis and overflow the stack. Excel reads
        // one pair only, so nesting is text now, and it is rejected without recursing.
        let depth = 100_000;
        let s = format!("{}1{}", "(".repeat(depth), ")".repeat(depth));
        assert_eq!(parse_number_text(&s), None);
        assert_eq!(p(&s).value, Value::text(s.as_str()));
        let odd = format!("{}1{}", "(".repeat(depth + 1), ")".repeat(depth + 1));
        assert_eq!(parse_number_text(&odd), None);
        let unbalanced = format!("{}1{}", "(".repeat(depth), ")".repeat(depth - 1));
        assert_eq!(parse_number_text(&unbalanced), None);
        // A single pair still reads.
        assert_eq!(parse_number_text("(100)"), Some(-100.0));
        assert_eq!(parse_number_text("( $1,200.50 )"), Some(-1200.5));
        assert_eq!(parse_number_text("()"), None);
    }

    #[test]
    fn texts_and_specials() {
        assert_eq!(p("hello").value, Value::text("hello"));
        assert_eq!(p("'123").value, Value::text("123"));
        assert_eq!(p("true").value, Value::Bool(true));
        assert_eq!(p("#N/A").value, Value::Error(CellError::NA));
        assert_eq!(p("e").value, Value::text("e"));
        assert_eq!(p("-").value, Value::text("-"));
        assert_eq!(p("1.2.3.4").value, Value::text("1.2.3.4"));
    }

    #[test]
    fn dates_and_times() {
        assert_eq!(p("10/7/2026").value, Value::Number(46302.0));
        assert_eq!(p("2026-10-07").value, Value::Number(46302.0));
        assert_eq!(p("7-Oct-2026").value, Value::Number(46302.0));
        assert_eq!(p("Oct 7, 2026").value, Value::Number(46302.0));
        assert_eq!(p("2/30/2026").value, Value::text("2/30/2026"));
        assert_eq!(p("7/4/1776").value, Value::text("7/4/1776"));
        assert_eq!(p("1776-07-04").value, Value::text("1776-07-04"));
        assert_eq!(p("4-Jul-1776").value, Value::text("4-Jul-1776"));
        assert_eq!(p("12/31/1899").value, Value::text("12/31/1899"));
        assert_eq!(p("1/1/1900").value, Value::Number(1.0));
        assert_eq!(p("12:00").value, Value::Number(0.5));
        assert_eq!(p("6:00 PM").value, Value::Number(0.75));
        assert_eq!(p("12:00 AM").value, Value::Number(0.0));
        assert_eq!(p("10/7/2026 18:00").value, Value::Number(46302.75));
        assert_eq!(p("25:00").value, Value::Number(25.0 / 24.0));
        assert_eq!(p("25:00").format, Some("[h]:mm:ss"));
        assert_eq!(p("23:59").format, Some("h:mm"));
    }

    #[test]
    fn fictitious_1900_02_29() {
        // Excel accepts 29 February 1900 (serial 60) and keeps 1 March 1900 at 61.
        assert_eq!(p("2/29/1900").value, Value::Number(60.0));
        assert_eq!(p("1900-02-29").value, Value::Number(60.0));
        assert_eq!(p("29-Feb-1900").value, Value::Number(60.0));
        assert_eq!(p("2/28/1900").value, Value::Number(59.0));
        assert_eq!(p("3/1/1900").value, Value::Number(61.0));
        assert_eq!(p("2/29/1901").value, Value::text("2/29/1901"));
        assert_eq!(p("2/30/1900").value, Value::text("2/30/1900"));
        // The 1904 system starts after it.
        assert_eq!(parse_input("2/29/1900", DateSystem::D1904).value, Value::text("2/29/1900"));
        assert_eq!(parse_input("2/29/1904", DateSystem::D1904).value, Value::Number(59.0));
    }

    #[test]
    fn numbers_stored_as_text() {
        for (text, n) in [
            ("123", 123.0),
            (" 42 ", 42.0),
            ("-1,000.5", -1000.5),
            ("$3", 3.0),
            ("50%", 0.5),
            ("1E3", 1000.0),
            ("(100)", -100.0),
            ("$(5)", -5.0),
            ("(5)%", -0.05),
        ] {
            assert_eq!(number_stored_as_text(text), Some(n), "{text}");
        }
        // Dates, times, fractions, words and blanks are not flagged.
        for text in ["3/4/2026", "10:30", "1 1/2", "abc", "12abc", "", "  ", "TRUE", "#N/A", "((1))", "(-5)", "$(5)%", "(1/2)"] {
            assert_eq!(number_stored_as_text(text), None, "{text}");
        }
    }
}
