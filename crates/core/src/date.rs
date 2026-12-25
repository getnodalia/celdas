// SPDX-License-Identifier: MIT OR Apache-2.0
//! Date serial numbers as Excel counts them, and the clock.
//!
//! Calendar arithmetic is `chrono`'s; years beyond its range are reached by whole 400-year cycles,
//! after which the Gregorian calendar repeats.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// Which day serial number 0 is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DateSystem {
    /// Serial 1 is 1 January 1900, with the 29 February 1900 that never was as serial 60.
    #[default]
    D1900,
    /// Serial 0 is 1 January 1904.
    D1904,
}

/// The parts of a serial number. `weekday` counts from Sunday = 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub milli: u32,
    pub weekday: u32,
}

pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Days in the 400 years after which the calendar repeats.
const CYCLE_DAYS: i64 = 146_097;
/// Days from 0001-01-01 (day 1) to 1970-01-01.
const UNIX_FROM_CE: i64 = 719_163;
/// Days from 1970-01-01 to the day before serial 1, and to the day that keeps March 1900 on.
const BEFORE_1900: i64 = -25_568;
const AFTER_FEBRUARY_1900: i64 = -25_569;
const EPOCH_1904: i64 = -24_107;
const DAY_MS: i64 = 86_400_000;

/// Days from 1970-01-01, or 0 when there is no such date.
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    match NaiveDate::from_ymd_opt(y, m, d) {
        Some(date) => days_of(date),
        None => days_outside_chrono(y, m, d),
    }
}

fn days_of(date: NaiveDate) -> i64 {
    i64::from(date.num_days_from_ce()) - UNIX_FROM_CE
}

#[cold]
fn days_outside_chrono(y: i32, m: u32, d: u32) -> i64 {
    let year = 2000 + y.rem_euclid(400);
    let cycles = (i64::from(y) - i64::from(year)) / 400;
    NaiveDate::from_ymd_opt(year, m, d).map_or(0, |date| days_of(date) + cycles * CYCLE_DAYS)
}

/// The date so many days from 1970-01-01. The year saturates at the limits of `i32`.
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let rest = UNIX_FROM_CE + z.rem_euclid(CYCLE_DAYS);
    let Some(date) = NaiveDate::from_num_days_from_ce_opt(rest as i32) else { return (1970, 1, 1) };
    let year = i64::from(date.year()) + z.div_euclid(CYCLE_DAYS) * 400;
    (year.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32, date.month(), date.day())
}

pub fn is_leap(y: i32) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

/// 0 for a month that does not exist.
pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(is_leap(y)),
        _ => 0,
    }
}

/// Like [`days_in_month`], with the February 1900 of the 1900 date system.
pub fn days_in_month_in(sys: DateSystem, y: i32, m: u32) -> u32 {
    if sys == DateSystem::D1900 && y == 1900 && m == 2 { 29 } else { days_in_month(y, m) }
}

/// The serial number of 31 December 9999.
pub fn max_serial(sys: DateSystem) -> i64 {
    match sys {
        DateSystem::D1900 => 2_958_465,
        DateSystem::D1904 => 2_957_003,
    }
}

/// Excel's `DATE`: years below 1900 count from 1900, and months and days roll over.
pub fn serial_from_ymd(sys: DateSystem, year: i64, month: i64, day: i64) -> Option<f64> {
    let year = if (0..1900).contains(&year) { year + 1900 } else { year };
    let months = year.checked_mul(12)?.checked_add(month.checked_sub(1)?)?;
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
    let first_year = match sys {
        DateSystem::D1900 => 1900,
        DateSystem::D1904 => 1904,
    };
    if !(first_year..=9999).contains(&year) {
        return None;
    }
    let days = days_from_civil(year as i32, month, 1);
    let first = match sys {
        DateSystem::D1900 if year == 1900 && month < 3 => days - BEFORE_1900,
        DateSystem::D1900 => days - AFTER_FEBRUARY_1900,
        DateSystem::D1904 => days - EPOCH_1904,
    };
    let serial = first.checked_add(day.checked_sub(1)?)?;
    (0..=max_serial(sys)).contains(&serial).then_some(serial as f64)
}

/// The year, month, day and weekday of a whole serial number within range.
fn date_of(sys: DateSystem, day: i64) -> (i32, u32, u32, u32) {
    let (year, month, date) = match sys {
        DateSystem::D1900 if day == 0 => (1900, 1, 0),
        DateSystem::D1900 if day == 60 => (1900, 2, 29),
        DateSystem::D1900 if day < 60 => civil_from_days(day + BEFORE_1900),
        DateSystem::D1900 => civil_from_days(day + AFTER_FEBRUARY_1900),
        DateSystem::D1904 => civil_from_days(day + EPOCH_1904),
    };
    let weekday = match sys {
        DateSystem::D1900 => (day + 6) % 7,
        DateSystem::D1904 => (day + 5) % 7,
    };
    (year, month, date, weekday as u32)
}

/// The parts of a serial number, its time rounded to the millisecond. `None` outside the calendar.
pub fn datetime_from_serial(sys: DateSystem, serial: f64) -> Option<DateTime> {
    if !(0.0..=max_serial(sys) as f64 + 1.0).contains(&serial) {
        return None;
    }
    let total = (serial * DAY_MS as f64).round() as i64;
    let (days, ms) = (total / DAY_MS, (total % DAY_MS) as u32);
    if days > max_serial(sys) {
        return None;
    }
    let (year, month, day, weekday) = date_of(sys, days);
    Some(DateTime { year, month, day, hour: ms / 3_600_000, minute: ms / 60_000 % 60, second: ms / 1000 % 60, milli: ms % 1000, weekday })
}

/// A time as a fraction of a day, not wrapped.
pub fn time_fraction(h: f64, m: f64, s: f64) -> f64 {
    (h * 3600.0 + m * 60.0 + s) / 86_400.0
}

/// Milliseconds since 1970-01-01 UTC.
pub fn unix_now_ms() -> Option<f64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        Some(chrono::Utc::now().timestamp_millis() as f64)
    }
    #[cfg(target_arch = "wasm32")]
    {
        Some(js_sys::Date::now())
    }
}

/// The 1900-system serial of an instant, in UTC.
pub fn serial_from_unix_ms(ms: f64) -> f64 {
    25_569.0 + ms / DAY_MS as f64
}

/// Seconds the local zone is ahead of UTC at an instant.
fn local_offset_seconds(ms: f64) -> f64 {
    if !ms.is_finite() {
        return 0.0;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use chrono::{Local, Offset, TimeZone};
        chrono::DateTime::from_timestamp_millis(ms as i64)
            .map_or(0.0, |utc| f64::from(Local.offset_from_utc_datetime(&utc.naive_utc()).fix().local_minus_utc()))
    }
    #[cfg(target_arch = "wasm32")]
    {
        let offset = js_sys::Date::new(&ms.into()).get_timezone_offset();
        if offset.is_finite() { -offset * 60.0 } else { 0.0 }
    }
}

/// The 1900-system serial of an instant, in the local zone.
pub fn local_serial_from_unix_ms(ms: f64) -> f64 {
    serial_from_unix_ms(ms) + local_offset_seconds(ms) / 86_400.0
}

/// A 1900-system serial in the given date system.
pub fn serial_in_system(sys: DateSystem, serial_1900: f64) -> f64 {
    match sys {
        DateSystem::D1900 => serial_1900,
        DateSystem::D1904 => serial_1900 - 1462.0,
    }
}
