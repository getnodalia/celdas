//! Format codes as people spell them in their region: `0,00` for `0.00`, `dd/mm/aaaa` for
//! `dd/mm/yyyy`. `TEXT` takes its code so, as Excel does.

use std::borrow::Cow;

use celdas_core::region::Region;

/// What General is called where Excel translates it.
const GENERAL: [&str; 12] =
    ["estándar", "standard", "standaard", "geral", "genel", "ogólny", "základní", "všeobecný", "általános", "основной", "yleinen", "γενικός τύπος"];

/// The date letters a language uses instead of the English ones.
fn date_letters(language: &str) -> &'static [(char, char)] {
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

/// `code` in the spelling files use. A code already spelled so is read as it is where the two
/// can't be confused, because workbooks travel: `0.00` has two decimals and `#,##0` thousands in
/// every region, while `0,000` is three decimals where the comma marks them.
pub fn code_from_local<'a>(code: &'a str, region: &Region) -> Cow<'a, str> {
    if region.language() != "en" && GENERAL.contains(&code.trim().to_lowercase().as_str()) {
        return "General".into();
    }
    // A code past the limit is refused later; it isn't worth reading.
    if crate::too_long(code) {
        return code.into();
    }
    let chars: Vec<char> = code.chars().collect();
    let literal = literals(&chars);
    let mut out = chars.clone();
    let plain = |i: usize| chars.get(i).copied().filter(|_| literal.get(i) == Some(&false));
    if (region.decimal, region.group) != ('.', ',') {
        let mut start = 0;
        while start < chars.len() {
            let end = (start..chars.len()).find(|&i| plain(i) == Some(';')).unwrap_or(chars.len());
            separators(&chars, &literal, start..end, region, &mut out);
            start = end + 1;
        }
    }
    let letters = date_letters(region.language());
    let english_year = (0..chars.len()).any(|i| plain(i).is_some_and(|c| c.eq_ignore_ascii_case(&'y')));
    if !letters.is_empty() && !english_year {
        let mut i = 0;
        while i < chars.len() {
            let Some(c) = plain(i).filter(|c| c.is_alphabetic()) else {
                i += 1;
                continue;
            };
            // Only a run of one letter is a date part; other words are left alone.
            let end = (i..chars.len()).find(|&k| !plain(k).is_some_and(char::is_alphabetic)).unwrap_or(chars.len());
            let lower = c.to_lowercase().next().unwrap_or(c);
            let one = (i..end).all(|k| plain(k).is_some_and(|d| d.to_lowercase().next() == Some(lower)));
            if one && let Some((_, english)) = letters.iter().find(|(l, _)| *l == lower) {
                for slot in out.get_mut(i..end).unwrap_or(&mut []) {
                    *slot = *english;
                }
            }
            i = end;
        }
    }
    if out == chars { code.into() } else { out.into_iter().collect::<String>().into() }
}

/// Which characters are literal text (quoted, escaped, padding) or inside a `[...]` tag.
fn literals(chars: &[char]) -> Vec<bool> {
    let mut out = vec![false; chars.len()];
    let (mut quoted, mut tag, mut escaped) = (false, false, false);
    for (slot, &c) in out.iter_mut().zip(chars) {
        *slot = quoted || tag || escaped || matches!(c, '"' | '[');
        if escaped {
            escaped = false;
        } else if quoted {
            quoted = c != '"';
        } else if tag {
            tag = c != ']';
        } else {
            quoted = c == '"';
            tag = c == '[';
            escaped = matches!(c, '\\' | '_' | '*');
        }
    }
    out
}

/// Rewrites one section's decimal and thousands separators.
fn separators(chars: &[char], literal: &[bool], range: std::ops::Range<usize>, region: &Region, out: &mut [char]) {
    let digit = |i: usize| literal.get(i) == Some(&false) && matches!(chars.get(i), Some('0' | '#' | '?'));
    let run = |from: usize| (from..range.end).take_while(|&i| digit(i)).count();
    // A mark between two placeholders, or after the last one (a scaling separator, `.00`).
    let is_mark = |i: usize| {
        let Some(&c) = chars.get(i) else { return false };
        let kind = matches!(c, '.' | ',') || c == region.decimal || region.is_group(c);
        let before = i > range.start && (digit(i - 1) || chars.get(i - 1) == Some(&c));
        // A space is text unless digits stand on both sides.
        literal.get(i) == Some(&false) && kind && if c.is_whitespace() { before && digit(i + 1) } else { before || digit(i + 1) }
    };
    let marks: Vec<usize> = range.clone().filter(|&i| is_mark(i)).collect();
    let Some(decimal) = decimal_mark(chars, &marks, region, &run, &digit) else {
        for i in marks {
            if let Some(slot) = out.get_mut(i) {
                *slot = ',';
            }
        }
        return;
    };
    for i in marks {
        if let Some(slot) = out.get_mut(i) {
            *slot = if i == decimal { '.' } else { ',' };
        }
    }
}

/// The mark that starts the decimals, if any does.
fn decimal_mark(chars: &[char], marks: &[usize], region: &Region, run: &impl Fn(usize) -> usize, digit: &impl Fn(usize) -> bool) -> Option<usize> {
    // The last one followed by digits; the ones after it scale by thousands.
    let last = *marks.iter().rev().find(|&&i| run(i + 1) > 0)?;
    let c = *chars.get(last)?;
    let same = marks.iter().filter(|&&i| chars.get(i) == Some(&c) && run(i + 1) > 0).count();
    let others = marks.iter().any(|&i| i < last && chars.get(i) != Some(&c));
    if same > 1 || region.is_group(c) && c != '.' && c != ',' {
        return None;
    }
    // Both kinds of mark: the last is the decimal one, however it is spelled.
    if others {
        return Some(last);
    }
    // `#,##0`: three places that start with `#` can only be a group.
    let group_shape = run(last + 1) == 3 && last.checked_sub(1).is_some_and(digit);
    let grouped = group_shape && (chars.get(last + 1) == Some(&'#') || c != region.decimal);
    (!grouped).then_some(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use celdas_core::region::lookup;

    #[test]
    fn codes_spelled_in_the_region() {
        for (tag, local, canonical) in [
            ("es-ES", "0,00", "0.00"),
            ("es-ES", "#.##0,00", "#,##0.00"),
            ("es-ES", "#.##0", "#,##0"),
            ("es-ES", "0,000", "0.000"),
            ("es-ES", "0,0%", "0.0%"),
            ("es-ES", "#.##0,00 \"€\";-#.##0,00 \"€\"", "#,##0.00 \"€\";-#,##0.00 \"€\""),
            ("es-ES", "0,0..", "0.0,,"),
            ("es-ES", ",00", ".00"),
            ("es-ES", "\"1.5,2\"0,0", "\"1.5,2\"0.0"),
            ("es-ES", "dd/mm/aaaa", "dd/mm/yyyy"),
            ("es-ES", "aa", "yy"),
            ("es-ES", "h:mm am/pm", "h:mm am/pm"),
            ("es-ES", "Estándar", "General"),
            ("de-DE", "TT.MM.JJJJ", "dd.MM.yyyy"),
            ("de-DE", "#.##0,00", "#,##0.00"),
            ("fr-FR", "# ##0,00", "#,##0.00"),
            ("fr-FR", "jj/mm/aaaa", "dd/mm/yyyy"),
            ("de-CH", "#'##0.00", "#,##0.00"),
            ("ru-RU", "ДД.ММ.ГГГГ", "dd.mm.yyyy"),
            // Codes from an American workbook.
            ("es-ES", "0.00", "0.00"),
            ("es-ES", "#,##0", "#,##0"),
            ("es-ES", "#,##0.00", "#,##0.00"),
            ("es-ES", "0.0%", "0.0%"),
            ("es-ES", "yyyy-mm-dd", "yyyy-mm-dd"),
            ("es-ES", "mmmm", "mmmm"),
            ("fr-FR", "0.00", "0.00"),
            ("en-US", "0,000", "0,000"),
            ("en-US", "aaaa", "aaaa"),
            ("es-ES", "", ""),
        ] {
            assert_eq!(code_from_local(local, lookup(tag)), canonical, "{tag} {local}");
        }
    }

    #[test]
    fn any_code_is_read_without_a_crash() {
        for code in ["\\", "\"", "[", "[$-", ",", ".", ",,,", "0,0,0,0", "€", "a", "_", ";;;", ",;,", "0,;0"] {
            for r in celdas_core::region::all() {
                code_from_local(code, r);
            }
        }
    }
}
