//! Forms with text boxes: the first one has the keyboard with its text chosen, typing replaces it,
//! and Enter runs what the boxes say.

use celdas_ui_egui::control::handle;
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

fn value(h: &egui_kittest::Harness<'static, celdas_ui_egui::SheetApp>, label: &str) -> String {
    h.get_by_role_and_label(Role::TextInput, label).accesskit_node().value().unwrap_or_default()
}

#[test]
fn typing_replaces_the_first_box_and_enter_runs_it() {
    let mut h = crate::support::blank_harness(6);
    h.state_mut().open_dialog("renameSheet", json!({}));
    h.run_steps(6);
    assert_eq!(value(&h, "Name:"), "Sheet1");
    h.event(egui::Event::Text("Budget".into()));
    h.run_steps(3);
    assert_eq!(value(&h, "Name:"), "Budget");
    h.key_press(egui::Key::Enter);
    h.run_steps(6);
    assert!(h.state().dialog.is_none());
    let name = h.state().session.active().and_then(|d| d.wb.active().map(|s| s.name.clone()));
    assert_eq!(name.as_deref(), Some("Budget"));
}

#[test]
fn a_box_follows_the_control_channel() {
    let mut h = crate::support::blank_harness(6);
    h.state_mut().open_dialog("sparkline", json!({}));
    h.run_steps(6);
    let ctx = h.ctx.clone();
    handle(h.state_mut(), &ctx, "ui.dialog.set", &json!({"field": "range", "value": "B1:E1"}));
    h.run_steps(3);
    assert_eq!(value(&h, "Data Range:"), "B1:E1");
    assert_eq!(h.state().dialog.as_ref().unwrap().values["range"], json!("B1:E1"));
}

#[test]
fn the_first_box_keeps_the_keyboard_when_a_pass_leaves_the_dialog_out_as_it_opens() {
    let mut h = crate::support::blank_harness(6);
    h.state_mut().open_dialog("renameSheet", json!({}));
    h.run_steps(1);
    let dialog = h.state_mut().dialog.take();
    h.run_steps(1);
    h.state_mut().dialog = dialog;
    h.run_steps(5);
    h.event(egui::Event::Text("Budget".into()));
    h.run_steps(3);
    assert_eq!(value(&h, "Name:"), "Budget");
}
