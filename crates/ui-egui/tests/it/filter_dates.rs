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
    h.run_steps(2);
    h.get_by_label("Tomorrow").click();
    h.run_steps(3);
    assert_eq!(hidden(&h), [true, false, true]);
    assert!(h.state().grid.filter_menu.is_none(), "picking a period closes the menu");
    // Opened again, the menu shows the periods, and the filter can go.
    open(&mut h, 0);
    h.get_by_label("Clear Filter").click();
    h.run_steps(3);
    assert_eq!(hidden(&h), [false, false, false]);
}

#[test]
fn a_column_of_text_has_no_date_filters() {
    let h = menu_on(1);
    assert!(h.query_by_label("Date Filters").is_none());
}
