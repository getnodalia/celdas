//! Single controls of a pane, drawn with Nodui's own components where egui's layout puts them.

use std::collections::HashMap;

use nodui_kit_core::geometry::Size;
use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{View, enabled, sized};

use crate::own::{Look, still_shown, this_pass};

/// The controls kept from one pass to the next, by the id each is drawn with.
pub(crate) type Controls = HashMap<egui::Id, Box<Control>>;

/// What a control was built from: a change of any of it builds it again.
#[derive(PartialEq)]
struct Shape {
    name: String,
    look: Look,
    size: egui::Vec2,
    enabled: bool,
}

/// One control and what it says.
pub(crate) struct Control {
    host: nodui_kit_egui::Host,
    shape: Shape,
    on: Signal<bool>,
    pressed: Signal<bool>,
    text: Signal<String>,
    /// 1 while the choice it draws is the chosen one.
    which: Signal<usize>,
    shown: (egui::ViewportId, u64),
}

/// Shows the control kept under `id`, building it with `view` when there is none or it changed.
fn keep<'a>(
    kept: &'a mut Controls,
    ui: &egui::Ui,
    id: egui::Id,
    shape: Shape,
    view: impl FnOnce(&Signal<bool>, &Signal<bool>, &Signal<String>, &Signal<usize>) -> View,
) -> &'a mut Control {
    let fits = kept.get(&id).is_some_and(|c| c.shape == shape && still_shown(ui, c.shown));
    let control = match kept.entry(id) {
        std::collections::hash_map::Entry::Occupied(entry) if fits => entry.into_mut(),
        entry => {
            let (on, pressed, text) = (Signal::new(false), Signal::new(false), Signal::new(String::new()));
            let which = Signal::new(0);
            let view = view(&on, &pressed, &text, &which);
            let view = if shape.enabled { view } else { enabled(false, view) };
            let control =
                Box::new(Control { host: nodui_kit_egui::Host::new(view), shape, on, pressed, text, which, shown: (egui::ViewportId::ROOT, 0) });
            match entry {
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    entry.insert(control);
                    entry.into_mut()
                }
                std::collections::hash_map::Entry::Vacant(entry) => entry.insert(control),
            }
        }
    };
    control.shown = this_pass(ui);
    control
}

fn galley_size(ui: &egui::Ui, text: &str) -> egui::Vec2 {
    let size = egui::TextStyle::Button.resolve(ui.style()).size;
    galley(ui, text, size)
}

fn galley(ui: &egui::Ui, text: &str, size: f32) -> egui::Vec2 {
    let font = egui::FontId::proportional(size);
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font, egui::Color32::WHITE)).size()
}

impl Control {
    /// Draws it and says whether it was pressed.
    fn pressed(&mut self, ui: &mut egui::Ui, id: egui::Id) -> bool {
        self.host.show_as(ui, id, self.shape.size);
        self.take_press(ui)
    }

    /// Whether it was pressed since the last time this was asked.
    fn take_press(&mut self, ui: &egui::Ui) -> bool {
        let pressed = self.pressed.get();
        if pressed {
            self.pressed.set(false);
            ui.ctx().request_repaint();
        }
        pressed
    }
}

/// One of a row of choices, lit while it is the current one. Says whether it was chosen.
pub(crate) fn choice(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, on: bool) -> bool {
    let padding = ui.spacing().button_padding;
    let words = galley_size(ui, name);
    let size = egui::vec2(words.x + 2.0 * padding.x, (words.y + 2.0 * padding.y).max(ui.spacing().interact_size.y));
    let look = Look::of(ui);
    let shape = Shape { name: name.to_string(), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |is_on, pressed, _, _| {
        let pressed = pressed.clone();
        look.choice_of(name, Size::new(size.x, size.y), padding.x, is_on.clone(), move || pressed.set(true))
    });
    control.on.set(on);
    control.pressed(ui, id)
}

/// [`button`] that is faded and deaf while not `usable`, as egui's own are.
pub(crate) fn gated(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, usable: bool) -> bool {
    ui.add_enabled_ui(usable, |ui| button(kept, ui, id, name)).inner
}

/// A button as egui sizes one. Says whether it was pressed.
pub(crate) fn button(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str) -> bool {
    let tall = ui.spacing().interact_size.y;
    filled(kept, ui, id, name, tall)
}

/// A button as low as its name. Says whether it was pressed.
pub(crate) fn small(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str) -> bool {
    filled(kept, ui, id, name, 0.0)
}

fn filled(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, at_least: f32) -> bool {
    let padding = ui.spacing().button_padding;
    let words = galley_size(ui, name);
    let around = if at_least > 0.0 { 2.0 * padding.y } else { 0.0 };
    let size = egui::vec2(words.x + 2.0 * padding.x, (words.y + around).max(at_least));
    let look = Look::of(ui);
    let shape = Shape { name: name.to_string(), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |_, pressed, _, _| {
        let pressed = pressed.clone();
        look.button(name, Size::new(size.x, size.y), None, Signal::new(false), move || pressed.set(true))
    });
    control.pressed(ui, id)
}

/// A button over `fill` as wide as `width`, its name at the left, that opens a list: egui's popup
/// hangs from the response, and `true` says to open or shut it.
pub(crate) fn opener(
    kept: &mut Controls,
    ui: &mut egui::Ui,
    id: egui::Id,
    name: &str,
    text: f32,
    fill: egui::Color32,
    width: f32,
) -> (bool, egui::Response) {
    let padding = ui.spacing().button_padding;
    let words = galley(ui, name, text);
    let tall = (words.y + 2.0 * padding.y).max(ui.spacing().interact_size.y);
    let size = egui::vec2(width.max(words.x + 2.0 * padding.x), tall);
    let mut look = Look::of(ui);
    look.size = text;
    let shape = Shape { name: format!("{name}\u{0}{fill:?}"), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |_, pressed, _, _| {
        let pressed = pressed.clone();
        look.opener(name, Size::new(size.x, size.y), padding.x, fill, move || pressed.set(true))
    });
    let response = control.host.show_as(ui, id, size);
    (control.take_press(ui), response)
}

/// The button a dialog is for, filled with the accent. Says whether it was pressed.
pub(crate) fn accented(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, at_least_wide: f32) -> bool {
    let padding = ui.spacing().button_padding;
    let words = galley_size(ui, name);
    let size = egui::vec2((words.x + 2.0 * padding.x).max(at_least_wide), (words.y + 2.0 * padding.y).max(ui.spacing().interact_size.y));
    let look = Look::of(ui);
    let tokens = crate::theme::Tokens::get(ui.ctx());
    let shape = Shape { name: name.to_string(), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |_, pressed, _, _| {
        let pressed = pressed.clone();
        look.accented(name, Size::new(size.x, size.y), tokens.accent, tokens.on_accent, move || pressed.set(true))
    });
    control.pressed(ui, id)
}

/// One of several choices that exclude each other, `on` while it is the chosen one. Says whether
/// it was chosen.
pub(crate) fn radio(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, on: bool) -> bool {
    let spacing = ui.spacing();
    let (mark, gap, tall) = (spacing.icon_width, spacing.icon_spacing, spacing.interact_size.y);
    let text = egui::TextStyle::Body.resolve(ui.style()).size;
    let words = galley(ui, name, text);
    let size = egui::vec2(mark + gap + words.x, tall.max(words.y));
    let mut look = Look::of(ui);
    look.size = text;
    let shape = Shape { name: name.to_string(), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |_, _, _, which| look.option(name, which.clone(), size.x, size.y));
    control.which.set(usize::from(on));
    control.host.show_as(ui, id, size);
    let chosen = !on && control.which.get() == 1;
    if chosen {
        ui.ctx().request_repaint();
    }
    chosen
}

/// A tick box with its name. Says whether it was switched, leaving the new state in `value`.
pub(crate) fn tick(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, value: &mut bool, usable: bool) -> bool {
    let text = egui::TextStyle::Body.resolve(ui.style()).size;
    ticked(kept, ui, id, name, value, usable, text).0
}

/// [`tick`] with its name `text` points high, handing back where it was drawn.
pub(crate) fn ticked(
    kept: &mut Controls,
    ui: &mut egui::Ui,
    id: egui::Id,
    name: &str,
    value: &mut bool,
    usable: bool,
    text: f32,
) -> (bool, egui::Response) {
    let spacing = ui.spacing();
    let (mark, gap, tall) = (spacing.icon_width, spacing.icon_spacing, spacing.interact_size.y);
    let words = galley(ui, name, text);
    let size = egui::vec2(mark + gap + words.x, tall.max(words.y));
    let mut look = Look::of(ui);
    look.size = text;
    let shape = Shape { name: name.to_string(), look, size, enabled: usable };
    let control = keep(kept, ui, id, shape, |on, _, _, _| look.entry(name, on.clone(), Signal::new(false), size.x, size.y));
    control.on.set(*value);
    let response = control.host.show_as(ui, id, size);
    let now = control.on.get();
    let switched = now != *value;
    if switched {
        *value = now;
        ui.ctx().request_repaint();
    }
    (switched, response)
}

/// How high egui draws a box of one line.
fn field_height(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    (ui.fonts_mut(|f| f.row_height(&font)) + 4.0).max(ui.spacing().interact_size.y)
}

/// A box holding `current` that says what was written when the writing ends: on Enter or when the
/// keyboard goes elsewhere, not on Escape. `name` is what it is for.
pub(crate) fn committed(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, current: &str, width: Option<f32>, name: &str) -> Option<String> {
    let width = width.unwrap_or(ui.spacing().text_edit_width);
    let tall = field_height(ui);
    let size = egui::vec2(width.min(ui.available_width()), tall);
    let look = Look::of(ui);
    let shape = Shape { name: name.to_string(), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |_, _, text, _| sized(Some(size.x), Some(size.y), look.pane_box(name, text.clone(), size.x)));
    // Read on both sides of drawing it: egui takes the keyboard away on a click elsewhere while
    // the box is being drawn.
    let focused = ui.memory(|m| m.has_focus(id));
    let had = focused || ui.memory(|m| m.had_focus_last_frame(id));
    if !had && control.text.get() != current {
        control.text.set(current.to_string());
    }
    control.host.show_as(ui, id, size);
    if focused && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        ui.memory_mut(|m| m.surrender_focus(id));
        return Some(control.text.get());
    }
    let lost = had && !ui.memory(|m| m.has_focus(id));
    (lost && !ui.input(|i| i.key_pressed(egui::Key::Escape))).then(|| control.text.get())
}

/// A box on `value`, changed as it is typed in. One that is `first` has the keyboard when it appears.
pub(crate) fn field(kept: &mut Controls, ui: &mut egui::Ui, id: egui::Id, name: &str, value: &mut String, width: f32, first: bool) {
    let tall = field_height(ui);
    let size = egui::vec2(width.min(ui.available_width()), tall);
    let look = Look::of(ui);
    let shape = Shape { name: name.to_string(), look, size, enabled: true };
    let control = keep(kept, ui, id, shape, |_, _, text, _| {
        // Filled before the field exists, so that all of it starts chosen.
        text.set(value.clone());
        look.dialog_box(name, text.clone(), size.x, first)
    });
    if control.text.get() != *value {
        control.text.set(value.clone());
    }
    control.host.show_as(ui, id, size);
    *value = control.text.get();
}
