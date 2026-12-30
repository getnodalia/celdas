//! The list of a filter over a column of dates: years, then months, then days, as Excel shows it.

use celdas_engine::cmd::data::FilterDay;
use std::collections::BTreeSet;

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

/// A checkbox over several days: checked when all are, a dash when some are. Days the search hides
/// are left alone.
fn group_box(ui: &mut egui::Ui, days: &mut [FilterDay], needle: &str, label: &str) {
    let listed: Vec<bool> = days.iter().filter(|d| matches(ui, d, needle)).map(|d| d.on).collect();
    let mut all = listed.iter().all(|on| *on);
    let some = !all && listed.iter().any(|on| *on);
    if ui.add(egui::Checkbox::new(&mut all, label).indeterminate(some)).changed() {
        for d in listed_mut(ui, days, needle) {
            d.on = all;
        }
    }
}

/// The triangle that opens and closes a year or a month.
fn triangle(ui: &mut egui::Ui, open: &mut Open, node: (u32, u32), name: &str) -> bool {
    let is_open = open.contains(&node);
    let key = if is_open { "Collapse {name}" } else { "Expand {name}" };
    let label = crate::i18n::current(ui.ctx()).tr_fill(key, &[("name", name)]);
    let button = ui.add(egui::Button::new(if is_open { "⏷" } else { "⏵" }).frame(false).min_size(egui::vec2(16.0, 16.0)));
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label.clone()));
    if button.clicked() {
        if is_open {
            open.remove(&node);
        } else {
            open.insert(node);
        }
    }
    open.contains(&node)
}

/// Draws the tree. `days` is in order; a search opens the whole of what it finds.
pub(crate) fn show(ui: &mut egui::Ui, days: &mut [FilterDay], open: &mut Open, needle: &str) {
    for year in days.chunk_by_mut(|a, b| a.year == b.year) {
        let Some(y) = year.first().map(|d| d.year) else { continue };
        if !year.iter().any(|d| matches(ui, d, needle)) {
            continue;
        }
        let name = y.to_string();
        let year_open = ui.horizontal(|ui| {
            let is_open = triangle(ui, open, (y, 0), &name) || !needle.is_empty();
            group_box(ui, year, needle, &name);
            is_open
        });
        if !year_open.inner {
            continue;
        }
        for month in year.chunk_by_mut(|a, b| a.month == b.month) {
            let Some(m) = month.first().map(|d| d.month) else { continue };
            if !month.iter().any(|d| matches(ui, d, needle)) {
                continue;
            }
            let name = month_name(ui, m);
            let month_open = ui.horizontal(|ui| {
                ui.add_space(18.0);
                let is_open = triangle(ui, open, (y, m), &format!("{name} {y}")) || !needle.is_empty();
                group_box(ui, month, needle, name);
                is_open
            });
            if !month_open.inner {
                continue;
            }
            for day in month.iter_mut() {
                if !matches(ui, day, needle) {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.add_space(58.0);
                    ui.checkbox(&mut day.on, day.day.to_string());
                });
            }
        }
    }
}
