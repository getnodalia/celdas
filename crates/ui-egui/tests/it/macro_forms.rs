//! The window of a UserForm that a macro shows: what the person does reaches its code.

use std::sync::Arc;

use celdas_engine::Session;
use celdas_engine::core::CellRef;
use celdas_ui_egui::{Services, SheetApp, macro_ui};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value as Json, json};

type Harness = egui_kittest::Harness<'static, SheetApp>;

/// A workbook with the forms of the engine's tests, which has just run `procedure`.
fn showing(procedure: &str) -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("home.insertSheet", json!({"name": "Extras"})).unwrap();
    for (i, t) in ["Cable", "Bag", "Manual", "Stand"].iter().enumerate() {
        session.execute("cell.set", json!({"cell": format!("A{}", i + 1), "value": t})).unwrap();
    }
    session.execute("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
    let project = include_bytes!("../../../engine/src/vba/testdata/user_forms.bin").to_vec();
    Arc::make_mut(&mut session.active_mut().unwrap().wb).vba_project = Some(Arc::new(project));
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        SheetApp::new(session, Services::default()),
    );
    h.run_steps(4);
    macro_ui::call(h.state_mut(), "Run Macro", "vba.run", json!({"procedure": procedure}));
    h.run_steps(4);
    h
}

fn asks(h: &Harness) -> Option<&Json> {
    h.state().session.vba_question()
}

/// A control of the form as the macro has it.
fn control(h: &Harness, name: &str) -> Json {
    asks(h).unwrap()["controls"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap().clone()
}

fn cells(h: &Harness, all: [&str; 6]) -> [String; 6] {
    let sheet = h.state().session.active().unwrap().wb.active().unwrap();
    all.map(|a| sheet.value(CellRef::parse(a).unwrap()).display())
}

fn key(h: &mut Harness, key: Key) {
    h.input_mut().events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(4);
}

fn write(h: &mut Harness, text: &str) {
    h.input_mut().events.push(Event::Text(text.into()));
    h.run_steps(4);
}

fn click(h: &mut Harness, label: &str) {
    h.get_all_by_label(label).last().unwrap().click();
    h.run_steps(4);
}

#[test]
fn a_form_is_filled_in_with_the_mouse_and_the_keyboard() {
    let mut h = showing("NewOrder");
    assert!(h.query_all_by_label("New order").next().is_some());
    // The keyboard is where the form puts it; Enter is its OK, which refuses an order with no name.
    key(&mut h, Key::Enter);
    assert!(h.query_all_by_label("Write the customer's name.").next().is_some());
    click(&mut h, "OK");
    write(&mut h, "Ada");
    assert_eq!(control(&h, "txtCustomer")["text"], "", "nobody listens to it, so it waits");
    click(&mut h, "spnUnits +");
    assert_eq!((control(&h, "txtCustomer")["text"].clone(), control(&h, "txtUnits")["text"].clone()), (json!("Ada"), json!("2")));
    click(&mut h, "Express");
    click(&mut h, "Cable");
    click(&mut h, "Stand");
    key(&mut h, Key::Enter);
    assert!(asks(&h).is_none());
    assert_eq!(cells(&h, ["A2", "B2", "C2", "D2", "E2", "F2"]), ["Ada", "Desk", "2", "Express", "FALSE", "Cable;Stand;"]);
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!(cells(&h, ["A2", "B2", "C2", "D2", "E2", "F2"]).concat(), "", "one step to undo");
}

#[test]
fn code_can_refuse_what_is_typed() {
    let mut h = showing("NewOrder");
    // Tab goes on to the product and then to the units, whose code only takes digits.
    while asks(&h).unwrap()["focus"] != "txtUnits" {
        let before = asks(&h).unwrap()["focus"].clone();
        let at = h.get_all_by_role(egui::accesskit::Role::TextInput).last().unwrap();
        at.focus();
        h.run_steps(3);
        write(&mut h, "x5");
        assert_ne!(asks(&h).unwrap()["focus"], before);
    }
    let units = control(&h, "txtUnits")["text"].as_str().unwrap().to_string();
    assert!(units.contains('5') && !units.contains('x'), "{units}");
}

#[test]
fn escape_and_the_close_button_leave_without_writing() {
    let mut h = showing("NewOrder");
    key(&mut h, Key::Escape);
    assert!(asks(&h).is_none());
    assert_eq!(cells(&h, ["A2", "B2", "C2", "D2", "E2", "F2"]).concat(), "");
    macro_ui::call(h.state_mut(), "Run Macro", "vba.run", json!({"procedure": "NewOrder"}));
    h.run_steps(4);
    assert!(asks(&h).is_some());
    click(&mut h, "Stop Macro");
    assert!(asks(&h).is_none());
}

#[test]
fn a_page_shows_its_controls_once_it_is_picked() {
    let mut h = showing("ShowOptions");
    assert!(h.query_all_by_label("Security").next().is_some());
    assert_eq!(control(&h, "txtPassword")["usable"], false);
    click(&mut h, "Security");
    assert!(control(&h, "txtPassword").get("usable").is_none());
    click(&mut h, "Close");
    assert!(asks(&h).is_none());
}
