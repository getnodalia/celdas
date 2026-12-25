// SPDX-License-Identifier: MIT OR Apache-2.0
//! Date and time sections, in the Gregorian or the tabular Islamic calendar.

use std::fmt::Write as _;

use celdas_core::date::{DateSystem, datetime_from_serial, days_from_civil, max_serial};
use celdas_core::region::Region;

use crate::code::{Item, Section, Unit};
use crate::general::push_general;
use crate::number::Out;

const HIJRI_MONTHS: [&str; 12] = [
    "محرم",
    "صفر",
    "ربيع\u{a0}الأول",
    "ربيع\u{a0}الثاني",
    "جمادى\u{a0}الأولى",
    "جمادى\u{a0}الثانية",
    "رجب",
    "شعبان",
    "رمضان",
    "شوال",
    "ذو\u{a0}القعدة",
    "ذو\u{a0}الحجة",
];
const HIJRI_WEEKDAYS: [&str; 7] = ["الأحد", "الإثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت"];

/// The years of each thirty that have 355 days.
const LEAP_YEARS: [i64; 11] = [2, 5, 7, 10, 13, 15, 18, 21, 24, 26, 29];
const CYCLE_DAYS: i64 = 30 * 354 + 11;

/// Year, month and day of the tabular Islamic calendar, for a day counted from 1970-01-01.
fn hijri(days: i64) -> (i64, usize, i64) {
    // 1 Muharram 1 is 18 July 622.
    let since = days - days_from_civil(622, 7, 18);
    let (cycles, mut left) = (since.div_euclid(CYCLE_DAYS), since.rem_euclid(CYCLE_DAYS));
    let mut year = 1;
    loop {
        let length = 354 + i64::from(LEAP_YEARS.contains(&year));
        if left < length || year >= 30 {
            break;
        }
        left -= length;
        year += 1;
    }
    let mut month = 0;
    while month < 11 {
        let length = 30 - (month as i64 % 2);
        if left < length {
            break;
        }
        left -= length;
        month += 1;
    }
    (cycles * 30 + year, month + 1, left + 1)
}

struct Calendar {
    year: i64,
    month: usize,
    day: i64,
    weekday: usize,
}

fn calendar(section: &Section, sys: DateSystem, day: i64) -> Option<Calendar> {
    let serial = if section.hijri && sys == DateSystem::D1900 {
        match day {
            // The 29 February 1900 that never was.
            60 => return None,
            0 => 1,
            _ => day,
        }
    } else {
        day
    };
    let parts = datetime_from_serial(sys, serial as f64)?;
    let weekday = parts.weekday as usize;
    if !section.hijri {
        return Some(Calendar { year: i64::from(parts.year), month: parts.month as usize, day: i64::from(parts.day), weekday });
    }
    let (year, month, day) = hijri(days_from_civil(parts.year, parts.month, parts.day));
    Some(Calendar { year, month, day, weekday })
}

fn number(out: &mut String, n: i64, digits: usize) {
    // Writing to a String cannot fail.
    let _ = write!(out, "{n:0digits$}", digits = digits.min(20));
}

/// Appends a date section; `None` when the value is outside what it can show.
pub(crate) fn date(out: &mut Out, section: &Section, value: f64, sys: DateSystem, region: &Region) -> Option<()> {
    if value < 0.0 && !section.elapsed {
        return None;
    }
    let magnitude = value.abs();
    let max = max_serial(sys);
    if magnitude > max as f64 + 1.0 {
        return None;
    }
    // The value is rounded to the smallest unit shown before it is split.
    let places = section.items.iter().map(|i| if let Item::Fraction(n) = i { (*n).min(3) } else { 0 }).max().unwrap_or(0);
    let unit = 10i64.pow(places as u32);
    let total = (magnitude * 86_400.0 * unit as f64).round() as i64;
    let day = total / (86_400 * unit);
    if day > max {
        return None;
    }
    let seconds = total / unit;
    let fraction = total % unit;
    let clock = seconds % 86_400;
    let (hour, minute, second) = (clock / 3600, clock / 60 % 60, clock % 60);
    let date = calendar(section, sys, day)?;
    let names = section.names.unwrap_or(region);
    let half_days = section.items.iter().any(|i| matches!(i, Item::AmPm(_)));
    let day_shown = section.items.iter().any(|i| matches!(i, Item::Day(1 | 2)));
    for item in &section.items {
        match item {
            Item::Year(false) => number(&mut out.text, date.year % 100, 2),
            Item::Year(true) => number(&mut out.text, date.year, 4),
            Item::Month(n @ (1 | 2)) => number(&mut out.text, date.month as i64, *n),
            Item::Month(n) => {
                let index = date.month.wrapping_sub(1);
                let name = if section.hijri {
                    HIJRI_MONTHS.get(index).copied()
                } else if *n == 3 {
                    names.months_abbr.get(index).copied()
                } else if *n == 5 {
                    names.months.get(index).copied()
                } else {
                    Some(names.month_name(date.month as u32, day_shown))
                };
                let name = name.unwrap_or_default();
                if *n == 5 {
                    out.text.extend(name.chars().next());
                } else {
                    out.text.push_str(name);
                }
            }
            Item::Day(n @ (1 | 2)) => number(&mut out.text, date.day, *n),
            Item::Day(n) => {
                let name = if section.hijri {
                    HIJRI_WEEKDAYS.get(date.weekday)
                } else if *n == 3 {
                    names.weekdays_abbr.get(date.weekday)
                } else {
                    names.weekdays.get(date.weekday)
                };
                out.text.push_str(name.copied().unwrap_or_default());
            }
            Item::Hour(n) => number(&mut out.text, if half_days { (hour + 11) % 12 + 1 } else { hour }, (*n).min(2)),
            Item::Minute(n) => number(&mut out.text, minute, (*n).min(2)),
            Item::Second(n) => number(&mut out.text, second, (*n).min(2)),
            Item::Fraction(n) => {
                out.text.push(region.decimal);
                let shown = (*n).min(3);
                number(&mut out.text, fraction / 10i64.pow((places - shown) as u32), shown);
                out.text.extend(std::iter::repeat_n('0', n - shown));
            }
            Item::Elapsed(u, n) => {
                let count = match u {
                    Unit::Hours => seconds / 3600,
                    Unit::Minutes => seconds / 60,
                    Unit::Seconds => seconds,
                };
                number(&mut out.text, count, *n);
            }
            Item::AmPm(None) => out.text.push_str(names.am_pm.get(usize::from(hour >= 12)).copied().unwrap_or_default()),
            Item::AmPm(Some((a, p))) => out.text.push(if hour >= 12 { *p } else { *a }),
            Item::Slash => out.text.push(region.date_sep),
            Item::TimeSep => out.text.push(region.time_sep),
            Item::General | Item::At => {
                push_general(&mut out.text, magnitude, 11, region.decimal);
            }
            _ => out.literal(item),
        }
    }
    Some(())
}
