//! Forms made only of choices and ticks, built from Nodui's own components.

use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, column_with};

use super::{Dialog, Field, Json, json};
use crate::SheetApp;
use crate::own::{Look, ROW, still_shown, this_pass};

/// Space between the lines.
const GAP: f32 = 2.0;

type Options = Vec<(&'static str, &'static str)>;

/// The fields of such a form, kept while the dialog stays open.
pub(crate) struct OwnForm {
    host: nodui_kit_egui::Host,
    choices: Vec<(&'static str, Options, Signal<usize>)>,
    checks: Vec<(&'static str, Signal<bool>)>,
    lines: usize,
    name: String,
    look: Look,
    language: crate::i18n::Language,
    shown: (egui::ViewportId, u64),
}

/// Whether every field of the form has a component of Nodui's own. Data Validation's lists and
/// Page Setup's picture of the page order do not yet.
pub(super) fn fits(d: &Dialog) -> bool {
    !d.fields.is_empty()
        && d.name != "dataValidation"
        && d.fields.iter().all(|f| matches!(f, Field::Check { .. }) || matches!(f, Field::Choice { key, .. } if *key != "pageOrder"))
}

impl OwnForm {
    fn new(look: Look, language: crate::i18n::Language, d: &Dialog) -> Self {
        let (mut choices, mut checks, mut lines) = (Vec::new(), Vec::new(), Vec::new());
        for field in &d.fields {
            match field {
                Field::Choice { key, label, options } => {
                    let chosen = Signal::new(usize::MAX);
                    lines.push(look.text(language.tr(label)));
                    for (value, (_, text)) in options.iter().enumerate() {
                        lines.push(look.choice(language.tr(text), value, chosen.clone()));
                    }
                    choices.push((*key, options.clone(), chosen));
                }
                Field::Check { key, label } => {
                    let checked = Signal::new(false);
                    lines.push(look.check(language.tr(label), checked.clone()));
                    checks.push((*key, checked));
                }
                _ => {}
            }
        }
        let count = lines.len();
        let host = nodui_kit_egui::Host::new(column_with(GAP, Align::Start, lines));
        Self { host, choices, checks, lines: count, name: d.name.clone(), look, language, shown: (egui::ViewportId::ROOT, 0) }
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
        let lines = self.lines as f32;
        self.host.show(ui, egui::vec2(ui.available_width(), lines * ROW + (lines - 1.0).max(0.0) * GAP));
        let mut changed = false;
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
        if changed {
            ui.ctx().request_repaint();
        }
    }
}

/// Draws the fields of a form that [`fits`].
pub(super) fn own_form(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog) {
    let language = crate::i18n::current(ui.ctx());
    let look = Look { tokens: crate::theme::Tokens::get(ui.ctx()), size: egui::TextStyle::Body.resolve(ui.style()).size };
    let kept = app.own_form.take().filter(|f| f.name == d.name && f.look == look && f.language == language && still_shown(ui, f.shown));
    let mut form = kept.unwrap_or_else(|| Box::new(OwnForm::new(look, language, d)));
    form.shown = this_pass(ui);
    form.show(ui, d);
    app.own_form = Some(form);
}
