use super::show::ok_cancel;
use super::{Dialog, Json, Key, SheetApp, json};
use crate::grid::single;

/// Draws the Find/Replace form with case, whole-cell and workbook options, requests field focus once, and runs find/replace with the current parameters.
pub(super) fn find(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog) {
    let mut kept = std::mem::take(&mut app.pane_controls);
    find_form(app, ui, d, &mut kept);
    app.pane_controls = kept;
}

fn find_form(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog, kept: &mut single::Controls) {
    ui.horizontal(|ui| {
        for tab in ["Find", "Replace"] {
            if single::choice(kept, ui, ui.scope_id().with(("find_tab", tab)), crate::i18n::ui_tr(ui, tab), d.tab == tab) {
                d.tab = tab.into();
            }
        }
    });
    let floor = nodalia_theme::dialog::TabFloor::begin(ui, "find_replace");
    let mut what = d.values.get("what").and_then(Json::as_str).unwrap_or("").to_string();
    let mut with = d.values.get("with").and_then(Json::as_str).unwrap_or("").to_string();
    ui.horizontal(|ui| {
        let name = crate::i18n::ui_tr(ui, "Find what:");
        ui.label(name);
        // Like Excel, the cursor starts in "Find what".
        single::field(kept, ui, ui.scope_id().with("find_what"), name, &mut what, 260.0, true);
    });
    if d.tab == "Replace" {
        ui.horizontal(|ui| {
            let name = crate::i18n::ui_tr(ui, "Replace with:");
            ui.label(name);
            single::field(kept, ui, ui.scope_id().with("find_with"), name, &mut with, 244.0, false);
        });
    }
    let mut case = d.values.get("matchCase").and_then(Json::as_bool).unwrap_or(false);
    let mut whole = d.values.get("wholeCell").and_then(Json::as_bool).unwrap_or(false);
    let mut wb = d.values.get("within").and_then(Json::as_str) == Some("workbook");
    ui.horizontal(|ui| {
        single::tick(kept, ui, ui.scope_id().with("find_case"), crate::i18n::ui_tr(ui, "Match case"), &mut case, true);
        single::tick(kept, ui, ui.scope_id().with("find_whole"), crate::i18n::ui_tr(ui, "Match entire cell contents"), &mut whole, true);
        single::tick(kept, ui, ui.scope_id().with("find_wb"), crate::i18n::ui_tr(ui, "Within workbook"), &mut wb, true);
    });
    d.values.insert("what".into(), json!(what));
    d.values.insert("with".into(), json!(with));
    d.values.insert("matchCase".into(), json!(case));
    d.values.insert("wholeCell".into(), json!(whole));
    d.values.insert("within".into(), json!(if wb { "workbook" } else { "sheet" }));
    // As in Excel, a selected range (more than one cell) limits the search on the sheet to it.
    // One selected cell, merged or not, searches the sheet, as in Excel.
    let range_selected = app.session.active().is_some_and(|doc| {
        let sel = &doc.selection;
        let one_merged = sel.ranges.len() == 1 && doc.wb.active().and_then(|sh| sh.merge_at(sel.current().start)).is_some_and(|m| m == sel.current());
        !sel.is_single_cell() && !one_merged
    });
    let within = if wb {
        "workbook"
    } else if range_selected {
        "selection"
    } else {
        "sheet"
    };
    let base = json!({"what": what, "matchCase": case, "wholeCell": whole, "within": within});
    floor.end(ui);
    ui.horizontal(|ui| {
        if d.tab == "Replace" {
            if single::button(kept, ui, ui.scope_id().with("replace_all"), crate::i18n::ui_tr(ui, "Replace All")) {
                let mut p = base.clone();
                p["with"] = json!(with);
                p["all"] = json!(true);
                match app.run("edit.replace", crate::regional::typed(p)) {
                    Ok(r) => app.toast = Some((format!("All done. We made {} replacements.", r["replaced"]), crate::now_ms())),
                    Err(e) => app.message = Some(("Find and Replace".into(), crate::clean_error(&e))),
                }
            }
            if single::button(kept, ui, ui.scope_id().with("replace_one"), crate::i18n::ui_tr(ui, "Replace")) {
                let mut p = base.clone();
                p["with"] = json!(with);
                p["all"] = json!(false);
                let _ = app.run("edit.replace", crate::regional::typed(p));
                let _ = app.run("edit.find", crate::regional::typed(base.clone()));
            }
        }
        if single::button(kept, ui, ui.scope_id().with("find_all"), crate::i18n::ui_tr(ui, "Find All")) {
            let mut p = base.clone();
            p["all"] = json!(true);
            d.result = app.run("edit.find", crate::regional::typed(p)).ok();
        }
        if single::button(kept, ui, ui.scope_id().with("find_next"), crate::i18n::ui_tr(ui, "Find Next")) || ui.input(|i| i.key_pressed(Key::Enter)) {
            if let Err(e) = app.run("edit.find", crate::regional::typed(base.clone())) {
                app.message = Some(("Find and Replace".into(), crate::clean_error(&e)));
            }
            app.grid.ensure_visible = true;
        }
    });
    if let Some(r) = &d.result
        && let Some(list) = r["results"].as_array()
    {
        ui.separator();
        ui.label(crate::i18n::ui_fill(ui, "{count} cell(s) found", &[("count", &list.len().to_string())]));
        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
            for (n, item) in list.iter().enumerate() {
                let label = format!(
                    "{}  {}  {}",
                    item["sheet"].as_str().unwrap_or(""),
                    item["cell"].as_str().unwrap_or(""),
                    item["value"].as_str().unwrap_or("")
                );
                if single::choice(kept, ui, ui.scope_id().with(("found", n)), &label, false) {
                    if let Some(s) = item["sheet"].as_str() {
                        let _ = app.run("sheet.activate", json!({"sheet": s}));
                    }
                    let _ = app.run("selection.set", json!({"cell": item["cell"]}));
                    app.grid.ensure_visible = true;
                }
            }
        });
    }
}

/// What the Go To dialog lists: the named ranges of every sheet, then the references gone to
/// before, newest first.
pub(super) fn go_to_entries(app: &SheetApp) -> Vec<String> {
    app.session
        .active()
        .map(|doc| {
            let mut v = celdas_engine::cmd::edit::go_to_names(&doc.wb, doc.wb.active_sheet());
            v.extend(doc.go_to_recent.iter().cloned());
            v
        })
        .unwrap_or_default()
}

/// Draws a virtualized name/reference list and editable reference field, links to Go To Special, and confirms with `edit.goTo`.
pub(super) fn go_to(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog, confirm: &mut bool) {
    let lang = app.ui.language;
    let entries: Vec<String> =
        d.result.as_ref().and_then(Json::as_array).map(|a| a.iter().filter_map(Json::as_str).map(str::to_owned).collect()).unwrap_or_default();
    let current = d.values.get("reference").and_then(Json::as_str).unwrap_or("").to_string();
    // A workbook can hold thousands of names: only the rows in view are laid out.
    let row_height = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
    egui::ScrollArea::vertical().max_height(160.0).auto_shrink([false, true]).show_rows(ui, row_height, entries.len(), |ui, rows| {
        for n in entries.get(rows).unwrap_or_default() {
            let resp = ui.selectable_label(current == *n, n);
            if resp.clicked() || resp.double_clicked() {
                d.values.insert("reference".into(), json!(n));
            }
            if resp.double_clicked() {
                *confirm = true;
            }
        }
    });
    let mut r = d.values.get("reference").and_then(Json::as_str).unwrap_or("").to_string();
    ui.horizontal(|ui| {
        let label = ui.label(lang.tr("Reference:"));
        ui.text_edit_singleline(&mut r).labelled_by(label.id).request_focus();
    });
    d.values.insert("reference".into(), json!(r.clone()));
    if ui.button(crate::i18n::ui_tr(ui, "Special…")).clicked() {
        app.open_dialog("goToSpecial", json!({}));
        return;
    }
    let mut open = true;
    ok_cancel(&mut app.dialog_footer, ui, confirm, &mut open);
    if *confirm {
        app.run_or_alert("edit.goTo", json!({"reference": r, "record": true}));
        app.grid.ensure_visible = true;
    }
    if !open {
        *confirm = true;
    }
}
