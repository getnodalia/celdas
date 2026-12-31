//! Drawing the sheet with Nodui's own painter, from the positions and colours egui lays it out in.

use std::rc::Rc;

use egui::epaint::text::TextDirection;
use egui::{Align2, Color32, Pos2, StrokeKind};
use nodui_kit_core::geometry::{Point, Rect};
use nodui_kit_core::scene::{Align, Color, Command, Direction, FixedMeasurer, Painter, Paragraph, Span, Stroke, TextMeasurer};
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

/// egui's drawing calls, made with the kit.
pub(crate) trait Ink {
    fn ink_fill(&self, r: egui::Rect, radius: f32, c: Color32);
    fn ink_line(&self, pts: [Pos2; 2], stroke: egui::Stroke);
    /// A line round `r`, inside it, centred on its edge or outside it.
    fn ink_frame(&self, r: egui::Rect, radius: f32, stroke: egui::Stroke, at: StrokeKind);
    fn ink_polygon(&self, pts: &[Pos2], c: Color32);
    /// Lines through the points exactly where they are, filled where they close a convex shape.
    fn ink_path(&self, pts: &[Pos2], closed: bool, fill: Color32, stroke: egui::Stroke);
    fn ink_circle(&self, center: Pos2, radius: f32, c: Color32);
    fn ink_dashes(&self, pts: &[Pos2], stroke: egui::Stroke, dash: f32, gap: f32, offset: f32);
    /// One line of text, with `anchor` of it at `pos`.
    fn ink_text(&self, pos: Pos2, anchor: Align2, text: impl AsRef<str>, font: egui::FontId, c: Color32);
}

impl Ink for egui::Painter {
    fn ink_fill(&self, r: egui::Rect, radius: f32, c: Color32) {
        ink(self, |p| fill(p, r, radius, c));
    }

    fn ink_line(&self, pts: [Pos2; 2], stroke: egui::Stroke) {
        ink(self, |p| line(p, pts, stroke.width, stroke.color));
    }

    fn ink_frame(&self, r: egui::Rect, radius: f32, stroke: egui::Stroke, at: StrokeKind) {
        ink(self, |p| match at {
            StrokeKind::Inside => border(p, r, radius, stroke.width, stroke.color),
            StrokeKind::Outside => {
                let round = if radius > 0.0 { radius + stroke.width } else { 0.0 };
                border(p, r.expand(stroke.width), round, stroke.width, stroke.color);
            }
            StrokeKind::Middle => p.push(Command::Rect {
                rect: area(r),
                radius,
                fill: Color::TRANSPARENT,
                stroke: Stroke { width: stroke.width, color: color(stroke.color) },
            }),
        });
    }

    fn ink_polygon(&self, pts: &[Pos2], c: Color32) {
        ink(self, |p| p.polygon(pts.iter().copied().map(point).collect::<Vec<_>>(), color(c)));
    }

    fn ink_path(&self, pts: &[Pos2], closed: bool, fill: Color32, stroke: egui::Stroke) {
        let pts: Vec<_> = pts.iter().copied().map(point).collect();
        let edge = Stroke { width: stroke.width, color: color(stroke.color) };
        ink(self, |p| p.path(pts, closed, color(fill), edge));
    }

    fn ink_circle(&self, center: Pos2, radius: f32, c: Color32) {
        ink(self, |p| p.circle(point(center), radius, color(c)));
    }

    fn ink_dashes(&self, pts: &[Pos2], stroke: egui::Stroke, dash: f32, gap: f32, offset: f32) {
        let pts: Vec<_> = pts.iter().copied().map(point).collect();
        let stroke = Stroke { width: stroke.width, color: color(stroke.color) };
        ink(self, |p| p.dashed_path(&pts, stroke, dash, gap, offset));
    }

    fn ink_text(&self, pos: Pos2, anchor: Align2, text: impl AsRef<str>, font: egui::FontId, c: Color32) {
        let text = text.as_ref().replace(['\n', '\r'], " ");
        if text.is_empty() {
            return;
        }
        let laid = lay(
            self,
            &Paragraph {
                text: &text,
                size: font.size,
                face: face(&font),
                wrap_width: f32::INFINITY,
                align: Align::Start,
                direction: Direction::Auto,
            },
        );
        // What the letters cover: `size` is at least a whole row, for a caret.
        let bounds = laid.bounds();
        let at = anchor.anchor_size(pos, egui::vec2(bounds.max.x - bounds.min.x, bounds.max.y - bounds.min.y)).min;
        ink(self, |p| p.laid(point(at), 0.0, laid, color(c)));
    }
}

/// Lay out text in several faces, wrapped at `width`.
pub(crate) fn lay_spans(painter: &egui::Painter, spans: &[Span<'_>], width: f32, align: Align) -> Rc<dyn TextLayout> {
    let mut laid = None;
    ink(painter, |p| laid = Some(p.lay_spans(spans, width, align, Direction::Auto)));
    laid.unwrap_or_else(|| FixedMeasurer.lay_spans(spans, width, align, Direction::Auto))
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
