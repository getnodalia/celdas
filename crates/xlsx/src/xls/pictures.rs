//! Place BIFF8 pictures after row heights and column widths are known.

use celdas_core::{CellRef, MAX_COLS, MAX_ROWS};
use celdas_model::{Anchor, AnchorMode, Image, LineIndex, Sheet};
use nodalia_xls::{ClientAnchor, Picture};

/// Returns true if any shape had to be skipped. Index the custom dimensions once
/// per illustrated sheet and keep the original shared bytes for repeated shapes.
pub(super) fn place(sheet: &mut Sheet, pictures: &[Picture], ids: &mut impl Iterator<Item = u32>) -> bool {
    if pictures.is_empty() {
        return false;
    }
    let columns = LineIndex::new(&sheet.cols, sheet.default_col_width, MAX_COLS);
    let rows = LineIndex::new(&sheet.rows, sheet.default_row_height, MAX_ROWS);
    let mut skipped = false;
    for picture in pictures {
        let Some(anchor) = bounds(sheet, &columns, &rows, picture.anchor) else {
            skipped = true;
            continue;
        };
        let Some(id) = ids.next() else { return true };
        sheet.images.push(Image { id, anchor, data: picture.data.clone(), mime: picture.mime.into(), alt: String::new(), crop: [0.0; 4] });
    }
    skipped
}

fn bounds(sheet: &Sheet, columns: &LineIndex, rows: &LineIndex, a: ClientAnchor) -> Option<Anchor> {
    // A BIFF8 column fits in eight bits. Horizontal and vertical offsets use
    // different units. Reject a broken corner without disturbing later pictures.
    let point = |col: u16, row: u16, x: u16, y: u16| {
        if col > 255 || x > 1023 || y > 255 {
            return None;
        }
        let cell = CellRef::new(u32::from(row), u32::from(col));
        let dx = sheet.col_width(cell.col) * (f32::from(x) / 1024.0);
        let dy = sheet.row_height(cell.row) * (f32::from(y) / 256.0);
        Some((cell, dx, dy))
    };
    let (cell, dx, dy) = point(a.col1, a.row1, a.dx1, a.dy1)?;
    let (end, right, bottom) = point(a.col2, a.row2, a.dx2, a.dy2)?;
    let width = columns.start(end.col) - columns.start(cell.col) + f64::from(right) - f64::from(dx);
    let height = rows.start(end.row) - rows.start(cell.row) + f64::from(bottom) - f64::from(dy);
    if width < 0.0 || height < 0.0 {
        return None;
    }
    // [MS-XLS] 2.5.193: fMove implies fSize. Even when the second bit
    // is missing, keep a fixed picture at its original position.
    let mode = match a.flags {
        0 => AnchorMode::MoveAndSize,
        2 => AnchorMode::MoveOnly,
        _ => AnchorMode::Absolute,
    };
    Some(Anchor { cell, dx, dy, width: width as f32, height: height as f32, mode })
}
