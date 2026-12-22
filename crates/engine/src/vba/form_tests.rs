// SPDX-License-Identifier: MIT OR Apache-2.0
//! Macros that show a UserForm. `testdata/user_forms.bin` is a project written for these tests:
//! `NewOrder` shows `frmOrder` and writes a row with what it holds; `ShowOptions` shows
//! `frmOptions`, with pages and a scroll bar.

use std::sync::Arc;

use serde_json::{Value as Json, json};

use crate::Session;

fn workbook() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.insertSheet", json!({"name": "Extras"})).unwrap();
    for (i, t) in ["Cable", "Bag", "Manual", "Stand"].iter().enumerate() {
        s.execute("cell.set", json!({"cell": format!("A{}", i + 1), "value": t})).unwrap();
    }
    s.execute("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
    let d = s.active_mut().unwrap();
    Arc::make_mut(&mut d.wb).vba_project = Some(Arc::new(include_bytes!("testdata/user_forms.bin").to_vec()));
    s
}

fn text(s: &Session, a1: &str) -> String {
    let d = s.doc().unwrap();
    crate::display::value_text(&d.wb, d.wb.active().unwrap(), celdas_core::CellRef::parse(a1).unwrap())
}

fn run(s: &mut Session, procedure: &str) -> Json {
    s.execute("vba.run", json!({"procedure": procedure, "ask": true})).unwrap()["asking"].take()
}

fn answer(s: &mut Session, a: Json) -> Json {
    s.execute("vba.answer", json!({"answer": a})).unwrap()
}

fn control<'a>(q: &'a Json, name: &str) -> &'a Json {
    q["controls"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap()
}

#[test]
fn a_form_is_filled_in_and_the_macro_writes_it_in_one_step() {
    let mut s = workbook();
    let before = s.doc().unwrap().undo.len();
    let q = run(&mut s, "NewOrder");
    assert_eq!((&q["kind"], &q["caption"], &q["focus"]), (&json!("form"), &json!("New order"), &json!("txtCustomer")));
    assert_eq!(control(&q, "lstExtras")["rows"], json!([["Cable"], ["Bag"], ["Manual"], ["Stand"]]));
    assert_eq!((&control(&q, "cboProduct")["text"], &control(&q, "optStandard")["value"]), (&json!("Desk"), &json!(true)));
    assert_eq!((&control(&q, "optExpress")["parent"], &control(&q, "spnUnits")["events"]), (&json!("fraDelivery"), &json!(["change"])));
    // OK without a name: the macro says so and the form stays, with the focus where it put it.
    let q = answer(&mut s, json!({"click": "cmdOK"}))["asking"].take();
    assert_eq!((&q["messages"][0]["text"], &q["focus"]), (&json!("Write the customer's name."), &json!("txtCustomer")));
    let q = answer(
        &mut s,
        json!([{"set": "txtCustomer", "value": "Ada"}, {"spin": "spnUnits", "up": true}, {"keypress": "txtUnits", "key": "x", "at": [1, 0]}]),
    );
    let q = &q["asking"];
    assert_eq!((&q["messages"], &control(q, "txtUnits")["text"]), (&json!([]), &json!("2")));
    let r = answer(
        &mut s,
        json!([{"set": "cboProduct", "value": 2}, {"set": "optExpress", "value": true}, {"set": "lstExtras", "value": [0, 3]}, {"click": "cmdOK"}]),
    );
    assert_eq!(r["command"], "vba.run");
    assert_eq!(["A2", "B2", "C2", "D2", "E2", "F2"].map(|a| text(&s, a)), ["Ada", "Lamp", "2", "Express", "FALSE", "Cable;Stand;"]);
    assert_eq!(s.doc().unwrap().undo.len(), before + 1);
}

#[test]
fn pages_and_bars_answer_and_what_is_hidden_does_not() {
    let mut s = workbook();
    let q = run(&mut s, "ShowOptions");
    let page = control(&q, "Page2");
    assert_eq!((&page["caption"], &page["usable"], &control(&q, "txtPassword")["password"]), (&json!("Security"), &json!(false), &json!("*")));
    let bad = |s: &mut Session, a: Json| s.execute("vba.answer", json!({"answer": a})).unwrap_err().to_string();
    assert!(bad(&mut s, json!({"set": "txtPassword", "value": "x"})).contains("can't be used now"));
    assert!(bad(&mut s, json!({"set": "scrZoom", "value": 9})).contains("doesn't take"));
    let q = answer(&mut s, json!([{"set": "scrZoom", "value": 150}, {"set": "mpg", "value": 1}]));
    assert_eq!(control(&q["asking"], "lblZoom")["caption"], "Zoom: 150 %");
    assert!(control(&q["asking"], "txtPassword").get("usable").is_none());
    assert_eq!(answer(&mut s, json!({"close": true}))["procedure"], "ShowOptions");
}

#[test]
fn with_nobody_there_a_form_is_an_error_that_changes_nothing() {
    let mut s = workbook();
    let e = s.execute("vba.run", json!({"procedure": "NewOrder"})).unwrap_err().to_string();
    assert!(e.contains("needs somebody to answer it"), "{e}");
    let list = s.execute("vba.list", json!({})).unwrap();
    let names: Vec<&str> = list["procedures"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(names, ["NewOrder", "ShowOptions"]);
}

#[test]
fn a_form_is_debugged_edited_and_kept_in_the_file() {
    let mut s = workbook();
    let r = s.execute("vba.debug", json!({"action": "start", "procedure": "ShowOptions", "ask": true})).unwrap();
    assert_eq!(r["state"], "paused");
    let r = s.execute("vba.debug", json!({"action": "step", "kind": "continue"})).unwrap();
    assert_eq!((&r["state"], &r["asking"]["kind"]), (&json!("asking"), &json!("form")));
    assert_eq!(answer(&mut s, json!({"click": "cmdClose"}))["state"], "finished");
    // The code of a form changes without its design being lost.
    s.execute("vba.save", json!({"module": "frmOptions", "code": "Private Sub cmdClose_Click()\nRange(\"A1\").Value = \"bye\"\nHide\nEnd Sub\n"}))
        .unwrap();
    run(&mut s, "ShowOptions");
    answer(&mut s, json!({"click": "cmdClose"}));
    assert_eq!(text(&s, "A1"), "bye");
}
