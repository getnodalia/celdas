// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a running VBA macro says and asks: its `MsgBox` messages one at a time, and the boxes for
//! `MsgBox` with a choice, `InputBox`, `Application.InputBox` (cells can be picked on the sheet
//! meanwhile), `GetOpenFilename`, `GetSaveAsFilename` and `FileDialog`. A UserForm has its own
//! window (`macro_form`).
//!
//! The engine holds the question ([`celdas_engine::Session::vba_question`]); each button answers
//! it with `vba.answer`, which also gives back what the macro's own command would have.

use std::collections::VecDeque;

use egui::{Align, Align2, Key, Layout, RichText, Sense, Ui, vec2};
use nodalia_theme::office_chrome::{footer_style, primary_button};
use serde_json::{Value as Json, json};

use crate::theme::{self, Tokens};
use crate::{SheetApp, i18n, macro_ui};

/// How wide the boxes are.
const WIDTH: f32 = 400.0;

/// What macros said and what one asks.
#[derive(Clone, Debug, Default)]
pub struct Asks {
    /// Messages not shown yet.
    said: VecDeque<Json>,
    /// The macro's message `SheetApp::message` holds, with its icon.
    showing: Option<((String, String), Option<String>)>,
    /// The box of the question being asked.
    open: Option<Open>,
    /// What to go on with once the macro has its answers.
    pub(crate) then: Option<Then>,
    /// The menu a right click opens once its macro lets it: where, and whose header (rows?).
    pub(crate) menu: Option<(egui::Pos2, Option<bool>)>,
}

/// What waited for a macro's answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// Closing the workbook that was just saved.
    Close,
    /// Quitting the app.
    Quit,
}

#[derive(Clone, Debug)]
struct Open {
    question: Json,
    entry: String,
    problem: Option<String>,
    /// The selection last seen, so that only a new one is written into the box.
    seen: String,
    /// The keyboard was given to the box.
    focused: bool,
    /// What a UserForm keeps while it is filled in.
    form: crate::macro_form::FormUi,
}

/// Whether a macro waits for an answer (its box has the keyboard).
pub fn asking(app: &SheetApp) -> bool {
    app.session.vba_question().is_some()
}

/// Shows what a macro said, one message after the other.
pub fn say(app: &mut SheetApp, messages: impl IntoIterator<Item = Json>) {
    app.macros.asks.said.extend(messages);
    next(app);
}

fn next(app: &mut SheetApp) {
    if app.message.is_some() {
        return;
    }
    let Some(m) = app.macros.asks.said.pop_front() else {
        app.macros.asks.showing = None;
        return;
    };
    let title = m["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Celdas").to_string();
    let message = (title, m["text"].as_str().unwrap_or_default().to_string());
    app.macros.asks.showing = Some((message.clone(), m["icon"].as_str().map(str::to_string)));
    app.message = Some(message);
}

/// The icon of the message being shown when a macro said it, and `None` when the app did.
pub(crate) fn said_icon(app: &SheetApp) -> Option<Option<String>> {
    let (message, icon) = app.macros.asks.showing.as_ref()?;
    (app.message.as_ref() == Some(message)).then(|| icon.clone())
}

/// The icon of a message: `stop`, `question`, `exclamation` or `information`.
pub(crate) fn paint_icon(ui: &mut Ui, icon: &str) {
    let t = Tokens::get(ui.ctx());
    let (fill, ink, mark) = match icon {
        "stop" => (t.danger, t.on_accent, "×"),
        "question" => (t.accent, t.on_accent, "?"),
        "information" => (t.accent, t.on_accent, "i"),
        _ => (t.warning, t.on_warning, "!"),
    };
    let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 16.0, fill);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, mark, theme::ui_bold(20.0), ink);
}

/// What was picked in a box.
enum Picked {
    Answer(Json),
    Stop,
}

/// Draws what is next: a message (see [`crate::widgets::message_box`]), then the question.
pub fn show(app: &mut SheetApp, ctx: &egui::Context) {
    next(app);
    let Some(question) = app.session.vba_question() else {
        app.macros.asks.open = None;
        return;
    };
    if app.macros.asks.open.as_ref().is_none_or(|o| o.question != *question) {
        let question = question.clone();
        let entry = match question["kind"].as_str() {
            Some("saveFile" | "openFile" | "folder") => suggested_path(&question),
            _ => question["default"].as_str().unwrap_or_default().to_string(),
        };
        let messages = question["messages"].as_array().cloned().unwrap_or_default();
        let seen = selection(app);
        let form = crate::macro_form::FormUi::of(&question);
        app.macros.asks.open = Some(Open { question, entry, problem: None, seen, focused: false, form });
        say(app, messages);
    }
    if app.message.is_some() {
        return;
    }
    let Some(mut open) = app.macros.asks.open.take() else { return };
    let kind = open.question["kind"].as_str().unwrap_or_default().to_string();
    let picked = match kind.as_str() {
        "message" => message(ctx, &open.question),
        "form" => crate::macro_form::show(app, ctx, &open.question, &mut open.form).map(|did| match did {
            crate::macro_form::Did::Answer(a) => Picked::Answer(a),
            crate::macro_form::Did::Stop => Picked::Stop,
        }),
        "openFile" | "saveFile" | "folder" if app.services.pick_files.is_some() => {
            let picked = app.services.pick_files.as_ref().and_then(|pick| pick(&open.question));
            Some(Picked::Answer(match picked {
                Some(list) if open.question["multiple"] == true && !list.is_empty() => json!(list),
                Some(list) => list.into_iter().next().map_or(Json::Null, Json::String),
                None => Json::Null,
            }))
        }
        "value" => {
            follow_selection(app, &mut open);
            value(app, ctx, &mut open)
        }
        _ => {
            let mut picked = None;
            modal(ctx, |ui| picked = entry(ui, &mut open));
            picked
        }
    };
    app.macros.asks.open = Some(open);
    if let Some(p) = picked {
        answer(app, ctx, p);
    }
}

/// The frame of the boxes that speak or ask.
pub(crate) fn frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin { left: 20, right: 20, top: 18, bottom: 16 })
}

/// The title of a box.
pub(crate) fn heading(text: &str) -> RichText {
    RichText::new(text).font(theme::ui_bold(15.0))
}

fn modal(ctx: &egui::Context, add: impl FnOnce(&mut Ui)) {
    egui::Modal::new(egui::Id::unique("celdas.macro_ask")).frame(frame(ctx)).show(ctx, |ui| {
        ui.set_width(WIDTH);
        add(ui);
    });
}

/// The folder and name a file question starts with.
fn suggested_path(q: &Json) -> String {
    let (folder, name) = (q["folder"].as_str().unwrap_or_default(), q["name"].as_str().unwrap_or_default());
    if folder.is_empty() || name.contains(['/', '\\']) || (name.is_empty() && q["kind"] != "folder") {
        return name.to_string();
    }
    std::path::Path::new(folder).join(name).to_string_lossy().into_owned()
}

fn title_of(q: &Json) -> &str {
    q["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Celdas")
}

/// The row of buttons: Stop Macro at one end; the choices at the other, in order, the proposed one
/// in the accent colour. Returns the choice clicked, or `Err` for Stop Macro.
fn buttons(ui: &mut Ui, choices: &[&str], default: usize, focus: bool) -> Option<Result<usize, ()>> {
    let mut picked = None;
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let pal = theme::palette_of(&Tokens::get(ui.ctx()));
        footer_style(ui, &pal);
        // The way out of a macro that keeps asking, quieter than its own answers.
        if ui.add(egui::Button::new(i18n::ui_tr(ui, "Stop Macro")).frame_when_inactive(false)).clicked() {
            picked = Some(Err(()));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (k, name) in choices.iter().enumerate().rev() {
                let text = i18n::ui_tr(ui, name);
                let size = vec2(72.0, 0.0);
                let r = if k == default { ui.add(primary_button(&pal, text).min_size(size)) } else { ui.add(egui::Button::new(text).min_size(size)) };
                if focus && k == default && ui.memory(|m| m.focused()).is_none() {
                    r.request_focus();
                }
                if r.clicked() {
                    picked = Some(Ok(k));
                }
            }
        });
    });
    picked
}

fn label_of(button: &str) -> &'static str {
    match button {
        "cancel" => "Cancel",
        "abort" => "Abort",
        "retry" => "Retry",
        "ignore" => "Ignore",
        "yes" => "Yes",
        "no" => "No",
        _ => "OK",
    }
}

fn message(ctx: &egui::Context, q: &Json) -> Option<Picked> {
    let names: Vec<&str> = q["buttons"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
    let labels: Vec<&str> = names.iter().map(|n| label_of(n)).collect();
    let default = names.iter().position(|n| q["default"] == **n).unwrap_or(0);
    let mut picked = None;
    modal(ctx, |ui| {
        ui.horizontal(|ui| {
            if let Some(icon) = q["icon"].as_str() {
                paint_icon(ui, icon);
                ui.add_space(6.0);
            }
            ui.vertical(|ui| {
                ui.label(heading(title_of(q)));
                ui.add(egui::Label::new(q["text"].as_str().unwrap_or_default()).wrap());
            });
        });
        // Escape answers only where there is a Cancel, as in Excel.
        let cancel = names.iter().position(|n| *n == "cancel").filter(|_| ui.input(|i| i.key_pressed(Key::Escape)));
        picked = buttons(ui, &labels, default, true).or(cancel.map(Ok));
    });
    Some(match picked? {
        Ok(k) => Picked::Answer(json!(names.get(k)?)),
        Err(()) => Picked::Stop,
    })
}

/// A box to type in: its prompt, the text, what is wrong with it, OK and Cancel.
fn entry(ui: &mut Ui, open: &mut Open) -> Option<Picked> {
    let t = Tokens::get(ui.ctx());
    let file = matches!(open.question["kind"].as_str(), Some("openFile" | "saveFile" | "folder"));
    ui.label(heading(title_of(&open.question)));
    ui.add_space(2.0);
    let prompt = match open.question["text"].as_str() {
        _ if file => i18n::ui_tr(ui, "File name:"),
        text => text.unwrap_or_default(),
    };
    let label = ui.add(egui::Label::new(if prompt.is_empty() { title_of(&open.question) } else { prompt }).wrap());
    ui.add_space(6.0);
    let field = egui::TextEdit::singleline(&mut open.entry).id(egui::Id::unique("celdas.macro_ask.entry")).desired_width(f32::INFINITY);
    let r = ui.add(field).labelled_by(label.id);
    if !open.focused {
        r.request_focus();
        // The first frame of a new window is an invisible one, where nothing takes the focus.
        if r.has_focus() {
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), r.id).unwrap_or_default();
            let end = egui::text::CCursor::new(open.entry.chars().count());
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
            state.store(ui.ctx(), r.id);
            open.focused = true;
        }
    }
    if r.changed() {
        open.problem = None;
    }
    if let Some(p) = &open.problem {
        ui.add_space(4.0);
        ui.label(RichText::new(i18n::current(ui.ctx()).tr_error(p)).color(t.danger));
    }
    let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    let clicked = buttons(ui, &["OK", "Cancel"], 0, false);
    match clicked {
        Some(Err(())) => Some(Picked::Stop),
        Some(Ok(1)) => Some(Picked::Answer(Json::Null)),
        None if escape => Some(Picked::Answer(Json::Null)),
        Some(Ok(_)) => Some(typed(open, file)),
        None if enter && open.focused => Some(typed(open, file)),
        None => None,
    }
}

fn typed(open: &Open, file: bool) -> Picked {
    let text = open.entry.trim();
    // No file name is no file.
    Picked::Answer(if file && text.is_empty() { Json::Null } else { json!(open.entry) })
}

/// `Application.InputBox`: a window beside the sheet, so that cells can be picked into it.
fn value(app: &mut SheetApp, ctx: &egui::Context, open: &mut Open) -> Option<Picked> {
    let mut picked = None;
    let place = app.grid.rect.unwrap_or_else(|| ctx.content_rect());
    egui::Window::new(title_of(&open.question))
        .id(egui::Id::unique("celdas.macro_ask.value"))
        .title_bar(false)
        .frame(frame(ctx))
        .resizable(false)
        .default_pos(egui::pos2(place.center().x - WIDTH / 2.0, place.top() + 60.0))
        .show(ctx, |ui| {
            ui.set_width(WIDTH);
            picked = entry(ui, open);
        });
    picked
}

/// The selection as a reference, with its sheet.
fn selection(app: &SheetApp) -> String {
    let Some(doc) = app.session.active() else { return String::new() };
    let areas: Vec<String> = doc.selection.ranges.iter().map(crate::dialogs::absolute).collect();
    let sheet = doc.wb.active().map(|s| celdas_engine::formula::quote_sheet(&s.name)).unwrap_or_default();
    format!("{sheet}!{}", areas.join(","))
}

/// Writes a new selection into the box: the address where a range is asked for, a formula
/// anywhere else.
fn follow_selection(app: &SheetApp, open: &mut Open) {
    let now = selection(app);
    if now == open.seen {
        return;
    }
    let before = open.seen.rsplit_once('!').map(|(s, _)| s.to_string());
    open.seen = now.clone();
    let Some((sheet, areas)) = now.rsplit_once('!') else { return };
    // On the sheet the question began on the address is enough.
    let reference = if before.as_deref() == Some(sheet) && !open.entry.contains('!') { areas.to_string() } else { now.clone() };
    let cells = open.question["type"].as_i64().is_some_and(|t| t & 8 != 0);
    open.entry = if cells { reference } else { format!("={reference}") };
    open.problem = None;
    open.focused = false;
}

/// Answers the question (or stops the macro) and takes in what its command gives back.
fn answer(app: &mut SheetApp, ctx: &egui::Context, picked: Picked) {
    // The key that answered is spent: it must not close the message that may come next.
    ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, Key::Enter);
        i.consume_key(egui::Modifiers::NONE, Key::Escape);
    });
    let command = app.session.vba_question().and_then(|q| q["command"].as_str()).unwrap_or_default().to_string();
    let params = match picked {
        Picked::Answer(a) => json!({"answer": a}),
        Picked::Stop => json!({"stop": true}),
    };
    match app.run("vba.answer", params) {
        Ok(v) => {
            app.macros.asks.open = None;
            took(app, ctx, &command, &v);
        }
        Err(e) if e.contains("`vba.answer`") && asking(app) => {
            if let Some(o) = app.macros.asks.open.as_mut() {
                o.problem = Some(crate::clean_error(&e));
                o.focused = false;
            }
            return;
        }
        Err(e) => {
            app.macros.asks.open = None;
            app.macros.asks.then = None;
            macro_ui::note_failure(app, "Celdas", &command, &e);
        }
    }
    if asking(app) {
        return;
    }
    match app.macros.asks.then.take() {
        Some(Then::Quit) => app.continue_quit(ctx),
        Some(Then::Close) => {
            app.run_or_alert("file.close", json!({"force": true, "document": true}));
        }
        None => {}
    }
}

/// What the macro's command gave back after an answer.
fn took(app: &mut SheetApp, ctx: &egui::Context, command: &str, v: &Json) {
    if v.get("asking").is_some() {
        return;
    }
    if v["stopped"] == true {
        app.macros.asks.then = None;
        app.toast = Some((app.ui.language.tr("The macro was stopped.").into(), crate::now_ms()));
        if command == "vba.immediate" {
            app.macros.vba_result = Some((command.into(), json!({"output": [], "messages": []})));
        }
        return;
    }
    match command {
        "vba.run" | "vba.immediate" | "vba.debug" | "vba.enableEvents" | "vba.trigger" => macro_ui::note_result(app, command, &json!({}), v),
        // The double click goes on to edit the cell, unless the macro cancelled that.
        "vba.cellClick" if v["cancel"] != true && v["button"] == "double" => app.begin_edit(None, false),
        "vba.cellClick" => {
            let menu = app.macros.asks.menu.take().filter(|_| v["cancel"] != true);
            match menu {
                Some((at, Some(rows))) => app.grid.header_menu = Some((at, rows)),
                Some((at, None)) => {
                    app.grid.context_menu = Some(at);
                    app.grid.context_menu_frame = ctx.cumulative_frame_nr();
                }
                None => {}
            }
        }
        _ => {
            if let Some((id, params)) = app.session.take_vba_goes_on() {
                app.run_or_alert(&id, params);
            }
        }
    }
}
