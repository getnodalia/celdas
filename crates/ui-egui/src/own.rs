//! The Nodalia look of the components of Nodui's own core, for the screens that have moved to it.

use egui::Color32;
use nodui_kit_core::field::{FieldColors, TextField};
use nodui_kit_core::geometry::{Point, Rect, Size};
use nodui_kit_core::reactive::Signal;
use nodui_kit_core::scene::{Color, Stroke, TextStyle};
use nodui_kit_core::view::{Align, FrameStyle, View, canvas, empty, frame, radio, row_with, sized, styled_text};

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
            let line = row_with(8.0, Align::Start, [mark, self.text(label)]);
            let focused = state.focused.clone();
            let ring = nodui_kit_core::reactive::Memo::new(move || FrameStyle {
                stroke: if focused.get() { Stroke { width: 1.0, color: color(t.accent) } } else { Stroke::default() },
                radius: 4.0,
                ..FrameStyle::default()
            });
            frame(Point::new(2.0, 0.0), ring, line)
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
                let style = nodui_kit_core::reactive::Memo::new(move || FrameStyle {
                    fill: color(t.input_bg),
                    stroke: Stroke { width: 1.0, color: color(if state.focused.get() { t.accent } else { t.input_border }) },
                    radius: 6.0,
                });
                frame(Point::default(), style, empty())
            });
        sized(Some(NUMBER_WIDTH), Some(ROW), field)
    }
}
