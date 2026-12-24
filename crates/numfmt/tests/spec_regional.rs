// Black-box specification tests for how number formats follow a region, locale tags and
// calendar prefixes. Public API only. Spec: provenance/specs/celdas/numfmt.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::borrow::Cow;

use celdas_core::date::DateSystem;
use celdas_core::region::{self, Region};
use celdas_core::{CellError, Value};
use celdas_numfmt::{NumberFormat, code_from_local, format_value, text_function, text_function_local};

const D00: DateSystem = DateSystem::D1900;
/// Friday 25 September 2026, 18:00.
const WHEN: f64 = 46_290.75;

fn show_in(tag: &str, code: &str, v: f64) -> String {
    region::with(region::lookup(tag), || format_value(&Value::Number(v), &NumberFormat::parse(code), D00).text)
}

fn table(rows: &[(&str, &str, f64, &str)]) {
    let failures: Vec<String> = rows
        .iter()
        .filter_map(|&(tag, code, v, want)| {
            let got = show_in(tag, code, v);
            (got != want).then(|| format!("{tag} {code:?} of {v}: got {got:?}, want {want:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Canonical codes (US separators and English date letters) display with the region's symbols.
#[test]
fn separators_and_grouping_follow_the_region() {
    table(&[
        ("es-ES", "#,##0.00", 1_234_567.891, "1.234.567,89"),
        ("es-ES", "General", -1234.5, "-1234,5"),
        ("es-ES", "0.00", 5.0, "5,00"),
        ("es-ES", "\"a.b,c\" 0.0", 5.0, "a.b,c 5,0"),
        ("fr-FR", "#,##0.00", 1_234_567.5, "1\u{a0}234\u{a0}567,50"),
        ("de-CH", "#,##0.0", 1234.5, "1'234.5"),
        ("en-IN", "#,##0.0", 12_345_678.5, "1,23,45,678.5"),
        ("es-ES", "0.00E+00", 12_345.0, "1,23E+04"),
        ("es-ES", "h:mm", 0.5, "12:00"),
    ]);
}

#[test]
fn date_names_and_system_formats_follow_the_region() {
    table(&[
        ("es-ES", "m/d/yyyy", WHEN, "25/09/2026"),
        ("es-ES", "m/d/yyyy h:mm", WHEN, "25/09/2026 18:00"),
        ("es-ES", "m/d/yy h:mm", WHEN, "25/09/2026 18:00"),
        ("es-ES", "d-mmm-yy", WHEN, "25-sep-26"),
        ("es-ES", "[$-F800]dddd, mmmm dd, yyyy", WHEN, "viernes, 25 de septiembre de 2026"),
        ("es-ES", "[$-x-sysdate]dddd", WHEN, "viernes, 25 de septiembre de 2026"),
        ("es-ES", "[$-F400]h:mm:ss AM/PM", WHEN, "18:00:00"),
        ("es-ES", "h:mm AM/PM", 0.75, "6:00 p. m."),
        ("de-DE", "dd/mm/yyyy", 46_290.0, "25.09.2026"),
        ("pl-PL", "d mmmm", 46_290.0, "25 września"),
        ("pl-PL", "mmmm yyyy", 46_290.0, "wrzesień 2026"),
        ("ja-JP", "m/d/yyyy", 46_290.0, "2026/9/25"),
        ("ja-JP", "[$-F800]x", 46_290.0, "2026年9月25日"),
        ("ja-JP", "dddd mmmm", 46_290.0, "金曜日 9月"),
        // en-US shows system codes as spelled.
        ("en-US", "m/d/yyyy", WHEN, "9/25/2026"),
        ("en-US", "[$-F800]dddd, mmmm dd, yyyy", WHEN, "Friday, September 25, 2026"),
    ]);
}

#[test]
fn a_locale_tag_in_the_code_wins_over_the_region() {
    table(&[
        ("es-ES", "[$-409]mmmm d", WHEN, "September 25"),
        ("en-US", "[$-C0A]d mmmm", WHEN, "25 septiembre"),
        ("en-US", "[$-40C]d mmmm yyyy", 45_000.0, "15 mars 2023"),
        ("en-US", "[$-en-GB]dd mmmm", 45_000.0, "15 March"),
        ("en-US", "[$-zzzz]mmmm", 45_000.0, "March"),
    ]);
}

#[test]
fn localized_codes_translate_to_canonical_ones() {
    for (tag, local, canonical) in [
        ("es-ES", "#.##0,00", "#,##0.00"),
        ("es-ES", "0,000", "0.000"),
        ("es-ES", "dd/mm/aaaa", "dd/mm/yyyy"),
        ("es-ES", "Estándar", "General"),
        ("de-DE", "TT.MM.JJJJ", "dd.MM.yyyy"),
        ("de-DE", "Standard", "General"),
        ("fr-FR", "jj/mm/aaaa", "dd/mm/yyyy"),
        ("fr-FR", "# ##0,00", "#,##0.00"),
        ("de-CH", "#'##0.00", "#,##0.00"),
        ("ru-RU", "ДД.ММ.ГГГГ", "dd.mm.yyyy"),
    ] {
        assert_eq!(code_from_local(local, region::lookup(tag)), canonical, "{tag} {local}");
    }
}

#[test]
fn canonical_codes_are_left_alone() {
    let codes = ["General", "0", "0.00", "#,##0", "#,##0.00", "0%", "0.00E+00", "# ?/?", "m/d/yyyy", "d-mmm-yy", "h:mm AM/PM", "[$-409]d mmmm", "@"];
    for r in region::all() {
        let r: &Region = r;
        for code in codes {
            let once = code_from_local(code, r);
            assert_eq!(code_from_local(&once, region::default_region()), once);
        }
    }
    let en = region::lookup("en-US");
    for code in codes.into_iter().chain(["dd/mm/aaaa", "#.##0,00"]) {
        assert!(matches!(code_from_local(code, en), Cow::Borrowed(c) if c == code), "{code}");
    }
    let long = "0,".repeat(200);
    assert_eq!(code_from_local(&long, region::lookup("es-ES")), long.as_str());
}

#[test]
fn text_function_reads_codes_in_the_current_region() {
    region::with(region::lookup("es-ES"), || {
        assert_eq!(text_function_local(&Value::Number(1234.5), "#.##0,00", D00).as_deref(), Ok("1.234,50"));
        assert_eq!(text_function(&Value::Number(1234.5), "#,##0.00", D00).as_deref(), Ok("1.234,50"));
        assert_eq!(text_function_local(&Value::Number(WHEN), "dd/mm/aaaa", D00).as_deref(), Ok("25/09/2026"));
        assert_eq!(text_function_local(&Value::Error(CellError::Ref), "0", D00), Err(CellError::Ref));
        // Text that is a number in the region is read as one.
        assert_eq!(text_function_local(&Value::text("1,5"), "0,00", D00).as_deref(), Ok("1,50"));
    });
    assert_eq!(text_function_local(&Value::Number(1234.5), "#,##0.00", D00).as_deref(), Ok("1,234.50"));
}

/// `B1` is the Gregorian calendar, `B2` the Hijri (tabular Islamic) one.
#[test]
fn calendar_prefixes() {
    let show = |code: &str, v: f64| format_value(&Value::Number(v), &NumberFormat::parse(code), D00).text;
    assert_eq!(show("B1yyyy-mm-dd", 46_314.0), "2026-10-19");
    assert_eq!(show("B1B1yyyy", 46_314.0), "2026");
    assert_eq!(show("B2dd/mm/yyyy", 46_314.0), "08/05/1448");
    assert_eq!(show("b2yyyy", 46_314.0), "1448");
    assert_eq!(show("B2dd/mm/yyyy", 36_892.0), "06/10/1421");
    assert_eq!(show("B2dd/mm/yyyy", 61.0), "29/10/1317");
    assert_eq!(show("B2dd/mm/yyyy", 2_958_465.0), "03/04/9666");
    assert_eq!(show("B2d mmmm yyyy", 46_314.0), "8 جمادى\u{a0}الأولى 1448");
    assert_eq!(show("B2dddd", 46_314.0), "الإثنين");
    assert_eq!(show("B2ddd", 46_314.0), "الإثنين");
    assert_eq!(show("[Red]B2yyyy", 46_314.0), "1448");
    // Before the calendar's first supported day.
    assert_eq!(show("B2yyyy", 60.0), "########");
    assert_eq!(show("B2yyyy", 0.0), show("B2yyyy", 1.0));
    // A locale tag before the prefix keeps its own calendar.
    assert_eq!(show("[$-409]B2mmmm", 46_314.0), "October");
    // Malformed prefixes make the whole code invalid.
    for bad in ["B1B2yyyy", "yyyy B1", "\\B2yyyy", "B20"] {
        assert_eq!(show(bad, 46_314.0), "46314", "{bad}");
        assert_eq!(text_function(&Value::Number(1.0), bad, D00), Err(CellError::Value), "{bad}");
    }
}
