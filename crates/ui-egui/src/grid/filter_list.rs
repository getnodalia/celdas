//! The tick boxes of a filter menu, drawn with Nodui's own components: its values, and the tree of
//! years, months and days of a column of dates.

use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, View, button, column_with, empty, row_with, sized};

use crate::own::{Look, still_shown, this_pass};

/// The side of the triangle that opens a year or a month.
const TRIANGLE: f32 = 16.0;

/// A line of the list.
#[derive(Clone, PartialEq)]
pub(crate) struct Row {
    pub label: String,
    /// How far in from the left it starts.
    pub indent: f32,
    /// Whether what it holds is listed below, and the name of the button that changes that.
    pub triangle: Option<(bool, String)>,
}

impl Row {
    pub fn plain(label: impl Into<String>) -> Self {
        Self { label: label.into(), indent: 0.0, triangle: None }
    }
}

/// The list, kept while its menu stays open with the same lines.
pub(crate) struct FilterList {
    host: nodui_kit_egui::Host,
    rows: Vec<Row>,
    ticks: Vec<Signal<bool>>,
    /// Whether some of what a line holds is ticked: a dash. Kept apart from the lines, so ticking
    /// does not build the list again and take the pointer's hover with it.
    dashes: Vec<Signal<bool>>,
    /// The line whose triangle was pressed.
    opened: Signal<Option<usize>>,
    look: Look,
    wide: f32,
    size: egui::Vec2,
    shown: (egui::ViewportId, u64),
}

impl FilterList {
    fn new(ui: &egui::Ui, look: Look, wide: f32, rows: Vec<Row>) -> Self {
        let body = egui::TextStyle::Body.resolve(ui.style());
        let spacing = ui.spacing();
        // egui's tick box is as high as a widget, or as its name where that takes several lines,
        // and as wide as its mark and name.
        let beside = spacing.icon_width + spacing.icon_spacing;
        let gap = spacing.item_spacing;
        let mut size = egui::Vec2::ZERO;
        let opened = Signal::new(None);
        let mut ticks = Vec::with_capacity(rows.len());
        let mut dashes = Vec::with_capacity(rows.len());
        let mut lines = Vec::with_capacity(rows.len());
        for (place, row) in rows.iter().enumerate() {
            let before = row.indent + row.triangle.as_ref().map_or(0.0, |_| TRIANGLE + gap.x);
            let room = (wide - before - beside).max(0.0);
            let galley = ui.fonts_mut(|f| f.layout(row.label.clone(), body.clone(), egui::Color32::WHITE, room));
            let tall = galley.size().y.max(spacing.interact_size.y);
            let across = beside + galley.size().x.ceil().min(room);
            size.x = size.x.max(before + across);
            size.y += tall + if lines.is_empty() { 0.0 } else { gap.y };
            let tick = Signal::new(false);
            let mut parts: Vec<View> = vec![sized(Some(row.indent), Some(tall), empty())];
            if let Some((open, name)) = &row.triangle {
                let (open, opened) = (*open, opened.clone());
                parts.push(button(name.as_str(), move || opened.set(Some(place)), move |state| look.triangle(open, TRIANGLE, tall, state)));
                parts.push(sized(Some(gap.x), Some(tall), empty()));
            }
            let dash = Signal::new(false);
            parts.push(look.entry(&row.label, tick.clone(), dash.clone(), across, tall));
            lines.push(row_with(0.0, Align::Start, parts));
            ticks.push(tick);
            dashes.push(dash);
        }
        let host = nodui_kit_egui::Host::new(column_with(gap.y, Align::Start, lines));
        Self { host, rows, ticks, dashes, opened, look, wide, size, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Draws `rows`, ticked where `on` says, dashed where `mixed` does, and writes back what was clicked. Returns the line whose
/// triangle was pressed. `kept` holds the list from one pass to the next.
pub(crate) fn show(kept: &mut Option<Box<FilterList>>, ui: &mut egui::Ui, rows: Vec<Row>, on: &mut [bool], mixed: &[bool]) -> Option<usize> {
    if rows.is_empty() {
        *kept = None;
        return None;
    }
    let look = Look::of(ui);
    let wide = ui.available_width();
    let mut list = kept
        .take()
        .filter(|l| l.look == look && l.wide == wide && still_shown(ui, l.shown) && l.rows == rows)
        .unwrap_or_else(|| Box::new(FilterList::new(ui, look, wide, rows)));
    list.shown = this_pass(ui);
    for (tick, on) in list.ticks.iter().zip(on.iter()) {
        tick.set(*on);
    }
    for (dash, mixed) in list.dashes.iter().zip(mixed.iter().chain(std::iter::repeat(&false))) {
        dash.set(*mixed);
    }
    list.host.show(ui, list.size);
    let mut changed = false;
    for (tick, on) in list.ticks.iter().zip(on.iter_mut()) {
        changed |= tick.get() != *on;
        *on = tick.get();
    }
    let opened = list.opened.get();
    list.opened.set(None);
    if changed || opened.is_some() {
        ui.ctx().request_repaint();
    }
    *kept = Some(list);
    opened
}

/// Draws a tick box for each of `entries` and writes back the ones that were clicked.
pub(crate) fn values<'a>(kept: &mut Option<Box<FilterList>>, ui: &mut egui::Ui, entries: impl Iterator<Item = &'a mut (String, bool)>) {
    let entries: Vec<&mut (String, bool)> = entries.collect();
    let rows = entries.iter().map(|(value, _)| Row::plain(value.as_str())).collect();
    let mut on: Vec<bool> = entries.iter().map(|(_, on)| *on).collect();
    show(kept, ui, rows, &mut on, &[]);
    for ((_, held), now) in entries.into_iter().zip(on) {
        *held = now;
    }
}
