// SPDX-License-Identifier: MIT OR Apache-2.0
//! What macros leave in the window: buttons in the menus and in the Add-ins tab, keys and
//! procedures that wait for their time.

use celdas_engine::Session;
use celdas_engine::core::CellRef;
use celdas_ui_egui::i18n::Language;
use celdas_ui_egui::{SheetApp, grid};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable as _;
use serde_json::json;

type Harness = egui_kittest::Harness<'static, SheetApp>;

/// A workbook with `code`, whose Sub Pon was just run.
fn ran(code: &str) -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("vba.create", json!({"code": code})).unwrap();
    session.execute("vba.run", json!({"procedure": "Pon"})).unwrap();
    let mut h = crate::common::builder().with_size(egui::vec2(1280.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            app.logic(ui.ctx());
            app.ui(ui);
        },
        crate::common::app(session),
    );
    h.run_steps(4);
    h
}

fn cell(h: &Harness, a: &str) -> String {
    let at = CellRef::parse(a).unwrap_or_default();
    h.state().session.active().and_then(|d| d.wb.active().map(|s| s.value(at).display())).unwrap_or_default()
}

fn key(h: &mut Harness, key: Key, modifiers: Modifiers) {
    h.input_mut().events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
    h.run_steps(4);
}

fn click_at(h: &mut Harness, pos: Pos2, button: PointerButton) {
    h.input_mut().events.push(Event::PointerMoved(pos));
    h.run_steps(1);
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
    h.run_steps(3);
}

/// The middle of a text that is only painted, as the tabs of the ribbon are.
fn painted(h: &Harness, text: &str) -> Option<Pos2> {
    h.output().shapes.iter().find_map(|s| match &s.shape {
        egui::Shape::Text(t) if t.galley.job.text == text => Some(t.pos + t.galley.size() / 2.0),
        _ => None,
    })
}

fn click(h: &mut Harness, label: &str) {
    let at = h.get_by_label(label).rect().center();
    click_at(h, at, PointerButton::Primary);
}

fn right_click(h: &mut Harness, a: &str) {
    let at = {
        let app = h.state();
        let sh = app.session.active().unwrap().wb.active().unwrap();
        grid::Geo::new(sh, app.grid.rect.unwrap(), app.view().scroll).cell_rect(sh, CellRef::parse(a).unwrap()).center()
    };
    click_at(h, at, PointerButton::Secondary);
}

const CELL_MENU: &str = "Sub Pon()\nWith CommandBars(\"Cell\").Controls\n\
    With .Add(Type:=msoControlButton, Before:=2)\n.Caption = \"&Sellar\"\n.OnAction = \"Sella\"\nEnd With\n\
    With .Add(Type:=msoControlPopup)\n.Caption = \"Mis macros\"\n.BeginGroup = True\n\
    With .Controls.Add\n.Caption = \"Fechar\"\n.OnAction = \"Fecha\"\nEnd With\nEnd With\nEnd With\nEnd Sub\n\
    Sub Sella()\nActiveCell.Value = \"sello\"\nEnd Sub\nSub Fecha()\nActiveCell.Value = \"fecha\"\nEnd Sub\n\
    Sub Apaga()\nCommandBars(\"Cell\").Enabled = False\nEnd Sub\n";

#[test]
fn a_button_in_the_cell_menu_runs_its_macro() {
    let mut h = ran(CELL_MENU);
    right_click(&mut h, "B3");
    let y = |h: &Harness, l: &str| h.get_by_label(l).rect().center().y;
    assert!(y(&h, "Sellar") < y(&h, "Paste Special…"), "it goes where it was asked to");
    assert!(y(&h, "Mis macros") > y(&h, "Link…"));
    click(&mut h, "Sellar");
    assert_eq!(cell(&h, "B3"), "sello");
    assert!(h.query_by_label("Sellar").is_none(), "the menu closed");
}

#[test]
fn a_menu_inside_the_cell_menu_opens_and_runs() {
    let mut h = ran(CELL_MENU);
    right_click(&mut h, "C4");
    click(&mut h, "Mis macros");
    click(&mut h, "Fechar");
    assert_eq!(cell(&h, "C4"), "fecha");
    assert!(h.query_by_label("Mis macros").is_none(), "the menu closed");
    h.state_mut().run("vba.run", json!({"procedure": "Apaga"})).unwrap();
    right_click(&mut h, "C4");
    assert!(h.query_by_label("Paste Special…").is_none(), "the macro turned the menu off");
}

#[test]
fn a_toolbar_shows_in_its_own_tab_while_it_has_buttons() {
    let mut h = ran("Sub Pon()\nWith CommandBars.Add(\"Mia\")\n.Visible = True\nWith .Controls.Add\n.Caption = \"Contar\"\n\
         .OnAction = \"Cuenta\"\nEnd With\nEnd With\nEnd Sub\nSub Cuenta()\n[A1] = [A1] + 1\nEnd Sub\nSub Quita()\nCommandBars(\"Mia\").Delete\nEnd Sub\n");
    let tab = painted(&h, "Add-ins").expect("the tab is there");
    click_at(&mut h, tab, PointerButton::Primary);
    assert_eq!(h.state().ui.ribbon_tab, "Add-ins");
    click(&mut h, "Contar");
    click(&mut h, "Contar");
    assert_eq!(cell(&h, "A1"), "2");
    h.state_mut().run("vba.run", json!({"procedure": "Quita"})).unwrap();
    h.run_steps(3);
    assert_eq!(h.state().ui.ribbon_tab, "Home");
    assert!(painted(&h, "Add-ins").is_none());
}

#[test]
fn a_macro_opens_a_menu_of_its_own() {
    let mut h =
        ran("Sub Pon()\nEnd Sub\nSub Abre()\nDim b\nSet b = CommandBars.Add(\"Mio\", msoBarPopup)\nWith b.Controls.Add\n.Caption = \"Elegir\"\n\
         .OnAction = \"Elige\"\nEnd With\nb.ShowPopup\nEnd Sub\nSub Elige()\n[A1] = \"elegido\"\nEnd Sub\n");
    h.state_mut().run("vba.run", json!({"procedure": "Abre"})).unwrap();
    h.run_steps(3);
    click(&mut h, "Elegir");
    assert_eq!(cell(&h, "A1"), "elegido");
    assert!(h.query_by_label("Elegir").is_none());
}

#[test]
fn keys_do_what_the_macro_says_on_the_sheet_and_not_in_a_cell_being_edited() {
    let mut h = ran("Sub Pon()\nApplication.OnKey \"^b\", \"Suma\"\nApplication.OnKey \"a\", \"Suma\"\nApplication.OnKey \"{DEL}\", \"\"\n\
         Application.OnKey \"^c\", \"Suma\"\nEnd Sub\nSub Suma()\n[C1] = [C1] + 1\nEnd Sub\n");
    key(&mut h, Key::B, Modifiers::COMMAND | Modifiers::CTRL);
    assert_eq!(cell(&h, "C1"), "1");
    h.input_mut().events.push(Event::Copy);
    h.run_steps(3);
    assert_eq!(cell(&h, "C1"), "2");
    assert!(h.state().session.clipboard.is_none(), "it copies nothing now");
    // The character of a key that was taken doesn't start an edit.
    h.input_mut().events.push(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.input_mut().events.push(Event::Text("a".into()));
    h.run_steps(3);
    assert_eq!(cell(&h, "C1"), "3");
    assert!(h.state().editor.is_none());
    h.state_mut().run("selection.set", json!({"cell": "C1"})).unwrap();
    key(&mut h, Key::Delete, Modifiers::NONE);
    assert_eq!(cell(&h, "C1"), "3", "a disabled key does nothing");
    // Any other key is the sheet's, and what is typed in a cell is the cell's.
    h.input_mut().events.push(Event::Text("x".into()));
    h.run_steps(3);
    h.input_mut().events.push(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.input_mut().events.push(Event::Text("a".into()));
    h.run_steps(3);
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!(cell(&h, "C1"), "xa");
}

#[test]
fn a_scheduled_macro_waits_for_the_edit_to_end() {
    let mut h =
        ran("Sub Pon()\nApplication.OnTime Now + TimeSerial(0, 0, 1), \"Llega\"\nEnd Sub\nSub Llega()\n[A1] = \"hora\"\nMsgBox \"Ya\"\nEnd Sub\n");
    h.state_mut().run("selection.set", json!({"cell": "B2"})).unwrap();
    h.input_mut().events.push(Event::Text("z".into()));
    h.run_steps(3);
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    h.run_steps(3);
    assert_eq!(cell(&h, "A1"), "", "the cell is being edited");
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_eq!((cell(&h, "A1"), cell(&h, "B2")), ("hora".into(), "z".into()));
    assert_eq!(h.state().message.as_ref().map(|m| m.1.as_str()), Some("Ya"));
    assert_eq!(h.state().session.vba_next_due(), None);
}

#[test]
fn the_tab_is_translated_and_the_texts_of_a_macro_are_not() {
    let mut h = ran("Sub Pon()\nCommandBars(\"Standard\").Controls.Add.Caption = \"Gridlines\"\nEnd Sub\n");
    h.state_mut().ui.language = Language::Es;
    h.run_steps(3);
    assert!(painted(&h, "Complementos").is_some());
    h.state_mut().ui.ribbon_tab = "Add-ins".into();
    h.run_steps(3);
    assert!(painted(&h, "Gridlines").is_some());
}
