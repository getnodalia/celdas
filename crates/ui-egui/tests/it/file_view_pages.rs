//! The File view: the title bar's Home button opens its Home page (not a pop-up window), and the
//! pages are built from the office apps' shared pieces, with buttons that say whether they work.
use celdas_engine::Session;
use celdas_ui_egui::printing::Printer;
use celdas_ui_egui::{Services, SheetApp};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

fn harness(app: SheetApp) -> egui_kittest::Harness<'static, SheetApp> {
    crate::common::builder().with_size(egui::vec2(1280.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        app,
    )
}

fn app() -> SheetApp {
    let mut session = Session::new();
    session.new_workbook();
    crate::common::prepare(SheetApp::new(session, Services::default()))
}

#[test]
fn the_title_bar_home_button_opens_the_file_home_page() {
    let mut h = harness(app());
    h.run_steps(3);
    assert!(h.state().backstage.is_none());
    h.get_by_label("Home").click();
    h.run_steps(3);
    let page = h.state().backstage.as_ref().map(|b| b.page);
    assert_eq!(page, Some(celdas_ui_egui::backstage::Page::Home), "the File view's Home, in full");
    assert!(h.state().dialog.is_none(), "no pop-up window in front of the sheet");
    // What the old pop-up offered is on the page: the templates and the way to the rest.
    assert!(h.query_by_label("Blank workbook").is_some());
}

#[test]
fn the_start_window_asked_for_by_name_is_the_file_home_page() {
    let mut app = app();
    app.open_dialog("start", json!({}));
    assert!(app.dialog.is_none());
    assert_eq!(app.backstage.as_ref().map(|b| b.page), Some(celdas_ui_egui::backstage::Page::Home));
}

#[test]
fn home_shows_one_row_of_templates_and_leads_to_the_rest() {
    let mut app = app();
    app.run("ui.backstage", json!({"page": "home"})).unwrap();
    let mut h = harness(app);
    h.run_steps(3);
    // Not every sample: those are on New. The tile at the end goes there.
    let samples = celdas_engine::sample::SAMPLES.len();
    let shown = celdas_engine::sample::SAMPLES
        .iter()
        .filter(|(name, _)| h.query_by_label(&celdas_engine::sample::title_in(name, celdas_engine::sample::Lang::En)).is_some())
        .count();
    assert!(shown < samples, "{shown} of {samples} samples on Home");
    h.get_by_label("More templates").click();
    h.run_steps(3);
    assert_eq!(h.state().backstage.as_ref().map(|b| b.page), Some(celdas_ui_egui::backstage::Page::New));
}

#[test]
fn print_is_disabled_until_a_printer_is_ready_and_says_so() {
    let mut app = app();
    app.run("cell.set", json!({"cell": "A1", "input": "A sheet to print"})).unwrap();
    // A native print path with no printer found yet: the button can't work.
    app.services.printers = Some(Box::new(|| {
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(Vec::<Printer>::new()).unwrap();
        receiver
    }));
    app.services.print_native = Some(Box::new(|_, _| {
        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(Ok("queued".into())).unwrap();
        receiver
    }));
    app.run("ui.backstage", json!({"page": "print"})).unwrap();
    let mut h = harness(app);
    h.run_steps(5);
    assert!(!h.state().printing.ready());
    let print = h.get_all_by_label("Print").find(|n| n.accesskit_node().role() == egui::accesskit::Role::Button && n.accesskit_node().is_disabled());
    assert!(print.is_some(), "the Print button is there and marked unavailable");
    assert!(h.query_by_label("Page Setup…").is_some());
}

#[test]
fn every_file_page_draws_in_both_themes_and_a_narrow_window() {
    for dark in [false, true] {
        for size in [egui::vec2(1280.0, 800.0), egui::vec2(560.0, 420.0)] {
            for page in ["home", "new", "open", "info", "saveAs", "print", "export", "account"] {
                let mut app = app();
                app.run("ui.theme", json!({"theme": if dark { "dark" } else { "light" }})).ok();
                app.run("ui.backstage", json!({"page": page})).unwrap();
                let mut h = crate::common::builder().with_size(size).build_ui_state(
                    |ui, app: &mut SheetApp| {
                        app.logic(ui.ctx());
                        app.ui(ui);
                    },
                    app,
                );
                h.run_steps(3);
                assert!(h.state().backstage.is_some(), "{page}");
            }
        }
    }
}
