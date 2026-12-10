//! Worksheet function coverage against Excel's list (`excel_functions.txt`, the 523 names of
//! Microsoft's "Excel functions (alphabetical)" page plus the byte-count text variants and the
//! 365 additions). A new gap, or a gap that closes, changes this test: update `ABSENT`,
//! `STUBS` and docs/function-parity.md together.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use celdas_engine::cmd::formulas::function_list;

/// Not in the library: PY is a Python cell (cell mode), not a worksheet function.
const ABSENT: &[&str] = &["PY"];

/// In the library but return an error by design (no cube connection, no web access).
const STUBS: &[&str] = &[
    "CALL",
    "COPILOT",
    "DETECTLANGUAGE",
    "IMAGE",
    "REGISTER.ID",
    "RTD",
    "STOCKHISTORY",
    "TRANSLATE",
    "CUBEKPIMEMBER",
    "CUBEMEMBER",
    "CUBEMEMBERPROPERTY",
    "CUBERANKEDMEMBER",
    "CUBESET",
    "CUBESETCOUNT",
    "CUBEVALUE",
    "FILTERXML",
    "WEBSERVICE",
];

#[test]
fn library_matches_excels_function_list() {
    let excel: BTreeSet<String> = include_str!("excel_functions.txt").lines().map(str::to_string).collect();
    assert_eq!(excel.len(), 523);
    let ours: BTreeSet<String> = function_list().iter().filter_map(|f| f["name"].as_str().map(str::to_ascii_uppercase)).collect();
    let absent: Vec<&String> = excel.difference(&ours).collect();
    assert_eq!(absent, ABSENT.iter().collect::<Vec<_>>(), "functions missing from the library changed");
    for s in STUBS {
        assert!(ours.contains(*s), "{s} is no longer in the library");
    }
}
