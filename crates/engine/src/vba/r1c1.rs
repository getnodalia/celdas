// SPDX-License-Identifier: MIT OR Apache-2.0
//! `FormulaR1C1`: the notation Excel's own recorder writes formulas in (`=SUM(R[-3]C:R[-1]C)`),
//! turned into the A1 text the rest of Celdas reads.

use celdas_core::{CellRef, MAX_COLS, MAX_ROWS, col_to_letters};
use celdas_vba::VbError;

type Result<T> = std::result::Result<T, VbError>;

/// A row or column of a reference: its index and whether it is absolute.
type Line = (u32, bool);

/// One reference: a cell, a whole row (`R5`) or a whole column (`C[-1]`).
enum Part {
    Cell(Line, Line),
    Row(Line),
    Col(Line),
}

fn off_sheet() -> VbError {
    VbError::app("Application-defined or object-defined error")
}

/// The number after `R` or `C`: `[n]` relative to `at`, `n` absolute (1-based), or nothing for
/// `at` itself. `None` when a bracket holds something else (it is not a reference then).
fn line(rest: &str, at: u32, limit: u32) -> Option<(Result<Line>, &str)> {
    if let Some(inner) = rest.strip_prefix('[') {
        let (n, tail) = inner.split_once(']')?;
        let n: i64 = n.trim().parse().ok()?;
        let to = u32::try_from(i64::from(at).saturating_add(n)).ok().filter(|v| *v < limit);
        return Some((to.map(|v| (v, false)).ok_or_else(off_sheet), tail));
    }
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let (digits, tail) = rest.split_at_checked(end)?;
    if digits.is_empty() {
        return Some((Ok((at, false)), rest));
    }
    let to = digits.parse::<u32>().ok().and_then(|n| n.checked_sub(1)).filter(|v| *v < limit);
    Some((to.map(|v| (v, true)).ok_or_else(off_sheet), tail))
}

fn strip_letter(s: &str, upper: char) -> Option<&str> {
    let mut chars = s.chars();
    chars.next().filter(|c| c.eq_ignore_ascii_case(&upper)).map(|_| chars.as_str())
}

/// The reference at the start of `s`, with what follows it, or `None` when there is none.
fn part(s: &str, at: CellRef) -> Option<(Result<Part>, &str)> {
    let ends = |tail: &str| !tail.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '(' | '[' | '!' | '\\'));
    if let Some(rest) = strip_letter(s, 'R') {
        let (row, tail) = line(rest, at.row, MAX_ROWS)?;
        if let Some(rest) = strip_letter(tail, 'C')
            && let Some((col, tail)) = line(rest, at.col, MAX_COLS)
            && ends(tail)
        {
            return Some((row.and_then(|r| col.map(|c| Part::Cell(r, c))), tail));
        }
        return ends(tail).then(|| (row.map(Part::Row), tail));
    }
    let (col, tail) = line(strip_letter(s, 'C')?, at.col, MAX_COLS)?;
    ends(tail).then(|| (col.map(Part::Col), tail))
}

fn row_text((n, abs): Line) -> String {
    format!("{}{}", if abs { "$" } else { "" }, n + 1)
}

fn col_text((n, abs): Line) -> String {
    format!("{}{}", if abs { "$" } else { "" }, col_to_letters(n))
}

/// The formula `text`, written in R1C1 for the cell `at`, in A1. Text, quoted sheet names and
/// table references in it stay as they are.
pub(super) fn to_a1(text: &str, at: CellRef) -> Result<String> {
    if !text.starts_with('=') {
        return Ok(text.to_string());
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Whether the character before could be part of a name (`TOTALR1C1` is not a reference).
    let mut in_word = false;
    let mut brackets = 0usize;
    while let Some(c) = rest.chars().next() {
        if matches!(c, '"' | '\'') {
            let inner = rest.get(1..).unwrap_or("");
            let end = inner.find(c).map_or(rest.len(), |i| i + 2);
            let (quoted, tail) = rest.split_at_checked(end).unwrap_or((rest, ""));
            out.push_str(quoted);
            rest = tail;
            in_word = false;
            continue;
        }
        if !in_word
            && brackets == 0
            && let Some((found, tail)) = part(rest, at)
        {
            let found = found?;
            // `R1:R3` and `C[-1]:C` are one reference.
            let second = tail.strip_prefix(':').and_then(|t| part(t, at));
            rest = tail;
            match (found, second) {
                (Part::Cell(r, c), _) => out.push_str(&format!("{}{}", col_text(c), row_text(r))),
                (Part::Row(a), Some((Ok(Part::Row(b)), tail))) => {
                    out.push_str(&format!("{}:{}", row_text(a), row_text(b)));
                    rest = tail;
                }
                (Part::Col(a), Some((Ok(Part::Col(b)), tail))) => {
                    out.push_str(&format!("{}:{}", col_text(a), col_text(b)));
                    rest = tail;
                }
                (Part::Row(a), _) => out.push_str(&format!("{}:{}", row_text(a), row_text(a))),
                (Part::Col(a), _) => out.push_str(&format!("{}:{}", col_text(a), col_text(a))),
            }
            in_word = true;
            continue;
        }
        match c {
            '[' => brackets += 1,
            ']' => brackets = brackets.saturating_sub(1),
            _ => {}
        }
        out.push(c);
        in_word = c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '$');
        rest = rest.get(c.len_utf8()..).unwrap_or("");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a1(text: &str) -> String {
        to_a1(text, CellRef::parse("C5").unwrap()).unwrap()
    }

    #[test]
    fn references_become_a1() {
        assert_eq!(a1("=SUM(R[-3]C:R[-1]C)"), "=SUM(C2:C4)");
        assert_eq!(a1("=RC[-2]*R1C1+rc2"), "=A5*$A$1+$B5");
        assert_eq!(a1("=SUM(C[-1])+SUM(R1:R3)+SUM(C1:C2)"), "=SUM(B:B)+SUM($1:$3)+SUM($A:$B)");
        assert_eq!(a1("=Hoja2!R2C2&'R1C1 x'!RC"), "=Hoja2!$B$2&'R1C1 x'!C5");
    }

    #[test]
    fn what_is_not_a_reference_stays() {
        assert_eq!(a1("=ROUND(RC[-1],2)&\"R1C1\""), "=ROUND(B5,2)&\"R1C1\"");
        assert_eq!(a1("=COUNT(Rate)+Table1[C]+R1C1_x"), "=COUNT(Rate)+Table1[C]+R1C1_x");
        assert_eq!(a1("RC text"), "RC text");
        assert_eq!(a1("=\"abierto"), "=\"abierto");
        assert_eq!(a1("=ñR1C1"), "=ñR1C1");
    }

    #[test]
    fn a_reference_off_the_sheet_is_an_error() {
        let at = CellRef::parse("A1").unwrap();
        for f in ["=R[-1]C", "=RC[-1]", "=R0C1", "=R9999999C1", "=RC[99999999999]"] {
            assert!(to_a1(f, at).is_err(), "{f}");
        }
    }
}
