// SPDX-License-Identifier: MIT OR Apache-2.0
//! A magnitude as decimal digits: fifteen significant ones, scaled and rounded in decimal.

use celdas_core::digits::{Tie, digits15, write_digits};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Dec {
    /// Digit values, the most significant first, without trailing zeros.
    digits: [u8; 15],
    len: usize,
    /// The power of ten of the first digit; 0 for zero.
    exponent: i32,
}

const ZERO: Dec = Dec { digits: [0; 15], len: 0, exponent: 0 };

/// Powers of ten a double holds exactly.
const EXACT: [f64; 23] =
    [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22];

impl Dec {
    pub(crate) fn new(a: f64) -> Dec {
        let (d, exponent) = digits15(a, Tie::TowardZero);
        if d == 0 {
            return ZERO;
        }
        let mut ascii = [0u8; 15];
        let len = write_digits(d, &mut ascii);
        Dec { digits: ascii.map(|b| b - b'0'), len, exponent }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn exponent(&self) -> i32 {
        self.exponent
    }

    /// Multiplies by a power of ten.
    pub(crate) fn shift(&mut self, by: i32) {
        if !self.is_zero() {
            self.exponent = self.exponent.saturating_add(by);
        }
    }

    /// The digit worth `10^power`.
    pub(crate) fn digit(&self, power: i32) -> u8 {
        usize::try_from(self.exponent - power).ok().filter(|&i| i < self.len).and_then(|i| self.digits.get(i)).copied().unwrap_or(0)
    }

    pub(crate) fn digit_char(&self, power: i32) -> char {
        char::from(b'0' + self.digit(power))
    }

    /// Digits before the point; none below 1.
    pub(crate) fn whole_len(&self) -> usize {
        if self.is_zero() { 0 } else { usize::try_from(self.exponent + 1).unwrap_or(0) }
    }

    /// Whether every digit worth less than `10^-(place - 1)` is zero.
    pub(crate) fn ends_before(&self, place: usize) -> bool {
        let last = self.exponent - self.len as i32 + 1;
        self.is_zero() || i64::from(last) > -(place as i64)
    }

    /// Keeps `decimals` places, rounding half away from zero.
    pub(crate) fn round(&mut self, decimals: i32) {
        let keep = i64::from(self.exponent) + i64::from(decimals) + 1;
        if keep >= self.len as i64 {
            return;
        }
        let Ok(keep) = usize::try_from(keep) else {
            *self = ZERO;
            return;
        };
        let up = self.digits.get(keep).is_some_and(|&d| d >= 5);
        self.len = keep;
        for d in self.digits.iter_mut().skip(keep) {
            *d = 0;
        }
        if up {
            // Carry over the nines, which become trailing zeros.
            while self.len > 0 && self.digits.get(self.len - 1) == Some(&9) {
                self.len -= 1;
                if let Some(d) = self.digits.get_mut(self.len) {
                    *d = 0;
                }
            }
            if self.len == 0 {
                (self.len, self.exponent) = (1, self.exponent + 1);
                if let Some(d) = self.digits.first_mut() {
                    *d = 1;
                }
            } else if let Some(d) = self.digits.get_mut(self.len - 1) {
                *d += 1;
            }
        }
        while self.len > 0 && self.digits.get(self.len - 1) == Some(&0) {
            self.len -= 1;
        }
        if self.len == 0 {
            *self = ZERO;
        }
    }

    /// The nearest double.
    pub(crate) fn to_f64(self) -> f64 {
        let whole = self.digits.iter().take(self.len).fold(0u64, |n, &d| n * 10 + u64::from(d));
        let power = self.exponent - self.len as i32 + 1;
        let exact = EXACT.get(power.unsigned_abs() as usize);
        match exact {
            Some(scale) if power >= 0 => whole as f64 * scale,
            Some(scale) => whole as f64 / scale,
            None => format!("{whole}e{power}").parse().unwrap_or(0.0),
        }
    }
}
