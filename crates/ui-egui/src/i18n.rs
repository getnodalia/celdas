//! Interface translations. Command ids and document text stay stable; only interface chrome is
//! translated. Untranslated labels fall back to English, so coverage can grow incrementally.
//!
//! The interface language is a preference ([`crate::UiState::language`]): on first run it defaults
//! to the system's language ([`Language::system`]), and the View tab switches it by hand.
//!
//! CJK fonts stay system-provided: [`crate::theme`] appends available CJK faces to every family so
//! Japanese, Chinese and Korean labels and workbook text can render without bundling font files.

use serde::{Deserialize, Serialize};

mod catalog;
mod cs;
mod de;
mod el;
mod es;
mod es_functions;
mod es_vba;
mod fr;
mod it;
mod ja;
mod ko;
mod nl;
mod pl;
mod pt;
mod ro;
mod ru;
mod sr;
mod tr;
mod uk;
mod vi;
mod zh;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    En,
    Es,
    El,
    Zh,
    Ja,
    Ko,
    Ru,
    #[serde(rename = "pt")]
    PtBr,
    De,
    Cs,
    Fr,
    Sr,
    Tr,
    Pl,
    It,
    Uk,
    Vi,
    Nl,
    Ro,
    Ar,
    Bg,
    Bs,
    Da,
    Fi,
    He,
    Hu,
    Id,
    Ka,
    Nb,
    Sv,
    #[serde(rename = "zh-hant")]
    ZhHant,
}

impl Language {
    pub const ALL: [Self; 31] = [
        Self::En,
        Self::Es,
        Self::El,
        Self::Zh,
        Self::Ja,
        Self::Ko,
        Self::Ru,
        Self::PtBr,
        Self::De,
        Self::Cs,
        Self::Fr,
        Self::Sr,
        Self::Pl,
        Self::It,
        Self::Uk,
        Self::Vi,
        Self::Nl,
        Self::Ro,
        Self::Tr,
        Self::Ar,
        Self::Bg,
        Self::Bs,
        Self::Da,
        Self::Fi,
        Self::He,
        Self::Hu,
        Self::Id,
        Self::Ka,
        Self::Nb,
        Self::Sv,
        Self::ZhHant,
    ];

    /// Every language in the order the switcher lists them: English first (the source language),
    /// then the rest by their own name with accents folded, so Čeština sits under C. Names in
    /// other scripts follow the Latin ones in code point order: Cyrillic, then the CJK languages.
    pub fn for_picker() -> Vec<Self> {
        let mut rest: Vec<Self> = Self::ALL.into_iter().filter(|l| *l != Self::En).collect();
        rest.sort_by_cached_key(|l| name_sort_key(l.name()));
        std::iter::once(Self::En).chain(rest).collect()
    }

    /// The language's own name, shown in the switcher.
    pub fn name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Es => "Español",
            Self::El => "Ελληνικά",
            Self::Zh => "简体中文",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::Ru => "Русский",
            Self::PtBr => "Português (Brasil)",
            Self::De => "Deutsch",
            Self::Cs => "Čeština",
            Self::Fr => "Français",
            Self::Sr => "Srpski",
            Self::Tr => "Türkçe",
            Self::Pl => "Polski",
            Self::It => "Italiano",
            Self::Uk => "Українська",
            Self::Vi => "Tiếng Việt",
            Self::Nl => "Nederlands",
            Self::Ro => "Română",
            Self::Ar => "العربية",
            Self::Bg => "Български",
            Self::Bs => "Bosanski",
            Self::Da => "Dansk",
            Self::Fi => "Suomi",
            Self::He => "עברית",
            Self::Hu => "Magyar",
            Self::Id => "Bahasa Indonesia",
            Self::Ka => "ქართული",
            Self::Nb => "Norsk bokmål",
            Self::Sv => "Svenska",
            Self::ZhHant => "繁體中文",
        }
    }

    /// The language's code, as saved in `ui.json` and taken by `app.language.set`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
            Self::El => "el",
            Self::Zh => "zh",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::Ru => "ru",
            Self::PtBr => "pt",
            Self::De => "de",
            Self::Cs => "cs",
            Self::Fr => "fr",
            Self::Sr => "sr",
            Self::Tr => "tr",
            Self::Pl => "pl",
            Self::It => "it",
            Self::Uk => "uk",
            Self::Vi => "vi",
            Self::Nl => "nl",
            Self::Ro => "ro",
            Self::Ar => "ar",
            Self::Bg => "bg",
            Self::Bs => "bs",
            Self::Da => "da",
            Self::Fi => "fi",
            Self::He => "he",
            Self::Hu => "hu",
            Self::Id => "id",
            Self::Ka => "ka",
            Self::Nb => "nb",
            Self::Sv => "sv",
            Self::ZhHant => "zh-hant",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::from_tag(code)
    }

    /// Every code `app.language.set` takes, quoted and joined (`"en"|"es"|…`), for command docs
    /// and errors.
    pub fn code_list(separator: &str) -> String {
        Self::ALL.iter().map(|l| format!("\"{}\"", l.code())).collect::<Vec<_>>().join(separator)
    }

    fn from_tag(tag: &str) -> Option<Self> {
        let lower = tag.trim().to_ascii_lowercase();
        let mut parts = lower.split(['-', '_', '.', '@']);
        let language = parts.next()?;
        Some(match language {
            "en" => Self::En,
            "es" => Self::Es,
            "el" => Self::El,
            "zh" if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => Self::ZhHant,
            "zh" => Self::Zh,
            "ja" => Self::Ja,
            "ko" => Self::Ko,
            "ru" => Self::Ru,
            "pt" => Self::PtBr,
            "de" => Self::De,
            "cs" => Self::Cs,
            "fr" => Self::Fr,
            "sr" => Self::Sr,
            "tr" => Self::Tr,
            "pl" => Self::Pl,
            "it" => Self::It,
            "uk" => Self::Uk,
            "vi" => Self::Vi,
            "nl" => Self::Nl,
            "ro" | "mo" => Self::Ro,
            "ar" => Self::Ar,
            "bg" => Self::Bg,
            "bs" => Self::Bs,
            "da" => Self::Da,
            "fi" => Self::Fi,
            "he" | "iw" => Self::He,
            "hu" => Self::Hu,
            "id" | "in" => Self::Id,
            "ka" => Self::Ka,
            "nb" | "no" | "nn" => Self::Nb,
            "sv" => Self::Sv,
            _ => return None,
        })
    }

    /// The system's preferred interface language, best effort; English when it is unknown or
    /// unsupported. Used as the first-run default while nothing is saved.
    pub fn system() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            sys_locale::get_locale().and_then(|tag| Self::from_tag(&tag)).unwrap_or(Self::En)
        }
        #[cfg(target_arch = "wasm32")]
        {
            web_sys::window().and_then(|window| window.navigator().language()).and_then(|tag| Self::from_tag(&tag)).unwrap_or(Self::En)
        }
    }

    /// How formulas are typed and shown: function names in this language, separators of the region.
    pub fn formula_locale(self) -> celdas_engine::formula::FormulaLocale {
        use celdas_engine::formula::FormulaLocale;
        let names = if self == Self::Es { FormulaLocale::ES } else { FormulaLocale::EN };
        names.with_decimal_comma(celdas_engine::core::region::current().decimal == ',')
    }

    /// Translates an interface label; untranslated labels fall back to English.
    ///
    /// A label that needs two translations (Home's text "Orientation" vs Page Layout's print
    /// "Orientation") is keyed `context|label`: English shows only the part after the `|`.
    pub fn tr(self, text: &str) -> &str {
        self.translated(text).unwrap_or_else(|| text.rsplit_once('|').map_or(text, |(_, label)| label))
    }

    /// The catalog's own translation of `text`, or `None` when it falls back to English.
    fn translated(self, text: &str) -> Option<&'static str> {
        match self {
            Self::En => None,
            Self::Es => es::translate(text).or_else(|| es_vba::translate(text)).or_else(|| catalog::lookup(self, text)),
            Self::El => el::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Ja => ja::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Zh => zh::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Ko => ko::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Ru => ru::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::PtBr => pt::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::De => de::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Cs => cs::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Fr => fr::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Sr => sr::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Tr => tr::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Pl => pl::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::It => it::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Uk => uk::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Vi => vi::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Nl => nl::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Ro => ro::translate(text).or_else(|| catalog::lookup(self, text)),
            Self::Ar => catalog::lookup(self, text),
            Self::Bg => catalog::lookup(self, text),
            Self::Bs => catalog::lookup(self, text),
            Self::Da => catalog::lookup(self, text),
            Self::Fi => catalog::lookup(self, text),
            Self::He => catalog::lookup(self, text),
            Self::Hu => catalog::lookup(self, text),
            Self::Id => catalog::lookup(self, text),
            Self::Ka => catalog::lookup(self, text),
            Self::Nb => catalog::lookup(self, text),
            Self::Sv => catalog::lookup(self, text),
            Self::ZhHant => catalog::lookup(self, text),
        }
    }

    /// A syntax error of the Visual Basic parser, which writes its sentences in English: the
    /// language's own wording, or the sentence as it came.
    pub fn tr_syntax(self, message: &str) -> String {
        match self {
            Self::Es => es_vba::syntax(message).unwrap_or_else(|| message.to_string()),
            _ => message.to_string(),
        }
    }

    /// Translates `template`, then fills in its `{name}` placeholders (see [`fill`]).
    pub fn tr_fill(self, template: &str, values: &[(&str, &str)]) -> String {
        fill(self.tr(template), values)
    }

    pub(crate) fn tr_error(self, message: &str) -> String {
        let message = if message.starts_with("command `") { crate::clean_error(message) } else { message.to_owned() };

        let translated = self.tr(&message);
        let fallback = message.rsplit_once('|').map_or(message.as_str(), |(_, label)| label);

        if translated == fallback { self.tr_message(&message).unwrap_or(message) } else { translated.to_owned() }
    }

    /// A message that carries data (a name, a count, an error), in this language: the English was
    /// built with `format!`, so it is read back against [`MESSAGE_TEMPLATES`] and the catalog's
    /// translation of the matching template is filled in again. `None` when no template matches
    /// or the catalog has no translation for it. A `{label}` or `{summary}` value is text of the interface,
    /// so it is translated too; every other value is shown as it is.
    pub(crate) fn tr_message(self, message: &str) -> Option<String> {
        if self == Self::En {
            return None;
        }
        MESSAGE_TEMPLATES.iter().find_map(|template| {
            let values = unfill(template, message)?;
            let shown = self.translated(template)?;
            let values: Vec<(String, String)> = values
                .into_iter()
                .map(|(name, value)| {
                    let shown = match name {
                        "label" | "summary" => self.tr(value).to_owned(),
                        "asks" | "why" => self.tr_asks(value),
                        _ => value.to_owned(),
                    };
                    (name.to_owned(), shown)
                })
                .collect();
            let values: Vec<(&str, &str)> = values.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
            Some(fill(shown, &values))
        })
    }

    /// The reasons a macro asks before it runs ("came with a workbook you opened", "writes a file",
    /// "runs {command}, which reads a file"), joined as the engine joins them, in this language.
    /// Anything after the reasons (a file path in brackets) is kept as it is; text that is not a
    /// list of reasons comes back unchanged.
    fn tr_asks(self, text: &str) -> String {
        let mut pieces: Vec<String> = Vec::new();
        let mut rest = text;
        while let Some((piece, tail)) = self.ask_piece(rest) {
            pieces.push(piece);
            rest = tail;
            let Some(next) = rest.strip_prefix(", ").or_else(|| rest.strip_prefix(" and ")) else { break };
            if self.ask_piece(next).is_none() {
                break;
            }
            rest = next;
        }
        let Some((last, init)) = pieces.split_last() else { return text.to_owned() };
        let list = if init.is_empty() { last.clone() } else { self.tr_fill("{list} and {last}", &[("list", &init.join(", ")), ("last", last)]) };
        format!("{list}{rest}")
    }

    /// One reason at the start of `text` in this language, and what follows it; `None` when `text`
    /// starts with none the catalog translates.
    fn ask_piece(self, text: &str) -> Option<(String, &str)> {
        for known in ["came with a workbook you opened", "writes a file", "reads a file"] {
            if let Some(tail) = text.strip_prefix(known) {
                return Some((self.translated(known)?.to_owned(), tail));
            }
        }
        let (command, tail) = text.strip_prefix("runs ")?.split_once(", which ")?;
        let what = ["writes a file", "reads a file"].into_iter().find(|w| tail.starts_with(w))?;
        let shown = fill(self.translated("runs {command}, which {what}")?, &[("command", command), ("what", self.translated(what)?)]);
        Some((shown, &tail[what.len()..]))
    }

    /// A worksheet function's description in this language, looked up by the English text of the
    /// function catalog; `None` when untranslated, and the help shows the English.
    pub fn function_description(self, english: &str) -> Option<&'static str> {
        lookup(self.function_help()?.0, english)
    }

    /// A function argument name in this language, given as the catalog spells it without
    /// brackets or index (`number`, `logical_test`).
    pub fn function_argument(self, english: &str) -> Option<&'static str> {
        lookup(self.function_help()?.1, english)
    }

    /// The function help tables (descriptions, argument names) of the languages that have them.
    fn function_help(self) -> Option<(HelpTable, HelpTable)> {
        match self {
            Self::Es => Some((es_functions::DESCRIPTIONS, es_functions::ARGUMENTS)),
            _ => None,
        }
    }
}

/// The English of the messages Celdas builds around data, with the data as `{name}` pieces.
/// [`Language::tr_message`] reads a shown message back against these, so `format!` stays where it
/// is and every language still translates the sentence. A template here needs a row in a catalog
/// to be translated, and must produce the message exactly when filled.
pub(crate) const MESSAGE_TEMPLATES: &[&str] = &[
    "macros (VBA project) could not be read and were dropped: {error}",
    "missing part {part}",
    "skipped {part}: {error}",
    "sheet \"{name}\" has no part; skipped",
    "sheet \"{name}\" could not be read: {error}",
    "PivotTables on sheet \"{name}\" could not be read: {error}",
    "missing picture {target}",
    "chart {target} has no supported plot and was skipped",
    "{n} items in this file were handled differently. First: {first}",
    "All done. We made {n} replacements.",
    "Current value must be a whole number from 0 to {max}.",
    "Current value must be between {min} and {max}.",
    "Do you want to delete macro “{name}”?",
    "Do you want to delete script “{name}”?",
    "Run macro '{name}'? It came with a workbook you opened.",
    "Run macro '{name}'? It {asks}.",
    "Run VBA macro '{name}'? It can change this workbook and read and write files on this computer.",
    "Turn on the macros of '{name}' that run on their own? They can change this workbook and read and write files on this computer.",
    "Run {command} from '{name}'? It {why}.",
    "{what}. Overwrite them, or move the data out of the way?",
    "Ranges that stay editable when the sheet is protected:\n{summary}",
    "'{file}' is protected.",
    "The model was saved to {range}.",
    "This workbook asks to open the address below. Links can lead to harmful sites or start other programs: open it only if you trust the workbook.\n\n{url}",
    "The parameters aren't valid JSON: {error}",
    "The picture on the clipboard can't be pasted: {error}",
    "The question was about “{book}”, which is no longer the active workbook, so nothing was done.",
    "{label} must be a whole number from 0 to {max}.",
];

/// Fills in the `{name}` placeholders of a translated template in one pass, so a value that itself
/// holds `{…}` (a macro or sheet name) is shown as it is and never filled again. A placeholder
/// without a value stays as written.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let value = after.split_once('}').and_then(|(name, tail)| values.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value, tail)));
        match value {
            Some((value, tail)) => {
                out.push_str(value);
                rest = tail;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The values that [`fill`] puts into `template` to give `text`, or `None` when `text` has
/// another shape. A `{name}` of lowercase letters and `_` is a placeholder; any other `{` is
/// text. Each placeholder takes the text up to the first copy of the literal after it (the last
/// one takes the rest), and a match counts only when filling the values back in gives `text`.
pub fn unfill<'a>(template: &'a str, text: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    enum Part<'a> {
        Text(String),
        Value(&'a str),
    }
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        literal.push_str(before);
        match after.split_once('}').filter(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')) {
            Some((name, tail)) => {
                parts.push(Part::Text(std::mem::take(&mut literal)));
                parts.push(Part::Value(name));
                rest = tail;
            }
            None => {
                literal.push('{');
                rest = after;
            }
        }
    }
    literal.push_str(rest);
    parts.push(Part::Text(literal));

    // `parts` alternates text and placeholder, starting and ending with (maybe empty) text.
    let mut values = Vec::new();
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        match part {
            Part::Text(literal) => rest = rest.strip_prefix(literal.as_str())?,
            Part::Value(name) => {
                let Some(Part::Text(next)) = parts.get(i + 1) else { return None };
                let len = if i + 2 == parts.len() { rest.strip_suffix(next.as_str())?.len() } else { rest.find(next.as_str())? };
                values.push((*name, &rest[..len]));
                rest = &rest[len..];
            }
        }
    }
    (rest.is_empty() && fill(template, &values) == text).then_some(values)
}

/// English text and its translation, sorted by the English.
type HelpTable = &'static [(&'static str, &'static str)];

/// The translation of `english` in a help table (binary search, so the table must stay sorted).
fn lookup(table: HelpTable, english: &str) -> Option<&'static str> {
    let i = table.binary_search_by(|(key, _)| (*key).cmp(english)).ok()?;
    table.get(i).map(|(_, translated)| *translated)
}

/// Deserializes a saved language leniently: an unknown or malformed value (a language removed in a
/// later version, a hand-edited `ui.json`) reads as English instead of failing the whole `UiState`,
/// which would reset every other preference with it.
pub fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Language, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Code(String),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Raw::deserialize(d)? {
        Raw::Code(code) => Language::parse(&code).unwrap_or_default(),
        Raw::Other(_) => Language::default(),
    })
}

/// The language a saved `ui.json` asks for, if it names a supported one. The desktop app uses it
/// to tell "saved English" from "nothing usable saved" (first run, an older file, an unknown
/// value), which starts from [`Language::system`] instead.
pub fn saved_language(ui_json: &serde_json::Value) -> Option<Language> {
    ui_json.get("language").and_then(serde_json::Value::as_str).and_then(Language::parse)
}

/// egui context-data key holding the language of the frame being drawn. Widgets that only get a
/// `Ui` (not the app) read it to translate their labels; [`set_current`] writes it once per frame.
fn lang_key() -> egui::Id {
    egui::Id::unique("celdas.language")
}

/// The language the current frame is drawing in. `En` when unset.
pub fn current(ctx: &egui::Context) -> Language {
    ctx.data(|d| d.get_temp(lang_key())).unwrap_or_default()
}

/// Translates `text` for the language of the frame `ui` is drawing (English when untranslated).
pub(crate) fn ui_tr<'a>(ui: &egui::Ui, text: &'a str) -> &'a str {
    current(ui.ctx()).tr(text)
}

/// Translates `template` for the language of the frame `ui` is drawing and fills its `{name}` placeholders.
pub(crate) fn ui_fill(ui: &egui::Ui, template: &str, values: &[(&str, &str)]) -> String {
    current(ui.ctx()).tr_fill(template, values)
}

/// Sets the language for the current frame; call once per frame before anything is drawn.
pub fn set_current(ctx: &egui::Context, language: Language) {
    ctx.data_mut(|d| d.insert_temp(lang_key(), language));
}

/// `name` lowercased with the Latin accents that occur in language names folded away, so a
/// byte-wise sort reads alphabetically. Other scripts are left as they are.
fn name_sort_key(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ē' | 'ě' | 'ę' | 'ế' | 'ệ' => 'e',
            'ì'..='ï' | 'ī' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ő' => 'o',
            'ś' | 'š' => 's',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shipped catalog names Celdas's own Diagram and Decorative Text features, and
    /// Diagram never repeats that catalog's chart word (both sit on the Insert tab).
    #[test]
    fn every_catalog_has_distinct_diagram_and_decorative_text() {
        for language in Language::ALL.into_iter().filter(|l| *l != Language::En) {
            let code = language.code();
            let diagram = language.translated("Diagram");
            assert!(diagram.is_some(), "{code}: Diagram");
            assert!(language.translated("Decorative Text").is_some(), "{code}: Decorative Text");
            for chart in ["Chart", "Charts"] {
                if let Some(chart_text) = language.translated(chart) {
                    assert_ne!(diagram, Some(chart_text), "{code}: Diagram equals {chart}");
                }
            }
        }
    }

    /// Ukrainian Chart uses the shared nodalia-i18n term, which is not the Diagram word.
    #[test]
    fn ukrainian_chart_uses_the_shared_term() {
        assert_eq!(Language::Uk.translated("Chart"), Some("Діаграма"));
        assert_eq!(Language::Uk.translated("Insert Chart"), Some("Вставити діаграму"));
        assert_eq!(Language::Uk.translated("Diagram"), Some("Схема"));
    }

    /// Help tables are sorted and unique: lookups binary-search them.
    #[test]
    fn function_help_tables_are_sorted_and_unique() {
        for language in Language::ALL {
            let Some((description_table, argument_table)) = language.function_help() else { continue };
            for table in [description_table, argument_table] {
                assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0), "{language:?} function help is not sorted and unique");
                for (english, translated) in table {
                    assert!(!translated.is_empty(), "{language:?}: empty translation of {english:?}");
                }
            }
        }
    }

    #[test]
    fn the_messages_of_opening_a_macro_workbook_speak_spanish() {
        let es = Language::Es;
        assert_eq!(es.tr_error("macros (VBA project) were kept"), "se conservaron las macros (proyecto VBA)");
        assert_eq!(
            es.tr_error("macros (VBA project) could not be read and were dropped: boom"),
            "no se pudieron leer las macros (proyecto VBA) y se descartaron: boom"
        );
        assert_eq!(es.tr("What this means"), "Qué significa");
        assert!(
            es.tr("This workbook contains VBA macros. Celdas asks before it runs them from Macros, and keeps them when you save as .xlsm.")
                .starts_with("Este libro contiene macros")
        );
    }

    #[test]
    fn the_macro_notices_are_translated_in_every_language() {
        let notices = [
            "macros (VBA project) were kept",
            "macros (VBA project) reference a missing part and were dropped",
            "macros (VBA project) could not be read and were dropped: {error}",
            "This workbook contains VBA macros. Celdas asks before it runs them from Macros, and keeps them when you save as .xlsm.",
            "This workbook's VBA macros could not be loaded and were dropped, so they will not be in the saved file. Keep the original file.",
            "What this means",
            "Run VBA macro '{name}'? It can change this workbook and read and write files on this computer.",
            "Turn on the macros of '{name}' that run on their own? They can change this workbook and read and write files on this computer.",
            "Run this line? It can call the macros of this workbook, which can change it and read and write files on this computer.",
            "Run macro '{name}'? It {asks}.",
            "Run {command} from '{name}'? It {why}.",
            "{list} and {last}",
            "came with a workbook you opened",
            "writes a file",
            "reads a file",
            "runs {command}, which {what}",
            "{n} items in this file were handled differently. First: {first}",
            "links to external workbooks were kept; they are not followed or refreshed",
        ];
        for language in Language::ALL {
            if language == Language::En {
                continue;
            }
            for notice in notices {
                let shown = language.tr(notice);
                assert_ne!(shown, notice, "{language:?} leaves {notice:?} in English");
                for placeholder in ["{error}", "{n}", "{first}", "{name}", "{asks}", "{why}", "{command}", "{what}", "{list}", "{last}"] {
                    assert_eq!(notice.contains(placeholder), shown.contains(placeholder), "{language:?} loses {placeholder} in {notice:?}");
                }
            }
        }
    }

    /// What the person is asked before a macro runs, in every language: each reason, alone and
    /// joined, and the sentence around them.
    #[test]
    fn the_questions_before_a_macro_runs_are_translated_in_every_language() {
        let questions = [
            "Run macro 'M'? It came with a workbook you opened.",
            "Run macro 'M'? It writes a file.",
            "Run macro 'M'? It came with a workbook you opened and runs data.getData, which reads a file.",
            "Run macro 'M'? It reads a file and runs file.exportPdf, which writes a file.",
            "Run VBA macro 'M'? It can change this workbook and read and write files on this computer.",
            "Turn on the macros of 'M' that run on their own? They can change this workbook and read and write files on this computer.",
            "Run Button1 from 'M'? It writes a file (/tmp/a b.csv).",
        ];
        for language in Language::ALL {
            if language == Language::En {
                continue;
            }
            for question in questions {
                let shown = language.tr_error(question);
                assert!(shown.contains("M"), "{language:?} loses the name in {question:?}: {shown:?}");
                assert!(
                    !shown.contains("writes a file")
                        && !shown.contains("reads a file")
                        && !shown.contains("came with")
                        && !shown.contains("Run ")
                        && !shown.contains("Turn on"),
                    "{language:?} leaves {question:?} partly in English: {shown:?}"
                );
            }
            assert!(language.tr_error(questions[6]).contains("/tmp/a b.csv"), "{language:?} drops the path");
            let line = "Run this line? It can call the macros of this workbook, which can change it and read and write files on this computer.";
            assert_ne!(language.tr_error(line), line, "{language:?}");
        }
        let es = Language::Es;
        assert_eq!(
            es.tr_error("Run macro 'M'? It came with a workbook you opened and runs data.getData, which reads a file."),
            "¿Ejecutar la macro «M»? Esta macro vino con un libro que has abierto y ejecuta data.getData, que lee un archivo."
        );
        assert_eq!(es.tr_error("Run macro 'M'? It came with a workbook you opened."), "¿Ejecutar la macro «M»? Venía con un libro que has abierto.");
    }

    #[test]
    fn the_macro_editor_and_the_dialogs_speak_spanish() {
        let es = Language::Es;
        assert_eq!(es.tr("Stop debugging"), "Detener la depuración");
        assert_eq!(es.tr("Find what:"), "Buscar:");
        assert_eq!(es.tr_fill("Step {path} · {title}", &[("path", "1.2"), ("title", "Sort")]), "Paso 1.2 · Sort");
        assert_eq!(Language::En.tr_fill("Step {path} · {title}", &[("path", "1"), ("title", "Sort")]), "Step 1 · Sort");
    }

    #[test]
    fn untranslated_text_falls_back_to_english() {
        let label = |key: &'static str| key.rsplit_once('|').map_or(key, |(_, label)| label);
        for (english, _) in ja::CORE {
            assert_eq!(Language::En.tr(english), label(english));
        }
        for language in Language::ALL {
            assert_eq!(language.tr("Sheet1!A1"), "Sheet1!A1");
            assert_eq!(language.tr("Not in any catalog|Untranslated"), "Untranslated");
        }
        // A `context|label` key shows only its label in English.
        assert_eq!(Language::En.tr("Page Layout|Orientation"), "Orientation");
        // Errors drop the `command `id`:` prefix before translating; an untranslated one stays whole.
        assert_eq!(Language::PtBr.tr_error("command `chart`: Select a chart first."), Language::PtBr.tr("Select a chart first."));
        assert_eq!(Language::PtBr.tr_error("Sheet|Unknown failure"), "Sheet|Unknown failure");
        assert_eq!(Language::PtBr.tr_error("Printer Office: permission denied"), "Printer Office: permission denied");
        assert_eq!(Language::parse("xx"), None);
    }

    /// A catalog whose translations slip onto their neighbours' keys still covers every key, so
    /// check the shape of each translation against its English: placeholders survive, and a
    /// one-line label (a menu item, a tooltip) doesn't turn into a two-line ribbon label.
    #[test]
    fn translations_keep_the_shape_of_their_english() {
        let placeholders =
            |s: &str| s.split('{').skip(1).filter_map(|rest| rest.split_once('}').map(|(name, _)| name.to_string())).collect::<Vec<_>>();
        for language in Language::ALL {
            for (english, _) in ja::CORE {
                let label = english.rsplit_once('|').map_or(*english, |(_, label)| label);
                let text = language.tr(english);
                assert_eq!(placeholders(text), placeholders(label), "{language:?}: {english:?} => {text:?}");
                // Big ribbon buttons whose English fits on one line may still need two.
                if !label.contains('\n') && !["AutoSum", "PivotTable"].contains(english) {
                    assert!(!text.contains('\n'), "{language:?}: one-line {english:?} => {text:?}");
                }
            }
        }
    }

    /// The screen-reader names for the formula-bar controls must be translated in every catalog
    /// (no silent English fallback) and stay single-line labels.
    #[test]
    fn accessible_control_names_are_translated_in_every_catalog() {
        for key in ["Name Box", "Cell Editor", "Font Size", "Sheet Name", "Text Box"] {
            for language in Language::ALL {
                let shown = language.tr(key);
                assert!(!shown.contains('\n'), "{}: {key:?} is not a single-line label: {shown:?}", language.code());
                if language != Language::En {
                    assert_ne!(shown, key, "{} falls back to English for {key:?}", language.code());
                }
            }
        }
    }

    #[test]
    fn date_filters_are_translated_in_every_catalog() {
        let labels =
            crate::grid::DATE_FILTERS.into_iter().map(|(_, label)| label).chain(["Date Filters", "(Select All)", "(Select All Search Results)"]);
        for key in labels {
            for language in Language::ALL.into_iter().filter(|l| *l != Language::En) {
                assert_ne!(language.tr(key), key, "{} falls back to English for {key:?}", language.code());
            }
        }
        // Month names and the tree's buttons: a month may read the same as in English.
        for key in crate::grid::MONTH_KEYS.into_iter().chain(["Expand {name}", "Collapse {name}"]) {
            for language in Language::ALL.into_iter().filter(|l| *l != Language::En) {
                assert!(language.translated(key).is_some(), "{}: no row for {key:?}", language.code());
            }
        }
    }

    #[test]
    fn value_filters_are_translated_in_every_catalog() {
        let keys = [
            "Text Filters",
            "Number Filters",
            "Equals…",
            "Does Not Equal…",
            "Begins With…",
            "Ends With…",
            "Contains…",
            "Does Not Contain…",
            "Custom Filter…",
            "Greater Than…",
            "Greater Than Or Equal To…",
            "Less Than…",
            "Less Than Or Equal To…",
            "Between…",
            "Before…",
            "After…",
            "Top 10…",
            "Above Average",
            "Below Average",
            "Custom AutoFilter",
            "Top 10 AutoFilter",
            "Show rows where:",
            "Use ? for any one character and * for any run of characters.",
            "equals",
            "does not equal",
            "is greater than",
            "is greater than or equal to",
            "is less than",
            "is less than or equal to",
            "is after",
            "is after or equal to",
            "is before",
            "is before or equal to",
            "begins with",
            "does not begin with",
            "ends with",
            "does not end with",
            "contains",
            "does not contain",
            "And",
            "Or",
            "Show",
            "Top",
            "Bottom",
            "Items",
            "Percent",
        ];
        // A word may read the same as in English, so only the row is asked for.
        let missing: Vec<String> = keys
            .into_iter()
            .filter_map(|key| {
                let codes: Vec<&str> =
                    Language::ALL.into_iter().filter(|l| *l != Language::En && l.translated(key).is_none()).map(|l| l.code()).collect();
                (!codes.is_empty()).then(|| format!("{key:?}: {}", codes.join(" ")))
            })
            .collect();
        assert!(missing.is_empty(), "no row for:\n{}", missing.join("\n"));
    }

    /// The Custom Sort dialog's own strings have a row in every catalog (no silent English
    /// fallback), keep the `{letters}` placeholder, and read as plain English in English.
    #[test]
    fn custom_sort_strings_are_translated_in_every_catalog() {
        let keys = [
            "Sort by",
            "Then by",
            "My list has headers",
            "Cell Values",
            "Cell Color",
            "Font Color",
            "A to Z",
            "Z to A",
            "Add Level",
            "Delete Level",
            "Copy Level",
            "Move Up",
            "Move Down",
            "Order",
            "Sort On",
            "Sort|Column",
            "Column {letters}",
            "Smallest to Largest",
            "Largest to Smallest",
            "Close the Sort dialog before switching or changing worksheets.",
            "Return to the original worksheet to sort, or cancel.",
        ];
        for key in keys {
            let english = key.rsplit_once('|').map_or(key, |(_, label)| label);
            assert_eq!(Language::En.tr(key), english);
            for language in Language::ALL.into_iter().filter(|l| *l != Language::En) {
                let code = language.code();
                let shown = language.translated(key).unwrap_or_else(|| panic!("{code}: no row for {key:?}"));
                assert!(!shown.trim().is_empty() && !shown.contains('|'), "{code}: bad translation of {key:?}: {shown:?}");
                assert_eq!(shown.contains("{letters}"), key.contains("{letters}"), "{code}: placeholder of {key:?}: {shown:?}");
            }
        }
    }

    #[test]
    fn fill_puts_each_value_in_once() {
        // A value holding a placeholder (a macro named `{steps}`) is shown as it is.
        assert_eq!(fill("Ran macro “{name}” ({steps} steps)", &[("name", "{steps}"), ("steps", "3")]), "Ran macro “{steps}” (3 steps)");
        assert_eq!(fill("{a} and {b}, {a}", &[("a", "1")]), "1 and {b}, 1", "a placeholder without a value stays");
        assert_eq!(fill("{ unclosed", &[("unclosed", "x")]), "{ unclosed");
        assert_eq!(fill("50% {}", &[]), "50% {}");
        assert_eq!(Language::En.tr_fill("Sheets: {sheets}", &[("sheets", "Sheet1, Sheet2")]), "Sheets: Sheet1, Sheet2");
    }

    #[test]
    fn unfill_reads_back_what_fill_put_in() {
        assert_eq!(unfill("Expected '{expected}', got '{got}'", "Expected '}', got 'EOF'"), Some(vec![("expected", "}"), ("got", "EOF")]));
        assert_eq!(
            unfill("Mismatch: \\begin{{begin}} matched by \\end{{end}}", "Mismatch: \\begin{a} matched by \\end{b}"),
            Some(vec![("begin", "a"), ("end", "b")])
        );
        assert_eq!(unfill("{command} valid only here", "\\hline valid only here"), Some(vec![("command", "\\hline")]));
        assert_eq!(unfill("Undefined control sequence: {name}", "Undefined control sequence: \\foo"), Some(vec![("name", "\\foo")]));
        assert_eq!(unfill("Double superscript", "Double superscript"), Some(vec![]));
        // The last placeholder runs to the closing literal, so a longer message is read whole.
        assert_eq!(unfill("Invalid type '{type}'", "Invalid type 'a' after 'b'"), Some(vec![("type", "a' after 'b")]));
        assert_eq!(unfill("Expected '{expected}', got '{got}'", "Expected } here"), None);
        assert_eq!(unfill("Expected '{expected}'", "Expected 'x' later"), None);
        assert_eq!(unfill("Mismatched {command}", "Mismatch: x"), None);
    }

    /// The templates the UI translates first and fills in after (status bar, toasts, dialog
    /// notes and titles) keep their placeholders in every catalog, so no value goes missing.
    #[test]
    fn filled_in_templates_keep_their_placeholders() {
        let placeholders = |s: &str| {
            let mut names = s.split('{').skip(1).filter_map(|rest| rest.split_once('}').map(|(name, _)| name.to_string())).collect::<Vec<_>>();
            names.sort();
            names
        };
        for template in [
            "Circular References: {cell}",
            "Goal Seeking found a solution: {value}",
            "Width: {chars} ({pixels} pixels)",
            "Height: {points} ({pixels} pixels)",
            "Picture: {alt}",
            "Sheets: {sheets}",
            "Hidden: {sheets}",
            "Format Control: {name}",
            "Error at character {position}: {message}",
            "Saved macro “{name}” ({steps} step)",
            "Saved macro “{name}” ({steps} steps)",
            "without {key}: another macro took it while recording",
            "Macro “{name}” stopped: {message}",
            "Ran macro “{name}” ({steps} step)",
            "Ran macro “{name}” ({steps} steps)",
        ] {
            for language in Language::ALL {
                let text = language.tr(template);
                assert_eq!(placeholders(text), placeholders(template), "{}: {template:?} => {text:?}", language.code());
                assert!(!text.contains('\n'), "{}: {template:?} => {text:?}", language.code());
            }
        }
    }

    #[test]
    fn translations_never_show_the_context_prefix() {
        // `tr` returns a found translation as it is, so a catalog that keeps `context|` in its
        // value shows it on screen (File › Options read "Options|Général" in French).
        let keys = ja::CORE.iter().map(|(english, _)| *english).chain(["Options|General", "Options|Save", "Sheet Options|View"]);
        for english in keys {
            for language in Language::ALL {
                let shown = language.tr(english);
                assert!(!shown.contains('|'), "{} shows a context prefix for {english}: {shown}", language.code());
            }
        }
    }

    #[test]
    fn unknown_saved_language_keeps_the_other_preferences() {
        let ui: crate::UiState = serde_json::from_str(r#"{"dark": true, "language": "xx"}"#).unwrap();
        assert!(ui.dark);
        assert_eq!(ui.language, Language::En);
        let ui: crate::UiState = serde_json::from_str(r#"{"dark": true, "language": 7}"#).unwrap();
        assert!(ui.dark);
        let ui: crate::UiState = serde_json::from_str(r#"{"language": "ja"}"#).unwrap();
        assert_eq!(ui.language, Language::Ja);
        assert_eq!(crate::UiState::default().language, Language::En, "the default never reads the host locale");
        assert_eq!(saved_language(&serde_json::json!({"language": "ja"})), Some(Language::Ja));
        assert_eq!(saved_language(&serde_json::json!({"language": "xx"})), None);
        assert_eq!(saved_language(&serde_json::json!({})), None);
    }

    #[test]
    fn tags_reduce_to_supported_languages() {
        assert_eq!(Language::from_tag("ja-JP"), Some(Language::Ja));
        assert_eq!(Language::from_tag("en_US"), Some(Language::En));
        assert_eq!(Language::from_tag("es_MX"), Some(Language::Es));
        assert_eq!(Language::from_tag("el-GR"), Some(Language::El));
        assert_eq!(Language::from_tag("el_GR.UTF-8"), Some(Language::El));
        assert_eq!(Language::parse("el"), Some(Language::El));
        assert_eq!(Language::from_tag("zh-Hans-CN"), Some(Language::Zh));
        assert_eq!(Language::from_tag("ko-KR"), Some(Language::Ko));
        assert_eq!(Language::from_tag("RU_ru"), Some(Language::Ru));
        assert_eq!(Language::from_tag("de-DE"), Some(Language::De));
        assert_eq!(Language::from_tag("de_AT"), Some(Language::De));
    }

    #[test]
    fn tags_reduce_to_supported_languages_with_locale_suffixes() {
        assert_eq!(Language::from_tag("de-CH"), Some(Language::De));
        assert_eq!(Language::from_tag("pt-BR"), Some(Language::PtBr));
        assert_eq!(Language::parse("pt"), Some(Language::PtBr));
        assert_eq!(Language::parse("pt-br"), Some(Language::PtBr));
        assert_eq!(Language::from_tag("cs-CZ"), Some(Language::Cs));
        assert_eq!(Language::from_tag("cs_CZ.UTF-8"), Some(Language::Cs));
        assert_eq!(Language::parse("cs"), Some(Language::Cs));
        assert_eq!(Language::from_tag("fr-FR"), Some(Language::Fr));
        assert_eq!(Language::from_tag("fr_CA"), Some(Language::Fr));
        assert_eq!(Language::parse("fr"), Some(Language::Fr));
        assert_eq!(Language::from_tag("sr-Latn-RS"), Some(Language::Sr));
    }

    #[test]
    fn tags_reduce_to_other_supported_languages() {
        assert_eq!(Language::from_tag("sr-RS"), Some(Language::Sr));
        assert_eq!(Language::parse("sr"), Some(Language::Sr));
        assert_eq!(Language::from_tag("tr-TR"), Some(Language::Tr));
        assert_eq!(Language::from_tag("tr_TR.UTF-8"), Some(Language::Tr));
        assert_eq!(Language::parse("tr"), Some(Language::Tr));
        assert_eq!(Language::from_tag("pl-PL"), Some(Language::Pl));
        assert_eq!(Language::from_tag("pl_PL.UTF-8"), Some(Language::Pl));
        assert_eq!(Language::parse("pl"), Some(Language::Pl));
        assert_eq!(Language::from_tag("it-IT"), Some(Language::It));
        assert_eq!(Language::from_tag("it_CH.UTF-8"), Some(Language::It));
        assert_eq!(Language::parse("it"), Some(Language::It));
    }

    #[test]
    fn tags_reduce_to_remaining_supported_languages() {
        assert_eq!(Language::from_tag("uk-XX"), Some(Language::Uk));
        assert_eq!(Language::parse("uk"), Some(Language::Uk));
        assert_eq!(Language::from_tag("vi-VN"), Some(Language::Vi));
        assert_eq!(Language::parse("vi"), Some(Language::Vi));
        assert_eq!(Language::from_tag("nl-NL"), Some(Language::Nl));
        assert_eq!(Language::from_tag("nl_BE"), Some(Language::Nl));
        assert_eq!(Language::parse("nl"), Some(Language::Nl));
        assert_eq!(Language::from_tag("ro-RO"), Some(Language::Ro));
        assert_eq!(Language::from_tag("ro_MD.UTF-8"), Some(Language::Ro));
        assert_eq!(Language::parse("ro"), Some(Language::Ro));
    }
    #[test]
    fn an_unset_language_preference_is_english_until_the_app_applies_the_system_one() {
        // Deserializing never reads the host locale (tests stay deterministic); the desktop app
        // applies `Language::system()` itself when `ui.json` names no usable language.
        let restored: crate::UiState = serde_json::from_str("{}").unwrap();
        assert_eq!(restored.language, Language::En);
        assert_eq!(saved_language(&serde_json::json!({"language": "zh"})), Some(Language::Zh));
    }

    #[test]
    fn language_commands_switch_and_persist() {
        let mut app = crate::SheetApp::new(celdas_engine::Session::default(), Default::default());
        for language in Language::ALL {
            app.run("app.language.set", serde_json::json!({"language": language.code()})).unwrap();
            assert_eq!(app.ui.language, language);
            let restored: crate::UiState = serde_json::from_str(&serde_json::to_string(&app.ui).unwrap()).unwrap();
            assert_eq!(restored.language, language);
        }
        app.run("app.language.set", serde_json::json!({"code": "ja"})).unwrap();
        assert_eq!(app.ui.language, Language::Ja, "`code` is an alias for `language`");
        assert!(app.run("app.language.set", serde_json::json!({})).is_err(), "no language is an error, not a dialog");
        let unknown = app.run("app.language.set", serde_json::json!({"language": "xx"})).unwrap_err().to_string();
        for l in Language::ALL {
            assert!(unknown.contains(&format!("\"{}\"", l.code())), "the error lists {:?}: {unknown}", l.code());
        }
        app.run("app.language.english", serde_json::json!({})).unwrap();
        assert_eq!(app.ui.language, Language::En);
        for l in Language::ALL {
            assert_eq!(Language::parse(l.code()), Some(l));
        }
    }

    #[test]
    fn picker_lists_english_first_then_names_alphabetically() {
        let order = Language::for_picker();
        assert_eq!(order.first(), Some(&Language::En));
        assert_eq!(order.len(), Language::ALL.len());
        let keys: Vec<String> = order[1..].iter().map(|l| name_sort_key(l.name())).collect();
        assert!(keys.windows(2).all(|w| w[0] <= w[1]), "{keys:?}");
        assert_eq!(name_sort_key("Čeština"), "cestina");
    }
}
