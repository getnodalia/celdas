//! A dialog with tabs keeps its size when a tab with less in it is picked: the shared OK button
//! stays where it was instead of moving as the window shrinks around its centre.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

#[test]
fn format_cells_ok_stays_put_between_tabs() {
    let mut s = Session::new();
    s.new_workbook();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 1000.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        crate::common::app(s),
    );
    h.state_mut().open_dialog("formatCells", json!({}));
    h.run_steps(6);
    // Visit every tab once so the dialog has reached the size of the biggest one.
    for tab in ["Alignment", "Font", "Border", "Fill", "Protection", "Number"] {
        h.query_all_by_label(tab).last().expect("tab").click();
        h.run_steps(6);
    }
    let ok = |h: &egui_kittest::Harness<'static, SheetApp>| h.query_all_by_label_contains("OK").last().expect("OK").rect();
    let reference = ok(&h);
    for tab in ["Protection", "Alignment", "Number", "Fill"] {
        h.query_all_by_label(tab).last().expect("tab").click();
        h.run_steps(6);
        assert_eq!(ok(&h), reference, "OK moved on the {tab} tab");
    }
}
