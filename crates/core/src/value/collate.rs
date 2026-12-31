// SPDX-License-Identifier: MIT OR Apache-2.0
//! Text order: case and Arabic vowel marks are secondary, format characters are skipped, and
//! Arabic-Indic digits count as digits.
//!
//! Comparing does not allocate unless the two texts differ only in those secondary ways, or hold a
//! capital sigma (whose lower case depends on the letters around it).

use std::cmp::Ordering;

/// Arabic marks, lowest first.
const MARKS: [char; 48] = [
    '\u{6EC}', '\u{611}', '\u{612}', '\u{613}', '\u{614}', '\u{6DB}', '\u{656}', '\u{657}', '\u{610}', '\u{6EB}', '\u{615}', '\u{6D9}', '\u{6E4}',
    '\u{6E1}', '\u{6DA}', '\u{6DC}', '\u{6EA}', '\u{6E3}', '\u{6D8}', '\u{655}', '\u{65F}', '\u{654}', '\u{6E7}', '\u{653}', '\u{6E8}', '\u{6ED}',
    '\u{6E2}', '\u{658}', '\u{64B}', '\u{64C}', '\u{64D}', '\u{64E}', '\u{64F}', '\u{650}', '\u{652}', '\u{651}', '\u{670}', '\u{659}', '\u{65A}',
    '\u{65B}', '\u{65C}', '\u{65D}', '\u{65E}', '\u{616}', '\u{617}', '\u{618}', '\u{619}', '\u{61A}',
];

fn mark_rank(c: char) -> Option<usize> {
    if !('\u{610}'..='\u{6ED}').contains(&c) {
        return None;
    }
    MARKS.iter().position(|&m| m == c)
}

fn ignorable(c: char) -> bool {
    matches!(
        c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{640}' | '\u{200C}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// The character a digit counts as, and which script wrote it.
fn digit(c: char) -> (char, u8) {
    let (zero, script) = match c {
        '\u{660}'..='\u{669}' => ('\u{660}', 1),
        '\u{6F0}'..='\u{6F9}' => ('\u{6F0}', 2),
        _ => return (c, 0),
    };
    (char::from(b'0' + (u32::from(c) - u32::from(zero)) as u8), script)
}

fn lower(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().flat_map(char::to_lowercase)
}

/// The first level: letters only.
fn base(s: &str) -> impl Iterator<Item = char> + '_ {
    lower(s).filter(|&c| !ignorable(c) && mark_rank(c).is_none()).map(|c| digit(c).0)
}

/// The second level: the marks before the first letter, then each letter's script and marks.
fn accents(s: &str) -> Vec<(u8, Vec<usize>)> {
    let mut out = vec![(0, Vec::new())];
    for c in lower(s).filter(|&c| !ignorable(c)) {
        match mark_rank(c) {
            Some(rank) => {
                if let Some((_, marks)) = out.last_mut() {
                    marks.push(rank);
                }
            }
            None => out.push((digit(c).1, Vec::new())),
        }
    }
    out
}

/// Compares two texts whose first level is already known to agree before byte `from`.
fn full(a: &str, b: &str, from: usize) -> Ordering {
    let (x, y) = match (a.get(from..), b.get(from..)) {
        (Some(x), Some(y)) => (x, y),
        _ => (a, b),
    };
    base(x)
        .cmp(base(y))
        .then_with(|| if lower(a).eq(lower(b)) { Ordering::Equal } else { accents(a).cmp(&accents(b)).then_with(|| lower(a).cmp(lower(b))) })
}

/// Text comparison without regard to case, as cells sort.
pub fn compare_text(a: &str, b: &str) -> Ordering {
    // Most pairs are settled by the first byte that differs, when both are ASCII there.
    let mut at = 0;
    for (&x, &y) in a.as_bytes().iter().zip(b.as_bytes()) {
        if x.is_ascii() && y.is_ascii() {
            let (x, y) = (x.to_ascii_lowercase(), y.to_ascii_lowercase());
            if x != y {
                return x.cmp(&y);
            }
        } else if x != y || x == 0xCE {
            // Not ASCII, or the lead byte of a capital sigma.
            while !a.is_char_boundary(at) {
                at -= 1;
            }
            return if a.contains('Σ') || b.contains('Σ') { full(&a.to_lowercase(), &b.to_lowercase(), 0) } else { full(a, b, at) };
        }
        at += 1;
    }
    if a.len() == at && b.len() == at {
        return Ordering::Equal;
    }
    // One text ran out: what is left of the other may be only marks or format characters.
    while !a.is_char_boundary(at) || !b.is_char_boundary(at) {
        at -= 1;
    }
    full(a, b, at)
}
