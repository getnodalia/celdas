// SPDX-License-Identifier: MIT OR Apache-2.0
//! Numbers in decimal, scientific and fraction sections, and in sections with `General`.

use celdas_core::region::Region;

use crate::code::{Denominator, Fraction, Item, Pad, Role, Section};
use crate::dec::Dec;
use crate::general::push_general;

/// More decimals than this are zeros.
const MAX_DECIMALS: usize = 400;
/// The width of `General` inside a code.
const GENERAL_WIDTH: usize = 11;

/// The text being built.
#[derive(Default)]
pub(crate) struct Out {
    pub text: String,
    pub fill: Option<(char, usize)>,
}

impl Out {
    /// Shows an item that stands for itself.
    pub(crate) fn literal(&mut self, item: &Item) {
        match item {
            Item::Char(c) => self.text.push(*c),
            Item::Str(s) => self.text.push_str(s),
            Item::Fill(c) => self.fill = Some((*c, self.text.len())),
            Item::Digit(Pad::Zero) => self.text.push('0'),
            Item::Digit(Pad::Hash) => self.text.push('#'),
            Item::Digit(Pad::Question) => self.text.push('?'),
            Item::Point => self.text.push('.'),
            Item::Comma => self.text.push(','),
            Item::Percent => self.text.push('%'),
            Item::Slash => self.text.push('/'),
            Item::TimeSep => self.text.push(':'),
            _ => {}
        }
    }
}

fn pad_of(item: &Item) -> Pad {
    match item {
        Item::Digit(p) => *p,
        _ => Pad::Hash,
    }
}

/// The digits of a whole number that one placeholder shows: its own, and all that are left if it
/// is the leftmost.
fn whole_digits(out: &mut String, value: &Dec, len: usize, r: usize, placeholders: usize, pad: Pad, group: Option<&Region>) {
    let top = if r + 1 == placeholders { len.max(r + 1) - 1 } else { r };
    for p in (r..=top).rev() {
        let shown = if p < len { Some(value.digit_char(p as i32)) } else { pad.blank() };
        let Some(c) = shown else { continue };
        out.push(c);
        if let Some(region) = group
            && p > 0
            && region.group_before(p)
        {
            out.push(if c == ' ' { ' ' } else { region.group });
        }
    }
}

fn push_sign(out: &mut String, exponent: i32, plus: bool) {
    if exponent < 0 {
        out.push('-');
    } else if plus {
        out.push('+');
    }
}

/// A section with `General` or `@` among its text.
pub(crate) fn general(out: &mut Out, section: &Section, magnitude: f64, region: &Region) {
    for item in &section.items {
        match item {
            Item::General | Item::At => {
                push_general(&mut out.text, magnitude, GENERAL_WIDTH, region.decimal);
            }
            _ => out.literal(item),
        }
    }
}

/// Appends a number section for a magnitude; true when every digit of it is zero.
pub(crate) fn number(out: &mut Out, section: &Section, magnitude: f64, region: &Region) -> bool {
    let layout = &section.layout;
    if let Some(f) = layout.fraction {
        fraction(out, section, f, magnitude, region);
        return false;
    }
    let mut value = Dec::new(magnitude);
    let mut exponent = 0i32;
    let decimals = layout.decimals.min(MAX_DECIMALS) as i32;
    let step = layout.integers as i32;
    if layout.scientific {
        if !value.is_zero() {
            exponent = if step == 0 { value.exponent() + 1 } else { step * value.exponent().div_euclid(step) };
        }
        let mut mantissa = value;
        mantissa.shift(-exponent);
        mantissa.round(decimals);
        if mantissa.whole_len() > layout.integers {
            exponent += step.max(1);
            mantissa = value;
            mantissa.shift(-exponent);
            mantissa.round(decimals);
        }
        value = mantissa;
    } else {
        value.shift(2 * layout.percent - 3 * layout.scale);
        value.round(decimals);
    }
    // Zero in scientific notation fills every integer placeholder.
    let whole = if layout.scientific && value.is_zero() { layout.integers } else { value.whole_len() };
    let group = layout.group.then_some(region);
    // Whether the exponent shows a `+`.
    let mut plus = false;
    for (item, role) in section.items.iter().zip(&layout.roles) {
        match *role {
            Role::Silent => {}
            Role::Int(r) => whole_digits(&mut out.text, &value, whole, r, layout.integers, pad_of(item), group),
            Role::Point => {
                if layout.integers == 0 {
                    out.text.extend((0..whole as i32).rev().map(|p| value.digit_char(p)));
                }
                out.text.push(region.decimal);
            }
            Role::Dec(place) => {
                if !value.ends_before(place) {
                    out.text.push(value.digit_char(-(place as i32)));
                } else if let Some(c) = pad_of(item).blank() {
                    out.text.push(c);
                }
            }
            Role::Exp(r) => {
                // The sign goes with the digits, before the first placeholder.
                if r + 1 == layout.exponents {
                    push_sign(&mut out.text, exponent, plus);
                }
                let digits = Dec::new(f64::from(exponent.unsigned_abs()));
                let len = digits.whole_len().max(1);
                whole_digits(&mut out.text, &digits, len, r, layout.exponents, pad_of(item), None);
            }
            _ => match item {
                Item::Exponent { letter, plus: signed } => {
                    out.text.push(*letter);
                    plus = *signed;
                    if layout.exponents == 0 {
                        push_sign(&mut out.text, exponent, plus);
                        out.text.push_str(&exponent.unsigned_abs().to_string());
                    }
                }
                _ => out.literal(item),
            },
        }
    }
    // A section of text alone is never "all zeros".
    layout.digits && value.is_zero()
}

/// The fraction closest to `part`, which is in `0..1`, with a denominator of at most `max`; the
/// smallest such denominator on a tie.
fn closest(part: f64, max: u64) -> (u64, u64) {
    let bits = part.to_bits();
    let raw = (bits >> 52) as i32 & 0x7ff;
    let mantissa = bits & ((1 << 52) - 1);
    let (m, shift) = if raw == 0 { (mantissa, 1074) } else { (mantissa | 1 << 52, 1075 - raw) };
    // Anything this small is closer to 0 than to 1/max.
    if m == 0 || !(0..=100).contains(&shift) {
        return (0, 1);
    }
    let (p, q, max) = (u128::from(m), 1u128 << shift, u128::from(max));
    // The distance of h/k from p/q, times q*k.
    let distance = |h: u128, k: u128| (p * k).abs_diff(h * q);
    let (mut n, mut d) = (p, q);
    let (mut h0, mut k0, mut h1, mut k1) = (0u128, 1u128, 1u128, 0u128);
    while d != 0 {
        let a = n / d;
        let k = a.saturating_mul(k1).saturating_add(k0);
        if k > max {
            let t = (max - k0) / k1.max(1);
            let (h, k) = (t * h1 + h0, t * k1 + k0);
            if k > 0 && t > 0 && distance(h, k) * k1 < distance(h1, k1) * k {
                return (h as u64, k as u64);
            }
            break;
        }
        (h0, k0, h1, k1) = (h1, k1, a * h1 + h0, k);
        (n, d) = (d, n % d);
    }
    (h1 as u64, k1.max(1) as u64)
}

/// `magnitude`, scaled by a power of ten, as a whole part and a fraction below one (or one, when a
/// mixed number has none to carry it to).
fn split(f: Fraction, mixed: bool, magnitude: f64, scale: i32) -> (f64, u64, u64) {
    let magnitude = if scale == 0 {
        magnitude
    } else {
        let mut scaled = Dec::new(magnitude);
        scaled.shift(scale);
        scaled.to_f64()
    };
    let mut whole = magnitude.floor();
    let part = magnitude - whole;
    let (mut top, bottom) = match f.denominator {
        Denominator::Fixed(d) => ((part * d as f64).round() as u64, d),
        Denominator::UpTo(max) => closest(part, max),
    };
    if mixed && top >= bottom {
        whole += 1.0;
        top -= bottom;
    }
    (whole, top, bottom)
}

/// The magnitude the fraction shows, as a number again.
pub(crate) fn round_fraction(f: Fraction, mixed: bool, magnitude: f64, scale: i32) -> f64 {
    let (whole, top, bottom) = split(f, mixed, magnitude, scale);
    let shown = (whole * bottom as f64 + top as f64) / bottom as f64;
    // Multiplying a huge whole part can overflow; it has no fraction to lose.
    let shown = if shown.is_finite() { shown } else { whole };
    if scale == 0 {
        return shown;
    }
    let mut back = Dec::new(shown);
    back.shift(-scale);
    back.to_f64()
}

fn fraction(out: &mut Out, section: &Section, f: Fraction, magnitude: f64, region: &Region) {
    let layout = &section.layout;
    let mixed = layout.integers > 0;
    let (whole, top, bottom) = split(f, mixed, magnitude, 2 * layout.percent - 3 * layout.scale);
    let numerator = if mixed { top as f64 } else { whole * bottom as f64 + top as f64 };
    let hide_fraction = mixed && top == 0 && !f.shows_zero;
    let whole_value = Dec::new(whole);
    let whole_len = if hide_fraction && whole == 0.0 { 1 } else { whole_value.whole_len() };
    // A whole part that shows nothing takes the separator with it.
    let no_whole = whole_len == 0 && layout.roles.iter().zip(&section.items).all(|(r, i)| !matches!(r, Role::Int(_)) || pad_of(i) == Pad::Hash);
    let top_value = Dec::new(numerator);
    let top_len = top_value.whole_len().max(1);
    let group = layout.group.then_some(region);
    for (item, role) in section.items.iter().zip(&layout.roles) {
        match *role {
            Role::Silent => {}
            Role::Int(r) => whole_digits(&mut out.text, &whole_value, whole_len, r, layout.integers, pad_of(item), group),
            Role::Separator if no_whole || (hide_fraction && !f.aligned) => {
                if f.aligned {
                    out.text.push(' ');
                } else if let Item::Fill(_) = item {
                    out.literal(item);
                }
            }
            Role::Num(_) | Role::Slash if hide_fraction => {
                if f.aligned {
                    out.text.push(' ');
                    if *role == Role::Slash {
                        out.text.extend(std::iter::repeat_n(' ', f.width));
                    }
                }
            }
            Role::Num(r) => whole_digits(&mut out.text, &top_value, top_len, r, f.numerators, pad_of(item), None),
            Role::Slash => {
                out.text.push('/');
                let digits = bottom.to_string();
                out.text.push_str(&digits);
                if let Some(c) = f.pad.blank() {
                    out.text.extend(std::iter::repeat_n(c, f.width.saturating_sub(digits.len())));
                }
            }
            _ => out.literal(item),
        }
    }
}
