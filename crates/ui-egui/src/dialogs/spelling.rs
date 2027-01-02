use super::{Dialog, Json, SheetApp, json};
use crate::grid::single::{self, Controls};

pub(super) fn spelling(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog, open: &mut bool) {
    let mut kept = std::mem::take(&mut app.pane_controls);
    check(app, &mut kept, ui, d, open);
    app.pane_controls = kept;
}

fn check(app: &mut SheetApp, kept: &mut Controls, ui: &mut egui::Ui, d: &mut Dialog, open: &mut bool) {
    let id = ui.scope_id().with("spelling");
    let r = d.result.clone().unwrap_or(Json::Null);
    if let Some(e) = r.get("error").and_then(Json::as_str) {
        ui.label(app.ui.language.tr_error(e));
        return;
    }
    let issues = r["issues"].as_array().cloned().unwrap_or_default();
    let Some(it) = issues.get(d.list_index) else {
        ui.label(crate::i18n::ui_tr(ui, "The spelling check is complete for the entire sheet."));
        if single::button(kept, ui, id.with("ok"), crate::i18n::ui_tr(ui, "OK")) {
            *open = false;
        }
        return;
    };
    let word = it["word"].as_str().unwrap_or("").to_string();
    let cell = it["cell"].as_str().unwrap_or("").to_string();
    ui.label(crate::i18n::ui_fill(ui, "Not in Dictionary ({cell}):", &[("cell", &cell)]));
    ui.label(egui::RichText::new(&word).strong().color(crate::theme::Tokens::get(ui.ctx()).danger));
    let sugg: Vec<String> =
        it["suggestions"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    ui.label(crate::i18n::ui_tr(ui, "Suggestions:"));
    let mut pick = d.values.get("pick").and_then(Json::as_str).unwrap_or("").to_string();
    for (at, s) in sugg.iter().enumerate() {
        if single::choice(kept, ui, ui.scope_id().with(("spelling suggestion", at)), s, pick == *s) {
            pick = s.clone();
        }
    }
    if sugg.is_empty() {
        ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "(No suggestions)")).italics());
    }
    d.values.insert("pick".into(), json!(pick.clone()));
    let _ = app.session.run("selection.set", json!({"cell": cell}));
    ui.horizontal(|ui| {
        if single::button(kept, ui, id.with("ignore"), crate::i18n::ui_tr(ui, "Ignore Once")) {
            d.list_index += 1;
        }
        if single::button(kept, ui, id.with("add"), crate::i18n::ui_tr(ui, "Add to Dictionary")) {
            let _ = app.session.run("review.addToDictionary", json!({"word": word}));
            d.list_index += 1;
        }
        if !pick.is_empty() {
            if single::button(kept, ui, id.with("change"), crate::i18n::ui_tr(ui, "Change")) {
                app.run_or_alert("review.changeSpelling", json!({"cell": cell, "word": word, "to": pick}));
                d.list_index += 1;
            }
            if single::button(kept, ui, id.with("changeAll"), crate::i18n::ui_tr(ui, "Change All")) {
                app.run_or_alert("review.changeSpelling", json!({"word": word, "to": pick, "all": true}));
                d.list_index += 1;
            }
        }
    });
}
