//! The Nodalia look of the components of Nodui's own core, for the screens that have moved to it.

use egui::Color32;
use egui::style::WidgetVisuals;
use nodui_kit_core::field::{FieldColors, TextField};
use nodui_kit_core::geometry::{Point, Rect, Size};
use nodui_kit_core::reactive::{Memo, Signal};
use nodui_kit_core::scene::{Color, Painter, Stroke, TextStyle};
use nodui_kit_core::view::{Align, FrameStyle, View, canvas, empty, frame, radio, row_with, sized, styled_text, toggle};

use crate::theme::Tokens;

/// The height of a line of a form: a choice, or a box with its label.
pub(crate) const ROW: f32 = 24.0;

/// The width of a box for a short number.
const NUMBER_WIDTH: f32 = 56.0;

/// The height of the name of a group of choices.
pub(crate) const HEADING: f32 = 21.0;

/// The height of a box of text.
pub(crate) const BOX: f32 = 21.0;

/// The radius of the mark of a choice.
const MARK: f32 = 7.0;

/// The radius of the dot in the chosen one.
const DOT: f32 = 2.7;

/// The colours and text size of a form, taken from the theme in force.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub tokens: Tokens,
    pub size: f32,
    /// The colour of the name of a group.
    strong: Color32,
    /// The marks at rest, under the pointer and held down: the same as the theme's, so that a form
    /// looks as it did before it moved.
    marks: [WidgetVisuals; 3],
    /// The ground and the corners of a box of text.
    field: Color32,
    corner: f32,
    /// What chosen text is written in.
    chosen: Color32,
}

fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

impl Look {
    /// The look in force where `ui` draws.
    pub fn of(ui: &egui::Ui) -> Self {
        let visuals = ui.visuals();
        let w = &visuals.widgets;
        Self {
            tokens: Tokens::get(ui.ctx()),
            size: egui::TextStyle::Body.resolve(ui.style()).size,
            strong: visuals.strong_text_color(),
            marks: [w.inactive, w.hovered, w.active],
            field: visuals.text_edit_bg_color(),
            corner: f32::from(w.inactive.corner_radius.nw),
            chosen: visuals.selection.stroke.color,
        }
    }

    fn style(self) -> TextStyle {
        TextStyle::new(self.size).one_line()
    }

    /// A line of text, level with the choices and boxes beside it.
    pub fn text(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.tokens.text));
        sized(None, Some(ROW), row_with(0.0, Align::Center, [sized(Some(0.0), Some(ROW), empty()), words]))
    }

    /// The bold name of a group of choices.
    pub fn heading(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.strong));
        sized(None, Some(HEADING), row_with(0.0, Align::Center, [sized(Some(0.0), Some(HEADING), empty()), words]))
    }

    /// The look of a mark for how the pointer is on it.
    fn mark(self, hovered: bool, pressed: bool) -> WidgetVisuals {
        let [rest, hover, active] = self.marks;
        if pressed {
            active
        } else if hovered {
            hover
        } else {
            rest
        }
    }

    /// One of several choices that exclude each other, with its mark and its name.
    pub fn choice(self, label: &str, value: usize, chosen: Signal<usize>) -> View {
        radio(label, value, chosen, |state, on| {
            let mark = canvas("", Size::new(2.0 * MARK, ROW), move |painter, size| {
                let middle = size.height / 2.0;
                let visuals = self.mark(state.hovered.get(), state.pressed.get());
                let disc = |painter: &mut Painter, radius: f32, fill: Color32| {
                    let area = Rect::new(MARK - radius, middle - radius, MARK + radius, middle + radius);
                    painter.fill(area, radius, color(fill));
                };
                let radius = MARK + visuals.expansion;
                let edge = visuals.bg_stroke;
                if edge.width > 0.0 {
                    disc(painter, radius + edge.width / 2.0, edge.color);
                }
                disc(painter, radius - edge.width / 2.0, visuals.bg_fill);
                if on.get() {
                    disc(painter, DOT, visuals.fg_stroke.color);
                }
            });
            self.marked(mark, label, state.focused.clone())
        })
    }

    /// A line with a mark before its name, and a ring around it while it has the keyboard.
    fn marked(self, mark: View, label: &str, focused: Signal<bool>) -> View {
        let accent = self.tokens.accent;
        let line = row_with(4.0, Align::Start, [mark, self.text(label)]);
        let ring = Memo::new(move || FrameStyle {
            stroke: if focused.get() { Stroke { width: 1.0, color: color(accent) } } else { Stroke::default() },
            radius: 4.0,
            ..FrameStyle::default()
        });
        frame(Point::default(), ring, line)
    }

    /// An option that is on or off, with its box and its name.
    pub fn check(self, label: &str, checked: Signal<bool>) -> View {
        toggle(label, checked, |state, on| {
            let mark = canvas("", Size::new(2.0 * MARK, ROW), move |painter, size| {
                let top = size.height / 2.0 - MARK;
                let visuals = self.mark(state.hovered.get(), state.pressed.get());
                let grow = visuals.expansion;
                let area = |inset: f32| Rect::new(inset - grow, top + inset - grow, 2.0 * MARK - inset + grow, top + 2.0 * MARK - inset + grow);
                let edge = visuals.bg_stroke;
                if edge.width > 0.0 {
                    painter.fill(area(-edge.width / 2.0), 4.0, color(edge.color));
                }
                painter.fill(area(edge.width / 2.0), 4.0, color(visuals.bg_fill));
                if on.get() {
                    let tick = [Point::new(3.0, top + 7.0), Point::new(7.0, top + 11.0), Point::new(11.0, top + 3.0)];
                    painter.line(tick.to_vec(), Stroke { width: visuals.fg_stroke.width, color: color(visuals.fg_stroke.color) });
                }
            });
            self.marked(mark, label, state.focused.clone())
        })
    }

    /// A one-line box of text `wide` across, shaped and coloured as the theme's own.
    pub fn line(self, label: &str, text: Signal<String>, wide: f32, first: bool) -> View {
        let t = self.tokens;
        let field = TextField::new(text)
            .label(label)
            .style(self.style())
            .colors(FieldColors {
                text: color(t.text),
                hint: color(t.text_dim),
                selection: color(t.accent_soft),
                selected_text: Some(color(self.chosen)),
                caret: color(t.text),
            })
            .padding(Point::new(4.0, 2.0));
        let field = if first { field.autofocus() } else { field };
        let field = field.view_with(move |state| {
            let style = Memo::new(move || FrameStyle {
                fill: color(self.field),
                stroke: if state.focused.get() { Stroke { width: 1.0, color: color(t.accent) } } else { Stroke::default() },
                radius: self.corner,
            });
            frame(Point::default(), style, empty())
        });
        sized(Some(wide), Some(BOX), field)
    }

    /// The name over a box.
    pub fn caption(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.tokens.text));
        sized(None, Some(HEADING), row_with(0.0, Align::Center, [sized(Some(0.0), Some(HEADING), empty()), words]))
    }

    /// A box for a whole number of up to `digits` figures.
    pub fn number(self, label: &str, text: Signal<String>, digits: usize) -> View {
        let t = self.tokens;
        let field = TextField::new(text)
            .label(label)
            .style(self.style())
            .colors(FieldColors {
                text: color(t.text),
                hint: color(t.text_dim),
                selection: color(t.accent_soft),
                selected_text: Some(color(self.chosen)),
                caret: color(t.text),
            })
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
