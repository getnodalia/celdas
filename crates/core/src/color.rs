// SPDX-License-Identifier: MIT OR Apache-2.0
//! The legacy colour palette: ECMA-376 Part 1, 18.8.27 `indexedColors`, as `0xRRGGBB`.

pub use nodalia_sheet::DEFAULT_PALETTE as INDEXED;

/// The colour of `[Color n]` in a number format, `n` from 1 to 56.
pub fn indexed_color(index: u8) -> Option<[u8; 3]> {
    if !(1..=56).contains(&index) {
        return None;
    }
    let [_, r, g, b] = INDEXED.get(usize::from(index) + 7)?.to_be_bytes();
    Some([r, g, b])
}
