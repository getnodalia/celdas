// SPDX-License-Identifier: MIT OR Apache-2.0
//! The controls of a form while a macro uses it: what each one shows, holds and lets change.
//! Nothing here runs code; what a change sets off is said by its [`Effect`].

use std::collections::BTreeMap;

use super::design::{Control, ControlKind, Design};
use crate::host::CallArg;
use crate::value::{Result, VArray, Value, VbError};

/// Most cells the lists of a form may hold, and most columns.
const MAX_CELLS: usize = 2_000_000;
const MAX_COLUMNS: usize = 256;
/// Most controls a form may have.
pub(crate) const MAX_CONTROLS: usize = 10_000;

/// What a form's window adds to the room for its controls, in points.
const BORDER: (f64, f64) = (12.0, 29.25);

/// The events a change sets off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Effect {
    Nothing,
    Change,
    /// Change, and Click after it.
    Click,
}

/// What a person puts in a control.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Text(String),
    Flag(bool),
    /// The row of a list (-1 for none), the place of a bar or a tab.
    Number(i32),
    /// The rows of a list where several can be picked.
    Rows(Vec<i32>),
}

/// A control of a form that is loaded.
#[derive(Clone, Debug)]
pub(crate) struct Widget {
    pub(crate) d: Control,
    /// What a text or combo box shows.
    text: String,
    /// A check box, an option or a toggle button; `None` is Null.
    on: Option<bool>,
    /// The place of a bar, a tab or a page.
    number: i32,
    rows: Vec<Vec<Value>>,
    index: i32,
    selected: Vec<bool>,
    /// The caret and how much is selected, in characters.
    pub(crate) sel: (i32, i32),
    /// Properties that are kept and change nothing here.
    kept: BTreeMap<String, Value>,
    pub(crate) removed: bool,
    /// What it held when the focus came to it.
    entered: Option<Value>,
}

fn invalid(name: &str) -> VbError {
    VbError::new(380, format!("Could not set the {} property. Invalid property value.", proper(name)))
}

fn bad_index(name: &str) -> VbError {
    VbError::new(381, format!("Could not get the {} property. Invalid property array index.", proper(name)))
}

fn proper(name: &str) -> &str {
    match name {
        "value" => "Value",
        "listindex" => "ListIndex",
        "list" => "List",
        "column" => "Column",
        "selected" => "Selected",
        "rowsource" => "RowSource",
        other => other,
    }
}

fn long(n: usize) -> Value {
    Value::Long(i32::try_from(n).unwrap_or(i32::MAX))
}

/// The arguments given by position, as whole numbers.
fn numbers(args: &[CallArg]) -> Result<Vec<i32>> {
    args.iter().filter(|a| !matches!(a.value, Value::Missing)).map(|a| a.value.to_i32()).collect()
}

/// What a property that changes nothing here is until a macro sets it.
fn kept_default(name: &str) -> Option<Value> {
    Some(match name {
        "borderstyle" | "specialeffect" | "mousepointer" | "helpcontextid" | "scrollbars" | "scrollheight" | "scrollwidth" | "scrollleft"
        | "scrolltop" | "cycle" | "liststyle" | "matchentry" | "showdropbuttonwhen" | "dragbehavior" | "imemode" | "tabstyle" | "tabfixedwidth"
        | "tabfixedheight" | "tabfixedwith" | "topindex" | "curline" | "curx" | "taborientation" | "whatsthishelpid" | "drawbuffer"
        | "picturealignment" | "picturesizemode" | "transitioneffect" | "transitionperiod" | "alignment" => Value::Long(0),
        "startupposition" | "backstyle" | "dropbuttonstyle" | "keepscrollbarsvisible" | "enterfieldbehavior" | "groupcount" => Value::Long(1),
        "autosize" | "matchrequired" | "columnheads" | "enterkeybehavior" | "tabkeybehavior" | "autotab" | "triplestate" | "picturetiling"
        | "righttoleft" | "whatsthisbutton" | "whatsthishelp" | "showmodal" => Value::Bool(false),
        "autowordselect" | "hideselection" | "integralheight" | "selectionmargin" | "takefocusonclick" | "multirow" | "proportionalthumb" => {
            Value::Bool(true)
        }
        "bordercolor" => Value::Long(-2_147_483_642),
        "listrows" => Value::Long(8),
        "zoom" => Value::Long(100),
        "orientation" => Value::Long(-1),
        "delay" => Value::Long(50),
        "columnwidths" | "listwidth" => Value::str(""),
        "picture" | "mouseicon" => Value::nothing(),
        _ => return None,
    })
}

fn color(v: &Value) -> Result<u32> {
    v.to_i32().map(i32::cast_unsigned)
}

impl Widget {
    pub(crate) fn new(d: Control) -> Widget {
        let mut w = Widget {
            text: String::new(),
            on: Some(false),
            number: 0,
            rows: Vec::new(),
            index: -1,
            selected: Vec::new(),
            sel: (0, 0),
            kept: BTreeMap::new(),
            removed: false,
            entered: None,
            d,
        };
        let value = std::mem::take(&mut w.d.value);
        if w.is_check() {
            w.on = match value.trim() {
                "" | "0" | "False" => Some(false),
                "1" | "-1" | "True" => Some(true),
                _ => None,
            };
        } else if w.is_number() {
            w.number = value.trim().parse().unwrap_or(0);
        } else if matches!(w.d.kind, ControlKind::TextBox | ControlKind::ComboBox) {
            w.text = value;
        }
        w
    }

    fn is_check(&self) -> bool {
        matches!(self.d.kind, ControlKind::CheckBox | ControlKind::OptionButton | ControlKind::ToggleButton)
    }

    fn is_number(&self) -> bool {
        matches!(self.d.kind, ControlKind::ScrollBar | ControlKind::SpinButton | ControlKind::MultiPage | ControlKind::TabStrip)
    }

    pub(crate) fn is_list(&self) -> bool {
        matches!(self.d.kind, ControlKind::ListBox | ControlKind::ComboBox)
    }

    /// Whether the keyboard can go to it.
    pub(crate) fn takes_focus(&self) -> bool {
        self.d.enabled && !matches!(self.d.kind, ControlKind::Label | ControlKind::Image | ControlKind::Page | ControlKind::Form | ControlKind::Frame)
    }

    /// What the control shows, for a person.
    pub(crate) fn shown(&self) -> Shown {
        let rows = self.rows.iter().map(|r| r.iter().map(|v| v.to_text().unwrap_or_default()).collect()).collect();
        let picked = (0i32..).zip(&self.selected).filter(|(_, on)| **on).map(|(i, _)| i).collect();
        Shown { text: self.text.clone(), on: self.on, number: self.number, rows, index: self.index, picked, sel: self.sel }
    }

    /// The property a control has under its own name.
    pub(crate) fn default_member(&self) -> &'static str {
        match self.d.kind {
            ControlKind::Label => "caption",
            ControlKind::Image => "picture",
            ControlKind::Frame | ControlKind::Page | ControlKind::Form => "controls",
            _ => "value",
        }
    }

    // ---- values ----

    fn cell(&self, row: i32, column: i32) -> Value {
        let at = |i: i32| usize::try_from(i).ok();
        at(row).and_then(|r| self.rows.get(r)).and_then(|r| r.get(at(column)?)).cloned().unwrap_or(Value::Null)
    }

    /// The part of the row picked that column `n` (from 1; 0 for the number of the row) is.
    fn of_row(&self, row: i32, n: i32) -> Value {
        if n == 0 { Value::Long(row) } else { self.cell(row, n.max(1) - 1) }
    }

    pub(crate) fn value(&self) -> Result<Value> {
        Ok(match self.d.kind {
            ControlKind::TextBox => Value::str(&self.text),
            ControlKind::ComboBox if self.index >= 0 => self.of_row(self.index, self.d.bound_column),
            ControlKind::ComboBox => Value::str(&self.text),
            ControlKind::ListBox if self.d.multi_select != 0 || self.index < 0 => Value::Null,
            ControlKind::ListBox => self.of_row(self.index, self.d.bound_column),
            ControlKind::CommandButton => Value::Bool(false),
            _ if self.is_check() => self.on.map_or(Value::Null, Value::Bool),
            _ if self.is_number() => Value::Long(self.number),
            _ => return Err(VbError::no_member("value")),
        })
    }

    fn row_text(&self, row: i32) -> String {
        let n = if self.d.text_column < 0 { 1 } else { self.d.text_column };
        self.of_row(row, n).to_text().unwrap_or_default()
    }

    fn position(&self, column: i32, v: &Value) -> Option<i32> {
        let want = v.to_text().ok()?;
        let n = i32::try_from(self.rows.len()).ok()?;
        (0..n).find(|r| self.of_row(*r, column).to_text().is_ok_and(|t| t == want))
    }

    fn put_text(&mut self, text: &str) {
        self.text = text.to_string();
        let end = i32::try_from(self.text.chars().count()).unwrap_or(i32::MAX);
        self.sel = (end, 0);
    }

    pub(crate) fn set_value(&mut self, v: &Value) -> Result<Effect> {
        match self.d.kind {
            ControlKind::TextBox | ControlKind::ComboBox => {
                let text = if matches!(v, Value::Null) { String::new() } else { v.to_text()? };
                let column = self.d.bound_column;
                self.type_text(&text, column, "value")
            }
            ControlKind::ListBox => match v {
                Value::Null | Value::Empty => self.set_index(-1),
                v => self.set_index(self.position(self.d.bound_column, v).ok_or_else(|| invalid("value"))?),
            },
            ControlKind::CommandButton => Ok(if v.to_bool()? { Effect::Click } else { Effect::Nothing }),
            _ if self.is_check() => {
                let on = if matches!(v, Value::Null) { None } else { Some(v.to_bool()?) };
                let same = std::mem::replace(&mut self.on, on) == on;
                Ok(if same { Effect::Nothing } else { Effect::Click })
            }
            _ if self.is_number() => self.set_number(v.to_i32()?),
            _ => Err(VbError::no_member("value")),
        }
    }

    /// Writes `text` in a text or combo box; the row whose `column` says so is picked.
    fn type_text(&mut self, text: &str, column: i32, name: &str) -> Result<Effect> {
        if self.d.kind == ControlKind::ComboBox {
            let row = if text.is_empty() { None } else { self.position(column, &Value::str(text)) };
            if let Some(row) = row {
                return self.set_index(row);
            }
            if self.d.drop_list && !text.is_empty() {
                return Err(invalid(name));
            }
            self.index = -1;
        }
        let same = self.text == text;
        self.put_text(text);
        Ok(if same { Effect::Nothing } else { Effect::Change })
    }

    fn set_number(&mut self, n: i32) -> Result<Effect> {
        let ok = match self.d.kind {
            // A bar may go down from its Min to its Max.
            ControlKind::ScrollBar | ControlKind::SpinButton => (self.d.min.min(self.d.max)..=self.d.max.max(self.d.min)).contains(&n),
            _ => n >= 0 && usize::try_from(n).is_ok_and(|n| n < self.d.tabs.len()),
        };
        if !ok {
            return Err(invalid("value"));
        }
        let same = std::mem::replace(&mut self.number, n) == n;
        Ok(if same { Effect::Nothing } else { Effect::Change })
    }

    fn set_index(&mut self, i: i32) -> Result<Effect> {
        if i < -1 || usize::try_from(i).is_ok_and(|i| i >= self.rows.len()) {
            return Err(invalid("listindex"));
        }
        let same = std::mem::replace(&mut self.index, i) == i;
        if self.d.kind == ControlKind::ComboBox {
            let text = if i < 0 { String::new() } else { self.row_text(i) };
            self.put_text(&text);
        } else if self.d.multi_select == 0 {
            for (k, on) in (0i32..).zip(self.selected.iter_mut()) {
                *on = k == i;
            }
        }
        Ok(match (same, i) {
            (true, _) => Effect::Nothing,
            (false, -1) => Effect::Change,
            (false, _) => Effect::Click,
        })
    }

    /// Takes what a person put in it; what doesn't fit changes nothing.
    pub(crate) fn take(&mut self, input: &Input) -> Effect {
        let done = match (input, self.d.kind) {
            (Input::Text(t), ControlKind::TextBox | ControlKind::ComboBox) => {
                let most = usize::try_from(self.d.max_length).ok().filter(|n| *n > 0);
                let t: String = t.chars().take(most.unwrap_or(usize::MAX)).collect();
                self.type_text(&t, if self.d.text_column < 0 { 1 } else { self.d.text_column }, "text")
            }
            (Input::Flag(on), _) if self.is_check() => self.set_value(&Value::Bool(*on)),
            (Input::Number(n), ControlKind::ListBox | ControlKind::ComboBox) => {
                if self.d.kind == ControlKind::ListBox && self.d.multi_select != 0 {
                    return self.take(&Input::Rows(vec![*n]));
                }
                self.set_index(*n)
            }
            (Input::Number(n), _) if self.is_number() => self.set_number(*n),
            (Input::Rows(rows), ControlKind::ListBox) if self.d.multi_select != 0 => {
                let mut same = true;
                for (k, on) in (0i32..).zip(self.selected.iter_mut()) {
                    let now = rows.contains(&k);
                    same &= std::mem::replace(on, now) == now;
                }
                self.index = rows.last().copied().filter(|r| usize::try_from(*r).is_ok_and(|r| r < self.rows.len())).unwrap_or(self.index);
                Ok(if same { Effect::Nothing } else { Effect::Change })
            }
            _ => Ok(Effect::Nothing),
        };
        done.unwrap_or(Effect::Nothing)
    }

    /// Whether what it holds changed since the focus came to it.
    pub(crate) fn changed_since_entered(&self) -> bool {
        self.entered.is_some() && self.entered != self.value().ok()
    }

    /// Takes what it holds as what the focus found.
    pub(crate) fn enter(&mut self) {
        self.entered = self.value().ok();
    }

    // ---- lists ----

    pub(crate) fn set_rows(&mut self, rows: Vec<Vec<Value>>) {
        self.selected = vec![false; rows.len()];
        self.rows = rows;
        self.index = -1;
    }

    /// The rows of an array: each element, or each row of a table.
    pub(crate) fn rows_of(a: &VArray, across: bool) -> Result<Vec<Vec<Value>>> {
        if a.data.len() > MAX_CELLS {
            return Err(VbError::new(7, "Out of memory"));
        }
        let span = |b: &(i32, i32)| b.0..=b.1;
        match a.bounds.as_slice() {
            [_] => Ok(a.data.iter().map(|v| vec![v.clone()]).collect()),
            [r, c] if across => span(c).map(|c| span(r).map(|r| a.get(&[r, c])).collect()).collect(),
            [r, c] => span(r).map(|r| span(c).map(|c| a.get(&[r, c])).collect()).collect(),
            _ => Err(invalid("list")),
        }
    }

    fn table(&self, across: bool) -> Result<Value> {
        let columns = self.rows.iter().map(Vec::len).max().unwrap_or(0).max(usize::try_from(self.d.column_count).unwrap_or(1)).max(1);
        if self.rows.is_empty() {
            return Ok(Value::Null);
        }
        let end = |n: usize| i32::try_from(n).unwrap_or(i32::MAX).saturating_sub(1);
        let (rows, columns) = (end(self.rows.len()), end(columns.min(MAX_COLUMNS)));
        let mut a = VArray::new(if across { vec![(0, columns), (0, rows)] } else { vec![(0, rows), (0, columns)] }, Value::Null)?;
        for (r, row) in (0i32..).zip(&self.rows) {
            for (c, v) in (0..=columns).zip(row) {
                a.set(&if across { [c, r] } else { [r, c] }, v.clone())?;
            }
        }
        Ok(Value::array(a))
    }

    fn put_cell(&mut self, row: i32, column: i32, v: Value) -> Result<()> {
        let column = usize::try_from(column).ok().filter(|c| *c < MAX_COLUMNS).ok_or_else(|| bad_index("list"))?;
        let r = usize::try_from(row).ok().and_then(|r| self.rows.get_mut(r)).ok_or_else(|| bad_index("list"))?;
        if r.len() <= column {
            r.resize(column + 1, Value::Null);
        }
        if let Some(cell) = r.get_mut(column) {
            *cell = v;
        }
        if self.d.kind == ControlKind::ComboBox && row == self.index {
            self.text = self.row_text(row);
        }
        Ok(())
    }

    fn add_item(&mut self, args: &[CallArg]) -> Result<()> {
        if !self.d.row_source.is_empty() {
            return Err(VbError::new(70, "Permission denied"));
        }
        let text = match crate::host::arg(args, 0, "pvargitem") {
            Some(v) => Value::string(v.to_text()?),
            None => Value::str(""),
        };
        let n = self.rows.len();
        let at = match crate::host::arg(args, 1, "pvargindex") {
            Some(i) => usize::try_from(i.to_i32()?).ok().filter(|i| *i <= n).ok_or_else(VbError::invalid_call)?,
            None => n,
        };
        if n >= MAX_CELLS {
            return Err(VbError::new(7, "Out of memory"));
        }
        self.rows.insert(at, vec![text]);
        self.selected.insert(at, false);
        if usize::try_from(self.index).is_ok_and(|i| at <= i) {
            self.index += 1;
        }
        Ok(())
    }

    fn remove_item(&mut self, args: &[CallArg]) -> Result<()> {
        if !self.d.row_source.is_empty() {
            return Err(VbError::new(70, "Permission denied"));
        }
        let i = args.first().ok_or_else(VbError::invalid_call)?.value.to_i32()?;
        let at = usize::try_from(i).ok().filter(|i| *i < self.rows.len()).ok_or_else(VbError::invalid_call)?;
        self.rows.remove(at);
        self.selected.remove(at);
        if self.index == i {
            self.index = -1;
            self.text.clear();
        } else if self.index > i {
            self.index -= 1;
        }
        Ok(())
    }

    /// `List(row, column)` or, `across`, `Column(column, row)`.
    fn list_at(&self, args: &[CallArg], across: bool) -> Result<Value> {
        let n = numbers(args)?;
        let (row, column) = match (n.as_slice(), across) {
            ([], _) => return self.table(across),
            ([r], false) => (*r, 0),
            ([r, c, ..], false) | ([c, r, ..], true) => (*r, *c),
            ([c], true) => (self.index, *c),
        };
        if usize::try_from(row).ok().is_none_or(|r| r >= self.rows.len()) {
            return if across && row == -1 { Ok(Value::Null) } else { Err(bad_index(if across { "column" } else { "list" })) };
        }
        Ok(self.cell(row, column))
    }

    fn put_list(&mut self, args: &[CallArg], across: bool, v: Value) -> Result<()> {
        let n = numbers(args)?;
        match (n.as_slice(), across) {
            ([], _) => {
                let rows = match &v {
                    Value::Array(a) => Widget::rows_of(&a.borrow(), across)?,
                    _ => return Err(invalid(if across { "column" } else { "list" })),
                };
                self.set_rows(rows);
                Ok(())
            }
            ([r], false) => self.put_cell(*r, 0, v),
            ([r, c, ..], false) | ([c, r, ..], true) => self.put_cell(*r, *c, v),
            ([c], true) => self.put_cell(self.index, *c, v),
        }
    }

    fn selected_at(&self, args: &[CallArg]) -> Result<usize> {
        let i = numbers(args)?.first().copied().ok_or_else(VbError::invalid_call)?;
        usize::try_from(i).ok().filter(|i| *i < self.rows.len()).ok_or_else(|| bad_index("selected"))
    }

    fn get_list(&mut self, name: &str, args: &[CallArg]) -> Result<Option<Value>> {
        Ok(Some(match name {
            "additem" => self.add_item(args).map(|()| Value::Empty)?,
            "removeitem" => self.remove_item(args).map(|()| Value::Empty)?,
            "clear" => {
                if !self.d.row_source.is_empty() {
                    return Err(VbError::new(-2_147_467_259, "Unspecified error"));
                }
                self.set_rows(Vec::new());
                self.text.clear();
                Value::Empty
            }
            "listcount" => long(self.rows.len()),
            "listindex" => Value::Long(self.index),
            "list" => self.list_at(args, false)?,
            "column" => self.list_at(args, true)?,
            "selected" => {
                let i = self.selected_at(args)?;
                Value::Bool(self.selected.get(i).copied().unwrap_or(false))
            }
            "columncount" => Value::Long(self.d.column_count),
            "boundcolumn" => Value::Long(self.d.bound_column),
            "textcolumn" => Value::Long(self.d.text_column),
            "multiselect" => Value::Long(self.d.multi_select),
            "rowsource" => Value::str(&self.d.row_source),
            "style" => Value::Long(if self.d.drop_list { 2 } else { 0 }),
            "matchfound" => Value::Bool(self.index >= 0),
            "dropdown" => Value::Empty,
            _ => return Ok(None),
        }))
    }

    fn set_list(&mut self, name: &str, args: &[CallArg], v: &Value) -> Result<Option<Effect>> {
        match name {
            "listindex" => return self.set_index(v.to_i32()?).map(Some),
            "list" => self.put_list(args, false, v.clone())?,
            "column" => self.put_list(args, true, v.clone())?,
            "selected" => {
                let (i, on) = (self.selected_at(args)?, v.to_bool()?);
                if self.d.multi_select == 0 {
                    return self.set_index(if on { i32::try_from(i).unwrap_or(-1) } else { -1 }).map(Some);
                }
                let was = self.selected.get_mut(i).map(|s| std::mem::replace(s, on));
                return Ok(Some(if was == Some(on) { Effect::Nothing } else { Effect::Change }));
            }
            "columncount" => self.d.column_count = v.to_i32()?.max(-1),
            "boundcolumn" => self.d.bound_column = v.to_i32()?.max(0),
            "textcolumn" => self.d.text_column = v.to_i32()?.max(-1),
            "multiselect" => self.d.multi_select = v.to_i32()?.clamp(0, 2),
            "style" => self.d.drop_list = v.to_i32()? == 2,
            _ => return Ok(None),
        }
        Ok(Some(Effect::Nothing))
    }

    // ---- text ----

    fn selection(&self) -> (usize, usize) {
        let n = self.text.chars().count();
        let from = usize::try_from(self.sel.0).unwrap_or(0).min(n);
        (from, usize::try_from(self.sel.1).unwrap_or(0).min(n - from))
    }

    /// Writes `new` over the characters selected.
    pub(crate) fn replace_selection(&mut self, new: &str) -> Effect {
        let (from, n) = self.selection();
        let mut text: String = self.text.chars().take(from).collect();
        text.push_str(new);
        text.extend(self.text.chars().skip(from + n));
        let end = from + new.chars().count();
        let done = self.take(&Input::Text(text));
        self.sel = (i32::try_from(end).unwrap_or(i32::MAX), 0);
        done
    }

    fn get_text(&self, name: &str) -> Option<Value> {
        let (from, n) = self.selection();
        Some(match name {
            "text" => Value::str(&self.text),
            "textlength" => long(self.text.chars().count()),
            "linecount" => long(self.text.split('\n').count()),
            "selstart" => long(from),
            "sellength" => long(n),
            "seltext" => Value::string(self.text.chars().skip(from).take(n).collect()),
            "maxlength" => Value::Long(self.d.max_length),
            "passwordchar" => Value::string(self.d.password.map(String::from).unwrap_or_default()),
            "multiline" => Value::Bool(self.d.multi_line),
            "cut" | "copy" | "paste" => Value::Empty,
            _ => return None,
        })
    }

    fn set_text(&mut self, name: &str, v: &Value) -> Result<Option<Effect>> {
        match name {
            "text" => {
                let column = if self.d.text_column < 0 { 1 } else { self.d.text_column };
                return self.type_text(&v.to_text()?, column, "text").map(Some);
            }
            "selstart" => self.sel = (v.to_i32()?.max(0), 0),
            "sellength" => self.sel.1 = v.to_i32()?.max(0),
            "seltext" => return Ok(Some(self.replace_selection(&v.to_text()?))),
            "maxlength" => self.d.max_length = v.to_i32()?.max(0),
            "passwordchar" => self.d.password = v.to_text()?.chars().next(),
            "multiline" => self.d.multi_line = v.to_bool()?,
            _ => return Ok(None),
        }
        Ok(Some(Effect::Nothing))
    }

    // ---- what every control has ----

    fn get_common(&self, name: &str) -> Option<Value> {
        let d = &self.d;
        let inside = d.kind == ControlKind::Form;
        // An `OLE_COLOR`, or the system's colour for this kind of control.
        let ink = |c: Option<u32>, system: u32| Value::Long(c.unwrap_or(0x8000_0000 | system).cast_signed());
        let field = matches!(d.kind, ControlKind::TextBox | ControlKind::ComboBox | ControlKind::ListBox);
        Some(match name {
            "name" => Value::str(&d.name),
            "tag" => Value::str(&d.tag),
            "caption" if !field => Value::str(&d.caption),
            "left" => Value::Single(d.left as f32),
            "top" => Value::Single(d.top as f32),
            "width" => Value::Single((d.width + if inside { BORDER.0 } else { 0.0 }) as f32),
            "height" => Value::Single((d.height + if inside { BORDER.1 } else { 0.0 }) as f32),
            "insidewidth" => Value::Single(d.width as f32),
            "insideheight" => Value::Single(d.height as f32),
            "visible" => Value::Bool(d.visible),
            "enabled" => Value::Bool(d.enabled),
            "locked" => Value::Bool(d.locked),
            "controltiptext" => Value::str(&d.tip),
            "controlsource" => Value::str(&d.control_source),
            "tabindex" => Value::Long(d.tab_index),
            "tabstop" => Value::Bool(d.tab_stop),
            "groupname" => Value::str(&d.group),
            "default" => Value::Bool(d.default),
            "cancel" => Value::Bool(d.cancel),
            "accelerator" => Value::string(d.accelerator.map(String::from).unwrap_or_default()),
            "wordwrap" => Value::Bool(d.word_wrap),
            "textalign" => Value::Long(d.align),
            "backcolor" => ink(d.back_color, if field { 0x05 } else { 0x0F }),
            "forecolor" => ink(d.fore_color, if field { 0x08 } else { 0x12 }),
            "min" => Value::Long(d.min),
            "max" => Value::Long(d.max),
            "smallchange" => Value::Long(d.small_change),
            "largechange" => Value::Long(d.large_change),
            _ => return self.font(name.strip_prefix("font").filter(|n| !n.is_empty())?),
        })
    }

    fn set_common(&mut self, name: &str, v: &Value) -> Result<Option<Effect>> {
        let inside = self.d.kind == ControlKind::Form;
        let d = &mut self.d;
        match name {
            "tag" => d.tag = v.to_text()?,
            "caption" => d.caption = v.to_text()?,
            "left" => d.left = v.to_f64()?,
            "top" => d.top = v.to_f64()?,
            "width" => d.width = (v.to_f64()? - if inside { BORDER.0 } else { 0.0 }).clamp(0.0, 1e5),
            "height" => d.height = (v.to_f64()? - if inside { BORDER.1 } else { 0.0 }).clamp(0.0, 1e5),
            "visible" => d.visible = v.to_bool()?,
            "enabled" => d.enabled = v.to_bool()?,
            "locked" => d.locked = v.to_bool()?,
            "controltiptext" => d.tip = v.to_text()?,
            "tabindex" => d.tab_index = v.to_i32()?,
            "tabstop" => d.tab_stop = v.to_bool()?,
            "groupname" => d.group = v.to_text()?,
            "default" => d.default = v.to_bool()?,
            "cancel" => d.cancel = v.to_bool()?,
            "accelerator" => d.accelerator = v.to_text()?.chars().next(),
            "wordwrap" => d.word_wrap = v.to_bool()?,
            "textalign" => d.align = v.to_i32()?.clamp(1, 3),
            "backcolor" => d.back_color = Some(color(v)?),
            "forecolor" => d.fore_color = Some(color(v)?),
            "min" => return self.set_range(Some(v.to_i32()?), None).map(Some),
            "max" => return self.set_range(None, Some(v.to_i32()?)).map(Some),
            "smallchange" => d.small_change = v.to_i32()?,
            "largechange" => d.large_change = v.to_i32()?,
            _ => {
                let Some(name) = name.strip_prefix("font") else { return Ok(None) };
                return Ok(self.set_font(name, v)?.then_some(Effect::Nothing));
            }
        }
        Ok(Some(Effect::Nothing))
    }

    fn set_range(&mut self, min: Option<i32>, max: Option<i32>) -> Result<Effect> {
        (self.d.min, self.d.max) = (min.unwrap_or(self.d.min), max.unwrap_or(self.d.max));
        let (low, high) = (self.d.min.min(self.d.max), self.d.max.max(self.d.min));
        if self.is_number() { self.set_number(self.number.clamp(low, high)) } else { Ok(Effect::Nothing) }
    }

    pub(crate) fn font(&self, name: &str) -> Option<Value> {
        let f = &self.d.font;
        Some(match name {
            "name" | "" => Value::str(&f.name),
            "size" => Value::Single(f.size as f32),
            "bold" => Value::Bool(f.bold),
            "italic" => Value::Bool(f.italic),
            "underline" => Value::Bool(f.underline),
            "strikethrough" | "strikethru" => Value::Bool(f.strike),
            "weight" => Value::Long(if f.bold { 700 } else { 400 }),
            "charset" => Value::Long(0),
            _ => return None,
        })
    }

    pub(crate) fn set_font(&mut self, name: &str, v: &Value) -> Result<bool> {
        let f = &mut self.d.font;
        match name {
            "name" | "" => f.name = v.to_text()?,
            "size" => f.size = v.to_f64()?.clamp(1.0, 400.0),
            "bold" => f.bold = v.to_bool()?,
            "italic" => f.italic = v.to_bool()?,
            "underline" => f.underline = v.to_bool()?,
            "strikethrough" | "strikethru" => f.strike = v.to_bool()?,
            "weight" => f.bold = v.to_i32()? >= 600,
            "charset" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// A property, or a method that needs nothing but the control.
    pub(crate) fn get(&mut self, name: &str, args: &[CallArg]) -> Result<Value> {
        if name == "value" {
            return self.value();
        }
        if self.is_list()
            && let Some(v) = self.get_list(name, args)?
        {
            return Ok(v);
        }
        if matches!(self.d.kind, ControlKind::TextBox | ControlKind::ComboBox | ControlKind::ListBox)
            && let Some(v) = self.get_text(name)
        {
            return Ok(if name == "text" && self.d.kind == ControlKind::ListBox { Value::string(self.row_text(self.index)) } else { v });
        }
        match self.d.kind {
            ControlKind::MultiPage | ControlKind::Page if name == "index" => return Ok(Value::Long(self.number)),
            _ => {}
        }
        if let Some(v) = self.get_common(name) {
            return Ok(v);
        }
        self.kept.get(name).cloned().or_else(|| kept_default(name)).ok_or_else(|| VbError::no_member(name))
    }

    pub(crate) fn set(&mut self, name: &str, args: &[CallArg], v: &Value) -> Result<Effect> {
        if name == "value" {
            return self.set_value(v);
        }
        if self.is_list()
            && let Some(e) = self.set_list(name, args, v)?
        {
            return Ok(e);
        }
        if matches!(self.d.kind, ControlKind::TextBox | ControlKind::ComboBox)
            && let Some(e) = self.set_text(name, v)?
        {
            return Ok(e);
        }
        if let Some(e) = self.set_common(name, v)? {
            return Ok(e);
        }
        if kept_default(name).is_none() {
            return Err(VbError::no_member(name));
        }
        self.kept.insert(name.to_string(), v.clone());
        Ok(Effect::Nothing)
    }

    /// The columns' widths in points, as `ColumnWidths` gives them; -1 for one it leaves out.
    pub(crate) fn column_widths(&self) -> Vec<f64> {
        let text = self.kept.get("columnwidths").and_then(|v| v.to_text().ok()).unwrap_or_default();
        text.split(';').filter(|t| !t.trim().is_empty()).take(MAX_COLUMNS).map(width_of).collect()
    }
}

/// `1 in`, `2.5 cm`, `36 pt` or `36`, in points.
fn width_of(t: &str) -> f64 {
    let t = t.trim().to_lowercase();
    let cut = t.find(|c: char| c.is_alphabetic()).unwrap_or(t.len());
    let (n, unit) = t.split_at(cut);
    let per = match unit.trim() {
        "in" | "\"" => 72.0,
        "cm" => 72.0 / 2.54,
        _ => 1.0,
    };
    n.trim().replace(',', ".").parse::<f64>().map_or(-1.0, |n| n * per)
}

/// What a control shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub text: String,
    pub on: Option<bool>,
    pub number: i32,
    pub rows: Vec<Vec<String>>,
    pub index: i32,
    /// The rows picked, where several can be.
    pub picked: Vec<i32>,
    /// The caret and how many characters are selected.
    pub sel: (i32, i32),
}

/// A form and its controls while a macro uses them.
#[derive(Clone, Debug)]
pub(crate) struct FormState {
    /// The form itself first.
    pub(crate) widgets: Vec<Widget>,
    pub(crate) loaded: bool,
    pub(crate) visible: bool,
    pub(crate) modal: bool,
    pub(crate) focus: Option<usize>,
}

impl FormState {
    pub(crate) fn new(design: &Design) -> FormState {
        let mut widgets: Vec<Widget> = design.controls.iter().cloned().map(Widget::new).collect();
        for i in 0..widgets.len() {
            let pages: Vec<usize> =
                widgets.iter().enumerate().filter(|(_, w)| w.d.kind == ControlKind::Page && w.d.parent == Some(i)).map(|(at, _)| at).collect();
            // The strip a MultiPage keeps for itself says which page is on top.
            let strip = widgets.iter_mut().find(|w| w.d.kind == ControlKind::TabStrip && w.d.parent == Some(i) && w.d.name.is_empty());
            let top = strip.map(|w| {
                w.removed = true;
                w.number
            });
            if let Some(w) = widgets.get_mut(i).filter(|w| w.d.kind == ControlKind::MultiPage) {
                w.number = top.unwrap_or(0);
                w.d.tabs.resize(pages.len(), String::new());
            }
            for (n, at) in (0i32..).zip(pages) {
                if let Some(p) = widgets.get_mut(at) {
                    p.number = n;
                }
            }
        }
        FormState { widgets, loaded: false, visible: false, modal: false, focus: None }
    }

    pub(crate) fn at(&self, name: &str) -> Option<usize> {
        self.live().find(|(i, w)| *i > 0 && w.d.name.eq_ignore_ascii_case(name)).map(|(i, _)| i)
    }

    /// The controls that are there, with their places.
    pub(crate) fn live(&self) -> impl Iterator<Item = (usize, &Widget)> {
        self.widgets.iter().enumerate().filter(|(_, w)| !w.removed)
    }

    /// Whether `at` is inside the container `of`, however deep.
    fn inside(&self, at: usize, of: usize) -> bool {
        // A control comes after its container, so this ends.
        let mut at = self.widgets.get(at).and_then(|w| w.d.parent);
        while let Some(p) = at {
            if p == of {
                return true;
            }
            at = self.widgets.get(p).and_then(|w| w.d.parent).filter(|q| *q < p);
        }
        false
    }

    /// The controls in the container `of`: a form's and a frame's `Controls` go all the way down.
    pub(crate) fn controls_in(&self, of: usize) -> Vec<usize> {
        self.live().filter(|(i, _)| *i > 0 && self.inside(*i, of)).map(|(i, _)| i).collect()
    }

    pub(crate) fn pages_of(&self, of: usize) -> Vec<usize> {
        let mut pages: Vec<(i32, usize)> =
            self.live().filter(|(_, w)| w.d.kind == ControlKind::Page && w.d.parent == Some(of)).map(|(i, w)| (w.number, i)).collect();
        pages.sort_unstable();
        pages.into_iter().map(|(_, i)| i).collect()
    }

    /// Whether a person can use `at` now: it and what it is in are enabled and in sight.
    pub(crate) fn usable(&self, at: usize) -> bool {
        let mut next = Some(at);
        while let Some(i) = next {
            let Some(w) = self.widgets.get(i).filter(|w| !w.removed) else { return false };
            if !w.d.enabled || (i > 0 && !w.d.visible) {
                return false;
            }
            let parent = w.d.parent.filter(|p| *p < i);
            if w.d.kind == ControlKind::Page && parent.and_then(|p| self.widgets.get(p)).is_some_and(|m| m.number != w.number) {
                return false;
            }
            next = parent;
        }
        true
    }

    /// Where the focus begins: the first control in the order of Tab.
    pub(crate) fn first_stop(&self) -> Option<usize> {
        // Each container's own order counts inside it.
        let order = |mut i: usize| {
            let mut path = Vec::new();
            while let Some(w) = self.widgets.get(i).filter(|_| i > 0) {
                path.push((if w.d.kind == ControlKind::Page { w.number } else { w.d.tab_index }, i));
                i = w.d.parent.filter(|p| *p < i).unwrap_or(0);
            }
            path.reverse();
            path
        };
        self.live().filter(|(i, w)| w.takes_focus() && w.d.tab_stop && self.usable(*i)).map(|(i, _)| i).min_by_key(|i| order(*i))
    }

    /// The other options of the group of `at`.
    pub(crate) fn rivals(&self, at: usize) -> Vec<usize> {
        let Some(me) = self.widgets.get(at).filter(|w| w.d.kind == ControlKind::OptionButton) else { return Vec::new() };
        self.live()
            .filter(|(i, w)| {
                *i != at
                    && w.d.kind == ControlKind::OptionButton
                    && w.on != Some(false)
                    && w.d.group.eq_ignore_ascii_case(&me.d.group)
                    // A group with a name crosses the form; one without is its container's.
                    && (!me.d.group.is_empty() || w.d.parent == me.d.parent)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub(crate) fn is_on(&self, at: usize) -> bool {
        self.widgets.get(at).is_some_and(|w| w.on == Some(true))
    }
}
