// SPDX-License-Identifier: MIT OR Apache-2.0
//! Core types of Celdas: cell values and errors, cell and range references, date serials, the
//! legacy colour palette, what typed text becomes, and regional settings.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod addr;
pub mod color;
pub mod date;
#[doc(hidden)]
pub mod digits;
pub mod parse;
pub mod region;
pub mod value;

pub use addr::{
    CategoryLevels, CellRef, MAX_COLS, MAX_ROWS, RangeRef, category_levels, col_to_letters, letters_to_col, quote_sheet, sheet_needs_quotes,
    split_areas, split_sheet, unquote_sheet,
};
pub use date::DateSystem;
pub use region::Region;
pub use value::{
    Array, CellError, Value, compare, compare_numbers, compare_text, localize_number, number_to_local_text, number_to_text, sort_compare,
};
