//! The filter menu of a column of dates offers periods, as Excel's Date Filters.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

/// A1:A4 holds a header, today, tomorrow and a day long ago; B is text. The menu is open on `col`.
fn menu_on(col: u32) -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session
        .execute("range.setValues", json!({"range": "A1", "values": [["When", "What"], ["=TODAY()", "a"], ["=TODAY()+1", "b"], [36526, "c"]]}))
        .unwrap();
    session.execute("home.numberFormat", json!({"range": "A2:A4", "format": "yyyy-mm-dd"})).unwrap();
    session.execute("data.filter", json!({"range": "A1:B4"})).unwrap();
    harness(session, col)
}

fn harness(session: Session, col: u32) -> Harness {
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

fn hidden(h: &Harness) -> Vec<bool> {
    let sh = h.state().session.active().unwrap().wb.active().unwrap();
    (1..=3).map(|r| sh.is_row_hidden(r)).collect()
}

#[test]
fn a_period_filters_the_column_and_can_be_cleared() {
    let mut h = menu_on(0);
    h.get_by_label("Date Filters").click();
    // The menu grows to hold the periods; a click needs it to have settled.
    h.run_steps(4);
    h.get_by_label("Tomorrow").click();
    h.run_steps(3);
    assert_eq!(hidden(&h), [true, false, true]);
    assert!(h.state().grid.filter_menu.is_none(), "picking a period closes the menu");
    // Opened again, the menu shows the periods, and the filter can go.
    open(&mut h, 0);
    h.run_steps(2);
    h.get_by_label("Clear Filter").click();
    h.run_steps(3);
    assert_eq!(hidden(&h), [false, false, false]);
}

#[test]
fn a_column_of_text_has_no_date_filters() {
    let h = menu_on(1);
    assert!(h.query_by_label("Date Filters").is_none());
}

/// A1:A5 holds a header, 5 January and 10 February 2025, 1 March 2026 and a text.
fn tree_menu() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("range.setValues", json!({"range": "A1", "values": [["When"], [45662], [45698], [46082], ["soon"]]})).unwrap();
    session.execute("home.numberFormat", json!({"range": "A2:A4", "format": "yyyy-mm-dd"})).unwrap();
    session.execute("data.filter", json!({"range": "A1:A5"})).unwrap();
    harness(session, 0)
}

fn hidden4(h: &Harness) -> Vec<bool> {
    let sh = h.state().session.active().unwrap().wb.active().unwrap();
    (1..=4).map(|r| sh.is_row_hidden(r)).collect()
}

fn click(h: &mut Harness, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

#[test]
fn a_column_of_dates_lists_years_then_months_then_days() {
    let mut h = tree_menu();
    assert!(h.query_by_label("January").is_none(), "years start closed");
    assert!(h.query_by_label("2025-01-05").is_none(), "dates are not listed one by one");
    assert!(h.query_by_label("soon").is_some(), "what is not a date keeps its own line");
    click(&mut h, "Expand 2025");
    click(&mut h, "Expand January 2025");
    assert!(h.query_by_label("February").is_some());
    assert!(h.query_by_label("5").is_some());
}

#[test]
fn unchecking_a_year_filters_by_the_years_left() {
    let mut h = tree_menu();
    click(&mut h, "2026");
    click(&mut h, "Apply");
    assert_eq!(hidden4(&h), [false, false, true, false]);
    assert_eq!(criterion(&h), Some((vec![vec![2025]], vec!["soon".to_string()])));
}

#[test]
fn unchecking_a_month_keeps_the_other_months_of_its_year() {
    let mut h = tree_menu();
    click(&mut h, "Expand 2025");
    click(&mut h, "February");
    click(&mut h, "Apply");
    assert_eq!(hidden4(&h), [false, true, false, false]);
    assert_eq!(criterion(&h), Some((vec![vec![2025, 1], vec![2026]], vec!["soon".to_string()])));
    // Opened again, the tree shows what is filtered.
    open(&mut h, 0);
    click(&mut h, "Apply");
    assert_eq!(hidden4(&h), [false, true, false, false]);
}

fn criterion(h: &Harness) -> Option<(Vec<Vec<u32>>, Vec<String>)> {
    let sh = h.state().session.active()?.wb.active()?;
    match &sh.autofilter.as_ref()?.criteria.first()?.1 {
        celdas_engine::model::FilterCriterion::Dates { groups, values, .. } => Some((groups.clone(), values.clone())),
        _ => None,
    }
}

#[test]
fn before_takes_a_typed_date_and_shows_it_again() {
    let mut h = tree_menu();
    click(&mut h, "Date Filters");
    click(&mut h, "Before…");
    h.get_all_by_role_and_label(egui::Role::TextInput, "Show rows where:").next().unwrap().click();
    h.run_steps(2);
    h.event(egui::Event::Text("2025-02-01".into()));
    h.run_steps(2);
    click(&mut h, "   OK   ");
    assert_eq!(hidden4(&h), [false, true, true, true]);
    open(&mut h, 0);
    click(&mut h, "Date Filters");
    click(&mut h, "Custom Filter…");
    let shown = h.get_all_by_role_and_label(egui::Role::TextInput, "Show rows where:").next().unwrap().value();
    assert_eq!(shown.as_deref(), Some("2025-02-01"));
}
