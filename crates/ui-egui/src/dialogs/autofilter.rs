//! The Custom AutoFilter and Top 10 dialogs of the filter menu, as Excel's Text, Number and Date
//! Filters. Both run `data.filterBy` on OK, through [`params`].

use celdas_engine::model::FilterCriterion;

use super::show::ok_cancel;
use super::{Dialog, Json, Map, SheetApp, json};

/// What a filter column mostly holds, which names the operators and reads what is typed.
pub(crate) const KIND_TEXT: &str = "text";
pub(crate) const KIND_NUMBER: &str = "number";
pub(crate) const KIND_DATE: &str = "date";

/// The operators of a condition: id, the label, and the label on a column of dates.
const OPERATORS: [(&str, &str, &str); 12] = [
    ("eq", "equals", "equals"),
    ("ne", "does not equal", "does not equal"),
    ("gt", "is greater than", "is after"),
    ("ge", "is greater than or equal to", "is after or equal to"),
    ("lt", "is less than", "is before"),
    ("le", "is less than or equal to", "is before or equal to"),
    ("begins", "begins with", "begins with"),
    ("notBegins", "does not begin with", "does not begin with"),
    ("ends", "ends with", "ends with"),
    ("notEnds", "does not end with", "does not end with"),
    ("contains", "contains", "contains"),
    ("notContains", "does not contain", "does not contain"),
];

/// A condition as the operator and value of `data.filterBy`. Begins with, contains and the like are
/// wildcard patterns, which is how Excel stores them.
fn condition(op: &str, value: &str) -> (&'static str, String) {
    match op {
        "ne" => ("<>", value.into()),
        "gt" => (">", value.into()),
        "ge" => (">=", value.into()),
        "lt" => ("<", value.into()),
        "le" => ("<=", value.into()),
        "begins" => ("=", format!("{value}*")),
        "notBegins" => ("<>", format!("{value}*")),
        "ends" => ("=", format!("*{value}")),
        "notEnds" => ("<>", format!("*{value}")),
        "contains" => ("=", format!("*{value}*")),
        "notContains" => ("<>", format!("*{value}*")),
        _ => ("=", value.into()),
    }
}

/// The reverse of [`condition`], also reading the operators agents and macros set.
fn read(op: &str, value: &str) -> (&'static str, String) {
    let (starts, ends) = (value.starts_with('*'), value.ends_with('*') && value.len() > 1);
    let inner = |s: bool, e: bool| {
        let v = if s { value.strip_prefix('*').unwrap_or(value) } else { value };
        if e { v.strip_suffix('*').unwrap_or(v) } else { v }.to_string()
    };
    match op {
        "=" | "<>" => {
            let not = op == "<>";
            let id = match (starts, ends) {
                (true, true) => {
                    if not {
                        "notContains"
                    } else {
                        "contains"
                    }
                }
                (true, false) => {
                    if not {
                        "notEnds"
                    } else {
                        "ends"
                    }
                }
                (false, true) => {
                    if not {
                        "notBegins"
                    } else {
                        "begins"
                    }
                }
                (false, false) => {
                    if not {
                        "ne"
                    } else {
                        "eq"
                    }
                }
            };
            (id, inner(starts, ends))
        }
        ">" => ("gt", value.into()),
        ">=" => ("ge", value.into()),
        "<" => ("lt", value.into()),
        "<=" => ("le", value.into()),
        "beginsWith" => ("begins", value.into()),
        "endsWith" => ("ends", value.into()),
        "contains" => ("contains", value.into()),
        "notContains" => ("notContains", value.into()),
        _ => ("eq", value.into()),
    }
}

/// The conditions the column is filtered by now, for Custom Filter… to show.
fn current(app: &SheetApp, column: &str) -> Option<(FilterCriterion, celdas_engine::core::DateSystem)> {
    let doc = app.session.active()?;
    let filter = doc.wb.active()?.autofilter.as_ref()?;
    let off = celdas_engine::core::letters_to_col(column)?.checked_sub(filter.range.start.col)?;
    let criterion = filter.criteria.iter().find(|(o, _)| *o == off)?.1.clone();
    Some((criterion, doc.wb.date_system))
}

/// A stored value as the field shows it: a date of a column of dates by its date, a number with the
/// region's decimal mark.
fn shown(value: &str, kind: &str, sys: celdas_engine::core::DateSystem) -> String {
    let Some(n) = celdas_engine::core::parse::parse_canonical_number(value) else { return value.into() };
    if kind == KIND_DATE
        && let Some(d) = celdas_engine::core::date::datetime_from_serial(sys, n)
    {
        return format!("{}-{:02}-{:02}", d.year, d.month, d.day);
    }
    if kind == KIND_TEXT { value.into() } else { crate::regional::show(value) }
}

/// The Custom AutoFilter dialog of `column`. Opened with `op1` (a preset such as Greater Than…) its
/// fields start empty; without it they show the column's filter.
pub(super) fn open_custom(app: &SheetApp, params: &Json) -> Dialog {
    let text = |k: &str| params.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let (column, kind) = (text("column"), text("kind"));
    let mut values = json!({"column": column, "kind": kind, "op1": "eq", "value1": "", "join": "and", "op2": "", "value2": ""});
    let mut set = |key: &str, v: String| {
        if let Some(m) = values.as_object_mut() {
            m.insert(key.into(), json!(v));
        }
    };
    if params.get("op1").is_some() {
        set("op1", text("op1"));
        set("op2", text("op2"));
    } else if let Some((FilterCriterion::Custom { a, b, and }, sys)) = current(app, &column) {
        let (op, value) = read(&a.0, &a.1);
        set("op1", op.into());
        set("value1", shown(&value, &kind, sys));
        if let Some(b) = b {
            let (op, value) = read(&b.0, &b.1);
            set("op2", op.into());
            set("value2", shown(&value, &kind, sys));
        }
        set("join", if and { "and" } else { "or" }.into());
    }
    let mut d = Dialog::custom("customAutoFilter", "Custom AutoFilter", values);
    d.command = Some("data.filterBy");
    d
}

/// The Top 10 AutoFilter dialog of `column`.
pub(super) fn open_top(params: &Json) -> Dialog {
    let column = params.get("column").cloned().unwrap_or(Json::Null);
    let mut d = Dialog::custom("top10Filter", "Top 10 AutoFilter", json!({"column": column, "end": "top", "count": "10", "unit": "items"}));
    d.command = Some("data.filterBy");
    d
}

/// The `data.filterBy` parameters of either dialog's fields.
pub(super) fn params(name: &str, values: &Map<String, Json>) -> Json {
    let get = |k: &str| values.get(k).and_then(Json::as_str).unwrap_or("");
    if name == "top10Filter" {
        // What is not a count goes through as typed, for the command to refuse.
        let count = get("count").trim().parse::<u64>().map(Json::from).unwrap_or_else(|_| json!(get("count")));
        return json!({"column": get("column"), "top": {"bottom": get("end") == "bottom", "percent": get("unit") == "percent", "count": count}});
    }
    let kind = get("kind");
    let value = |typed: &str| {
        // A date or a number typed the region's way is compared as the number it is.
        if kind != KIND_TEXT
            && let celdas_engine::core::Value::Number(n) = celdas_engine::core::parse::parse_entry(typed, Default::default()).value
        {
            return celdas_engine::core::number_to_text(n);
        }
        typed.to_string()
    };
    let mut custom = json!({"and": get("join") != "or"});
    let mut used = 0;
    for (op, typed) in [(get("op1"), get("value1")), (get("op2"), get("value2"))] {
        // Excel skips a row with no operator or nothing to compare with.
        if op.is_empty() || typed.is_empty() {
            continue;
        }
        let (op, value) = condition(op, &value(typed));
        used += 1;
        if used == 1 {
            custom["op"] = json!(op);
            custom["value"] = json!(value);
        } else {
            custom["op2"] = json!(op);
            custom["value2"] = json!(value);
        }
    }
    if used == 0 { json!({"column": get("column"), "clear": true}) } else { json!({"column": get("column"), "custom": custom}) }
}

/// A drop-down over `options` of id and label, bound to the field `key`.
fn choice(ui: &mut egui::Ui, d: &mut Dialog, key: &str, width: f32, options: &[(&str, &str)], heading: egui::Id) {
    let selected = d.values.get(key).and_then(Json::as_str).unwrap_or("").to_string();
    let label = options.iter().find(|(id, _)| *id == selected).map_or("", |(_, l)| crate::i18n::ui_tr(ui, l));
    let combo = nodalia_ui::ComboBox::from_id_salt(key).width(width).selected_text(label).show_ui(ui, |ui| {
        for (id, l) in options {
            if ui.selectable_label(selected == *id, crate::i18n::ui_tr(ui, l)).clicked() {
                d.values.insert(key.into(), json!(id));
            }
        }
    });
    combo.response.labelled_by(heading);
}

fn field(ui: &mut egui::Ui, d: &mut Dialog, key: &str, width: f32, heading: egui::Id) {
    let mut text = d.values.get(key).and_then(Json::as_str).unwrap_or("").to_string();
    if ui.add(egui::TextEdit::singleline(&mut text).desired_width(width)).labelled_by(heading).changed() {
        d.values.insert(key.into(), json!(text));
    }
}

/// The two conditions of Custom AutoFilter, joined by And or Or.
pub(super) fn custom(footer: &mut crate::grid::single::Controls, ui: &mut egui::Ui, d: &mut Dialog, confirm: &mut bool, open: &mut bool) {
    let dates = d.values.get("kind").and_then(Json::as_str) == Some(KIND_DATE);
    let mut options: Vec<(&str, &str)> = OPERATORS.iter().map(|(id, l, date)| (*id, if dates { *date } else { *l })).collect();
    let heading = ui.label(crate::i18n::ui_tr(ui, "Show rows where:")).id;
    let row = |ui: &mut egui::Ui, d: &mut Dialog, n: &str, options: &[(&str, &str)]| {
        ui.horizontal(|ui| {
            choice(ui, d, &format!("op{n}"), 180.0, options, heading);
            field(ui, d, &format!("value{n}"), 150.0, heading);
        });
    };
    row(ui, d, "1", &options);
    ui.horizontal(|ui| {
        for (id, label) in [("and", "And"), ("or", "Or")] {
            if ui.radio(d.values.get("join").and_then(Json::as_str) == Some(id), crate::i18n::ui_tr(ui, label)).clicked() {
                d.values.insert("join".into(), json!(id));
            }
        }
    });
    // The second condition can be left out.
    options.insert(0, ("", ""));
    row(ui, d, "2", &options);
    ui.label(egui::RichText::new(crate::i18n::ui_tr(ui, "Use ? for any one character and * for any run of characters.")).small());
    ok_cancel(footer, ui, confirm, open);
}

/// Top or bottom, how many, and whether they are items or a percentage.
pub(super) fn top(footer: &mut crate::grid::single::Controls, ui: &mut egui::Ui, d: &mut Dialog, confirm: &mut bool, open: &mut bool) {
    let heading = ui.label(crate::i18n::ui_tr(ui, "Show")).id;
    ui.horizontal(|ui| {
        choice(ui, d, "end", 90.0, &[("top", "Top"), ("bottom", "Bottom")], heading);
        field(ui, d, "count", 60.0, heading);
        choice(ui, d, "unit", 90.0, &[("items", "Items"), ("percent", "Percent")], heading);
    });
    ok_cancel(footer, ui, confirm, open);
}
