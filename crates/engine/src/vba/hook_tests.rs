// SPDX-License-Identifier: MIT OR Apache-2.0
//! What macros leave for later: `OnTime`, `OnKey` and the buttons of `CommandBars`.

use std::sync::Arc;

use celdas_vba::{ModuleKind, SourceModule, project::write_bin};
use serde_json::{Value as Json, json};

use crate::{EngineError, Session, Trust, UiRequest};

fn add_book(s: &mut Session, code: &str) {
    s.new_workbook();
    let bin = write_bin(&[SourceModule { name: "Module1".into(), kind: ModuleKind::Standard, source: code.into() }]).unwrap();
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).vba_project = Some(Arc::new(bin));
}

fn session(code: &str) -> Session {
    let mut s = Session::new();
    add_book(&mut s, code);
    s
}

fn run(s: &mut Session, name: &str) -> Json {
    s.execute("vba.run", json!({"procedure": name})).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn trigger(s: &mut Session, p: Json) -> Json {
    s.execute("vba.trigger", p.clone()).unwrap_or_else(|e| panic!("{p}: {e}"))
}

fn text(s: &Session, a1: &str) -> String {
    let d = s.doc().unwrap();
    crate::display::value_text(&d.wb, d.wb.active().unwrap(), celdas_core::CellRef::parse(a1).unwrap())
}

fn left(s: &mut Session) -> Json {
    s.execute("vba.list", json!({})).unwrap()["left"].clone()
}

#[test]
fn a_procedure_runs_when_its_time_comes_and_can_be_taken_back() {
    let mut s = session(
        "Dim cuando\n\
         Sub Pon()\ncuando = Now + TimeSerial(0, 10, 0)\nApplication.OnTime cuando, \"'Book1'!Module1.Tic\"\nEnd Sub\n\
         Sub Quita()\nApplication.OnTime EarliestTime:=cuando, Procedure:=\"module1.tic\", Schedule:=False\nEnd Sub\n\
         Sub Ya()\nApplication.OnTime Now, \"Tic\"\nEnd Sub\n\
         Sub Tic()\nRange(\"A1\").Value = Range(\"A1\").Value + 1\nEnd Sub\n",
    );
    assert_eq!(s.vba_next_due(), None);
    run(&mut s, "Pon");
    assert!(s.vba_next_due().is_some_and(|t| (590.0..=600.01).contains(&t)), "{:?}", s.vba_next_due());
    assert_eq!(trigger(&mut s, json!({}))["ran"], Json::Null);
    assert_eq!(left(&mut s)["scheduled"][0]["procedure"], "Module1.Tic");
    run(&mut s, "Quita");
    assert_eq!(s.vba_next_due(), None);
    // There is nothing to take back twice.
    assert!(s.execute("vba.run", json!({"procedure": "Quita"})).unwrap_err().to_string().contains("'OnTime'"));

    run(&mut s, "Pon");
    run(&mut s, "Ya");
    assert_eq!(s.vba_next_due(), Some(0.0));
    assert_eq!(trigger(&mut s, json!({}))["ran"], "Tic");
    assert_eq!(text(&s, "A1"), "1");
    assert_eq!(trigger(&mut s, json!({}))["ran"], Json::Null);
    assert_eq!(trigger(&mut s, json!({"early": true}))["ran"], "Module1.Tic");
    assert_eq!((text(&s, "A1"), s.vba_next_due()), ("2".into(), None));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(text(&s, "A1"), "1");
}

#[test]
fn a_time_without_a_day_is_the_next_one_and_a_late_one_is_missed() {
    let mut s = session(
        "Sub Antes()\nApplication.OnTime Time - TimeSerial(0, 1, 0), \"Tic\"\nEnd Sub\n\
         Sub Tarde()\nApplication.OnTime Now - 1, \"Tic\", Now - 0.5\nEnd Sub\n\
         Sub Mal()\nApplication.OnTime -3, \"Tic\"\nEnd Sub\n\
         Sub Falla()\nApplication.OnTime Now, \"Tic\"\nError 5\nEnd Sub\n\
         Sub Tic()\nEnd Sub\n",
    );
    run(&mut s, "Tarde");
    assert_eq!(trigger(&mut s, json!({})), json!({"ran": null, "missed": "Tic"}));
    assert!(s.execute("vba.run", json!({"procedure": "Mal"})).is_err());
    // A macro that fails leaves nothing.
    assert!(s.execute("vba.run", json!({"procedure": "Falla"})).is_err());
    assert_eq!(s.vba_next_due(), None);
    run(&mut s, "Antes");
    // Just after midnight a minute ago is a negative time, which fails above; otherwise tomorrow.
    assert!(s.vba_next_due().is_some_and(|t| t > 80_000.0), "{:?}", s.vba_next_due());
}

#[test]
fn it_runs_in_the_workbook_it_belongs_to_and_goes_with_it() {
    let mut s = session("Sub Ya()\nApplication.OnTime Now, \"Tic\"\nEnd Sub\nSub Tic()\nRange(\"A1\").Value = \"tic\"\nEnd Sub\n");
    run(&mut s, "Ya");
    s.new_workbook();
    let front = s.active_window();
    assert_eq!(trigger(&mut s, json!({}))["ran"], "Tic");
    assert_eq!((s.active_window(), text(&s, "A1")), (front, String::new()));
    s.set_active(0);
    assert_eq!(text(&s, "A1"), "tic");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(text(&s, "A1"), "");
    run(&mut s, "Ya");
    s.close_document(0);
    assert_eq!(s.vba_next_due(), None);
}

#[test]
fn a_scheduled_macro_whose_code_changed_does_not_run_by_itself() {
    let mut s = session("Sub Ya()\nApplication.OnTime Now, \"Tic\"\nApplication.OnKey \"{F5}\", \"Tic\"\nEnd Sub\nSub Tic()\nEnd Sub\n");
    s.doc_mut().unwrap().trust = Trust::FromFile;
    s.execute("vba.run", json!({"procedure": "Ya", "approve": true})).unwrap();
    s.execute("vba.save", json!({"module": "Module1", "code": "Sub Tic()\nRange(\"A1\") = 1\nEnd Sub"})).unwrap();
    let e = s.execute("vba.trigger", json!({"approve": true})).unwrap_err();
    assert!(matches!(e, EngineError::Other(_)), "{e}");
    assert_eq!((s.vba_next_due(), text(&s, "A1")), (None, String::new()));
    // A key is pressed by the person, who can be asked.
    assert!(matches!(s.execute("vba.trigger", json!({"key": "{F5}"})).unwrap_err(), EngineError::Approve(_)));
    assert_eq!(trigger(&mut s, json!({"key": "{F5}", "approve": true}))["ran"], "Tic");
    assert_eq!(text(&s, "A1"), "1");
}

#[test]
fn a_key_runs_a_macro_does_nothing_or_gets_its_work_back() {
    let mut s = session(
        "Sub Pon()\nApplication.OnKey \"^+k\", \"Tic\"\nApplication.OnKey \"{DEL}\", \"\"\nApplication.OnKey \"%{F4}\", \"Tic\"\nEnd Sub\n\
         Sub Quita()\nApplication.OnKey \"^+K\"\nEnd Sub\n\
         Sub Mal()\nApplication.OnKey \"{NADA}\", \"Tic\"\nEnd Sub\n\
         Sub Tic()\nRange(\"A1\").Value = Range(\"A1\").Value + 1\nEnd Sub\n",
    );
    assert!(!s.vba_takes_keys());
    run(&mut s, "Pon");
    assert!(s.vba_answers_key("+^k") && s.vba_answers_key("{DELETE}") && !s.vba_answers_key("^k"));
    assert_eq!(trigger(&mut s, json!({"key": "^+k"}))["ran"], "Tic");
    assert_eq!(trigger(&mut s, json!({"key": "{DEL}"}))["ran"], Json::Null);
    assert_eq!(text(&s, "A1"), "1");
    assert_eq!(left(&mut s)["keys"][1], json!({"key": "{DELETE}", "procedure": null, "workbook": "Book1"}));
    run(&mut s, "Quita");
    assert!(!s.vba_answers_key("^+k") && s.vba_answers_key("%{F4}"));
    assert!(s.execute("vba.run", json!({"procedure": "Mal"})).is_err());
    for bad in ["", "^", "{", "{}", "abc", "^{F99}"] {
        assert!(s.execute("vba.trigger", json!({"key": bad})).is_err(), "{bad}");
    }
}

const MENU: &str = "Sub Pon()\nDim m, b\n\
    Set b = Application.CommandBars(\"Cell\").Controls.Add(Type:=msoControlButton, Before:=1, Temporary:=True)\n\
    b.Caption = \"&Sellar\"\nb.OnAction = \"'\" & ThisWorkbook.Name & \"'!Sella\"\nb.Tag = \"mio\"\n\
    Set m = CommandBars(\"cell\").Controls.Add(msoControlPopup)\nWith m\n.Caption = \"M&ás\"\n.BeginGroup = True\n.Tag = \"mio\"\n\
    With .Controls.Add(Type:=msoControlButton)\n.Caption = \"Uno\"\n.Parameter = \"7\"\n.OnAction = \"Sella\"\n.State = msoButtonDown\nEnd With\n\
    .Controls.Add.Caption = \"Dos\"\nEnd With\nEnd Sub\n\
    Sub Sella()\nRange(\"A1\").Value = CommandBars.ActionControl.Caption & CommandBars.ActionControl.Parameter\nEnd Sub\n\
    Sub Limpia()\nDim c\nFor Each c In Application.CommandBars(\"Cell\").Controls\nIf c.Tag = \"mio\" Then c.Delete\nNext\nEnd Sub\n";

#[test]
fn buttons_go_in_the_cell_menu_run_their_macro_and_are_cleaned() {
    let mut s = session(MENU);
    run(&mut s, "Pon");
    let menu = s.vba_menu("Cell");
    assert_eq!(menu.iter().map(|i| (i.text.as_str(), i.before, i.group)).collect::<Vec<_>>(), [("Sellar", Some(1), false), ("Más", None, true)]);
    let inner = menu[1].items.clone().unwrap();
    assert_eq!(inner.iter().map(|i| (i.text.as_str(), i.pressed)).collect::<Vec<_>>(), [("Uno", true), ("Dos", false)]);
    trigger(&mut s, json!({"control": menu[0].id}));
    assert_eq!(text(&s, "A1"), "&Sellar");
    trigger(&mut s, json!({"control": inner[0].id}));
    assert_eq!(text(&s, "A1"), "Uno7");
    // A button with no macro does nothing; one that isn't there is an error.
    assert_eq!(trigger(&mut s, json!({"control": inner[1].id}))["ran"], Json::Null);
    assert!(s.execute("vba.trigger", json!({"control": 99})).is_err());
    assert_eq!(left(&mut s)["menus"].as_array().unwrap().len(), 4);
    run(&mut s, "Limpia");
    // The menu took what was in it.
    assert_eq!((s.vba_menu("Cell"), left(&mut s)["menus"].clone()), (vec![], json!([])));
}

#[test]
fn a_macro_makes_its_own_bars_and_opens_a_menu() {
    let mut s = session(
        "Sub Pon()\nDim b\nSet b = Application.CommandBars.Add(Name:=\"Mia\", Position:=msoBarTop, Temporary:=True)\n\
         With b.Controls.Add(Type:=msoControlButton)\n.Caption = \"Dos\"\n.OnAction = \"Tic\"\n.FaceId = 59\n.Style = msoButtonIconAndCaption\nEnd With\n\
         b.Controls.Add(Before:=1).Caption = \"Uno\"\nb.Visible = True\n\
         Range(\"A1\") = b.Controls.Count & b.Controls(1).Caption & b.Controls(\"Dos\").Index & TypeName(b) & b.BuiltIn\nEnd Sub\n\
         Sub Menu()\nWith CommandBars.Add(\"Emergente\", msoBarPopup)\n.Controls.Add.Caption = \"Hola\"\n.ShowPopup\nEnd With\nEnd Sub\n\
         Sub Apaga()\nCommandBars(\"Cell\").Enabled = False\nEnd Sub\nSub Enciende()\nCommandBars(\"Cell\").Reset\nEnd Sub\n\
         Sub Borra()\nOn Error Resume Next\nCommandBars(\"Mia\").Delete\nCommandBars(\"Mia\").Delete\nRange(\"A1\") = Err.Number\nEnd Sub\n\
         Sub Negrita()\nRange(\"B2\").Select\nCommandBars.ExecuteMso \"Bold\"\nEnd Sub\n\
         Sub Raro()\nCommandBars.ExecuteMso \"NoHay\"\nEnd Sub\nSub Tic()\nEnd Sub\n",
    );
    run(&mut s, "Pon");
    assert_eq!(text(&s, "A1"), "2Uno2CommandBarFalse");
    let bars = s.vba_toolbars();
    assert_eq!((bars.len(), bars[0].0.as_str(), bars[0].1.len()), (1, "Mia", 2));
    run(&mut s, "Menu");
    assert!(s.take_ui_requests().iter().any(|r| matches!(r, UiRequest::MacroMenu(n) if n == "Emergente")));
    assert_eq!((s.vba_menu("Emergente")[0].text.as_str(), s.vba_toolbars().len()), ("Hola", 1));
    run(&mut s, "Apaga");
    assert!(s.vba_menu_is_off("Cell"));
    run(&mut s, "Enciende");
    assert!(!s.vba_menu_is_off("Cell"));
    run(&mut s, "Borra");
    assert_eq!((text(&s, "A1"), s.vba_toolbars()), ("5".into(), vec![]));
    run(&mut s, "Negrita");
    let d = s.doc().unwrap();
    let sh = d.wb.active().unwrap();
    assert!(d.wb.styles.get(sh.style_id(celdas_core::CellRef::parse("B2").unwrap())).font.bold);
    assert!(s.execute("vba.run", json!({"procedure": "Raro"})).is_err());
    s.close_document(0);
    assert_eq!(s.vba_menu("Emergente"), vec![]);
}
