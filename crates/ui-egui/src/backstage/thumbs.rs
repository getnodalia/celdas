//! The new-workbook thumbnails: a small picture of what each built-in sample is, drawn in code with
//! the theme's own colours, so a person choosing a template sees a budget, an invoice or a planner
//! rather than eleven variations of one sheet.

use egui::emath::TSTransform;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

use crate::theme::Tokens;

/// Draws the thumbnail of the sample `id` (`None` is the blank workbook) inside `inner`. A sample
/// without a picture of its own gets a plain sheet with a header, and `false` is returned.
pub(super) fn draw(p: &Painter, inner: Rect, t: &Tokens, id: Option<&str>) -> bool {
    match id {
        None => grid(p, inner, t, 7, 4),
        Some("budget") => budget(p, inner, t),
        Some("sales") => sales(p, inner, t),
        Some("grades") => grades(p, inner, t),
        Some("invoice") => invoice(p, inner, t),
        Some("tracker") => tracker(p, inner, t),
        Some("loan") => loan(p, inner, t),
        Some("inventory") => inventory(p, inner, t),
        Some("timesheet") => timesheet(p, inner, t),
        Some("savings") => savings(p, inner, t),
        Some("expenses") => expenses(p, inner, t),
        Some("planner") => planner(p, inner, t),
        Some(_) => {
            grid(p, inner, t, 7, 4);
            p.rect_filled(Rect::from_min_size(inner.min, vec2(inner.width(), inner.height() / 7.0)), 0.0, t.accent_soft);
            return false;
        }
    }
    true
}

/// The thumbnail of the sample `id` as a miniature: the picture [`draw`] makes at the size of a tile
/// on New, scaled down whole into `tile`, on white paper in either theme. Drawn straight at that size
/// its bars and stubs would run into each other.
pub(super) fn draw_small(p: &Painter, tile: Rect, id: &str) {
    const FULL_WIDTH: f32 = 132.0;
    let inner = tile.shrink(tile.width() * 0.08);
    let scale = inner.width() / FULL_WIDTH;
    if !(scale.is_finite() && scale > 0.0) {
        return;
    }
    let small = TSTransform::new(inner.min.to_vec2(), scale);
    let full = Rect::from_min_size(Pos2::ZERO, inner.size() / scale);
    let layer = p.layer_id();
    let start = p.ctx().graphics_mut(|g| g.entry(layer).next_idx());
    let mut pen = p.clone();
    pen.set_clip_rect(small.inverse() * p.clip_rect());
    draw(&pen, full, &Tokens::light(), Some(id));
    p.ctx().graphics_mut(|g| {
        let list = g.entry(layer);
        let end = list.next_idx();
        list.transform_range(start, end, small);
    });
}

/// Empty cells: `rows` by `cols` gridlines over `r`.
fn grid(p: &Painter, r: Rect, t: &Tokens, rows: usize, cols: usize) {
    let (rh, cw) = (r.height() / rows.max(1) as f32, r.width() / cols.max(1) as f32);
    let line = Stroke::new(1.0, t.gridline);
    for i in 0..=rows {
        let y = r.top() + i as f32 * rh;
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], line);
    }
    for i in 0..=cols {
        let x = r.left() + i as f32 * cw;
        p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], line);
    }
}

/// A band of the accent colour across the top of `r`, `h` high.
fn header(p: &Painter, r: Rect, t: &Tokens, h: f32) {
    p.rect_filled(Rect::from_min_size(r.min, vec2(r.width(), h)), 0.0, t.accent);
}

/// A stub of "text": a rounded bar from `x` of `w`, centred on `y`.
fn stub(p: &Painter, x: f32, y: f32, w: f32, color: Color32) {
    p.rect_filled(Rect::from_center_size(pos2(x + w / 2.0, y), vec2(w, 3.5)), 1.5, color);
}

fn dim(t: &Tokens) -> Color32 {
    t.text_dim.gamma_multiply(0.55)
}

/// The rows of a list: a stub label and a stub value each, evenly spaced from `top`.
fn list_rows(p: &Painter, r: Rect, t: &Tokens, top: f32, rows: usize, label_w: f32) {
    let step = (r.bottom() - top) / rows.max(1) as f32;
    for i in 0..rows {
        let y = top + step * (i as f32 + 0.5);
        stub(p, r.left() + 6.0, y, label_w * (0.7 + 0.3 * ((i * 5 % 3) as f32 / 2.0)), dim(t));
        stub(p, r.right() - 26.0, y, 20.0, dim(t));
        p.line_segment([pos2(r.left(), y + step / 2.0), pos2(r.right(), y + step / 2.0)], Stroke::new(1.0, t.gridline));
    }
}

fn budget(p: &Painter, r: Rect, t: &Tokens) {
    let split = r.left() + r.width() * 0.58;
    let table = Rect::from_min_max(r.min, pos2(split - 4.0, r.bottom()));
    header(p, table, t, 11.0);
    list_rows(p, table, t, table.top() + 11.0, 5, 30.0);
    // Income against spending, as the two columns a budget ends with.
    let base = r.bottom() - 6.0;
    for (i, (h, color)) in [(0.85, t.accent), (0.55, t.danger.gamma_multiply(0.85))].into_iter().enumerate() {
        let w = 16.0;
        let x = split + 10.0 + i as f32 * (w + 8.0);
        let height = (r.height() - 20.0) * h;
        p.rect_filled(Rect::from_min_max(pos2(x, base - height), pos2(x + w, base)), 2.0, color);
    }
    p.line_segment([pos2(split + 4.0, base), pos2(r.right() - 2.0, base)], Stroke::new(1.0, dim(t)));
}

fn sales(p: &Painter, r: Rect, t: &Tokens) {
    let tile_w = (r.width() - 12.0) / 3.0;
    for i in 0..3 {
        let tile = Rect::from_min_size(pos2(r.left() + i as f32 * (tile_w + 6.0), r.top()), vec2(tile_w, r.height() * 0.28));
        p.rect_filled(tile, 3.0, t.accent_soft);
        stub(p, tile.left() + 5.0, tile.top() + 6.0, tile_w * 0.45, dim(t));
        stub(p, tile.left() + 5.0, tile.bottom() - 6.0, tile_w * 0.7, t.accent);
    }
    let chart = Rect::from_min_max(pos2(r.left(), r.top() + r.height() * 0.36), r.max);
    let base = chart.bottom() - 2.0;
    p.line_segment([pos2(chart.left(), base), pos2(chart.right(), base)], Stroke::new(1.0, dim(t)));
    let heights = [0.45, 0.6, 0.5, 0.78, 0.66, 0.92];
    let w = chart.width() / (heights.len() as f32 * 1.6);
    for (i, h) in heights.into_iter().enumerate() {
        let x = chart.left() + 4.0 + i as f32 * w * 1.6;
        let height = (chart.height() - 6.0) * h;
        let color = if i % 2 == 0 { t.accent } else { t.accent.gamma_multiply(0.55) };
        p.rect_filled(Rect::from_min_max(pos2(x, base - height), pos2(x + w, base)), 1.5, color);
    }
}

fn grades(p: &Painter, r: Rect, t: &Tokens) {
    let (rows, cols) = (6, 5);
    let (rh, cw) = (r.height() / rows as f32, r.width() / cols as f32);
    header(p, r, t, rh);
    grid(p, r, t, rows, cols);
    for row in 1..rows {
        stub(p, r.left() + 5.0, r.top() + rh * (row as f32 + 0.5), cw * 0.6, dim(t));
        for col in 1..cols {
            let score = (row * 7 + col * 5) % 10;
            let tint = match score {
                0..=2 => t.danger.gamma_multiply(0.35),
                3..=5 => t.accent_soft,
                _ => t.accent.gamma_multiply(0.45),
            };
            let cell = Rect::from_min_size(pos2(r.left() + cw * col as f32 + 2.0, r.top() + rh * row as f32 + 2.0), vec2(cw - 4.0, rh - 4.0));
            p.rect_filled(cell, 2.0, tint);
        }
    }
}

fn invoice(p: &Painter, r: Rect, t: &Tokens) {
    // Letterhead: a mark and the company on the left, the document title on the right.
    p.rect_filled(Rect::from_min_size(r.min + vec2(0.0, 1.0), vec2(14.0, 14.0)), 3.0, t.accent);
    stub(p, r.left() + 20.0, r.top() + 6.0, 36.0, dim(t));
    stub(p, r.left() + 20.0, r.top() + 13.0, 24.0, t.gridline);
    p.rect_filled(Rect::from_center_size(pos2(r.right() - 24.0, r.top() + 7.0), vec2(48.0, 7.0)), 2.0, t.accent);
    // Lines of the order, then the total in a box.
    let table = Rect::from_min_max(pos2(r.left(), r.top() + 22.0), pos2(r.right(), r.bottom() - 18.0));
    p.rect_filled(Rect::from_min_size(table.min, vec2(table.width(), 8.0)), 0.0, t.accent_soft);
    list_rows(p, Rect::from_min_max(pos2(table.left(), table.top() + 8.0), table.max), t, table.top() + 8.0, 3, 38.0);
    let total = Rect::from_min_max(pos2(r.right() - 52.0, r.bottom() - 14.0), pos2(r.right(), r.bottom()));
    p.rect_filled(total, 3.0, t.accent);
    stub(p, total.left() + 6.0, total.center().y, 22.0, Color32::WHITE.gamma_multiply(0.85));
}

fn tracker(p: &Painter, r: Rect, t: &Tokens) {
    let label = r.left() + r.width() * 0.3;
    let rows = 5;
    let step = r.height() / rows as f32;
    p.line_segment([pos2(label, r.top()), pos2(label, r.bottom())], Stroke::new(1.0, t.gridline));
    // Tasks as a Gantt chart: each starts a little after the one before and shows its progress.
    let plan = [(0.0, 0.45, 1.0), (0.2, 0.4, 0.7), (0.4, 0.35, 0.4), (0.55, 0.3, 0.15), (0.7, 0.3, 0.0)];
    let span = r.right() - label - 6.0;
    for (i, (start, len, done)) in plan.into_iter().enumerate() {
        let y = r.top() + step * (i as f32 + 0.5);
        stub(p, r.left() + 3.0, y, r.width() * 0.2, dim(t));
        let bar = Rect::from_min_size(pos2(label + 4.0 + span * start, y - 4.0), vec2(span * len, 8.0));
        p.rect_filled(bar, 3.0, t.accent_soft);
        if done > 0.0 {
            p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * done, bar.height())), 3.0, t.accent);
        }
    }
}

fn loan(p: &Painter, r: Rect, t: &Tokens) {
    let chart = Rect::from_min_max(pos2(r.left() + r.width() * 0.34, r.top() + 2.0), pos2(r.right(), r.bottom() - 2.0));
    // The three inputs on the left: a stub label over a field.
    for i in 0..3 {
        let y = r.top() + 6.0 + i as f32 * (r.height() / 3.0);
        stub(p, r.left() + 2.0, y, 28.0, dim(t));
        p.rect_stroke(
            Rect::from_min_size(pos2(r.left() + 2.0, y + 5.0), vec2(r.width() * 0.26, 9.0)),
            2.0,
            Stroke::new(1.0, t.gridline),
            egui::StrokeKind::Inside,
        );
    }
    // The balance falling to zero, over its area.
    let points: Vec<_> = (0..=12)
        .map(|i| {
            let x = i as f32 / 12.0;
            let balance = 1.0 - x.powf(1.7);
            pos2(chart.left() + chart.width() * x, chart.bottom() - 4.0 - (chart.height() - 10.0) * balance)
        })
        .collect();
    let mut area = points.clone();
    area.push(pos2(chart.right(), chart.bottom() - 4.0));
    area.push(pos2(chart.left(), chart.bottom() - 4.0));
    p.add(Shape::convex_polygon(area, t.accent_soft, Stroke::NONE));
    p.add(Shape::line(points, Stroke::new(2.0, t.accent)));
    p.line_segment([pos2(chart.left(), chart.bottom() - 4.0), pos2(chart.right(), chart.bottom() - 4.0)], Stroke::new(1.0, dim(t)));
}

fn inventory(p: &Painter, r: Rect, t: &Tokens) {
    header(p, r, t, 10.0);
    let rows = 5;
    let top = r.top() + 10.0;
    let step = (r.bottom() - top) / rows as f32;
    for i in 0..rows {
        let y = top + step * (i as f32 + 0.5);
        // Status first, as stock lists show it: in stock, low, out.
        let (dot, level) = match i % 3 {
            0 => (t.accent, 0.8),
            1 => (t.accent.gamma_multiply(0.5), 0.4),
            _ => (t.danger, 0.1),
        };
        p.circle_filled(pos2(r.left() + 7.0, y), 3.0, dot);
        stub(p, r.left() + 16.0, y, r.width() * 0.3, dim(t));
        let track = Rect::from_min_size(pos2(r.left() + r.width() * 0.55, y - 2.0), vec2(r.width() * 0.4, 4.0));
        p.rect_filled(track, 2.0, t.gridline);
        p.rect_filled(Rect::from_min_size(track.min, vec2(track.width() * level, 4.0)), 2.0, dot);
        p.line_segment([pos2(r.left(), y + step / 2.0), pos2(r.right(), y + step / 2.0)], Stroke::new(1.0, t.gridline));
    }
}

fn timesheet(p: &Painter, r: Rect, t: &Tokens) {
    let (rows, cols) = (6, 7);
    let (rh, cw) = (r.height() / rows as f32, r.width() / cols as f32);
    grid(p, r, t, rows, cols);
    // Hours by day: weekdays filled, the weekend left empty, the last column the week's total.
    for row in 1..rows {
        for col in 1..cols - 1 {
            if col > 5 {
                continue;
            }
            let filled = (row + col) % 4 != 0;
            if filled {
                let cell = Rect::from_min_size(pos2(r.left() + cw * col as f32 + 2.0, r.top() + rh * row as f32 + 2.0), vec2(cw - 4.0, rh - 4.0));
                p.rect_filled(cell, 2.0, t.accent_soft);
                stub(p, cell.left() + 2.0, cell.center().y, cw - 8.0, t.accent.gamma_multiply(0.8));
            }
        }
        p.rect_filled(Rect::from_min_size(pos2(r.right() - cw + 2.0, r.top() + rh * row as f32 + 2.0), vec2(cw - 4.0, rh - 4.0)), 2.0, t.accent);
        stub(p, r.left() + 3.0, r.top() + rh * (row as f32 + 0.5), cw - 8.0, dim(t));
    }
    header(p, r, t, rh);
}

fn savings(p: &Painter, r: Rect, t: &Tokens) {
    // The goal as a bar filling up, and the deposits that get it there.
    let bar = Rect::from_min_size(pos2(r.left(), r.top() + 4.0), vec2(r.width(), 11.0));
    p.rect_filled(bar, 5.5, t.gridline);
    p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * 0.68, bar.height())), 5.5, t.accent);
    stub(p, r.left(), bar.bottom() + 8.0, 34.0, dim(t));
    stub(p, r.right() - 26.0, bar.bottom() + 8.0, 26.0, t.accent);
    let base = r.bottom() - 2.0;
    let top = bar.bottom() + 16.0;
    let n = 9;
    let w = r.width() / (n as f32 * 1.5);
    for i in 0..n {
        let rise = (i as f32 + 1.0) / n as f32;
        let h = (base - top) * (0.25 + 0.75 * rise);
        let x = r.left() + i as f32 * w * 1.5;
        p.rect_filled(Rect::from_min_max(pos2(x, base - h), pos2(x + w, base)), 1.5, t.accent.gamma_multiply(0.35 + 0.65 * rise));
    }
}

fn expenses(p: &Painter, r: Rect, t: &Tokens) {
    let rows = 5;
    let foot = 14.0;
    let top = r.top();
    let step = (r.bottom() - foot - top) / rows as f32;
    for i in 0..rows {
        let y = top + step * (i as f32 + 0.5);
        // A receipt mark by each line, then what it was for and what it cost.
        p.rect_filled(Rect::from_center_size(pos2(r.left() + 5.0, y), vec2(7.0, 9.0)), 1.5, t.accent_soft);
        p.rect_stroke(Rect::from_center_size(pos2(r.left() + 5.0, y), vec2(7.0, 9.0)), 1.5, Stroke::new(1.0, t.accent), egui::StrokeKind::Inside);
        stub(p, r.left() + 15.0, y, r.width() * (0.28 + 0.12 * ((i * 3 % 4) as f32 / 3.0)), dim(t));
        stub(p, r.right() - 24.0, y, 22.0, dim(t));
        p.line_segment([pos2(r.left(), y + step / 2.0), pos2(r.right(), y + step / 2.0)], Stroke::new(1.0, t.gridline));
    }
    let total = Rect::from_min_max(pos2(r.left(), r.bottom() - foot + 3.0), r.max);
    p.rect_filled(total, 3.0, t.accent_soft);
    stub(p, total.left() + 6.0, total.center().y, 26.0, t.accent);
    stub(p, total.right() - 30.0, total.center().y, 24.0, t.accent);
}

fn planner(p: &Painter, r: Rect, t: &Tokens) {
    let cols = 5;
    let cw = r.width() / cols as f32;
    let head = 12.0;
    grid(p, Rect::from_min_max(pos2(r.left(), r.top() + head), r.max), t, 1, cols);
    for i in 0..cols {
        let x = r.left() + cw * i as f32;
        p.rect_filled(Rect::from_min_size(pos2(x + 1.0, r.top()), vec2(cw - 2.0, head - 2.0)), 2.0, if i == 2 { t.accent } else { t.accent_soft });
    }
    // Blocks of the week: what is planned, longer or shorter, in a few tints.
    let blocks = [(0, 0.05, 0.4), (0, 0.55, 0.3), (1, 0.2, 0.5), (2, 0.0, 0.3), (2, 0.45, 0.4), (3, 0.3, 0.3), (4, 0.1, 0.45)];
    let body = r.height() - head - 4.0;
    for (n, (col, start, len)) in blocks.into_iter().enumerate() {
        let color = if n % 3 == 0 {
            t.accent
        } else if n % 3 == 1 {
            t.accent.gamma_multiply(0.55)
        } else {
            t.accent_soft
        };
        let rect = Rect::from_min_size(pos2(r.left() + cw * col as f32 + 3.0, r.top() + head + 2.0 + body * start), vec2(cw - 6.0, body * len));
        p.rect_filled(rect, 3.0, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_sample_has_a_thumbnail_of_its_own() {
        let ctx = egui::Context::default();
        let t = Tokens::get(&ctx);
        let painter = ctx.layer_painter(egui::LayerId::background());
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(130.0, 84.0));
        for (id, _) in celdas_engine::sample::SAMPLES {
            assert!(draw(&painter, rect, &t, Some(id)), "sample {id} has no thumbnail");
        }
        assert!(draw(&painter, rect, &t, None));
        assert!(!draw(&painter, rect, &t, Some("not-a-sample")));
    }

    /// Home's miniatures are the whole picture, scaled to fit the tile, and nothing else moves.
    #[test]
    fn a_miniature_is_the_whole_picture_inside_its_tile() {
        let ctx = egui::Context::default();
        let layer = egui::LayerId::background();
        let painter = ctx.layer_painter(layer).with_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
        let before = Rect::from_min_size(pos2(5.0, 5.0), vec2(10.0, 10.0));
        painter.rect_filled(before, 0.0, Color32::RED);
        let tile = Rect::from_min_size(pos2(300.0, 200.0), vec2(60.0, 40.0));
        for (id, _) in celdas_engine::sample::SAMPLES {
            draw_small(&painter, tile, id);
        }
        ctx.graphics(|g| {
            let shapes: Vec<_> = g.get(layer).unwrap().all_entries().map(|s| s.shape.visual_bounding_rect()).collect();
            assert_eq!(shapes[0], before);
            assert!(shapes.len() > 50);
            // What shows is what shows of the tile, wherever on the page it is.
            assert!(g.get(layer).unwrap().all_entries().skip(1).all(|s| s.clip_rect.expand(0.1).contains_rect(tile)));
            for r in shapes.iter().skip(1).filter(|r| r.is_positive()) {
                assert!(tile.contains_rect(*r), "{r:?}");
            }
        });
    }
}
