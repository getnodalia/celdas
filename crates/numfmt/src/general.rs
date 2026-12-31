// SPDX-License-Identifier: MIT OR Apache-2.0
//! The General format: as many digits as the width holds.

use std::fmt::Write as _;

use crate::dec::Dec;

/// Fixed notation below 1e-4 goes no further than this.
const SMALL_DECIMALS: usize = 12;
const MAX_WIDTH: usize = 1024;

/// `value` rounded to `decimals` places, in fixed notation without trailing zeros.
fn push_fixed(out: &mut String, value: &Dec, point: char) {
    let whole = value.whole_len();
    if whole == 0 {
        out.push('0');
    }
    out.extend((0..whole as i32).rev().map(|p| value.digit_char(p)));
    let mut place = 1;
    if !value.ends_before(place) {
        out.push(point);
    }
    while !value.ends_before(place) {
        out.push(value.digit_char(-(place as i32)));
        place += 1;
    }
}

fn push_scientific(out: &mut String, value: &Dec, point: char) {
    let top = value.exponent();
    out.push(value.digit_char(top));
    let mut below = 1;
    let mut pending = 0;
    while below < 15 {
        match value.digit(top - below) {
            0 => pending += 1,
            d => {
                if below == pending + 1 {
                    out.push(point);
                }
                out.extend(std::iter::repeat_n('0', pending as usize));
                out.push(char::from(b'0' + d));
                pending = 0;
            }
        }
        below += 1;
    }
    let sign = if top < 0 { '-' } else { '+' };
    // Writing to a String cannot fail.
    let _ = write!(out, "E{sign}{:02}", top.unsigned_abs());
}

/// Appends the General text of the magnitude `a`, of at most `width` characters. False, leaving
/// `out` as it was, when nothing fits.
pub(crate) fn push_general(out: &mut String, a: f64, width: usize, point: char) -> bool {
    let start = out.len();
    let fits = |out: &str| out.get(start..).is_some_and(|s| s.chars().count() <= width);
    if width == 0 {
        return false;
    }
    let value = Dec::new(a);
    if value.is_zero() {
        out.push('0');
        return true;
    }
    if a < 1e-4 {
        let mut fixed = value;
        fixed.round(SMALL_DECIMALS as i32);
        if !fixed.is_zero() {
            push_fixed(out, &fixed, point);
            if fits(out) {
                return true;
            }
            out.truncate(start);
        }
    } else {
        let whole = value.whole_len().max(1);
        if whole <= width {
            let mut fixed = value;
            fixed.round(width.saturating_sub(whole + 1).min(30) as i32);
            if fixed.whole_len() <= width {
                push_fixed(out, &fixed, point);
                return true;
            }
        }
    }
    for figures in (1..=width.min(15)).rev() {
        let mut rounded = value;
        rounded.round(figures as i32 - 1 - rounded.exponent());
        push_scientific(out, &rounded, point);
        if fits(out) {
            return true;
        }
        out.truncate(start);
    }
    false
}

/// The width General uses for a number: eleven characters and the sign.
pub fn general_width(n: f64) -> usize {
    if n < 0.0 { 12 } else { 11 }
}

/// The best General text of at most `max_chars` characters, or `None` when nothing fits.
pub fn format_general_fit(n: f64, max_chars: usize) -> Option<String> {
    if !n.is_finite() || max_chars == 0 {
        return None;
    }
    let mut width = max_chars.min(MAX_WIDTH);
    let mut out = String::with_capacity(24);
    if n < 0.0 {
        out.push('-');
        width -= 1;
    }
    push_general(&mut out, n.abs(), width, celdas_core::region::current().decimal).then_some(out)
}
