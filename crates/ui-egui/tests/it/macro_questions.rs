//! What a running VBA macro asks: the boxes of `MsgBox`, `InputBox`, `Application.InputBox` and
//! the file pickers, and what each answer does.

use std::cell::RefCell;
use std::rc::Rc;

use celdas_engine::Session;
use celdas_engine::core::CellRef;
use celdas_ui_egui::{Services, SheetApp, macro_ui};
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use serde_json::{Value as Json, json};

type Harness = egui_kittest::Harness<'static, SheetApp>;

fn harness(modules: &[(&str, &str)], services: Services) -> Harness {
    let mut session = Session::new();
    session.new_workbook();
    session.execute("vba.create", json!({"code": ""})).unwrap();
    for (module, code) in modules {
        session.execute("vba.save", json!({"module": module, "code": code})).unwrap();
    }
    let app = SheetApp::new(session, services);
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1280.0, 800.0)).build_ui_state(
        |ui, app: &mut SheetApp| {
            let ctx = ui.ctx().clone();
            app.logic(&ctx);
            app.ui(ui);
        },
        app,
    );
    h.run_steps(4);
    h
}

/// A workbook with `code` in Sub Main, which was just run by hand.
fn running(code: &str, services: Services) -> Harness {
    let mut h = harness(&[("Module1", &format!("Sub Main()\n{code}\nEnd Sub\n"))], services);
    run(&mut h);
    h
}

fn run(h: &mut Harness) {
    macro_ui::call(h.state_mut(), "Run Macro", "vba.run", json!({"procedure": "Main"}));
    h.run_steps(4);
}

fn cell(h: &Harness, a: &str) -> String {
    let at = CellRef::parse(a).unwrap_or_default();
    h.state().session.active().and_then(|d| d.wb.active().map(|s| s.value(at).display())).unwrap_or_default()
}

fn key(h: &mut Harness, key: Key) {
    h.input_mut().events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(4);
}

fn write(h: &mut Harness, text: &str) {
    h.input_mut().events.push(Event::Text(text.into()));
    h.run_steps(3);
}

fn click(h: &mut Harness, label: &str) {
    // The formula bar has a Cancel too; the box is drawn after it.
    h.get_all_by_label(label).last().unwrap().click();
    h.run_steps(4);
}

fn asks(h: &Harness) -> Option<&Json> {
    h.state().session.vba_question()
}

#[test]
fn a_choice_waits_for_its_button() {
    let code = "Range(\"A1\").Value = 1\nIf MsgBox(\"Borrar?\", vbYesNoCancel + vbQuestion + vbDefaultButton2, \"Limpieza\") = vbYes Then\nRange(\"A2\").Value = \"si\"\nElse\nRange(\"A2\").Value = \"no\"\nEnd If";
    let mut h = running(code, Services::default());
    assert!(asks(&h).is_some());
    assert_eq!((cell(&h, "A1"), cell(&h, "A2")), ("1".into(), String::new()), "what it did before asking shows");
    for label in ["Limpieza", "Borrar?", "Yes", "No", "Cancel", "Stop Macro"] {
        assert!(h.query_all_by_label(label).next().is_some(), "{label} is missing");
    }
    click(&mut h, "Yes");
    assert!(asks(&h).is_none());
    assert_eq!(cell(&h, "A2"), "si");
    // One step to undo, whatever it asked.
    h.state_mut().run("edit.undo", json!({})).unwrap();
    assert_eq!((cell(&h, "A1"), cell(&h, "A2")), (String::new(), String::new()));
    // Enter is the button the macro proposed.
    run(&mut h);
    key(&mut h, Key::Enter);
    assert!(asks(&h).is_none());
    assert_eq!(cell(&h, "A2"), "no");
}

#[test]
fn escape_answers_only_where_there_is_a_cancel() {
    let mut h = running("Range(\"A1\").Value = MsgBox(\"?\", vbYesNo)\nRange(\"A2\").Value = MsgBox(\"?\", vbOKCancel)", Services::default());
    key(&mut h, Key::Escape);
    assert_eq!(asks(&h).unwrap()["buttons"], json!(["yes", "no"]));
    click(&mut h, "No");
    assert_eq!(asks(&h).unwrap()["buttons"], json!(["ok", "cancel"]));
    key(&mut h, Key::Escape);
    assert_eq!((cell(&h, "A1"), cell(&h, "A2")), ("7".into(), "2".into()));
}

#[test]
fn what_it_says_comes_before_what_it_asks_one_at_a_time() {
    let mut h = running(
        "MsgBox \"uno\"\nMsgBox \"dos\", vbCritical, \"Aviso\"\nRange(\"A1\").Value = InputBox(\"Nombre\")\nMsgBox \"fin\"",
        Services::default(),
    );
    let message = |h: &Harness| h.state().message.clone().map(|(t, m)| format!("{t}: {m}"));
    assert_eq!(message(&h).as_deref(), Some("Celdas: uno"));
    assert!(h.query_by_label("Nombre").is_none(), "the question waits");
    key(&mut h, Key::Enter);
    assert_eq!(message(&h).as_deref(), Some("Aviso: dos"));
    key(&mut h, Key::Enter);
    assert_eq!(message(&h), None);
    write(&mut h, "Ana");
    key(&mut h, Key::Enter);
    assert_eq!(cell(&h, "A1"), "Ana");
    assert_eq!(message(&h).as_deref(), Some("Celdas: fin"), "what was already read is not said again");
}

#[test]
fn a_typed_answer_replaces_the_one_proposed_and_cancel_gives_none() {
    let code =
        "Range(\"A1\").Value = InputBox(\"Ciudad\", \"Datos\", \"Sevilla\")\nRange(\"A2\").Value = \"[\" & InputBox(\"Otra\", , \"Madrid\") & \"]\"";
    let mut h = running(code, Services::default());
    write(&mut h, "Cádiz");
    click(&mut h, "OK");
    click(&mut h, "Cancel");
    assert_eq!((cell(&h, "A1"), cell(&h, "A2")), ("Cádiz".into(), "[]".into()));
}

#[test]
fn a_number_that_is_none_is_asked_again() {
    let mut h = running("Range(\"A1\").Value = Application.InputBox(\"Cuantos\", Type:=1) * 2", Services::default());
    write(&mut h, "muchos");
    key(&mut h, Key::Enter);
    assert!(asks(&h).is_some());
    assert!(h.query_by_label("The number is not valid.").is_some());
    h.input_mut().events.push(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
    write(&mut h, "21");
    key(&mut h, Key::Enter);
    assert_eq!(cell(&h, "A1"), "42");
}

#[test]
fn cells_are_picked_on_the_sheet() {
    let code = "Dim r As Range\nSet r = Application.InputBox(\"Donde\", Type:=8)\nr.Value = \"aqui\"\nRange(\"F1\").Value = r.Address";
    let mut h = running(code, Services::default());
    let grid = h.state().grid.cells_rect.unwrap();
    let at = grid.left_top() + egui::vec2(100.0, 50.0);
    h.input_mut().events.push(Event::PointerMoved(at));
    for pressed in [true, false] {
        h.input_mut().events.push(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(2);
    }
    let picked = h.state().session.active().unwrap().selection.active;
    assert_ne!(picked, CellRef::default(), "the sheet can be clicked while the box is open");
    click(&mut h, "OK");
    assert!(asks(&h).is_none(), "{:?}", h.state().message);
    assert_eq!(cell(&h, &picked.a1()), "aqui");
    assert_eq!(cell(&h, "F1").replace('$', ""), picked.a1());
}

#[test]
fn a_file_is_picked_with_the_system_dialog() {
    let seen: Rc<RefCell<Vec<Json>>> = Rc::default();
    let log = seen.clone();
    let services = Services {
        pick_files: Some(Box::new(move |q| {
            log.borrow_mut().push(q.clone());
            (q["kind"] == "openFile").then(|| vec!["/tmp/datos.csv".to_string()])
        })),
        ..Default::default()
    };
    let code = "Range(\"A1\").Value = Application.GetOpenFilename(\"Texto (*.csv),*.csv\", , \"Abrir\")\nRange(\"A2\").Value = Application.GetSaveAsFilename(\"copia.xlsx\")";
    let h = running(code, services);
    assert_eq!((cell(&h, "A1").as_str(), cell(&h, "A2").as_str()), ("/tmp/datos.csv", "FALSE"));
    let seen = seen.borrow();
    assert_eq!(seen.len(), 2, "each is asked once");
    assert_eq!((&seen[0]["title"], &seen[0]["filters"][0]["patterns"]), (&json!("Abrir"), &json!(["*.csv"])));
    // Without one, a path is typed.
    let mut h = running("Range(\"A1\").Value = Application.GetOpenFilename()", Services::default());
    write(&mut h, "/tmp/otro.csv");
    key(&mut h, Key::Enter);
    assert_eq!(cell(&h, "A1"), "/tmp/otro.csv");
}

#[test]
fn stopping_takes_back_what_the_macro_did() {
    let mut h = running("Range(\"A1\").Value = 1\nDo\nLoop Until InputBox(\"Clave\") = \"x\"", Services::default());
    key(&mut h, Key::Enter);
    assert!(asks(&h).is_some(), "it asks until it likes the answer");
    click(&mut h, "Stop Macro");
    assert!(asks(&h).is_none());
    assert_eq!(cell(&h, "A1"), "");
    h.state_mut().run("cell.set", json!({"cell": "A1", "input": "7"})).unwrap();
}

#[test]
fn a_macro_that_asks_before_saving_or_closing_goes_on_with_it() {
    let dir = std::env::temp_dir().join(format!("celdas-asks-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("libro.xlsm");
    let code = "Private Sub Workbook_BeforeSave(ByVal SaveAsUI As Boolean, Cancel As Boolean)\nIf MsgBox(\"Guardar?\", vbYesNo) = vbNo Then Cancel = True\nEnd Sub\n";
    let mut h = harness(&[("ThisWorkbook", code)], Services::default());
    let save = json!({"path": path.to_string_lossy()});
    h.state_mut().run_or_alert("file.saveAs", save.clone());
    h.run_steps(3);
    assert!(h.state().message.is_none() && !path.exists(), "nothing before the answer");
    click(&mut h, "No");
    assert!(h.state().message.is_some() && !path.exists());
    key(&mut h, Key::Enter);
    h.state_mut().run_or_alert("file.saveAs", save);
    h.run_steps(3);
    click(&mut h, "Yes");
    assert!(path.exists(), "{:?}", h.state().message);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_double_click_edits_once_the_macro_lets_it() {
    let code = "Private Sub Worksheet_BeforeDoubleClick(ByVal Target As Range, Cancel As Boolean)\nCancel = (MsgBox(\"Editar?\", vbYesNo) = vbNo)\nEnd Sub\n";
    let mut h = harness(&[("Sheet1", code)], Services::default());
    let at = h.state().grid.cells_rect.unwrap().left_top() + egui::vec2(100.0, 50.0);
    let double = |h: &mut Harness| {
        for pressed in [true, false, true, false] {
            h.input_mut().events.push(Event::PointerMoved(at));
            h.input_mut().events.push(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            h.run_steps(2);
        }
        h.run_steps(2);
    };
    double(&mut h);
    assert!(
        asks(&h).is_some() && h.state().editor.is_none(),
        "{:?} {:?} {:?} {:?}",
        asks(&h),
        h.state().message,
        h.state().editor.is_some(),
        h.state().session.active().map(|d| d.selection.active)
    );
    click(&mut h, "No");
    assert!(asks(&h).is_none() && h.state().editor.is_none());
    double(&mut h);
    click(&mut h, "Yes");
    assert!(h.state().editor.is_some());
}

#[test]
fn a_programmatic_run_never_opens_a_box() {
    let mut h = harness(&[("Module1", "Sub Main()\nRange(\"A1\").Value = MsgBox(\"?\", vbYesNo)\nEnd Sub\n")], Services::default());
    let ctx = h.ctx.clone();
    let call = |h: &mut Harness, params: Json| {
        let _ = celdas_ui_egui::control::handle(h.state_mut(), &ctx, "engine.execute", &json!({"command": "vba.run", "params": params}));
    };
    call(&mut h, json!({"procedure": "Main"}));
    assert!(asks(&h).is_none());
    assert_eq!(cell(&h, "A1"), "6");
    call(&mut h, json!({"procedure": "Main", "ask": true}));
    assert!(asks(&h).is_some());
}
