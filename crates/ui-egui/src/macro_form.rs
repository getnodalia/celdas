// SPDX-License-Identifier: MIT OR Apache-2.0
//! The window of a UserForm that a running macro shows.
//!
//! The engine asks with the form as it is now ([`celdas_engine::Session::vba_question`]); what the
//! person does goes back as a list of actions. Every answer runs the macro again, so what no code
//! listens to is only noted here, and goes along with the next thing that some code does.

use std::collections::HashMap;

use egui::text::{CCursor, CCursorRange};
use egui::{
    Align, Align2, Color32, CornerRadius, Event, Key, Layout, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle, Ui, UiBuilder,
    pos2, vec2,
};
use nodalia_theme::office_chrome::{footer_style, primary_button};
use serde_json::{Value as Json, json};

use crate::theme::{self, Tokens};
use crate::{SheetApp, i18n, macro_ask};

/// Pixels for each point of a form's design, when there is room.
const SCALE: f32 = 1.5;
/// The smallest a form is made to fit the window.
const MIN_SCALE: f32 = 0.7;
/// The largest side of a picture that is drawn.
const MAX_PICTURE_SIDE: u32 = 4_096;
/// The room a frame's caption takes from its controls, in points.
const CAPTION: f32 = 6.0;

/// What the window keeps while a form is asked about.
#[derive(Clone, Debug, Default)]
pub(crate) struct FormUi {
    controls: Vec<Json>,
    /// What was done and not told yet.
    pending: Vec<Json>,
    /// The control with the keyboard.
    focus: String,
    /// The keyboard was given to it.
    placed: bool,
    pictures: Pictures,
}

/// The pictures drawn, by the control they are in; `None` for one that can't be read.
#[derive(Clone, Default)]
struct Pictures(HashMap<usize, Option<TextureHandle>>);

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} pictures", self.0.len())
    }
}

impl FormUi {
    pub(crate) fn of(question: &Json) -> FormUi {
        let mut controls = question["controls"].as_array().cloned().unwrap_or_default();
        // The order of Tab; it is also the one they are drawn in.
        controls.sort_by_key(|c| c["tabIndex"].as_i64().unwrap_or(0));
        FormUi { controls, focus: question["focus"].as_str().unwrap_or_default().into(), ..FormUi::default() }
    }

    fn control(&self, name: &str) -> Option<&Json> {
        self.controls.iter().find(|c| c["name"] == *name)
    }
}

/// What the person did that ends this showing of the form.
pub(crate) enum Did {
    Answer(Json),
    Stop,
}

/// What happened in one frame.
#[derive(Default)]
struct Acts {
    list: Vec<Json>,
    /// Some code answers to one of them: tell them now.
    now: bool,
}

impl Acts {
    fn note(&mut self, action: Json, now: bool) {
        self.list.push(action);
        self.now |= now;
    }

    fn set(&mut self, c: &mut Json, key: &str, value: Json) {
        let now = hears(c, &["change", "click", "beforeupdate", "afterupdate", "spinup", "spindown", "scroll"]);
        self.note(json!({"set": c["name"], "value": value}), now);
        c[key] = value;
    }
}

/// Whether some code answers to one of these events of the control.
fn hears(c: &Json, events: &[&str]) -> bool {
    c["events"].as_array().into_iter().flatten().any(|e| events.iter().any(|x| e == x))
}

fn number(c: &Json, key: &str) -> f32 {
    c[key].as_f64().unwrap_or(0.0) as f32
}

fn whole(v: &Json) -> i32 {
    v.as_i64().and_then(|n| i32::try_from(n).ok()).unwrap_or(0)
}

fn text<'a>(c: &'a Json, key: &str) -> &'a str {
    c[key].as_str().unwrap_or_default()
}

/// A colour the form gives as red, green and blue; the system's own colours follow the theme.
fn literal(c: &Json, key: &str) -> Option<Color32> {
    let n = c[key].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|n| n >> 31 == 0)?;
    let [r, g, b, _] = n.to_le_bytes();
    Some(Color32::from_rgb(r, g, b))
}

/// The ink of a control: its own, or one that reads on its own background.
fn ink(ui: &Ui, c: &Json) -> Color32 {
    let t = Tokens::get(ui.ctx());
    let readable = |back: Color32| if theme::luminance(back) > 0.35 { Color32::BLACK } else { Color32::WHITE };
    literal(c, "foreColor").or_else(|| literal(c, "backColor").map(readable)).unwrap_or(t.text)
}

/// The text of a control in its own font, made smaller when the line would not fit.
fn styled(ui: &Ui, c: &Json, shown: &str, scale: f32, room: egui::Vec2) -> RichText {
    let f = &c["font"];
    let size = (f["size"].as_f64().unwrap_or(8.25) as f32 * scale).clamp(6.0, 200.0);
    let family = |size: f32| if f["bold"] == true { theme::ui_bold(size) } else { theme::ui_font(size) };
    let wide = ui.painter().layout_no_wrap(shown.to_string(), family(size), Color32::BLACK).size();
    let one_line = room.y < wide.y * 1.8;
    let size = if one_line && wide.x > room.x && wide.x > 0.0 { size * (room.x / wide.x).max(0.75) } else { size };
    let mut t = RichText::new(shown).font(family(size)).color(ink(ui, c));
    if f["italic"] == true {
        t = t.italics();
    }
    if f["underline"] == true {
        t = t.underline();
    }
    if f["strike"] == true {
        t = t.strikethrough();
    }
    t
}

/// Draws the form of `question`.
pub(crate) fn show(app: &SheetApp, ctx: &egui::Context, question: &Json, form: &mut FormUi) -> Option<Did> {
    let place = app.grid.rect.unwrap_or_else(|| ctx.content_rect());
    let room = ctx.content_rect().size() - vec2(80.0, 140.0);
    let size = vec2(number(question, "width").max(40.0), number(question, "height").max(20.0));
    let scale = SCALE.min(room.x / size.x).min(room.y / size.y).max(MIN_SCALE);
    let mut acts = Acts::default();
    let mut stop = false;
    egui::Window::new(text(question, "caption"))
        .id(egui::Id::unique("celdas.macro_form"))
        .title_bar(false)
        .frame(macro_ask::frame(ctx))
        .resizable(false)
        .default_pos(pos2(place.center().x - size.x * scale / 2.0, (place.center().y - size.y * scale / 2.0 - 40.0).max(20.0)))
        .show(ctx, |ui| {
            ui.set_width((size.x * scale).max(180.0));
            let mut open = true;
            crate::dialogs::dialog_header(ui, text(question, "caption"), i18n::ui_tr(ui, "Close"), &mut open);
            let (rect, r) = ui.allocate_exact_size(size * scale, Sense::click());
            if let Some(back) = literal(question, "backColor") {
                ui.painter().rect_filled(rect.expand(6.0), CornerRadius::same(8), back);
            }
            if r.clicked() && hears(question, &["click"]) {
                acts.note(json!({"click": "UserForm"}), true);
            }
            let mut d = Draw { form, acts: &mut acts, scale };
            d.children(ui, None, rect.min, true);
            d.keys(ui);
            if !open {
                acts.note(json!({"close": true}), true);
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                footer_style(ui, &theme::palette_of(&Tokens::get(ui.ctx())));
                let dim = Tokens::get(ui.ctx()).text_dim;
                // The way out of a form that doesn't close, quieter than its own buttons.
                stop = ui.add(egui::Button::new(RichText::new(i18n::ui_tr(ui, "Stop Macro")).color(dim)).frame_when_inactive(false)).clicked();
            });
        });
    if stop {
        return Some(Did::Stop);
    }
    for a in acts.list {
        // Only the last thing written in a control counts.
        if a.get("set").is_some() && form.pending.last().is_some_and(|p| p.get("set") == a.get("set")) {
            form.pending.pop();
        }
        form.pending.push(a);
    }
    acts.now.then(|| Did::Answer(Json::Array(std::mem::take(&mut form.pending))))
}

struct Draw<'a> {
    form: &'a mut FormUi,
    acts: &'a mut Acts,
    scale: f32,
}

impl Draw<'_> {
    /// Draws the controls in the container `parent`, whose inside begins at `origin`.
    fn children(&mut self, ui: &mut Ui, parent: Option<&str>, origin: egui::Pos2, enabled: bool) {
        for i in 0..self.form.controls.len() {
            let Some(c) = self.form.controls.get(i) else { break };
            if c["parent"].as_str() != parent || c["visible"] == false || c["type"] == "Page" {
                continue;
            }
            let size = vec2(number(c, "width"), number(c, "height")) * self.scale;
            let rect = Rect::from_min_size(origin + vec2(number(c, "left"), number(c, "top")) * self.scale, size);
            let enabled = enabled && c["enabled"] != false;
            let mut c = c.clone();
            let builder = UiBuilder::new().max_rect(rect).id_salt(("celdas.form", text(&c, "name"))).layout(Layout::top_down(Align::Min));
            ui.scope_builder(builder, |ui| {
                if !enabled {
                    ui.disable();
                }
                ui.visuals_mut().override_text_color = None;
                ui.spacing_mut().button_padding = vec2(4.0, 0.0);
                ui.spacing_mut().interact_size.y = 0.0;
                self.control(ui, i, &mut c, rect, enabled);
            });
            if let Some(slot) = self.form.controls.get_mut(i) {
                *slot = c;
            }
        }
    }

    fn control(&mut self, ui: &mut Ui, i: usize, c: &mut Json, rect: Rect, enabled: bool) {
        let name = text(c, "name").to_string();
        let r = match text(c, "type") {
            "Label" => self.label(ui, c, rect),
            "TextBox" => Some(self.text_box(ui, c, rect)),
            "ComboBox" => Some(self.combo(ui, c, rect)),
            "ListBox" => self.list(ui, c, rect),
            "CheckBox" | "OptionButton" => Some(self.check(ui, i, c, rect)),
            "ToggleButton" => {
                let on = c["value"] == true;
                let label = styled(ui, c, text(c, "caption"), self.scale, rect.size() - vec2(8.0, 0.0));
                let r = ui.put(rect, egui::Button::new(label).selected(on).min_size(rect.size()));
                if r.clicked() && c["locked"] != true {
                    self.acts.set(c, "value", json!(!on));
                }
                Some(r)
            }
            "CommandButton" => Some(self.button(ui, i, c, rect)),
            "Frame" => {
                self.frame(ui, c, rect, enabled);
                None
            }
            "MultiPage" => {
                self.pages(ui, c, rect, enabled);
                None
            }
            "TabStrip" => {
                let tabs: Vec<String> = c["tabs"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(str::to_string)).collect();
                let picked = self.tabs(ui, rect, &tabs, whole(&c["value"]));
                if let Some(n) = picked {
                    self.acts.set(c, "value", json!(n));
                }
                None
            }
            "ScrollBar" => Some(self.bar(ui, c, rect)),
            "SpinButton" => Some(self.spin(ui, i, c, rect)),
            "Image" => {
                let t = Tokens::get(ui.ctx());
                match self.picture(ui, i, c) {
                    Some(p) => drop(ui.put(rect, egui::Image::new((p.id(), rect.size())))),
                    None => drop(ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, t.separator), StrokeKind::Inside)),
                }
                hears(c, &["click", "dblclick"]).then(|| {
                    let r = ui.interact(rect, ui.scope_id().with("image"), Sense::click());
                    if r.clicked() && hears(c, &["click"]) {
                        self.acts.note(json!({"click": c["name"]}), true);
                    }
                    r
                })
            }
            _ => {
                let t = Tokens::get(ui.ctx());
                ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, t.separator), StrokeKind::Inside);
                None
            }
        };
        let Some(r) = r else { return };
        if matches!(text(c, "type"), "TextBox" | "ComboBox" | "ScrollBar") {
            let label = self.spoken(i);
            ui.ctx().accesskit_node_builder(r.id, |node| node.set_label(label));
        }
        let tip = text(c, "tip");
        let r = if tip.is_empty() { r } else { r.on_hover_text(tip) };
        self.focus(&r, c, &name);
        if r.double_clicked() && hears(c, &["dblclick"]) {
            self.acts.note(json!({"dblclick": name}), true);
        }
        if r.has_focus() && hears(c, &["keydown", "keyup"]) {
            self.key_events(ui, c, &name);
        }
    }

    /// What a screen reader calls a control with no caption: the label just before it, as forms
    /// are made, or its own name.
    fn spoken(&self, i: usize) -> String {
        let all = &self.form.controls;
        let own = all.get(i).map_or("", |c| text(c, "name"));
        let parent = all.get(i).map(|c| &c["parent"]);
        let before = all.get(..i).unwrap_or_default().iter().rev().find(|c| Some(&c["parent"]) == parent);
        let label = before.filter(|c| c["type"] == "Label").map(|c| text(c, "caption").trim_end_matches(':'));
        label.filter(|l| !l.trim().is_empty()).unwrap_or(own).to_string()
    }

    /// Follows the keyboard: gives it to the control that has it in the form, and tells where the
    /// person takes it.
    fn focus(&mut self, r: &Response, c: &Json, name: &str) {
        if !self.form.placed && name == self.form.focus {
            // The first frame of a new window is an invisible one, where nothing takes the focus.
            r.request_focus();
            self.form.placed = r.has_focus();
        } else if r.gained_focus() && name != self.form.focus {
            let leaving = self.form.control(&self.form.focus).is_some_and(|c| hears(c, &["exit", "beforeupdate", "afterupdate"]));
            // Before what this same frame did in it.
            let at = self.acts.list.iter().position(|a| a.get("set").or(a.get("click")).is_some_and(|n| *n == *name));
            self.acts.list.insert(at.unwrap_or(self.acts.list.len()), json!({"focus": name}));
            self.acts.now |= leaving || hears(c, &["enter"]);
            self.form.focus = name.to_string();
            self.form.placed = true;
        }
    }

    fn label(&mut self, ui: &mut Ui, c: &Json, rect: Rect) -> Option<Response> {
        if let Some(back) = literal(c, "backColor") {
            ui.painter().rect_filled(rect, CornerRadius::same(2), back);
        }
        let shown = styled(ui, c, text(c, "caption"), self.scale, rect.size());
        let align = match whole(&c["align"]) {
            2 => Align::Center,
            3 => Align::Max,
            _ => Align::Min,
        };
        ui.with_layout(Layout::top_down(align), |ui| ui.add(egui::Label::new(shown).wrap().selectable(false).halign(align)));
        hears(c, &["click", "dblclick"]).then(|| {
            let r = ui.interact(rect, ui.scope_id().with("label"), Sense::click());
            if r.clicked() && hears(c, &["click"]) {
                self.acts.note(json!({"click": c["name"]}), true);
            }
            r
        })
    }

    fn button(&mut self, ui: &mut Ui, i: usize, c: &Json, rect: Rect) -> Response {
        let caption = text(c, "caption");
        let b = match self.picture(ui, i, c) {
            Some(p) => {
                let size = p.size_vec2();
                let fit = ((rect.width() - 6.0) / size.x).min((rect.height() - 6.0) / size.y).min(self.scale);
                let image = egui::Image::new((p.id(), size * fit));
                if caption.is_empty() { egui::Button::image(image) } else { egui::Button::image_and_text(image, caption) }
            }
            None => {
                let label = styled(ui, c, caption, self.scale, rect.size() - vec2(8.0, 0.0));
                let own = literal(c, "backColor");
                if c["default"] == true && own.is_none() && c["foreColor"].is_null() {
                    primary_button(&theme::palette_of(&Tokens::get(ui.ctx())), caption)
                } else {
                    let b = egui::Button::new(label);
                    if let Some(back) = own { b.fill(back) } else { b }
                }
            }
        };
        let r = ui.put(rect, b.min_size(rect.size()));
        if r.clicked() {
            self.acts.note(json!({"click": c["name"]}), true);
        }
        r
    }

    fn check(&mut self, ui: &mut Ui, i: usize, c: &mut Json, rect: Rect) -> Response {
        let label = styled(ui, c, text(c, "caption"), self.scale, rect.size() - vec2(22.0, 0.0));
        let on = c["value"] == true;
        let option = c["type"] == "OptionButton";
        let r = ui
            .with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.set_height(rect.height());
                if option { ui.radio(on, label) } else { ui.add(egui::Checkbox::new(&mut on.clone(), label).indeterminate(c["value"].is_null())) }
            })
            .inner;
        if r.clicked() && c["locked"] != true && !(option && on) {
            self.acts.set(c, "value", json!(!on));
            if option {
                let (group, parent) = (c["group"].clone(), c["parent"].clone());
                for (k, other) in self.form.controls.iter_mut().enumerate() {
                    let rival = other["type"] == "OptionButton" && other["group"] == group && (group != "" || other["parent"] == parent);
                    if k != i && rival && other["value"] != false {
                        self.acts.now |= hears(other, &["change"]);
                        other["value"] = json!(false);
                    }
                }
            }
        }
        r
    }

    // ---- text ----

    fn text_box(&mut self, ui: &mut Ui, c: &mut Json, rect: Rect) -> Response {
        let mut typed = text(c, "text").to_string();
        let id = ui.scope_id().with("text");
        if hears(c, &["keypress"]) && ui.memory(|m| m.has_focus(id)) {
            self.key_press(ui, c, id);
        }
        let align = match whole(&c["align"]) {
            2 => Align::Center,
            3 => Align::Max,
            _ => Align::Min,
        };
        let multi = c["multiLine"] == true;
        let edit = if multi { egui::TextEdit::multiline(&mut typed) } else { egui::TextEdit::singleline(&mut typed) };
        let size = (c["font"]["size"].as_f64().unwrap_or(8.25) as f32 * self.scale).clamp(6.0, 200.0);
        let mut edit = edit
            .id(id)
            .font(theme::ui_font(size))
            .text_color(ink(ui, c))
            .align(egui::Align2([align, if multi { Align::Min } else { Align::Center }]))
            .password(c["password"].is_string())
            .interactive(c["locked"] != true)
            .margin(egui::Margin::symmetric(6, 2))
            .min_size(rect.size())
            .desired_width(rect.width() - 12.0);
        if let Some(most) = usize::try_from(whole(&c["maxLength"])).ok().filter(|n| *n > 0) {
            edit = edit.char_limit(most);
        }
        if let Some(back) = literal(c, "backColor") {
            edit = edit.background_color(back);
        }
        let r = if multi { egui::ScrollArea::vertical().max_height(rect.height()).show(ui, |ui| ui.add(edit)).inner } else { ui.put(rect, edit) };
        if !self.form.placed && hears(c, &["keypress"]) && c["name"] == *self.form.focus {
            // Where the code left the caret.
            let (at, n) = (usize::try_from(whole(&c["caret"][0])).unwrap_or(0), usize::try_from(whole(&c["caret"][1])).unwrap_or(0));
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(at), CCursor::new(at + n))));
            state.store(ui.ctx(), id);
        }
        if r.changed() {
            self.acts.set(c, "text", json!(typed));
        }
        r
    }

    /// Gives each character typed to the code that may refuse it, instead of writing it.
    fn key_press(&mut self, ui: &mut Ui, c: &Json, id: egui::Id) {
        let mut typed = String::new();
        ui.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Text(t) => {
                    typed.push_str(t);
                    false
                }
                _ => true,
            });
        });
        let range = egui::text_edit::TextEditState::load(ui.ctx(), id).and_then(|s| s.cursor.char_range());
        let end = text(c, "text").chars().count();
        let (from, to) = range.map_or((end, end), |r| {
            let (a, b) = (r.primary.index.0, r.secondary.index.0);
            (a.min(b), a.max(b))
        });
        for (k, ch) in typed.chars().filter(|ch| !ch.is_control()).enumerate() {
            let at = if k == 0 { [from, to - from] } else { [from + k, 0] };
            self.acts.note(json!({"keypress": c["name"], "key": ch.to_string(), "at": at}), true);
        }
    }

    fn key_events(&mut self, ui: &Ui, c: &Json, name: &str) {
        let events: Vec<(Key, bool, egui::Modifiers)> = ui.input(|i| {
            let key = |e: &Event| match e {
                Event::Key { key, pressed, modifiers, .. } => Some((*key, *pressed, *modifiers)),
                _ => None,
            };
            i.events.iter().filter_map(key).collect()
        });
        for (key, down, m) in events {
            let word = if down { "keydown" } else { "keyup" };
            if let Some(code) = key_code(key).filter(|_| hears(c, &[word])) {
                let shift = i32::from(m.shift) + 2 * i32::from(m.command || m.ctrl) + 4 * i32::from(m.alt);
                // A key goes down before what it writes.
                let wrote = self.acts.list.iter().position(|a| a["set"] == *name).filter(|_| down);
                self.acts.list.insert(wrote.unwrap_or(self.acts.list.len()), json!({word: name, "key": code, "shift": shift}));
                self.acts.now = true;
            }
        }
    }

    // ---- lists ----

    fn combo(&mut self, ui: &mut Ui, c: &mut Json, rect: Rect) -> Response {
        let locked = c["locked"] == true;
        let mut picked = None;
        let r = if c["dropList"] == true {
            let shown = styled(ui, c, text(c, "text"), self.scale, rect.size() - vec2(28.0, 0.0));
            ui.spacing_mut().interact_size.y = rect.height();
            let made = nodalia_ui::ComboBox::from_id_salt("combo").width(rect.width()).selected_text(shown);
            made.show_ui(ui, |ui| picked = self.rows(ui, c, rect.width())).response
        } else {
            let arrow = rect.height().min(26.0);
            let field = Rect::from_min_max(rect.min, pos2(rect.right() - arrow - 2.0, rect.bottom()));
            let r = self.text_box(ui, c, field);
            let button = ui.put(
                Rect::from_min_max(pos2(rect.right() - arrow, rect.top()), rect.max),
                egui::Button::new("").min_size(vec2(arrow, rect.height())),
            );
            triangle(ui, button.rect.center(), true, ink(ui, c));
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, text(c, "name")));
            egui::Popup::menu(&button).show(|ui| {
                ui.set_min_width(rect.width() - 12.0);
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| picked = self.rows(ui, c, rect.width() - 12.0));
            });
            r
        };
        if let Some(n) = picked.filter(|_| !locked) {
            let column = usize::try_from(whole(&c["textColumn"]).max(1) - 1).unwrap_or(0);
            let shown = c["rows"].get(usize::try_from(n).unwrap_or(0)).and_then(|r| r.get(column)).cloned().unwrap_or(json!(""));
            c["text"] = shown;
            self.acts.set(c, "index", json!(n));
        }
        r
    }

    /// The rows of a list to pick one from.
    fn rows(&self, ui: &mut Ui, c: &Json, width: f32) -> Option<i32> {
        let mut picked = None;
        for (n, row) in (0i32..).zip(c["rows"].as_array().into_iter().flatten()) {
            if self.row(ui, c, row, width, whole(&c["index"]) == n).clicked() {
                picked = Some(n);
                ui.close();
            }
        }
        picked
    }

    fn row(&self, ui: &mut Ui, c: &Json, row: &Json, width: f32, on: bool) -> Response {
        let t = Tokens::get(ui.ctx());
        let size = (c["font"]["size"].as_f64().unwrap_or(8.25) as f32 * self.scale).clamp(6.0, 200.0);
        let (rect, r) = ui.allocate_exact_size(vec2(width.max(20.0), size * 1.65), Sense::click());
        let fill = if on {
            t.accent_soft
        } else if r.hovered() {
            t.hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        let cells: Vec<&str> = row.as_array().into_iter().flatten().map(|v| v.as_str().unwrap_or_default()).collect();
        let columns = usize::try_from(whole(&c["columns"])).unwrap_or(cells.len()).max(1);
        let mut x = rect.left() + 6.0;
        for (k, cell) in cells.iter().take(columns).enumerate() {
            let own = c["columnWidths"][k].as_f64().filter(|w| *w >= 0.0).map(|w| w as f32 * self.scale);
            let wide = own.unwrap_or(rect.width() / columns as f32);
            if wide > 0.0 {
                let place = Rect::from_min_max(pos2(x, rect.top()), pos2((x + wide - 4.0).min(rect.right()), rect.bottom()));
                let font = if c["font"]["bold"] == true { theme::ui_bold(size) } else { theme::ui_font(size) };
                ui.painter().with_clip_rect(place.intersect(ui.clip_rect())).text(place.left_center(), Align2::LEFT_CENTER, cell, font, ink(ui, c));
            }
            x += wide;
        }
        r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListBoxOption, ui.is_enabled(), on, cells.first().copied().unwrap_or_default()));
        r
    }

    fn list(&mut self, ui: &mut Ui, c: &mut Json, rect: Rect) -> Option<Response> {
        let back = literal(c, "backColor").unwrap_or(ui.visuals().extreme_bg_color);
        ui.painter().rect_filled(rect, CornerRadius::same(5), back);
        let inner = rect.shrink(3.0);
        let mode = whole(&c["multiSelect"]);
        let mut hit: Option<(i32, Response)> = None;
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().auto_shrink(false).max_height(inner.height()).show(ui, |ui| {
                let rows = c["rows"].as_array().map_or(&[][..], Vec::as_slice);
                for (n, row) in (0i32..).zip(rows) {
                    let on = if mode == 0 { whole(&c["index"]) == n } else { c["picked"].as_array().is_some_and(|p| p.iter().any(|x| *x == n)) };
                    let r = self.row(ui, c, row, inner.width() - 8.0, on);
                    if r.clicked() {
                        hit = Some((n, r));
                    }
                }
            });
        });
        let (n, r) = hit?;
        if ui.is_enabled() && c["locked"] != true {
            if mode == 0 {
                self.acts.set(c, "index", json!(n));
            } else {
                let mut picked: Vec<i32> = c["picked"].as_array().into_iter().flatten().map(whole).collect();
                let adds = mode == 1 || ui.input(|i| i.modifiers.command);
                let was = picked.contains(&n);
                if !adds {
                    picked.clear();
                }
                picked.retain(|p| *p != n);
                if !(adds && was) {
                    picked.push(n);
                }
                self.acts.set(c, "picked", json!(picked));
            }
        }
        // A row has the keyboard, not the list: the form only hears that the list was used.
        let name = text(c, "name").to_string();
        self.form.focus = name.clone();
        self.form.placed = true;
        if r.double_clicked() && hears(c, &["dblclick"]) {
            self.acts.note(json!({"dblclick": name}), true);
        }
        None
    }

    // ---- containers and bars ----

    fn frame(&mut self, ui: &mut Ui, c: &Json, rect: Rect, enabled: bool) {
        let t = Tokens::get(ui.ctx());
        let caption = text(c, "caption");
        let top = if caption.is_empty() { 0.0 } else { CAPTION * self.scale };
        let edge = Rect::from_min_max(pos2(rect.left(), rect.top() + top * 0.8), rect.max);
        if let Some(back) = literal(c, "backColor") {
            ui.painter().rect_filled(edge, CornerRadius::same(6), back);
        }
        ui.painter().rect_stroke(edge, CornerRadius::same(6), Stroke::new(1.0, t.separator), StrokeKind::Inside);
        if !caption.is_empty() {
            let font = theme::ui_bold((c["font"]["size"].as_f64().unwrap_or(8.25) as f32 * self.scale).clamp(6.0, 40.0));
            let shown = ui.painter().layout_no_wrap(caption.to_string(), font, literal(c, "foreColor").unwrap_or(t.text));
            let at = pos2(rect.left() + 10.0, edge.top() - shown.size().y / 2.0);
            ui.painter().rect_filled(Rect::from_min_size(at, shown.size()).expand2(vec2(4.0, 0.0)), 0.0, ui.visuals().window_fill);
            ui.painter().galley(at, shown, t.text);
        }
        let name = text(c, "name").to_string();
        self.children(ui, Some(&name), rect.min + vec2(0.0, top), enabled);
    }

    fn pages(&mut self, ui: &mut Ui, c: &mut Json, rect: Rect, enabled: bool) {
        let name = text(c, "name").to_string();
        let mut pages: Vec<Json> = self.form.controls.iter().filter(|p| p["type"] == "Page" && p["parent"] == *name).cloned().collect();
        pages.sort_by_key(|p| whole(&p["value"]));
        let titles: Vec<String> =
            pages.iter().map(|p| if text(p, "caption").is_empty() { text(p, "name") } else { text(p, "caption") }.to_string()).collect();
        if let Some(n) = self.tabs(ui, rect, &titles, whole(&c["value"])) {
            self.acts.set(c, "value", json!(n));
            // What is on the other page can be used once the macro knows that it shows.
            self.acts.now = true;
        }
        let Some(page) = pages.iter().find(|p| p["value"] == c["value"]).filter(|p| p["visible"] != false) else { return };
        let origin = rect.min + vec2(number(page, "left"), number(page, "top")) * self.scale;
        ui.set_clip_rect(rect.expand(1.0).intersect(ui.clip_rect()));
        self.children(ui, page["name"].as_str(), origin, enabled && page["enabled"] != false);
    }

    /// A row of tabs over a box; gives the one picked.
    fn tabs(&self, ui: &mut Ui, rect: Rect, titles: &[String], on: i32) -> Option<i32> {
        let t = Tokens::get(ui.ctx());
        let height = 15.0 * self.scale;
        let mut picked = None;
        let row = Rect::from_min_size(rect.min, vec2(rect.width(), height));
        ui.painter().rect_stroke(
            Rect::from_min_max(pos2(rect.left(), row.bottom()), rect.max),
            CornerRadius::same(6),
            Stroke::new(1.0, t.separator),
            StrokeKind::Inside,
        );
        ui.scope_builder(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)), |ui| {
            for (n, title) in (0i32..).zip(titles) {
                let color = if n == on { t.accent_text } else { t.text_dim };
                let font = if n == on { theme::ui_bold(8.25 * self.scale) } else { theme::ui_font(8.25 * self.scale) };
                let r = ui.add(
                    egui::Button::new(RichText::new(title).font(font).color(color)).frame_when_inactive(false).min_size(vec2(0.0, height - 3.0)),
                );
                if n == on {
                    let line = Rect::from_min_max(pos2(r.rect.left() + 4.0, row.bottom() - 2.0), pos2(r.rect.right() - 4.0, row.bottom()));
                    ui.painter().rect_filled(line, CornerRadius::same(1), t.accent);
                }
                if r.clicked() && n != on {
                    picked = Some(n);
                }
            }
        });
        picked
    }

    fn bar(&mut self, ui: &mut Ui, c: &mut Json, rect: Rect) -> Response {
        let upright = rect.height() > rect.width();
        let mut v = whole(&c["value"]);
        let (min, max) = (whole(&c["min"]), whole(&c["max"]));
        ui.spacing_mut().slider_width = if upright { rect.height() } else { rect.width() };
        ui.spacing_mut().interact_size.y = if upright { rect.width() } else { rect.height() };
        // An upright bar has its Min at the top.
        let range = if upright { max..=min } else { min..=max };
        let mut slider = egui::Slider::new(&mut v, range).show_value(false);
        if upright {
            slider = slider.vertical();
        }
        let r = ui.put(rect, slider);
        if r.changed() {
            c["value"] = json!(v);
            self.acts.set(c, "value", json!(v));
            // Dragging tells once, when it ends.
            if r.dragged() && !r.drag_stopped() {
                self.acts.now = false;
            }
        } else if r.drag_stopped() {
            self.acts.now |= hears(c, &["change", "scroll", "beforeupdate", "afterupdate"]);
        }
        r
    }

    fn spin(&mut self, ui: &mut Ui, i: usize, c: &mut Json, rect: Rect) -> Response {
        let across = rect.width() > rect.height();
        let half = if across { vec2(rect.width() / 2.0 - 0.5, rect.height()) } else { vec2(rect.width(), rect.height() / 2.0 - 0.5) };
        let first = Rect::from_min_size(rect.min, half);
        let last = Rect::from_min_size(rect.max - half, half);
        let (more, less) = if across { (last, first) } else { (first, last) };
        let mut out = None;
        for (place, up) in [(more, true), (less, false)] {
            let r = ui.put(place, egui::Button::new("").min_size(half));
            let ink = ink(ui, c);
            if across {
                sideways(ui, place.center(), up, ink)
            } else {
                triangle(ui, place.center(), !up, ink)
            }
            let label = format!("{} {}", self.spoken(i), if up { "+" } else { "−" });
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if r.clicked() && c["locked"] != true {
                let (min, max) = (whole(&c["min"]), whole(&c["max"]));
                let step = if up == (max >= min) { whole(&c["smallChange"]) } else { -whole(&c["smallChange"]) };
                let now = whole(&c["value"]).saturating_add(step).clamp(min.min(max), max.max(min));
                self.acts.note(json!({"spin": c["name"], "up": up}), hears(c, &["change", "spinup", "spindown", "afterupdate", "beforeupdate"]));
                c["value"] = json!(now);
            }
            out = Some(out.map_or(r.clone(), |o: Response| o | r));
        }
        out.unwrap_or_else(|| ui.interact(rect, ui.scope_id(), Sense::hover()))
    }

    fn picture(&mut self, ui: &Ui, i: usize, c: &Json) -> Option<TextureHandle> {
        let data = c["picture"].as_str()?;
        let read = || {
            let bytes = celdas_engine::io::base64_decode(data)?;
            let reader = || image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok();
            let (w, h) = reader()?.into_dimensions().ok()?;
            if w.max(h) > MAX_PICTURE_SIDE {
                return None;
            }
            let p = reader()?.decode().ok()?.to_rgba8();
            let size = [usize::try_from(p.width()).ok()?, usize::try_from(p.height()).ok()?];
            let image = egui::ColorImage::from_rgba_unmultiplied(size, p.as_raw());
            Some(ui.ctx().load_texture("celdas.form.picture", image, egui::TextureOptions::LINEAR))
        };
        self.form.pictures.0.entry(i).or_insert_with(read).clone()
    }

    /// Enter is the form's default button and Escape its cancel one.
    fn keys(&mut self, ui: &Ui) {
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let on = self.form.control(&self.form.focus);
        // A button with the keyboard is pressed by Enter, and a box with lines takes it.
        let taken = on.is_some_and(|c| c["type"] == "CommandButton" || c["multiLine"] == true);
        let wanted = if escape { "cancel" } else { "default" };
        if (!enter || taken) && !escape || self.acts.now && self.acts.list.iter().any(|a| a.get("click").is_some()) {
            return;
        }
        let button = self.form.controls.iter().find(|c| c[wanted] == true && c["usable"] != false);
        if let Some(name) = button.map(|c| c["name"].clone()) {
            self.acts.note(json!({"click": name}), true);
        }
    }
}

fn triangle(ui: &Ui, at: egui::Pos2, down: bool, ink: Color32) {
    let d = if down { 1.0 } else { -1.0 };
    let points = vec![at + vec2(-3.5, -2.0 * d), at + vec2(3.5, -2.0 * d), at + vec2(0.0, 2.5 * d)];
    ui.painter().add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
}

fn sideways(ui: &Ui, at: egui::Pos2, right: bool, ink: Color32) {
    let d = if right { 1.0 } else { -1.0 };
    let points = vec![at + vec2(-2.0 * d, -3.5), at + vec2(-2.0 * d, 3.5), at + vec2(2.5 * d, 0.0)];
    ui.painter().add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// The code Windows, and so VBA, gives a key.
fn key_code(key: Key) -> Option<i32> {
    Some(match key {
        Key::Backspace => 8,
        Key::Tab => 9,
        Key::Enter => 13,
        Key::Escape => 27,
        Key::Space => 32,
        Key::PageUp => 33,
        Key::PageDown => 34,
        Key::End => 35,
        Key::Home => 36,
        Key::ArrowLeft => 37,
        Key::ArrowUp => 38,
        Key::ArrowRight => 39,
        Key::ArrowDown => 40,
        Key::Insert => 45,
        Key::Delete => 46,
        other => {
            let name = other.name();
            let mut chars = name.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => i32::try_from(u32::from(c.to_ascii_uppercase())).ok()?,
                (Some('F'), Some(_)) => 111 + name.get(1..)?.parse::<i32>().ok().filter(|n| (1..=16).contains(n))?,
                _ => return None,
            }
        }
    })
}
