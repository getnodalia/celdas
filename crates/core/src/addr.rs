// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cell and range references in A1 notation, and sheet names.

use std::fmt;

use serde::{Deserialize, Serialize};

pub const MAX_ROWS: u32 = 1_048_576;
pub const MAX_COLS: u32 = 16_384;

/// Room for the letters of any `u32` column (7) or those and the digits of a row (10).
const TEXT: usize = 24;

/// Writes `value` in decimal, ending before `end`; returns where it starts.
fn put_number(buf: &mut [u8; TEXT], mut end: usize, mut value: u64) -> usize {
    loop {
        end -= 1;
        if let Some(slot) = buf.get_mut(end) {
            *slot = b'0' + (value % 10) as u8;
        }
        value /= 10;
        if value == 0 || end == 0 {
            return end;
        }
    }
}

/// Writes the letters of a zero-based column, ending before `end`; returns where they start.
fn put_letters(buf: &mut [u8; TEXT], mut end: usize, col: u32) -> usize {
    let mut n = u64::from(col) + 1;
    while n > 0 && end > 0 {
        n -= 1;
        end -= 1;
        if let Some(slot) = buf.get_mut(end) {
            *slot = b'A' + (n % 26) as u8;
        }
        n /= 26;
    }
    end
}

fn text_from(buf: &[u8; TEXT], start: usize) -> String {
    buf.get(start..).and_then(|b| std::str::from_utf8(b).ok()).unwrap_or_default().to_string()
}

/// The letters of a zero-based column: `A`, ..., `Z`, `AA`.
pub fn col_to_letters(col: u32) -> String {
    let mut buf = [0; TEXT];
    let start = put_letters(&mut buf, TEXT, col);
    text_from(&buf, start)
}

/// The column of one to three letters, up to `XFD`.
pub fn letters_to_col(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 3 {
        return None;
    }
    let n = s.bytes().try_fold(0u32, |n, b| b.is_ascii_alphabetic().then(|| n * 26 + u32::from(b.to_ascii_uppercase() - b'A') + 1))?;
    (n <= MAX_COLS).then(|| n - 1)
}

/// Splits off a leading `$`.
fn dollar(s: &str) -> (bool, &str) {
    s.strip_prefix('$').map_or((false, s), |rest| (true, rest))
}

/// Splits off the column letters.
fn column_prefix(s: &str) -> Option<(u32, &str)> {
    let len = s.bytes().take(4).take_while(u8::is_ascii_alphabetic).count();
    let (letters, rest) = s.split_at_checked(len)?;
    Some((letters_to_col(letters)?, rest))
}

/// Splits off the row digits, giving the zero-based row.
fn row_prefix(s: &str) -> Option<(u32, &str)> {
    let len = s.bytes().take(8).take_while(u8::is_ascii_digit).count();
    if !(1..=7).contains(&len) {
        return None;
    }
    let (digits, rest) = s.split_at_checked(len)?;
    let row = digits.bytes().fold(0u32, |n, b| n * 10 + u32::from(b - b'0'));
    (1..=MAX_ROWS).contains(&row).then(|| (row - 1, rest))
}

/// A reference at the start of `s`: column, row, whether each has a `$`, and what follows.
pub fn parse_a1_prefix(s: &str) -> Option<(u32, u32, bool, bool, &str)> {
    let (col_fixed, s) = dollar(s);
    let (col, s) = column_prefix(s)?;
    let (row_fixed, s) = dollar(s);
    let (row, rest) = row_prefix(s)?;
    Some((col, row, col_fixed, row_fixed, rest))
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

    /// `B3`.
    pub fn a1(&self) -> String {
        let mut buf = [0; TEXT];
        let digits = put_number(&mut buf, TEXT, u64::from(self.row) + 1);
        let start = put_letters(&mut buf, digits, self.col);
        text_from(&buf, start)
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
        match parse_a1_prefix(s)? {
            (col, row, _, _, "") => Some(CellRef { row, col }),
            _ => None,
        }
    }
}

impl fmt::Display for CellRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.a1())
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
        RangeRef { start: CellRef::new(a.row.min(b.row), a.col.min(b.col)), end: CellRef::new(a.row.max(b.row), a.col.max(b.col)) }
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
        match (self.is_full_rows(), self.is_full_cols()) {
            (true, false) => format!("{}:{}", u64::from(self.start.row) + 1, u64::from(self.end.row) + 1),
            (false, true) => format!("{}:{}", col_to_letters(self.start.col), col_to_letters(self.end.col)),
            _ if self.is_single() => self.start.a1(),
            _ => {
                let mut out = self.start.a1();
                out.push(':');
                out.push_str(&self.end.a1());
                out
            }
        }
    }

    pub fn parse(s: &str) -> Option<RangeRef> {
        let s = s.trim();
        let Some((a, b)) = s.split_once(':') else { return CellRef::parse(s).map(RangeRef::cell) };
        if let (Some(a), Some(b)) = (CellRef::parse(a), CellRef::parse(b)) {
            return Some(RangeRef::new(a, b));
        }
        let column = |s: &str| column_prefix(dollar(s).1).and_then(|(c, rest)| rest.is_empty().then_some(c));
        if let (Some(a), Some(b)) = (column(a), column(b)) {
            return Some(RangeRef::cols(a, b));
        }
        let row = |s: &str| row_prefix(dollar(s).1).and_then(|(r, rest)| rest.is_empty().then_some(r));
        Some(RangeRef::rows(row(a)?, row(b)?))
    }
}

impl fmt::Display for RangeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.a1())
    }
}

/// `R`, `C`, `R1`, `R1C1` and the like, which a formula could read as an R1C1 reference.
fn looks_like_r1c1(name: &str) -> bool {
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let part = |s: &str, letter: char| {
        let rest = s.strip_prefix([letter, letter.to_ascii_uppercase()])?;
        s.get(s.len() - rest.len() + digits(rest)..).map(str::to_owned)
    };
    let after_row = part(name, 'r');
    let rest = after_row.as_deref().unwrap_or(name);
    match part(rest, 'c') {
        Some(end) => end.is_empty(),
        None => after_row.is_some() && rest.is_empty(),
    }
}

/// Whether a formula must write the sheet name in quotes.
pub fn sheet_needs_quotes(name: &str) -> bool {
    name.chars().next().is_none_or(|c| c.is_ascii_digit() || c == '.')
        || name.chars().any(|c| !(c.is_alphanumeric() || c == '_' || c == '.'))
        || CellRef::parse(name).is_some()
        || looks_like_r1c1(name)
        || name.eq_ignore_ascii_case("true")
        || name.eq_ignore_ascii_case("false")
}

pub fn quote_sheet(name: &str) -> String {
    if !sheet_needs_quotes(name) {
        return name.to_string();
    }
    let mut out = String::with_capacity(name.len() + 4);
    out.push('\'');
    for (i, part) in name.split('\'').enumerate() {
        if i > 0 {
            out.push_str("''");
        }
        out.push_str(part);
    }
    out.push('\'');
    out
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
