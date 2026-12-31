//! The Nodalia look of the components of Nodui's own core, for the screens that have moved to it.

use egui::Color32;
use nodui_kit_core::field::{FieldColors, TextField};
use nodui_kit_core::geometry::{Point, Rect, Size};
use nodui_kit_core::reactive::{Memo, Signal};
use nodui_kit_core::scene::{Color, Stroke, TextStyle};
use nodui_kit_core::view::{Align, FrameStyle, View, canvas, empty, frame, radio, row_with, sized, styled_text, toggle};

use crate::theme::Tokens;

/// The height of a line of a form: a choice, or a box with its label.
pub(crate) const ROW: f32 = 24.0;

/// The width of a box for a short number.
const NUMBER_WIDTH: f32 = 56.0;

/// The radius of the mark of a choice.
const MARK: f32 = 7.0;

/// The colours and text size of a form, taken from the theme in force.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub tokens: Tokens,
    pub size: f32,
}

fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

impl Look {
    fn style(self) -> TextStyle {
        TextStyle::new(self.size).one_line()
    }

    /// A line of text, level with the choices and boxes beside it.
    pub fn text(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.tokens.text));
        sized(None, Some(ROW), row_with(0.0, Align::Center, [sized(Some(0.0), Some(ROW), empty()), words]))
    }

    /// One of several choices that exclude each other, with its mark and its name.
    pub fn choice(self, label: &str, value: usize, chosen: Signal<usize>) -> View {
        let t = self.tokens;
        radio(label, value, chosen, |state, on| {
            let side = 2.0 * MARK;
            let mark = canvas("", Size::new(side, ROW), move |painter, size| {
                let middle = size.height / 2.0;
                let disc = |painter: &mut nodui_kit_core::scene::Painter, radius: f32, fill: Color32| {
                    let area = Rect::new(MARK - radius, middle - radius, MARK + radius, middle + radius);
                    painter.fill(area, radius, color(fill));
                };
                let ring = if on.get() || state.hovered.get() { t.accent } else { t.input_border };
                disc(painter, MARK, ring);
                disc(painter, MARK - 1.5, if state.pressed.get() { t.pressed } else { t.input_bg });
                if on.get() {
                    disc(painter, MARK - 3.5, t.accent);
                }
            });
            self.marked(mark, label, state.focused.clone())
        })
    }

    /// A line with a mark before its name, and a ring around it while it has the keyboard.
    fn marked(self, mark: View, label: &str, focused: Signal<bool>) -> View {
        let accent = self.tokens.accent;
        let line = row_with(8.0, Align::Start, [mark, self.text(label)]);
        let ring = Memo::new(move || FrameStyle {
            stroke: if focused.get() { Stroke { width: 1.0, color: color(accent) } } else { Stroke::default() },
            radius: 4.0,
            ..FrameStyle::default()
        });
        frame(Point::new(2.0, 0.0), ring, line)
    }

    /// An option that is on or off, with its box and its name.
    pub fn check(self, label: &str, checked: Signal<bool>) -> View {
        let t = self.tokens;
        toggle(label, checked, |state, on| {
            let side = 2.0 * MARK;
            let mark = canvas("", Size::new(side, ROW), move |painter, size| {
                let top = size.height / 2.0 - MARK;
                let area = |inset: f32| Rect::new(inset, top + inset, side - inset, top + side - inset);
                let edge = if on.get() || state.hovered.get() { t.accent } else { t.input_border };
                painter.fill(area(0.0), 4.0, color(edge));
                if on.get() {
                    let tick = [Point::new(3.0, top + 7.5), Point::new(6.0, top + 10.0), Point::new(11.0, top + 4.5)];
                    painter.line(tick.to_vec(), Stroke { width: 2.0, color: color(t.input_bg) });
                } else {
                    painter.fill(area(1.5), 3.0, color(if state.pressed.get() { t.pressed } else { t.input_bg }));
                }
            });
            self.marked(mark, label, state.focused.clone())
        })
    }

    /// A box for a whole number of up to `digits` figures.
    pub fn number(self, label: &str, text: Signal<String>, digits: usize) -> View {
        let t = self.tokens;
        let field = TextField::new(text)
            .label(label)
            .style(self.style())
            .colors(FieldColors { text: color(t.text), hint: color(t.text_dim), selection: color(t.accent_soft), caret: color(t.text) })
            .padding(Point::new(6.0, 3.0))
            .limit(digits)
            .view_with(|state| {
                let style = Memo::new(move || FrameStyle {
                    fill: color(t.input_bg),
                    stroke: Stroke { width: 1.0, color: color(if state.focused.get() { t.accent } else { t.input_border }) },
                    radius: 6.0,
                });
                frame(Point::default(), style, empty())
            });
        sized(Some(NUMBER_WIDTH), Some(ROW), field)
    }
}

/// Whether a view built for this look and language in that pass can be shown again, or the dialog
/// has been closed and opened since.
pub(crate) fn still_shown(ui: &egui::Ui, shown: (egui::ViewportId, u64)) -> bool {
    shown.0 == ui.ctx().viewport_id() && ui.ctx().cumulative_pass_nr().saturating_sub(shown.1) <= 1
}

/// The window and pass in force, to hand to [`still_shown`] later.
pub(crate) fn this_pass(ui: &egui::Ui) -> (egui::ViewportId, u64) {
    (ui.ctx().viewport_id(), ui.ctx().cumulative_pass_nr())
}
