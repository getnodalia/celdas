//! The Format Chart Area pane's Colors & Layout buttons recolour and rearrange the chart.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn open() -> (Harness, u32) {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("range.setValues", json!({"range": "A1", "values": [["Quarter", "North", "South"], ["Q1", 10, 30], ["Q2", 30, 10]]})).unwrap();
    session.execute("selection.set", json!({"range": "A1:C3"})).unwrap();
    let chart = session.execute("insert.chart", json!({"type": "column", "at": "E3"})).unwrap();
    let id = chart["chart"].as_u64().unwrap() as u32;
    let mut h = crate::support::harness(session, 4);
    h.state_mut().select_object_id(Some(id));
    h.state_mut().grid.pane = Some("formatChart".into());
    h.run_steps(2);
    h.get_by_role_and_label(Role::DisclosureTriangle, "Colors & Layout").click();
    h.run_steps(2);
    (h, id)
}

fn drawn(h: &Harness, id: u32) -> String {
    let chart = h.state().session.active().unwrap().wb.active().unwrap().charts.iter().find(|c| c.id == id).unwrap().clone();
    format!("{chart:?}")
}

#[test]
fn a_palette_and_a_quick_layout_change_the_chart() {
    let (mut h, id) = open();
    for label in ["Monochrome", "Accent 2", "Layout 1"] {
        let before = drawn(&h, id);
        h.get_by_role_and_label(Role::Button, label).click();
        h.run_steps(2);
        assert_ne!(drawn(&h, id), before, "{label} changes the chart");
    }
}
