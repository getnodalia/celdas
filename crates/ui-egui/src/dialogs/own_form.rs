//! Forms made of choices, ticks, lines of text, numbers, passwords and remarks, built from Nodui's own components.

use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, View, column_with, empty, row_with, sized};

use celdas_engine::model::PageOrder;

use super::{Dialog, Field, Json, json};
use crate::SheetApp;
use crate::own::{AREA, BESIDE, BOX, HEADING, ListLook, Look, PAGES, PICKER, ROW, VALUE, still_shown, this_pass};

/// Space between the lines.
const GAP: f32 = 2.0;

/// What a number adds below itself, so that the next field starts where it did with egui.
const NUMBER_AIR: f32 = 2.0;

/// The width of a box of text.
const WIDE: f32 = 320.0;

/// The width of a list that drops down.
const PICKER_WIDE: f32 = 300.0;

type Options = Vec<(&'static str, &'static str)>;

/// The fields of such a form, kept while the dialog stays open.
pub(crate) struct OwnForm {
    host: nodui_kit_egui::Host,
    choices: Vec<(&'static str, Options, Signal<usize>)>,
    checks: Vec<(&'static str, Signal<bool>)>,
    /// Each box with what it was last told or said, to tell typing from a change made elsewhere.
    texts: Vec<(&'static str, Signal<String>, String)>,
    /// Each number with what it was last told or said.
    numbers: Vec<(&'static str, Signal<f64>, f64)>,
    /// "Show password", if the form has a password.
    show_password: Option<Signal<bool>>,
    height: f32,
    width: f32,
    name: String,
    had_keyboard: bool,
    look: Look,
    language: crate::i18n::Language,
    shown: (egui::ViewportId, u64),
    /// The fields the form was built from: Data Validation changes them as you choose.
    fields: Vec<(&'static str, &'static str)>,
}

/// What tells one set of fields from another.
fn shape(d: &Dialog) -> Vec<(&'static str, &'static str)> {
    d.fields
        .iter()
        .filter_map(|f| match f {
            Field::Choice { key, label, .. } | Field::Text { key, label } => Some((*key, *label)),
            Field::Check { key, label } => Some((*key, *label)),
            _ => None,
        })
        .collect()
}

/// Whether every field of the form has a component of Nodui's own.
pub(super) fn fits(d: &Dialog) -> bool {
    !d.fields.is_empty()
        && d.pick.is_none()
        && d.fields.iter().all(|f| match f {
            Field::Check { .. } | Field::Choice { .. } | Field::Text { .. } | Field::Password { .. } | Field::Number { .. } => true,
            Field::Note(text) => !text.contains('\n'),
            _ => false,
        })
}

impl OwnForm {
    fn new(ui: &egui::Ui, look: Look, language: crate::i18n::Language, d: &Dialog) -> Self {
        let small = egui::TextStyle::Small.resolve(ui.style());
        let mut width = WIDE;
        let mut show_password = None;
        let (mut choices, mut checks, mut lines) = (Vec::new(), Vec::new(), Vec::new());
        let mut height = 0.0;
        let mut texts = Vec::new();
        let mut numbers: Vec<(&'static str, Signal<f64>, f64)> = Vec::new();
        let separator = ui.ctx().options(|o| o.decimal_separator);
        let mut add = |lines: &mut Vec<View>, line: View, tall: f32| {
            height += tall + if lines.is_empty() { 0.0 } else { GAP };
            lines.push(line);
        };
        let mut after_number = false;
        for field in &d.fields {
            // A little more air between one field and the next, and more after a number.
            if !lines.is_empty() {
                let air = if after_number { NUMBER_AIR } else { 0.0 };
                add(&mut lines, sized(Some(0.0), Some(air), empty()), air);
            }
            after_number = matches!(field, Field::Number { .. });
            match field {
                Field::Choice { key, label, options } => {
                    let chosen = Signal::new(usize::MAX);
                    add(&mut lines, look.heading(language.tr(label)), HEADING);
                    if d.name == "dataValidation" {
                        let shown = options.iter().map(|(_, text)| language.tr(text).to_owned()).collect();
                        add(&mut lines, look.picker(ListLook::of(ui), language.tr(label), shown, chosen.clone(), PICKER_WIDE), PICKER);
                    } else if *key == "pageOrder" {
                        // Page Setup pictures the order beside its choices.
                        let radios = options.iter().enumerate().map(|(value, (_, text))| look.choice(language.tr(text), value, chosen.clone()));
                        let radios = column_with(GAP, Align::Start, radios);
                        let orders = options.iter().map(|(id, _)| PageOrder::parse(id).unwrap_or_default()).collect();
                        let tall = (options.len() as f32 * (ROW + GAP) - GAP).max(PAGES.y);
                        let pictured = row_with(24.0, Align::Start, [radios, look.page_order(orders, chosen.clone())]);
                        add(&mut lines, sized(None, Some(tall), pictured), tall);
                    } else {
                        for (value, (_, text)) in options.iter().enumerate() {
                            add(&mut lines, look.choice(language.tr(text), value, chosen.clone()), ROW);
                        }
                    }
                    choices.push((*key, options.clone(), chosen));
                }
                Field::Check { key, label } => {
                    let checked = Signal::new(false);
                    add(&mut lines, look.check(language.tr(label), checked.clone()), ROW);
                    checks.push((*key, checked));
                }
                Field::Text { key, label } => {
                    let shown = written(d, key);
                    let text = Signal::new(shown.clone());
                    let name = language.tr(label);
                    add(&mut lines, look.caption(name), HEADING);
                    let first = texts.is_empty() && numbers.is_empty() && d.focus_first_field;
                    // Comments and notes are many lines long.
                    if *key == "text" {
                        add(&mut lines, look.area(name, text.clone(), WIDE, first), AREA);
                    } else {
                        add(&mut lines, look.line(name, text.clone(), WIDE, first), BOX);
                    }
                    texts.push((*key, text, shown));
                }
                Field::Number { key, label } => {
                    let shown = number(d, key);
                    let value = Signal::new(shown);
                    let name = language.tr(label);
                    let body = egui::TextStyle::Body.resolve(ui.style());
                    let measure = |text: String| ui.fonts_mut(|f| f.layout_no_wrap(text, body.clone(), egui::Color32::WHITE)).size().x.ceil();
                    let wide = VALUE.width.max(measure(shown.to_string()) + 12.0);
                    width = width.max(measure(name.to_owned()) + BESIDE + wide);
                    let first = texts.is_empty() && numbers.is_empty() && d.focus_first_field;
                    add(&mut lines, look.value(name, value.clone(), first, separator, wide), VALUE.height);
                    numbers.push((*key, value, shown));
                }
                Field::Password { key, label } => {
                    let shown = written(d, key);
                    let text = Signal::new(shown.clone());
                    let reveal = show_password.get_or_insert_with(|| Signal::new(d.show_password)).clone();
                    let name = language.tr(label);
                    add(&mut lines, look.caption(name), HEADING);
                    add(&mut lines, look.password(name, text.clone(), WIDE, reveal.clone()), BOX);
                    add(&mut lines, sized(Some(0.0), Some(0.0), empty()), 0.0);
                    add(&mut lines, look.check(language.tr("Show password"), reveal), ROW);
                    texts.push((*key, text, shown));
                }
                Field::Note(note) => {
                    // A note can carry user data (a URL, a file or sheet name); `tr` reads a `|` as a
                    // context separator, so such a note is shown as it is.
                    let shown =
                        if note.contains('|') { note.clone() } else { language.tr_message(note).unwrap_or_else(|| language.tr(note).to_owned()) };
                    let galley = ui.fonts_mut(|f| f.layout_no_wrap(shown.clone(), small.clone(), egui::Color32::WHITE));
                    width = width.max(galley.size().x.ceil());
                    add(&mut lines, look.note(&shown, small.size), ROW);
                }
                _ => {}
            }
        }
        let host = nodui_kit_egui::Host::new(column_with(GAP, Align::Start, lines));
        Self {
            host,
            choices,
            checks,
            texts,
            numbers,
            show_password,
            height,
            width,
            name: d.name.clone(),
            had_keyboard: false,
            look,
            language,
            shown: (egui::ViewportId::ROOT, 0),
            fields: shape(d),
        }
    }

    fn show(&mut self, ui: &mut egui::Ui, d: &mut Dialog) {
        // The dialog's values are the truth: the control channel writes them too.
        let before: Vec<usize> = self
            .choices
            .iter()
            .map(|(key, options, chosen)| {
                let held = d.values.get(*key).and_then(Json::as_str).unwrap_or("");
                let at = options.iter().position(|(value, _)| *value == held).unwrap_or(usize::MAX);
                chosen.set(at);
                at
            })
            .collect();
        let held = |d: &Dialog, key: &str| d.values.get(key).and_then(Json::as_bool).unwrap_or(false);
        for (key, checked) in &self.checks {
            checked.set(held(d, key));
        }
        for (key, text, seen) in &mut self.texts {
            let held = written(d, key);
            if held != *seen {
                text.set(held.clone());
                *seen = held;
            }
        }
        for (key, value, seen) in &mut self.numbers {
            let held = number(d, key);
            if held != *seen {
                value.set(held);
                *seen = held;
            }
        }
        if let Some(reveal) = &self.show_password {
            reveal.set(d.show_password);
        }
        let listing = self.host.core().is_held();
        let shown = self.host.show(ui, egui::vec2(ui.available_width().max(self.width), self.height));
        // Escape and Enter that open, work or close a list are the list's, not the dialog's.
        if listing || self.host.core().is_held() {
            ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
            });
        }
        let mut changed = false;
        // Only once a box has had the keyboard for two passes: the window may be left out of one
        // as it opens, and the form built again then has to ask for the keyboard again.
        if !(self.texts.is_empty() && self.numbers.is_empty()) && shown.has_focus() {
            d.focus_first_field &= !self.had_keyboard;
            self.had_keyboard = true;
        }
        for (key, text, seen) in &mut self.texts {
            let typed = text.get();
            if typed != *seen {
                d.values.insert((*key).into(), json!(typed));
                *seen = typed;
                changed = true;
            }
        }
        for (key, value, seen) in &mut self.numbers {
            let typed = value.get();
            if typed != *seen {
                d.values.insert((*key).into(), json!(typed));
                *seen = typed;
                changed = true;
            }
        }
        for ((key, options, chosen), before) in self.choices.iter().zip(before) {
            if let Some((value, _)) = options.get(chosen.get()).filter(|_| chosen.get() != before) {
                d.set_value(key, json!(value));
                changed = true;
            }
        }
        for (key, checked) in &self.checks {
            if checked.get() != held(d, key) {
                d.values.insert((*key).into(), json!(checked.get()));
                changed = true;
            }
        }
        if let Some(reveal) = self.show_password.as_ref().filter(|r| r.get() != d.show_password) {
            d.show_password = reveal.get();
            changed = true;
        }
        if changed {
            ui.ctx().request_repaint();
        }
    }
}

/// What a box shows for the value the dialog holds.
fn written(d: &Dialog, key: &str) -> String {
    d.values
        .get(key)
        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() }))
        .unwrap_or_default()
}

/// The number the dialog holds.
fn number(d: &Dialog, key: &str) -> f64 {
    d.values.get(key).and_then(Json::as_f64).unwrap_or(0.0)
}

/// Draws the fields of a form that [`fits`].
pub(super) fn own_form(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog) {
    let language = crate::i18n::current(ui.ctx());
    let look = Look::of(ui);
    let kept = app
        .own_form
        .take()
        .filter(|f| f.name == d.name && f.look == look && f.language == language && still_shown(ui, f.shown) && f.fields == shape(d));
    let mut form = kept.unwrap_or_else(|| Box::new(OwnForm::new(ui, look, language, d)));
    form.shown = this_pass(ui);
    form.show(ui, d);
    app.own_form = Some(form);
}
