//! Pivot field buttons use the surface color for the active theme.

use celdas_engine::Session;
use celdas_ui_egui::{SheetApp, theme};
use egui::{Color32, RawInput, Rect, Shape, pos2, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::json;

/// Builds a pivot report at D3 and returns the painted shapes after six frames in the caller's light or dark mode.
fn render_pivot_field_buttons(dark: bool) -> Vec<Shape> {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("range.setValues", json!({"range": "A1", "values": [["Region", "Sales"], ["East", 100], ["West", 80]]})).unwrap();
    session
        .execute("insert.pivotTable", json!({"source": "Sheet1!A1:B3", "destination": "Sheet1!D3", "rows": ["Region"], "values": ["Sales"]}))
        .unwrap();
    session.execute("selection.set", json!({"cell": "D3"})).unwrap();

    let mut app = crate::common::app(session);
    app.ui.dark = dark;
    let ctx = egui::Context::default();
    let mut output = egui::FullOutput::default();
    for _ in 0..6 {
        output = ctx.run_ui(RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 800.0))), ..Default::default() }, |ui| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        });
        output.textures_delta.clear();
    }
    output.shapes.into_iter().map(|shape| shape.shape).collect()
}

fn field_button_fill(shapes: &[Shape], label: &str) -> Color32 {
    let text = shapes
        .iter()
        .find_map(|shape| match shape {
            Shape::Text(text) if text.galley.text() == label => Some(text),
            _ => None,
        })
        .unwrap_or_else(|| panic!("pivot field button {label:?} was not painted"));
    let text_rect = text.galley.rect.translate(text.pos.to_vec2());
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(rect) if rect.rect.contains(text_rect.center()) => Some(rect),
            _ => None,
        })
        .min_by(|a, b| a.rect.area().total_cmp(&b.rect.area()))
        .unwrap_or_else(|| panic!("pivot field button {label:?} has no painted background"))
        .fill
}

#[test]
fn pivot_field_button_surfaces_follow_the_active_theme() {
    for (dark, expected) in [(false, theme::Tokens::light().ribbon), (true, theme::Tokens::dark().ribbon)] {
        let shapes = render_pivot_field_buttons(dark);
        assert_eq!(field_button_fill(&shapes, "Region ▾"), expected, "dark mode: {dark}");
    }
}

/// Region and Product in the rows and the sum of Sales, with the pane open.
fn pane() -> egui_kittest::Harness<'static, SheetApp> {
    let mut session = Session::new();
    session.new_workbook();
    session
        .execute(
            "range.setValues",
            json!({"range": "A1", "values": [["Region", "Product", "Sales"], ["East", "Pear", 100], ["West", "Pear", 80], ["East", "Fig", 5]]}),
        )
        .unwrap();
    session
        .execute(
            "insert.pivotTable",
            json!({"source": "Sheet1!A1:C4", "destination": "Sheet1!E3", "rows": ["Region", "Product"], "values": ["Sales"]}),
        )
        .unwrap();
    session.execute("selection.set", json!({"cell": "E3"})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(4);
    h
}

fn pick(h: &mut egui_kittest::Harness<'static, SheetApp>, menu: &str, item: &str) {
    h.get_by_label(menu).click();
    h.run_steps(3);
    h.get_by_label(item).click();
    h.run_steps(3);
}

#[test]
fn a_field_menu_sorts_by_a_value_and_turns_its_subtotal_off() {
    let mut h = pane();
    let first = |h: &egui_kittest::Harness<'static, SheetApp>| {
        let pt = h.state().session.active().unwrap().wb.active().unwrap().pivots[0].clone();
        (pt.rows[0].sort_by.clone(), pt.rows[0].no_subtotal, pt.subtotals_top, pt.repeat_labels)
    };
    pick(&mut h, "Region ▾", "Sort Smallest to Largest: Sum of Sales");
    assert_eq!(first(&h).0.as_deref(), Some("Sum of Sales"));
    pick(&mut h, "Region ▾", "Subtotal");
    assert!(first(&h).1);
    pick(&mut h, "Region ▾", "Subtotal");
    assert!(!first(&h).1 && first(&h).2);
    pick(&mut h, "Report Layout", "Repeat All Item Labels");
    assert!(first(&h).3);
}

#[test]
fn a_field_s_button_opens_its_menu_and_the_menu_moves_it() {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("range.setValues", json!({"range": "A1", "values": [["Region", "Sales"], ["East", 100], ["West", 80]]})).unwrap();
    session
        .execute("insert.pivotTable", json!({"source": "Sheet1!A1:B3", "destination": "Sheet1!D3", "rows": ["Region"], "values": ["Sales"]}))
        .unwrap();
    session.execute("selection.set", json!({"cell": "D3"})).unwrap();
    let mut h = crate::support::harness(session, 6);

    h.get_by_label("Region ▾").click();
    h.run_steps(3);
    h.get_by_label("Move to Column Labels").click();
    h.run_steps(3);

    let info = h.state_mut().session.run("pivot.fields", json!({"pivot": "PivotTable1"})).unwrap();
    let region = info["fields"].as_array().unwrap().iter().find(|f| f["name"] == "Region").unwrap();
    assert_eq!(region["areas"], json!(["columns"]));
}
