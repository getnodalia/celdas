//! Spelling: a suggestion is chosen, then written over the word it replaces.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn a_chosen_suggestion_replaces_the_word() {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "Helo"})).unwrap();
    // The word list is the system's: without one there is nothing to suggest.
    if s.execute("review.spelling", json!({})).is_err() {
        return;
    }
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        crate::common::app(s),
    );
    h.state_mut().open_dialog("spelling", json!({}));
    h.run_steps(4);
    h.get_by_label("Hello").click();
    h.run_steps(3);
    h.get_by_label("Change").click();
    h.run_steps(3);
    let cell = h.state_mut().session.execute("cell.get", json!({"cell": "A1"})).unwrap();
    assert_eq!(cell["input"], json!("Hello"), "{cell}");
}
