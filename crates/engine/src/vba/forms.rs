// SPDX-License-Identifier: MIT OR Apache-2.0
//! A UserForm as a question: the form a macro shows, in JSON, and what the person did in it, as
//! the list of actions of an answer.

use celdas_vba::forms::{ControlKind, ControlView, FormAction, FormView, Input};
use serde_json::{Map, Value as Json, json};

/// Most things done in one answer.
const MAX_ACTIONS: usize = 1_000;
/// The longest text a person types, and the largest picture shown.
const MAX_TEXT: usize = 32_767;
const MAX_PICTURE: usize = 2 << 20;
/// Most rows a list shows.
const MAX_ROWS: usize = 100_000;

/// The form as a question.
pub(super) fn question(form: &FormView) -> Json {
    let names: Vec<&str> = form.controls.iter().map(|c| c.control.name.as_str()).collect();
    let name = |i: usize| names.get(i).copied();
    let mut q = form.controls.first().map(|c| describe(c, None)).unwrap_or_default();
    q.insert("kind".into(), json!("form"));
    q.insert("name".into(), json!(form.name));
    q.insert("focus".into(), json!(form.focus.and_then(name)));
    let controls = form.controls.iter().skip(1).map(|c| Json::Object(describe(c, c.parent.filter(|p| *p > 0).and_then(name)))).collect();
    q.insert("controls".into(), Json::Array(controls));
    Json::Object(q)
}

fn describe(c: &ControlView, parent: Option<&str>) -> Map<String, Json> {
    let d = &c.control;
    let mut m = Map::new();
    let mut put = |key: &str, v: Json| {
        m.insert(key.into(), v);
    };
    put("name", json!(d.name));
    put("type", json!(d.kind.class()));
    for (key, n) in [("left", d.left), ("top", d.top), ("width", d.width), ("height", d.height)] {
        put(key, json!(n));
    }
    // What is as usual is left out.
    let mut some = |key: &str, there: bool, v: Json| {
        if there {
            put(key, v);
        }
    };
    some("parent", parent.is_some(), json!(parent));
    some("caption", !d.caption.is_empty(), json!(d.caption));
    some("tip", !d.tip.is_empty(), json!(d.tip));
    some("visible", !d.visible, json!(false));
    some("enabled", !d.enabled, json!(false));
    some("usable", !c.usable, json!(false));
    some("locked", d.locked, json!(true));
    some("backColor", d.back_color.is_some(), json!(d.back_color));
    some("foreColor", d.fore_color.is_some(), json!(d.fore_color));
    some("events", !c.events.is_empty(), json!(c.events));
    some("tabIndex", d.kind != ControlKind::Form, json!(d.tab_index));
    some("tabStop", !d.tab_stop, json!(false));
    let f = &d.font;
    let mut font = Map::from_iter([("name".to_string(), json!(f.name)), ("size".to_string(), json!(f.size))]);
    for (key, on) in [("bold", f.bold), ("italic", f.italic), ("underline", f.underline), ("strike", f.strike)] {
        if on {
            font.insert(key.into(), json!(true));
        }
    }
    some("font", true, Json::Object(font));
    some("accelerator", d.accelerator.is_some(), json!(d.accelerator));
    some("picture", (1..=MAX_PICTURE).contains(&d.picture.len()), json!(crate::io::base64_encode(&d.picture)));
    m.extend(state(c));
    m
}

/// What a control of its kind has besides.
fn state(c: &ControlView) -> Map<String, Json> {
    let (d, s) = (&c.control, &c.shown);
    let v = match d.kind {
        ControlKind::Label => json!({"align": d.align, "wordWrap": d.word_wrap}),
        ControlKind::TextBox => json!({
            "text": s.text, "caret": [s.sel.0, s.sel.1], "multiLine": d.multi_line, "password": d.password, "maxLength": d.max_length, "align": d.align,
        }),
        ControlKind::ComboBox => json!({
            "text": s.text, "caret": [s.sel.0, s.sel.1], "index": s.index, "rows": s.rows.get(..MAX_ROWS).unwrap_or(&s.rows),
            "dropList": d.drop_list, "maxLength": d.max_length, "columns": d.column_count, "columnWidths": c.column_widths, "textColumn": d.text_column,
        }),
        ControlKind::ListBox => json!({
            "index": s.index, "picked": s.picked, "rows": s.rows.get(..MAX_ROWS).unwrap_or(&s.rows),
            "multiSelect": d.multi_select, "columns": d.column_count, "columnWidths": c.column_widths,
        }),
        ControlKind::CheckBox | ControlKind::OptionButton | ControlKind::ToggleButton => json!({"value": s.on, "group": d.group}),
        ControlKind::CommandButton => json!({"default": d.default, "cancel": d.cancel}),
        ControlKind::ScrollBar | ControlKind::SpinButton => {
            json!({"value": s.number, "min": d.min, "max": d.max, "smallChange": d.small_change, "largeChange": d.large_change})
        }
        ControlKind::MultiPage | ControlKind::Page => json!({"value": s.number}),
        ControlKind::TabStrip => json!({"value": s.number, "tabs": d.tabs}),
        ControlKind::Form | ControlKind::Frame | ControlKind::Image | ControlKind::Other => json!({}),
    };
    match v {
        Json::Object(m) => m,
        _ => Map::new(),
    }
}

fn whole(v: &Json) -> Option<i32> {
    v.as_i64().and_then(|n| i32::try_from(n).ok())
}

/// One thing done, and whether `control` (as the question has it) takes it.
fn action(a: &Json, control: impl Fn(&str) -> Option<Json>) -> Result<FormAction, String> {
    if a["close"] == true {
        return Ok(FormAction::Close);
    }
    let words = ["set", "focus", "click", "dblclick", "spin", "keydown", "keyup", "keypress"];
    let (word, name) = words
        .iter()
        .find_map(|w| Some((*w, a.get(*w)?.as_str()?.to_string())))
        .ok_or("each action is {close: true} or one of set, focus, click, dblclick, spin, keydown, keyup, keypress with the name of a control")?;
    let c = control(&name).ok_or_else(|| format!("the form has no control {name}"))?;
    if c["usable"] == false {
        return Err(format!("{name} can't be used now: it is hidden or disabled"));
    }
    let key = |what: &str| whole(&a[what]).ok_or_else(|| format!("{word}: missing `{what}`"));
    Ok(match word {
        "set" => {
            FormAction::Set(name.clone(), input(&c, a.get("value").unwrap_or(&Json::Null)).ok_or_else(|| format!("{name} doesn't take that value"))?)
        }
        "focus" => FormAction::Focus(name),
        "click" => FormAction::Click(name),
        "dblclick" => FormAction::DoubleClick(name),
        "spin" => FormAction::Spin(name, a["up"].as_bool().ok_or("spin: missing `up`")?),
        "keydown" => FormAction::KeyDown(name, key("key")?, whole(&a["shift"]).unwrap_or(0)),
        "keyup" => FormAction::KeyUp(name, key("key")?, whole(&a["shift"]).unwrap_or(0)),
        _ => {
            let mut chars = a["key"].as_str().unwrap_or_default().chars();
            let (Some(ch), None) = (chars.next(), chars.next()) else { return Err("keypress: `key` is one character".into()) };
            FormAction::KeyPress(name, ch, (whole(&a["at"][0]).unwrap_or(0), whole(&a["at"][1]).unwrap_or(0)))
        }
    })
}

/// `value` as the control `c` takes it.
fn input(c: &Json, value: &Json) -> Option<Input> {
    let rows = || c["rows"].as_array().map_or(0, Vec::len);
    let row = |v: &Json| whole(v).filter(|n| *n >= -1 && usize::try_from(*n).map_or(true, |n| n < rows()));
    match c["type"].as_str()? {
        "TextBox" => value.as_str().filter(|t| t.chars().count() <= MAX_TEXT).map(|t| Input::Text(t.into())),
        "ComboBox" => match value {
            Json::String(t) => {
                let column = usize::try_from(c["textColumn"].as_i64().unwrap_or(1).max(1) - 1).unwrap_or(0);
                let listed = || c["rows"].as_array().into_iter().flatten().any(|r| r[column] == **t);
                let fits = t.chars().count() <= MAX_TEXT && (c["dropList"] != true || t.is_empty() || listed());
                fits.then(|| Input::Text(t.clone()))
            }
            n => row(n).map(Input::Number),
        },
        "ListBox" => match value {
            Json::Array(list) if c["multiSelect"] != 0 => {
                list.iter().map(|v| row(v).filter(|n| *n >= 0)).collect::<Option<Vec<i32>>>().map(Input::Rows)
            }
            n => row(n).map(Input::Number),
        },
        "CheckBox" | "OptionButton" | "ToggleButton" => value.as_bool().map(Input::Flag),
        "ScrollBar" | "SpinButton" => {
            let (a, b) = (whole(&c["min"])?, whole(&c["max"])?);
            whole(value).filter(|n| (a.min(b)..=a.max(b)).contains(n)).map(Input::Number)
        }
        "MultiPage" | "TabStrip" => whole(value).filter(|n| *n >= 0).map(Input::Number),
        _ => None,
    }
}

/// The actions of an answer, or what is wrong with it.
pub(super) fn actions(question: &Json, answer: &Json) -> Result<Vec<FormAction>, String> {
    let one = std::slice::from_ref(answer);
    let list = match answer {
        Json::Array(list) => list.as_slice(),
        Json::Object(_) => one,
        _ => {
            return Err(
                "answer with an action, or a list of them: {set: \"TextBox1\", value: \"x\"}, {click: \"CommandButton1\"}, {close: true}…".into()
            );
        }
    };
    if list.is_empty() || list.len() > MAX_ACTIONS {
        return Err(format!("answer with 1 to {MAX_ACTIONS} actions"));
    }
    let find = |name: &str| {
        let same = |c: &&Json| c["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(name));
        let found = question["controls"].as_array().into_iter().flatten().find(same).cloned();
        found.or_else(|| name.eq_ignore_ascii_case("UserForm").then(|| json!({"type": "UserForm"})))
    };
    list.iter().map(|a| action(a, find)).collect()
}

#[cfg(test)]
mod tests {
    use celdas_vba::forms::{Control, Shown};

    use super::*;

    fn shown(c: Control) -> ControlView {
        ControlView { control: c, parent: Some(0), shown: Shown::default(), column_widths: Vec::new(), usable: true, events: Vec::new() }
    }

    #[test]
    fn an_answer_only_does_what_the_form_takes() {
        let mut combo = shown(Control { drop_list: true, ..Control::new(ControlKind::ComboBox, "Pick") });
        combo.shown.rows = vec![vec!["a".into()], vec!["b".into()]];
        let mut off = shown(Control::new(ControlKind::CommandButton, "Off"));
        off.usable = false;
        let form = shown(Control { caption: "Title".into(), ..Control::new(ControlKind::Form, "F") });
        let view = FormView { name: "F".into(), controls: vec![form, combo, off], focus: Some(1) };
        let q = question(&view);
        assert_eq!((&q["kind"], &q["caption"], &q["focus"]), (&json!("form"), &json!("Title"), &json!("Pick")));
        let ok = |a: Json| actions(&q, &a);
        assert_eq!(ok(json!({"set": "pick", "value": 1})), Ok(vec![FormAction::Set("pick".into(), Input::Number(1))]));
        assert_eq!(ok(json!([{"set": "Pick", "value": "b"}, {"close": true}])).map(|l| l.len()), Ok(2));
        for bad in [
            json!(null),
            json!([]),
            json!("ok"),
            json!({"set": "Pick", "value": 2}),
            json!({"set": "Pick", "value": "c"}),
            json!({"set": "Pick", "value": true}),
            json!({"click": "Off"}),
            json!({"click": "Nobody"}),
            json!({"keypress": "Pick", "key": "ab"}),
            json!({"jump": "Pick"}),
        ] {
            assert!(ok(bad.clone()).is_err(), "{bad}");
        }
    }
}
