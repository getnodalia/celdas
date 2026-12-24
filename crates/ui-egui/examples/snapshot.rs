//! Renders the whole Celdas window offscreen (wgpu, no window) to a PNG.
//!
//! `cargo run --release -p celdas-ui-egui --example snapshot -- [--sample sales] [--in file.xlsx]
//!  [--size 1440x900] [--scale 2] [--cmd 'id={json}']... [--tab Insert] [--dark] [--window-controls] [--file-page options[:pane]] [--region es-ES] [--language en|es|zh|ja|ko|ru|pt|de|cs|fr|tr]
//!  [--assistant] [--pane name] [--object id] [--dialog 'name={json}'] [--refedit key=A1:B2] [--hf-edit header|footer] [--filter A1] [--menu A1] [--then 'id={json}'] out.png`
//!
//! `--filter cell` opens the filter menu of the heading in that cell, and `--menu cell` the menu of
//! that cell. `--then` runs a command once the window is there, for what only the window does.
//!
//! `--refedit key=range` collapses the open dialog to its reference box `key`, then selects
//! `range` on the grid, as a person picking a range for that box does.

use celdas_engine::Session;
use celdas_ui_egui::SheetApp;
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut sample = None;
    let mut input = None;
    let mut size = (1440.0f32, 900.0f32);
    let mut scale = 2.0f32;
    let mut cmds: Vec<String> = vec![];
    let mut tab = None;
    let mut dark = false;
    let mut app_menu = false;
    let mut assistant = false;
    let mut window_controls = false;
    let mut file_page: Option<String> = None;
    let mut pane: Option<String> = None;
    let mut chart: Option<u32> = None;
    let mut dialog: Option<String> = None;
    let mut language: Option<String> = None;
    let mut region: Option<String> = None;
    let mut recent: Vec<String> = vec![];
    let mut hf_edit: Option<String> = None;
    let mut refedit: Option<String> = None;
    let mut filter: Option<String> = None;
    let mut menu: Option<String> = None;
    let mut then: Option<String> = None;
    let mut out = "snapshot.png".to_string();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--assistant" => assistant = true,
            "--sample" => {
                i += 1;
                sample = args.get(i).cloned();
            }
            "--in" => {
                i += 1;
                input = args.get(i).cloned();
            }
            "--size" => {
                i += 1;
                if let Some((w, h)) = args.get(i).and_then(|s| s.split_once('x')) {
                    size = (w.parse().unwrap_or(1440.0), h.parse().unwrap_or(900.0));
                }
            }
            "--scale" => {
                i += 1;
                scale = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(2.0);
            }
            "--cmd" => {
                i += 1;
                if let Some(c) = args.get(i) {
                    cmds.push(c.clone());
                }
            }
            "--tab" => {
                i += 1;
                tab = args.get(i).cloned();
            }
            "--dark" => dark = true,
            "--app-menu" => app_menu = true,
            // The Linux desktop app's own title bar with Nodalia's window controls.
            "--window-controls" => window_controls = true,
            // The File view on one of its pages (home, new, open, info, options…).
            "--file-page" => {
                i += 1;
                file_page = args.get(i).cloned();
            }
            // Files for the Recent lists (repeat it); their thumbnails are waited for.
            "--recent" => {
                i += 1;
                recent.extend(args.get(i).cloned());
            }
            "--pane" => {
                i += 1;
                pane = args.get(i).cloned();
            }
            // Selects a floating object of any kind by id (`--chart` is the older spelling).
            "--object" | "--chart" => {
                i += 1;
                chart = args.get(i).and_then(|s| s.parse().ok());
            }
            "--dialog" => {
                i += 1;
                dialog = args.get(i).cloned();
            }
            "--refedit" => {
                i += 1;
                refedit = args.get(i).cloned();
            }
            "--hf-edit" => {
                i += 1;
                hf_edit = args.get(i).cloned();
            }
            "--menu" => {
                i += 1;
                menu = args.get(i).cloned();
            }
            "--then" => {
                i += 1;
                then = args.get(i).cloned();
            }
            "--filter" => {
                i += 1;
                filter = args.get(i).cloned();
            }
            "--region" => {
                i += 1;
                region = args.get(i).cloned();
            }
            "--language" => {
                i += 1;
                language = args.get(i).cloned();
            }
            other => out = other.to_string(),
        }
        i += 1;
    }
    // Catalog the installed fonts first (the app scans in the background from its first frame), so
    // the workbook's fonts are drawn in their own faces, not a substitute.
    let _ = celdas_ui_egui::fonts::catalog();
    if let Some(tag) = &region {
        celdas_engine::core::region::set_current(celdas_engine::core::region::lookup(tag));
    }
    let mut session = Session::new();
    if let Some(p) = &input {
        session.execute("file.open", json!({"path": p})).expect("open");
    } else if let Some(s) = &sample {
        session.execute("file.new", json!({"sample": s})).expect("sample");
    } else {
        session.new_workbook();
    }
    for c in &cmds {
        let (id, p) = c.split_once('=').map(|(a, b)| (a.to_string(), serde_json::from_str(b).unwrap_or(json!({})))).unwrap_or((c.clone(), json!({})));
        if let Err(e) = session.execute(&id, p) {
            eprintln!("{id}: {e}");
        }
    }
    let listed = recent.clone();
    let mut harness =
        egui_kittest::Harness::builder().with_size(egui::vec2(size.0, size.1)).with_pixels_per_point(scale).with_max_steps(12).wgpu().build_ui_state(
            move |ui, app: &mut SheetApp| {
                let ctx = ui.ctx().clone();
                if assistant {
                    app.show_assistant(&ctx, Some(true));
                }
                app.logic(&ctx);
                app.ui(ui);
            },
            {
                let mut app = SheetApp::new(session, Default::default());
                app.ui.dark = dark;
                app.linux_desktop = window_controls;
                app.ndl_window_controls = window_controls;
                let (page, options_pane) = file_page.as_deref().map(|p| p.split_once(':').unwrap_or((p, ""))).unwrap_or_default();
                if let Some(page) = celdas_ui_egui::backstage::Page::parse(page) {
                    app.open_backstage(page);
                    if let Some(backstage) = &mut app.backstage {
                        backstage.set_options_pane(options_pane);
                    }
                }
                if let Some(code) = &language
                    && let Some(l) = celdas_ui_egui::i18n::Language::parse(code)
                {
                    app.ui.language = l;
                }
                app.ui.region = region.clone().unwrap_or_default();
                if input.is_some() {
                    // As the app does after opening a file.
                    celdas_ui_egui::macro_ui::ask_about_events(&mut app);
                }
                if let Some(t) = tab {
                    app.ui.ribbon_tab = t;
                }
                app.grid.pane = pane;
                app.ui.recent = listed;
                app.select_object_id(chart);
                if let Some(d) = &dialog {
                    let (name, p) =
                        d.split_once('=').map(|(a, b)| (a, serde_json::from_str(b).unwrap_or(json!({})))).unwrap_or((d.as_str(), json!({})));
                    app.open_dialog(name, p);
                }
                // Page Layout view: edit the first page's centre header (or footer) section.
                let active = app.session.active().and_then(|d| d.wb.active().cloned().map(|s| (d.wb.active_sheet(), s)));
                if let (Some(part), Some((si, sh))) = (&hf_edit, active) {
                    let zone = celdas_engine::paper::HfZone { footer: part == "footer", section: 1 };
                    celdas_ui_egui::paper_view::begin(&mut app, si, &sh, (0, 0), zone);
                }
                app
            },
        );
    // The workbook's installed fonts bind once the font scan is done; frames past the first few
    // apply them, so the snapshot shows them as the app does.
    harness.run_steps(14);
    // Thumbnails arrive from their thread, one file at a time.
    for _ in 0..recent.len() * 14 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        harness.run_steps(1);
    }
    if app_menu {
        // The main (hamburger) menu, open.
        egui_kittest::kittest::Queryable::get_by_label(&harness, "Main menu").click();
        harness.run_steps(4);
    }
    if let Some(cell) = filter {
        harness.state_mut().session.execute("selection.set", json!({"cell": cell})).expect("select");
        harness.run_steps(4);
        harness.key_press_modifiers(egui::Modifiers::ALT, egui::Key::ArrowDown);
        harness.run_steps(8);
    }
    if let Some(c) = &then {
        let (id, p) = c.split_once('=').unwrap_or((c, "{}"));
        if let Err(e) = harness.state_mut().run(id, serde_json::from_str(p).unwrap_or(json!({}))) {
            eprintln!("{id}: {e}");
        }
        harness.run_steps(8);
    }
    if let Some(cell) = menu.as_deref().and_then(celdas_engine::core::CellRef::parse) {
        let app = harness.state();
        let at = app.session.active().and_then(|d| d.wb.active()).zip(app.grid.rect).map(|(sh, r)| {
            let geo = celdas_ui_egui::grid::Geo::new(sh, r, app.view().scroll);
            geo.cell_rect(sh, cell).center()
        });
        let pos = at.expect("a sheet to click in");
        let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        for ev in [egui::Event::PointerMoved(pos), button(true), button(false)] {
            harness.input_mut().events.push(ev);
            harness.run_steps(2);
        }
        harness.run_steps(6);
    }
    if let Some((key, range)) = refedit.as_deref().and_then(|r| r.split_once('=')) {
        let app = harness.state_mut();
        if let Some(mut d) = app.dialog.take() {
            d.collapse_to(app, key);
            app.dialog = Some(d);
        }
        app.session.execute("selection.set", json!({"range": range})).expect("select");
        harness.run_steps(8);
    }
    let img = harness.render().expect("render");
    img.save(&out).expect("save png");
    eprintln!("wrote {out} ({}x{})", img.width(), img.height());
}
