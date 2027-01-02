//! The list of a filter over a column of dates: years, then months, then days, as Excel shows it.

use celdas_engine::cmd::data::FilterDay;
use std::collections::BTreeSet;

use super::filter_list::{self, FilterList, Row};

pub(crate) const MONTH_KEYS: [&str; 12] = [
    "Month|January",
    "Month|February",
    "Month|March",
    "Month|April",
    "Month|May",
    "Month|June",
    "Month|July",
    "Month|August",
    "Month|September",
    "Month|October",
    "Month|November",
    "Month|December",
];

/// The years and months that are open: `(year, 0)` or `(year, month)`.
pub(crate) type Open = BTreeSet<(u32, u32)>;

fn month_name(ui: &egui::Ui, month: u32) -> &'static str {
    let key = usize::try_from(month).ok().and_then(|m| m.checked_sub(1)).and_then(|m| MONTH_KEYS.get(m));
    key.map_or("", |key| crate::i18n::ui_tr(ui, key))
}

/// Whether a search leaves a day listed: by its year, its month's name or the date as written.
pub(crate) fn matches(ui: &egui::Ui, day: &FilterDay, needle: &str) -> bool {
    needle.is_empty()
        || format!("{}-{:02}-{:02}", day.year, day.month, day.day).contains(needle)
        || month_name(ui, day.month).to_lowercase().contains(needle)
}

/// The days of `days` that a search lists, to check or uncheck them.
pub(crate) fn listed_mut<'a>(ui: &egui::Ui, days: &'a mut [FilterDay], needle: &str) -> impl Iterator<Item = &'a mut FilterDay> {
    days.iter_mut().filter(move |d| matches(ui, d, needle))
}

/// What a line of the tree ticks.
enum Target {
    /// The days from the first to the one before the last: a year or a month.
    Group(std::ops::Range<usize>),
    Day(usize),
}

/// How far in a month and a day start.
const MONTH: f32 = 18.0;
const DAY: f32 = 58.0;

/// The line of a year or a month over `days`: ticked when all it lists are, a dash when some are.
/// Days the search hides are left alone.
fn group(ui: &egui::Ui, days: &[FilterDay], needle: &str, label: &str, indent: f32, open: (bool, &str)) -> (Row, bool, bool) {
    let listed: Vec<bool> = days.iter().filter(|d| matches(ui, d, needle)).map(|d| d.on).collect();
    let all = listed.iter().all(|on| *on);
    let some = !all && listed.iter().any(|on| *on);
    let (is_open, name) = open;
    let key = if is_open { "Collapse {name}" } else { "Expand {name}" };
    let button = crate::i18n::current(ui.ctx()).tr_fill(key, &[("name", name)]);
    (Row { label: label.to_owned(), indent, triangle: Some((is_open, button)) }, all, some)
}

/// Draws the tree. `days` is in order; a search opens the whole of what it finds.
pub(crate) fn show(kept: &mut Option<Box<FilterList>>, ui: &mut egui::Ui, days: &mut [FilterDay], open: &mut Open, needle: &str) {
    let mut rows = Vec::new();
    let mut on = Vec::new();
    let mut mixed = Vec::new();
    // What each line ticks, and the year or month its triangle opens.
    let mut targets = Vec::new();
    let mut start = 0;
    for year in days.chunk_by(|a, b| a.year == b.year) {
        let first = start;
        start += year.len();
        let Some(y) = year.first().map(|d| d.year) else { continue };
        if !year.iter().any(|d| matches(ui, d, needle)) {
            continue;
        }
        let name = y.to_string();
        let year_open = open.contains(&(y, 0));
        let (row, all, some) = group(ui, year, needle, &name, 0.0, (year_open, &name));
        rows.push(row);
        on.push(all);
        mixed.push(some);
        targets.push((Target::Group(first..start), Some((y, 0))));
        if !(year_open || !needle.is_empty()) {
            continue;
        }
        let mut at = first;
        for month in year.chunk_by(|a, b| a.month == b.month) {
            let from = at;
            at += month.len();
            let Some(m) = month.first().map(|d| d.month) else { continue };
            if !month.iter().any(|d| matches(ui, d, needle)) {
                continue;
            }
            let name = month_name(ui, m);
            let month_open = open.contains(&(y, m));
            let (row, all, some) = group(ui, month, needle, name, MONTH, (month_open, &format!("{name} {y}")));
            rows.push(row);
            on.push(all);
            mixed.push(some);
            targets.push((Target::Group(from..at), Some((y, m))));
            if !(month_open || !needle.is_empty()) {
                continue;
            }
            for (i, day) in month.iter().enumerate() {
                if matches(ui, day, needle) {
                    rows.push(Row { indent: DAY, ..Row::plain(day.day.to_string()) });
                    on.push(day.on);
                    mixed.push(false);
                    targets.push((Target::Day(from + i), None));
                }
            }
        }
    }
    let before = on.clone();
    let pressed = filter_list::show(kept, ui, rows, &mut on, &mixed);
    if let Some((_, Some(node))) = pressed.and_then(|line| targets.get(line))
        && !open.remove(node)
    {
        open.insert(*node);
    }
    for ((target, _), (now, before)) in targets.iter().zip(on.into_iter().zip(before)) {
        if now == before {
            continue;
        }
        match target {
            Target::Group(range) => {
                if let Some(group) = days.get_mut(range.clone()) {
                    for d in listed_mut(ui, group, needle) {
                        d.on = now;
                    }
                }
            }
            Target::Day(i) => {
                if let Some(d) = days.get_mut(*i) {
                    d.on = now;
                }
            }
        }
    }
}
