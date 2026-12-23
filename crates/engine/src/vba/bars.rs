// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Application.CommandBars`: the buttons and menus macros add to the application.
//!
//! The menus Celdas has of its own ([`OWN`]) take buttons and can be turned off, but their own
//! entries are not listed: a macro sees only what macros put there. A bar a macro creates is a
//! toolbar, or a menu it opens with `ShowPopup`. Front ends draw what [`Session::vba_menu`] and
//! [`Session::vba_toolbars`] give, and run a button with `vba.trigger`.

use std::rc::Rc;

use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::app::{Item, item_arg};
use super::host::{ExcelHost, engine_err, same_name, text_arg};
use super::objects::{X, XObj};
use crate::{Session, UiRequest};

type Result<T> = std::result::Result<T, VbError>;

const MAX_BARS: usize = 200;
const MAX_CONTROLS: usize = 2_000;
/// Longest text of a button.
const MAX_TEXT: usize = 255;

const BUTTON: i32 = 1;
const POPUP: i32 = 10;
/// `msoBarPopup` and `msoBarTypePopup`.
const POPUP_POSITION: i32 = 5;
const POPUP_BAR: i32 = 2;

/// The application's own bars, as Excel names them.
const OWN: &[(&str, bool)] = &[
    ("Worksheet Menu Bar", false),
    ("Standard", false),
    ("Formatting", false),
    ("Cell", true),
    ("Row", true),
    ("Column", true),
    ("Ply", true),
    ("List Range Popup", true),
];

/// A bar a macro made, or one of [`OWN`] it changed.
#[derive(Clone, Debug)]
struct Bar {
    /// Whose it is: the macro of an open workbook.
    doc: u64,
    name: String,
    popup: bool,
    enabled: bool,
    visible: bool,
}

#[derive(Clone, Debug)]
struct Control {
    id: u32,
    doc: u64,
    /// Its bar, and the menu of that bar it is in.
    bar: String,
    parent: Option<u32>,
    kind: i32,
    caption: String,
    action: String,
    tag: String,
    parameter: String,
    tip: String,
    shortcut: String,
    face: i32,
    style: i32,
    state: i32,
    /// Its place among the entries of one of the application's menus, from 1.
    before: Option<u32>,
    group: bool,
    enabled: bool,
    visible: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Bars {
    bars: Vec<Bar>,
    controls: Vec<Control>,
    last: u32,
}

/// A button or a menu a macro added, for a front end to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: u32,
    /// Its text, without the `&` of its key.
    pub text: String,
    pub tip: String,
    pub shortcut: String,
    pub enabled: bool,
    /// Whether it is pressed in (`State = msoButtonDown`).
    pub pressed: bool,
    /// Whether a line goes before it.
    pub group: bool,
    /// Its place among the application's own entries, from 1; at the end without one.
    pub before: Option<u32>,
    /// What it holds, when it is a menu.
    pub items: Option<Vec<MenuItem>>,
}

/// A caption as it shows: `&` marks the letter of its key and `&&` is a `&`.
fn shown(caption: &str) -> String {
    let mut out = String::new();
    let mut chars = caption.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out.push(c);
        } else if chars.peek() == Some(&'&') {
            chars.next();
            out.push('&');
        }
    }
    out
}

impl Bars {
    pub(super) fn forget(&mut self, doc: u64) {
        self.bars.retain(|b| b.doc != doc);
        self.controls.retain(|c| c.doc != doc);
        // A menu that went takes what other macros put in it.
        self.drop_orphans();
    }

    fn drop_orphans(&mut self) {
        loop {
            let ids: std::collections::HashSet<u32> = self.controls.iter().map(|c| c.id).collect();
            let before = self.controls.len();
            let bars = &self.bars;
            self.controls
                .retain(|c| c.parent.is_none_or(|p| ids.contains(&p)) && (own(&c.bar).is_some() || bars.iter().any(|b| same_name(&b.name, &c.bar))));
            if self.controls.len() == before {
                return;
            }
        }
    }

    /// The workbook and the procedure of a button.
    pub(super) fn action(&self, id: u32) -> Option<(u64, String)> {
        let c = self.controls.iter().find(|c| c.id == id && c.enabled)?;
        Some((c.doc, super::procedure_name(&c.action).to_string()))
    }

    fn bar(&self, name: &str) -> Option<&Bar> {
        self.bars.iter().find(|b| same_name(&b.name, name))
    }

    fn children(&self, bar: &str, parent: Option<u32>) -> Vec<&Control> {
        self.controls.iter().filter(|c| c.parent == parent && same_name(&c.bar, bar)).collect()
    }

    fn items(&self, bar: &str, parent: Option<u32>) -> Vec<MenuItem> {
        let item = |c: &Control| MenuItem {
            id: c.id,
            text: shown(&c.caption),
            tip: c.tip.clone(),
            shortcut: c.shortcut.clone(),
            enabled: c.enabled,
            pressed: c.state == -1,
            group: c.group,
            before: c.before,
            items: (c.kind == POPUP).then(|| self.items(bar, Some(c.id))),
        };
        self.children(bar, parent).into_iter().filter(|c| c.visible).map(item).collect()
    }

    pub(super) fn describe(&self, book: &dyn Fn(u64) -> String) -> Json {
        let control = |c: &Control| {
            json!({"control": c.id, "bar": c.bar, "in": c.parent, "text": shown(&c.caption), "menu": c.kind == POPUP, "procedure": super::procedure_name(&c.action),
                "enabled": c.enabled, "visible": c.visible, "workbook": book(c.doc)})
        };
        self.controls.iter().map(control).collect()
    }
}

/// The name one of the application's own bars has, and whether it is a menu.
fn own(name: &str) -> Option<(&'static str, bool)> {
    OWN.iter().find(|(n, _)| same_name(n, name)).copied()
}

impl Session {
    /// What macros added to one of the application's menus (`Cell`, `Row`, `Column`, `Ply`…) or to
    /// a bar of their own.
    pub fn vba_menu(&self, bar: &str) -> Vec<MenuItem> {
        self.vba_hooks.bars.items(bar, None)
    }

    /// Whether a macro turned off one of the application's menus.
    pub fn vba_menu_is_off(&self, bar: &str) -> bool {
        self.vba_hooks.bars.bar(bar).is_some_and(|b| !b.enabled)
    }

    /// The toolbars with something in them: what was added to the menu bar and the standard ones,
    /// and the visible ones macros created.
    pub fn vba_toolbars(&self) -> Vec<(String, Vec<MenuItem>)> {
        let bars = &self.vba_hooks.bars;
        let made = bars.bars.iter().filter(|b| own(&b.name).is_none() && !b.popup && b.visible && b.enabled).map(|b| b.name.clone());
        let own = OWN.iter().filter(|(n, popup)| !popup && !self.vba_menu_is_off(n)).map(|(n, _)| (*n).to_string());
        own.chain(made).map(|n| (bars.items(&n, None), n)).filter(|(items, _)| !items.is_empty()).map(|(items, n)| (n, items)).collect()
    }
}

/// Reads or sets a text.
fn text_property(slot: &mut String, assign: Option<Value>) -> Result<Value> {
    Ok(match assign {
        Some(v) => {
            *slot = v.to_text()?.chars().take(MAX_TEXT).collect();
            Value::Empty
        }
        None => Value::str(slot),
    })
}

fn bool_property(slot: &mut bool, assign: Option<Value>) -> Result<Value> {
    Ok(match assign {
        Some(v) => {
            *slot = v.to_bool()?;
            Value::Empty
        }
        None => Value::Bool(*slot),
    })
}

fn number_property(slot: &mut i32, assign: Option<Value>) -> Result<Value> {
    Ok(match assign {
        Some(v) => {
            *slot = v.to_i32()?;
            Value::Empty
        }
        None => Value::Long(*slot),
    })
}

/// The commands of `CommandBars.ExecuteMso`, by the name Office gives the button.
fn button_command(id: &str) -> Option<(&'static str, Json)> {
    let plain = |c| Some((c, json!({})));
    match id.to_ascii_lowercase().as_str() {
        "copy" => plain("edit.copy"),
        "cut" => plain("edit.cut"),
        "paste" => plain("edit.paste"),
        "pastevalues" => Some(("edit.pasteSpecial", json!({"what": "values"}))),
        "pasteformatting" => Some(("edit.pasteSpecial", json!({"what": "formats"}))),
        "pasteformulas" => Some(("edit.pasteSpecial", json!({"what": "formulas"}))),
        "bold" => plain("home.bold"),
        "italic" => plain("home.italic"),
        "underline" => plain("home.underline"),
        "strikethrough" => plain("home.strikethrough"),
        "alignleft" => plain("home.alignLeft"),
        "aligncenter" => plain("home.alignCenter"),
        "alignright" => plain("home.alignRight"),
        "aligntopexcel" => plain("home.alignTop"),
        "alignmiddleexcel" => plain("home.alignMiddle"),
        "alignbottomexcel" => plain("home.alignBottom"),
        "wraptext" => plain("home.wrapText"),
        "mergecenter" => plain("home.mergeCenter"),
        "mergecells" => plain("home.mergeCells"),
        "unmergecells" => plain("home.unmergeCells"),
        "percentstyle" => plain("home.percent"),
        "commastyle" => plain("home.comma"),
        "decimalsincrease" => plain("home.increaseDecimal"),
        "decimalsdecrease" => plain("home.decreaseDecimal"),
        "indentincreaseexcel" => plain("home.increaseIndent"),
        "indentdecreaseexcel" => plain("home.decreaseIndent"),
        "fontsizeincrease" => plain("home.increaseFontSize"),
        "fontsizedecrease" => plain("home.decreaseFontSize"),
        "clearall" => plain("edit.clearAll"),
        "clearformats" => plain("edit.clearFormats"),
        "clearcontents" => plain("edit.clearContents"),
        "sortascendingexcel" => plain("data.sortAscending"),
        "sortdescendingexcel" => plain("data.sortDescending"),
        "filter" => plain("data.filter"),
        "sortclear" => plain("data.clearFilter"),
        "refreshall" => plain("data.refreshAll"),
        "autosum" => plain("formulas.autoSum"),
        "filldown" => plain("edit.fillDown"),
        "fillright" => plain("edit.fillRight"),
        "filesave" => plain("file.save"),
        "viewfreezepanes" | "viewfreezepanesgallery" => plain("view.freezePanes"),
        "viewnormalviewexcel" => plain("view.normal"),
        "viewpagelayoutview" => plain("view.pageLayout"),
        "viewpagebreakpreviewview" => plain("view.pageBreakPreview"),
        _ => None,
    }
}

impl ExcelHost<'_> {
    fn my_doc(&self) -> Result<u64> {
        self.s.doc().map(|d| d.uid).map_err(engine_err)
    }

    fn bar_names(&self) -> Vec<String> {
        let made = self.hooks.bars.bars.iter().filter(|b| own(&b.name).is_none()).map(|b| b.name.clone());
        OWN.iter().map(|(n, _)| (*n).to_string()).chain(made).collect()
    }

    pub(super) fn bar_list(&self) -> Vec<Value> {
        self.bar_names().iter().map(|n| X::value(XObj::CommandBar(Rc::from(n.as_str())))).collect()
    }

    pub(super) fn control_list(&self, bar: &str, parent: Option<u32>) -> Vec<Value> {
        self.hooks.bars.children(bar, parent).into_iter().map(|c| X::value(XObj::CommandBarControl(c.id))).collect()
    }

    /// `Application.CommandBars` and what it does.
    pub(super) fn command_bars_member(&mut self, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(self.bar_names().len() as i32)),
            "" | "item" => {
                let names = self.bar_names();
                let found = match item_arg(args)? {
                    Item::Index(i) => names.get(i - 1),
                    Item::Name(n) => names.iter().find(|x| same_name(x, &n)),
                };
                found.map(|n| X::value(XObj::CommandBar(Rc::from(n.as_str())))).ok_or_else(VbError::invalid_call)
            }
            "add" => {
                let name = text_arg(args, 0, "name")?.unwrap_or_else(|| {
                    let names = self.bar_names();
                    (1..).map(|i| format!("Custom {i}")).find(|n| !names.iter().any(|x| same_name(x, n))).unwrap_or_default()
                });
                let position = arg(args, 1, "position").map(Value::to_i32).transpose()?.unwrap_or(1);
                if name.is_empty()
                    || name.chars().count() > MAX_TEXT
                    || self.bar_names().iter().any(|n| same_name(n, &name))
                    || self.hooks.bars.bars.len() >= MAX_BARS
                {
                    return Err(VbError::invalid_call());
                }
                let doc = self.my_doc()?;
                self.hooks.bars.bars.push(Bar { doc, name: name.clone(), popup: position == POPUP_POSITION, enabled: true, visible: false });
                Ok(X::value(XObj::CommandBar(Rc::from(name.as_str()))))
            }
            "findcontrol" => self.find_control(None, args),
            "actioncontrol" => Ok(match self.action_control {
                Some(id) if self.hooks.bars.controls.iter().any(|c| c.id == id) => X::value(XObj::CommandBarControl(id)),
                _ => Value::Object(None),
            }),
            "executemso" => {
                let id = text_arg(args, 0, "idmso")?.ok_or_else(VbError::invalid_call)?;
                let (command, params) = button_command(&id).ok_or_else(VbError::invalid_call)?;
                let book = self.active_book;
                self.run(book, command, params).map(|_| Value::Empty)
            }
            "getenabledmso" | "getvisiblemso" => {
                let id = text_arg(args, 0, "idmso")?.ok_or_else(VbError::invalid_call)?;
                button_command(&id).map(|_| Value::Bool(true)).ok_or_else(VbError::invalid_call)
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `FindControl([Type], [Id], [Tag], [Visible], [Recursive])`: only what macros added.
    fn find_control(&self, bar: Option<&str>, args: &[CallArg]) -> Result<Value> {
        let kind = arg(args, 0, "type").map(Value::to_i32).transpose()?;
        let id = arg(args, 1, "id").map(Value::to_i32).transpose()?;
        let tag = text_arg(args, 2, "tag")?;
        let visible = arg(args, 3, "visible").map_or(Ok(false), Value::to_bool)?;
        let deep = bar.is_none() || arg(args, 4, "recursive").map_or(Ok(false), Value::to_bool)?;
        let fits = |c: &&Control| {
            bar.is_none_or(|b| same_name(b, &c.bar))
                && (deep || c.parent.is_none())
                && kind.is_none_or(|k| k == c.kind)
                && id.is_none_or(|i| i == 1)
                && tag.as_ref().is_none_or(|t| *t == c.tag)
                && (!visible || c.visible)
        };
        Ok(self.hooks.bars.controls.iter().find(fits).map_or(Value::Object(None), |c| X::value(XObj::CommandBarControl(c.id))))
    }

    /// The settings of a bar; one of the application's gets its own the first time it is changed.
    fn bar_settings(&mut self, bar: &str) -> Result<&mut Bar> {
        let doc = self.my_doc()?;
        let bars = &mut self.hooks.bars.bars;
        if !bars.iter().any(|b| same_name(&b.name, bar)) {
            let (name, popup) = own(bar).ok_or_else(|| VbError::app("That command bar was deleted."))?;
            bars.push(Bar { doc, name: name.into(), popup, enabled: true, visible: !popup });
        }
        bars.iter_mut().find(|b| same_name(&b.name, bar)).ok_or_else(VbError::invalid_call)
    }

    pub(super) fn command_bar_member(&mut self, bar: &Rc<str>, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        match name {
            "" | "name" | "namelocal" if assign.is_none() => Ok(Value::str(bar)),
            "builtin" => Ok(Value::Bool(own(bar).is_some())),
            "controls" if args.is_empty() => Ok(X::value(XObj::CommandBarControls(bar.clone(), None))),
            "controls" => self.bar_controls_member(bar, None, "item", args),
            "findcontrol" => self.find_control(Some(bar), args),
            "enabled" => bool_property(&mut self.bar_settings(bar)?.enabled, assign),
            "visible" => bool_property(&mut self.bar_settings(bar)?.visible, assign),
            "type" => Ok(Value::Long(if self.bar_settings(bar)?.popup { POPUP_BAR } else { 0 })),
            // Where it is on the screen is the application's to say.
            "position" => Ok(assign.map_or(Value::Long(if self.bar_settings(bar)?.popup { POPUP_POSITION } else { 1 }), |_| Value::Empty)),
            "protection" | "left" | "top" | "width" | "height" | "rowindex" => Ok(assign.map_or(Value::Long(0), |_| Value::Empty)),
            "reset" => {
                if own(bar).is_none() {
                    return Err(VbError::invalid_call());
                }
                let bars = &mut self.hooks.bars;
                bars.controls.retain(|c| !same_name(&c.bar, bar));
                bars.bars.retain(|b| !same_name(&b.name, bar));
                Ok(Value::Empty)
            }
            "delete" => {
                if own(bar).is_some() {
                    return Err(VbError::invalid_call());
                }
                self.bar_settings(bar)?;
                self.hooks.bars.bars.retain(|b| !same_name(&b.name, bar));
                self.hooks.bars.drop_orphans();
                Ok(Value::Empty)
            }
            "showpopup" => {
                if !self.bar_settings(bar)?.popup {
                    return Err(VbError::invalid_call());
                }
                self.s.ui_requests.push(UiRequest::MacroMenu(bar.to_string()));
                Ok(Value::Empty)
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn bar_controls_member(&mut self, bar: &Rc<str>, parent: Option<u32>, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(self.hooks.bars.children(bar, parent).len() as i32)),
            "" | "item" => {
                let list = self.hooks.bars.children(bar, parent);
                let found = match item_arg(args)? {
                    Item::Index(i) => list.get(i - 1),
                    Item::Name(n) => list.iter().find(|c| same_name(&shown(&c.caption), &shown(&n))),
                };
                found.map(|c| X::value(XObj::CommandBarControl(c.id))).ok_or_else(VbError::invalid_call)
            }
            "add" => self.add_control(bar, parent, args),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `Controls.Add([Type], [Id], [Parameter], [Before], [Temporary])`.
    fn add_control(&mut self, bar: &Rc<str>, parent: Option<u32>, args: &[CallArg]) -> Result<Value> {
        let kind = arg(args, 0, "type").map(Value::to_i32).transpose()?.unwrap_or(BUTTON);
        if kind != BUTTON && kind != POPUP {
            return Err(VbError::app("Celdas adds buttons (msoControlButton) and menus (msoControlPopup) to its command bars, not boxes."));
        }
        if arg(args, 1, "id").map(Value::to_i32).transpose()?.is_some_and(|id| id != 1) {
            return Err(VbError::app("Celdas can't add the application's own buttons to a command bar: use OnAction with a macro."));
        }
        let before = arg(args, 3, "before").map(Value::to_i32).transpose()?.and_then(|n| u32::try_from(n).ok()).filter(|n| *n >= 1);
        // Its bar has to be there still.
        if own(bar).is_none() {
            self.bar_settings(bar)?;
        }
        if self.hooks.bars.controls.len() >= MAX_CONTROLS {
            return Err(VbError::app("There are too many buttons."));
        }
        let doc = self.my_doc()?;
        let parameter = text_arg(args, 2, "parameter")?.unwrap_or_default();
        // In a menu of the application the place counts its own entries; elsewhere, what is there.
        let in_own = parent.is_none() && own(bar).is_some_and(|(_, popup)| popup);
        let bars = &mut self.hooks.bars;
        let next = before.filter(|_| !in_own).and_then(|n| bars.children(bar, parent).get(n as usize - 1).map(|c| c.id));
        let at = next.and_then(|id| bars.controls.iter().position(|c| c.id == id)).unwrap_or(bars.controls.len());
        bars.last = bars.last.saturating_add(1);
        let id = bars.last;
        let control = Control {
            id,
            doc,
            bar: bar.to_string(),
            parent,
            kind,
            caption: String::new(),
            action: String::new(),
            tag: String::new(),
            parameter,
            tip: String::new(),
            shortcut: String::new(),
            face: 0,
            style: 0,
            state: 0,
            before: before.filter(|_| in_own),
            group: false,
            enabled: true,
            visible: true,
        };
        bars.controls.insert(at, control);
        Ok(X::value(XObj::CommandBarControl(id)))
    }

    pub(super) fn control_member(&mut self, id: u32, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let gone = || VbError::app("That button was deleted.");
        let at = self.hooks.bars.controls.iter().position(|c| c.id == id).ok_or_else(gone)?;
        if name == "delete" {
            self.hooks.bars.controls.remove(at);
            self.hooks.bars.drop_orphans();
            return Ok(Value::Empty);
        }
        let c = self.hooks.bars.controls.get_mut(at).ok_or_else(gone)?;
        match name {
            "" | "caption" => text_property(&mut c.caption, assign),
            "onaction" => text_property(&mut c.action, assign),
            "tag" => text_property(&mut c.tag, assign),
            "parameter" => text_property(&mut c.parameter, assign),
            "tooltiptext" | "descriptiontext" => text_property(&mut c.tip, assign),
            "shortcuttext" => text_property(&mut c.shortcut, assign),
            "faceid" => number_property(&mut c.face, assign),
            "style" => number_property(&mut c.style, assign),
            "state" => number_property(&mut c.state, assign),
            "begingroup" => bool_property(&mut c.group, assign),
            "enabled" => bool_property(&mut c.enabled, assign),
            "visible" => bool_property(&mut c.visible, assign),
            "id" => Ok(Value::Long(1)),
            "type" => Ok(Value::Long(c.kind)),
            "builtin" => Ok(Value::Bool(false)),
            "index" => {
                let (bar, parent) = (c.bar.clone(), c.parent);
                Ok(Value::Long(self.hooks.bars.children(&bar, parent).iter().position(|x| x.id == id).map_or(0, |i| i as i32 + 1)))
            }
            "parent" => Ok(X::value(XObj::CommandBar(Rc::from(c.bar.as_str())))),
            "controls" if c.kind == POPUP => {
                let bar: Rc<str> = Rc::from(c.bar.as_str());
                if args.is_empty() {
                    Ok(X::value(XObj::CommandBarControls(bar, Some(id))))
                } else {
                    self.bar_controls_member(&bar, Some(id), "item", args)
                }
            }
            "execute" => Err(VbError::app("A macro can't press a button of a command bar: call its procedure instead.")),
            _ => Err(VbError::no_member(name)),
        }
    }
}
