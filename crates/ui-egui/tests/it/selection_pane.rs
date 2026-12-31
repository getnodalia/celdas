//! The Selection Pane: its rows select an object, and their buttons reorder and delete it.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn pane_open() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("insert.shape", json!({"kind": "rectangle", "at": "B2", "width": 80, "height": 40})).unwrap();
    session.execute("insert.shape", json!({"kind": "ellipse", "at": "B6", "width": 80, "height": 40})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1000.0, 500.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(3);
    h.state_mut().grid.pane = Some("selection".into());
    h.run_steps(4);
    h
}

fn listed(h: &mut Harness) -> Vec<String> {
    let list = h.state_mut().session.run("arrange.selectionPane", json!({})).unwrap();
    list.as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap_or("").to_string()).collect()
}

/// The pane's buttons labelled `label`, from the top one down. The ribbon has a Delete of its own,
/// wider than the pane's.
fn buttons(h: &Harness, label: &str) -> Vec<egui::Pos2> {
    let mut at: Vec<egui::Pos2> = h.query_all_by_label(label).filter(|n| n.rect().width() <= 20.0).map(|n| n.rect().center()).collect();
    at.sort_by(|a, b| a.y.total_cmp(&b.y));
    at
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
fn a_name_selects_its_object_and_the_buttons_act_on_their_row() {
    let mut h = pane_open();
    let before = listed(&mut h);
    assert_eq!(before.len(), 2, "{before:?}");

    // The topmost object is listed first.
    let top = h.get_by_label(&before[1]).rect().center();
    assert!(top.y < h.get_by_label(&before[0]).rect().center().y);
    assert!(h.state().selected_object.is_none());
    click(&mut h, top);
    assert!(h.state().selected_object.is_some(), "a click on the name selects the object");

    let down = buttons(&h, "Send Backward")[0];
    click(&mut h, down);
    assert_eq!(listed(&mut h), [before[1].clone(), before[0].clone()], "the top one went behind");

    let up = buttons(&h, "Bring Forward")[1];
    click(&mut h, up);
    assert_eq!(listed(&mut h), before, "and came forward again");

    let delete = buttons(&h, "Delete")[0];
    click(&mut h, delete);
    assert_eq!(listed(&mut h), [before[0].clone()], "the row's own object is deleted");
}
