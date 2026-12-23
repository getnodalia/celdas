//! The command search in the title bar: a field that names itself, as in Letra and Lámina, and
//! only its magnifier where the window is too narrow for the field and the workbook's name.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui::{Rect, vec2};
use egui_kittest::kittest::Queryable;

fn harness(width: f32) -> egui_kittest::Harness<'static, SheetApp> {
    let mut session = Session::new();
    session.new_workbook();
    let mut h = crate::common::builder().with_size(vec2(width, 700.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(&ui.ctx().clone());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(6);
    h
}

fn search_rect(h: &egui_kittest::Harness<'static, SheetApp>) -> Rect {
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Search commands").rect()
}

#[test]
fn the_title_bar_shows_a_search_field_that_opens_the_command_search() {
    let mut h = harness(1280.0);
    let field = search_rect(&h);
    assert!(field.width() >= 150.0, "a field, not an icon: {field:?}");
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Search commands").click();
    h.run_steps(4);
    assert_eq!(h.state().dialog.as_ref().map(|d| d.name.as_str()), Some("commandSearch"));
}

#[test]
fn a_narrow_window_keeps_the_search_as_its_magnifier() {
    let h = harness(760.0);
    let r = search_rect(&h);
    assert!(r.width() <= 32.0, "no room for the field: {r:?}");
    assert!(r.max.x <= 760.0, "inside the window: {r:?}");
}
