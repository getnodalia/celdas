use super::controls::control_keytip;
use super::{Color32, Icon, Rect, Sense, SheetApp, Tokens, Ui, json, pos2, small_button, theme, vec2};
use crate::widgets::plain_icon_button;

/// macOS draws the window into the title bar (`with_fullsize_content_view`) and AppKit paints the
/// traffic lights itself, centred in its standard 28 pt title-bar band. Moving them would take
/// AppKit calls (`unsafe`, forbidden here), so on macOS the title bar is that band: the lights sit
/// vertically centred in it, with the controls beside them (#170). `nodalia_theme::titlebar`
/// says how much of the bar's left end the lights take.
const MAC: bool = cfg!(target_os = "macos");

pub const MAC_TITLE_BAR: f32 = 28.0;

/// The bar's padding at an end the window buttons do not take.
const TITLE_PAD: f32 = 8.0;

pub(super) const TITLE_BAR_H: f32 = if MAC { MAC_TITLE_BAR } else { 44.0 };

/// The tallest title-bar controls, smaller on macOS to keep a margin in the shorter bar.
pub(super) const TITLE_CONTROL_H: f32 = if MAC { 22.0 } else { 28.0 };

/// Draws the title bar: the main menu, AutoSave toggle, Home/Save/Undo/Redo/More, search, share and comments, a centred
/// title, and the window controls on Linux and Windows; its free stretch drags the window and a double-click maximizes it.
pub fn title_bar(app: &mut SheetApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let ch = TITLE_CONTROL_H;
    let placement = crate::window_controls::placement(app);
    egui::Panel::top("title_bar").exact_size(TITLE_BAR_H).show_separator_line(false).frame(egui::Frame::NONE.fill(t.window)).show(ui, |ui| {
        let full = ui.max_rect();
        // Dragging the empty title area moves the window.
        let bg = ui.interact(full, ui.scope_id().with("drag_title"), Sense::click_and_drag());
        if bg.drag_started() {
            crate::window_controls::start_os_move(ui.ctx());
        }
        if bg.double_clicked() {
            crate::window_controls::toggle_maximize(ui.ctx());
        }
        crate::window_controls::caption_buttons(app, ui, full);
        let fullscreen = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
        // What the window buttons take from each end, with the gap to the first control: the lights
        // under a macOS title bar, or Nodalia's buttons on the desktop's side.
        let insets = crate::window_controls::insets(&placement, MAC && !fullscreen);
        let rect = Rect::from_min_max(
            pos2(full.left() + insets.left, full.top()),
            pos2((full.right() - insets.right).max(full.left() + insets.left), full.bottom()),
        );
        ui.horizontal_centered(|ui| {
            ui.add_space(insets.left.max(TITLE_PAD));
            app_menu(app, ui, ch);
            if app.on_start_screen() {
                // No workbook to save, undo in, share or search: only the app's name.
                let free = (ui.min_rect().right(), rect.right() - insets.right.max(TITLE_PAD));
                paint_title(ui, rect.center(), free, "Celdas", false, t.text);
                return;
            }
            ui.add_space(4.0);
            // AutoSave toggle (saves after each change when the workbook has a file).
            ui.label(egui::RichText::new(app.ui.language.tr("AutoSave")).font(theme::ui_font(12.5)).color(t.text_dim));
            let on = app.ui.autosave;
            let (r, resp) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::click());
            ui.painter().rect_filled(r, 8.0, if on { t.accent } else { t.pressed });
            let knob = if on { pos2(r.right() - 8.0, r.center().y) } else { pos2(r.left() + 8.0, r.center().y) };
            ui.painter().circle_filled(knob, 5.0, if on { t.on_accent } else { t.text_dim });
            if resp.on_hover_text(app.ui.language.tr("AutoSave: save after every change (workbooks saved to a file)")).clicked() {
                app.toggle_autosave();
            }
            ui.add_space(6.0);
            let __k = plain_icon_button(ui, Icon::Home, t.text_dim, "Home", vec2(26.0, ch));
            control_keytip(app, ui, &__k, "start");
            if __k.clicked() {
                app.open_backstage(crate::backstage::Page::Home);
            }
            if plain_icon_button(ui, Icon::Save, t.text_dim, "Save", vec2(26.0, ch)).clicked()
                // File operations must include the cell the user is still editing (as the File > Save menu item already does).
                && app.commit_edit(0, 0, false, false)
            {
                app.run_or_alert("file.save", json!({}));
            }
            // The commands' own availability: there must be a step, and no undo group may be open on
            // the document (an action that spans several calls is still running).
            let can_undo = celdas_engine::cmd::can_undo(&app.session).is_ok();
            let can_redo = celdas_engine::cmd::can_redo(&app.session).is_ok();
            // Named and marked enabled or not for assistive technology (and the UI tests).
            let undo = plain_icon_button(ui, Icon::Undo, if can_undo { t.text_dim } else { t.text_disabled }, "Undo", vec2(26.0, ch));
            let accessible_name = crate::i18n::ui_tr(ui, "Undo");
            undo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_undo, accessible_name));
            if undo.clicked() && can_undo {
                app.run_or_alert("edit.undo", json!({}));
            }
            let undo_list = plain_icon_button(ui, Icon::Chevron, t.text_dim, "Undo list", vec2(14.0, ch));
            egui::Popup::menu(&undo_list).show(|ui| {
                let labels: Vec<String> = if can_undo {
                    app.session.active().map(|d| d.undo.iter().rev().take(20).map(|e| e.label.clone()).collect()).unwrap_or_default()
                } else {
                    Vec::new()
                };
                if labels.is_empty() {
                    ui.label(crate::i18n::ui_tr(ui, "Can't Undo"));
                }
                for (i, l) in labels.iter().enumerate() {
                    if ui.button(crate::i18n::ui_fill(ui, "Undo {label}", &[("label", l)])).clicked() {
                        app.run_or_alert("edit.undo", json!({"steps": i + 1}));
                    }
                }
            });
            let redo = plain_icon_button(ui, Icon::Redo, if can_redo { t.text_dim } else { t.text_disabled }, "Redo", vec2(26.0, ch));
            let accessible_name = crate::i18n::ui_tr(ui, "Redo");
            redo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, can_redo, accessible_name));
            if redo.clicked() && can_redo {
                app.run_or_alert("edit.redo", json!({}));
            }
            let more = plain_icon_button(ui, Icon::More, t.text_dim, "More commands", vec2(26.0, ch));
            egui::Popup::menu(&more).show(|ui| {
                for (label, id) in [
                    ("New Workbook", "file.new"),
                    ("Open…", "file.open"),
                    ("Save As…", "file.saveAs"),
                    ("Sort A to Z", "data.sortAscending"),
                    ("Calculate Now", "formulas.calculateNow"),
                ] {
                    if ui.button(crate::i18n::ui_tr(ui, label)).clicked() {
                        app.run_or_alert(id, json!({}));
                    }
                }
                if ui.button(crate::i18n::ui_tr(ui, "Print…")).clicked() {
                    app.print_now(json!({}));
                }
            });
            let left_end = ui.min_rect().right();
            let right = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(insets.right.max(TITLE_PAD));
                let __k = search_field(ui, search_width(rect.center().x, rect.right()), ch);
                control_keytip(app, ui, &__k, "commandSearch");
                if __k.clicked() {
                    app.open_dialog("commandSearch", json!({}));
                }
                let share = small_button(ui, Icon::Share, "Share", "Share: export or save a copy", true);
                egui::Popup::menu(&share).show(|ui| {
                    if ui.button(crate::i18n::ui_tr(ui, "Export as PDF…")).clicked() {
                        app.run_or_alert("file.exportPdf", json!({}));
                    }
                    for (label, fmt) in
                        [("Save a Copy as Excel Workbook (.xlsx)…", "xlsx"), ("Export as CSV…", "csv"), ("Export as Web Page (.html)…", "html")]
                    {
                        if ui.button(crate::i18n::ui_tr(ui, label)).clicked() {
                            app.open_dialog("saveCopy", json!({"format": fmt}));
                        }
                    }
                });
                let __k = plain_icon_button(ui, Icon::Comment, t.text_dim, "Comments", vec2(28.0, ch));
                control_keytip(app, ui, &__k, "comments");
                if __k.clicked() {
                    app.open_dialog("comments", json!({}));
                }
                // The AI assistant, with the chosen provider's mark (desktop only).
                #[cfg(not(target_arch = "wasm32"))]
                if crate::assistant::offered(app, ui.ctx()) {
                    crate::assistant::button(app, ui, ch);
                }
                ui.min_rect().left()
            });
            // Centred title, cut with "…" so it never runs under the controls on either side.
            let title = app.session.active().map(|d| d.display_title()).unwrap_or_default();
            let dirty = app.session.active().is_some_and(|d| d.is_dirty());
            paint_title(ui, rect.center(), (left_end, right.inner), &title, dirty, t.text);
        });
    });
}

/// The widest the search field gets, and the narrowest worth drawing: below it, its magnifier alone.
const SEARCH_W: f32 = 240.0;
const SEARCH_MIN_W: f32 = 150.0;

/// What the title bar keeps for Share, Comments and the assistant between the title and the search.
const RIGHT_CONTROLS_W: f32 = 190.0;

/// Half the width the centred workbook name keeps when the search field is drawn.
const TITLE_HALF_W: f32 = 100.0;

/// The search field's width in a bar whose title is centred on `center_x` and whose controls end
/// at `right`; `None` where only the magnifier fits.
fn search_width(center_x: f32, right: f32) -> Option<f32> {
    let room = right - center_x - TITLE_HALF_W - TITLE_GAP - RIGHT_CONTROLS_W;
    (room >= SEARCH_MIN_W).then(|| room.min(SEARCH_W))
}

/// The command search, drawn as a rounded field that says what it does (as in Letra and Lámina), or
/// as its magnifier with no `width`. A click opens the command search.
fn search_field(ui: &mut Ui, width: Option<f32>, h: f32) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    let name = crate::i18n::ui_tr(ui, "Search commands");
    let Some(width) = width else {
        let resp = plain_icon_button(ui, Icon::Search, t.text_dim, "Search commands", vec2(28.0, h));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        return resp;
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    ui.painter().rect_filled(rect, h / 2.0, if resp.hovered() { t.hover } else { t.input_bg });
    if let Some(icon) = nodalia_theme::icons::get("search") {
        let glyph = Rect::from_center_size(pos2(rect.min.x + h / 2.0 + 2.0, rect.center().y), vec2(16.0, 16.0));
        nodalia_theme::icons::paint(ui.painter(), glyph, icon, nodalia_theme::icons::Style::bold(t.text_dim));
    }
    let left = rect.min.x + h + 4.0;
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_string(), theme::ui_font(12.5), t.text_dim);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.max.x - h / 2.0 - left).max(0.0));
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, t.text_dim);
    resp
}

/// The main menu button's id (stable, so tests and agents can find it).
pub(crate) fn app_menu_button_id() -> egui::Id {
    egui::Id::unique("celdas.app_menu")
}

/// The main menu at the title bar's start (Nodalia Design): Preferences, Keyboard shortcuts,
/// Check for updates, About and Quit. The light and dark choice lives in Preferences.
fn app_menu(app: &mut SheetApp, ui: &mut Ui, h: f32) {
    let t = Tokens::get(ui.ctx());
    let lang = app.ui.language;
    let (r, _) = ui.allocate_exact_size(vec2(h, h), Sense::hover());
    let resp = ui.interact(r, app_menu_button_id(), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if resp.hovered() || open {
        ui.painter().circle_filled(r.center(), h / 2.0, if open { t.pressed } else { t.hover });
    }
    if let Some(icon) = nodalia_theme::icons::get("menu") {
        nodalia_theme::icons::paint(
            ui.painter(),
            Rect::from_center_size(r.center(), vec2(20.0, 20.0)),
            icon,
            nodalia_theme::icons::Style::bold(t.text),
        );
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, lang.tr("Main menu")));
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(220.0);
        let t = Tokens::get(ui.ctx());
        // One row: Nodalia's icon, an 8 pt gap, then the label.
        let item = |ui: &mut Ui, icon: &str, label: &str| {
            let (rect, resp) = ui.allocate_exact_size(vec2(208.0, 30.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(rect, theme::CONTROL_RADIUS, t.hover);
            }
            let glyph = Rect::from_min_size(pos2(rect.min.x + 10.0, rect.center().y - 8.0), vec2(16.0, 16.0));
            if let Some(i) = nodalia_theme::icons::get(icon) {
                nodalia_theme::icons::paint(p, glyph, i, nodalia_theme::icons::Style::bold(t.text));
            }
            p.text(pos2(glyph.right() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, label, theme::ui_font(13.5), t.text);
            resp.clicked()
        };
        let mut run: Option<(&str, serde_json::Value)> = None;
        if item(ui, "settings", lang.tr("Preferences")) {
            run = Some(("ui.backstage", json!({"page": "options"})));
        }
        if item(ui, "keyboard", lang.tr("Keyboard shortcuts")) {
            run = Some(("ui.dialog", json!({"name": "keyboardShortcuts"})));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if item(ui, "refresh", lang.tr("Check for updates…")) {
            run = Some(("app.checkForUpdates", json!({})));
        }
        if item(ui, "info", lang.tr("About Celdas")) {
            run = Some(("ui.dialog", json!({"name": "about"})));
        }
        ui.separator();
        let quit = item(ui, "log-out", lang.tr("Quit"));
        if let Some((id, params)) = run {
            app.run_or_alert(id, params);
            ui.close();
        }
        if quit {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            ui.close();
        }
    });
}

/// Lay out the title truncated to fit `max_w` together with the unsaved marker (when `dirty`).
fn title_galleys(
    painter: &egui::Painter,
    title: &str,
    dirty: bool,
    max_w: f32,
    color: Color32,
) -> (std::sync::Arc<egui::Galley>, Option<std::sync::Arc<egui::Galley>>) {
    let font = theme::ui_bold(13.0);
    let dot = dirty.then(|| painter.layout_no_wrap(" •".to_string(), font.clone(), color));
    let dot_w = dot.as_ref().map_or(0.0, |g| g.size().x);
    let mut job = egui::text::LayoutJob::simple_singleline(title.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((max_w - dot_w).max(0.0));
    (painter.layout_job(job), dot)
}

/// Gap kept between the title and the controls beside it.
const TITLE_GAP: f32 = 12.0;

/// The widest the title may be between controls that end at `left_end` and start at `right_start`.
fn title_max_width(left_end: f32, right_start: f32) -> f32 {
    (right_start - left_end - 2.0 * TITLE_GAP).max(0.0)
}

/// Left edge of a title `width` wide: centred on `center_x`, moved aside only as far as the
/// controls on either side ask.
fn title_left(center_x: f32, width: f32, left_end: f32, right_start: f32) -> f32 {
    (center_x - width / 2.0).min(right_start - TITLE_GAP - width).max(left_end + TITLE_GAP)
}

/// Paint the workbook title around `center`, between the controls that end and start at `free`,
/// truncated with "…" when it is wider. The unsaved marker stays visible however short it gets.
fn paint_title(ui: &Ui, center: egui::Pos2, free: (f32, f32), title: &str, dirty: bool, color: Color32) {
    let (galley, dot) = title_galleys(ui.painter(), title, dirty, title_max_width(free.0, free.1), color);
    let galley_w = galley.size().x;
    let left = title_left(center.x, galley_w + dot.as_ref().map_or(0.0, |g| g.size().x), free.0, free.1);
    let top = center.y - galley.size().y / 2.0;
    ui.painter().galley(pos2(left, top), galley, color);
    if let Some(dot) = dot {
        ui.painter().galley(pos2(left + galley_w, top), dot, color);
    }
}

/// Width of one window-control button on the title bar.
pub const CONTROL_W: f32 = 46.0;
const CONTROL_TITLE_H: f32 = 38.0;
const RESIZE_BAND: f32 = 5.0;

/// Draw application controls and edge resizing for frameless windows.
pub fn window_frame(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.window_controls {
        return;
    }
    let (maximized, fullscreen) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
    if fullscreen {
        return;
    }
    let t = Tokens::get(ctx);
    let screen = ctx.content_rect();
    let controls = egui::Rect::from_min_size(egui::pos2(screen.max.x - 3.0 * CONTROL_W, screen.min.y), egui::vec2(3.0 * CONTROL_W, CONTROL_TITLE_H));
    egui::Area::new(egui::Id::unique("gc_window_controls")).order(egui::Order::Foreground).fixed_pos(controls.min).show(ctx, |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(0.0, 0.0);
        ui.horizontal(|ui| {
            for kind in ["minimize", "maximize", "close"] {
                let (r, resp) = ui.allocate_exact_size(egui::vec2(CONTROL_W, CONTROL_TITLE_H), egui::Sense::click());
                let label = app.ui.language.tr(match kind {
                    "minimize" => "Minimize",
                    "maximize" if maximized => "Restore Down",
                    "maximize" => "Maximize",
                    _ => "Close",
                });
                let hot = resp.hovered() || resp.is_pointer_button_down_on();
                if hot {
                    ui.painter().rect_filled(
                        r,
                        0.0,
                        if kind == "close" {
                            egui::Color32::from_rgb(0xC4, 0x2B, 0x1C)
                        } else if resp.is_pointer_button_down_on() {
                            t.pressed
                        } else {
                            t.hover
                        },
                    );
                }
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                let m = r.center();
                let stroke = egui::Stroke::new(1.0, if kind == "close" && hot { egui::Color32::WHITE } else { t.text });
                match kind {
                    "minimize" => {
                        ui.painter().line_segment([egui::pos2(m.x - 5.0, m.y), egui::pos2(m.x + 5.0, m.y)], stroke);
                    }
                    "maximize" if maximized => {
                        let front = egui::Rect::from_min_size(egui::pos2(m.x - 5.0, m.y - 3.0), egui::vec2(8.0, 8.0));
                        ui.painter().rect_stroke(front, 0.0, stroke, egui::StrokeKind::Inside);
                        ui.painter().line_segment([egui::pos2(m.x - 3.0, m.y - 5.0), egui::pos2(m.x + 5.0, m.y - 5.0)], stroke);
                        ui.painter().line_segment([egui::pos2(m.x + 5.0, m.y - 5.0), egui::pos2(m.x + 5.0, m.y + 3.0)], stroke);
                    }
                    "maximize" => {
                        ui.painter().rect_stroke(r.shrink(15.0), 0.0, stroke, egui::StrokeKind::Inside);
                    }
                    _ => {
                        ui.painter().line_segment([m - egui::vec2(5.0, 5.0), m + egui::vec2(5.0, 5.0)], stroke);
                        ui.painter().line_segment([m + egui::vec2(5.0, -5.0), m - egui::vec2(5.0, -5.0)], stroke);
                    }
                }
                if resp.on_hover_text(label).clicked() {
                    match kind {
                        "minimize" => app.run_or_alert("ui.window.minimize", json!({})),
                        "maximize" => app.run_or_alert("ui.window.maximize", json!({"on": !maximized})),
                        "close" => app.run_or_alert("ui.window.close", json!({})),
                        _ => {}
                    }
                }
            }
        });
    });
    if maximized {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let l = pos.x <= screen.min.x + RESIZE_BAND;
    let r = pos.x >= screen.max.x - RESIZE_BAND;
    let top = pos.y <= screen.min.y + RESIZE_BAND;
    let b = pos.y >= screen.max.y - RESIZE_BAND;
    let dir = match (l, r, top, b) {
        (true, false, true, false) => Some(egui::viewport::ResizeDirection::NorthWest),
        (false, true, true, false) => Some(egui::viewport::ResizeDirection::NorthEast),
        (true, false, false, true) => Some(egui::viewport::ResizeDirection::SouthWest),
        (false, true, false, true) => Some(egui::viewport::ResizeDirection::SouthEast),
        (true, false, _, _) => Some(egui::viewport::ResizeDirection::West),
        (false, true, _, _) => Some(egui::viewport::ResizeDirection::East),
        (_, _, true, false) => Some(egui::viewport::ResizeDirection::North),
        (_, _, false, true) => Some(egui::viewport::ResizeDirection::South),
        _ => None,
    };
    if let Some(dir) = dir
        && ctx.input(|i| i.pointer.primary_pressed())
        && !controls.contains(pos)
    {
        let direction = match dir {
            egui::ResizeDirection::North => "north",
            egui::ResizeDirection::South => "south",
            egui::ResizeDirection::East => "east",
            egui::ResizeDirection::West => "west",
            egui::ResizeDirection::NorthEast => "northeast",
            egui::ResizeDirection::NorthWest => "northwest",
            egui::ResizeDirection::SouthEast => "southeast",
            egui::ResizeDirection::SouthWest => "southwest",
        };
        app.run_or_alert("ui.window.beginResize", json!({"direction": direction}));
    }
    app.flush_viewport_commands(ctx);
}

#[cfg(test)]
mod title_bar_tests {
    use super::*;

    #[test]
    fn the_search_field_gives_way_before_the_title_does() {
        assert_eq!(search_width(960.0, 1912.0), Some(SEARCH_W));
        // Every width that draws the field leaves the title its room beside it.
        for w in 600..2000 {
            let (center, right) = (w as f32 / 2.0, w as f32 - 8.0);
            if let Some(field) = search_width(center, right) {
                assert!((SEARCH_MIN_W..=SEARCH_W).contains(&field));
                assert!(right - field - RIGHT_CONTROLS_W - TITLE_GAP - center >= TITLE_HALF_W - 0.01, "window {w}");
            }
        }
        assert_eq!(search_width(400.0, 792.0), None);
    }

    #[test]
    fn title_fits_between_the_controls() {
        assert_eq!(title_max_width(300.0, 900.0), 600.0 - 2.0 * TITLE_GAP);
        // Overlapping controls leave no room rather than a negative width.
        assert_eq!(title_max_width(520.0, 500.0), 0.0);
        // Room to spare: centred. Otherwise it moves aside instead of being cut.
        assert_eq!(title_left(500.0, 100.0, 300.0, 900.0), 450.0);
        assert_eq!(title_left(400.0, 200.0, 350.0, 900.0), 350.0 + TITLE_GAP);
        assert_eq!(title_left(500.0, 200.0, 100.0, 550.0), 550.0 - TITLE_GAP - 200.0);
    }

    /// Lay out a title in a real egui frame, checking baselines and returning (text, width, dot width).
    fn layout_title(title: &str, dirty: bool, max_w: f32) -> (String, f32, f32) {
        let ctx = egui::Context::default();
        ctx.set_fonts(theme::font_definitions());
        let mut out = (String::new(), 0.0, 0.0);
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let (galley, dot) = title_galleys(ui.painter(), title, dirty, max_w, Color32::WHITE);
            for row in &galley.rows {
                if let Some(first) = row.glyphs.first() {
                    assert!(row.glyphs.iter().all(|glyph| (glyph.pos.y - first.pos.y).abs() < 0.01), "title glyphs share a baseline: {title:?}");
                }
            }
            // The glyphs actually drawn: `galley.text()` is the untruncated source.
            let shown = galley.rows.iter().flat_map(|r| r.glyphs.iter().map(|g| g.chr)).collect();
            out = (shown, galley.size().x, dot.map_or(0.0, |d| d.size().x));
        });
        frame.textures_delta.clear(); // nothing consumes the atlas in a headless test
        out
    }

    #[test]
    fn long_title_is_truncated_with_an_ellipsis() {
        let long = format!("资产清单2026第4季度-{}-中文 (1).xlsx", "3FMyNTYg2gDaANiAAACq20AAAAQMBqug".repeat(4));
        let (text, w, _) = layout_title(&long, false, 300.0);
        assert!(text.ends_with('…'), "truncated title ends with an ellipsis: {text:?}");
        assert!(text.chars().count() < long.chars().count());
        assert!(w <= 300.0, "title stays within its room: {w}");
    }

    #[test]
    fn short_title_is_left_whole() {
        let (text, _, _) = layout_title("Book1.xlsx", false, 300.0);
        assert_eq!(text, "Book1.xlsx");
    }

    #[test]
    fn unsaved_dot_survives_truncation() {
        let long = "a very long workbook name ".repeat(20);
        let (text, w, dot_w) = layout_title(&long, true, 200.0);
        assert!(dot_w > 0.0, "the unsaved marker is laid out");
        assert!(text.ends_with('…'));
        assert!(w + dot_w <= 200.0, "title and marker fit together: {}", w + dot_w);
    }

    #[test]
    fn no_room_draws_nothing_but_does_not_crash() {
        let (_, w, _) = layout_title("Book1.xlsx", true, 0.0);
        assert!(w <= 20.0, "a zero-width slot leaves at most the ellipsis: {w}");
    }
}
