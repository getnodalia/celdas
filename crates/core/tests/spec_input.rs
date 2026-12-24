// Black-box specification tests for what typed text becomes (`celdas_core::parse`) and for the
// region settings it follows (`celdas_core::region`). Public API only.
// Spec: provenance/specs/celdas/core.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::date::{DateSystem, serial_from_ymd};
use celdas_core::parse::{
    Parsed, current_year, number_stored_as_text, parse_canonical_number, parse_entry, parse_entry_number, parse_input, parse_input_in,
    parse_number_text, parse_number_text_in,
};
use celdas_core::region;
use celdas_core::{CellError, Value};

const D00: DateSystem = DateSystem::D1900;

/// What an input should become: a number with the format the cell takes on, or something else.
enum Want {
    Num(f64, Option<&'static str>),
    Text(&'static str),
    Bool(bool),
    Error(CellError),
    Empty,
}
use Want::{Bool, Empty, Error, Num, Text};

fn check(table: &[(&str, Want)], parse: impl Fn(&str) -> Parsed) {
    let mut failures = Vec::new();
    for (input, want) in table {
        let got = parse(input);
        let ok = match want {
            Num(n, format) => matches!(got.value, Value::Number(x) if (x - n).abs() <= 1e-9 * n.abs().max(1.0)) && got.format == *format,
            Text(t) => got.value == Value::text(*t) && got.format.is_none(),
            Bool(b) => got.value == Value::Bool(*b) && got.format.is_none(),
            Error(e) => got.value == Value::Error(*e) && got.format.is_none(),
            Empty => got.value == Value::Empty && got.format.is_none(),
        };
        if !ok {
            failures.push(format!("{input:?} -> {:?} {:?}", got.value, got.format));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn day(y: i64, m: i64, d: i64) -> f64 {
    serial_from_ymd(D00, y, m, d).unwrap()
}

#[test]
fn text_booleans_and_errors() {
    check(
        &[
            ("", Empty),
            (" ", Text(" ")),
            ("hello", Text("hello")),
            ("  padded  ", Text("  padded  ")),
            ("'123", Text("123")),
            ("''x", Text("'x")),
            ("'", Text("")),
            ("TRUE", Bool(true)),
            ("false", Bool(false)),
            ("  True ", Bool(true)),
            ("#N/A", Error(CellError::NA)),
            ("#div/0!", Error(CellError::Div0)),
            (" #REF! ", Error(CellError::Ref)),
            ("#NOPE", Text("#NOPE")),
            ("=1+1", Text("=1+1")),
        ],
        |s| parse_input(s, D00),
    );
}

#[test]
fn numbers_percentages_currency_and_exponents() {
    check(
        &[
            ("0", Num(0.0, None)),
            ("-0", Num(0.0, None)),
            ("42", Num(42.0, None)),
            (" 42 ", Num(42.0, None)),
            ("+5", Num(5.0, None)),
            ("-5", Num(-5.0, None)),
            ("\u{2212}5", Num(-5.0, None)),
            (".5", Num(0.5, None)),
            ("5.", Num(5.0, None)),
            ("3.25", Num(3.25, None)),
            ("99999999999999999999", Num(1e20, None)),
            ("1,234", Num(1234.0, Some("#,##0"))),
            ("1,234,567.5", Num(1_234_567.5, Some("#,##0.00"))),
            ("12%", Num(0.12, Some("0%"))),
            ("-12.5%", Num(-0.125, Some("0.00%"))),
            ("1E5", Num(1e5, Some("0.00E+00"))),
            ("1.5e-3", Num(0.0015, Some("0.00E+00"))),
            ("$5", Num(5.0, Some("\"$\"#,##0"))),
            ("$1,200.50", Num(1200.5, Some("\"$\"#,##0.00"))),
            ("-$5", Num(-5.0, Some("\"$\"#,##0"))),
            ("$-5", Num(-5.0, Some("\"$\"#,##0"))),
            ("(100)", Num(-100.0, None)),
            ("$(5)", Num(-5.0, Some("\"$\"#,##0"))),
            ("(5)%", Num(-0.05, Some("0%"))),
            ("1 3/4", Num(1.75, Some("# ?/?"))),
            ("0 1/2", Num(0.5, Some("# ?/?"))),
            ("-2 1/4", Num(-2.25, Some("# ?/?"))),
        ],
        |s| parse_input(s, D00),
    );
}

#[test]
fn not_numbers() {
    let cases = [
        "1,23",
        "1,2345",
        "12,34.5",
        "$",
        "%",
        "()",
        "-",
        "+",
        ".",
        ",5",
        "$5%",
        "(5",
        "((5))",
        "-(5)",
        "(-5)",
        "5$",
        "€5",
        "1 000",
        "1 1/0",
        "1e400",
        "-1e400",
        "nan",
        "inf",
        "Infinity",
        "0x10",
        "1_000",
        "١٢",
        "１２",
        "1.234,5",
        "12abc",
        "1..2",
        "--1",
        "13/1/2026",
        "1/1/10000",
        "2/29/1901",
        "0/5",
        "1:60",
        "13:00 PM",
        "-1:00",
        "1/2/3/4",
        "2026-13-01",
        "2026-02-28T10:00",
        "10:00 2026-02-28",
        "h PM",
    ];
    for s in cases {
        let p = parse_input(s, D00);
        assert_eq!((p.value, p.format), (Value::text(s), None), "{s:?}");
    }
}

#[test]
fn times() {
    let frac = |h: f64, m: f64, s: f64| (h * 3600.0 + m * 60.0 + s) / 86_400.0;
    check(
        &[
            ("0:00", Num(0.0, Some("h:mm"))),
            ("13:45", Num(frac(13.0, 45.0, 0.0), Some("h:mm"))),
            ("1:02:03", Num(frac(1.0, 2.0, 3.0), Some("h:mm:ss"))),
            ("1:2:3.456", Num(frac(1.0, 2.0, 3.456), Some("h:mm:ss"))),
            ("3 PM", Num(frac(15.0, 0.0, 0.0), Some("h:mm AM/PM"))),
            ("3PM", Num(frac(15.0, 0.0, 0.0), Some("h:mm AM/PM"))),
            ("3 p", Num(frac(15.0, 0.0, 0.0), Some("h:mm AM/PM"))),
            ("12:00 AM", Num(0.0, Some("h:mm AM/PM"))),
            ("12:00 PM", Num(0.5, Some("h:mm AM/PM"))),
            ("9:30:15 pm", Num(frac(21.0, 30.0, 15.0), Some("h:mm:ss AM/PM"))),
            ("24:00", Num(1.0, Some("[h]:mm:ss"))),
            ("25:00", Num(25.0 / 24.0, Some("[h]:mm:ss"))),
            ("100:00:00", Num(100.0 / 24.0, Some("[h]:mm:ss"))),
        ],
        |s| parse_input(s, D00),
    );
}

#[test]
fn dates() {
    // A date typed without a year is in the current one.
    let y = current_year();
    let fmt = Some("m/d/yyyy");
    let words = Some("d-mmm-yy");
    check(
        &[
            ("10/7/2026", Num(46_302.0, fmt)),
            ("1/13/2026", Num(day(2026, 1, 13), fmt)),
            ("1-13-2026", Num(day(2026, 1, 13), fmt)),
            ("2026-10-07", Num(46_302.0, Some("yyyy-mm-dd"))),
            ("2026/10/07", Num(46_302.0, Some("yyyy-mm-dd"))),
            ("1/1/1900", Num(1.0, fmt)),
            ("2/29/1900", Num(60.0, fmt)),
            ("1/1/9999", Num(day(9999, 1, 1), fmt)),
            ("12/31/29", Num(day(2029, 12, 31), fmt)),
            ("12/31/30", Num(day(1930, 12, 31), fmt)),
            ("Oct 7, 2026", Num(46_302.0, words)),
            ("7 October 2026", Num(46_302.0, words)),
            ("7-Oct-26", Num(46_302.0, words)),
            ("5-Mar", Num(day(y, 3, 5), Some("d-mmm"))),
            ("1/5", Num(day(y, 1, 5), Some("d-mmm"))),
            ("Mar-26", Num(day(2026, 3, 1), Some("mmm-yy"))),
            ("9/2026", Num(day(2026, 9, 1), Some("mmm-yy"))),
            ("2026-02-28 10:00", Num(day(2026, 2, 28) + 10.0 / 24.0, Some("m/d/yyyy h:mm"))),
            ("7/4/1776", Text("7/4/1776")),
        ],
        |s| parse_input(s, D00),
    );
    // The workbook's date system decides the serial number.
    let d04 = parse_input("10/7/2026", DateSystem::D1904);
    assert_eq!(d04.value, Value::Number(46_302.0 - 1462.0));
}

#[test]
fn other_regions() {
    let of = |tag: &'static str| move |s: &str| parse_input_in(s, D00, region::lookup(tag));
    check(
        &[
            ("1,5", Num(1.5, None)),
            ("-1,5", Num(-1.5, None)),
            ("1.234,5", Num(1234.5, Some("#,##0.00"))),
            ("12,5 %", Num(0.125, Some("0.00%"))),
            ("25/9/2026", Num(46_290.0, Some("m/d/yyyy"))),
            ("4 de marzo de 2026", Num(day(2026, 3, 4), Some("d-mmm-yy"))),
            ("13:45", Num(13.75 / 24.0, Some("h:mm"))),
            ("9/25/2026", Text("9/25/2026")),
            ("TRUE", Bool(true)),
        ],
        of("es-ES"),
    );
    check(
        &[
            ("1,5", Num(1.5, None)),
            ("1.234.567", Num(1_234_567.0, Some("#,##0"))),
            ("25.9.2026", Num(46_290.0, Some("m/d/yyyy"))),
            ("4. März 2026", Num(day(2026, 3, 4), Some("d-mmm-yy"))),
        ],
        of("de-DE"),
    );
    check(&[("2026年9月25日", Num(46_290.0, Some("m/d/yyyy"))), ("2026/9/25", Num(46_290.0, Some("m/d/yyyy")))], of("ja-JP"));
    check(&[("25/9/2026", Num(46_290.0, Some("m/d/yyyy")))], of("en-GB"));
}

#[test]
fn which_region_each_entry_point_uses() {
    let es = region::lookup("es-ES");
    // `parse_input` and `parse_canonical_number` always read US English, whatever is current.
    region::with(es, || {
        assert_eq!(parse_input("1.5", D00).value, Value::Number(1.5));
        assert_eq!(parse_canonical_number("1.5"), Some(1.5));
        assert_eq!(parse_canonical_number("1,5"), None);
        // `parse_number_text` follows the current region.
        assert_eq!(parse_number_text("1,5"), Some(1.5));
        assert_eq!(parse_number_text_in("1,5", D00), Some(1.5));
    });
    assert_eq!(parse_number_text("1,5"), None);
    // `parse_entry` and `parse_entry_number` follow the entry region, set for typed input.
    assert_eq!(parse_entry("1,5", D00).value, Value::text("1,5"));
    region::with_entry(Some(es), || {
        assert_eq!(region::entry().tag, "es-ES");
        assert_eq!(parse_entry("1,5", D00).value, Value::Number(1.5));
        assert_eq!(parse_entry_number("1,5"), Some(1.5));
        assert_eq!(parse_input("1.5", D00).value, Value::Number(1.5));
    });
    region::with_entry(None, || assert_eq!(region::entry().tag, "en-US"));
    assert_eq!(region::entry().tag, "en-US");
}

#[test]
fn numbers_stored_as_text() {
    for (s, want) in [
        ("5", 5.0),
        ("-5", -5.0),
        (" 5 ", 5.0),
        ("(5)", -5.0),
        ("5%", 0.05),
        ("$5", 5.0),
        ("-$5", -5.0),
        ("$(5)", -5.0),
        ("1,000", 1000.0),
        ("1E5", 1e5),
    ] {
        assert_eq!(number_stored_as_text(s), Some(want), "{s:?}");
    }
    for s in ["", "abc", "TRUE", "#N/A", "'5", "(-5)", "1/2/2026", "3:00", "1 1/2", "1,5"] {
        assert_eq!(number_stored_as_text(s), None, "{s:?}");
    }
    region::with(region::lookup("es-ES"), || assert_eq!(number_stored_as_text("1,5"), Some(1.5)));
}

#[test]
fn hostile_input_does_not_panic() {
    let pieces = [
        "", "1", "9", "0", ".", ",", "/", "-", "+", " ", "%", "$", "(", ")", ":", "e", "E", "PM", "a", "Mar", "年", "月", "日", "'", "#", "\u{2212}",
        "é",
    ];
    let mut x = 0x1234_5678_9abc_def0_u64;
    let regions = ["en-US", "es-ES", "de-CH", "ja-JP", "pl-PL", "en-IN"].map(region::lookup);
    for i in 0..30_000 {
        let mut s = String::new();
        for _ in 0..(i % 12) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            s.push_str(pieces[(x % pieces.len() as u64) as usize]);
        }
        for r in regions {
            let p = parse_input_in(&s, D00, r);
            if let Value::Number(n) = p.value {
                assert!(n.is_finite(), "{s:?}");
            }
        }
        number_stored_as_text(&s);
    }
    for s in ["9".repeat(100_000), "1,".repeat(50_000), "(".repeat(100_000), "1/".repeat(50_000), "Mar ".repeat(25_000)] {
        parse_input(&s, D00);
    }
}

#[test]
fn region_settings() {
    assert_eq!(region::default_region().tag, "en-US");
    assert_eq!(region::current().tag, "en-US");
    assert_eq!(region::lookup("es-ES").tag, "es-ES");
    assert_eq!(region::lookup("es_es").tag, "es-ES");
    assert_eq!(region::find("xx-XX"), None);
    assert!(region::all().count() > 20);
    assert_eq!(region::list_separator(region::lookup("en-US")), ',');
    assert_eq!(region::list_separator(region::lookup("de-DE")), ';');
    assert_eq!(region::typed_in("de-DE").tag, "de-DE");
    let inner = region::with(region::lookup("fr-FR"), || {
        assert_eq!(region::typed_in("fr-FR").tag, "fr-FR");
        // Setting inside a `with` scope only changes that scope.
        region::set_current(region::lookup("de-DE"));
        region::current().tag
    });
    assert_eq!(inner, "de-DE");
    assert_eq!(region::current().tag, "en-US");
    // A panic inside the scope still restores the region.
    let r = std::panic::catch_unwind(|| region::with(region::lookup("fr-FR"), || panic!("boom")));
    assert!(r.is_err());
    assert_eq!(region::current().tag, "en-US");
    // The override is per thread.
    region::with(region::lookup("fr-FR"), || {
        std::thread::spawn(|| assert_eq!(region::current().tag, "en-US")).join().unwrap();
    });
}
