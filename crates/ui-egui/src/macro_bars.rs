// SPDX-License-Identifier: MIT OR Apache-2.0
//! What macros leave in the window: the buttons and menus of `Application.CommandBars` (in the
//! context menus, in the Add-ins tab and in menus of their own), the keys of `Application.OnKey`
//! and the clock of `Application.OnTime`. The engine keeps them all and runs them with
//! `vba.trigger`.

use std::time::Duration;

use celdas_engine::vba::MenuItem;
use egui::{Event, Key, Modifiers, Pos2, Ui, vec2};
use serde_json::{Value as Json, json};

use crate::theme::Tokens;
use crate::widgets::small_button_as_is;
use crate::{SheetApp, icons::Icon, macro_ui};

/// The ribbon tab with the toolbars of macros, there while they have any button.
pub const TAB: &str = "Add-ins";
/// Rows of buttons in the ribbon's height.
const ROWS: usize = 3;
/// The longest wait before looking at the clock again: it can be set, and a laptop can sleep.
const LONGEST_WAIT: f64 = 60.0;

/// A menu a macro opened with `ShowPopup`.
#[derive(Clone, Debug)]
pub struct Popup {
    bar: String,
    at: Option<Pos2>,
    was_open: bool,
}

fn trigger(app: &mut SheetApp, params: Json) {
    macro_ui::call(app, "Celdas", "vba.trigger", params);
}

/// Whether nothing on screen waits for the person: no edit, dialog, message or question.
fn at_rest(app: &SheetApp) -> bool {
    app.editor.is_none()
        && app.text_box_editor.is_none()
        && app.dialog.is_none()
        && app.message.is_none()
        && app.macros.question.is_none()
        && app.session.vba_debug.is_none()
        && !crate::macro_ask::asking(app)
}

// ---- the clock ----

/// Runs the procedure whose time has come, once nothing waits for the person.
pub(crate) fn clock(app: &mut SheetApp, ctx: &egui::Context) {
    let Some(left) = app.session.vba_next_due() else { return };
    if left <= 0.0 && at_rest(app) && app.backstage.is_none() {
        trigger(app, json!({}));
    }
    if let Some(left) = app.session.vba_next_due() {
        // One that waits for a dialog to close is looked at again soon.
        ctx.request_repaint_after(Duration::from_secs_f64(left.clamp(0.25, LONGEST_WAIT)));
    }
}

// ---- keys ----

/// A key as `Application.OnKey` writes it.
fn key_text(key: Key, m: Modifiers, mac: bool) -> String {
    let name = match key {
        Key::ArrowUp => "UP",
        Key::ArrowDown => "DOWN",
        Key::ArrowLeft => "LEFT",
        Key::ArrowRight => "RIGHT",
        Key::PageUp => "PGUP",
        Key::PageDown => "PGDN",
        Key::Escape => "ESCAPE",
        Key::Space => " ",
        k => k.symbol_or_name(),
    };
    let ctrl = m.ctrl || (mac && m.command);
    let signs: String = [(ctrl, '^'), (m.shift, '+'), (m.alt, '%')].iter().filter(|(on, _)| *on).map(|(_, c)| *c).collect();
    format!("{signs}{{{name}}}")
}

/// The key of an event, when it is one a macro can take. Copy, cut and paste arrive as such.
fn event_key(ev: &Event, mac: bool) -> Option<String> {
    match ev {
        Event::Copy => Some("^c".into()),
        Event::Cut => Some("^x".into()),
        Event::Paste(_) | Event::PasteImage(_) => Some("^v".into()),
        Event::Key { key, pressed: true, modifiers, .. } => Some(key_text(*key, *modifiers, mac)),
        _ => None,
    }
}

/// Takes from the frame's events the keys macros took, before anything else sees them, and runs
/// what they do instead. Only the sheet's keys: what is typed in a cell or a box stays there.
pub(crate) fn keys(app: &mut SheetApp, ctx: &egui::Context) {
    if !app.session.vba_takes_keys()
        || !at_rest(app)
        || app.backstage.is_some()
        || app.ide.is_some()
        || app.name_box.is_some()
        || ctx.text_edit_focused()
        || egui::Popup::is_any_open(ctx)
    {
        return;
    }
    let mac = ctx.os() == egui::os::OperatingSystem::Mac;
    let mut pressed = Vec::new();
    ctx.input_mut(|i| {
        // AltGr types a character: it is no Ctrl+Alt shortcut.
        let typing = i.events.iter().any(|e| matches!(e, Event::Text(_)));
        let mut took_text = false;
        i.events.retain(|ev| {
            if matches!(ev, Event::Text(_)) {
                // The character of a key that was taken goes with it.
                return !std::mem::take(&mut took_text);
            }
            let alt_gr = matches!(ev, Event::Key { modifiers: m, .. } if !mac && typing && m.ctrl && m.alt);
            match event_key(ev, mac).filter(|k| !alt_gr && app.session.vba_answers_key(k)) {
                Some(key) => {
                    pressed.push(key);
                    took_text = true;
                    false
                }
                None => true,
            }
        });
    });
    for key in pressed {
        trigger(app, json!({"key": key}));
    }
}

// ---- menus ----

/// The entries macros added to one of the app's menus, drawn among its own.
#[derive(Default)]
pub(crate) struct Extra {
    items: Vec<MenuItem>,
    /// How many of the menu's own entries were drawn.
    own: u32,
    picked: Option<u32>,
    /// The pointer is over a menu opened from the entries, outside the first one.
    pub(crate) inside: bool,
}

impl Extra {
    /// What `bar` has, or `None` when a macro turned that menu off.
    pub(crate) fn of(app: &SheetApp, bar: &str) -> Option<Extra> {
        (!app.session.vba_menu_is_off(bar)).then(|| Extra { items: app.session.vba_menu(bar), ..Extra::default() })
    }

    /// Those of the menu of the active cell, which is another one in a table.
    pub(crate) fn of_cell(app: &SheetApp) -> Option<Extra> {
        let in_table = app.session.active().is_some_and(|d| d.wb.active().is_some_and(|sh| sh.table_at(d.selection.active).is_some()));
        Extra::of(app, if in_table { "List Range Popup" } else { "Cell" })
    }

    /// Those of the menu of a row's or a column's header.
    pub(crate) fn of_header(app: &SheetApp, rows: bool) -> Option<Extra> {
        Extra::of(app, if rows { "Row" } else { "Column" })
    }

    /// Whether no macro added anything.
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Before each of the menu's own entries: draws those that go there.
    pub(crate) fn next(&mut self, ui: &mut Ui) {
        self.own = self.own.saturating_add(1);
        let at = self.own;
        self.draw(ui, |i| i.before == Some(at));
    }

    /// After the last entry: draws the rest.
    pub(crate) fn rest(&mut self, ui: &mut Ui) {
        let last = self.own;
        self.draw(ui, |i| i.before.is_none_or(|b| b > last));
    }

    fn draw(&mut self, ui: &mut Ui, goes_here: impl Fn(&MenuItem) -> bool) {
        for item in self.items.iter().filter(|i| goes_here(i)) {
            entry(ui, item, &mut self.picked, &mut self.inside);
        }
    }

    /// Runs the button that was clicked, if any; the menu closes then.
    pub(crate) fn run(self, app: &mut SheetApp) -> bool {
        let Some(id) = self.picked else { return false };
        trigger(app, json!({"control": id}));
        true
    }
}

fn entry(ui: &mut Ui, item: &MenuItem, picked: &mut Option<u32>, inside: &mut bool) {
    if item.group {
        ui.separator();
    }
    // As wide as what is over it, so an arrow or a pressed entry reaches the menu's edge.
    let size = vec2(ui.min_rect().width().max(180.0), 20.0);
    let button = egui::Button::new(item.text.as_str()).frame_when_inactive(item.pressed).selected(item.pressed).min_size(size);
    let Some(items) = &item.items else {
        let button = if item.shortcut.is_empty() { button } else { button.shortcut_text(item.shortcut.as_str()) };
        let r = ui.add_enabled(item.enabled, button);
        if r.clicked() {
            *picked = Some(item.id);
        }
        return;
    };
    ui.add_enabled_ui(item.enabled, |ui| {
        let button = egui::Button::new((item.text.as_str(), egui::Atom::grow(), egui::containers::menu::SubMenuButton::arrow_atom(None)))
            .frame_when_inactive(false)
            .min_size(size);
        let (_, open) = egui::containers::menu::SubMenuButton::from_button(button).ui(ui, |ui| {
            ui.set_min_width(160.0);
            for i in items {
                entry(ui, i, picked, inside);
            }
        });
        *inside |= open.is_some_and(|o| o.response.contains_pointer());
    });
}

/// Opens the menu a macro asked for, at the pointer.
pub(crate) fn open(app: &mut SheetApp, bar: String) {
    app.macros.popup = Some(Popup { bar, at: None, was_open: false });
}

/// Draws the menu a macro opened.
pub(crate) fn show(app: &mut SheetApp, ctx: &egui::Context) {
    let Some(mut popup) = app.macros.popup.take() else { return };
    let at = *popup.at.get_or_insert_with(|| ctx.pointer_latest_pos().unwrap_or_else(|| ctx.content_rect().center()));
    let mut extra = Extra::of(app, &popup.bar).unwrap_or_default();
    if extra.items.is_empty() {
        return;
    }
    let area = egui::Area::new(egui::Id::unique("macro_popup")).fixed_pos(at).order(egui::Order::Foreground);
    let r = area.show(ctx, |ui| egui::Frame::popup(ui.style()).show(ui, |ui| extra.rest(ui)));
    let left = !extra.inside && crate::grid::popup_dismissed(&r.response, popup.was_open);
    if !extra.run(app) && !left {
        popup.was_open = true;
        app.macros.popup = Some(popup);
    }
}

// ---- the ribbon tab ----

/// The Add-ins tab: the buttons of each toolbar in columns, with its name under them.
pub(crate) fn ribbon_tab(app: &mut SheetApp, ui: &mut Ui) {
    let bars = app.session.vba_toolbars();
    let mut picked = None;
    let t = Tokens::get(ui.ctx());
    for (n, (_, items)) in bars.iter().enumerate() {
        if n > 0 {
            crate::ribbon::sep(ui);
        }
        for column in items.chunks(ROWS) {
            ui.vertical(|ui| {
                for item in column {
                    toolbar_button(ui, item, &mut picked, &t);
                }
            });
        }
    }
    if let Some(id) = picked {
        trigger(app, json!({"control": id}));
    }
}

fn toolbar_button(ui: &mut Ui, item: &MenuItem, picked: &mut Option<u32>, t: &Tokens) {
    let tip = if item.tip.is_empty() { &item.text } else { &item.tip };
    ui.add_enabled_ui(item.enabled, |ui| {
        let under = ui.painter().add(egui::Shape::Noop);
        let r = small_button_as_is(ui, (Icon::Macro, None), &item.text, &item.text, item.items.is_some()).on_hover_text(tip);
        if item.pressed {
            ui.painter().set(under, egui::Shape::rect_filled(r.rect, 4.0, t.pressed));
        }
        match &item.items {
            None if r.clicked() => *picked = Some(item.id),
            None => {}
            Some(items) => {
                egui::Popup::menu(&r).show(|ui| {
                    for i in items {
                        entry(ui, i, picked, &mut false);
                    }
                });
            }
        }
    });
}
