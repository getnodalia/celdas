// SPDX-License-Identifier: MIT OR Apache-2.0
//! Macros that ask something and wait for the answer, and the variables a project keeps between one
//! macro and the next.

use serde_json::{Value as Json, json};

use crate::{EngineError, Session};

fn workbook(code: &[(&str, &str)]) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("vba.create", json!({"code": ""})).unwrap();
    for (module, source) in code {
        let r = s.execute("vba.save", json!({"module": module, "code": source})).unwrap();
        assert_eq!(r["errors"], json!([]), "{module}");
    }
    s
}

fn text(s: &Session, a1: &str) -> String {
    let d = s.doc().unwrap();
    crate::display::value_text(&d.wb, d.wb.active().unwrap(), celdas_core::CellRef::parse(a1).unwrap())
}

fn ask(s: &mut Session, procedure: &str) -> Json {
    s.execute("vba.run", json!({"procedure": procedure, "ask": true})).unwrap()
}

fn answer(s: &mut Session, a: impl Into<Json>) -> Json {
    s.execute("vba.answer", json!({"answer": a.into()})).unwrap()
}

fn steps(s: &Session) -> usize {
    s.doc().unwrap().undo.len()
}

const BOXES: &str = "Sub Main()\n\
    Range(\"A1\").Value = Range(\"A1\").Value + 1\n\
    MsgBox \"Hola\", vbInformation, \"Aviso\"\n\
    If MsgBox(\"¿Seguir?\", vbYesNo + vbQuestion + vbDefaultButton2, \"Pregunta\") = vbYes Then\n\
    Range(\"A2\").Value = InputBox(\"Nombre\", \"Datos\", \"Ana\")\n\
    MsgBox \"Hecho\"\n\
    Else\n\
    Range(\"A2\").Value = \"no\"\n\
    End If\n\
    End Sub\n";

#[test]
fn a_macro_waits_for_each_answer_and_stays_one_step() {
    let mut s = workbook(&[("Module1", BOXES)]);
    let before = steps(&s);
    let q = ask(&mut s, "Main")["asking"].clone();
    assert_eq!(
        (q["kind"].as_str(), q["text"].as_str(), &q["buttons"], q["default"].as_str(), q["icon"].as_str()),
        (Some("message"), Some("¿Seguir?"), &json!(["yes", "no"]), Some("no"), Some("question"))
    );
    assert_eq!(q["messages"], json!([{"title": "Aviso", "text": "Hola", "icon": "information"}]));
    assert_eq!(s.vba_question(), Some(&q));
    assert_eq!(text(&s, "A1"), "1", "what it did so far shows");
    // The workbook waits: nothing else changes it, but it can be looked at.
    assert!(matches!(s.execute("cell.set", json!({"cell": "B1", "input": "1"})), Err(EngineError::Disabled(..))));
    s.execute("selection.set", json!({"range": "C3"})).unwrap();
    // A wrong answer leaves the question where it was.
    assert!(matches!(s.execute("vba.answer", json!({"answer": "cancel"})), Err(EngineError::BadParams { .. })));
    assert!(matches!(s.execute("vba.answer", json!({})), Err(EngineError::BadParams { .. })));

    let q = answer(&mut s, "yes");
    assert_eq!((q["command"].as_str(), q["asking"]["kind"].as_str(), q["asking"]["default"].as_str()), (Some("vba.run"), Some("input"), Some("Ana")));
    assert_eq!(q["asking"]["messages"], json!([]), "Hola was already told");
    let done = answer(&mut s, "Eva");
    assert_eq!((&done["procedure"], &done["command"]), (&json!("Main"), &json!("vba.run")));
    assert_eq!(done["messages"], json!([{"title": "", "text": "Hecho", "icon": null}]));
    assert_eq!((text(&s, "A1"), text(&s, "A2")), ("1".into(), "Eva".into()), "its changes are applied once");
    assert_eq!((steps(&s), s.vba_question()), (before + 1, None));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!((text(&s, "A1"), text(&s, "A2")), (String::new(), String::new()));
    assert!(s.execute("vba.answer", json!({"answer": "yes"})).is_err(), "nothing asks any more");
}

#[test]
fn a_question_can_be_cancelled_or_the_macro_stopped() {
    let mut s = workbook(&[("Module1", BOXES)]);
    let before = steps(&s);
    ask(&mut s, "Main");
    answer(&mut s, "yes");
    answer(&mut s, Json::Null);
    assert_eq!((text(&s, "A1"), text(&s, "A2")), ("1".into(), String::new()));
    s.execute("edit.undo", json!({})).unwrap();
    ask(&mut s, "Main");
    let r = s.execute("vba.answer", json!({"stop": true})).unwrap();
    assert_eq!(r, json!({"command": "vba.run", "stopped": true}));
    assert_eq!((text(&s, "A1"), steps(&s)), (String::new(), before));
    s.execute("cell.set", json!({"cell": "B1", "input": "1"})).unwrap();
}

#[test]
fn nobody_there_takes_the_default_answers() {
    let mut s = workbook(&[("Module1", BOXES)]);
    let r = s.execute("vba.run", json!({"procedure": "Main"})).unwrap();
    assert_eq!(text(&s, "A2"), "no");
    assert_eq!(r["messages"].as_array().map(Vec::len), Some(2));
    // Nor does a macro run by a script, even when somebody is there.
    s.vba_interactive = true;
    let token = s.group_begin("Script").unwrap();
    s.execute("vba.run", json!({"procedure": "Main"})).unwrap();
    s.group_end(token).unwrap();
    assert_eq!((text(&s, "A1"), s.vba_question()), ("2".into(), None));
    assert!(s.execute("vba.run", json!({"procedure": "Main"})).unwrap().get("asking").is_some());
}

#[test]
fn an_error_after_an_answer_takes_everything_back() {
    let code = "Sub Main()\nRange(\"A1\").Value = 1\nRange(\"A2\").Value = 10 / InputBox(\"Entre\")\nEnd Sub\n";
    let mut s = workbook(&[("Module1", code)]);
    let before = steps(&s);
    ask(&mut s, "Main");
    let e = s.execute("vba.answer", json!({"answer": "0"})).unwrap_err().to_string();
    assert!(e.contains("Division by zero"), "{e}");
    assert_eq!((text(&s, "A1"), steps(&s), s.vba_question()), (String::new(), before, None));
}

#[test]
fn on_error_resume_next_does_not_swallow_a_question() {
    let code = "Sub Main()\nOn Error Resume Next\nRange(\"A1\").Value = InputBox(\"a\")\nRange(\"A2\").Value = Err.Number\nEnd Sub\n";
    let mut s = workbook(&[("Module1", code)]);
    assert_eq!(ask(&mut s, "Main")["asking"]["text"], "a");
    answer(&mut s, "x");
    assert_eq!((text(&s, "A1"), text(&s, "A2")), ("x".into(), "0".into()));
}

#[test]
fn application_input_box_checks_its_type() {
    let code = "Sub Main()\nDim r As Range, n\n\
        n = Application.InputBox(\"Número\", \"T\", 5, Type:=1)\n\
        Range(\"A1\").Value = TypeName(n) & n\n\
        Set r = Application.InputBox(\"Celdas\", Type:=8)\n\
        Range(\"A2\").Value = r.Address & r.Cells.Count\n\
        n = Application.InputBox(\"Texto\")\n\
        Range(\"A3\").Value = TypeName(n)\nEnd Sub\n";
    let mut s = workbook(&[("Module1", code)]);
    let q = ask(&mut s, "Main")["asking"].clone();
    assert_eq!((&q["kind"], &q["type"], &q["default"]), (&json!("value"), &json!(1), &json!("5")));
    let e = s.execute("vba.answer", json!({"answer": "hola"})).unwrap_err().to_string();
    assert!(e.contains("The number is not valid."), "{e}");
    answer(&mut s, "=2*3.5");
    assert!(s.execute("vba.answer", json!({"answer": "no es"})).is_err());
    answer(&mut s, "$B$2:$C$4,E1");
    answer(&mut s, Json::Null);
    assert_eq!((text(&s, "A1"), text(&s, "A2"), text(&s, "A3")), ("Double7".into(), "$B$2:$C$4,$E$17".into(), "Boolean".into()));
}

#[test]
fn files_are_picked_and_a_file_is_written_once() {
    let dir = std::env::temp_dir().join(format!("celdas-ask-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("log.txt");
    let code = format!(
        "Sub Main()\nDim f, d As FileDialog\n\
        Open \"{}\" For Append As #1\nPrint #1, \"uno\"\nClose #1\n\
        f = Application.GetOpenFilename(\"Texto (*.txt),*.txt;*.csv,Todo,*.*\", 2, \"Abrir\", , True)\n\
        Range(\"A1\").Value = LBound(f) & UBound(f) & f(2)\n\
        Range(\"A2\").Value = Application.GetSaveAsFilename(\"b.csv\")\n\
        Set d = Application.FileDialog(msoFileDialogFolderPicker)\n\
        d.Title = \"Carpeta\"\n\
        If d.Show = -1 Then Range(\"A3\").Value = d.SelectedItems(1) & d.SelectedItems.Count\n\
        With Application.FileDialog(msoFileDialogFilePicker)\n.Filters.Clear\n.Filters.Add \"Libros\", \"*.xlsx; *.xlsm\"\n.AllowMultiSelect = False\n\
        Range(\"A4\").Value = \"n\" & .Show & .SelectedItems.Count\nEnd With\nEnd Sub\n",
        log.display()
    );
    let mut s = workbook(&[("Module1", &code)]);
    let q = ask(&mut s, "Main")["asking"].clone();
    assert_eq!((&q["kind"], &q["multiple"], &q["filter"], &q["title"]), (&json!("openFile"), &json!(true), &json!(2), &json!("Abrir")));
    assert_eq!(q["filters"], json!([{"name": "Texto (*.txt)", "patterns": ["*.txt", "*.csv"]}, {"name": "Todo", "patterns": ["*.*"]}]));
    let q = answer(&mut s, json!(["/a/1.txt", "/a/2.txt"]))["asking"].clone();
    assert_eq!((&q["kind"], &q["name"]), (&json!("saveFile"), &json!("b.csv")));
    let q = answer(&mut s, Json::Null)["asking"].clone();
    assert_eq!((&q["kind"], &q["title"]), (&json!("folder"), &json!("Carpeta")));
    let q = answer(&mut s, "/a")["asking"].clone();
    assert_eq!(
        (&q["kind"], &q["multiple"], &q["filters"]),
        (&json!("openFile"), &json!(false), &json!([{"name": "Libros", "patterns": ["*.xlsx", "*.xlsm"]}]))
    );
    answer(&mut s, Json::Null);
    let got: Vec<String> = ["A1", "A2", "A3", "A4"].iter().map(|c| text(&s, c)).collect();
    assert_eq!(got, ["12/a/2.txt", "FALSE", "/a1", "n00"]);
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1, "five runs, one line");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn variables_last_from_one_macro_to_the_next() {
    let a = "Private n As Long\nPublic shared As String\n\
        Sub Count()\nStatic k As Long\nn = n + 1: k = k + 2\nRange(\"A1\").Value = n & \"x\" & k\nshared = shared & \"x\"\nEnd Sub\n\
        Sub Fail()\nn = 100\nErr.Raise 5\nEnd Sub\nSub Finish()\nEnd\nEnd Sub\n\
        Sub Wait()\nn = n + 1\nMsgBox \"?\", vbOKCancel\nRange(\"A1\").Value = n\nEnd Sub\n";
    let mut s = workbook(&[("Module1", a), ("Module2", "Private n As Long\nSub Other()\nn = n + 10\nRange(\"A2\").Value = n & shared\nEnd Sub\n")]);
    let run = |s: &mut Session, p: &str| s.execute("vba.run", json!({"procedure": p}));
    run(&mut s, "Count").unwrap();
    run(&mut s, "Count").unwrap();
    run(&mut s, "Other").unwrap();
    assert_eq!((text(&s, "A1"), text(&s, "A2")), ("2x4".into(), "10xx".into()));
    let r = s.execute("vba.immediate", json!({"text": "?shared"})).unwrap();
    assert_eq!(r["output"], json!(["xx"]));
    // A question runs the macro twice but counts once, and stopping it clears them.
    ask(&mut s, "Wait");
    answer(&mut s, "ok");
    assert_eq!(text(&s, "A1"), "3");
    // Undo takes back cells, never variables.
    s.execute("edit.undo", json!({})).unwrap();
    run(&mut s, "Count").unwrap();
    assert_eq!(text(&s, "A1"), "4x6");
    // An error nobody handles, `End` and an edit of the code start them afresh.
    assert!(run(&mut s, "Fail").is_err());
    run(&mut s, "Count").unwrap();
    assert_eq!(text(&s, "A1"), "1x2");
    run(&mut s, "Finish").unwrap();
    run(&mut s, "Count").unwrap();
    assert_eq!(text(&s, "A1"), "1x2");
    s.execute("vba.save", json!({"module": "Module3", "code": "Sub Z()\nEnd Sub\n"})).unwrap();
    run(&mut s, "Count").unwrap();
    assert_eq!(text(&s, "A1"), "1x2");
}

#[test]
fn an_event_that_asks_joins_the_commands_step_once_answered() {
    let code = "Private Sub Worksheet_Change(ByVal Target As Range)\nApplication.EnableEvents = False\n\
        If MsgBox(\"¿Vale?\", vbYesNo) = vbNo Then Target.ClearContents Else Range(\"B1\").Value = \"ok\"\n\
        Application.EnableEvents = True\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", code)]);
    s.vba_interactive = true;
    let before = steps(&s);
    let r = s.execute("cell.set", json!({"cell": "A1", "input": "7"})).unwrap();
    assert_eq!(r["vbaEvents"]["asking"]["text"], "¿Vale?");
    let r = answer(&mut s, "yes");
    assert_eq!(r["command"], "events");
    assert_eq!((text(&s, "A1"), text(&s, "B1"), steps(&s)), ("7".into(), "ok".into(), before + 1));
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!((text(&s, "A1"), text(&s, "B1")), (String::new(), String::new()));
    // The next one is asked again, and events were left on.
    s.execute("cell.set", json!({"cell": "A1", "input": "8"})).unwrap();
    answer(&mut s, "no");
    assert_eq!((text(&s, "A1"), text(&s, "B1")), (String::new(), String::new()));
    assert!(!s.vba_events_off);
}

#[test]
fn before_close_asks_and_the_close_goes_on_after_the_answer() {
    let code = "Private Sub Workbook_BeforeClose(Cancel As Boolean)\nIf MsgBox(\"¿Cerrar?\", vbYesNo) = vbNo Then Cancel = True\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", code)]);
    s.vba_interactive = true;
    let close = json!({"force": true});
    assert!(matches!(s.execute("file.close", close.clone()), Err(EngineError::Asking)));
    assert!(s.execute("vba.answer", json!({"answer": "no"})).unwrap_err().to_string().contains("was not closed"));
    assert_eq!((s.documents().len(), s.take_vba_goes_on()), (1, None));
    assert!(matches!(s.execute("file.close", close.clone()), Err(EngineError::Asking)));
    assert_eq!(answer(&mut s, "yes")["goesOn"], "file.close");
    let (id, params) = s.take_vba_goes_on().unwrap();
    assert_eq!((id.as_str(), &params), ("file.close", &close));
    s.execute(&id, params).unwrap();
    assert!(s.documents().is_empty());
}

#[test]
fn before_print_asks_once_and_only_for_the_command_it_let_go_on() {
    let code = "Private Sub Workbook_BeforePrint(Cancel As Boolean)\nIf MsgBox(\"¿Imprimir?\", vbOKCancel) = vbCancel Then Cancel = True\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", code)]);
    s.vba_interactive = true;
    assert!(matches!(s.execute("file.print", json!({})), Err(EngineError::Asking)));
    answer(&mut s, "ok");
    let (id, params) = s.take_vba_goes_on().unwrap();
    assert!(!matches!(s.execute(&id, params.clone()), Err(EngineError::Asking)));
    assert!(matches!(s.execute(&id, params), Err(EngineError::Asking)), "the next one asks again");
    answer(&mut s, "ok");
    s.execute("cell.set", json!({"cell": "A1", "input": "1"})).unwrap();
    assert!(matches!(s.execute("file.print", json!({})), Err(EngineError::Asking)), "another command uses the pass up");
}

#[test]
fn closing_the_workbook_drops_its_question() {
    let mut s = workbook(&[("Module1", BOXES)]);
    ask(&mut s, "Main");
    s.execute("file.close", json!({"force": true})).unwrap();
    assert_eq!(s.vba_question(), None);
    s.new_workbook();
    s.execute("cell.set", json!({"cell": "A1", "input": "1"})).unwrap();
}

#[test]
fn the_debugger_asks_too() {
    let mut s = workbook(&[("Module1", BOXES)]);
    let debug = |s: &mut Session, p: Json| s.execute("vba.debug", p).unwrap();
    assert_eq!(debug(&mut s, json!({"action": "start", "procedure": "Main", "ask": true}))["state"], "paused");
    let r = debug(&mut s, json!({"action": "step", "kind": "continue"}));
    assert_eq!((&r["state"], &r["asking"]["text"]), (&json!("asking"), &json!("¿Seguir?")));
    assert!(matches!(s.execute("vba.debug", json!({"action": "step"})), Err(EngineError::Asking)));
    assert_eq!(answer(&mut s, "yes")["asking"]["kind"], "input");
    let r = answer(&mut s, "Eva");
    assert_eq!((&r["state"], &r["command"]), (&json!("finished"), &json!("vba.debug")));
    assert_eq!((text(&s, "A1"), text(&s, "A2")), ("1".into(), "Eva".into()));
}
