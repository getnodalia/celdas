//! A few buttons one under another, or side by side, drawn with Nodui's own components.

use nodui_kit_core::geometry::Size;
use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, View, column_with, empty, row_with, sized};

use crate::own::{Look, still_shown, this_pass};

/// How the buttons lie and are drawn.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Shape {
    /// Filled, one under another.
    Stacked,
    /// Filled, side by side.
    Across,
    /// Bare, each as wide as its name: one that opens a list.
    Opener,
    /// Bare, each as wide as the menu: the lines of a list.
    Lines,
    /// Filled, side by side and as low as their names, on as many lines as they take.
    Small,
    /// Links side by side.
    Link,
}

/// The buttons, kept while they stay on screen with the same names.
pub(crate) struct ButtonStrip {
    host: nodui_kit_egui::Host,
    /// Each name, and whether it is the chosen one.
    names: Vec<(String, bool)>,
    pressed: Signal<Option<usize>>,
    look: Look,
    wide: f32,
    size: egui::Vec2,
    shown: (egui::ViewportId, u64),
}

impl ButtonStrip {
    fn new(ui: &egui::Ui, look: Look, names: Vec<(String, bool)>, shape: Shape, wide: f32) -> Self {
        let body = egui::TextStyle::Button.resolve(ui.style());
        let spacing = ui.spacing();
        let (gap, padding) = (spacing.item_spacing, spacing.button_padding);
        let pressed = Signal::new(None);
        let mut size = egui::Vec2::ZERO;
        // The lines of buttons, and how wide the last one is.
        let mut lines: Vec<Vec<View>> = vec![Vec::with_capacity(names.len())];
        let mut across_so_far = 0.0;
        let flat = matches!(shape, Shape::Opener | Shape::Lines).then_some(padding.x);
        let line = ui.visuals().hyperlink_color;
        for (place, (name, on)) in names.iter().enumerate() {
            let galley = ui.fonts_mut(|f| f.layout_no_wrap(name.clone(), body.clone(), egui::Color32::WHITE));
            let across = match shape {
                Shape::Lines => wide,
                Shape::Link => galley.size().x,
                _ => galley.size().x + 2.0 * padding.x,
            };
            let tall = match shape {
                Shape::Small => galley.size().y,
                _ => (galley.size().y + 2.0 * padding.y).max(spacing.interact_size.y),
            };
            let one = egui::vec2(across, tall);
            let between = if place == 0 { egui::Vec2::ZERO } else { gap };
            match shape {
                Shape::Small if place > 0 && across_so_far + gap.x + one.x > wide => {
                    lines.push(Vec::new());
                    size.y += gap.y + spacing.interact_size.y;
                    across_so_far = one.x;
                }
                Shape::Across | Shape::Small | Shape::Link => {
                    across_so_far += between.x + one.x;
                    // egui centres its small buttons in a line as high as a widget.
                    let line = if shape == Shape::Small { one.y.max(size.y).max(spacing.interact_size.y) } else { size.y.max(one.y) };
                    size.y = if lines.len() > 1 { size.y } else { line };
                }
                _ => {
                    across_so_far = f32::max(across_so_far, one.x);
                    size.y += between.y + one.y;
                }
            }
            size.x = size.x.max(across_so_far);
            let pressed = pressed.clone();
            let press = move || pressed.set(Some(place));
            let extent = Size::new(one.x, one.y);
            let button =
                if shape == Shape::Link { look.link(name, extent, line, press) } else { look.button(name, extent, flat, Signal::new(*on), press) };
            if let Some(last) = lines.last_mut() {
                let button = sized(Some(one.x), Some(one.y), button);
                last.push(if shape == Shape::Small {
                    let tall = spacing.interact_size.y.max(one.y);
                    let middle = row_with(0.0, Align::Center, [sized(Some(0.0), Some(tall), empty()), button]);
                    sized(Some(one.x), Some(tall), middle)
                } else {
                    button
                });
            }
        }
        let view = match shape {
            Shape::Across | Shape::Small | Shape::Link => {
                column_with(gap.y, Align::Start, lines.into_iter().map(|line| row_with(gap.x, Align::Start, line)))
            }
            _ => column_with(gap.y, Align::Start, lines.into_iter().flatten()),
        };
        Self { host: nodui_kit_egui::Host::new(view), names, pressed, look, wide, size, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Draws the buttons named `names` and returns the one that was pressed. `id` takes egui's focus
/// while one of them has the keyboard. `kept` holds them from one pass to the next.
pub(crate) fn show(kept: &mut Option<Box<ButtonStrip>>, ui: &mut egui::Ui, id: egui::Id, names: Vec<(String, bool)>, shape: Shape) -> Option<usize> {
    let look = Look::of(ui);
    let wide = ui.available_width();
    let mut strip = kept
        .take()
        .filter(|s| {
            s.look == look && s.names == names && (!matches!(shape, Shape::Lines | Shape::Small) || s.wide == wide) && still_shown(ui, s.shown)
        })
        .unwrap_or_else(|| Box::new(ButtonStrip::new(ui, look, names, shape, wide)));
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
