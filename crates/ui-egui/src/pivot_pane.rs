//! The PivotTable Fields task pane: shown on the right when the active cell is in a pivot
//! report. Ticking a field adds it (text → Rows, numbers → Values); each area lists its fields
//! with move/remove menus. Everything runs `pivot.*` commands.

use egui::{Ui, vec2};
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::grid::single;
use crate::i18n;
use crate::theme::{self, Tokens};

/// Whether the active cell is inside a pivot report (so the pane should show).
pub fn active_pivot(app: &SheetApp) -> Option<String> {
    let d = app.session.active()?;
    let sh = d.wb.active()?;
    let a = d.selection.active;
    sh.pivots.iter().find(|p| p.last_range.is_some_and(|r| r.contains(a)) || p.anchor == a).map(|p| p.name.clone())
}

/// Draws the PivotTable Fields pane: add/remove fields, move them between areas, sort/group/value settings, refresh, calculated field and report layout.
pub fn show(app: &mut SheetApp, ui: &mut Ui) {
    let Some(name) = active_pivot(app) else { return };
    let t = Tokens::get(ui.ctx());
    let lang = i18n::current(ui.ctx());
    let Some(key) = app.session.active().map(|d| (d.uid, d.revision, name.clone())) else { return };
    if app.grid.pivot_fields.as_ref().is_none_or(|(k, _)| *k != key) {
        let info = match app.session.run("pivot.fields", json!({"pivot": name})) {
            Ok(v) => v,
            Err(_) => return,
        };
        app.grid.pivot_fields = Some((key, info));
    }
    let Some((_, info)) = app.grid.pivot_fields.clone() else { return };
    let panel = egui::Panel::right("pivot_pane").default_size(300.0).resizable(true).show_separator_line(false);
    let mut kept = std::mem::take(&mut app.pane_controls);
    panel.frame(crate::panes::frame(app, &t)).show(ui, |ui| {
        ui.label(egui::RichText::new(lang.tr("PivotTable Fields")).font(theme::ui_bold(15.0)));
        ui.label(egui::RichText::new(lang.tr("Choose fields to add to report:")).small().color(t.text_dim));
        ui.add_space(4.0);
        let fields = info["fields"].as_array().cloned().unwrap_or_default();
        egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).id_salt("pv_fields").show(ui, |ui| {
            for f in &fields {
                let fname = f["name"].as_str().unwrap_or("").to_string();
                let areas: Vec<String> =
                    f["areas"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let mut on = !areas.is_empty();
                let numeric = f["numeric"].as_bool().unwrap_or(false);
                let (switched, r) = single::ticked(&mut kept, ui, ui.scope_id().with(("pv_field", &fname)), &fname, &mut on, true, 13.0);
                if switched {
                    let res = if on {
                        app.run("pivot.addField", json!({"pivot": name, "field": fname, "area": if numeric { "values" } else { "rows" }}))
                    } else {
                        app.run("pivot.removeField", json!({"pivot": name, "field": fname}))
                    };
                    if let Err(e) = res {
                        app.message = Some(("PivotTable".into(), crate::clean_error(&e)));
                    }
                }
                let samples: Vec<String> =
                    f["samples"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                r.on_hover_text(samples.join(", "));
            }
        });
        ui.separator();
        ui.label(egui::RichText::new(lang.tr("Use a field's menu to move it between areas:")).small().color(t.text_dim));
        let area = |key: &str| -> Vec<String> {
            info["pivot"][key]
                .as_array()
                .or(info[key].as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x["name"].as_str().or(x["field"].as_str()).or(x["sourceCol"].as_str()).or(x.as_str()).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        // Σ Values (two or more value fields) sits in Rows or Columns; it moves only between them.
        const VALUES_FIELD: &str = "Σ Values";
        let values_key = if info["valuesOnRows"].as_bool().unwrap_or(false) { "rows" } else { "columns" };
        let values_at = info["valuesPosition"].as_u64().map(|p| p as usize);
        let area_with_values = |key: &str| -> Vec<String> {
            let mut v = area(key);
            if key == values_key && area("values").len() > 1 {
                let at = values_at.unwrap_or(v.len()).min(v.len());
                v.insert(at, VALUES_FIELD.to_string());
            }
            v
        };
        ui.columns(2, |cols| {
            for (i, (key, label)) in [("filters", "Filters"), ("columns", "Columns"), ("rows", "Rows"), ("values", "Values")].iter().enumerate() {
                let ui = &mut cols[i % 2];
                ui.label(egui::RichText::new(lang.tr(label)).strong());
                egui::Frame::NONE.fill(t.window).corner_radius(4.0).inner_margin(4.0).show(ui, |ui| {
                    ui.set_min_size(vec2(ui.available_width(), 60.0));
                    for f in area_with_values(key) {
                        let is_values = f == VALUES_FIELD;
                        let at = ui.scope_id().with(("pv_area", key, &f));
                        let width = ui.available_width();
                        let (pressed, b) = single::opener(&mut kept, ui, at, &format!("{f} ▾"), 12.0, t.ribbon, width);
                        egui::Popup::menu(&b).open_memory(pressed.then_some(egui::SetOpenCommand::Toggle)).show(|ui| {
                            for (to, l) in [
                                ("rows", "Move to Row Labels"),
                                ("columns", "Move to Column Labels"),
                                ("filters", "Move to Report Filter"),
                                ("values", "Move to Values"),
                            ] {
                                if to != *key && (!is_values || matches!(to, "rows" | "columns")) && ui.button(lang.tr(l)).clicked() {
                                    app.run_or_alert("pivot.moveField", json!({"pivot": name, "field": f, "from": key, "to": to}));
                                }
                            }
                            if is_values {
                                return;
                            }
                            if *key == "values" {
                                ui.separator();
                                for (func, l) in [
                                    ("sum", "Summarize by Sum"),
                                    ("count", "Summarize by Count"),
                                    ("average", "Summarize by Average"),
                                    ("max", "Summarize by Max"),
                                    ("min", "Summarize by Min"),
                                ] {
                                    if ui.button(lang.tr(l)).clicked() {
                                        app.run_or_alert("pivot.valueSettings", json!({"pivot": name, "field": f, "func": func}));
                                    }
                                }
                                for (sa, l) in [
                                    ("normal", "Show as No Calculation"),
                                    ("percentOfGrandTotal", "Show as % of Grand Total"),
                                    ("runningTotal", "Show as Running Total"),
                                    ("rank", "Show as Rank"),
                                ] {
                                    if ui.button(lang.tr(l)).clicked() {
                                        app.run_or_alert("pivot.valueSettings", json!({"pivot": name, "field": f, "showAs": sa}));
                                    }
                                }
                            } else {
                                ui.separator();
                                for (o, l) in [("asc", "Sort A to Z"), ("desc", "Sort Z to A")] {
                                    if ui.button(lang.tr(l)).clicked() {
                                        app.run_or_alert("pivot.sort", json!({"pivot": name, "field": f, "order": o}));
                                    }
                                }
                                sort_by_value_items(app, ui, &name, &f, &area("values"));
                                if *key != "filters" {
                                    subtotal_item(app, ui, &name, &f, &info);
                                }
                                for (g, l) in [
                                    ("years", "Group by Years"),
                                    ("quarters", "Group by Quarters"),
                                    ("months", "Group by Months"),
                                    ("none", "Ungroup"),
                                ] {
                                    if ui.button(lang.tr(l)).clicked() {
                                        app.run_or_alert("pivot.group", json!({"pivot": name, "field": f, "by": g}));
                                    }
                                }
                            }
                            ui.separator();
                            if ui.button(lang.tr("Remove Field")).clicked() {
                                app.run_or_alert("pivot.removeField", json!({"pivot": name, "field": f, "area": key}));
                            }
                        });
                    }
                });
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if single::button(&mut kept, ui, ui.scope_id().with("pv_refresh"), lang.tr("Refresh")) {
                app.run_or_alert("pivot.refresh", json!({"pivot": name}));
            }
            if single::button(&mut kept, ui, ui.scope_id().with("pv_calculated"), lang.tr("Calculated Field…")) {
                app.run_or_alert("pivot.calculatedField", json!({"pivot": name}));
            }
            nodalia_ui::ComboBox::from_id_salt("pv_layout")
                .selected_text(lang.tr("Report Layout"))
                .show_ui(ui, |ui| {
                    for (l, v) in [("Compact", "compact"), ("Outline", "outline"), ("Tabular", "tabular")] {
                        if ui.button(lang.tr(l)).clicked() {
                            app.run_or_alert("pivot.layout", json!({"pivot": name, "layout": v}));
                        }
                    }
                    let mut repeat = info["repeatLabels"].as_bool().unwrap_or(false);
                    if ui.checkbox(&mut repeat, lang.tr("Repeat All Item Labels")).changed() {
                        app.run_or_alert("pivot.layout", json!({"pivot": name, "repeatLabels": repeat}));
                    }
                })
                .response
                .accessible_name(lang.tr("Report Layout"));
        });
    });
    app.pane_controls = kept;
}

/// The menu items that order a field's items by each value of the report.
fn sort_by_value_items(app: &mut SheetApp, ui: &mut Ui, pivot: &str, field: &str, values: &[String]) {
    let lang = i18n::current(ui.ctx());
    for v in values {
        for (order, label) in [("asc", "Sort Smallest to Largest"), ("desc", "Sort Largest to Smallest")] {
            if ui.button(format!("{}: {v}", lang.tr(label))).clicked() {
                app.run_or_alert("pivot.sort", json!({"pivot": pivot, "field": field, "order": order, "by": v}));
            }
        }
    }
}

/// The menu item that gives the groups of one field a subtotal or takes it away.
fn subtotal_item(app: &mut SheetApp, ui: &mut Ui, pivot: &str, field: &str, info: &Json) {
    let lang = i18n::current(ui.ctx());
    let place = info["subtotals"].as_str().unwrap_or("top");
    let has = |axis: &str| {
        info[axis].as_array().is_some_and(|a| a.iter().any(|x| x["field"].as_str() == Some(field) && x["subtotals"].as_bool() == Some(true)))
    };
    let mut on = place != "none" && (has("rows") || has("columns"));
    if ui.checkbox(&mut on, lang.tr("Subtotal")).changed() {
        let mode = match (on, place) {
            (false, _) => "none",
            (true, "bottom") => "bottom",
            (true, _) => "top",
        };
        app.run_or_alert("pivot.subtotals", json!({"pivot": pivot, "field": field, "mode": mode}));
    }
}
