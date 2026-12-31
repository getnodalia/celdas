// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cell and range references in A1 notation, and sheet names.

use std::fmt;

use serde::{Deserialize, Serialize};

use nodalia_sheet::{CellRef as Position, Range as Rectangle};
pub use nodalia_sheet::{MAX_COLS, MAX_ROWS, col_from_letters as letters_to_col, col_letters as col_to_letters, quote_sheet, sheet_needs_quotes};

/// A reference at the start of `s`: column, row, whether each has a `$`, and what follows.
pub fn parse_a1_prefix(s: &str) -> Option<(u32, u32, bool, bool, &str)> {
    let (a, rest) = nodalia_sheet::formula::Anchor::parse_prefix(s)?;
    Some((a.col, a.row, a.col_abs, a.row_abs, rest))
}

/// A cell, zero-based. Ordered by row, then column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CellRef {
    pub row: u32,
    pub col: u32,
}

impl CellRef {
    pub const fn new(row: u32, col: u32) -> CellRef {
        CellRef { row, col }
    }

    fn position(self) -> Position {
        Position::new(self.row, self.col)
    }

    /// `B3`.
    pub fn a1(&self) -> String {
        self.position().a1()
    }

    pub fn is_valid(&self) -> bool {
        self.row < MAX_ROWS && self.col < MAX_COLS
    }

    /// The cell so many rows and columns away, if it is on the sheet.
    pub fn offset(&self, dr: i64, dc: i64) -> Option<CellRef> {
        let row = u32::try_from(i64::from(self.row).checked_add(dr)?).ok()?;
        let col = u32::try_from(i64::from(self.col).checked_add(dc)?).ok()?;
        Some(CellRef { row, col }).filter(CellRef::is_valid)
    }

    /// Like [`CellRef::offset`], stopping at the edges of the sheet.
    pub fn offset_clamped(&self, dr: i64, dc: i64) -> CellRef {
        let clamp = |from: u32, by: i64, len: u32| i64::from(from).saturating_add(by).clamp(0, i64::from(len) - 1) as u32;
        CellRef { row: clamp(self.row, dr, MAX_ROWS), col: clamp(self.col, dc, MAX_COLS) }
    }

    /// A whole reference such as `B3` or `$B$3`.
    pub fn parse(s: &str) -> Option<CellRef> {
        Position::parse(s).map(|p| Self::new(p.row, p.col))
    }
}

impl fmt::Display for CellRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.position().fmt(f)
    }
}

/// A rectangle of cells, both corners included; `start` is the top left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RangeRef {
    pub start: CellRef,
    pub end: CellRef,
}

impl RangeRef {
    pub fn new(a: CellRef, b: CellRef) -> RangeRef {
        Self::from_grid(Rectangle::new(a.position(), b.position()))
    }

    fn from_grid(r: Rectangle) -> Self {
        Self { start: CellRef::new(r.first.row, r.first.col), end: CellRef::new(r.last.row, r.last.col) }
    }

    pub fn cell(c: CellRef) -> RangeRef {
        RangeRef { start: c, end: c }
    }

    /// Whole rows.
    pub fn rows(r0: u32, r1: u32) -> RangeRef {
        RangeRef::new(CellRef::new(r0, 0), CellRef::new(r1, MAX_COLS - 1))
    }

    /// Whole columns.
    pub fn cols(c0: u32, c1: u32) -> RangeRef {
        RangeRef::new(CellRef::new(0, c0), CellRef::new(MAX_ROWS - 1, c1))
    }

    /// The whole sheet.
    pub fn all() -> RangeRef {
        RangeRef::rows(0, MAX_ROWS - 1)
    }

    pub fn height(&self) -> u32 {
        self.end.row.saturating_sub(self.start.row).saturating_add(1)
    }

    pub fn width(&self) -> u32 {
        self.end.col.saturating_sub(self.start.col).saturating_add(1)
    }

    pub fn count(&self) -> u64 {
        u64::from(self.height()) * u64::from(self.width())
    }

    pub fn is_single(&self) -> bool {
        self.start == self.end
    }

    pub fn is_full_rows(&self) -> bool {
        self.start.col == 0 && self.end.col == MAX_COLS - 1
    }

    pub fn is_full_cols(&self) -> bool {
        self.start.row == 0 && self.end.row == MAX_ROWS - 1
    }

    pub fn contains(&self, c: CellRef) -> bool {
        (self.start.row..=self.end.row).contains(&c.row) && (self.start.col..=self.end.col).contains(&c.col)
    }

    pub fn contains_range(&self, o: &RangeRef) -> bool {
        self.contains(o.start) && self.contains(o.end)
    }

    pub fn intersects(&self, o: &RangeRef) -> bool {
        self.intersection(o).is_some()
    }

    pub fn intersection(&self, o: &RangeRef) -> Option<RangeRef> {
        let start = CellRef::new(self.start.row.max(o.start.row), self.start.col.max(o.start.col));
        let end = CellRef::new(self.end.row.min(o.end.row), self.end.col.min(o.end.col));
        (start.row <= end.row && start.col <= end.col).then_some(RangeRef { start, end })
    }

    /// The smallest range holding both.
    pub fn union(&self, o: &RangeRef) -> RangeRef {
        RangeRef {
            start: CellRef::new(self.start.row.min(o.start.row), self.start.col.min(o.start.col)),
            end: CellRef::new(self.end.row.max(o.end.row), self.end.col.max(o.end.col)),
        }
    }

    /// The first row and the first column any of the ranges reaches.
    pub fn top_left(ranges: &[RangeRef]) -> Option<CellRef> {
        ranges.iter().map(|r| r.start).reduce(|a, b| CellRef::new(a.row.min(b.row), a.col.min(b.col)))
    }

    /// Every cell, row by row.
    pub fn iter(&self) -> impl Iterator<Item = CellRef> + use<> {
        let (start, end) = (self.start, self.end);
        (start.row..=end.row).flat_map(move |row| (start.col..=end.col).map(move |col| CellRef::new(row, col)))
    }

    /// `A1`, `A1:B2`, `A:C` or `3:5`.
    pub fn a1(&self) -> String {
        self.to_string()
    }

    pub fn parse(s: &str) -> Option<RangeRef> {
        Rectangle::parse(s).map(Self::from_grid)
    }
}

impl fmt::Display for RangeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.is_full_rows(), self.is_full_cols()) {
            (true, false) => write!(f, "{}:{}", u64::from(self.start.row) + 1, u64::from(self.end.row) + 1),
            (false, true) => write!(f, "{}:{}", col_to_letters(self.start.col), col_to_letters(self.end.col)),
            _ => Rectangle { first: self.start.position(), last: self.end.position() }.fmt(f),
        }
    }
}

/// The name inside `'...'`, or the text itself when it is not quoted.
pub fn unquote_sheet(text: &str) -> String {
    let text = text.trim();
    match text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        Some(inner) => inner.replace("''", "'"),
        None => text.to_string(),
    }
}

/// Splits `'My Sheet'!A1` into the sheet name and the rest.
pub fn split_sheet(reference: &str) -> (Option<String>, &str) {
    match reference.rsplit_once('!') {
        Some((sheet, rest)) => (Some(unquote_sheet(sheet)), rest),
        None => (None, reference),
    }
}

/// Splits a list of areas at the commas outside quotes.
pub fn split_areas(reference: &str) -> Vec<&str> {
    let mut quoted = false;
    reference
        .split(|c| {
            quoted ^= c == '\'';
            c == ',' && !quoted
        })
        .collect()
}

/// How the category range of a chart with several levels of labels is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CategoryLevels {
    /// The series run down columns.
    pub by_columns: bool,
    /// How many levels there are beyond the innermost, at most 3.
    pub outer: u32,
}

/// `None` when there is only one level, or when a range is whole rows or columns.
pub fn category_levels(categories: &RangeRef, values: Option<&RangeRef>) -> Option<CategoryLevels> {
    let shape = values.unwrap_or(categories);
    if [categories, shape].iter().any(|r| r.is_full_rows() || r.is_full_cols()) {
        return None;
    }
    let by_columns = shape.height() >= shape.width();
    let levels = if by_columns { categories.width() } else { categories.height() };
    let outer = levels.saturating_sub(1).min(3);
    (outer > 0).then_some(CategoryLevels { by_columns, outer })
}
