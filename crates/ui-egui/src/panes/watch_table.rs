//! The table of the Watch Window, drawn with Nodui's own components: each watched cell with its
//! value and formula, and the button that forgets it.

use egui::Color32;
use nodui_kit_core::reactive::Signal;
use nodui_kit_core::scene::TextStyle;
use nodui_kit_core::view::{Align, View, column_with, empty, row_with, sized, styled_text};

use crate::icons::{self, Icon};
use crate::own::{still_shown, this_pass};
use crate::theme::Tokens;

/// The narrowest a column is, as in egui's grid.
const COLUMN: f32 = 40.0;
/// The side of the button, and of its icon.
const BUTTON: f32 = 18.0;
const ICON: f32 = 16.0;
const TIP: &str = "Delete";

/// What the table is drawn from; a change in any of it builds it again.
#[derive(Clone, PartialEq)]
struct Drawn {
    headings: [String; 3],
    rows: Vec<[String; 3]>,
    size: f32,
    ink: Color32,
    strong: Color32,
    fills: (Color32, Color32),
    gap: egui::Vec2,
}

/// The table, kept while it stays on screen and says the same.
pub(crate) struct WatchTable {
    host: nodui_kit_egui::Host,
    drawn: Drawn,
    asked: Signal<Option<usize>>,
    /// Where each row's button is, from the table's corner.
    buttons: Vec<egui::Rect>,
    /// The height of a line, the headings' included.
    line: f32,
    size: egui::Vec2,
    shown: (egui::ViewportId, u64),
}

impl WatchTable {
    fn new(ui: &egui::Ui, drawn: Drawn) -> Self {
        let body = egui::TextStyle::Body.resolve(ui.style());
        let gap = drawn.gap;
        let line = ui.spacing().interact_size.y;
        let mut wide = [COLUMN; 3];
        for texts in std::iter::once(&drawn.headings).chain(&drawn.rows) {
            for (column, text) in wide.iter_mut().zip(texts) {
                let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), body.clone(), Color32::WHITE));
                *column = column.max(galley.size().x);
            }
        }
        let style = TextStyle::new(drawn.size).one_line();
        let words = |text: &str, width: f32, ink: Color32| -> View {
            let text = styled_text(text, style, crate::ink::color(ink));
            sized(Some(width), Some(line), row_with(0.0, Align::Center, [sized(Some(0.0), Some(line), empty()), text]))
        };
        let cells = |texts: &[String; 3], ink: Color32| -> Vec<View> { texts.iter().zip(wide).map(|(t, w)| words(t, w, ink)).collect() };

        let asked = Signal::new(None);
        let name = crate::widgets::tip_text(ui, TIP);
        let before: f32 = wide.iter().map(|w| w + gap.x).sum();
        let mut lines = vec![row_with(gap.x, Align::Start, cells(&drawn.headings, drawn.strong))];
        let mut buttons = Vec::with_capacity(drawn.rows.len());
        for (place, row) in drawn.rows.iter().enumerate() {
            let press = asked.clone();
            let button = super::object_list::bare(&name, drawn.fills, move || press.set(Some(place)));
            let mut line_cells = cells(row, drawn.ink);
            line_cells.push(sized(Some(COLUMN), Some(line), row_with(0.0, Align::Center, [sized(Some(0.0), Some(line), empty()), button])));
            lines.push(row_with(gap.x, Align::Start, line_cells));
            let top = (place + 1) as f32 * (line + gap.y);
            buttons.push(egui::Rect::from_min_size(egui::pos2(before, top + (line - BUTTON) / 2.0), egui::Vec2::splat(BUTTON)));
        }
        let size = egui::vec2(before + COLUMN, (drawn.rows.len() + 1) as f32 * (line + gap.y) - gap.y);
        let host = nodui_kit_egui::Host::new(column_with(gap.y, Align::Start, lines));
        Self { host, drawn, asked, buttons, line, size, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Draws the table and returns the row whose button was pressed. `kept` holds it from one pass to
/// the next.
pub(crate) fn show(kept: &mut Option<Box<WatchTable>>, ui: &mut egui::Ui, headings: &[String; 3], rows: &[[String; 3]]) -> Option<usize> {
    let t = Tokens::get(ui.ctx());
    let drawn = Drawn {
        headings: headings.clone(),
        rows: rows.to_vec(),
        size: egui::TextStyle::Body.resolve(ui.style()).size,
        ink: ui.visuals().text_color(),
        strong: ui.visuals().strong_text_color(),
        fills: (t.hover, t.pressed),
        gap: ui.spacing().item_spacing,
    };
    let id = ui.scope_id().with("watch_table");
    let mut table =
        kept.take().filter(|table| table.drawn == drawn && still_shown(ui, table.shown)).unwrap_or_else(|| Box::new(WatchTable::new(ui, drawn)));
    table.shown = this_pass(ui);
    // Every other line is shaded, as egui's grid shades them, under what the line says. egui's
    // painter draws it: the shade adds light to what is under it, which Nodui's colours cannot.
    let (gap, origin) = (table.drawn.gap, ui.next_widget_position());
    let stripe = ui.visuals().faint_bg_color;
    for place in (1..=table.drawn.rows.len()).step_by(2) {
        let top = origin.y + place as f32 * (table.line + gap.y);
        let line = egui::Rect::from_min_size(egui::pos2(origin.x, top), egui::vec2(table.size.x, table.line));
        ui.painter().rect_filled(line.expand2(egui::vec2(2.0, gap.y / 2.0)), 2.0, stripe);
    }
    let corner = table.host.show_as(ui, id, table.size).rect.min;
    let tip = crate::widgets::tip_text(ui, TIP);
    for (row, rect) in table.buttons.iter().enumerate() {
        let rect = rect.translate(corner.to_vec2());
        icons::paint(ui.painter(), egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(ICON)), Icon::Close, t.text_dim);
        ui.interact(rect, id.with(row), egui::Sense::hover()).on_hover_text(&tip);
    }
    let asked = table.asked.get();
    table.asked.set(None);
    if asked.is_some() {
        ui.ctx().request_repaint();
    }
    *kept = Some(table);
    asked
}
