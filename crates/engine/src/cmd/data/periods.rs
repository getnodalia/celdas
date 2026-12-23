// SPDX-License-Identifier: MIT OR Apache-2.0
//! Filters by date: a period counted from today (`thisMonth`), a quarter or a month of any year,
//! and the years, months and days ticked in the filter's list.

use celdas_core::date::{DateTime, datetime_from_serial, serial_from_ymd, serial_in_system};
use celdas_core::{DateSystem, Value};

use super::{EngineError, Json, Result, bad};

/// The most groups of dates one filter takes.
const MAX_GROUPS: usize = 100_000;

/// Whether a cell's value is a date in `period`, one of [`celdas_model::DATE_PERIODS`]. `now` is
/// today's date and time in the 1900 system.
pub(super) fn in_period(period: &str, v: &Value, sys: DateSystem, now: f64) -> bool {
    let Some(day) = v.as_f64().map(f64::floor) else { return false };
    let Some(at) = datetime_from_serial(sys, day) else { return false };
    let number = |prefix: char| period.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
    if let Some(q) = number('Q') {
        return at.month.saturating_sub(1) / 3 + 1 == q;
    }
    if let Some(m) = number('M') {
        return at.month == m;
    }
    let today = serial_in_system(sys, now).floor();
    let Some(t) = datetime_from_serial(sys, today) else { return false };
    let days = |from: f64, n: f64| Some((from, from + n));
    let months = |first: i64, n: i64| {
        let start = |m: i64| serial_from_ymd(sys, i64::from(t.year), m, 1);
        Some((start(first)?, start(first + n)?))
    };
    let (week, month) = (today - f64::from(t.weekday), i64::from(t.month));
    let quarter = month - (month - 1).rem_euclid(3);
    let span = match period {
        "today" => days(today, 1.0),
        "yesterday" => days(today - 1.0, 1.0),
        "tomorrow" => days(today + 1.0, 1.0),
        "thisWeek" => days(week, 7.0),
        "lastWeek" => days(week - 7.0, 7.0),
        "nextWeek" => days(week + 7.0, 7.0),
        "thisMonth" => months(month, 1),
        "lastMonth" => months(month - 1, 1),
        "nextMonth" => months(month + 1, 1),
        "thisQuarter" => months(quarter, 3),
        "lastQuarter" => months(quarter - 3, 3),
        "nextQuarter" => months(quarter + 3, 3),
        "thisYear" => months(1, 12),
        "lastYear" => months(-11, 12),
        "nextYear" => months(13, 12),
        "yearToDate" => serial_from_ymd(sys, i64::from(t.year), 1, 1).map(|from| (from, today + 1.0)),
        _ => None,
    };
    span.is_some_and(|(from, to)| day >= from && day < to)
}

/// The parts of a date, from the year down to the second.
fn parts(d: &DateTime) -> [u32; 6] {
    [u32::try_from(d.year).unwrap_or(0), d.month, d.day, d.hour, d.minute, d.second]
}

/// Whether a cell's value is a date in one of `groups`.
pub(super) fn in_groups(groups: &[Vec<u32>], v: &Value, sys: DateSystem) -> bool {
    let Some(d) = v.as_f64().and_then(|n| datetime_from_serial(sys, n)) else { return false };
    let d = parts(&d);
    groups.iter().any(|g| !g.is_empty() && d.starts_with(g))
}

/// The period `p.period` names.
pub(super) fn period_param(p: &Json) -> Result<Option<String>> {
    let Some(v) = p.get("period") else { return Ok(None) };
    let known = v.as_str().and_then(|name| celdas_model::DATE_PERIODS.iter().find(|x| x.eq_ignore_ascii_case(name)));
    match known {
        Some(name) => Ok(Some((*name).to_string())),
        None => Err(bad("data.filterBy", format!("unknown `period` {v}; use one of {}", celdas_model::DATE_PERIODS.join(", ")))),
    }
}

/// `["2026", "2026-03", "2026-03-15 10:30"]` as groups of dates.
pub(super) fn groups_param(p: &Json) -> Result<Option<Vec<Vec<u32>>>> {
    let Some(list) = p.get("dates") else { return Ok(None) };
    let wrong = |what: &Json| -> EngineError {
        bad("data.filterBy", format!("`dates` is a list of years, months or days (\"2026\", \"2026-03\", \"2026-03-15 10:30:00\"), not {what}"))
    };
    let list = list.as_array().filter(|l| l.len() <= MAX_GROUPS).ok_or_else(|| wrong(&Json::Null))?;
    let group = |v: &Json| -> Option<Vec<u32>> {
        let text = v.as_str().map(str::to_string).or_else(|| v.as_u64().map(|n| n.to_string()))?;
        let g: Vec<u32> = text.split(['-', ' ', 'T', ':']).map(|n| n.parse().ok()).collect::<Option<_>>()?;
        celdas_model::is_date_group(&g).then_some(g)
    };
    list.iter().map(|v| group(v).ok_or_else(|| wrong(v))).collect::<Result<Vec<_>>>().map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serial(y: i64, m: i64, d: i64) -> f64 {
        serial_from_ymd(DateSystem::D1900, y, m, d).unwrap()
    }

    /// The first and last day of 2024–2028 that a period holds when today is `today`.
    fn span(period: &str, today: f64) -> (f64, f64) {
        let days: Vec<f64> = (serial(2024, 1, 1) as i64..=serial(2028, 12, 31) as i64)
            .map(|n| n as f64)
            .filter(|n| in_period(period, &Value::Number(*n + 0.75), DateSystem::D1900, today + 0.5))
            .collect();
        (days[0], days[days.len() - 1])
    }

    #[test]
    fn periods_start_and_end_where_the_calendar_says() {
        // Wednesday, 23 December 2026: next month and next quarter are in another year.
        let today = serial(2026, 12, 23);
        for (period, from, to) in [
            ("today", (2026, 12, 23), (2026, 12, 23)),
            ("yesterday", (2026, 12, 22), (2026, 12, 22)),
            ("tomorrow", (2026, 12, 24), (2026, 12, 24)),
            ("thisWeek", (2026, 12, 20), (2026, 12, 26)),
            ("lastWeek", (2026, 12, 13), (2026, 12, 19)),
            ("nextWeek", (2026, 12, 27), (2027, 1, 2)),
            ("thisMonth", (2026, 12, 1), (2026, 12, 31)),
            ("lastMonth", (2026, 11, 1), (2026, 11, 30)),
            ("nextMonth", (2027, 1, 1), (2027, 1, 31)),
            ("thisQuarter", (2026, 10, 1), (2026, 12, 31)),
            ("lastQuarter", (2026, 7, 1), (2026, 9, 30)),
            ("nextQuarter", (2027, 1, 1), (2027, 3, 31)),
            ("thisYear", (2026, 1, 1), (2026, 12, 31)),
            ("lastYear", (2025, 1, 1), (2025, 12, 31)),
            ("nextYear", (2027, 1, 1), (2027, 12, 31)),
            ("yearToDate", (2026, 1, 1), (2026, 12, 23)),
        ] {
            let day = |(y, m, d): (i64, i64, i64)| serial(y, m, d);
            assert_eq!(span(period, today), (day(from), day(to)), "{period}");
        }
        assert_eq!(span("lastQuarter", serial(2026, 2, 3)), (serial(2025, 10, 1), serial(2025, 12, 31)));
    }

    #[test]
    fn a_month_and_a_quarter_are_those_of_every_year() {
        let holds = |p: &str, y, m, d| in_period(p, &Value::Number(serial(y, m, d)), DateSystem::D1900, 46_000.0);
        assert!(holds("M2", 2020, 2, 29) && holds("M2", 2027, 2, 1) && !holds("M2", 2027, 3, 1));
        assert!(holds("Q4", 1999, 12, 31) && holds("Q1", 2030, 3, 31) && !holds("Q1", 2030, 4, 1));
        assert!(!in_period("today", &Value::Text("23/12/2026".into()), DateSystem::D1900, 46_000.0));
        assert!(!in_period("M1", &Value::Number(-5.0), DateSystem::D1900, f64::NAN));
    }

    #[test]
    fn a_date_group_goes_as_far_as_it_says() {
        let v = Value::Number(serial(2026, 3, 15) + 10.5 / 24.0);
        let hit = |g: &[u32]| in_groups(&[vec![1999], g.to_vec()], &v, DateSystem::D1900);
        assert!(hit(&[2026]) && hit(&[2026, 3]) && hit(&[2026, 3, 15]) && hit(&[2026, 3, 15, 10, 30]));
        assert!(!hit(&[2026, 4]) && !hit(&[2026, 3, 15, 11]) && !hit(&[]));
    }
}
