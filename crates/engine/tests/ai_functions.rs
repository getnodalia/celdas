//! TRANSLATE, DETECTLANGUAGE and COPILOT ask the person's own model through the session. This
//! file is its own test binary because the switch is process-wide.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::{CellError, CellRef, Value};
use celdas_engine::Session;
use serde_json::json;

fn value(s: &Session, a1: &str) -> Value {
    let wb = &s.doc().unwrap().wb;
    wb.sheet(0).unwrap().value(CellRef::parse(a1).unwrap())
}

#[test]
fn a_formula_waits_for_the_model_then_shows_its_answer() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "=TRANSLATE(\"buenos días\", \"es\", \"en\")"})).unwrap();
    // Off: #N/A, nothing asked.
    assert_eq!(value(&s, "A1"), Value::Error(CellError::NA));
    assert!(s.take_ai_requests().is_empty());

    s.set_ai_functions(true);
    assert_eq!(value(&s, "A1"), Value::Error(CellError::GettingData));
    let asked = s.take_ai_requests();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].kind, "translate");
    assert_eq!(asked[0].args, ["buenos días", "es", "en"]);

    s.deliver_ai_answer(&asked[0].key, Ok("good morning".into()));
    assert_eq!(value(&s, "A1"), Value::from("good morning"));

    // A failure is an error in the cell, and the same question is not asked again.
    s.execute("cell.set", json!({"cell": "A2", "input": "=DETECTLANGUAGE(\"zzz\")"})).unwrap();
    let asked = s.take_ai_requests();
    s.deliver_ai_answer(&asked[0].key, Err("no key".into()));
    assert_eq!(value(&s, "A2"), Value::Error(CellError::Value));
    assert!(s.take_ai_requests().is_empty());

    // Off again: the formulas fall back to #N/A for what was never answered.
    s.set_ai_functions(false);
    s.execute("cell.set", json!({"cell": "A3", "input": "=COPILOT(\"hi\")"})).unwrap();
    assert_eq!(value(&s, "A3"), Value::Error(CellError::NA));
}
