//! The search box of a filter menu, drawn with Nodui's own text field.

use nodui_kit_core::geometry::Size;
use nodui_kit_core::reactive::Signal;

use crate::own::{Look, ROW_BOX, still_shown, this_pass};

/// The box, kept while the menu stays open.
pub(crate) struct SearchBox {
    host: nodui_kit_egui::Host,
    text: Signal<String>,
    hint: String,
    look: Look,
    wide: f32,
    shown: (egui::ViewportId, u64),
}

impl SearchBox {
    fn new(look: Look, hint: String, wide: f32, focused: bool) -> Self {
        let text = Signal::new(String::new());
        let size = Size::new(wide, ROW_BOX);
        let view = if focused { look.search(&hint, text.clone(), size) } else { look.reply(&hint, text.clone(), size) };
        let host = nodui_kit_egui::Host::new(view);
        Self { host, text, hint, look, wide, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Draws the box holding `value`, with the keyboard when the menu has just opened.
pub(crate) fn show(kept: &mut Option<Box<SearchBox>>, ui: &mut egui::Ui, hint: &str, value: &mut String, opened: bool) {
    let look = Look::of(ui);
    let wide = ui.available_width();
    let mut search = kept
        .take()
        .filter(|s| !opened && s.look == look && s.hint == hint && s.wide == wide && still_shown(ui, s.shown))
        .unwrap_or_else(|| Box::new(SearchBox::new(look, hint.to_string(), wide, true)));
    search.shown = this_pass(ui);
    if search.text.get() != *value {
        search.text.set(value.clone());
    }
    let id = ui.scope_id().with("filter_search_box");
    search.host.show_as(ui, id, egui::vec2(wide, ROW_BOX));
    let now = search.text.get();
    if now != *value {
        *value = now;
        ui.ctx().request_repaint();
    }
    *kept = Some(search);
}

/// Draws a reply box holding `value`, which takes the keyboard only when clicked, and says whether
/// Enter was pressed in it. It lets the keyboard go then, as egui's box does.
pub(crate) fn reply(kept: &mut Option<Box<SearchBox>>, ui: &mut egui::Ui, id: egui::Id, hint: &str, value: &mut String) -> bool {
    let look = Look::of(ui);
    let wide = ui.available_width();
    let mut field = kept
        .take()
        .filter(|s| s.look == look && s.hint == hint && s.wide == wide && still_shown(ui, s.shown))
        .unwrap_or_else(|| Box::new(SearchBox::new(look, hint.to_string(), wide, false)));
    field.shown = this_pass(ui);
    if field.text.get() != *value {
        field.text.set(value.clone());
    }
    field.host.show_as(ui, id, egui::vec2(wide, ROW_BOX));
    let now = field.text.get();
    if now != *value {
        *value = now;
        ui.ctx().request_repaint();
    }
    *kept = Some(field);
    let entered = ui.memory(|m| m.had_focus_last_frame(id) || m.has_focus(id)) && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if entered {
        ui.memory_mut(|m| m.surrender_focus(id));
    }
    entered
}
