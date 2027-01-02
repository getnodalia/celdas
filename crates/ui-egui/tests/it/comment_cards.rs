//! A card of the Comments pane: its cell name goes to the cell, and it takes a reply, resolves,
//! reopens and deletes its comment.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn pane_open() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("review.newComment", json!({"cell": "B2", "text": "Check this figure", "author": "Ana"})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1000.0, 600.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(3);
    h.state_mut().run("review.showComments", json!({"on": true})).unwrap();
    h.run_steps(4);
    h
}

fn comment(h: &Harness) -> Option<celdas_engine::model::Comment> {
    let sheet = h.state().session.active().unwrap().wb.active().unwrap();
    sheet.comments.values().next().cloned()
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

/// Clicks the pane's `label`; the ribbon has some of the same names, left of the pane.
fn press(h: &mut Harness, label: &str) {
    let left = h.state().grid.rect.unwrap().right();
    let at = h.query_all_by_label(label).map(|n| n.rect()).find(|r| r.left() > left && r.top() > 200.0);
    let at = at.unwrap_or_else(|| panic!("no {label} in the pane")).center();
    click(h, at);
}

/// The pane's reply box.
fn field(h: &Harness) -> egui::Pos2 {
    let left = h.state().grid.rect.unwrap().right();
    let boxes = h.query_all_by_role(egui::accesskit::Role::TextInput).map(|n| n.rect());
    boxes.filter(|r| r.left() > left).map(|r| r.center()).next().expect("a reply box")
}

fn key(h: &mut Harness, key: egui::Key) {
    for pressed in [true, false] {
        h.input_mut().events.push(egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: egui::Modifiers::NONE });
    }
    h.run_steps(3);
}

#[test]
fn the_cell_name_goes_to_the_cell() {
    let mut h = pane_open();
    h.state_mut().run("selection.set", json!({"cell": "F9"})).unwrap();
    h.run_steps(2);
    press(&mut h, "B2");
    assert_eq!(h.state().session.active().unwrap().selection.active.a1(), "B2");
}

#[test]
fn a_reply_is_sent_by_enter_and_by_send() {
    let mut h = pane_open();
    let field = field(&h);
    click(&mut h, field);
    h.input_mut().events.push(egui::Event::Text("Done".into()));
    h.run_steps(3);
    key(&mut h, egui::Key::Enter);
    assert_eq!(comment(&h).unwrap().replies.len(), 1);
    let book = h.state().session.active().unwrap();
    assert!(book.wb.active().unwrap().cells.is_empty(), "what was typed stayed out of the sheet");
    assert!(h.state().editor.is_none());

    let again = self::field(&h);
    click(&mut h, again);
    h.input_mut().events.push(egui::Event::Text("Twice".into()));
    h.run_steps(3);
    press(&mut h, "Send");
    let replies = comment(&h).unwrap().replies;
    assert_eq!(replies.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), ["Done", "Twice"]);
}

#[test]
fn a_comment_is_resolved_reopened_and_deleted() {
    let mut h = pane_open();
    press(&mut h, "Resolve");
    assert!(comment(&h).unwrap().resolved);
    press(&mut h, "Reopen");
    assert!(!comment(&h).unwrap().resolved);
    press(&mut h, "Delete");
    assert!(comment(&h).is_none());
}
