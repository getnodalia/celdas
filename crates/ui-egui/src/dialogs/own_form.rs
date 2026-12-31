//! Forms made only of choices and ticks, built from Nodui's own components.

use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, View, column_with, empty, sized};

use super::{Dialog, Field, Json, json};
use crate::SheetApp;
use crate::own::{HEADING, Look, ROW, still_shown, this_pass};

/// Space between the lines.
const GAP: f32 = 2.0;

type Options = Vec<(&'static str, &'static str)>;

/// The fields of such a form, kept while the dialog stays open.
pub(crate) struct OwnForm {
    host: nodui_kit_egui::Host,
    choices: Vec<(&'static str, Options, Signal<usize>)>,
    checks: Vec<(&'static str, Signal<bool>)>,
    height: f32,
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
        let mut height = 0.0;
        let mut add = |lines: &mut Vec<View>, line: View, tall: f32| {
            height += tall + if lines.is_empty() { 0.0 } else { GAP };
            lines.push(line);
        };
        for field in &d.fields {
            // A little more air between one field and the next.
            if !lines.is_empty() {
                add(&mut lines, sized(Some(0.0), Some(0.0), empty()), 0.0);
            }
            match field {
                Field::Choice { key, label, options } => {
                    let chosen = Signal::new(usize::MAX);
                    add(&mut lines, look.heading(language.tr(label)), HEADING);
                    for (value, (_, text)) in options.iter().enumerate() {
                        add(&mut lines, look.choice(language.tr(text), value, chosen.clone()), ROW);
                    }
                    choices.push((*key, options.clone(), chosen));
                }
                Field::Check { key, label } => {
                    let checked = Signal::new(false);
                    add(&mut lines, look.check(language.tr(label), checked.clone()), ROW);
                    checks.push((*key, checked));
                }
                _ => {}
            }
        }
        let host = nodui_kit_egui::Host::new(column_with(GAP, Align::Start, lines));
        Self { host, choices, checks, height, name: d.name.clone(), look, language, shown: (egui::ViewportId::ROOT, 0) }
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
        self.host.show(ui, egui::vec2(ui.available_width(), self.height));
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
    let look = Look::of(ui);
    let kept = app.own_form.take().filter(|f| f.name == d.name && f.look == look && f.language == language && still_shown(ui, f.shown));
    let mut form = kept.unwrap_or_else(|| Box::new(OwnForm::new(look, language, d)));
    form.shown = this_pass(ui);
    form.show(ui, d);
    app.own_form = Some(form);
}
