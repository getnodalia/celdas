//! Forms made only of choices and ticks: the marks follow the dialog's values, and OK runs what they say.

use celdas_ui_egui::control::handle;
use egui::accesskit::{Role, Toggled};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

fn toggled(h: &egui_kittest::Harness<'static, celdas_ui_egui::SheetApp>, role: Role, label: &str) -> Option<Toggled> {
    h.get_by_role_and_label(role, label).accesskit_node().toggled()
}

#[test]
fn a_choice_marked_by_a_press_or_over_the_control_channel_is_the_one_ok_runs() {
    let mut h = crate::support::blank_harness(6);
    h.state_mut().run("cell.set", json!({"cell": "A1", "input": "one"})).unwrap();
    h.state_mut().run("cell.set", json!({"cell": "B1", "input": "two"})).unwrap();
    h.state_mut().open_dialog("deleteCells", json!({}));
    h.run_steps(6);
    assert_eq!(toggled(&h, Role::RadioButton, "Shift cells up"), Some(Toggled::True));
    let ctx = h.ctx.clone();
    handle(h.state_mut(), &ctx, "ui.dialog.set", &json!({"field": "shift", "value": "column"}));
    h.run_steps(4);
    assert_eq!(toggled(&h, Role::RadioButton, "Entire column"), Some(Toggled::True));
    assert_eq!(toggled(&h, Role::RadioButton, "Shift cells up"), Some(Toggled::False));
    h.get_by_role_and_label(Role::RadioButton, "Shift cells left").click();
    h.run_steps(4);
    assert_eq!(h.state().dialog.as_ref().unwrap().values["shift"], json!("left"));
    h.get_by_label("   OK   ").click();
    h.run_steps(6);
    assert!(h.state().dialog.is_none());
    let shown = h.state_mut().run("cell.get", json!({"cell": "A1"})).unwrap();
    assert!(shown.to_string().contains("two"), "{shown}");
}

#[test]
fn a_tick_is_kept_in_the_dialog_values() {
    let mut h = crate::support::blank_harness(6);
    h.state_mut().open_dialog("arrangeAll", json!({}));
    h.run_steps(6);
    let name = "Windows of active workbook";
    assert_eq!(toggled(&h, Role::CheckBox, name), Some(Toggled::False));
    h.get_by_role_and_label(Role::CheckBox, name).click();
    h.run_steps(4);
    assert_eq!(h.state().dialog.as_ref().unwrap().values["activeWorkbook"], json!(true));
    assert_eq!(toggled(&h, Role::CheckBox, name), Some(Toggled::True));
}
