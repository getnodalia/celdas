//! Frame and command times on one real workbook (release build, no window, no GPU):
//! `cargo run --release -p celdas-ui-egui --example frame_bench -- file.xlsx [--sheet name]`
//!
//! A frame is the app's own logic and layout plus tessellation, so 60 fps needs it under 16 ms.
//! Every step prints its median and worst time; an edit is timed through the frame that shows it.

#![allow(clippy::disallowed_methods)] // a native-only benchmark: wasm never runs it

use std::time::Instant;

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use egui_kittest::Harness;
use serde_json::{Value, json};

fn frame(h: &mut Harness<'_, SheetApp>) -> f64 {
    let t = Instant::now();
    h.step();
    let out = h.output();
    let shapes = out.shapes.clone();
    std::hint::black_box(h.ctx.tessellate(shapes, 1.0));
    t.elapsed().as_secs_f64() * 1e3
}

fn report(name: &str, mut ms: Vec<f64>) {
    ms.sort_by(f64::total_cmp);
    let mid = ms.get(ms.len() / 2).copied().unwrap_or(0.0);
    let worst = ms.last().copied().unwrap_or(0.0);
    println!("{name:<34} median {mid:>9.1} ms   worst {worst:>9.1} ms");
}

fn command(h: &mut Harness<'_, SheetApp>, id: &str, params: Value) {
    let t = Instant::now();
    let r = h.state_mut().session.execute(id, params);
    let ran = t.elapsed().as_secs_f64() * 1e3;
    let shown = frame(h);
    let note = r.err().map(|e| format!("   {e}")).unwrap_or_default();
    println!("{id:<34} command {ran:>8.1} ms   next frame {shown:>7.1} ms{note}");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first().cloned() else {
        eprintln!("usage: frame_bench file.xlsx [--sheet name]");
        return;
    };
    let mut session = Session::new();
    let t = Instant::now();
    session.execute("file.open", json!({"path": path})).expect("open");
    println!("{:<34} {:>16.1} ms", "file.open", t.elapsed().as_secs_f64() * 1e3);
    if let Some(name) = args.iter().position(|a| a == "--sheet").and_then(|i| args.get(i + 1)) {
        session.execute("sheet.activate", json!({"sheet": name})).expect("sheet");
    }
    let (rows, cols) = session.active().and_then(|d| d.wb.active()?.used_range()).map(|u| (u.end.row + 1, u.end.col + 1)).unwrap_or((100, 10));
    println!("active sheet: {rows} rows x {cols} columns");
    let mut h = Harness::builder().with_size(egui::vec2(1920.0, 1080.0)).with_max_steps(2).build_ui_state(
        |ui, app: &mut SheetApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        SheetApp::new(session, Default::default()),
    );
    report("first frames", (0..15).map(|_| frame(&mut h)).collect());
    report("idle", (0..30).map(|_| frame(&mut h)).collect());
    h.event(egui::Event::PointerMoved(egui::pos2(900.0, 600.0)));
    let scroll = (0..60)
        .map(|_| {
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -240.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            });
            frame(&mut h)
        })
        .collect();
    report("scroll", scroll);
    let mid = (rows / 2).max(1);
    for id_params in [
        ("selection.set", json!({"range": format!("A{mid}")})),
        ("cell.set", json!({"cell": format!("A{mid}"), "input": "12"})),
        ("cell.set", json!({"cell": "B2", "input": "7"})),
        ("edit.undo", json!({})),
        ("selection.set", json!({"range": format!("A1:E{rows}")})),
    ] {
        command(&mut h, id_params.0, id_params.1);
    }
    report("idle, large selection", (0..20).map(|_| frame(&mut h)).collect());
    for (id, params) in [
        ("home.bold", json!({"range": format!("A1:E{rows}")})),
        ("edit.undo", json!({})),
        ("home.insertRows", json!({"range": format!("A{mid}")})),
        ("edit.undo", json!({})),
        ("data.sortAscending", json!({"range": format!("A2:E{rows}"), "column": "B"})),
        ("edit.undo", json!({})),
        ("edit.find", json!({"what": "zzqx"})),
        ("data.filter", json!({"range": format!("A1:E{rows}")})),
        ("formulas.calculateNow", json!({})),
    ] {
        command(&mut h, id, params);
    }
    report("idle, filtered", (0..20).map(|_| frame(&mut h)).collect());
}
