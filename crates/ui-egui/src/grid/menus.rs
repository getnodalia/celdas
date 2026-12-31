use super::button_strip::{self, ButtonStrip, Shape};
use super::date_tree;
use super::editor::popup_dismissed;
use super::filter_list;
use super::geo::Geo;
use super::tables::filter_table_range;
use super::{Arc, Drag, FillTag, RangeRef, Rect, Sense, Sheet, SheetApp, Stroke, Tokens, col_to_letters, json, pos2, vec2};
use crate::macro_bars::Extra;
use celdas_engine::cmd::data::FilterDay;

/// The periods of the filter menu of a column of dates, and their labels.
pub(crate) const DATE_FILTERS: [(&str, &str); 16] = [
    ("today", "Today"),
    ("yesterday", "Yesterday"),
    ("tomorrow", "Tomorrow"),
    ("thisWeek", "This week"),
    ("lastWeek", "Last week"),
    ("nextWeek", "Next week"),
    ("thisMonth", "This month"),
    ("lastMonth", "Last month"),
    ("nextMonth", "Next month"),
    ("thisQuarter", "This quarter"),
    ("lastQuarter", "Last quarter"),
    ("nextQuarter", "Next quarter"),
    ("thisYear", "This year"),
    ("lastYear", "Last year"),
    ("nextYear", "Next year"),
    ("yearToDate", "Year to date"),
];

/// The period a column is filtered by now.
fn period_now(sh: &Sheet, col: u32) -> Option<String> {
    let af = sh.autofilter.as_ref()?;
    let off = col.checked_sub(af.range.start.col)?;
    af.criteria.iter().find(|(o, _)| *o == off).and_then(|(_, c)| match c {
        celdas_engine::model::FilterCriterion::Period(p) => Some(p.clone()),
        _ => None,
    })
}

/// The kept buttons of Date, Text or Number Filters: the one that opens them, and their lines.
#[derive(Default)]
pub(crate) struct PresetLists {
    opener: Option<Box<ButtonStrip>>,
    first: Option<Box<ButtonStrip>>,
    second: Option<Box<ButtonStrip>>,
}

/// The button that opens and shuts a list of filters.
fn opener(kept: &mut Option<Box<ButtonStrip>>, ui: &mut egui::Ui, open: &mut bool, title: &str) {
    let name = vec![(crate::i18n::ui_tr(ui, title).to_string(), *open)];
    let id = ui.scope_id().with("filter_opener");
    if button_strip::show(kept, ui, id, name, Shape::Opener).is_some() {
        *open = !*open;
    }
}

/// "Date Filters" and, once it is open, the periods in place of the list of values. The one that
/// was picked is what the column shows.
fn date_filters(kept: &mut PresetLists, ui: &mut egui::Ui, open: &mut bool, now: Option<&str>, preset: &mut Option<Preset>) -> Option<&'static str> {
    opener(&mut kept.opener, ui, open, "Date Filters");
    if !*open {
        return None;
    }
    let mut picked = None;
    egui::ScrollArea::vertical().max_height(rows_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
        let conditions = DATE_CONDITIONS.iter().map(|(label, _)| (crate::i18n::ui_tr(ui, label).to_string(), false)).collect();
        let id = ui.scope_id().with("filter_conditions");
        if let Some(line) = button_strip::show(&mut kept.first, ui, id, conditions, Shape::Lines) {
            *preset = DATE_CONDITIONS.get(line).map(|(_, row)| *row);
        }
        ui.separator();
        let periods = DATE_FILTERS.iter().map(|(period, label)| (crate::i18n::ui_tr(ui, label).to_string(), now == Some(period))).collect();
        let id = ui.scope_id().with("filter_periods");
        if let Some(line) = button_strip::show(&mut kept.second, ui, id, periods, Shape::Lines) {
            picked = DATE_FILTERS.get(line).map(|(period, _)| *period);
        }
    });
    picked
}

/// What a row of Text, Number or Date Filters does.
#[derive(Clone, Copy)]
enum Preset {
    /// Opens Custom AutoFilter with these operators ([`crate::dialogs::autofilter`]).
    Conditions(&'static str, &'static str),
    /// Opens Custom AutoFilter showing the column's filter.
    Custom,
    Top,
    Average(bool),
}

const TEXT_FILTERS: [(&str, Preset); 7] = [
    ("Equals…", Preset::Conditions("eq", "")),
    ("Does Not Equal…", Preset::Conditions("ne", "")),
    ("Begins With…", Preset::Conditions("begins", "")),
    ("Ends With…", Preset::Conditions("ends", "")),
    ("Contains…", Preset::Conditions("contains", "")),
    ("Does Not Contain…", Preset::Conditions("notContains", "")),
    ("Custom Filter…", Preset::Custom),
];

const NUMBER_FILTERS: [(&str, Preset); 11] = [
    ("Equals…", Preset::Conditions("eq", "")),
    ("Does Not Equal…", Preset::Conditions("ne", "")),
    ("Greater Than…", Preset::Conditions("gt", "")),
    ("Greater Than Or Equal To…", Preset::Conditions("ge", "")),
    ("Less Than…", Preset::Conditions("lt", "")),
    ("Less Than Or Equal To…", Preset::Conditions("le", "")),
    ("Between…", Preset::Conditions("ge", "le")),
    ("Top 10…", Preset::Top),
    ("Above Average", Preset::Average(true)),
    ("Below Average", Preset::Average(false)),
    ("Custom Filter…", Preset::Custom),
];

/// The conditions of Date Filters, listed above its periods.
const DATE_CONDITIONS: [(&str, Preset); 5] = [
    ("Equals…", Preset::Conditions("eq", "")),
    ("Before…", Preset::Conditions("lt", "")),
    ("After…", Preset::Conditions("gt", "")),
    ("Between…", Preset::Conditions("ge", "le")),
    ("Custom Filter…", Preset::Custom),
];

/// The height of the rows of Text, Number and Date Filters: all of them where the window has room,
/// leaving what is above and below them in view where it hasn't.
fn rows_height(ui: &egui::Ui) -> f32 {
    (ui.ctx().content_rect().height() - 260.0).clamp(160.0, 360.0)
}

/// The "Text Filters" or "Number Filters" line and, while `open`, its rows. Gives the row picked.
fn value_filters(kept: &mut PresetLists, ui: &mut egui::Ui, open: &mut bool, title: &str, rows: &[(&str, Preset)]) -> Option<Preset> {
    opener(&mut kept.opener, ui, open, title);
    if !*open {
        return None;
    }
    let mut picked = None;
    egui::ScrollArea::vertical().max_height(rows_height(ui)).auto_shrink([false, true]).show(ui, |ui| {
        let lines = rows.iter().map(|(label, _)| (crate::i18n::ui_tr(ui, label).to_string(), false)).collect();
        let id = ui.scope_id().with("filter_rows");
        if let Some(line) = button_strip::show(&mut kept.first, ui, id, lines, Shape::Lines) {
            picked = rows.get(line).map(|(_, preset)| *preset);
        }
    });
    picked
}

/// Runs a row of Text, Number or Date Filters on column `col`: at once, or through its dialog.
fn run_preset(app: &mut SheetApp, col: u32, kind: &str, preset: Preset) {
    let column = col_to_letters(col);
    match preset {
        Preset::Conditions(op1, op2) => app.open_dialog("customAutoFilter", json!({"column": column, "kind": kind, "op1": op1, "op2": op2})),
        Preset::Custom => app.open_dialog("customAutoFilter", json!({"column": column, "kind": kind})),
        Preset::Top => app.open_dialog("top10Filter", json!({"column": column})),
        Preset::Average(above) => app.run_or_alert("data.filterBy", json!({"column": column, "aboveAverage": above})),
    }
}

/// Draws the filter-header popup: sort, search/select-all, apply/clear, a lazily installed table autofilter, new-open search focus and dismissal.
pub(super) fn filter_menu(app: &mut SheetApp, ui: &mut egui::Ui, geo: &Geo, was_open: bool) {
    let Some((col, row, at)) = app.grid.filter_menu else { return };
    let Some(d) = app.session.active() else { return };
    let wb = d.wb.clone();
    let si = wb.active_sheet();
    let Some(sh) = wb.sheet(si) else { return };
    let _ = geo;
    // Tables get an autofilter on demand.
    let table_range = filter_table_range(sh, col, row);
    if sh.autofilter.is_none()
        && let Some(r) = table_range
    {
        let _ = app.session.run("data.filter", json!({"range": r.a1()}));
        let _ = app.session.run("data.filter", json!({"range": r.a1()}));
        if let Some(sh2) = app.session.active().and_then(|d| d.wb.active()).map(|s| s.autofilter.is_some())
            && !sh2
        {
            let d = app.session.active_mut();
            if let Some(d) = d {
                let wbm = Arc::make_mut(&mut d.wb);
                if let Some(s) = wbm.sheet_mut(si) {
                    s.autofilter = Some(celdas_engine::model::AutoFilter { range: r, criteria: vec![] });
                }
            }
        }
    }
    let wb = app.session.active().map(|d| d.wb.clone()).unwrap_or(wb);
    let dates = celdas_engine::cmd::data::filters_dates(&wb, si, col);
    let period = wb.sheet(si).and_then(|sh| period_now(sh, col));
    let dates_key = egui::Id::unique(("filter_dates", col));
    let presets_key = egui::Id::unique(("filter_presets", col));
    let key = egui::Id::unique(("filter_sel", col));
    let search_key = egui::Id::unique(("filter_search", col));
    let days_key = egui::Id::unique(("filter_days", col));
    let open_key = egui::Id::unique(("filter_open", col));
    let buttons_key = egui::Id::unique(("filter_buttons", col));
    let sort_id = egui::Id::unique(("filter_sort", col));
    let ok_id = egui::Id::unique(("filter_ok", col));
    // Enter is the menu's OK, as in Excel: taken before the search box (which would only drop its
    // focus) and the value checkboxes (which would toggle) see it. A focused button keeps it as its click.
    let buttons: Vec<egui::Id> = ui.ctx().data_mut(|d| d.get_temp(buttons_key)).unwrap_or_default();
    let on_button = ui.ctx().memory(|m| m.focused()).is_some_and(|f| buttons.contains(&f));
    let enter = !on_button && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let mut close = false;
    let area = egui::Area::new(egui::Id::unique("filter_menu")).fixed_pos(at + vec2(-180.0, 10.0)).order(egui::Order::Foreground);
    let response = area.show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(230.0);
            let sorts = ["↑  Sort Ascending", "↓  Sort Descending"].map(|name| crate::i18n::ui_tr(ui, name).to_string());
            if let Some(sort) = button_strip::show(&mut app.filter_sort, ui, sort_id, sorts.map(|n| (n, false)).to_vec(), Shape::Stacked) {
                let command = if sort == 0 { "data.sortAscending" } else { "data.sortDescending" };
                let _ = app.run(command, json!({"column": col_to_letters(col)}));
                close = true;
            }
            ui.separator();
            if dates {
                let mut open = ui.ctx().data_mut(|d| d.get_temp(dates_key)).unwrap_or(period.is_some());
                let mut preset = None;
                if let Some(period) = date_filters(&mut app.filter_presets, ui, &mut open, period.as_deref(), &mut preset) {
                    let _ = app.run("data.filterBy", json!({"column": col_to_letters(col), "period": period}));
                    close = true;
                }
                if let Some(preset) = preset {
                    run_preset(app, col, crate::dialogs::autofilter::KIND_DATE, preset);
                    close = true;
                }
                ui.ctx().data_mut(|d| d.insert_temp(dates_key, open));
                ui.separator();
                if open {
                    ui.ctx().data_mut(|d| d.insert_temp(buttons_key, vec![sort_id, ok_id]));
                    let clear = vec![(crate::i18n::ui_tr(ui, "Clear Filter").to_string(), false)];
                    if period.is_some() && button_strip::show(&mut app.filter_ok, ui, ok_id, clear, Shape::Across).is_some() {
                        let _ = app.run("data.filterBy", json!({"column": col_to_letters(col), "clear": true}));
                        close = true;
                    }
                    return;
                }
            } else {
                let (title, kind, rows): (&str, &str, &[(&str, Preset)]) = if celdas_engine::cmd::data::filters_numbers(&wb, si, col) {
                    ("Number Filters", crate::dialogs::autofilter::KIND_NUMBER, &NUMBER_FILTERS)
                } else {
                    ("Text Filters", crate::dialogs::autofilter::KIND_TEXT, &TEXT_FILTERS)
                };
                let mut open = ui.ctx().data_mut(|d| d.get_temp(presets_key)).unwrap_or(false);
                if let Some(preset) = value_filters(&mut app.filter_presets, ui, &mut open, title, rows) {
                    run_preset(app, col, kind, preset);
                    close = true;
                }
                ui.ctx().data_mut(|d| d.insert_temp(presets_key, open));
                ui.separator();
                // Like the date periods, the rows take the place of the value list while open.
                if open {
                    ui.ctx().data_mut(|d| d.insert_temp(buttons_key, vec![sort_id]));
                    return;
                }
            }
            ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "Filter")).strong());
            let mut checks: Option<Vec<(String, bool)>> = ui.ctx().data_mut(|d| d.get_temp(key));
            // A column of dates lists its days as a tree, and apart from it what is not a date.
            let mut days: Option<Vec<FilterDay>> = ui.ctx().data_mut(|d| d.get_temp(days_key));
            let mut open_nodes: date_tree::Open = ui.ctx().data_mut(|d| d.get_temp(open_key)).unwrap_or_default();
            if checks.is_none() {
                if dates {
                    let (list, others) = celdas_engine::cmd::data::filter_date_list(&wb, si, col);
                    days = Some(list);
                    checks = Some(others);
                } else {
                    checks = Some(celdas_engine::cmd::data::filter_values(&wb, si, col));
                }
            }
            let mut checks = checks.unwrap_or_default();
            let mut days = days.unwrap_or_default();
            // A search narrows the list; Select All and Apply then only cover the matches.
            let mut search: String = ui.ctx().data_mut(|d| d.get_temp(search_key)).unwrap_or_default();
            let field = ui.add(egui::TextEdit::singleline(&mut search).hint_text(crate::i18n::ui_tr(ui, "Search")).desired_width(f32::INFINITY));
            if !was_open {
                field.request_focus();
            }
            let needle = search.trim().to_lowercase();
            let matches = |v: &str| needle.is_empty() || v.to_lowercase().contains(&needle);
            let all = checks.iter().filter(|(v, _)| matches(v)).all(|(_, b)| *b)
                && days.iter().filter(|d| date_tree::matches(ui, d, &needle)).all(|d| d.on);
            let mut all_new = all;
            let label = if needle.is_empty() { "(Select All)" } else { "(Select All Search Results)" };
            let every = [filter_list::Row::plain(crate::i18n::ui_tr(ui, label))];
            filter_list::show(&mut app.filter_all, ui, every.to_vec(), std::slice::from_mut(&mut all_new), &[]);
            if all_new != all {
                for c in checks.iter_mut().filter(|(v, _)| matches(v)) {
                    c.1 = all_new;
                }
                for d in date_tree::listed_mut(ui, &mut days, &needle) {
                    d.on = all_new;
                }
            }
            // Full width: shrunk to the longest value, the scroll bar sat mid-menu and the wheel only
            // worked over the values themselves (#432).
            egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                date_tree::show(&mut app.filter_tree, ui, &mut days, &mut open_nodes, &needle);
                filter_list::values(&mut app.filter_list, ui, checks.iter_mut().filter(|(v, _)| matches(v)));
            });
            ui.ctx().data_mut(|d| {
                d.insert_temp(key, checks.clone());
                d.insert_temp(search_key, search.clone());
                if dates {
                    d.insert_temp(days_key, days.clone());
                    d.insert_temp(open_key, open_nodes.clone());
                }
            });
            // While searching, only what the search lists stays.
            let checks: Vec<(String, bool)> = checks.iter().map(|(v, on)| (v.clone(), *on && matches(v))).collect();
            let days: Vec<FilterDay> = days.iter().map(|d| FilterDay { on: d.on && date_tree::matches(ui, d, &needle), ..d.clone() }).collect();
            ui.separator();
            let names = ["Clear Filter", "Apply"].map(|name| crate::i18n::ui_tr(ui, name).to_string());
            // Nothing checked would hide every row, so Enter (unlike a click on Apply) does nothing then.
            let any = checks.iter().any(|(_, on)| *on) || days.iter().any(|d| d.on);
            let ok = button_strip::show(&mut app.filter_ok, ui, ok_id, names.map(|n| (n, false)).to_vec(), Shape::Across);
            ui.ctx().data_mut(|d| d.insert_temp(buttons_key, vec![sort_id, ok_id]));
            if ok == Some(0) {
                let _ = app.run("data.filterBy", json!({"column": col_to_letters(col), "clear": true}));
                close = true;
            }
            if ok == Some(1) || (enter && any) {
                let blanks = checks.iter().any(|(v, on)| v == "(Blanks)" && *on);
                let vals: Vec<String> = checks.iter().filter(|(v, on)| *on && v != "(Blanks)").map(|(v, _)| v.clone()).collect();
                let mut p = if checks.iter().all(|(_, b)| *b) && days.iter().all(|d| d.on) {
                    json!({"column": col_to_letters(col), "clear": true})
                } else {
                    json!({"column": col_to_letters(col), "values": vals, "blanks": blanks})
                };
                let groups = celdas_engine::cmd::data::date_groups(&days);
                if !groups.is_empty() && p.get("clear").is_none() {
                    p["dates"] = json!(groups);
                }
                let _ = app.run("data.filterBy", p);
                close = true;
            }
        });
    });
    if close || popup_dismissed(&response.response, was_open) {
        ui.ctx().data_mut(|d| {
            d.remove::<Vec<(String, bool)>>(key);
            d.remove::<String>(search_key);
            d.remove::<bool>(dates_key);
            d.remove::<bool>(presets_key);
            d.remove::<Vec<FilterDay>>(days_key);
            d.remove::<date_tree::Open>(open_key);
            d.remove::<Vec<egui::Id>>(buttons_key);
        });
        app.grid.filter_menu = None;
    }
}

/// Draws and dispatches the cell context menu, including Show Details when offered, clipboard and insert/format actions; closes on Esc or an outside press.
pub(super) fn context_menu(app: &mut SheetApp, ui: &mut egui::Ui) {
    let Some(at) = app.grid.context_menu else { return };
    let Some(mut extra) = Extra::of_cell(app) else {
        app.grid.context_menu = None;
        return;
    };
    let mut close = false;
    let resp = egui::Area::new(egui::Id::unique("cell_context")).fixed_pos(at).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(200.0);
            let insert_copied = insert_copied_item(app);
            // On a cell with a link Excel offers to edit, open or remove it (#2120).
            let link =
                app.session.active().and_then(|d| d.wb.active().and_then(|sh| sh.hyperlinks.get(&d.selection.active)).map(|l| l.target.clone()));
            let mut items: Vec<(&str, &str)> = vec![
                ("Cut", "edit.cut"),
                ("Copy", "edit.copy"),
                ("Paste", "edit.paste"),
                ("Paste Special…", "ui:pasteSpecial"),
                ("-", ""),
                ("Insert…", "ui:insertCells"),
                ("Delete…", "ui:deleteCells"),
                ("Clear Contents", "edit.clearContents"),
                ("-", ""),
                ("Filter by Selected Cell's Value", "ui:filterValue"),
                ("Sort A to Z", "data.sortAscending"),
                ("Sort Z to A", "data.sortDescending"),
                ("-", ""),
                ("New Comment", "ui:newComment"),
                ("New Note", "ui:newNote"),
                ("-", ""),
                ("Format Cells…", "ui:formatCells"),
                ("Pick From Drop-down List…", "ui:pickList"),
                ("Define Name…", "ui:defineName"),
                ("Link…", "ui:insertLink"),
            ];
            if let Some(item) = insert_copied {
                items.insert(6, item);
            }
            if link.is_some()
                && let Some(i) = items.iter().position(|(_, id)| *id == "ui:insertLink")
            {
                items.splice(
                    i..=i,
                    [("Edit Hyperlink…", "ui:insertLink"), ("Open Hyperlink", "ui:openLink"), ("Remove Hyperlink", "edit.clearHyperlinks")],
                );
            }
            if show_details_offered(app)
                && let Some(i) = items.iter().position(|(_, id)| *id == "data.sortDescending")
            {
                items.insert(i + 1, ("-", ""));
                items.insert(i + 2, ("Show Details", "pivot.showDetails"));
            }
            let lang = crate::i18n::current(ui.ctx());
            // Entries a macro adds go between these, so with them the menu is still egui's.
            let chosen = if extra.is_empty() {
                let entries: Vec<Option<String>> = items.iter().map(|(label, _)| (*label != "-").then(|| lang.tr(label).to_string())).collect();
                crate::own::menu(&mut app.grid.own_menu, ui, "cell", &entries, [200.0, 190.0], true).and_then(|at| items.get(at)).map(|(_, id)| *id)
            } else {
                let mut chosen = None;
                for (label, id) in items {
                    if label == "-" {
                        ui.separator();
                        continue;
                    }
                    extra.next(ui);
                    if ui.add(egui::Button::new(lang.tr(label)).frame_when_inactive(false).min_size(vec2(190.0, 20.0))).clicked() {
                        chosen = Some(id);
                    }
                }
                chosen
            };
            if let Some(id) = chosen {
                close = true;
                match id {
                    "ui:pasteSpecial" => app.open_dialog("pasteSpecial", json!({})),
                    "ui:insertPaste" => app.open_dialog("insertPaste", json!({})),
                    "ui:insertCells" => app.open_dialog("insertCells", json!({})),
                    "ui:deleteCells" => app.open_dialog("deleteCells", json!({})),
                    "ui:formatCells" => app.open_dialog("formatCells", json!({})),
                    "ui:newComment" => app.open_dialog("comment", json!({"threaded": true})),
                    "ui:newNote" => app.open_dialog("comment", json!({"threaded": false})),
                    "ui:defineName" => app.open_dialog("defineName", json!({})),
                    "ui:insertLink" => app.open_dialog("insertLink", json!({})),
                    "ui:openLink" => {
                        if let Some(target) = &link {
                            super::interact::follow_link(app, target);
                        }
                    }
                    "ui:pickList" => app.open_dialog("pickList", json!({})),
                    "ui:filterValue" => {
                        if let Some(d) = app.session.active() {
                            let a = d.selection.active;
                            let text = d.wb.active().map(|sh| celdas_engine::display::cell_text(&d.wb, sh, a)).unwrap_or_default();
                            let has = d.wb.active().is_some_and(|sh| sh.autofilter.is_some());
                            if !has {
                                let _ = app.run("data.filter", json!({}));
                            }
                            app.run_or_alert("data.filterBy", json!({"column": col_to_letters(a.col), "values": [text]}));
                        }
                    }
                    "edit.copy" | "edit.cut" => {
                        app.copy_to_clipboard(ui.ctx(), id);
                    }
                    "edit.paste" => app.paste_from_clipboard(),
                    other => app.run_or_alert(other, json!({})),
                }
            }
            extra.rest(ui);
        });
    });
    // A quick right-click presses and releases in one frame, and the menu's corner snaps to the
    // nearest physical pixel, which can put the pointer just outside it: that press opened the
    // menu, so it doesn't count as a click elsewhere.
    let opened_now = app.grid.context_menu_frame == ui.ctx().cumulative_frame_nr();
    let inside = extra.inside;
    if extra.run(app)
        || close
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
        || (!opened_now
            && ui.input(|i| i.pointer.any_pressed())
            && !inside
            && !resp.response.contains_pointer()
            && !resp.response.hovered()
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !resp.response.rect.contains(p)))
    {
        app.grid.context_menu = None;
    }
}

/// Whether the cell menu offers Show Details (Excel's right-click › Show Details): the active cell
/// is a value, subtotal or grand total cell of a PivotTable, or a cell of a report that is out of
/// date, where running the command says so. Labels and headers of a current report don't offer it,
/// and no cell does while the PivotTable's Enable show details option is off.
fn show_details_offered(app: &mut SheetApp) -> bool {
    let Some(d) = app.session.active() else { return false };
    let (si, at) = (d.wb.active_sheet(), d.selection.active);
    let Some((pi, pt)) = d.wb.active().and_then(|sh| sh.pivots.iter().enumerate().find(|(_, pt)| pt.last_range.is_some_and(|r| r.contains(at))))
    else {
        return false;
    };
    if !pt.enable_show_details {
        return false;
    }
    let origin = pt.last_range.map(|r| r.start).unwrap_or_default();
    let cell = (at.row.saturating_sub(origin.row), at.col.saturating_sub(origin.col));
    let key = (d.uid, d.revision, si, pi);
    if let Some((k, cells)) = &app.grid.show_details_cells
        && *k == key
    {
        return cells.as_ref().is_none_or(|c| c.contains(&cell));
    }
    let cells = celdas_engine::pivot::detail_cells(&d.wb, pt, si).ok();
    let on = cells.as_ref().is_none_or(|c| c.contains(&cell));
    app.grid.show_details_cells = Some((key, cells));
    on
}

/// The ways to fill a dragged range, as the fill menu and the Auto Fill Options button list them.
const FILL_MODES: [(&str, &str); 4] =
    [("Copy Cells", "copy"), ("Fill Series", "extend"), ("Fill Formatting Only", "formats"), ("Fill Without Formatting", "values")];

/// The ways to fill from a date, which both menus add after [`FILL_MODES`] when the source starts
/// with one.
const DATE_FILL_MODES: [(&str, &str); 4] = [("Fill Days", "days"), ("Fill Weekdays", "weekdays"), ("Fill Months", "months"), ("Fill Years", "years")];

/// The fill modes the menus list for a fill from `src` on the active sheet.
fn fill_modes(app: &SheetApp, src: RangeRef) -> Vec<(&'static str, &'static str)> {
    let dates = app.session.active().is_some_and(|d| celdas_engine::fill::starts_with_date(&d.wb, d.wb.active_sheet(), src));
    FILL_MODES.into_iter().chain(DATE_FILL_MODES.into_iter().filter(|_| dates)).collect()
}

/// Remembers the fill just made so the Auto Fill Options button can offer the other ways.
pub(super) fn set_fill_tag(app: &mut SheetApp, src: RangeRef, target: RangeRef) {
    app.grid.fill_tag =
        app.session.active().map(|d| FillTag { src, target, uid: d.uid, sheet: d.wb.active_sheet(), revision: d.revision, undo_len: d.undo.len() });
}

/// The Auto Fill Options button below the bottom-right corner of cells a left-drag of the fill
/// handle just filled. Its menu redoes that fill as Copy Cells, Fill Series, Fill Formatting Only
/// or Fill Without Formatting, and from a date also as Fill Days, Fill Weekdays, Fill Months or
/// Fill Years: it undoes the drag's fill, then runs `edit.autoFill` in that mode.
/// The button goes away as soon as anything else changes the workbook or the selection moves.
pub(super) fn fill_options_tag(app: &mut SheetApp, ui: &mut egui::Ui, geo: &Geo, sh: &Sheet) {
    let Some(tag) = app.grid.fill_tag.clone() else { return };
    let current = app.session.active().is_some_and(|d| {
        d.uid == tag.uid
            && d.wb.active_sheet() == tag.sheet
            && d.revision == tag.revision
            && d.undo.len() == tag.undo_len
            && d.selection.ranges.len() == 1
            && d.selection.ranges.first().is_some_and(|r| *r == tag.target)
    });
    if !current {
        app.grid.fill_tag = None;
        return;
    }
    if app.editor.is_some() || app.dialog.is_some() || app.grid.drag != Drag::None {
        return;
    }
    let size = vec2(18.0, 18.0);
    let corner = geo.range_rect(sh, tag.target).right_bottom();
    let button = geo.mirror_rect(Rect::from_min_size(corner + vec2(2.0, 2.0), size));
    // `button` is in screen space, so compare it with the mirrored cells area.
    if !geo.mirror_rect(geo.cells).contains_rect(button) {
        return;
    }
    let lang = crate::i18n::current(ui.ctx());
    let resp = ui.interact(button, egui::Id::unique("celdas.fill_options_tag"), Sense::click()).on_hover_text(lang.tr("Auto Fill Options"));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, lang.tr("Auto Fill Options")));
    let t = Tokens::get(ui.ctx());
    let p = ui.painter();
    p.rect_filled(button, 3.0, if resp.hovered() { t.hover } else { t.window });
    p.rect_stroke(button, 3.0, Stroke::new(1.0, t.separator), egui::StrokeKind::Inside);
    // Two small cells and a drop-down arrow.
    let c = button.center();
    p.rect_stroke(Rect::from_min_size(pos2(c.x - 6.0, c.y - 6.0), vec2(6.0, 6.0)), 0.0, Stroke::new(1.0, t.text), egui::StrokeKind::Inside);
    p.rect_stroke(Rect::from_min_size(pos2(c.x - 3.0, c.y - 3.0), vec2(6.0, 6.0)), 0.0, Stroke::new(1.0, t.text), egui::StrokeKind::Inside);
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c.x + 1.0, c.y + 5.0), pos2(c.x + 7.0, c.y + 5.0), pos2(c.x + 4.0, c.y + 8.0)],
        t.text,
        Stroke::NONE,
    ));
    let mut chosen = None;
    let modes = fill_modes(app, tag.src);
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_min_width(190.0);
        for (label, mode) in modes {
            if ui.add(egui::Button::new(lang.tr(label)).frame(false).min_size(vec2(180.0, 20.0))).clicked() {
                chosen = Some(mode);
                ui.close();
            }
        }
    });
    if let Some(mode) = chosen {
        if let Err(e) = app.run("edit.undo", json!({})) {
            app.grid.fill_tag = None;
            app.message = Some(("Celdas".into(), crate::clean_error(&e)));
            return;
        }
        match app.run("edit.autoFill", json!({"source": tag.src.a1(), "target": tag.target.a1(), "mode": mode})) {
            Ok(_) => set_fill_tag(app, tag.src, tag.target),
            Err(e) => {
                app.grid.fill_tag = None;
                app.message = Some(("Celdas".into(), crate::clean_error(&e)));
            }
        }
    }
}

/// The menu a right-drag of the fill handle opens on release, as in Excel.
pub(super) fn fill_menu(app: &mut SheetApp, ui: &mut egui::Ui, was_open: bool) {
    let Some((src, target, at)) = app.grid.fill_menu else { return };
    let mut close = false;
    let mut items = fill_modes(app, src);
    items.extend([("-", ""), ("Series…", "ui:series")]);
    let response = egui::Area::new(egui::Id::unique("fill_menu")).fixed_pos(at).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(190.0);
            let lang = crate::i18n::current(ui.ctx());
            let entries: Vec<Option<String>> = items.iter().map(|(label, _)| (*label != "-").then(|| lang.tr(label).to_string())).collect();
            let chosen = crate::own::menu(&mut app.grid.own_menu, ui, "fill", &entries, [190.0, 180.0], false);
            if let Some(&(_, mode)) = chosen.and_then(|at| items.get(at)) {
                close = true;
                if mode == "ui:series" {
                    let _ = app.session.run("selection.set", json!({"range": target.union(&src).a1(), "active": src.start.a1()}));
                    let direction = if target.width() != src.width() { "rows" } else { "columns" };
                    app.open_dialog("series", json!({"direction": direction}));
                } else if let Err(e) = app.run("edit.autoFill", json!({"source": src.a1(), "target": target.a1(), "mode": mode})) {
                    app.message = Some(("Celdas".into(), crate::clean_error(&e)));
                }
            }
        });
    });
    if close || popup_dismissed(&response.response, was_open) {
        app.grid.fill_menu = None;
    }
}

/// The right-click menu of a chart, picture, shape, slicer or form control (Edit Text and Assign
/// Action for a button, and Format Control, before Delete).
pub(super) fn object_menu(app: &mut SheetApp, ui: &mut egui::Ui) {
    let Some((at, kind, id)) = app.grid.object_menu else { return };
    let mut close = false;
    let resp = egui::Area::new(egui::Id::unique("object_context")).fixed_pos(at).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(200.0);
            let mut items = vec![];
            if kind == "control" {
                if crate::control_ui::is_button(app, id) {
                    items.extend([("Edit Text", "ui:editText"), ("Assign Action…", "ui:assignAction")]);
                }
                items.extend([("Format Control…", "ui:formatControl"), ("-", "")]);
            }
            items.push(("Delete", "object.delete"));
            if kind == "chart" {
                items.extend([("-", ""), ("Select Data…", "ui:selectData"), ("Format Chart Area…", "ui:formatChart")]);
            }
            let lang = crate::i18n::current(ui.ctx());
            let entries: Vec<Option<String>> = items.iter().map(|(label, _)| (*label != "-").then(|| lang.tr(label).to_string())).collect();
            let chosen = crate::own::menu(&mut app.grid.own_menu, ui, "object", &entries, [200.0, 190.0], false);
            if let Some(&(_, action)) = chosen.and_then(|at| items.get(at)) {
                close = true;
                match action {
                    "ui:selectData" => app.open_dialog("selectData", json!({"chart": id})),
                    "ui:formatChart" => app.grid.pane = Some("formatChart".into()),
                    "ui:editText" => app.open_dialog("formatControl", json!({"id": id, "textOnly": true})),
                    "ui:assignAction" => app.open_dialog("assignAction", json!({"id": id})),
                    "ui:formatControl" => app.open_dialog("formatControl", json!({"id": id})),
                    _ => {
                        app.run_or_alert("object.delete", json!({"kind": kind, "id": id}));
                        app.selected_object = None;
                    }
                }
            }
        });
    });
    if close
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
        || (ui.input(|i| i.pointer.any_pressed())
            && !resp.response.contains_pointer()
            && !resp.response.hovered()
            && ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| !resp.response.rect.contains(p)))
    {
        app.grid.object_menu = None;
    }
}

/// The warning button beside an active cell holding a number stored as text, as in Excel: its
/// menu names the problem and offers Convert to Number for the selection (#1994).
pub(super) fn error_check_tag(app: &mut SheetApp, ui: &mut egui::Ui, geo: &Geo, sh: &Sheet) {
    if app.editor.is_some() || app.dialog.is_some() || sh.show_formulas || app.grid.drag != Drag::None {
        return;
    }
    let Some(active) = app.session.active().map(|d| d.selection.active) else { return };
    if sh.cell(active).and_then(celdas_engine::cmd::formulas::number_stored_as_text).is_none() {
        return;
    }
    let cell = geo.cell_rect(sh, active);
    let size = vec2(18.0, 18.0);
    // Left of the cell, or right of it when that would cover the row headings.
    let left = if cell.left() - size.x - 2.0 >= geo.cells.left() { cell.left() - size.x - 2.0 } else { cell.right() + 2.0 };
    let tag = geo.mirror_rect(Rect::from_min_size(pos2(left, cell.top()), size));
    if !geo.cells.intersects(tag) {
        return;
    }
    let lang = crate::i18n::current(ui.ctx());
    let resp = ui.interact(tag, egui::Id::unique("celdas.error_check_tag"), Sense::click()).on_hover_text(lang.tr("Number Stored as Text"));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, lang.tr("Error checking options")));
    let t = Tokens::get(ui.ctx());
    let p = ui.painter();
    p.rect_filled(tag, 3.0, if resp.hovered() { t.hover } else { t.window });
    p.rect_stroke(tag, 3.0, Stroke::new(1.0, t.separator), egui::StrokeKind::Inside);
    // A warning sign: an amber diamond with an exclamation mark.
    let c = tag.center();
    let r = 6.0;
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c.x, c.y - r), pos2(c.x + r, c.y), pos2(c.x, c.y + r), pos2(c.x - r, c.y)],
        t.warning_fill,
        Stroke::NONE,
    ));
    p.text(c, egui::Align2::CENTER_CENTER, "!", egui::FontId::proportional(10.0), t.warning_ink);
    egui::Popup::menu(&resp).show(|ui| {
        ui.label(egui::RichText::new(lang.tr("Number Stored as Text")).strong());
        ui.separator();
        if ui.button(lang.tr("Convert to Number")).clicked() {
            app.run_or_alert("formulas.convertToNumber", json!({}));
            ui.close();
        }
    });
}

/// Draws row/column header context menus with insert/delete, format, size, hide/unhide and group actions, plus Insert Copied Cells when available.
pub(super) fn header_menu(app: &mut SheetApp, ui: &mut egui::Ui, was_open: bool) {
    let Some((at, rows)) = app.grid.header_menu else { return };
    let Some(mut extra) = Extra::of_header(app, rows) else {
        app.grid.header_menu = None;
        return;
    };
    let mut close = false;
    let response = egui::Area::new(egui::Id::unique("header_menu")).fixed_pos(at).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(190.0);
            let insert_copied = insert_copied_item(app);
            let mut items: Vec<(&str, &str)> = if rows {
                vec![
                    ("Cut", "edit.cut"),
                    ("Copy", "edit.copy"),
                    ("Paste", "edit.paste"),
                    ("-", ""),
                    ("Header Menu|Insert", "home.insertRows"),
                    ("Delete", "home.deleteRows"),
                    ("Clear Contents", "edit.clearContents"),
                    ("-", ""),
                    ("Format Cells…", "ui:formatCells"),
                    ("Row Height…", "ui:rowHeight"),
                    ("AutoFit Row Height", "home.autofitRowHeight"),
                    ("Hide", "home.hideRows"),
                    ("Unhide", "home.unhideRows"),
                    ("Group", "data.group"),
                ]
            } else {
                vec![
                    ("Cut", "edit.cut"),
                    ("Copy", "edit.copy"),
                    ("Paste", "edit.paste"),
                    ("-", ""),
                    ("Header Menu|Insert", "home.insertColumns"),
                    ("Delete", "home.deleteColumns"),
                    ("Clear Contents", "edit.clearContents"),
                    ("-", ""),
                    ("Format Cells…", "ui:formatCells"),
                    ("Column Width…", "ui:columnWidth"),
                    ("AutoFit Column Width", "home.autofitColumnWidth"),
                    ("Hide", "home.hideColumns"),
                    ("Unhide", "home.unhideColumns"),
                    ("Sort A to Z", "data.sortAscending"),
                    ("Group", "data.group"),
                ]
            };
            if let Some(item) = insert_copied {
                items.insert(5, item);
            }
            let lang = crate::i18n::current(ui.ctx());
            // Entries a macro adds go between these, so with them the menu is still egui's.
            let chosen = if extra.is_empty() {
                let entries: Vec<Option<String>> = items.iter().map(|(label, _)| (*label != "-").then(|| lang.tr(label).to_string())).collect();
                crate::own::menu(&mut app.grid.own_menu, ui, "header", &entries, [190.0, 180.0], true).and_then(|at| items.get(at)).map(|(_, id)| *id)
            } else {
                let mut chosen = None;
                for (label, id) in items {
                    if label == "-" {
                        ui.separator();
                        continue;
                    }
                    extra.next(ui);
                    if ui.add(egui::Button::new(lang.tr(label)).frame_when_inactive(false).min_size(vec2(180.0, 20.0))).clicked() {
                        chosen = Some(id);
                    }
                }
                chosen
            };
            if let Some(id) = chosen {
                close = true;
                match id {
                    "ui:insertPaste" => app.open_dialog("insertPaste", json!({})),
                    "ui:rowHeight" => app.open_dialog("rowHeight", json!({})),
                    "ui:formatCells" => app.open_dialog("formatCells", json!({})),
                    "ui:columnWidth" => app.open_dialog("columnWidth", json!({})),
                    "edit.copy" | "edit.cut" => {
                        app.copy_to_clipboard(ui.ctx(), id);
                    }
                    "edit.paste" => app.paste_from_clipboard(),
                    other => app.run_or_alert(other, json!({})),
                }
            }
            extra.rest(ui);
        });
    });
    let left = !extra.inside && popup_dismissed(&response.response, was_open);
    if extra.run(app) || close || left {
        app.grid.header_menu = None;
    }
}

/// The context-menu entry for Insert Copied Cells / Insert Cut Cells, when the clipboard holds a
/// copy or cut of this app: whole rows or columns insert at once, a block asks which way to shift
/// (Insert Paste). A cut block can only be pasted, so it gets no entry.
fn insert_copied_item(app: &SheetApp) -> Option<(&'static str, &'static str)> {
    let clip = app.session.clipboard.as_ref()?;
    let lines = clip.selected.is_full_rows() != clip.selected.is_full_cols();
    let cut = clip.cut && app.session.active().is_some_and(|d| d.uid == clip.doc_uid);
    match (cut, lines) {
        (true, true) => Some(("Insert Cut Cells", "home.insertCopiedCells")),
        (true, false) => None,
        (false, true) => Some(("Insert Copied Cells", "home.insertCopiedCells")),
        (false, false) => Some(("Insert Copied Cells…", "ui:insertPaste")),
    }
}

pub(super) fn is_checkbox(sh: &Sheet, app: &SheetApp) -> bool {
    let Some(d) = app.session.active() else { return false };
    d.wb.styles.get(sh.style_id(d.selection.active)).num_fmt.as_str() == "checkbox"
}
