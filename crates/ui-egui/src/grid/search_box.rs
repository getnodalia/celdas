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
    fn new(look: Look, hint: String, wide: f32) -> Self {
        let text = Signal::new(String::new());
        let host = nodui_kit_egui::Host::new(look.search(&hint, text.clone(), Size::new(wide, ROW_BOX)));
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
        .unwrap_or_else(|| Box::new(SearchBox::new(look, hint.to_string(), wide)));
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
