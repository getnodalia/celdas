// SPDX-License-Identifier: MIT OR Apache-2.0
//! Codes written the way a region writes them, turned into the stored form.

use std::borrow::Cow;

use celdas_core::region::Region;

use crate::MAX_FORMAT_CODE_CHARS;

/// What `General` is called in other languages.
const GENERAL_WORDS: [&str; 12] =
    ["estándar", "standard", "standaard", "geral", "genel", "ogólny", "základní", "všeobecný", "általános", "основной", "yleinen", "γενικός τύπος"];

/// The date letters a language writes, and the stored ones.
fn letters(language: &str) -> &'static [(char, char)] {
    match language {
        "es" | "pt" | "ca" | "gl" => &[('a', 'y')],
        "fr" => &[('j', 'd'), ('a', 'y')],
        "it" => &[('g', 'd'), ('a', 'y')],
        "de" => &[('t', 'd'), ('j', 'y')],
        "nl" => &[('j', 'y'), ('u', 'h')],
        "da" | "nb" | "sv" => &[('å', 'y'), ('t', 'h')],
        "fi" => &[('p', 'd'), ('k', 'm'), ('v', 'y'), ('t', 'h')],
        "pl" | "cs" | "sk" => &[('r', 'y'), ('g', 'h')],
        "ru" => &[('д', 'd'), ('м', 'm'), ('г', 'y'), ('ч', 'h'), ('с', 's')],
        _ => &[],
    }
}

/// The characters of a code outside quotes, brackets and escapes, by position in `chars`, and the
/// section each is in.
fn open_chars(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::with_capacity(chars.len());
    let (mut i, mut section) = (0, 0);
    while let Some(&c) = chars.get(i) {
        let close = |end: char| chars.iter().skip(i + 1).position(|&x| x == end).map(|at| i + 1 + at);
        match c {
            '"' => i = close('"').unwrap_or(chars.len()),
            '[' => match close(']') {
                Some(end) => i = end,
                None => out.push((i, section)),
            },
            '\\' | '_' | '*' => i += 1,
            ';' => section += 1,
            _ => out.push((i, section)),
        }
        i += 1;
    }
    out
}

fn placeholder(c: Option<&char>) -> bool {
    matches!(c, Some('0' | '#' | '?'))
}

fn is_mark(c: char, region: &Region) -> bool {
    c == region.decimal || region.is_group(c) || c == '.' || c == ','
}

fn lower(c: char) -> Option<char> {
    if c.is_ascii() { Some(c.to_ascii_lowercase()) } else { c.to_lowercase().next() }
}

/// Rewrites the decimal and group marks of one section's positions.
fn marks(chars: &[char], out: &mut [char], section: &[(usize, usize)], region: &Region) {
    let before = |i: usize| i.checked_sub(1).and_then(|i| chars.get(i));
    let after = |i: usize| chars.get(i + 1);
    let run_after = |i: usize| chars.iter().skip(i + 1).take_while(|c| placeholder(Some(c))).count();
    let is_fraction = section.iter().any(|&(i, _)| chars.get(i) == Some(&'/') && placeholder(before(i)));
    let found: Vec<(usize, char)> = section
        .iter()
        .filter_map(|&(i, _)| {
            let c = *chars.get(i)?;
            if !is_mark(c, region) {
                return None;
            }
            let adjacent = if c.is_whitespace() {
                !is_fraction && placeholder(before(i)) && run_after(i) == 3
            } else {
                placeholder(before(i)) || placeholder(after(i))
            };
            adjacent.then_some((i, c))
        })
        .collect();
    // The last mark with digits after it may be the decimal mark.
    let Some(&(last, mark)) = found.iter().rev().find(|(i, _)| placeholder(after(*i))) else {
        for &(i, _) in &found {
            if let Some(slot) = out.get_mut(i) {
                *slot = ',';
            }
        }
        return;
    };
    let repeats = found.iter().filter(|(_, c)| *c == mark).count() > 1;
    let only_groups = region.is_group(mark) && !matches!(mark, '.' | ',');
    let different_before = found.iter().any(|&(i, c)| i < last && c != mark);
    let like_grouping = run_after(last) == 3 && placeholder(before(last)) && (after(last) == Some(&'#') || mark != region.decimal);
    let decimal = !repeats && !only_groups && (different_before || !like_grouping);
    for &(i, _) in &found {
        if let Some(slot) = out.get_mut(i) {
            *slot = if decimal && i == last { '.' } else { ',' };
        }
    }
}

/// Replaces a language's date letters, unless the code already has a `y`.
fn date_letters(chars: &[char], out: &mut [char], open: &[(usize, usize)], map: &[(char, char)]) {
    if open.iter().any(|&(i, _)| matches!(chars.get(i), Some('y' | 'Y'))) {
        return;
    }
    let starts = |i: usize, word: &str| word.chars().enumerate().all(|(k, w)| chars.get(i + k).is_some_and(|c| c.to_ascii_lowercase() == w));
    let mut skip_to = 0;
    for &(i, _) in open {
        if i < skip_to {
            continue;
        }
        if let Some(word) = ["general", "am/pm", "a/p"].into_iter().find(|w| starts(i, w)) {
            skip_to = i + word.len();
            continue;
        }
        let Some(lower) = chars.get(i).and_then(|&c| lower(c)) else { continue };
        if let Some(&(_, stored)) = map.iter().find(|(from, _)| *from == lower)
            && let Some(slot) = out.get_mut(i)
        {
            *slot = stored;
        }
    }
}

/// Whether the code is what `General` is called somewhere.
fn is_general_word(code: &str) -> bool {
    let word = code.trim().chars().flat_map(char::to_lowercase);
    let Some(first) = word.clone().next() else { return false };
    GENERAL_WORDS.iter().any(|w| w.starts_with(first) && word.clone().eq(w.chars()))
}

/// Turns a code written the way `region` writes it into the stored form.
pub fn code_from_local<'a>(code: &'a str, region: &Region) -> Cow<'a, str> {
    let language = region.language();
    if language != "en" && is_general_word(code) {
        return Cow::Borrowed("General");
    }
    if region.tag == "en-US" || code.eq_ignore_ascii_case("general") || code.chars().nth(MAX_FORMAT_CODE_CHARS).is_some() {
        return Cow::Borrowed(code);
    }
    let map = letters(language);
    // Most codes hold nothing a region writes its own way, and need no copy.
    let own_marks = (region.decimal != '.' || region.group != ',') && code.chars().any(|c| is_mark(c, region));
    let own_letters = !map.is_empty() && code.chars().any(|c| lower(c).is_some_and(|c| map.iter().any(|(from, _)| *from == c)));
    if !own_marks && !own_letters {
        return Cow::Borrowed(code);
    }
    let chars: Vec<char> = code.chars().collect();
    let mut out = chars.clone();
    let open = open_chars(&chars);
    if own_marks {
        for section in open.chunk_by(|a, b| a.1 == b.1) {
            marks(&chars, &mut out, section, region);
        }
    }
    if own_letters {
        date_letters(&chars, &mut out, &open, map);
    }
    if out == chars {
        return Cow::Borrowed(code);
    }
    let mut stored = String::with_capacity(code.len());
    stored.extend(out);
    Cow::Owned(stored)
}
