use super::geo::Geo;
use super::quadrant::{QuadrantPaint, mirror_painted, paint_quadrant};
use super::{Arc, CfCache, MAX_COLS, MAX_ROWS, Rect, Tokens, Workbook, vec2};
use crate::chartview::PaintedObject;

/// The narrowest and widest part of a sheet a preview shows, in sheet pixels.
const WIDTH: (f32, f32) = (480.0, 960.0);

/// Paints the top-left corner of sheet `si` into `rect` as the grid draws it (fills, text, borders,
/// charts), without headings, panes or selection: a picture of the workbook, not a view to work in.
/// The scale follows how wide the used cells are, so a narrow sheet is readable and a wide one is
/// seen whole as far as it goes.
pub(crate) fn paint_preview(p: &egui::Painter, rect: Rect, wb: &mut Workbook, si: usize) {
    let Some(shared) = wb.sheets.get_mut(si) else { return };
    let sheet = Arc::make_mut(shared);
    sheet.freeze = None;
    sheet.show_headings = false;
    sheet.show_outline_symbols = false;
    sheet.zoom = 100;
    let wb = &*wb;
    let Some(sh) = wb.sheets.get(si) else { return };
    let mut geo = Geo::new(sh, rect, vec2(0.0, 0.0));
    // Charts beside the cells count too.
    let cells = geo.used.map_or(0.0, |used| (geo.x_end(sh, used.end.col) - geo.cells.left()) / geo.z);
    let charts = sh.charts.iter().map(|c| (geo.x(sh, c.anchor.cell.col) - geo.cells.left()) / geo.z + c.anchor.dx + c.anchor.width);
    let wide = charts.fold(cells, f32::max).clamp(WIDTH.0, WIDTH.1);
    geo.z = rect.width() / wide;
    let last = geo.cell_at(sh, rect.right_bottom());
    let (rows, cols) = ((0, last.row.min(MAX_ROWS - 1)), (0, last.col.min(MAX_COLS - 1)));
    let p = &p.with_clip_rect(rect);
    let from = p.add(egui::Shape::Noop);
    paint_quadrant(QuadrantPaint {
        painter: p,
        geo: &geo,
        workbook: wb,
        sheet_index: si,
        sheet: sh,
        rows,
        cols,
        cf: &mut CfCache::new(),
        tokens: &Tokens::light(),
        active_row: None,
    });
    let mut objects = Vec::new();
    if !crate::chartview::objects_hidden(wb) {
        for chart in &sh.charts {
            let at = crate::chartview::anchor_rect(&geo, sh, &chart.anchor);
            if at.intersects(rect) {
                let start = p.add(egui::Shape::Noop);
                crate::chartview::paint_chart(p, at, wb, si, chart);
                objects.push(PaintedObject { shapes: start.0..p.add(egui::Shape::Noop).0, rect: at });
            }
        }
    }
    if geo.rtl {
        mirror_painted(p.ctx(), p.layer_id(), from.0..p.add(egui::Shape::Noop).0, &geo, &objects);
    }
}
