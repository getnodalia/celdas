//! Right-hand task panes: Comments, Watch Window, Selection Pane, Format Chart.

use egui::{Color32, Ui, vec2};
use serde_json::{Value as Json, json};

use celdas_engine::model::{ObjKind, ObjRef};

use crate::SheetApp;
use crate::grid::{button_strip, search_box, single};
use crate::theme::{self, Tokens};

mod chart_axes;
pub(crate) mod object_list;
pub(crate) mod watch_table;

/// A task pane is an island beside the sheet's (Nodalia Design), ending level with it. The gap to
/// the sheet is the sheet's own margin.
pub(crate) fn frame(app: &SheetApp, t: &Tokens) -> egui::Frame {
    let g = theme::ISLAND_GAP as i8;
    let bottom = if crate::tabs::shown(app) { 0 } else { g };
    theme::island(t, egui::Margin::same(12), egui::Margin { left: 0, right: g, top: 0, bottom })
}

pub fn show(app: &mut SheetApp, ui: &mut Ui) {
    // The Comments pane is engine state (`review.showComments`, so agents can drive it); the other
    // panes are UI state. One pane shows at a time: opening another one closes Comments.
    if app.grid.pane.as_deref() == Some("comments") {
        app.grid.pane = None;
        app.run_or_alert("review.showComments", json!({"on": true}));
    } else if app.grid.pane.is_some() && app.session.comments_pane {
        app.run_or_alert("review.showComments", json!({"on": false}));
    }
    let Some(pane) = app.grid.pane.clone().or_else(|| app.session.comments_pane.then(|| "comments".to_string())) else { return };
    let t = Tokens::get(ui.ctx());
    // Capped at half the window so a pane can never cover the sheet, whatever its content asks for.
    let max = (ui.available_width() / 2.0).max(300.0);
    let panel = egui::Panel::right("task_pane").default_size(300.0).max_size(max).resizable(true);
    panel.show_separator_line(false).frame(frame(app, &t)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let title = match pane.as_str() {
                "comments" => "Comments",
                "watch" => "Watch Window",
                "selection" => "Selection",
                "formatChart" => "Format Chart Area",
                _ => "",
            };
            ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, title)).font(theme::ui_bold(15.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::widgets::icon_button(ui, crate::icons::Icon::Close, t.text_dim, "Close", vec2(22.0, 22.0)).clicked() {
                    if pane == "comments" {
                        app.run_or_alert("review.showComments", json!({"on": false}));
                    }
                    app.grid.pane = None;
                }
            });
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| match pane.as_str() {
            "comments" => comments(app, ui),
            "watch" => watch(app, ui),
            "selection" => selection(app, ui),
            "formatChart" => format_chart(app, ui),
            _ => {}
        });
    });
}

/// Lists comments and replies, links each to its cell, and runs delete/resolve/reopen/reply commands.
fn comments(app: &mut SheetApp, ui: &mut Ui) {
    let Some(d) = app.session.active() else { return };
    let Some(sh) = d.wb.active() else { return };
    let list: Vec<(String, celdas_engine::model::Comment)> = sh.comments.iter().map(|(c, m)| (c.a1(), m.clone())).collect();
    if list.is_empty() {
        ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "No comments on this sheet yet. Select a cell and choose New Comment.")).italics());
    }
    let t = crate::theme::Tokens::get(ui.ctx());
    let mut kept = std::mem::take(&mut app.comment_cards);
    kept.retain(|cell, _| list.iter().any(|(shown, _)| shown == cell));
    for (cell, c) in list {
        let card = kept.entry(cell.clone()).or_default();
        egui::Frame::NONE.fill(theme::ndl(theme::palette_of(&t).control_bg)).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
            // The card has the fill controls have on the pane, so on it they take the pane's.
            ui.visuals_mut().widgets.inactive.weak_bg_fill = t.ribbon;
            ui.visuals_mut().extreme_bg_color = t.ribbon;
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let link = ui.scope_id().with(("comment_cell", &cell));
                if button_strip::show(&mut card.cell, ui, link, vec![(cell.clone(), false)], button_strip::Shape::Link).is_some() {
                    let _ = app.run("selection.set", json!({"cell": cell}));
                    app.grid.ensure_visible = true;
                }
                ui.label(egui::RichText::new(&c.author).color(t.text_dim));
                if c.resolved {
                    ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "Resolved")).small().color(t.accent));
                }
            });
            ui.label(&c.text);
            for (a, txt) in &c.replies {
                ui.label(egui::RichText::new(format!("↳ {a}: {txt}")).color(t.text));
            }
            let key = egui::Id::unique(("reply", &cell));
            let mut draft: String = ui.ctx().data_mut(|m| m.get_temp(key)).unwrap_or_default();
            let hint = crate::i18n::ui_tr(ui, "Reply…").to_string();
            let mut send = search_box::reply(&mut card.reply, ui, key.with("box"), &hint, &mut draft);
            // They wrap: a line wider than the card would push the resizable pane wider every frame.
            let resolve = if c.resolved { "Reopen" } else { "Resolve" };
            let names = ["Send", resolve, "Delete"].map(|name| (crate::i18n::ui_tr(ui, name).to_string(), false)).to_vec();
            let buttons = ui.scope_id().with(("comment_buttons", &cell));
            match button_strip::show(&mut card.buttons, ui, buttons, names, button_strip::Shape::Small) {
                Some(0) => send = true,
                Some(1) => app.run_or_alert("review.resolveComment", json!({"cell": cell, "resolved": !c.resolved})),
                Some(2) => app.run_or_alert("review.deleteComment", json!({"cell": cell})),
                _ => {}
            }
            if send && !draft.is_empty() {
                app.run_or_alert("review.replyComment", json!({"cell": cell, "text": draft}));
                draft.clear();
            }
            ui.ctx().data_mut(|m| m.insert_temp(key, draft));
        });
        ui.add_space(6.0);
    }
    app.comment_cards = kept;
}

/// The controls of a comment's card, kept from one pass to the next.
#[derive(Default)]
pub(crate) struct CommentCard {
    cell: Option<Box<button_strip::ButtonStrip>>,
    reply: Option<Box<search_box::SearchBox>>,
    buttons: Option<Box<button_strip::ButtonStrip>>,
}

/// Adds the active cell, lists watch values and formulas, and removes watched entries.
fn watch(app: &mut SheetApp, ui: &mut Ui) {
    let add = crate::i18n::ui_tr(ui, "Add Watch (active cell)").to_string();
    let mut kept = app.watch_add.take();
    let id = ui.scope_id().with("watch_add");
    let added = button_strip::show(&mut kept, ui, id, vec![(add, false)], button_strip::Shape::Stacked).is_some();
    app.watch_add = kept;
    if added
        && let Some(d) = app.session.active()
        && let Some(sh) = d.wb.active()
    {
        let r = format!("{}!{}", celdas_engine::formula::quote_sheet(&sh.name), d.selection.active.a1());
        let _ = app.session.run("formulas.watchWindow", json!({"add": r}));
    }
    let list = app.session.run("formulas.watchWindow", json!({})).unwrap_or(Json::Null);
    let rows: Vec<[String; 3]> = list
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|w| ["cell", "value", "formula"].map(|key| w[key].as_str().unwrap_or("").to_string()))
        .collect();
    let headings = ["Cell", "Value", "Formula"].map(|name| crate::i18n::ui_tr(ui, name).to_string());
    let mut kept = app.watch_table.take();
    let forget = watch_table::show(&mut kept, ui, &headings, &rows);
    app.watch_table = kept;
    if let Some([cell, ..]) = forget.and_then(|row| rows.get(row)) {
        let _ = app.session.run("formulas.watchWindow", json!({"remove": cell}));
    }
}

/// Lists the sheet's objects and dispatches select, bring-forward, send-backward and delete.
fn selection(app: &mut SheetApp, ui: &mut Ui) {
    let list = app.session.run("arrange.selectionPane", json!({})).unwrap_or(Json::Null);
    let items = list.as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "There are no shapes, pictures or charts on this sheet.")).italics());
    }
    let objects: Vec<object_list::Object> = items
        .iter()
        .rev()
        .map(|it| {
            let kind = it["kind"].as_str().unwrap_or("").to_string();
            let id = it["id"].as_u64().unwrap_or(0) as u32;
            let name = it["name"].as_str().unwrap_or("").to_string();
            let chosen = ObjKind::parse(&kind).is_some_and(|k| app.selected_object == Some(ObjRef::new(k, id)));
            object_list::Object { kind, id, name, chosen }
        })
        .collect();
    let mut kept = app.object_list.take();
    let asked = object_list::show(&mut kept, ui, &objects);
    app.object_list = kept;
    let Some((row, ask)) = asked else { return };
    let Some(object) = objects.get(row) else { return };
    let args = json!({"kind": object.kind, "id": object.id});
    match ask {
        object_list::Ask::Select => app.selected_object = ObjKind::parse(&object.kind).map(|k| ObjRef::new(k, object.id)),
        object_list::Ask::Forward => app.run_or_alert("arrange.bringForward", args),
        object_list::Ask::Backward => app.run_or_alert("arrange.sendBackward", args),
        object_list::Ask::Delete => app.run_or_alert("object.delete", args),
    }
}

/// Draws the chart format pane: title, type, legend, elements/axis titles, series colors, palettes/layouts and size.
fn format_chart(app: &mut SheetApp, ui: &mut Ui) {
    let mut kept = std::mem::take(&mut app.pane_controls);
    chart_sections(app, ui, &mut kept);
    app.pane_controls = kept;
}

fn chart_sections(app: &mut SheetApp, ui: &mut Ui, kept: &mut single::Controls) {
    let Some(id) = app.selected_chart() else {
        ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "Select a chart to format it.")).italics());
        return;
    };
    let Some(chart) = app.session.active().and_then(|d| d.wb.active().and_then(|s| s.charts.iter().find(|c| c.id == id).cloned())) else {
        ui.label(crate::i18n::ui_tr(ui, "The chart no longer exists."));
        return;
    };
    let theme = app.session.active().map(|d| d.wb.theme.clone()).unwrap_or_default();
    let lang = crate::i18n::current(ui.ctx());
    ui.collapsing(crate::i18n::ui_tr(ui, "Chart Title"), |ui| {
        let field = egui::Id::unique(("celdas.chart_title", id));
        let name = crate::i18n::ui_tr(ui, "Chart Title");
        if let Some(title) = single::committed(kept, ui, field, chart.title.as_deref().unwrap_or(""), None, name) {
            app.run_or_alert("chart.set", json!({"chart": id, "title": title}));
        }
    });
    ui.collapsing(crate::i18n::ui_tr(ui, "Chart Type"), |ui| {
        ui.horizontal_wrapped(|ui| {
            for (l, k, s) in [
                ("Column", "column", ""),
                ("Stacked Column", "column", "stacked"),
                ("100% Stacked Column", "column", "stacked100"),
                ("Bar", "bar", ""),
                ("Stacked Bar", "bar", "stacked"),
                ("100% Stacked Bar", "bar", "stacked100"),
                ("Line", "line", "markers"),
                ("Stacked Line", "line", "stacked"),
                ("Area", "area", ""),
                ("Stacked Area", "area", "stacked"),
                ("100% Stacked Area", "area", "stacked100"),
                ("Pie", "pie", ""),
                ("Doughnut", "doughnut", ""),
                ("Scatter", "scatter", ""),
                ("Radar", "radar", ""),
            ] {
                let cur = chart.kind == celdas_engine::cmd::insert::chart_kind(k, s);
                if single::choice(kept, ui, ui.scope_id().with(("chart_type", l)), crate::i18n::ui_tr(ui, l), cur) {
                    app.run_or_alert("chart.set", json!({"chart": id, "type": k, "subtype": s}));
                }
            }
        });
        if matches!(chart.kind, celdas_chart::ChartKind::Pie | celdas_chart::ChartKind::Doughnut) {
            let draft = egui::Id::unique(("celdas.chart_first_slice_draft", id));
            let current = u32::from(chart.first_slice_angle);
            if let Some(angle) = chart_slider(ui, draft, current, 0..=359, lang.tr("First slice angle")) {
                app.run_or_alert("chart.set", json!({"chart": id, "firstSliceAngle": angle}));
            }
        }
        if chart.kind == celdas_chart::ChartKind::Doughnut {
            let draft = egui::Id::unique(("celdas.chart_hole_size_draft", id));
            let current = u32::from(chart.hole_size);
            if let Some(hole) = chart_slider(ui, draft, current, 10..=90, lang.tr("Doughnut hole size")) {
                app.run_or_alert("chart.set", json!({"chart": id, "holeSize": hole}));
            }
        }
    });
    ui.collapsing(crate::i18n::ui_tr(ui, "Legend"), |ui| {
        ui.horizontal(|ui| {
            for (l, v) in [("None", "none"), ("Bottom", "bottom"), ("Top", "top"), ("Left", "left"), ("Right", "right")] {
                let cur = format!("{:?}", chart.legend).eq_ignore_ascii_case(v);
                if single::choice(kept, ui, ui.scope_id().with(("chart_legend", v)), crate::i18n::ui_tr(ui, l), cur) {
                    app.run_or_alert("chart.set", json!({"chart": id, "legend": v}));
                }
            }
        });
    });
    ui.collapsing(crate::i18n::ui_tr(ui, "Elements"), |ui| {
        let mut dl = chart.data_labels;
        if single::tick(kept, ui, ui.scope_id().with("dataLabels"), crate::i18n::ui_tr(ui, "Data Labels"), &mut dl, true) {
            app.run_or_alert("chart.set", json!({"chart": id, "dataLabels": dl}));
        }
        let mut gl = chart.gridlines;
        if single::tick(kept, ui, ui.scope_id().with("gridlines"), crate::i18n::ui_tr(ui, "Gridlines"), &mut gl, true) {
            app.run_or_alert("chart.set", json!({"chart": id, "gridlines": gl}));
        }
        ui.horizontal(|ui| {
            let name = crate::i18n::ui_tr(ui, "Horizontal axis title:");
            ui.label(name);
            let field = egui::Id::unique(("celdas.chart_x_title", id));
            if let Some(xt) = single::committed(kept, ui, field, chart.x_title.as_deref().unwrap_or(""), None, name) {
                app.run_or_alert("chart.set", json!({"chart": id, "xTitle": if xt.is_empty() { Json::Null } else { json!(xt) }}));
            }
        });
        ui.horizontal(|ui| {
            let name = crate::i18n::ui_tr(ui, "Vertical axis title:");
            ui.label(name);
            let field = egui::Id::unique(("celdas.chart_y_title", id));
            if let Some(yt) = single::committed(kept, ui, field, chart.y_title.as_deref().unwrap_or(""), None, name) {
                app.run_or_alert("chart.set", json!({"chart": id, "yTitle": if yt.is_empty() { Json::Null } else { json!(yt) }}));
            }
        });
    });
    chart_axes::show(app, ui, &chart, kept);
    ui.collapsing(crate::i18n::ui_tr(ui, "Data Table"), |ui| {
        let supported = chart.supports_data_table();
        let mut on = chart.data_table.is_some();
        if single::tick(kept, ui, ui.scope_id().with("dataTable"), crate::i18n::ui_tr(ui, "Show Data Table"), &mut on, supported) {
            app.run_or_alert("chart.set", json!({"chart": id, "dataTable": on}));
        }
        if !supported {
            ui.label(crate::i18n::ui_tr(ui, "Available for column, bar, line, area and compatible combo charts."));
        }
        if let Some(table) = &chart.data_table {
            for (label, key, mut value) in [
                ("Show Legend Keys", "dataTableKeys", table.show_keys),
                ("Horizontal Borders", "dataTableHorizontalBorder", table.horizontal_border),
                ("Vertical Borders", "dataTableVerticalBorder", table.vertical_border),
                ("Outline", "dataTableOutline", table.outline),
            ] {
                if single::tick(kept, ui, ui.scope_id().with(key), crate::i18n::ui_tr(ui, label), &mut value, true) {
                    app.run_or_alert("chart.set", json!({"chart": id, key: value}));
                }
            }
        }
    });
    ui.collapsing(crate::i18n::ui_tr(ui, "Series"), |ui| {
        let data = app.session.active().map(|d| celdas_chart::resolve(&d.wb, d.wb.active_sheet(), &chart));
        for (i, s) in chart.series.iter().enumerate() {
            let name = data
                .as_ref()
                .and_then(|d| d.series.get(i))
                .map(|x| x.name.clone())
                .unwrap_or_else(|| crate::i18n::ui_fill(ui, "Series {n}", &[("n", &(i + 1).to_string())]));
            let col =
                data.as_ref().and_then(|d| d.series.get(i)).map(|x| Color32::from_rgb(x.color[0], x.color[1], x.color[2])).unwrap_or(Color32::GRAY);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 2.0, col);
                ui.label(&name);
                ui.label(egui::RichText::new(&s.values).small().color(crate::theme::Tokens::get(ui.ctx()).text_dim));
                ui.menu_button(crate::i18n::ui_tr(ui, "Fill…"), |ui| {
                    if let Some(c) = crate::widgets::color_palette_fixed(ui, &theme.colors, crate::i18n::ui_tr(ui, "Automatic")) {
                        app.run_or_alert(
                            "chart.formatSelection",
                            json!({"chart": id, "series": i, "color": if c == "none" { Json::Null } else { json!(c) }}),
                        );
                        ui.close();
                    }
                });
            });
        }
    });
    ui.collapsing(crate::i18n::ui_tr(ui, "Colors & Layout"), |ui| {
        ui.horizontal_wrapped(|ui| {
            for p in ["colorful", "monochrome", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6"] {
                let label = match p.strip_prefix("accent") {
                    Some(n) => crate::i18n::ui_fill(ui, "Accent {n}", &[("n", n)]),
                    None => crate::i18n::ui_tr(ui, if p == "colorful" { "Colorful" } else { "Monochrome" }).to_owned(),
                };
                if single::button(kept, ui, ui.scope_id().with(("chart_palette", p)), &label) {
                    app.run_or_alert("chart.changeColors", json!({"chart": id, "palette": p}));
                }
            }
        });
        ui.horizontal(|ui| {
            for n in 1..=6 {
                let label = crate::i18n::ui_fill(ui, "Layout {n}", &[("n", &n.to_string())]);
                if single::button(kept, ui, ui.scope_id().with(("chart_layout", n)), &label) {
                    app.run_or_alert("chart.quickLayout", json!({"chart": id, "layout": n}));
                }
            }
        });
    });
    ui.collapsing(crate::i18n::ui_tr(ui, "Size"), |ui| {
        // Keep the value being typed or dragged between frames; reloading it from the chart every frame threw the edit away.
        let draft = egui::Id::unique(("celdas.chart_size_draft", id));
        let current = (chart.anchor.width, chart.anchor.height);
        let (mut w, mut h) = ui.data_mut(|d| d.get_temp::<(f32, f32)>(draft)).unwrap_or(current);
        // A file can make a chart larger than the 4,000 points a field otherwise reaches. The
        // range keeps such a size, so the field shows it instead of clamping it to 4,000.
        let range = |v: f32| 40.0..=v.max(4000.0);
        let a = ui.add(egui::DragValue::new(&mut w).prefix(format!("{} ", crate::i18n::ui_tr(ui, "Width"))).range(range(current.0)));
        let b = ui.add(egui::DragValue::new(&mut h).prefix(format!("{} ", crate::i18n::ui_tr(ui, "Height"))).range(range(current.1)));
        if a.drag_stopped() || a.lost_focus() || b.drag_stopped() || b.lost_focus() {
            ui.data_mut(|d| d.remove::<(f32, f32)>(draft));
            if !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                // Only an edited dimension is sent: the other keeps what the chart has, however
                // large a file made it.
                let mut params = serde_json::Map::new();
                params.insert("chart".into(), json!(id));
                if w != current.0 {
                    params.insert("width".into(), json!(w));
                }
                if h != current.1 {
                    params.insert("height".into(), json!(h));
                }
                if params.len() > 1 {
                    app.run_or_alert("chart.set", Json::Object(params));
                }
            }
        } else if a.dragged() || a.has_focus() || b.dragged() || b.has_focus() {
            ui.data_mut(|d| d.insert_temp(draft, (w, h)));
        } else {
            ui.data_mut(|d| d.remove::<(f32, f32)>(draft));
        }
    });
}

/// A chart slider that keeps the value being dragged in a per-chart draft and submits it once
/// through `chart.set` when the interaction ends, like the Size controls. Escape cancels, and a
/// value the chart already has is not sent again.
fn chart_slider(ui: &mut Ui, draft: egui::Id, value: u32, range: std::ops::RangeInclusive<u32>, label: &str) -> Option<u32> {
    let mut current = ui.data_mut(|d| d.get_temp::<u32>(draft)).unwrap_or(value);
    let r = ui.add(nodalia_theme::slider::Slider::new(&mut current, range).text(label));
    if r.drag_stopped() || r.clicked() || r.lost_focus() {
        ui.data_mut(|d| d.remove::<u32>(draft));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) || current == value { None } else { Some(current) }
    } else if r.dragged() || r.has_focus() {
        ui.data_mut(|d| d.insert_temp(draft, current));
        None
    } else {
        ui.data_mut(|d| d.remove::<u32>(draft));
        None
    }
}
