//! Data Validation's lists that drop down: choosing from one changes the fields below it.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn choosing_what_to_allow_from_the_list_changes_the_fields() {
    let mut s = Session::new();
    s.new_workbook();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        SheetApp::new(s, celdas_ui_egui::Services::default()),
    );
    h.state_mut().open_dialog("dataValidation", json!({}));
    h.run_steps(3);
    let button = h.get_by_label("Allow: List").rect();
    h.get_by_label("Allow: List").click();
    h.run_steps(3);
    let option = h.get_by_label("Any value").rect();
    assert!(option.top() >= button.bottom() && option.top() < button.bottom() + 16.0, "the list drops from its button: {option} {button}");
    assert!((option.left() - button.left()).abs() < 12.0, "the list is under its button: {option} {button}");
    h.get_by_label("Whole number").click();
    h.run_steps(3);
    h.get_by_label("Allow: Whole number");
    assert!(h.query_all_by_label("Minimum:").next().is_some(), "no Minimum: box");
    assert!(h.query_all_by_label("Maximum:").next().is_some(), "no Maximum: box");
}

/// Escape and Enter in the open list are for the list, not for the dialog under it.
#[test]
fn keys_in_the_open_list_stay_in_the_list() {
    let mut s = Session::new();
    s.new_workbook();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        SheetApp::new(s, celdas_ui_egui::Services::default()),
    );
    h.state_mut().open_dialog("dataValidation", json!({}));
    h.run_steps(3);
    h.get_by_label("Allow: List").click();
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Any value").is_none(), "Escape closes the list");
    assert!(h.state().dialog.is_some(), "Escape in the list left the dialog open");

    h.get_by_label("Allow: List").click();
    h.run_steps(3);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.state().dialog.is_some(), "Enter in the list chose and left the dialog open");
    h.get_by_label("Allow: Whole number");
}
