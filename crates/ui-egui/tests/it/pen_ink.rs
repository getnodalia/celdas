//! Ink drawn with the pen of a tablet, through whole headless frames: every point it reports, each
//! with its pressure, the dot of a tap and its eraser end.

use celdas_engine::Session;
use celdas_engine::cmd::draw::ink_samples;
use celdas_engine::model::ShapeKind;
use celdas_ui_egui::SheetApp;
use egui::{Event, Modifiers, Pen, PenTool, PointerButton, Pos2, pos2, vec2};
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness() -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("draw.pen", json!({"color": "#1F5FC9", "width": 4})).unwrap();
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

fn frame(h: &mut Harness, events: impl IntoIterator<Item = Event>) {
    h.input_mut().events.extend(events);
    h.run_steps(1);
}

fn pen(tool: PenTool, pressure: f32) -> Event {
    Event::Pen(Some(Pen { tool, in_contact: pressure > 0.0, pressure: Some(pressure), ..Default::default() }))
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// `points` reports from `from` to `to` inside one frame, pressing harder on the way.
fn stroke(h: &mut Harness, tool: PenTool, (from, to): (Pos2, Pos2), points: usize) {
    frame(h, [pen(tool, 0.0), Event::PointerMoved(from)]);
    frame(h, [pen(tool, 0.2), button(from, true)]);
    let at = |k: usize| k as f32 / points as f32;
    frame(h, (1..=points).flat_map(|k| [pen(tool, 0.2 + 0.8 * at(k)), Event::PointerMoved(from.lerp(to, at(k)))]));
    frame(h, [pen(tool, 0.0), button(to, false)]);
}

fn strokes(h: &Harness) -> Vec<Vec<([f32; 2], f32)>> {
    let shapes = &h.state().session.active().unwrap().wb.active().unwrap().shapes;
    shapes.iter().filter(|s| s.kind == ShapeKind::Ink).map(ink_samples).collect()
}

#[test]
fn the_pen_of_a_tablet_draws_dots_and_erases() {
    let mut h = harness();
    stroke(&mut h, PenTool::Tip, (pos2(400.0, 400.0), pos2(700.0, 400.0)), 30);
    let drawn = strokes(&h);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0].len(), 31, "the press and every move, not one point a frame");
    assert!(drawn[0].windows(2).all(|p| p[0].1 <= p[1].1), "the pressure grows: {drawn:?}");
    assert!(drawn[0][0].1 < 0.25 && drawn[0][30].1 > 0.95, "{drawn:?}");
    let dot = pos2(550.0, 550.0);
    stroke(&mut h, PenTool::Tip, (dot, dot), 0);
    assert_eq!(strokes(&h).len(), 2, "a tap leaves a dot");
    // Down through the line inside one frame, with the pen still in hand.
    stroke(&mut h, PenTool::Eraser, (pos2(550.0, 340.0), pos2(550.0, 460.0)), 60);
    assert_eq!(strokes(&h).len(), 1, "the line is gone, the dot stays");
    assert_eq!(h.state().session.draw_tool, "pen");
}
