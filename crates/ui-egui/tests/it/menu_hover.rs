//! Menu items highlight under the pointer, as in Excel (#1174): no background at rest, the hover
//! background while the pointer is on an item.

use celdas_engine::Session;
use celdas_engine::core::CellRef;
use celdas_ui_egui::{SheetApp, grid};
use egui::{Event, Modifiers, PointerButton, Pos2, Shape, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness() -> Harness {
    let mut s = Session::new();
    s.new_workbook();
    let mut h = crate::common::builder().with_size(egui::vec2(1200.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(s),
    );
    h.run_steps(4);
    h
}

fn cell_center(h: &Harness, cell: &str) -> egui::Rect {
    let app = h.state();
    let sh = app.session.active().unwrap().wb.active().unwrap();
    let geo = grid::Geo::new(sh, app.grid.rect.unwrap(), app.view().scroll);
    geo.cell_rect(sh, CellRef::parse(cell).unwrap())
}

fn right_click(h: &mut Harness, pos: Pos2) {
    h.input_mut().events.push(Event::PointerMoved(pos));
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
}

/// Is a row-sized rectangle in the hovered-widget colour painted under `at`? (The window behind
/// the islands shares Nodalia's hover colour in light mode, so only an item-sized fill counts.)
fn hover_fill_under(h: &Harness, at: Pos2) -> bool {
    let fill = h.ctx.global_style().visuals.widgets.hovered.weak_bg_fill;
    h.output().shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == fill && r.rect.contains(at) && r.rect.height() < 60.0))
}

fn check_item(h: &mut Harness, label: &str) {
    let at = h.get_by_role_and_label(Role::MenuItem, label).rect().center();
    assert!(!hover_fill_under(h, at), "{label} has no background before the pointer is on it");
    h.input_mut().events.push(Event::PointerMoved(at));
    h.run_steps(2);
    assert!(hover_fill_under(h, at), "{label} is highlighted under the pointer");
}

#[test]
fn cell_menu_items_highlight_under_the_pointer() {
    let mut h = harness();
    let pos = cell_center(&h, "C5").center();
    right_click(&mut h, pos);
    assert!(h.state().grid.context_menu.is_some());
    check_item(&mut h, "Copy");
}

#[test]
fn header_menu_items_highlight_under_the_pointer() {
    let mut h = harness();
    let c1 = cell_center(&h, "C1");
    right_click(&mut h, egui::pos2(c1.center().x, c1.top() - 6.0));
    assert!(h.state().grid.header_menu.is_some());
    check_item(&mut h, "Copy");
}
