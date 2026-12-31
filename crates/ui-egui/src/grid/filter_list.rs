//! The values of a filter menu as tick boxes of Nodui's own.

use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, column_with};

use crate::own::{Look, still_shown, this_pass};

/// The list, kept while its menu stays open with the same values.
pub(crate) struct FilterList {
    host: nodui_kit_egui::Host,
    values: Vec<String>,
    ticks: Vec<Signal<bool>>,
    look: Look,
    wide: f32,
    height: f32,
    shown: (egui::ViewportId, u64),
}

impl FilterList {
    fn new(ui: &egui::Ui, look: Look, wide: f32, values: Vec<String>) -> Self {
        let body = egui::TextStyle::Body.resolve(ui.style());
        let spacing = ui.spacing();
        // egui's tick box is as high as a widget, or as its name where that takes several lines.
        let beside = spacing.icon_width + spacing.icon_spacing;
        let room = (wide - beside).max(0.0);
        let gap = spacing.item_spacing.y;
        let mut height = 0.0;
        let mut ticks = Vec::with_capacity(values.len());
        let mut rows = Vec::with_capacity(values.len());
        for value in &values {
            let galley = ui.fonts_mut(|f| f.layout(value.clone(), body.clone(), egui::Color32::WHITE, room));
            let tall = galley.size().y.max(spacing.interact_size.y);
            height += tall + if rows.is_empty() { 0.0 } else { gap };
            let tick = Signal::new(false);
            rows.push(look.entry(value, tick.clone(), wide, tall));
            ticks.push(tick);
        }
        let host = nodui_kit_egui::Host::new(column_with(gap, Align::Start, rows));
        Self { host, values, ticks, look, wide, height, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Draws a tick box for each of `entries` and writes back the ones that were clicked. `kept` holds
/// the list from one pass to the next.
pub(crate) fn show<'a>(kept: &mut Option<Box<FilterList>>, ui: &mut egui::Ui, entries: impl Iterator<Item = &'a mut (String, bool)>) {
    let entries: Vec<&mut (String, bool)> = entries.collect();
    let look = Look::of(ui);
    let wide = ui.available_width();
    let same =
        |l: &FilterList| l.look == look && l.wide == wide && still_shown(ui, l.shown) && l.values.iter().eq(entries.iter().map(|(value, _)| value));
    let mut list = kept
        .take()
        .filter(|l| same(l))
        .unwrap_or_else(|| Box::new(FilterList::new(ui, look, wide, entries.iter().map(|(value, _)| value.clone()).collect())));
    list.shown = this_pass(ui);
    for (tick, (_, on)) in list.ticks.iter().zip(&entries) {
        tick.set(*on);
    }
    list.host.show(ui, egui::vec2(wide, list.height));
    let mut changed = false;
    for (tick, (_, on)) in list.ticks.iter().zip(entries) {
        changed |= tick.get() != *on;
        *on = tick.get();
    }
    if changed {
        ui.ctx().request_repaint();
    }
    *kept = Some(list);
}
