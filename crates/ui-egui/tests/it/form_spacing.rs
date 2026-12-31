//! Forms built from Nodui keep the spacing between fields that the egui forms had.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn fields_after_a_number_keep_the_space_of_the_old_form() {
    let mut s = Session::new();
    s.new_workbook();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        SheetApp::new(s, celdas_ui_egui::Services::default()),
    );
    h.state_mut().open_dialog("pageSetup", json!({}));
    h.run_steps(3);
    let top = |name: &str| h.query_all_by_label(name).map(|n| n.rect().top()).fold(f32::INFINITY, f32::min);
    let step = top("Top margin (in):") - top("Right margin (in):");
    assert!((step - 28.0).abs() < 0.5, "a number is 28 points below the one before it, not {step}");
}
