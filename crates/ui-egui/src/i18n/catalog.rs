//! Catalogs read from files: `i18n/<code>.tsv`, rows of `english<TAB>translation` with `\n`, `\t`
//! and `\\` escapes. A catalog adds the languages that have no Rust table, and the strings a
//! language's table has no row for. A translation keeps the trailing space of its English: the
//! files store it without, so no line ends in whitespace.

use super::Language;
use std::{collections::HashMap, sync::OnceLock};

type Catalog = HashMap<String, String>;

/// The catalog text of `language`, when it has a file.
fn source(language: Language) -> &'static str {
    match language {
        Language::Ar => include_str!("ar.tsv"),
        Language::Bg => include_str!("bg.tsv"),
        Language::Bs => include_str!("bs.tsv"),
        Language::Cs => include_str!("cs.tsv"),
        Language::Da => include_str!("da.tsv"),
        Language::De => include_str!("de.tsv"),
        Language::Es => include_str!("es.tsv"),
        Language::Fi => include_str!("fi.tsv"),
        Language::Fr => include_str!("fr.tsv"),
        Language::He => include_str!("he.tsv"),
        Language::Hu => include_str!("hu.tsv"),
        Language::Id => include_str!("id.tsv"),
        Language::It => include_str!("it.tsv"),
        Language::Ja => include_str!("ja.tsv"),
        Language::Ka => include_str!("ka.tsv"),
        Language::Ko => include_str!("ko.tsv"),
        Language::Nb => include_str!("nb.tsv"),
        Language::Nl => include_str!("nl.tsv"),
        Language::Pl => include_str!("pl.tsv"),
        Language::PtBr => include_str!("pt-br.tsv"),
        Language::Ro => include_str!("ro.tsv"),
        Language::Ru => include_str!("ru.tsv"),
        Language::Sr => include_str!("sr.tsv"),
        Language::Sv => include_str!("sv.tsv"),
        Language::Tr => include_str!("tr.tsv"),
        Language::Uk => include_str!("uk.tsv"),
        Language::Vi => include_str!("vi.tsv"),
        Language::Zh => include_str!("zh-hans.tsv"),
        Language::ZhHant => include_str!("zh-hant.tsv"),
        Language::En | Language::El => "",
    }
}

/// The catalog's translation of `text`.
pub(super) fn lookup(language: Language, text: &str) -> Option<&'static str> {
    static CATALOGS: [OnceLock<Catalog>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    let index = Language::ALL.iter().position(|l| *l == language)?;
    CATALOGS.get(index)?.get_or_init(|| parse(source(language))).get(text).map(String::as_str)
}

/// Reads `english<TAB>translation` rows.
pub(super) fn parse(source: &str) -> Catalog {
    let mut map = HashMap::new();
    for line in source.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((english, translation)) = line.split_once('\t') else { continue };
        if translation.is_empty() {
            continue;
        }
        let english = unescape(english);
        let mut translation = unescape(translation);
        let trimmed = english.trim_end();
        translation.push_str(&english[trimmed.len()..]);
        map.insert(english, translation);
    }
    map
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_unescape_and_restore_the_trailing_space() {
        let map = parse("Open \tOtevřít\nTwo\\nlines\tDva\\nřádky\n# note\n");
        assert_eq!(map["Open "], "Otevřít ");
        assert_eq!(map["Two\nlines"], "Dva\nřádky");
    }

    #[test]
    fn every_catalog_keeps_its_placeholders_and_ends_no_line_in_whitespace() {
        let names = |text: &str| {
            let mut v: Vec<&str> = text
                .split('{')
                .skip(1)
                .filter_map(|p| p.split_once('}').map(|(n, _)| n))
                .filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .collect();
            v.sort_unstable();
            v.join(",")
        };
        for language in Language::ALL {
            let text = source(language);
            for line in text.lines() {
                assert_eq!(line, line.trim_end(), "{language:?}: a line ends in whitespace: {line:?}");
            }
            for (english, translated) in parse(text) {
                assert_eq!(names(&english), names(&translated), "{language:?}: placeholders differ in {english:?}");
            }
        }
    }
}
