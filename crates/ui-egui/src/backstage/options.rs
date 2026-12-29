use super::{Key, Language, Modifiers, SheetApp, Ui, dim, i18n, json, office, vec2};
use nodalia_theme::office_prefs::{self, Pane};

/// The Preferences panes, as (id, label, icon). The first is shown when Preferences opens.
pub(super) const PANES: [(&str, &str, &str); 7] = [
    ("general", "Options|General", "settings"),
    ("appearance", "Appearance", "appearance"),
    ("editing", "Options|Editing", "pencil"),
    ("formulas", "Formulas", "function"),
    ("save", "Options|Save", "save"),
    ("assistant", "AI assistant", "sparkle"),
    ("advanced", "Advanced", "workspace"),
];

/// Excel's File › Options, in panes like every Nodalia office app: General (display theme as three
/// icon segments, window controls, interface language and size, the Start screen, the user's name
/// and how new workbooks start), Appearance (formula bar, status bar, animations, active-row highlight, and the display options for this workbook),
/// Editing (AutoComplete, where Enter moves), Formulas (calculation mode and iterative
/// calculation), Save (autosave), the AI assistant, and Advanced. Every change runs its command
/// through `run_or_alert`; calculation and display settings are saved with the workbook.
pub(super) fn options(app: &mut SheetApp, ui: &mut Ui, pane: &mut &'static str) {
    let lang = app.ui.language;
    let look = super::look(&crate::theme::Tokens::get(ui.ctx()));
    let panes: Vec<Pane> = PANES.iter().map(|(id, label, icon)| Pane::new(id, lang.tr(label), icon)).collect();
    let shown = *pane;
    if let Some(id) = office_prefs::preferences(ui, &look, &panes, shown, |ui| match shown {
        "appearance" => appearance_pane(app, ui, lang, &look),
        "editing" => editing_pane(app, ui, lang, &look),
        "formulas" => formulas_pane(app, ui, lang),
        "save" => save_pane(app, ui, lang, &look),
        "assistant" => assistant_pane(app, ui, lang),
        "advanced" => advanced_pane(app, ui, lang),
        _ => general_pane(app, ui, lang, &look),
    }) && let Some((id, ..)) = PANES.iter().find(|(p, ..)| *p == id)
    {
        *pane = id;
    }
}

fn heading(ui: &mut Ui, look: &office::Look, lang: Language, text: &str) {
    ui.add_space(10.0);
    office::section(ui, look, lang.tr(text), |_| {});
    // `section` leaves room for what follows its body; here the rows it heads follow.
    ui.add_space(-18.0);
}

/// The display theme, window controls, interface language and size, and the Start screen.
fn general_pane(app: &mut SheetApp, ui: &mut Ui, lang: Language, look: &office::Look) {
    office::settings(ui, "backstage_options_general", |ui| {
        let mode = app.ui.theme_mode();
        let labels = [lang.tr("System"), lang.tr("Light"), lang.tr("Dark")];
        if let Some(value) = office_prefs::theme_row(ui, look, lang.tr("Display theme"), mode, labels) {
            app.run_or_alert("view.theme", json!({"mode": value}));
        }
        // The web build installs no icon to choose.
        if nodalia_app_icon::installed(ui.ctx()) {
            ui.label(
                egui::RichText::new(nodalia_app_icon::texts(lang.code()).title)
                    .font(egui::FontId::new(13.5, look.regular.clone()))
                    .color(nodalia_theme::for_egui::color(look.palette.text_primary)),
            );
            nodalia_app_icon::preferences(ui, lang.code());
            ui.end_row();
        }
        // Linux and the BSDs: Nodalia's window controls or the desktop's (from the next start).
        if app.linux_desktop {
            let current = app.ui.window_controls;
            let options: Vec<(&str, &str)> = crate::window_controls::WindowControls::ALL.iter().map(|c| (c.code(), lang.tr(c.label()))).collect();
            if let Some(code) = office_prefs::dropdown_row(ui, look, lang.tr("Window controls"), "window_controls", current.code(), &options) {
                app.run_or_alert("ui.windowControls", json!({"value": code}));
            }
        }
        let options: Vec<(&str, &str)> = i18n::Language::for_picker().into_iter().map(|l| (l.code(), l.name())).collect();
        if let Some(code) = office_prefs::dropdown_row(ui, look, lang.tr("Interface language"), "language", lang.code(), &options) {
            app.run_or_alert("app.language.set", json!({"language": code}));
        }
        let sizes = interface_sizes(lang);
        let current = app.ui.interface_scale.to_string();
        if let Some(percent) = office_prefs::dropdown_row(ui, look, lang.tr("Interface size"), "interface_size", &current, &sizes) {
            app.run_or_alert("view.interfaceScale", json!({"percent": percent.parse::<u16>().unwrap_or(100)}));
        }
        let system = format!("{}: {}", lang.tr("System"), crate::regional::system().name);
        let mut regions: Vec<(&str, &str)> = celdas_engine::core::region::all().map(|r| (r.tag, r.name)).collect();
        regions.sort_by_key(|(_, name)| name.to_lowercase());
        regions.insert(0, ("system", system.as_str()));
        let current = if app.ui.region.is_empty() { "system".to_string() } else { app.ui.region.clone() };
        if let Some(tag) = office_prefs::dropdown_row(ui, look, lang.tr("Regional format"), "region", &current, &regions) {
            app.run_or_alert("app.region.set", json!({"region": tag}));
        }
        ui.label("");
        ui.weak(crate::regional::sample());
        ui.end_row();
        let mut name = app.session.prefs.user_name.clone();
        if office_prefs::text_row(ui, look, lang.tr("Your name (comments)"), &mut name) {
            app.run_or_alert("options.set", json!({"userName": name}));
        }
    });
    ui.add_space(10.0);
    heading(ui, look, lang, "New workbooks");
    office::settings(ui, "backstage_options_new", |ui| {
        let current = app.session.prefs.default_font.clone();
        let fonts = crate::fonts::families();
        let options: Vec<(&str, &str)> = fonts.iter().map(|f| (f.as_str(), f.as_str())).collect();
        if let Some(font) = office_prefs::dropdown_row(ui, look, lang.tr("Font"), "new_font", &current, &options) {
            app.run_or_alert("options.set", json!({"fontName": font}));
        }
        let mut size = f64::from(app.session.prefs.default_font_size);
        if office_prefs::number_row(ui, look, lang.tr("Font size"), &mut size, 1.0..=409.0, 0.5, " pt") {
            app.run_or_alert("options.set", json!({"fontSize": size}));
        }
        let mut sheets = app.session.prefs.sheets_in_new_workbook as f64;
        if office_prefs::number_row(ui, look, lang.tr("Number of sheets"), &mut sheets, 1.0..=255.0, 1.0, "") {
            app.run_or_alert("options.set", json!({"sheets": sheets.round()}));
        }
    });
    ui.add_space(10.0);
    let mut start_screen = app.ui.start_screen;
    if office_prefs::toggle(ui, look, lang.tr("Show the Start screen when Celdas starts"), None, &mut start_screen) {
        app.run_or_alert("options.startScreen", json!({"on": start_screen}));
    }
    let mut thumbnails = app.ui.recent_thumbnails;
    if office_prefs::toggle(ui, look, lang.tr("Show thumbnails of recent files"), None, &mut thumbnails) {
        app.run_or_alert("options.recentThumbnails", json!({"on": thumbnails}));
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button(lang.tr("Clear thumbnail cache")).clicked() {
            app.recent_thumbs.clear();
        }
        ui.weak(app.recent_thumbs.cache_size());
    });
    #[cfg(not(target_arch = "wasm32"))]
    nodalia_cloud_ui::preferences(ui, "celdas", lang.code());
}

/// The interface sizes the dropdown offers, as (percent, label); 100 is the desktop's own size.
fn interface_sizes(lang: Language) -> Vec<(&'static str, &'static str)> {
    vec![
        ("75", "75%"),
        ("90", "90%"),
        ("100", lang.tr("Automatic")),
        ("110", "110%"),
        ("125", "125%"),
        ("150", "150%"),
        ("175", "175%"),
        ("200", "200%"),
    ]
}

/// What the window shows: the formula bar, animations, the active row's tint, and the display
/// options of the workbook in front.
fn appearance_pane(app: &mut SheetApp, ui: &mut Ui, lang: Language, look: &office::Look) {
    let mut formula_bar = app.session.prefs.formula_bar;
    if office_prefs::toggle(ui, look, lang.tr("Show formula bar"), None, &mut formula_bar) {
        app.run_or_alert("view.formulaBar", json!({"on": formula_bar}));
    }
    let mut animations = app.ui.animations;
    if office_prefs::toggle(
        ui,
        look,
        lang.tr("Animate the selection outline"),
        Some(lang.tr("The outline glides to a new selection. Off, it jumps.")),
        &mut animations,
    ) {
        app.run_or_alert("view.animations", json!({"on": animations}));
    }
    let mut highlight_row = app.ui.highlight_active_row;
    if office_prefs::toggle(ui, look, lang.tr("Highlight the active cell's row"), None, &mut highlight_row) {
        app.run_or_alert("options.highlightActiveRow", json!({"on": highlight_row}));
    }
    status_bar_options(app, ui, lang, look);
    let Some(view) = app.session.active().map(|d| d.wb.view) else { return };
    ui.add_space(8.0);
    // Excel's Advanced › Display options for this workbook: saved with the workbook (#3101).
    heading(ui, look, lang, "Display options for this workbook");
    for (on, label, id) in [
        (view.show_horizontal_scroll, "Show horizontal scroll bar", "view.showHorizontalScrollBar"),
        (view.show_vertical_scroll, "Show vertical scroll bar", "view.showVerticalScrollBar"),
        (view.show_sheet_tabs, "Show sheet tabs", "view.showSheetTabs"),
    ] {
        let mut on = on;
        if office_prefs::toggle(ui, look, lang.tr(label), None, &mut on) {
            app.run_or_alert(id, json!({"on": on}));
        }
    }
}

/// The status bar, and which statistics of the selection it shows.
fn status_bar_options(app: &mut SheetApp, ui: &mut Ui, lang: Language, look: &office::Look) {
    ui.add_space(8.0);
    heading(ui, look, lang, "Status bar");
    let mut shown = app.ui.status_bar;
    if office_prefs::toggle(ui, look, lang.tr("Show the status bar"), None, &mut shown) {
        app.run_or_alert("options.set", json!({"statusBar": shown}));
    }
    let st = app.session.prefs.status_bar;
    ui.add_enabled_ui(shown, |ui| {
        ui.horizontal_wrapped(|ui| {
            for (key, label, mut on) in [
                ("average", "Average", st.average),
                ("count", "Count", st.count),
                ("numericalCount", "Numerical Count", st.numerical_count),
                ("minimum", "Minimum", st.minimum),
                ("maximum", "Maximum", st.maximum),
                ("sum", "Sum", st.sum),
            ] {
                if ui.checkbox(&mut on, lang.tr(label)).changed() {
                    app.run_or_alert("view.statusBar", json!({ key: on }));
                }
            }
        });
    });
}

/// AutoComplete, and where Enter moves the selection.
fn editing_pane(app: &mut SheetApp, ui: &mut Ui, lang: Language, look: &office::Look) {
    let mut autocomplete = app.ui.autocomplete;
    if office_prefs::toggle(ui, look, lang.tr("Enable AutoComplete for cell values"), None, &mut autocomplete) {
        app.run_or_alert("options.autoComplete", json!({"on": autocomplete}));
    }
    ui.add_space(8.0);
    office::settings(ui, "backstage_options_editing", |ui| {
        let options = [
            ("down", lang.tr("Down")),
            ("right", lang.tr("Right")),
            ("up", lang.tr("Up")),
            ("left", lang.tr("Left")),
            ("none", lang.tr("Stay on the cell")),
        ];
        let current = app.session.prefs.enter_direction.clone();
        if let Some(value) =
            office_prefs::dropdown_row(ui, look, lang.tr("After pressing Enter, move selection"), "enter_direction", &current, &options)
        {
            app.run_or_alert("options.enterDirection", json!({"value": value}));
        }
    });
    dim(ui, lang.tr("Shift+Enter moves the other way."));
    ui.add_space(8.0);
    office::settings(ui, "backstage_options_editing_more", |ui| {
        let mut wheel = f64::from(app.ui.wheel_speed);
        if office_prefs::number_row(ui, look, lang.tr("Mouse wheel speed"), &mut wheel, 25.0..=300.0, 1.0, " %") {
            app.run_or_alert("options.set", json!({"wheelSpeed": wheel}));
        }
        let mut undo = app.session.prefs.undo_steps() as f64;
        if office_prefs::number_row(ui, look, lang.tr("Undo levels"), &mut undo, 10.0..=500.0, 1.0, "") {
            app.run_or_alert("options.set", json!({"undoLevels": undo}));
        }
    });
}

/// The calculation mode and iterative calculation of the active workbook.
fn formulas_pane(app: &mut SheetApp, ui: &mut Ui, lang: Language) {
    let Some(calc) = app.session.active().map(|d| d.wb.calc.clone()) else {
        dim(ui, lang.tr("Open a workbook to change how it calculates."));
        return;
    };
    ui.label(lang.tr("Workbook calculation"));
    calc_options(app, ui, lang, &calc);
    ui.add_space(6.0);
    dim(ui, lang.tr("Calculation settings are saved with the workbook."));
}

fn save_pane(app: &mut SheetApp, ui: &mut Ui, lang: Language, look: &office::Look) {
    let mut autosave = app.ui.autosave;
    if office_prefs::toggle(ui, look, lang.tr("Save .xlsx workbooks automatically after every change"), None, &mut autosave) {
        app.toggle_autosave();
    }
    ui.add_space(8.0);
    heading(ui, look, lang, "Recent workbooks");
    office::settings(ui, "backstage_options_recent", |ui| {
        let sizes = ["5", "10", "20", "30", "50"].map(|n| (n, n));
        let current = app.ui.recent_limit.to_string();
        if let Some(n) = office_prefs::dropdown_row(ui, look, lang.tr("Workbooks to remember"), "recent_limit", &current, &sizes) {
            app.run_or_alert("options.set", json!({"recentLimit": n.parse::<usize>().unwrap_or(20)}));
        }
    });
    ui.add_space(6.0);
    if ui.add_enabled(!app.ui.recent.is_empty(), egui::Button::new(lang.tr("Clear the list"))).clicked() {
        app.run_or_alert("options.clearRecent", json!({}));
    }
}

/// The AI assistant: provider, model, key, whether it asks before changing the workbook, and
/// whether TRANSLATE, DETECTLANGUAGE and COPILOT may ask the model.
fn assistant_pane(app: &mut SheetApp, ui: &mut Ui, lang: Language) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        crate::assistant::preferences(app, ui);
        ui.add_space(6.0);
        ui.checkbox(
            &mut app.ui.ai_functions,
            lang.tr("Let TRANSLATE, DETECTLANGUAGE and COPILOT ask the AI model (sends the cell text to its provider)"),
        );
        ui.checkbox(&mut app.ui.web_functions, lang.tr("Let WEBSERVICE fetch web addresses (the address is sent to that server)"));
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = &app;
        dim(ui, lang.tr("The assistant is part of the desktop app."));
    }
}

/// Where Celdas keeps its files, and the platform it runs on.
fn advanced_pane(_app: &mut SheetApp, ui: &mut Ui, lang: Language) {
    ui.label(lang.tr("Platform"));
    dim(ui, &platform());
}

/// The calculation mode, and iterative calculation, of the active workbook.
fn calc_options(app: &mut SheetApp, ui: &mut Ui, lang: Language, calc: &celdas_engine::model::CalcSettings) {
    use celdas_engine::model::CalcMode;
    for (mode, id, label) in [
        (CalcMode::Automatic, "automatic", "Automatic"),
        (CalcMode::AutomaticExceptTables, "automaticExceptTables", "Automatic Except for Data Tables"),
        (CalcMode::Manual, "manual", "Manual"),
    ] {
        if ui.radio(calc.mode == mode, lang.tr(label)).clicked() && calc.mode != mode {
            app.run_or_alert("formulas.calculationOptions", json!({"mode": id}));
        }
    }
    ui.add_space(4.0);
    let mut iterative = calc.iterative;
    if ui.checkbox(&mut iterative, lang.tr("Enable iterative calculation")).changed() {
        app.run_or_alert("formulas.calculationOptions", json!({"iterative": iterative}));
    }
    // Maximum Iterations and Maximum Change apply only while iteration is on, as in Excel.
    iteration_options(app, ui, lang, calc, iterative);
    // TODO: add "Set precision as displayed" here once `formulas.calculationOptions` takes
    // `precisionAsDisplayed` (PR #1366); the model already stores it.
}

/// Maximum Iterations and Maximum Change, live only while iterative calculation is on.
fn iteration_options(app: &mut SheetApp, ui: &mut Ui, lang: Language, calc: &celdas_engine::model::CalcSettings, iterative: bool) {
    ui.add_enabled_ui(iterative, |ui| {
        ui.horizontal(|ui| {
            ui.add_space(24.0);
            egui::Grid::new("backstage_options_iteration").num_columns(2).spacing(vec2(12.0, 6.0)).show(ui, |ui| {
                let label = ui.label(lang.tr("Maximum Iterations:"));
                let id = ui.make_persistent_id("backstage_max_iterations");
                // Text left in the field when iteration is switched off (it loses focus) is dropped.
                let committed = crate::widgets::committed_text(ui, id, &calc.max_iterations.to_string(), Some(80.0));
                if let Some(response) = ui.ctx().read_response(id) {
                    response.labelled_by(label.id);
                }
                if let Some(text) = committed.filter(|_| iterative) {
                    match parse_max_iterations(&text) {
                        Some(n) if n != calc.max_iterations => {
                            app.run_or_alert("formulas.calculationOptions", json!({"maxIterations": n}));
                        }
                        Some(_) => {}
                        None => refuse(app, ui, "Maximum Iterations must be a whole number from 1 to 32767."),
                    }
                }
                ui.end_row();
                let label = ui.label(lang.tr("Maximum Change:"));
                let id = ui.make_persistent_id("backstage_max_change");
                let committed = crate::widgets::committed_text(ui, id, &crate::regional::show(calc.max_change), Some(80.0));
                if let Some(response) = ui.ctx().read_response(id) {
                    response.labelled_by(label.id);
                }
                if let Some(text) = committed.filter(|_| iterative) {
                    match parse_max_change(&text) {
                        Some(d) if d != calc.max_change => {
                            app.run_or_alert("formulas.calculationOptions", json!({"maxChange": d}));
                        }
                        Some(_) => {}
                        None => refuse(app, ui, "Maximum Change must be a number of 0 or more."),
                    }
                }
                ui.end_row();
            });
        });
    });
}

/// Refuses a typed setting with a message, leaving the workbook as it was. The Enter that
/// committed the field is consumed so it doesn't also dismiss the message box in this frame.
fn refuse(app: &mut SheetApp, ui: &mut Ui, text: &str) {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    app.message = Some(("Celdas".into(), app.ui.language.tr(text).into()));
}

/// Maximum Iterations as typed: a whole number from 1 to 32767, or `None` (Excel refuses others).
fn parse_max_iterations(text: &str) -> Option<u32> {
    let n = text.trim().parse::<u32>().ok()?;
    (1..=celdas_engine::model::CalcSettings::MAX_ITERATIONS).contains(&n).then_some(n)
}

/// Maximum Change as typed: a finite number of 0 or more, or `None`. The interface's decimal
/// separator is accepted as well as a dot.
fn parse_max_change(text: &str) -> Option<f64> {
    crate::regional::parse(text).filter(|d| *d >= 0.0)
}

/// The platform the app was built for, e.g. "macOS (aarch64)"; the web build reports "Web".
pub(super) fn platform() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        "freebsd" => "FreeBSD",
        "openbsd" => "OpenBSD",
        "netbsd" => "NetBSD",
        _ if cfg!(target_arch = "wasm32") => return "Web".into(),
        other => other,
    };
    format!("{os} ({})", std::env::consts::ARCH)
}
