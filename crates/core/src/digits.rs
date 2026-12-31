// SPDX-License-Identifier: MIT OR Apache-2.0
//! A double as fifteen significant decimal digits, the precision a cell has. Shared with
//! `celdas-numfmt`; not part of the public API.
//!
//! The digits are taken from the exact binary value with integer arithmetic. Magnitudes too
//! large or too small for that (where no exact tie can happen) go through the standard formatter.

/// Which way an exact binary tie at the sixteenth digit goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tie {
    Even,
    TowardZero,
}

const LOW: u64 = 100_000_000_000_000;
const HIGH: u64 = 1_000_000_000_000_000;

const fn powers<const N: usize>(base: u128) -> [u128; N] {
    let mut out = [1u128; N];
    let mut i = 1;
    while i < N {
        out[i] = out[i - 1] * base;
        i += 1;
    }
    out
}

const POW5: [u128; 31] = powers::<31>(5);
const POW10: [u128; 39] = powers::<39>(10);

/// How the discarded part of the quotient compares with one half.
#[derive(Clone, Copy)]
enum Rest {
    Below,
    Half,
    Above,
}

fn rest(remainder: u128, divisor: u128) -> Rest {
    match remainder.cmp(&(divisor - remainder)) {
        std::cmp::Ordering::Less => Rest::Below,
        std::cmp::Ordering::Equal => Rest::Half,
        std::cmp::Ordering::Greater => Rest::Above,
    }
}

/// `floor(m * 2^e * 10^k)` and what is left of it, when that fits the integer arithmetic.
fn scaled(m: u64, e: i32, k: i32) -> Option<(u128, Rest)> {
    let m = u128::from(m);
    if k >= 0 {
        let product = m * POW5.get(k as usize)?;
        let shift = e + k;
        if shift >= 0 {
            return (shift < product.leading_zeros() as i32).then(|| (product << shift, Rest::Below));
        }
        let shift = -shift;
        if shift >= 127 {
            return None;
        }
        let divisor = 1u128 << shift;
        Some((product >> shift, rest(product & (divisor - 1), divisor)))
    } else {
        let ten = *POW10.get((-k) as usize)?;
        let (num, den) = if e >= 0 {
            if e > 74 {
                return None;
            }
            (m << e, ten)
        } else {
            if -e >= ten.leading_zeros() as i32 {
                return None;
            }
            (m, ten << -e)
        };
        Some((num / den, rest(num % den, den)))
    }
}

/// The fifteen digits of `|a|`: `(d, x)` with `10^14 <= d < 10^15` and `|a|` close to
/// `d * 10^(x - 14)`. Zero and non-finite numbers give `(0, 0)`.
pub fn digits15(a: f64, tie: Tie) -> (u64, i32) {
    let a = a.abs();
    if a == 0.0 || !a.is_finite() {
        return (0, 0);
    }
    let bits = a.to_bits();
    let exponent = (bits >> 52) as i32;
    if exponent != 0 {
        let m = (bits & ((1 << 52) - 1)) | (1 << 52);
        // `floor(log10(2^(exponent - 1023)))`, which is the decimal exponent or one less.
        let mut x = ((exponent - 1023) * 315_653) >> 20;
        for _ in 0..2 {
            let Some((q, rest)) = scaled(m, exponent - 1075, 14 - x) else { break };
            if q >= u128::from(HIGH) {
                x += 1;
                continue;
            }
            let mut d = q as u64;
            let up = match rest {
                Rest::Below => false,
                Rest::Half => tie == Tie::Even && d & 1 == 1,
                Rest::Above => true,
            };
            d += u64::from(up);
            return if d == HIGH { (LOW, x + 1) } else { (d, x) };
        }
    }
    by_formatter(a)
}

fn by_formatter(a: f64) -> (u64, i32) {
    let text = format!("{a:.14e}");
    let (mantissa, exponent) = text.split_once('e').unwrap_or((text.as_str(), "0"));
    let d = mantissa.bytes().filter(u8::is_ascii_digit).fold(0u64, |d, b| d * 10 + u64::from(b - b'0'));
    (d, exponent.parse().unwrap_or(0))
}

/// The digits of `d` without its trailing zeros, written into `buf`; returns how many.
pub fn write_digits(mut d: u64, buf: &mut [u8; 15]) -> usize {
    for slot in buf.iter_mut().rev() {
        *slot = b'0' + (d % 10) as u8;
        d /= 10;
    }
    buf.iter().rposition(|&b| b != b'0').map_or(0, |i| i + 1)
}
