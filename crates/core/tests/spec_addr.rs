// Black-box specification tests for `celdas_core` references. Public API only.
// Spec: provenance/specs/celdas/core.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::addr::parse_a1_prefix;
use celdas_core::{
    CategoryLevels, CellRef, MAX_COLS, MAX_ROWS, RangeRef, category_levels, col_to_letters, letters_to_col, quote_sheet, sheet_needs_quotes,
    split_areas, split_sheet, unquote_sheet,
};

fn cell(row: u32, col: u32) -> CellRef {
    CellRef::new(row, col)
}

fn range(s: &str) -> RangeRef {
    RangeRef::parse(s).unwrap_or_else(|| panic!("{s}"))
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

#[test]
fn grid_limits() {
    assert_eq!(MAX_ROWS, 1_048_576);
    assert_eq!(MAX_COLS, 16_384);
}

#[test]
fn column_letters() {
    for (col, letters) in [(0, "A"), (1, "B"), (25, "Z"), (26, "AA"), (27, "AB"), (51, "AZ"), (52, "BA"), (701, "ZZ"), (702, "AAA"), (16_383, "XFD")]
    {
        assert_eq!(col_to_letters(col), letters);
        assert_eq!(letters_to_col(letters), Some(col));
        assert_eq!(letters_to_col(&letters.to_ascii_lowercase()), Some(col));
    }
    for col in 0..MAX_COLS {
        assert_eq!(letters_to_col(&col_to_letters(col)), Some(col));
    }
    for bad in ["", "XFE", "ZZZ", "AAAA", "A1", "$A", " A", "É"] {
        assert_eq!(letters_to_col(bad), None, "{bad:?}");
    }
    // Columns past the sheet still have letters (used while computing offsets and messages).
    assert_eq!(col_to_letters(16_384), "XFE");
    assert!(!col_to_letters(u32::MAX).is_empty());
}

#[test]
fn cell_parse_and_print() {
    for (s, row, col) in [
        ("A1", 0, 0),
        ("a1", 0, 0),
        ("B12", 11, 1),
        ("$C$3", 2, 2),
        ("$C3", 2, 2),
        ("C$3", 2, 2),
        ("a01", 0, 0),
        ("XFD1048576", MAX_ROWS - 1, MAX_COLS - 1),
    ] {
        assert_eq!(CellRef::parse(s), Some(cell(row, col)), "{s:?}");
        assert_eq!(CellRef::parse(&cell(row, col).a1()), Some(cell(row, col)), "{s:?}");
    }
    for bad in [
        "",
        "A",
        "1",
        "A0",
        "A1048577",
        "XFE1",
        "AAAA1",
        "A12345678",
        " A1",
        "A1 ",
        "A 1",
        "A1:B2",
        "Sheet1!A1",
        "$$A1",
        "A$$1",
        "1A",
        "A-1",
        "A+1",
        "A1.0",
        "Ａ1",
        "R1C1",
    ] {
        assert_eq!(CellRef::parse(bad), None, "{bad:?}");
    }
    assert_eq!(cell(0, 0).to_string(), "A1");
    assert_eq!(cell(99, 27).a1(), "AB100");
    assert_eq!(CellRef::default(), cell(0, 0));
}

#[test]
fn cell_prefix_parse() {
    assert_eq!(parse_a1_prefix("B3"), Some((1, 2, false, false, "")));
    assert_eq!(parse_a1_prefix("$B3:C4"), Some((1, 2, true, false, ":C4")));
    assert_eq!(parse_a1_prefix("b$3+1"), Some((1, 2, false, true, "+1")));
    assert_eq!(parse_a1_prefix("$XFD$1048576)"), Some((16_383, 1_048_575, true, true, ")")));
    assert_eq!(parse_a1_prefix("A1é"), Some((0, 0, false, false, "é")));
    for bad in ["", "B", "3", "+B3", "XFE1", "A0x", "A1048577"] {
        assert_eq!(parse_a1_prefix(bad), None, "{bad:?}");
    }
}

#[test]
fn cell_order_validity_and_offsets() {
    assert!(cell(0, 5) < cell(1, 0));
    assert!(cell(1, 0) < cell(1, 1));
    assert!(cell(MAX_ROWS - 1, MAX_COLS - 1).is_valid());
    assert!(!cell(MAX_ROWS, 0).is_valid());
    assert!(!cell(0, MAX_COLS).is_valid());
    assert_eq!(cell(5, 5).offset(1, -2), Some(cell(6, 3)));
    assert_eq!(cell(0, 0).offset(-1, 0), None);
    assert_eq!(cell(0, 0).offset(0, -1), None);
    assert_eq!(cell(MAX_ROWS - 1, 0).offset(1, 0), None);
    assert_eq!(cell(0, MAX_COLS - 1).offset(0, 1), None);
    assert_eq!(cell(5, 5).offset(i64::MAX, 0), None);
    assert_eq!(cell(5, 5).offset(0, i64::MIN), None);
    assert_eq!(cell(5, 5).offset_clamped(i64::MAX, i64::MIN), cell(MAX_ROWS - 1, 0));
    assert_eq!(cell(5, 5).offset_clamped(-2, 3), cell(3, 8));
}

#[test]
fn range_parse_and_print() {
    let table: [(&str, &str); 14] = [
        ("A1", "A1"),
        ("a1:b2", "A1:B2"),
        ("B2:A1", "A1:B2"),
        ("A2:B1", "A1:B2"),
        ("$A$1:$B$2", "A1:B2"),
        ("  A1:B2  ", "A1:B2"),
        ("A1:A1", "A1"),
        ("A:C", "A:C"),
        ("c:a", "A:C"),
        ("$A:$A", "A:A"),
        ("3:5", "3:5"),
        ("5:3", "3:5"),
        ("$1:$3", "1:3"),
        ("A1:XFD1048576", "A1:XFD1048576"),
    ];
    for (input, printed) in table {
        let r = range(input);
        assert_eq!(r.a1(), printed, "{input:?}");
        assert_eq!(r.to_string(), printed, "{input:?}");
        assert_eq!(RangeRef::parse(&r.a1()), Some(r));
    }
    for bad in [
        "",
        ":",
        "A1:",
        ":B2",
        "A1:B",
        "A:1",
        "1:A",
        "A1:B2:C3",
        "Sheet1!A1",
        "+1:+3",
        "$$1:3",
        "0:1",
        "1048577:1048578",
        "XFE:XFE",
        "A1,B2",
        "R[1]C",
    ] {
        assert_eq!(RangeRef::parse(bad), None, "{bad:?}");
    }
    // The whole sheet prints as its corners.
    assert_eq!(RangeRef::all().a1(), "A1:XFD1048576");
}

#[test]
fn range_shape_and_set_operations() {
    let r = range("B2:D5");
    assert_eq!((r.start, r.end), (cell(1, 1), cell(4, 3)));
    assert_eq!((r.height(), r.width(), r.count()), (4, 3, 12));
    assert!(!r.is_single() && !r.is_full_rows() && !r.is_full_cols());
    assert!(range("B2").is_single());
    assert_eq!(RangeRef::cell(cell(1, 1)), range("B2"));
    assert_eq!(RangeRef::new(cell(4, 3), cell(1, 1)), r);
    assert_eq!(RangeRef::new(cell(1, 3), cell(4, 1)), r);
    assert_eq!(RangeRef::rows(4, 2), range("3:5"));
    assert_eq!(RangeRef::cols(2, 0), range("A:C"));
    assert!(range("3:5").is_full_rows() && !range("3:5").is_full_cols());
    assert!(range("A:C").is_full_cols() && !range("A:C").is_full_rows());
    assert_eq!(RangeRef::all().count(), u64::from(MAX_ROWS) * u64::from(MAX_COLS));
    assert_eq!(RangeRef::default(), range("A1"));

    assert!(r.contains(cell(1, 1)) && r.contains(cell(4, 3)) && !r.contains(cell(0, 1)) && !r.contains(cell(1, 4)));
    assert!(r.contains_range(&range("C3:D4")) && r.contains_range(&r) && !r.contains_range(&range("C3:E4")));
    assert!(r.intersects(&range("D5:F9")) && !r.intersects(&range("E5:F9")));
    assert_eq!(r.intersection(&range("C1:Z3")), Some(range("C2:D3")));
    assert_eq!(r.intersection(&range("A1")), None);
    assert_eq!(r.union(&range("F1")), range("B1:F5"));

    assert_eq!(RangeRef::top_left(&[]), None);
    assert_eq!(RangeRef::top_left(&[range("D2:E3"), range("B9:C9")]), Some(cell(1, 1)));

    let cells: Vec<String> = range("B2:C3").iter().map(|c| c.a1()).collect();
    assert_eq!(cells, ["B2", "C2", "B3", "C3"]);
    assert_eq!(RangeRef::all().iter().take(2).count(), 2);
}

#[test]
fn range_operations_agree_with_membership() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut any = || {
        let mut c = || cell(rng.below(6) as u32, rng.below(6) as u32);
        RangeRef::new(c(), c())
    };
    for _ in 0..2_000 {
        let (a, b) = (any(), any());
        let shared: Vec<CellRef> = a.iter().filter(|c| b.contains(*c)).collect();
        match a.intersection(&b) {
            Some(i) => assert_eq!(i.iter().collect::<Vec<_>>(), shared),
            None => assert!(shared.is_empty()),
        }
        assert_eq!(a.intersects(&b), !shared.is_empty());
        let u = a.union(&b);
        assert!(u.contains_range(&a) && u.contains_range(&b));
        assert_eq!(a.iter().count() as u64, a.count());
        assert_eq!(RangeRef::parse(&a.a1()), Some(a));
    }
}

#[test]
fn every_cell_round_trips_through_text() {
    let mut rng = Rng(42);
    for _ in 0..50_000 {
        let c = cell(rng.below(u64::from(MAX_ROWS)) as u32, rng.below(u64::from(MAX_COLS)) as u32);
        assert_eq!(CellRef::parse(&c.a1()), Some(c));
    }
}

#[test]
fn sheet_names_are_quoted_when_needed() {
    for plain in ["Sheet1", "data", "a.b", "a_b", "é", "名前", "XFE1", "AAAA1", "Summary2026"] {
        assert!(!sheet_needs_quotes(plain), "{plain:?}");
        assert_eq!(quote_sheet(plain), plain);
    }
    for quoted in [
        "", "Sheet 1", "A1", "xfd1", "R1C1", "R", "c", "rc", "R1", "C2", "R1C", "RC1", "R0C0", "True", "FALSE", "1st", ".x", "a-b", "a!b", "a'b",
        "(x)", "a:b", "x+y",
    ] {
        assert!(sheet_needs_quotes(quoted), "{quoted:?}");
        let q = quote_sheet(quoted);
        assert!(q.starts_with('\'') && q.ends_with('\''), "{q}");
        assert_eq!(unquote_sheet(&q), quoted);
    }
    assert_eq!(quote_sheet("O'Brien"), "'O''Brien'");
    assert_eq!(unquote_sheet("'O''Brien'"), "O'Brien");
    assert_eq!(unquote_sheet("  Sheet1 "), "Sheet1");
    assert_eq!(unquote_sheet("'"), "'");
}

#[test]
fn sheet_qualified_references_split() {
    assert_eq!(split_sheet("A1"), (None, "A1"));
    assert_eq!(split_sheet("S!A1"), (Some("S".into()), "A1"));
    assert_eq!(split_sheet("'My Sheet'!A1:B2"), (Some("My Sheet".into()), "A1:B2"));
    assert_eq!(split_sheet("'a!b'!C3"), (Some("a!b".into()), "C3"));
    assert_eq!(split_sheet("'O''Brien'!A1"), (Some("O'Brien".into()), "A1"));
    assert_eq!(split_sheet("!A1"), (Some(String::new()), "A1"));

    assert_eq!(split_areas("A1"), ["A1"]);
    assert_eq!(split_areas("A1,B2:C3"), ["A1", "B2:C3"]);
    assert_eq!(split_areas("'a,b'!A1,C3"), ["'a,b'!A1", "C3"]);
    assert_eq!(split_areas("A1,,B2"), ["A1", "", "B2"]);
    assert_eq!(split_areas(""), [""]);
    assert_eq!(split_areas("'open,A1"), ["'open,A1"]);
}

#[test]
fn multi_level_chart_categories() {
    let levels = |c: &str, v: Option<&str>| category_levels(&range(c), v.map(range).as_ref());
    let by_cols = |outer| Some(CategoryLevels { by_columns: true, outer });
    let by_rows = |outer| Some(CategoryLevels { by_columns: false, outer });
    assert_eq!(levels("A4:B39", Some("C4:C39")), by_cols(1));
    assert_eq!(levels("A4:D39", Some("C4:C39")), by_cols(3));
    assert_eq!(levels("A4:F39", Some("C4:C39")), by_cols(3));
    assert_eq!(levels("A4:A39", Some("C4:C39")), None);
    assert_eq!(levels("B2:M3", Some("B4:M4")), by_rows(1));
    assert_eq!(levels("B3:M3", Some("B4:M4")), None);
    assert_eq!(levels("A1:B6", None), by_cols(1));
    assert_eq!(levels("A1:F2", None), by_rows(1));
    assert_eq!(levels("A:B", None), None);
    assert_eq!(levels("1:2", Some("C4:C39")), None);
}
