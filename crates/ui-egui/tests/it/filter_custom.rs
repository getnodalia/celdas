//! Text and Number Filters of the filter menu, and the Custom AutoFilter and Top 10 dialogs.

use celdas_engine::Session;
use celdas_engine::model::FilterCriterion;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

/// A1:B5 holds a header, numbers 10, 20, 30, 40 and the names apple, banana, cherry, mango.
fn menu_on(col: u32) -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session
        .execute(
            "range.setValues",
            json!({"range": "A1", "values": [["Qty", "Fruit"], [10, "apple"], [20, "banana"], [30, "cherry"], [40, "mango"]]}),
        )
        .unwrap();
    session.execute("data.filter", json!({"range": "A1:B5"})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(4);
    open(&mut h, col);
    h
}

fn open(h: &mut Harness, col: u32) {
    h.state_mut().grid.filter_menu = Some((col, 0, egui::pos2(200.0, 200.0)));
    h.run_steps(3);
}

fn click(h: &mut Harness, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

/// The dialog's n-th text box, found by the heading that labels it.
fn text_box<'a>(h: &'a Harness, heading: &'a str, n: usize) -> egui_kittest::Node<'a> {
    h.get_all_by_role_and_label(egui::Role::TextInput, heading).nth(n).unwrap()
}

fn type_in(h: &mut Harness, n: usize, text: &str) {
    text_box(h, "Show rows where:", n).click();
    h.run_steps(2);
    h.event(egui::Event::Text(text.into()));
    h.run_steps(2);
}

fn hidden(h: &Harness) -> Vec<bool> {
    let sh = h.state().session.active().unwrap().wb.active().unwrap();
    (1..=4).map(|r| sh.is_row_hidden(r)).collect()
}

fn criterion(h: &Harness) -> Option<FilterCriterion> {
    let sh = h.state().session.active()?.wb.active()?;
    Some(sh.autofilter.as_ref()?.criteria.first()?.1.clone())
}

fn pair(op: &str, value: &str) -> (String, String) {
    (op.to_string(), value.to_string())
}

#[test]
fn a_column_of_numbers_has_number_filters_and_one_of_text_has_text_filters() {
    let mut h = menu_on(0);
    assert!(h.query_by_label("Text Filters").is_none());
    click(&mut h, "Number Filters");
    assert!(h.query_by_label("Between…").is_some());
    assert!(h.query_by_label("Begins With…").is_none());

    let mut h = menu_on(1);
    assert!(h.query_by_label("Number Filters").is_none());
    click(&mut h, "Text Filters");
    assert!(h.query_by_label("Begins With…").is_some());
    assert!(h.query_by_label("Above Average").is_none());
}

#[test]
fn greater_than_opens_the_custom_autofilter_and_applies() {
    let mut h = menu_on(0);
    click(&mut h, "Number Filters");
    click(&mut h, "Greater Than…");
    assert!(h.state().grid.filter_menu.is_none(), "the dialog replaces the menu");
    assert!(h.query_all_by_label("Custom AutoFilter").next().is_some());
    type_in(&mut h, 0, "15");
    click(&mut h, "   OK   ");
    assert_eq!(hidden(&h), [true, false, false, false]);
    assert_eq!(criterion(&h), Some(FilterCriterion::Custom { a: pair(">", "15"), b: None, and: true }));
}

#[test]
fn between_asks_for_both_ends() {
    let mut h = menu_on(0);
    click(&mut h, "Number Filters");
    click(&mut h, "Between…");
    type_in(&mut h, 0, "20");
    type_in(&mut h, 1, "30");
    click(&mut h, "   OK   ");
    assert_eq!(hidden(&h), [true, false, false, true]);
}

#[test]
fn or_keeps_either_condition() {
    let mut h = menu_on(0);
    click(&mut h, "Number Filters");
    click(&mut h, "Between…");
    click(&mut h, "Or");
    type_in(&mut h, 0, "40");
    type_in(&mut h, 1, "10");
    click(&mut h, "   OK   ");
    assert_eq!(hidden(&h), [false, true, true, false], ">= 40 or <= 10 keeps the ends");
}

#[test]
fn contains_is_stored_as_excel_stores_it_and_is_shown_again() {
    let mut h = menu_on(1);
    click(&mut h, "Text Filters");
    click(&mut h, "Contains…");
    type_in(&mut h, 0, "an");
    click(&mut h, "   OK   ");
    assert_eq!(hidden(&h), [true, false, true, false]);
    assert_eq!(criterion(&h), Some(FilterCriterion::Custom { a: pair("=", "*an*"), b: None, and: true }));
    // Opened again, the dialog shows the condition, and OK keeps it.
    open(&mut h, 1);
    click(&mut h, "Text Filters");
    click(&mut h, "Custom Filter…");
    assert_eq!(h.get_all_by_role(egui::Role::ComboBox).next().unwrap().value().as_deref(), Some("contains"));
    click(&mut h, "   OK   ");
    assert_eq!(criterion(&h), Some(FilterCriterion::Custom { a: pair("=", "*an*"), b: None, and: true }));
}

#[test]
fn does_not_begin_with_hides_the_matches() {
    let mut h = menu_on(1);
    click(&mut h, "Text Filters");
    click(&mut h, "Custom Filter…");
    h.get_all_by_role(egui::Role::ComboBox).next().unwrap().click();
    h.run_steps(3);
    click(&mut h, "does not begin with");
    type_in(&mut h, 0, "b");
    click(&mut h, "   OK   ");
    assert_eq!(hidden(&h), [false, true, false, false]);
}

#[test]
fn top_ten_takes_a_count() {
    let mut h = menu_on(0);
    click(&mut h, "Number Filters");
    click(&mut h, "Top 10…");
    text_box(&h, "Show", 0).click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("2".into()));
    h.run_steps(2);
    click(&mut h, "   OK   ");
    assert_eq!(hidden(&h), [true, true, false, false]);
}

#[test]
fn below_average_applies_at_once() {
    let mut h = menu_on(0);
    click(&mut h, "Number Filters");
    click(&mut h, "Below Average");
    assert_eq!(hidden(&h), [false, false, true, true]);
    assert!(h.state().grid.filter_menu.is_none());
}
