//! A few buttons one under another, or side by side, drawn with Nodui's own components.

use nodui_kit_core::geometry::Size;
use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, column_with, row_with, sized};

use crate::own::{Look, still_shown, this_pass};

/// The buttons, kept while they stay on screen with the same names.
pub(crate) struct ButtonStrip {
    host: nodui_kit_egui::Host,
    names: Vec<String>,
    pressed: Signal<Option<usize>>,
    look: Look,
    size: egui::Vec2,
    shown: (egui::ViewportId, u64),
}

impl ButtonStrip {
    fn new(ui: &egui::Ui, look: Look, names: Vec<String>, across: bool) -> Self {
        let body = egui::TextStyle::Button.resolve(ui.style());
        let spacing = ui.spacing();
        let (gap, padding) = (spacing.item_spacing, spacing.button_padding);
        let pressed = Signal::new(None);
        let mut size = egui::Vec2::ZERO;
        let mut buttons = Vec::with_capacity(names.len());
        for (place, name) in names.iter().enumerate() {
            let galley = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), body.clone(), egui::Color32::WHITE));
            let one = egui::vec2(galley.size().x + 2.0 * padding.x, (galley.size().y + 2.0 * padding.y).max(spacing.interact_size.y));
            let between = if place == 0 { egui::Vec2::ZERO } else { gap };
            if across {
                size = egui::vec2(size.x + between.x + one.x, size.y.max(one.y));
            } else {
                size = egui::vec2(size.x.max(one.x), size.y + between.y + one.y);
            }
            let pressed = pressed.clone();
            let button = look.button(name, Size::new(one.x, one.y), move || pressed.set(Some(place)));
            buttons.push(sized(Some(one.x), Some(one.y), button));
        }
        let view = if across { row_with(gap.x, Align::Start, buttons) } else { column_with(gap.y, Align::Start, buttons) };
        Self { host: nodui_kit_egui::Host::new(view), names, pressed, look, size, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Draws the buttons named `names` and returns the one that was pressed. `id` takes egui's focus
/// while one of them has the keyboard. `kept` holds them from one pass to the next.
pub(crate) fn show(kept: &mut Option<Box<ButtonStrip>>, ui: &mut egui::Ui, id: egui::Id, names: Vec<String>, across: bool) -> Option<usize> {
    let look = Look::of(ui);
    let mut strip = kept
        .take()
        .filter(|s| s.look == look && s.names == names && still_shown(ui, s.shown))
        .unwrap_or_else(|| Box::new(ButtonStrip::new(ui, look, names, across)));
    strip.shown = this_pass(ui);
    strip.host.show_as(ui, id, strip.size);
    let pressed = strip.pressed.get();
    strip.pressed.set(None);
    if pressed.is_some() {
        ui.ctx().request_repaint();
    }
    *kept = Some(strip);
    pressed
}
