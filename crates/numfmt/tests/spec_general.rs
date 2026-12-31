// Black-box specification tests for the General format, `TEXT`, "precision as displayed" and the
// questions callers ask about a format. Public API only. Spec: provenance/specs/celdas/numfmt.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::date::DateSystem;
use celdas_core::{Array, CellError, Value};
use celdas_numfmt::{FormatKind, MAX_FORMAT_CODE_CHARS, NumberFormat, format_general_fit, format_value, general_width, text_function};

const D00: DateSystem = DateSystem::D1900;

fn general(n: f64) -> String {
    format_value(&Value::Number(n), &NumberFormat::general(), D00).text
}

fn text(v: f64, code: &str) -> Result<String, CellError> {
    text_function(&Value::Number(v), code, D00)
}

#[test]
fn general_display() {
    for (n, want) in [
        (0.0, "0"),
        (-0.0, "0"),
        (1.0, "1"),
        (-1.0, "-1"),
        (1234.5678, "1234.5678"),
        (0.1 + 0.2, "0.3"),
        (1.0 / 3.0, "0.333333333"),
        (2.0 / 3.0, "0.666666667"),
        (-1.0 / 3.0, "-0.333333333"),
        (123_456.789_012, "123456.789"),
        (12_345_678_901.0, "12345678901"),
        (-12_345_678_901.0, "-12345678901"),
        (99_999_999_999.0, "99999999999"),
        (1e11, "1E+11"),
        (123_456_789_012.0, "1.23457E+11"),
        (-123_456_789_012.0, "-1.23457E+11"),
        (100_000_000_000_001.5, "1E+14"),
        (1e15, "1E+15"),
        (1e21, "1E+21"),
        (1.234_567_890_123_456_8e17, "1.23457E+17"),
        (0.0001, "0.0001"),
        (-0.000_012_345, "-0.000012345"),
        (0.000_012_345_678_9, "1.23457E-05"),
        (1e-9, "0.000000001"),
        (1.5e-9, "1.5E-09"),
        (1e-10, "1E-10"),
        (f64::MAX, "1.7977E+308"),
        (f64::MIN_POSITIVE, "2.2251E-308"),
    ] {
        assert_eq!(general(n), want, "{n:e}");
    }
}

#[test]
fn general_width_is_eleven_digits_without_the_sign() {
    assert_eq!(general_width(0.0), 11);
    assert_eq!(general_width(5.0), 11);
    assert_eq!(general_width(-5.0), 12);
}

#[test]
fn general_narrowed_to_a_column() {
    for (n, width, want) in [
        (1234.5678, 11, Some("1234.5678")),
        (1234.5678, 6, Some("1234.6")),
        (1234.5678, 4, Some("1235")),
        (-1234.5678, 6, Some("-1235")),
        (1.0 / 3.0, 6, Some("0.3333")),
        (-1.0 / 3.0, 6, Some("-0.333")),
        (123_456.0, 5, Some("1E+05")),
        (123_456.0, 3, None),
        (-12_345_678_901.0, 6, Some("-1E+10")),
        (-0.000_012_345, 6, Some("-1E-05")),
        (1.0, 0, None),
        (f64::NAN, 11, None),
        (f64::INFINITY, 11, None),
    ] {
        assert_eq!(format_general_fit(n, width).as_deref(), want, "{n} in {width}");
    }
    // A huge width is capped; the result is still the number at 15 digits.
    assert_eq!(format_general_fit(1.0 / 3.0, usize::MAX).as_deref(), Some("0.333333333333333"));
}

#[test]
fn general_fit_never_exceeds_the_width_and_stays_close() {
    let mut x = 0x853c_49e6_748f_ea9b_u64;
    for i in 0..30_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let mantissa = (x % 2_000_000_000_000_000) as f64 / 1e15 - 1.0;
        let n = mantissa * 10f64.powi((i % 50) - 25);
        for width in [1usize, 4, 7, 11, 12, 20] {
            // Callers never ask for more than `general_width` (11 or 12), where precision is checked.
            let Some(s) = format_general_fit(n, width) else { continue };
            assert!(s.chars().count() <= width, "{n:e} {width} {s}");
            let back: f64 = s.parse().unwrap_or_else(|_| panic!("{n:e} {width} {s}"));
            if width == general_width(n) {
                assert!((back - n).abs() <= n.abs() * 1e-4, "{n:e} {width} {s}");
            }
        }
        if n != 0.0 {
            assert!(format_general_fit(n, 11 + usize::from(n < 0.0)).is_some(), "{n:e}");
        }
    }
}

#[test]
fn text_function_on_each_kind_of_value() {
    let code = "0;0;0;\"<\"@\">\"";
    let t = |v: Value, c: &str| text_function(&v, c, D00);
    assert_eq!(text(1234.567, "#,##0.00").as_deref(), Ok("1,234.57"));
    assert_eq!(text(0.5, "h:mm").as_deref(), Ok("12:00"));
    assert_eq!(text(-1.0, "0.0").as_deref(), Ok("-1.0"));
    assert_eq!(text(5.0, "[Red]0*-").as_deref(), Ok("5"), "colour and fill are dropped");
    // Text that reads as a number is formatted as one.
    assert_eq!(t(Value::text("12"), "0.00").as_deref(), Ok("12.00"));
    assert_eq!(t(Value::text("3/4/2026"), "yyyy-mm-dd").as_deref(), Ok("2026-03-04"));
    assert_eq!(t(Value::text("abc"), "0.00").as_deref(), Ok("abc"));
    assert_eq!(t(Value::text("abc"), code).as_deref(), Ok("<abc>"));
    assert_eq!(t(Value::text(""), code).as_deref(), Ok("<>"));
    assert_eq!(t(Value::Bool(true), "0.00").as_deref(), Ok("TRUE"));
    assert_eq!(t(Value::Bool(false), code).as_deref(), Ok("<FALSE>"));
    assert_eq!(t(Value::Empty, "0.00").as_deref(), Ok("0.00"));
    assert_eq!(t(Value::Error(CellError::NA), "0.00"), Err(CellError::NA));
    assert_eq!(t(Value::Number(f64::NAN), "0"), Err(CellError::Num));
    let array = Value::from(Array::new(1, 1, vec![Value::Number(2.0)]).unwrap());
    assert_eq!(t(array, "0.0").as_deref(), Ok("2.0"));
    // An empty code gives an empty string.
    assert_eq!(text(5.0, "").as_deref(), Ok(""));
    // Out of the calendar.
    assert_eq!(text(-1.0, "yyyy"), Err(CellError::Value));
    assert_eq!(text(3_000_000.0, "yyyy"), Err(CellError::Value));
    assert_eq!(text(1e10, "[h]"), Err(CellError::Value));
}

#[test]
fn code_length_limit() {
    assert_eq!(MAX_FORMAT_CODE_CHARS, 255);
    let ok = "0".repeat(255);
    assert_eq!(text(1.0, &ok).map(|s| s.len()), Ok(255));
    let long = "0".repeat(256);
    assert_eq!(text(1.0, &long), Err(CellError::Value));
    let parsed = NumberFormat::parse(&long);
    assert_eq!(parsed.code(), long, "the code is kept");
    assert_eq!(format_value(&Value::Number(1.5), &parsed, D00).text, "1.5", "shown as General");
    // The limit counts characters, not bytes.
    let wide = format!("\"{}\"0", "é".repeat(252));
    assert_eq!(wide.chars().count(), 255);
    assert!(text(1.0, &wide).is_ok());
    // A text result longer than a cell can hold is an error.
    let long_text = "x".repeat(20_000);
    assert_eq!(text_function(&Value::text(long_text), "@@", D00), Err(CellError::Value));
}

#[test]
fn a_parsed_format_knows_its_code() {
    let f = NumberFormat::parse("#,##0.00;[Red]-#,##0.00");
    assert_eq!(f.code(), "#,##0.00;[Red]-#,##0.00");
    assert_eq!(f, f.clone());
    assert_eq!(f, NumberFormat::parse("#,##0.00;[Red]-#,##0.00"));
    assert_ne!(f, NumberFormat::parse("0"));
    assert_eq!(NumberFormat::default(), NumberFormat::general());
    assert_eq!(NumberFormat::general().code(), "General");
    for code in ["", "General", " general ", "GENERAL", "checkbox"] {
        assert!(NumberFormat::parse(code).is_general() || code == "checkbox", "{code:?}");
    }
    assert_eq!(format_value(&Value::Number(1.5), &NumberFormat::parse("checkbox"), D00).text, "1.5");
    for code in ["0", "General", "m/d/yyyy", "é€😀", ""] {
        let (a, b) = (NumberFormat::parse(code), NumberFormat::parse_cached(code));
        assert_eq!(a, b);
        assert_eq!(b.code(), code);
        assert_eq!(NumberFormat::parse_cached(code), b);
    }
    // More distinct codes than any cache holds.
    for i in 0..1_000 {
        let code = format!("0\"{i}\"");
        assert_eq!(format_value(&Value::Number(1.0), &NumberFormat::parse_cached(&code), D00).text, format!("1{i}"));
    }
}

#[test]
fn format_kinds() {
    use FormatKind::{Accounting, Currency, Custom, Date, Fraction, General, Number, Percentage, Scientific, Special, Text, Time};
    for (code, kind) in [
        ("General", General),
        ("", General),
        ("General\" x\"", General),
        ("0", Number),
        ("#,##0.00", Number),
        ("0 \"kg\"", Number),
        ("[Red]0", Number),
        ("[$-409]0", Number),
        ("0;@", Number),
        ("$#,##0", Currency),
        ("\"$\"0", Currency),
        ("\\$0", Currency),
        ("#,##0 €", Currency),
        ("[$€-407]#,##0", Currency),
        ("_(\"$\"* #,##0_)", Accounting),
        ("_(* #,##0_)", Accounting),
        ("m/d/yyyy", Date),
        ("d", Date),
        ("m", Date),
        ("mmm", Date),
        ("yyyy h:mm", Date),
        ("h:mm", Time),
        ("mm:ss", Time),
        ("s", Time),
        ("[h]:mm", Time),
        ("[s]", Time),
        ("A/P", Time),
        ("0%", Percentage),
        ("%", Percentage),
        ("# ?/?", Fraction),
        ("0.00E+00", Scientific),
        ("@", Text),
        ("@;0", Text),
        ("00000", Special),
        ("00000-0000", Special),
        ("[<=9999999]###-####;(###) ###-####", Special),
        ("000-00-0000", Special),
        ("\"x\"", Custom),
        ("$", Custom),
        (";;;", Custom),
    ] {
        assert_eq!(NumberFormat::parse(code).kind(), kind, "{code:?}");
    }
}

#[test]
fn date_percent_and_text_questions() {
    for code in ["m/d/yyyy", "h:mm", "[h]:mm", "mm:ss", "d", "yyyy;0", "[<1]h:mm;yyyy"] {
        assert!(NumberFormat::parse(code).is_date(), "{code}");
    }
    for code in ["General", "0", "@", "\"d\"0", "0.00E+00"] {
        assert!(!NumberFormat::parse(code).is_date(), "{code}");
    }
    for (code, value, shape) in [
        ("m/d/yyyy", 1.5, Some((true, false))),
        ("h:mm", 1.5, Some((false, true))),
        ("mm:ss", 1.5, Some((false, true))),
        ("yyyy h:mm", 1.5, Some((true, true))),
        ("[h]:mm", 1.5, None),
        ("0", 1.5, None),
        ("General", 1.5, None),
        // The section the value falls in decides.
        ("yyyy;h:mm", -1.0, Some((false, true))),
        ("[<1]h:mm;yyyy", 5.0, Some((true, false))),
    ] {
        assert_eq!(NumberFormat::parse(code).date_shape(value), shape, "{code} {value}");
    }
    assert!(NumberFormat::parse("0%").is_percent() && NumberFormat::parse("%").is_percent());
    assert!(!NumberFormat::parse("0").is_percent() && !NumberFormat::parse("0\"%\"").is_percent());
    assert!(NumberFormat::parse("@").is_text());
    assert!(!NumberFormat::parse("0;@").is_text() && !NumberFormat::parse("@;0").is_text());
}

#[test]
fn precision_as_displayed() {
    let third = 1.0 / 3.0;
    for (code, v, want) in [
        ("0", 2.5, 3.0),
        ("0.00", 1.005, 1.01),
        ("0.00", -1.005, -1.01),
        ("0.00%", 0.123_456, 0.1235),
        ("0.0,,", 1_234_567.891, 1_200_000.0),
        ("0.00,", 1_234_567.0, 1_234_570.0),
        ("##0.0E+0", 123_456.789, 120_000.0),
        ("###.00E+0", 98_765.4, 98_800.0),
        ("0.0E+0", -123_456.0, -120_000.0),
        ("0%E+0", third, third),
        ("# ?/?", 0.333_333_3, third),
        ("# ?/8", 0.3, 0.25),
        ("?/?", -third, -third),
        ("[<1]0.00;0", -10.0 / 3.0, -3.0),
        ("0.0;;0.000", -7.0 / 3.0, -2.333),
        ("[>5]0.0", -third, -third),
        (";0", third, 0.0),
        ("0;", -third, -third),
        ("#", -0.2, 0.0),
        // Nothing to round to: dates, text, literals and General keep the value.
        ("General", third, third),
        ("@", third, third),
        ("yyyy", third, third),
        ("[h]:mm", third, third),
        ("\"x\"", third, third),
    ] {
        let got = NumberFormat::parse(code).round_as_displayed(v);
        assert_eq!(got, want, "{code} {v}");
        assert!(got != 0.0 || got.is_sign_positive(), "{code} {v}: negative zero");
    }
    assert!(NumberFormat::parse("0").round_as_displayed(f64::NAN).is_nan());
    assert_eq!(NumberFormat::parse("0").round_as_displayed(f64::INFINITY), f64::INFINITY);
}
