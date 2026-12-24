// Black-box specification tests for `celdas_core` values. Public API only.
// Spec: provenance/specs/celdas/core.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cmp::Ordering;
use std::sync::Arc;

use celdas_core::date::DateSystem;
use celdas_core::region;
use celdas_core::{
    Array, CellError, CellRef, RangeRef, Value, compare, compare_numbers, compare_text, localize_number, number_to_local_text, number_to_text,
    sort_compare,
};

fn n(x: f64) -> Value {
    Value::Number(x)
}

fn t(s: &str) -> Value {
    Value::text(s)
}

#[test]
fn error_names_codes_and_parsing() {
    let table: [(CellError, &str, &str, u32); 15] = [
        (CellError::Null, "#NULL!", "Null", 1),
        (CellError::Div0, "#DIV/0!", "Div0", 2),
        (CellError::Value, "#VALUE!", "Value", 3),
        (CellError::Ref, "#REF!", "Ref", 4),
        (CellError::Name, "#NAME?", "Name", 5),
        (CellError::Num, "#NUM!", "Num", 6),
        (CellError::NA, "#N/A", "NA", 7),
        (CellError::GettingData, "#GETTING_DATA", "GettingData", 8),
        (CellError::Spill, "#SPILL!", "Spill", 9),
        (CellError::Calc, "#CALC!", "Calc", 14),
        (CellError::Circ, "#CIRC!", "Circ", 15),
        (CellError::Python, "#PYTHON!", "Python", 19),
        (CellError::Busy, "#BUSY!", "Busy", 20),
        (CellError::Timeout, "#TIMEOUT!", "Timeout", 21),
        (CellError::Blocked, "#BLOCKED!", "Blocked", 11),
    ];
    for (e, text, serde_name, code) in table {
        assert_eq!(e.as_str(), text);
        assert_eq!(e.to_string(), text);
        assert_eq!(e.code(), code, "{text}");
        assert_eq!(CellError::parse(text), Some(e));
        assert_eq!(CellError::parse(&text.to_ascii_lowercase()), Some(e));
        assert_eq!(serde_json::to_string(&e).unwrap(), format!("\"{serde_name}\""));
        assert_eq!(serde_json::from_str::<CellError>(&format!("\"{serde_name}\"")).unwrap(), e);
    }
    for bad in ["", "#N/A ", " #N/A", "#REF", "N/A", "#ERR!", "#DIV/0"] {
        assert_eq!(CellError::parse(bad), None, "{bad:?}");
    }
    // `ALL` is every error a formula can name, in the order of the table above, without `#CIRC!`.
    let listed: Vec<CellError> = table.iter().map(|r| r.0).filter(|e| *e != CellError::Circ).collect();
    assert_eq!(CellError::ALL.to_vec(), listed);
}

#[test]
fn constructors_and_predicates() {
    assert_eq!(Value::default(), Value::Empty);
    assert_eq!(Value::from(1.5), n(1.5));
    assert_eq!(Value::from(true), Value::Bool(true));
    assert_eq!(Value::from("a"), t("a"));
    assert_eq!(Value::from(String::from("a")), t("a"));
    assert_eq!(Value::from(CellError::NA), Value::Error(CellError::NA));
    assert_eq!(Value::number(2.0), n(2.0));
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Value::number(bad), Value::Error(CellError::Num));
    }
    assert!(matches!(Value::number(-0.0), Value::Number(z) if z == 0.0 && z.is_sign_positive()));

    assert!(Value::Empty.is_empty() && !t("").is_empty());
    assert!(Value::Error(CellError::Ref).is_error());
    assert!(n(1.0).is_number() && !t("1").is_number() && !Value::Bool(true).is_number());
    assert!(t("x").is_text() && !n(1.0).is_text());
    assert_eq!(Value::Error(CellError::Ref).as_error(), Some(CellError::Ref));
    assert_eq!(n(1.0).as_error(), None);
    assert_eq!(n(3.0).as_f64(), Some(3.0));
    assert_eq!(t("3").as_f64(), None);
    assert_eq!(t("abc").as_text(), Some("abc"));
    assert_eq!(n(1.0).as_text(), None);
    assert_eq!(n(7.0).scalar(), n(7.0));
    let a = Array::new(2, 1, vec![n(5.0), n(6.0)]).unwrap();
    assert_eq!(Value::from(a).scalar(), n(5.0));
}

#[test]
fn conversion_to_number_text_and_bool() {
    assert_eq!(Value::Empty.to_number(), Ok(0.0));
    assert_eq!(Value::Bool(true).to_number(), Ok(1.0));
    assert_eq!(Value::Bool(false).to_number(), Ok(0.0));
    assert_eq!(n(2.5).to_number(), Ok(2.5));
    for (s, want) in [
        ("12", 12.0),
        (" 12 ", 12.0),
        ("-3.5", -3.5),
        ("1,234", 1234.0),
        ("50%", 0.5),
        ("$5", 5.0),
        ("(5)", -5.0),
        ("1E3", 1000.0),
        ("1 1/2", 1.5),
        ("6:00", 0.25),
    ] {
        assert_eq!(t(s).to_number(), Ok(want), "{s:?}");
    }
    for s in ["", "abc", "TRUE", "1,23", "#N/A", "12abc"] {
        assert_eq!(t(s).to_number(), Err(CellError::Value), "{s:?}");
    }
    assert_eq!(Value::Error(CellError::Div0).to_number(), Err(CellError::Div0));
    // Dates in text follow the workbook's date system.
    let d1900 = t("1/1/2026").to_number_in(DateSystem::D1900).unwrap();
    let d1904 = t("1/1/2026").to_number_in(DateSystem::D1904).unwrap();
    assert_eq!(d1900, 46023.0);
    assert_eq!(d1900 - d1904, 1462.0);

    assert_eq!(Value::Empty.to_text().unwrap(), "");
    assert_eq!(n(0.1 + 0.2).to_text().unwrap(), "0.3");
    assert_eq!(t("Ab ").to_text().unwrap(), "Ab ");
    assert_eq!(Value::Bool(true).to_text().unwrap(), "TRUE");
    assert_eq!(Value::Bool(false).to_text().unwrap(), "FALSE");
    assert_eq!(Value::Error(CellError::NA).to_text(), Err(CellError::NA));

    assert_eq!(Value::Empty.to_bool(), Ok(false));
    assert_eq!(n(0.0).to_bool(), Ok(false));
    assert_eq!(n(-0.5).to_bool(), Ok(true));
    assert_eq!(t("true").to_bool(), Ok(true));
    assert_eq!(t("False").to_bool(), Ok(false));
    for s in ["", "yes", "1", " TRUE"] {
        assert_eq!(t(s).to_bool(), Err(CellError::Value), "{s:?}");
    }
    assert_eq!(Value::Error(CellError::Num).to_bool(), Err(CellError::Num));

    // An array converts as its first element.
    let a = Value::from(Array::new(1, 2, vec![t("7"), t("x")]).unwrap());
    assert_eq!(a.to_number(), Ok(7.0));
    assert_eq!(a.to_text().unwrap(), "7");
}

#[test]
fn display_and_canonical_text() {
    assert_eq!(Value::Empty.display(), "");
    assert_eq!(n(-2.5).display(), "-2.5");
    assert_eq!(t("x").display(), "x");
    assert_eq!(Value::Bool(true).display(), "TRUE");
    assert_eq!(Value::Error(CellError::Spill).display(), "#SPILL!");
    assert_eq!(Value::from(Array::new(1, 1, vec![n(4.0)]).unwrap()).display(), "4");
    let es = region::lookup("es-ES");
    region::with(es, || {
        assert_eq!(n(1.5).display(), "1,5");
        assert_eq!(n(1.5).to_text().unwrap(), "1,5");
        assert_eq!(n(1.5).canonical_text(), "1.5");
        assert_eq!(t("1.5").canonical_text(), "1.5");
    });
    assert_eq!(n(1.5).canonical_text(), "1.5");
}

/// `number_to_text` is the text of a number in a formula (`=A1&""`): 15 significant digits.
#[test]
fn number_to_text_table() {
    let table: [(f64, &str); 26] = [
        (0.0, "0"),
        (-0.0, "0"),
        (1.0, "1"),
        (-2.5, "-2.5"),
        (100.0, "100"),
        (0.1 + 0.2, "0.3"),
        (1.0 / 3.0, "0.333333333333333"),
        (2.0 / 3.0, "0.666666666666667"),
        (-1.0 / 3.0, "-0.333333333333333"),
        (1234.5678, "1234.5678"),
        (123456789012.0, "123456789012"),
        (999999999999999.0, "999999999999999"),
        (999999999999999.4, "999999999999999"),
        (999999999999999.5, "1E+15"),
        (1e15, "1E+15"),
        (-1e15, "-1E+15"),
        (1234567890123456.0, "1.23456789012346E+15"),
        (1e21, "1E+21"),
        (1e308, "1E+308"),
        (0.0001, "0.0001"),
        (1e-9, "0.000000001"),
        (1.5e-9, "0.0000000015"),
        (1e-10, "1E-10"),
        (-2.5e-12, "-2.5E-12"),
        (f64::NAN, "0"),
        (f64::INFINITY, "0"),
    ];
    for (x, want) in table {
        assert_eq!(number_to_text(x), want, "{x:e}");
    }
    assert_eq!(localize_number("-1.5E+20".into()), "-1.5E+20");
    region::with(region::lookup("de-DE"), || {
        assert_eq!(localize_number("-1.5E+20".into()), "-1,5E+20");
        assert_eq!(number_to_local_text(1.25), "1,25");
        assert_eq!(number_to_text(1.25), "1.25");
    });
    assert_eq!(number_to_local_text(1.25), "1.25");
}

#[test]
fn number_to_text_keeps_value_within_15_digits() {
    let mut x = 0x2545_f491_4f6c_dd1d_u64;
    for _ in 0..20_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let v = f64::from_bits(x);
        if !v.is_finite() || v.abs() < 1e-290 || v.abs() > 1e290 {
            continue;
        }
        let s = number_to_text(v);
        let back: f64 = s.parse().unwrap_or_else(|_| panic!("{s}"));
        assert!(((back - v) / v).abs() < 1e-14, "{v:e} -> {s}");
    }
}

#[test]
fn comparison_across_and_within_types() {
    let e = Value::Empty;
    assert_eq!(compare(&e, &e), Ordering::Equal);
    assert_eq!(compare(&e, &n(0.0)), Ordering::Equal);
    assert_eq!(compare(&e, &n(1.0)), Ordering::Less);
    assert_eq!(compare(&n(-1.0), &e), Ordering::Less);
    assert_eq!(compare(&e, &t("")), Ordering::Equal);
    assert_eq!(compare(&e, &t("a")), Ordering::Less);
    assert_eq!(compare(&e, &Value::Bool(false)), Ordering::Equal);
    assert_eq!(compare(&e, &Value::Bool(true)), Ordering::Less);
    // Numbers, then text, then logicals, then errors.
    let ranked = [n(1e300), t(""), Value::Bool(false), Value::Error(CellError::Null)];
    for i in 0..ranked.len() {
        for j in 0..ranked.len() {
            assert_eq!(compare(&ranked[i], &ranked[j]), i.cmp(&j), "{i} {j}");
        }
    }
    assert_eq!(compare(&Value::Bool(false), &Value::Bool(true)), Ordering::Less);
    assert_eq!(compare(&Value::Error(CellError::Null), &Value::Error(CellError::Div0)), Ordering::Less);
    assert_eq!(compare(&t("abc"), &t("ABC")), Ordering::Equal);
    assert_eq!(compare(&t("abc"), &t("abd")), Ordering::Less);
    assert_eq!(compare(&n(2.0), &n(10.0)), Ordering::Less);
}

#[test]
fn numbers_compare_at_15_significant_digits() {
    assert_eq!(compare_numbers(1.0, 1.0), Ordering::Equal);
    assert_eq!(compare_numbers(0.1 + 0.2, 0.3), Ordering::Equal);
    assert_eq!(compare_numbers(1.0, 1.000_000_000_000_000_2), Ordering::Equal);
    assert_eq!(compare_numbers(1.0, 1.000_000_000_000_01), Ordering::Less);
    assert_eq!(compare_numbers(-1.0, -1.000_000_000_000_01), Ordering::Greater);
    assert_eq!(compare_numbers(0.0, -0.0), Ordering::Equal);
    assert_eq!(compare_numbers(0.0, 1e-300), Ordering::Less);
}

#[test]
fn text_collation() {
    let less = |a: &str, b: &str| {
        assert_eq!(compare_text(a, b), Ordering::Less, "{a:?} < {b:?}");
        assert_eq!(compare_text(b, a), Ordering::Greater, "{b:?} > {a:?}");
    };
    let equal = |a: &str, b: &str| assert_eq!(compare_text(a, b), Ordering::Equal, "{a:?} = {b:?}");
    equal("", "");
    equal("Hello", "hELLO");
    equal("ÉCOLE", "école");
    equal("ΣΟΦΙΑ", "σοφια");
    less("", "a");
    less("a", "aa");
    less("Apple", "banana");
    less("item 1", "item 2");
    less("10", "9");
    // Arabic-Indic digits sort as digits; at a tie ASCII comes first.
    less("\u{661}", "2");
    less("1", "\u{661}");
    less("\u{661}", "\u{6f1}");
    // Arabic vowel marks only break ties: the unmarked word comes first.
    less("\u{645}\u{62d}", "\u{645}\u{64f}\u{62d}");
    less("\u{645}\u{64f}\u{62d}", "\u{645}\u{62f}");
    // Format characters are skipped, then used to break the tie.
    assert_ne!(compare_text("ab", "a\u{200c}b"), Ordering::Equal);
    less("a\u{200c}b", "ac");
}

#[test]
fn text_collation_is_a_total_order() {
    let words = [
        "",
        "a",
        "A",
        "b",
        "ab",
        "a b",
        "a-b",
        "1",
        "10",
        "2",
        "é",
        "e",
        "z",
        "Ω",
        "ω",
        "\u{661}",
        "\u{6f1}",
        "\u{645}",
        "\u{645}\u{64b}",
        "\u{64b}\u{645}",
        "a\u{ad}",
        "\u{ad}",
        "İ",
        "i",
        "ß",
        "ss",
        "\u{1f600}",
    ];
    for a in words {
        for b in words {
            assert_eq!(compare_text(a, b), compare_text(b, a).reverse(), "{a:?} {b:?}");
            assert_eq!(compare_text(a, b) == Ordering::Equal, a.to_lowercase() == b.to_lowercase(), "{a:?} {b:?}");
            for c in words {
                if compare_text(a, b) != Ordering::Greater && compare_text(b, c) != Ordering::Greater {
                    assert_ne!(compare_text(a, c), Ordering::Greater, "{a:?} {b:?} {c:?}");
                }
            }
        }
    }
}

#[test]
fn sort_order_puts_blanks_last_and_errors_together() {
    let mut v = vec![Value::Empty, Value::Error(CellError::NA), t("b"), n(2.0), Value::Bool(true), n(1.0), t("A"), Value::Error(CellError::Div0)];
    v.sort_by(sort_compare);
    assert_eq!(v, vec![n(1.0), n(2.0), t("A"), t("b"), Value::Bool(true), Value::Error(CellError::NA), Value::Error(CellError::Div0), Value::Empty]);
    assert_eq!(sort_compare(&Value::Error(CellError::NA), &Value::Error(CellError::Div0)), Ordering::Equal);
    assert_eq!(sort_compare(&Value::Empty, &Value::Empty), Ordering::Equal);
}

#[test]
fn arrays() {
    assert!(Array::new(0, 1, vec![]).is_none());
    assert!(Array::new(1, 0, vec![]).is_none());
    assert!(Array::new(2, 2, vec![n(1.0)]).is_none());
    assert!(Array::new(usize::MAX, 2, vec![n(1.0), n(2.0)]).is_none());
    let a = Array::new(2, 3, (1..=6).map(|i| n(f64::from(i))).collect()).unwrap();
    assert_eq!((a.rows, a.cols, a.data.len()), (2, 3, 6));
    assert_eq!(a.get(0, 0), Some(&n(1.0)));
    assert_eq!(a.get(1, 2), Some(&n(6.0)));
    assert_eq!(a.get(2, 0), None);
    assert_eq!(a.get(0, 3), None);
    assert_eq!(a.iter().cloned().collect::<Vec<_>>(), a.data);
    let tr = a.transpose();
    assert_eq!((tr.rows, tr.cols), (3, 2));
    assert_eq!(tr.data, [1.0, 4.0, 2.0, 5.0, 3.0, 6.0].map(n).to_vec());
    assert_eq!(tr.transpose(), a);

    let f = Array::filled(2, 3, t("z"));
    assert_eq!((f.rows, f.cols), (2, 3));
    assert!(f.iter().all(|v| *v == t("z")));
    assert_eq!(Array::filled(0, 0, n(1.0)).data.len(), 1);
    assert_eq!(Array::scalar(n(9.0)).data, vec![n(9.0)]);
    let c = Array::column(vec![n(1.0), n(2.0)]);
    assert_eq!((c.rows, c.cols), (2, 1));
    let r = Array::row(vec![n(1.0), n(2.0)]);
    assert_eq!((r.rows, r.cols), (1, 2));
    for empty in [Array::column(vec![]), Array::row(vec![])] {
        assert_eq!((empty.rows, empty.cols, empty.data), (1, 1, vec![Value::Error(CellError::Calc)]));
    }
    // Broadcasting: a single row or column repeats; anything else outside is #N/A.
    let na = Value::Error(CellError::NA);
    assert_eq!(r.get_broadcast(5, 1), n(2.0));
    assert_eq!(r.get_broadcast(0, 2), na);
    assert_eq!(c.get_broadcast(1, 7), n(2.0));
    assert_eq!(c.get_broadcast(2, 0), na);
    assert_eq!(a.get_broadcast(1, 1), n(5.0));
    assert_eq!(a.get_broadcast(2, 0), na);
    assert_eq!(Array::scalar(n(4.0)).get_broadcast(usize::MAX, usize::MAX), n(4.0));
}

/// These JSON shapes are part of Celdas's native file format: they must not change.
#[test]
fn serialized_forms_are_stable() {
    let cases: [(Value, &str); 6] = [
        (Value::Empty, r#"{"t":"Empty"}"#),
        (n(1.5), r#"{"t":"Number","v":1.5}"#),
        (t("a\"b"), r#"{"t":"Text","v":"a\"b"}"#),
        (Value::Bool(true), r#"{"t":"Bool","v":true}"#),
        (Value::Error(CellError::Div0), r#"{"t":"Error","v":"Div0"}"#),
        (
            Value::from(Array::new(1, 2, vec![n(1.0), t("x")]).unwrap()),
            r#"{"t":"Array","v":{"rows":1,"cols":2,"data":[{"t":"Number","v":1.0},{"t":"Text","v":"x"}]}}"#,
        ),
    ];
    for (v, json) in cases {
        assert_eq!(serde_json::to_string(&v).unwrap(), json);
        assert_eq!(serde_json::from_str::<Value>(json).unwrap(), v);
    }
    assert_eq!(serde_json::to_string(&DateSystem::D1900).unwrap(), "\"D1900\"");
    assert_eq!(serde_json::to_string(&DateSystem::D1904).unwrap(), "\"D1904\"");
    assert_eq!(serde_json::to_string(&CellRef::new(1, 2)).unwrap(), r#"{"row":1,"col":2}"#);
    let r = RangeRef::new(CellRef::new(0, 0), CellRef::new(1, 2));
    let json = r#"{"start":{"row":0,"col":0},"end":{"row":1,"col":2}}"#;
    assert_eq!(serde_json::to_string(&r).unwrap(), json);
    assert_eq!(serde_json::from_str::<RangeRef>(json).unwrap(), r);
    assert!(serde_json::from_str::<Value>(r#"{"t":"Nope"}"#).is_err());
}

#[test]
fn text_values_share_their_storage() {
    let s: Arc<str> = Arc::from("shared");
    let v = Value::Text(s.clone());
    let w = v.clone();
    assert!(matches!((&v, &w), (Value::Text(a), Value::Text(b)) if Arc::ptr_eq(a, b)));
    assert_eq!(Arc::strong_count(&s), 3);
    // A cell value stays small: a sheet holds millions.
    assert!(std::mem::size_of::<Value>() <= 24);
}

#[test]
fn text_collation_ranks_every_arabic_mark_and_skips_format_characters() {
    // Lowest first. Each mark sits on the same letter (beh), so only the mark decides.
    const MARKS: [u32; 48] = [
        0x06EC, 0x0611, 0x0612, 0x0613, 0x0614, 0x06DB, 0x0656, 0x0657, 0x0610, 0x06EB, 0x0615, 0x06D9, 0x06E4, 0x06E1, 0x06DA, 0x06DC, 0x06EA,
        0x06E3, 0x06D8, 0x0655, 0x065F, 0x0654, 0x06E7, 0x0653, 0x06E8, 0x06ED, 0x06E2, 0x0658, 0x064B, 0x064C, 0x064D, 0x064E, 0x064F, 0x0650,
        0x0652, 0x0651, 0x0670, 0x0659, 0x065A, 0x065B, 0x065C, 0x065D, 0x065E, 0x0616, 0x0617, 0x0618, 0x0619, 0x061A,
    ];
    let marked: Vec<String> = MARKS.iter().filter_map(|&c| char::from_u32(c)).map(|m| format!("\u{628}{m}")).collect();
    assert_eq!(marked.len(), MARKS.len());
    for (word, mark) in marked.iter().zip(MARKS) {
        assert_eq!(compare_text("\u{628}", word), Ordering::Less, "unmarked before {mark:04X}");
        // A mark never outweighs a following letter.
        assert_eq!(compare_text(word, "\u{628}\u{627}"), Ordering::Less, "{mark:04X} is not a letter");
    }
    for (pair, marks) in marked.windows(2).zip(MARKS.windows(2)) {
        if let ([a, b], [x, y]) = (pair, marks) {
            assert_eq!(compare_text(a, b), Ordering::Less, "{x:04X} < {y:04X}");
            assert_eq!(compare_text(b, a), Ordering::Greater, "{y:04X} > {x:04X}");
        }
    }
    // Not among the marks: they weigh as letters.
    for letter in ['\u{6d6}', '\u{6d7}', '\u{200b}'] {
        assert_eq!(compare_text(&format!("a{letter}"), "az"), Ordering::Greater, "{letter:?}");
    }
    let skipped = [0x00AD, 0x034F, 0x061C, 0x0640, 0xFEFF, 0x2060].into_iter().chain(0x200C..=0x200F).chain(0x202A..=0x202E).chain(0x2066..=0x2069);
    for c in skipped.filter_map(char::from_u32) {
        let word = format!("a{c}b");
        assert_eq!(compare_text(&word, "ac"), Ordering::Less, "{c:?} is skipped");
        assert_ne!(compare_text(&word, "ab"), Ordering::Equal, "{c:?} still breaks the tie");
    }
}
