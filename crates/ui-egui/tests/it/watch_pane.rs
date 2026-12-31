//! The Watch Window: it watches the active cell, shows its value and formula, and forgets it.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn pane_open() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("range.setValues", json!({"range": "A1", "values": [[20, "=A1*2"]]})).unwrap();
    session.execute("selection.set", json!({"cell": "B1"})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1000.0, 500.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(3);
    h.state_mut().grid.pane = Some("watch".into());
    h.run_steps(4);
    h
}

fn watched(h: &mut Harness) -> usize {
    h.state_mut().session.run("formulas.watchWindow", json!({})).unwrap().as_array().unwrap().len()
}

fn click(h: &mut Harness, pos: egui::Pos2) {
    h.input_mut().events.push(egui::Event::PointerMoved(pos));
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_steps(3);
}

#[test]
fn the_active_cell_is_watched_and_forgotten() {
    let mut h = pane_open();
    assert_eq!(watched(&mut h), 0);

    let add = h.get_by_label("Add Watch (active cell)").rect().center();
    click(&mut h, add);
    assert_eq!(watched(&mut h), 1);

    // The ribbon has a Delete of its own, wider than the pane's.
    let delete = h.query_all_by_label("Delete").find(|n| n.rect().width() <= 20.0).map(|n| n.rect().center()).unwrap();
    click(&mut h, delete);
    assert_eq!(watched(&mut h), 0);
}

/// Every other line is shaded in both themes. The dark theme's shade adds light to what is under
/// it, which a colour with plain transparency loses.
#[test]
fn every_other_line_is_shaded_in_both_themes() {
    for dark in [false, true] {
        let mut h = pane_open();
        h.state_mut().ui.dark = dark;
        h.state_mut().session.run("formulas.watchWindow", json!({"add": "Sheet1!B1"})).unwrap();
        h.run_steps(4);
        let shade = h.ctx.global_style().visuals.faint_bg_color;
        let shaded = h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == shade));
        assert!(shaded, "dark = {dark}: no line is shaded with {shade:?}");
    }
}
