//! Drawing the sheet with Nodui's own painter, from the positions and colours egui lays it out in.

use std::rc::Rc;

use egui::epaint::text::TextDirection;
use egui::{Color32, Pos2};
use nodui_kit_core::geometry::{Point, Rect};
use nodui_kit_core::scene::{Color, Direction, FixedMeasurer, Painter, Paragraph, Stroke, TextMeasurer};
use nodui_kit_core::text::TextLayout;
use nodui_kit_egui::Sketch;

/// Draw on `painter` with the kit, within what `painter` is clipped to.
pub(crate) fn ink(painter: &egui::Painter, draw: impl FnOnce(&mut Painter)) {
    Sketch::default().paint(painter, draw);
}

pub(crate) fn point(p: Pos2) -> Point {
    Point::new(p.x, p.y)
}

pub(crate) fn area(r: egui::Rect) -> Rect {
    Rect::new(r.min.x, r.min.y, r.max.x, r.max.y)
}

pub(crate) fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

pub(crate) fn line(p: &mut Painter, pts: [Pos2; 2], width: f32, c: Color32) {
    p.line([point(pts[0]), point(pts[1])], Stroke { width, color: color(c) });
}

pub(crate) fn fill(p: &mut Painter, r: egui::Rect, radius: f32, c: Color32) {
    p.fill(area(r), radius, color(c));
}

/// A line round `r` that stays inside it.
pub(crate) fn border(p: &mut Painter, r: egui::Rect, radius: f32, width: f32, c: Color32) {
    p.border(area(r), radius, Stroke { width, color: color(c) });
}

pub(crate) fn ring(p: &mut Painter, center: Pos2, radius: f32, width: f32, c: Color32) {
    p.ring(point(center), radius, Stroke { width, color: color(c) });
}

/// Lay out text to draw it with [`Painter::laid`].
pub(crate) fn lay(painter: &egui::Painter, paragraph: &Paragraph<'_>) -> Rc<dyn TextLayout> {
    let mut laid = None;
    ink(painter, |p| laid = Some(p.lay(paragraph)));
    laid.unwrap_or_else(|| FixedMeasurer.lay(paragraph))
}

pub(crate) fn direction(d: TextDirection) -> Direction {
    match d {
        TextDirection::Auto => Direction::Auto,
        TextDirection::LeftToRight => Direction::LeftToRight,
        TextDirection::RightToLeft => Direction::RightToLeft,
    }
}

/// The face a `font` is in, by the name the kit asks for.
pub(crate) fn face(font: &egui::FontId) -> &str {
    match &font.family {
        egui::FontFamily::Name(name) => name,
        _ => "",
    }
}

/// Round dots of `radius`, `spacing` apart, from the first end of the line.
pub(crate) fn dotted(p: &mut Painter, pts: [Pos2; 2], spacing: f32, radius: f32, c: Color32) {
    let along = pts[1] - pts[0];
    let length = along.length();
    if !(length.is_finite() && spacing > 0.0) {
        return;
    }
    let (fill, mut at) = (color(c), 0.0);
    while at < length {
        let dot = pts[0] + along * (at / length);
        p.circle(point(dot), radius, fill);
        at += spacing;
    }
}
