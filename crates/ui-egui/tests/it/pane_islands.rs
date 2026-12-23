//! The task panes are islands of their own beside the sheet's (Nodalia Design).

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use celdas_ui_egui::theme::{ISLAND_GAP, ISLAND_RADIUS};
use egui::{Rect, vec2};
use egui_kittest::kittest::Queryable;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

/// The window's right edge: the test harness keeps 8 pt around the app.
const RIGHT: f32 = 1192.0;

fn harness() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    let mut h = crate::common::builder().with_step_dt(1.0 / 60.0).with_size(vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(4);
    h
}

/// The rounded surfaces painted beside the sheet.
fn islands(h: &Harness) -> Vec<Rect> {
    let right = h.state().grid.rect.unwrap().right();
    let shapes = h.output().shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Rect(r) if r.fill.a() == 255 && f32::from(r.corner_radius.nw) == ISLAND_RADIUS && r.rect.height() > 300.0 => Some(r.rect),
        _ => None,
    });
    shapes.filter(|r| r.left() > right).collect()
}

/// `edge` is where the cells end with no pane open: the scroll bar and a gap before `RIGHT`.
fn check(h: &Harness, edge: f32, what: &str) {
    let grid = h.state().grid.rect.unwrap();
    let found = islands(h);
    let [pane] = found[..] else { panic!("{what}: one island beside the sheet, got {found:?}") };
    assert!((RIGHT - pane.right() - ISLAND_GAP).abs() < 1.0, "{what}: a gap from the window's edge, got {pane:?}");
    assert!((pane.left() - grid.right() - (RIGHT - edge)).abs() < 1.0, "{what}: a gap from the sheet at {}, got {pane:?}", grid.right());
    assert!((pane.top() - grid.top()).abs() < 1.0, "{what}: level with the sheet, got {pane:?} and {grid:?}");
    // The sheet tabs close the sheet's island, so the pane goes down as far as they do.
    assert!(pane.bottom() > grid.bottom() + 25.0, "{what}: beside the sheet tabs too, got {pane:?} and {grid:?}");
}

#[test]
fn each_task_pane_is_an_island_beside_the_sheet() {
    for pane in ["comments", "watch", "selection", "formatChart"] {
        let mut h = harness();
        let edge = h.state().grid.rect.unwrap().right();
        h.state_mut().grid.pane = Some(pane.into());
        h.run_steps(4);
        check(&h, edge, pane);
    }
}

#[test]
fn the_pivot_fields_pane_is_an_island_too() {
    let mut h = harness();
    let edge = h.state().grid.rect.unwrap().right();
    let app = h.state_mut();
    app.run("range.setValues", json!({"range": "A1:B3", "values": [["Region", "Sales"], ["North", 10], ["South", 20]]})).unwrap();
    app.run("insert.pivotTable", json!({"source": "Sheet1!$A$1:$B$3", "rows": ["Region"], "values": ["Sales"]})).unwrap();
    app.run("selection.set", json!({"cell": "A3"})).unwrap();
    h.run_steps(4);
    h.get_by_label("PivotTable Fields");
    check(&h, edge, "pivot");
}

#[test]
fn a_comment_is_a_filled_card_with_no_outline() {
    let mut h = harness();
    h.state_mut().run("review.newComment", json!({"cell": "B2", "text": "Check this."})).unwrap();
    h.state_mut().run("review.showComments", json!({"on": true})).unwrap();
    h.run_steps(4);
    let text = h.get_all_by_label("Check this.").map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).unwrap();
    let pane = islands(&h)[0];
    let cards: Vec<_> = h
        .output()
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Rect(r) if r.rect.contains_rect(text) && r.rect.width() < pane.width() - 1.0 && r.rect.height() < 200.0 => Some(r),
            _ => None,
        })
        .collect();
    assert!(cards.iter().any(|r| r.fill.a() == 255), "the comment has a card");
    assert!(cards.iter().all(|r| r.stroke.is_empty()), "the card has no outline");
}
