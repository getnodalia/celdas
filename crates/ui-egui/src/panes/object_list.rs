//! The rows of the Selection Pane, drawn with Nodui's own components: a name that selects its
//! object, then the buttons that reorder and delete it.

use nodui_kit_core::geometry::Size;
use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, View, button, canvas, column_with, row_with, sized};

use crate::icons::{self, Icon};
use crate::own::{Look, still_shown, this_pass};
use crate::theme::Tokens;

/// The side of an icon button, and of the icon in it.
const BUTTON: f32 = 18.0;
const ICON: f32 = 16.0;

/// The buttons of a row, from the left.
const BUTTONS: [(Icon, &str, Ask); 3] =
    [(Icon::ChevronUp, "Bring Forward", Ask::Forward), (Icon::Chevron, "Send Backward", Ask::Backward), (Icon::Close, "Delete", Ask::Delete)];

/// An object of the sheet, as its row shows it.
#[derive(PartialEq)]
pub(crate) struct Object {
    pub kind: String,
    pub id: u32,
    pub name: String,
    pub chosen: bool,
}

/// What a row was asked for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Ask {
    Select,
    Forward,
    Backward,
    Delete,
}

/// The rows, kept while they stay on screen with the same names.
pub(crate) struct ObjectList {
    host: nodui_kit_egui::Host,
    names: Vec<String>,
    /// Which rows show as the chosen one.
    chosen: Vec<Signal<bool>>,
    asked: Signal<Option<(usize, Ask)>>,
    look: Look,
    fills: (egui::Color32, egui::Color32),
    /// Where each row's buttons are, from the list's corner.
    buttons: Vec<[egui::Rect; 3]>,
    size: egui::Vec2,
    shown: (egui::ViewportId, u64),
}

impl ObjectList {
    fn new(ui: &egui::Ui, look: Look, fills: (egui::Color32, egui::Color32), objects: &[Object]) -> Self {
        let body = egui::TextStyle::Button.resolve(ui.style());
        let spacing = ui.spacing();
        let (gap, padding) = (spacing.item_spacing, spacing.button_padding);
        let asked = Signal::new(None);
        let mut size = egui::Vec2::ZERO;
        let (mut rows, mut chosen, mut places) = (Vec::new(), Vec::new(), Vec::new());
        for (place, object) in objects.iter().enumerate() {
            let galley = ui.fonts_mut(|f| f.layout_no_wrap(object.name.clone(), body.clone(), egui::Color32::WHITE));
            let name = egui::vec2(galley.size().x + 2.0 * padding.x, (galley.size().y + 2.0 * padding.y).max(spacing.interact_size.y));
            let top = if place == 0 { 0.0 } else { size.y + gap.y };
            let on = Signal::new(object.chosen);
            chosen.push(on.clone());
            let press = asked.clone();
            let button = look.button(&object.name, Size::new(name.x, name.y), Some(padding.x), on, move || press.set(Some((place, Ask::Select))));
            let mut cells = vec![sized(Some(name.x), Some(name.y), button)];
            let mut at = [egui::Rect::NOTHING; 3];
            for (column, ((_, tip, ask), rect)) in BUTTONS.iter().zip(&mut at).enumerate() {
                let left = name.x + gap.x + column as f32 * (BUTTON + gap.x);
                *rect = egui::Rect::from_min_size(egui::pos2(left, top + (name.y - BUTTON) / 2.0), egui::Vec2::splat(BUTTON));
                let press = asked.clone();
                let ask = *ask;
                cells.push(bare(&crate::widgets::tip_text(ui, tip), fills, move || press.set(Some((place, ask)))));
            }
            rows.push(row_with(gap.x, Align::Center, cells));
            places.push(at);
            size = egui::vec2(size.x.max(name.x + 3.0 * (BUTTON + gap.x)), top + name.y);
        }
        Self {
            host: nodui_kit_egui::Host::new(column_with(gap.y, Align::Start, rows)),
            names: objects.iter().map(|o| o.name.clone()).collect(),
            chosen,
            asked,
            look,
            fills,
            buttons: places,
            size,
            shown: (egui::ViewportId::ROOT, 0),
        }
    }
}

/// A button that is bare until the pointer or the keyboard is on it; its icon goes over it.
pub(super) fn bare(name: &str, (hover, pressed): (egui::Color32, egui::Color32), on_press: impl Fn() + 'static) -> View {
    let size = Size::new(BUTTON, BUTTON);
    let view = button(name, on_press, move |state| {
        canvas("", size, move |painter, size| {
            let fill = if state.pressed.get() { Some(pressed) } else { (state.hovered.get() || state.focused.get()).then_some(hover) };
            if let Some(fill) = fill {
                let all = nodui_kit_core::geometry::Rect::new(0.0, 0.0, size.width, size.height);
                painter.fill(all, 4.0, crate::ink::color(fill));
            }
        })
    });
    sized(Some(BUTTON), Some(BUTTON), view)
}

/// Draws the rows of `objects` and returns what one was asked for. `kept` holds them from one pass
/// to the next.
pub(crate) fn show(kept: &mut Option<Box<ObjectList>>, ui: &mut egui::Ui, objects: &[Object]) -> Option<(usize, Ask)> {
    if objects.is_empty() {
        *kept = None;
        return None;
    }
    let look = Look::of(ui);
    let t = Tokens::get(ui.ctx());
    let fills = (t.hover, t.pressed);
    let id = ui.scope_id().with("selection_pane");
    let mut list = kept
        .take()
        .filter(|l| l.look == look && l.fills == fills && still_shown(ui, l.shown) && l.names.iter().eq(objects.iter().map(|o| &o.name)))
        .unwrap_or_else(|| Box::new(ObjectList::new(ui, look, fills, objects)));
    list.shown = this_pass(ui);
    for (on, object) in list.chosen.iter().zip(objects) {
        if on.get() != object.chosen {
            on.set(object.chosen);
        }
    }
    let origin = list.host.show_as(ui, id, list.size).rect.min;
    for (row, rects) in list.buttons.iter().enumerate() {
        for (column, ((icon, tip, _), rect)) in BUTTONS.iter().zip(rects).enumerate() {
            let rect = rect.translate(origin.to_vec2());
            icons::paint(ui.painter(), egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(ICON)), *icon, t.text_dim);
            let tip = crate::widgets::tip_text(ui, tip);
            ui.interact(rect, id.with((row, column)), egui::Sense::hover()).on_hover_text(tip);
        }
    }
    let asked = list.asked.get();
    list.asked.set(None);
    if asked.is_some() {
        ui.ctx().request_repaint();
    }
    *kept = Some(list);
    asked
}
