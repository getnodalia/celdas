// SPDX-License-Identifier: MIT OR Apache-2.0
//! Event procedures: what sets each one off, from a macro and from a person's command, and that a
//! workbook from a file runs none of them before it is allowed to.

use serde_json::{Value as Json, json};

use crate::{EngineError, Session, Trust, UiRequest};

/// A workbook with sheets Sheet1 and Ventas (code name Sheet2) and this code: (module, source).
fn workbook(code: &[(&str, &str)]) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.insertSheet", json!({"name": "Ventas"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
    s.execute("vba.create", json!({"code": ""})).unwrap();
    for (module, source) in code {
        let r = s.execute("vba.save", json!({"module": module, "code": source})).unwrap();
        assert_eq!(r["errors"], json!([]), "{module}");
    }
    s
}

fn text(s: &Session, sheet: usize, a1: &str) -> String {
    let d = s.doc().unwrap();
    let sh = d.wb.sheet(sheet).unwrap();
    crate::display::value_text(&d.wb, sh, celdas_core::CellRef::parse(a1).unwrap())
}

fn set(s: &mut Session, cell: &str, input: &str) -> Json {
    s.execute("cell.set", json!({"cell": cell, "input": input})).unwrap()
}

/// A handler that notes in column H of the sheet Ventas what it was told, one line per call.
const LOG: &str = "Public Sub Note(t As String)\n\
    Application.EnableEvents = False\n\
    Dim n As Long\n\
    n = ThisWorkbook.Worksheets(\"Ventas\").Range(\"H1\").Value + 1\n\
    ThisWorkbook.Worksheets(\"Ventas\").Range(\"H1\").Value = n\n\
    ThisWorkbook.Worksheets(\"Ventas\").Cells(n + 1, 8).Value = t\n\
    Application.EnableEvents = True\n\
End Sub\n";

fn log(s: &Session) -> Vec<String> {
    let ventas = s.doc().unwrap().wb.sheets.iter().position(|sh| sh.name == "Ventas").unwrap();
    let n: usize = text(s, ventas, "H1").parse().unwrap_or(0);
    (0..n).map(|i| text(s, ventas, &format!("H{}", i + 2))).collect()
}

#[test]
fn a_typed_value_runs_worksheet_change_and_one_undo_takes_both_back() {
    let code = "Private Sub Worksheet_Change(ByVal Target As Range)\n\
        If Not Intersect(Target, Range(\"A1:A10\")) Is Nothing Then\n\
        Application.EnableEvents = False\n\
        Target.Offset(0, 1).Value = Target.Value * 2\n\
        Application.EnableEvents = True\n\
        End If\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", code)]);
    let before = s.doc().unwrap().undo.len();
    let r = set(&mut s, "A3", "21");
    assert_eq!(r["vbaEvents"]["ran"], json!(["sheet1.worksheet_change"]));
    assert_eq!(text(&s, 0, "B3"), "42");
    assert_eq!(s.doc().unwrap().undo.len(), before + 1, "the handler's change joins the edit's step");
    s.execute("edit.undo", json!({})).unwrap();
    assert_eq!((text(&s, 0, "A3"), text(&s, 0, "B3")), (String::new(), String::new()));
    s.execute("edit.redo", json!({})).unwrap();
    assert_eq!((text(&s, 0, "A3"), text(&s, 0, "B3")), ("21".into(), "42".into()));
    // Outside its cells the handler does nothing.
    set(&mut s, "C1", "5");
    assert_eq!(text(&s, 0, "D1"), "");
}

#[test]
fn each_thing_that_happens_sets_off_its_own_procedures_in_order() {
    let book = "Private Sub Workbook_SheetChange(ByVal Sh As Object, ByVal Target As Range)\nNote \"wb change \" & Sh.Name & \" \" & Target.Address\nEnd Sub\n\
        Private Sub Workbook_SheetActivate(ByVal Sh As Object)\nNote \"wb on \" & Sh.Name\nEnd Sub\n\
        Private Sub Workbook_SheetSelectionChange(ByVal Sh As Object, ByVal Target As Range)\nNote \"wb select \" & Target.Address\nEnd Sub\n\
        Private Sub Workbook_NewSheet(ByVal Sh As Object)\nNote \"new \" & Sh.Name\nEnd Sub\n";
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\nNote \"change \" & Target.Address\nEnd Sub\n\
        Private Sub Worksheet_Deactivate()\nNote \"off\"\nEnd Sub\nPrivate Sub Worksheet_Activate()\nNote \"on\"\nEnd Sub\n\
        Private Sub Worksheet_SelectionChange(ByVal Target As Range)\nNote \"select \" & Target.Address & \" \" & Target.Count\nEnd Sub\n";
    let mut s = workbook(&[("Module1", LOG), ("ThisWorkbook", book), ("Sheet1", sheet)]);
    set(&mut s, "B2", "1");
    s.execute("selection.set", json!({"range": "C1:C3"})).unwrap();
    // A format is not a change of the cell; clearing it is.
    s.execute("home.bold", json!({"range": "B2"})).unwrap();
    s.execute("range.setValues", json!({"range": "D1", "values": [[1, 2], [3, 4]]})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Ventas"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
    // A new name for the active sheet is not a change of sheet.
    s.execute("sheet.rename", json!({"sheet": "Sheet1", "name": "Uno"})).unwrap();
    assert_eq!(
        log(&s),
        [
            "change $B$2",
            "wb change Sheet1 $B$2",
            "select $C$1:$C$3 3",
            "wb select $C$1:$C$3",
            "change $D$1:$E$2",
            "wb change Sheet1 $D$1:$E$2",
            "off",
            "wb on Ventas",
            "on",
            "wb on Sheet1",
        ]
    );
    s.execute("home.insertSheet", json!({"name": "Tres"})).unwrap();
    assert!(log(&s).contains(&"new Tres".to_string()), "{:?}", log(&s));
}

#[test]
fn a_formula_that_only_calculates_again_is_not_a_change() {
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\nNote Target.Address\nEnd Sub\n";
    let mut s = workbook(&[("Module1", LOG), ("Sheet1", sheet)]);
    set(&mut s, "B1", "=A1*2");
    set(&mut s, "A1", "4");
    // The value it already had, typed again, is one.
    set(&mut s, "A1", "4");
    assert_eq!(log(&s), ["$B$1", "$A$1", "$A$1"]);
}

#[test]
fn a_macros_writes_run_the_handler_before_its_next_statement() {
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\n\
        If Target.Column = 1 Then Target.Offset(0, 1).Value = \"visto \" & Target.Value\nEnd Sub\n";
    let module = "Sub M()\nRange(\"A1\").Value = 7\nRange(\"C1\").Value = Range(\"B1\").Value\n\
        Application.EnableEvents = False\nRange(\"A2\").Value = 8\nApplication.EnableEvents = True\n\
        Range(\"A5:A6\").ClearContents\nEnd Sub\n";
    let mut s = workbook(&[("Module1", module), ("Sheet1", sheet)]);
    let undo = s.doc().unwrap().undo.len();
    s.execute("vba.run", json!({"procedure": "M"})).unwrap();
    assert_eq!(text(&s, 0, "C1"), "visto 7");
    assert_eq!(text(&s, 0, "B2"), "", "events were off");
    assert_eq!(s.doc().unwrap().undo.len(), undo + 1);
}

#[test]
fn events_left_off_stay_off_until_a_macro_turns_them_on() {
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\nNote Target.Address\nEnd Sub\n";
    let module = format!("{LOG}Sub Off()\nApplication.EnableEvents = False\nEnd Sub\nSub Turn()\nApplication.EnableEvents = True\nEnd Sub\n");
    let mut s = workbook(&[("Module1", &module), ("Sheet1", sheet)]);
    s.execute("vba.run", json!({"procedure": "Off"})).unwrap();
    assert!(set(&mut s, "A1", "1").get("vbaEvents").is_none());
    assert_eq!(s.execute("vba.list", json!({})).unwrap()["events"]["on"], false);
    s.execute("vba.run", json!({"procedure": "Turn"})).unwrap();
    set(&mut s, "A1", "2");
    assert_eq!(log(&s).len(), 1);
}

#[test]
fn a_handler_that_sets_itself_off_ends() {
    // One write per call stops by depth; two would double each time and are stopped by count.
    let one = "Private Sub Worksheet_Change(ByVal Target As Range)\nRange(\"Z1\").Value = Range(\"Z1\").Value + 1\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", one)]);
    set(&mut s, "A1", "1");
    let n: u32 = text(&s, 0, "Z1").parse().unwrap();
    assert!((2..100).contains(&n), "{n}");
    let two = "Private Sub Worksheet_Change(ByVal Target As Range)\nRange(\"Z1\").Value = 1\nRange(\"Z2\").Value = 1\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", two)]);
    let r = set(&mut s, "A1", "1");
    assert!(r["vbaEvents"]["error"].as_str().unwrap().contains("setting itself off"), "{r}");
    assert_eq!((text(&s, 0, "A1"), text(&s, 0, "Z1")), ("1".into(), String::new()), "the edit stays, the handler's changes go");
}

#[test]
fn a_failing_handler_leaves_the_edit_and_says_where() {
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\nRange(\"B1\").Value = 1\nRange(\"C1\").Value = 1 / 0\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", sheet)]);
    let undo = s.doc().unwrap().undo.len();
    let r = set(&mut s, "A1", "9");
    assert!(r["vbaEvents"]["error"].as_str().unwrap().contains("Division by zero"), "{r}");
    assert_eq!((text(&s, 0, "A1"), text(&s, 0, "B1")), ("9".into(), String::new()));
    assert_eq!(s.doc().unwrap().undo.len(), undo + 1);
    assert!(s.take_ui_requests().iter().any(|q| matches!(q, UiRequest::Message(m) if m.contains("line 3"))));
}

#[test]
fn a_workbook_from_a_file_runs_nothing_until_it_is_allowed() {
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\nRange(\"B1\").Value = \"ran\"\nEnd Sub\n";
    let module = "Sub Hola()\nRange(\"A9\").Value = 1\nEnd Sub\n";
    let book = "Private Sub Workbook_Open()\nMsgBox \"abierto\"\nRange(\"D1\").Value = Range(\"D1\").Value + 1\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", sheet), ("ThisWorkbook", book), ("Module1", module)]);
    s.doc_mut().unwrap().trust = Trust::FromFile;
    assert!(set(&mut s, "A1", "1").get("vbaEvents").is_none());
    // Allowing one macro is not allowing them to run on their own, not even inside it.
    s.execute("vba.run", json!({"procedure": "Hola", "approve": true})).unwrap();
    set(&mut s, "A1", "2");
    assert_eq!(text(&s, 0, "B1"), "");
    let e = s.execute("vba.enableEvents", json!({})).unwrap_err();
    assert!(matches!(&e, EngineError::Approve(m) if m.contains("run on their own")), "{e}");
    let r = s.execute("vba.enableEvents", json!({"approve": true})).unwrap();
    assert_eq!(r["ran"], json!(["thisworkbook.workbook_open"]));
    assert_eq!(r["messages"][0]["text"], "abierto");
    set(&mut s, "A1", "3");
    assert_eq!(text(&s, 0, "B1"), "ran");
    // Opening happens once.
    assert_eq!(s.execute("vba.enableEvents", json!({})).unwrap()["ran"], json!([]));
    assert_eq!(text(&s, 0, "D1"), "1");
    // New code has not been allowed.
    s.execute("cell.set", json!({"cell": "B1", "input": ""})).unwrap();
    s.execute("vba.save", json!({"module": "Module1", "code": "Sub Otra()\nEnd Sub\n"})).unwrap();
    s.execute("cell.set", json!({"cell": "B1", "input": ""})).unwrap();
    s.execute("cell.set", json!({"cell": "A1", "input": "4"})).unwrap();
    assert_eq!(text(&s, 0, "B1"), "");
}

#[test]
fn auto_open_runs_after_workbook_open() {
    let book = "Private Sub Workbook_Open()\nRange(\"A1\").Value = \"a\"\nEnd Sub\n";
    let module = "Sub Auto_Open()\nRange(\"A1\").Value = Range(\"A1\").Value & \"b\"\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", book), ("Module1", module)]);
    s.execute("vba.enableEvents", json!({})).unwrap();
    assert_eq!(text(&s, 0, "A1"), "ab");
    let mut plain = Session::new();
    plain.new_workbook();
    assert_eq!(plain.execute("vba.enableEvents", json!({})).unwrap()["handlers"], json!([]));
}

#[test]
fn before_save_can_change_the_workbook_or_stop_the_save() {
    let book = "Private Sub Workbook_BeforeSave(ByVal SaveAsUI As Boolean, Cancel As Boolean)\n\
        If Range(\"A1\").Value = \"\" Then\nMsgBox \"Falta A1\"\nCancel = True\nElse\nRange(\"B1\").Value = \"guardado\"\nEnd If\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", book)]);
    let path = std::env::temp_dir().join(format!("celdas-before-save-{}.xlsm", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let p = json!({"path": path.to_str().unwrap()});
    let e = s.execute("file.saveAs", p.clone()).unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
    assert!(!path.exists());
    assert!(s.take_ui_requests().iter().any(|r| matches!(r, UiRequest::Said(m) if m["text"] == "Falta A1")));
    set(&mut s, "A1", "x");
    s.execute("file.saveAs", p).unwrap();
    let (wb, _) = celdas_xlsx::read_xlsx(&std::fs::read(&path).unwrap()).unwrap();
    let b1 = celdas_core::CellRef::parse("B1").unwrap();
    assert_eq!(wb.sheet(0).unwrap().cells.get(b1).and_then(|c| c.value.as_text()), Some("guardado"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn an_undo_group_and_a_recording_are_left_alone() {
    let sheet = "Private Sub Worksheet_Change(ByVal Target As Range)\nRange(\"B1\").Value = Range(\"B1\").Value + 1\nApplication.EnableEvents = True\nEnd Sub\n"
        .replace("Range(\"B1\").Value =", "Application.EnableEvents = False: Range(\"B1\").Value =");
    let mut s = workbook(&[("Sheet1", &sheet)]);
    s.start_recording();
    set(&mut s, "A1", "1");
    let rec = s.stop_recording().unwrap();
    assert_eq!(rec.steps.len(), 1, "the handler's own commands are not recorded");
    assert_eq!(text(&s, 0, "B1"), "1");
}

#[test]
fn a_formula_with_a_new_result_sets_calculate_off() {
    let sheet = "Private Sub Worksheet_Calculate()\nApplication.EnableEvents = False\nRange(\"D1\").Value = Range(\"D1\").Value + 1\nApplication.EnableEvents = True\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", sheet)]);
    set(&mut s, "A1", "2");
    assert_eq!(text(&s, 0, "D1"), "");
    set(&mut s, "B1", "=A1*2");
    assert_eq!(text(&s, 0, "D1"), "1");
    set(&mut s, "A1", "3");
    assert_eq!(text(&s, 0, "D1"), "2");
    // Nothing depends on C1; the same result is no new result.
    set(&mut s, "C1", "9");
    set(&mut s, "A1", "3");
    assert_eq!(text(&s, 0, "D1"), "2");
}

const CLICKS: &str = "Private Sub Worksheet_BeforeDoubleClick(ByVal Target As Range, Cancel As Boolean)\nTarget.Value = \"x\"\nCancel = Target.Column = 1\nEnd Sub\n\
    Private Sub Worksheet_BeforeRightClick(ByVal Target As Range, Cancel As Boolean)\nRange(\"H1\").Value = Target.Address\nEnd Sub\n";

#[test]
fn a_click_runs_its_macro_and_can_be_cancelled() {
    let book = "Private Sub Workbook_SheetBeforeDoubleClick(ByVal Sh As Object, ByVal Target As Range, Cancel As Boolean)\nRange(\"H2\").Value = Sh.Name & Target.Address\nEnd Sub\n";
    let mut s = workbook(&[("Sheet1", CLICKS), ("ThisWorkbook", book)]);
    assert!(s.answers_click(false) && s.answers_click(true));
    let r = s.execute("vba.cellClick", json!({"range": "A2"})).unwrap();
    assert_eq!((r["cancel"].as_bool(), r["ran"].as_array().map(Vec::len)), (Some(true), Some(2)));
    assert_eq!((text(&s, 0, "A2").as_str(), text(&s, 0, "H2").as_str()), ("x", "Sheet1$A$2"));
    assert_eq!(s.execute("vba.cellClick", json!({"range": "B2"})).unwrap()["cancel"], false);
    s.execute("selection.set", json!({"range": "B2:C3"})).unwrap();
    s.execute("vba.cellClick", json!({"button": "right"})).unwrap();
    assert_eq!(text(&s, 0, "H1"), "$B$2:$C$3");
    assert!(s.execute("vba.cellClick", json!({"button": "middle"})).is_err());
    assert!(s.execute("vba.cellClick", json!({"range": "??"})).is_err());
    s.execute("sheet.activate", json!({"sheet": "Ventas"})).unwrap();
    s.execute("vba.cellClick", json!({"range": "A1", "button": "right"})).unwrap();
    assert_eq!(text(&s, 1, "H1"), "");
}

#[test]
fn a_workbook_from_a_file_answers_no_click_before_it_may() {
    let mut s = workbook(&[("Sheet1", CLICKS)]);
    s.active_mut().unwrap().trust = Trust::FromFile;
    assert!(!s.answers_click(false));
    assert_eq!(s.execute("vba.cellClick", json!({"range": "A2"})).unwrap()["ran"], json!([]));
    assert_eq!(text(&s, 0, "A2"), "");
}

#[test]
fn before_close_runs_once_and_can_keep_the_workbook_open() {
    let book = "Private Sub Workbook_BeforeClose(Cancel As Boolean)\nRange(\"A1\").Value = Range(\"A1\").Value + 1\nIf Range(\"B1\").Value = \"\" Then Cancel = True\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", book)]);
    for p in [json!({}), json!({"force": true})] {
        let e = s.execute("file.close", p).unwrap_err().to_string();
        assert!(e.contains("not closed"), "{e}");
    }
    assert_eq!((s.documents().len(), text(&s, 0, "A1").as_str()), (1, "2"));
    set(&mut s, "B1", "x");
    // The question about unsaved changes, and then closing for good, are one close.
    assert_eq!(s.execute("file.close", json!({})).unwrap()["dirty"], true);
    assert_eq!(text(&s, 0, "A1"), "3");
    s.take_ui_requests();
    let uid = s.documents()[0].uid;
    s.before_close(uid).unwrap();
    assert_eq!(text(&s, 0, "A1"), "3");
    s.start_closing();
    s.before_close(uid).unwrap();
    assert_eq!(text(&s, 0, "A1"), "4");
    s.execute("file.close", json!({"force": true})).unwrap();
    assert!(s.documents().is_empty() || s.documents()[0].uid != uid);
}

#[test]
fn a_workbook_behind_closes_with_its_own_macro() {
    let book = "Private Sub Workbook_BeforeClose(Cancel As Boolean)\nRange(\"A1\").Value = 7\nCancel = True\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", book)]);
    let uid = s.documents()[0].uid;
    s.new_workbook();
    assert!(s.before_close(uid).is_err());
    // It comes to the front, so that the person sees which one stays open.
    assert_eq!(s.active().unwrap().uid, uid);
    assert_eq!(text(&s, 0, "A1"), "7");
}

#[test]
fn print_and_save_have_their_procedures() {
    let book = "Private Sub Workbook_BeforePrint(Cancel As Boolean)\nCancel = Range(\"A1\").Value = \"\"\nEnd Sub\n\
        Private Sub Workbook_AfterSave(ByVal Success As Boolean)\nRange(\"B1\").Value = Success\nEnd Sub\n";
    let mut s = workbook(&[("ThisWorkbook", book)]);
    assert!(s.execute("file.print", json!({})).unwrap_err().to_string().contains("not printed"));
    set(&mut s, "A1", "x");
    s.execute("file.print", json!({})).unwrap();
    let path = std::env::temp_dir().join(format!("celdas-after-save-{}.xlsm", std::process::id()));
    s.execute("file.saveAs", json!({"path": path.to_str().unwrap()})).unwrap();
    assert_eq!(text(&s, 0, "B1"), "TRUE");
    std::fs::remove_file(&path).unwrap();
}

const NOTE_CHANGES: &str = "Private Sub Worksheet_Change(ByVal Target As Range)\nNote Target.Address\nEnd Sub\n";

#[test]
fn rows_columns_and_cells_put_in_or_taken_out_are_changes() {
    let mut s = workbook(&[("Module1", LOG), ("Sheet1", NOTE_CHANGES)]);
    for (id, p) in [
        ("home.insertRows", json!({"rows": "3:4"})),
        ("home.deleteRows", json!({"rows": "2:2,7:8"})),
        ("home.insertColumns", json!({"cols": "B:B"})),
        ("home.deleteColumns", json!({"cols": "D:E"})),
        ("home.insertCells", json!({"range": "B2:C3", "shift": "down"})),
        ("home.deleteCells", json!({"range": "B2", "shift": "left"})),
    ] {
        s.execute(id, p).unwrap();
    }
    assert_eq!(log(&s), ["$3:$4", "$2:$2,$7:$8", "$B:$B", "$D:$E", "$B$2:$C$3", "$B$2"]);
    // A command that fails leaves nothing behind for the next one.
    assert!(s.execute("home.insertRows", json!({"rows": "1048576:1048576", "count": 9})).is_err());
    set(&mut s, "A1", "1");
    assert_eq!(log(&s).last().map(String::as_str), Some("$A$1"));
}

#[test]
fn a_macro_that_inserts_rows_tells_the_sheet() {
    let mut s = workbook(&[
        ("Module1", &format!("{LOG}Sub Main()\nRows(3).Insert\nColumns(\"B:C\").Delete\nRange(\"A1:A2\").Insert\nEnd Sub\n")),
        ("Sheet1", NOTE_CHANGES),
    ]);
    s.execute("vba.run", json!({"procedure": "Main"})).unwrap();
    assert_eq!(log(&s), ["$3:$3", "$B:$C", "$A$1:$A$2"]);
}

#[test]
fn undo_and_redo_are_changes_and_keep_the_history() {
    let code = "Private Sub Worksheet_Change(ByVal Target As Range)\nApplication.EnableEvents = False\nRange(\"D1\").Value = Target.Address\nApplication.EnableEvents = True\nEnd Sub\n";
    let mut s = workbook(&[]);
    set(&mut s, "A1", "1");
    s.execute("vba.save", json!({"module": "Sheet1", "code": code})).unwrap();
    let lens = |s: &Session| (s.doc().unwrap().undo.len(), s.doc().unwrap().redo.len());
    set(&mut s, "B5", "3");
    assert_eq!(text(&s, 0, "D1"), "$B$5");
    // This step holds what the procedure did, so it only goes back.
    let r = s.execute("edit.undo", json!({})).unwrap();
    assert_eq!((r.get("vbaEvents"), text(&s, 0, "D1")), (None, String::new()));
    let r = s.execute("edit.redo", json!({})).unwrap();
    assert_eq!((r.get("vbaEvents"), text(&s, 0, "D1")), (None, "$B$5".into()));

    // Steps the procedures had no part in set them off.
    let mut s = workbook(&[("Sheet1", code)]);
    s.vba_events_off = true;
    set(&mut s, "A1", "1");
    s.execute("home.insertRows", json!({"rows": "1:1"})).unwrap();
    s.vba_events_off = false;
    let before = lens(&s);
    let r = s.execute("edit.undo", json!({})).unwrap();
    assert_eq!(r["vbaEvents"]["ran"], json!(["sheet1.worksheet_change"]));
    assert_eq!(text(&s, 0, "D1"), "$A$1:$A$2");
    assert_eq!(lens(&s), (before.0 - 1, 1), "what the procedure wrote is no step");
    s.execute("edit.undo", json!({})).unwrap();
    // D1 goes back too: what the procedure wrote there was no part of this state.
    assert_eq!((text(&s, 0, "A1"), text(&s, 0, "D1")), (String::new(), "$A$1,$D$1".into()));
    s.execute("edit.redo", json!({"steps": 2})).unwrap();
    assert_eq!((text(&s, 0, "A2"), lens(&s)), ("1".into(), before));
}

/// Watches a sheet, the workbook and the application from ThisWorkbook and from a class.
const LISTENERS: &str = "Private WithEvents App As Application\n\
    Private WithEvents Book As Workbook\n\
    Private WithEvents Sales As Worksheet\n\
    Public Sub Listen()\nSet App = Application\nSet Book = ThisWorkbook\nSet Sales = Worksheets(\"Ventas\")\nEnd Sub\n\
    Public Sub Deaf()\nSet App = Nothing\nSet Book = Nothing\nSet Sales = Nothing\nEnd Sub\n\
    Private Sub Sales_Change(ByVal Target As Range)\nNote \"sheet \" & Target.Address(False, False)\nEnd Sub\n\
    Private Sub Book_SheetChange(ByVal Sh As Object, ByVal Target As Range)\nNote \"book \" & Sh.Name\nEnd Sub\n\
    Private Sub App_SheetChange(ByVal Sh As Object, ByVal Target As Range)\nNote \"app \" & Sh.Name\nEnd Sub\n\
    Private Sub App_WorkbookBeforePrint(ByVal Wb As Workbook, Cancel As Boolean)\nNote \"print \" & Wb.Sheets.Count\nCancel = True\nEnd Sub\n\
    Private Sub App_NewWorkbook(ByVal Wb As Workbook)\nNote \"new \" & Wb.Sheets.Count\nEnd Sub\n";

#[test]
fn variables_with_events_hear_the_sheet_the_workbook_and_the_application() {
    let mut s = workbook(&[("Module1", LOG), ("ThisWorkbook", LISTENERS)]);
    let run = |s: &mut Session, name: &str| s.execute("vba.run", json!({"procedure": name})).unwrap();
    // Nothing holds an object yet: the edit starts no macro.
    assert!(set(&mut s, "A1", "1").get("vbaEvents").is_none());
    run(&mut s, "ThisWorkbook.Listen");
    let r = set(&mut s, "A1", "2");
    assert_eq!(r["vbaEvents"]["ran"], json!(["ThisWorkbook.Book_SheetChange", "ThisWorkbook.App_SheetChange"]));
    s.execute("cell.set", json!({"sheet": "Ventas", "cell": "B2", "input": "3"})).unwrap();
    assert_eq!(log(&s), ["book Sheet1", "app Sheet1", "sheet B2", "book Ventas", "app Ventas"]);
    let e = s.execute("file.print", json!({})).unwrap_err().to_string();
    assert!(e.contains("cancelled"), "{e}");
    assert_eq!(log(&s).last().unwrap(), "print 2");
    run(&mut s, "ThisWorkbook.Deaf");
    assert!(set(&mut s, "A1", "4").get("vbaEvents").is_none());
    assert_eq!(log(&s).len(), 6);
}

#[test]
fn a_class_hears_the_changes_of_a_macro_in_every_workbook() {
    let class = "Public WithEvents App As Application\n\
        Private Sub App_SheetChange(ByVal Sh As Object, ByVal Target As Range)\nNote Sh.Parent.Sheets.Count & Target.Address\nEnd Sub\n\
        Private Sub App_NewWorkbook(ByVal Wb As Workbook)\nNote \"new\"\nEnd Sub\n";
    let module = format!(
        "{LOG}Public Sub Go()\nDim w As New Watcher\nSet w.App = Application\nRange(\"A1\").Value = 1\nDim b As Workbook\n\
         Set b = Workbooks.Add\nb.Sheets(1).Range(\"C3\").Value = 2\nSet w = Nothing\nRange(\"A2\").Value = 1\nEnd Sub\n"
    );
    let mut s = workbook(&[("Module1", &module)]);
    s.execute("vba.save", json!({"module": "Watcher", "kind": "class", "code": class})).unwrap();
    s.execute("vba.run", json!({"procedure": "Go"})).unwrap();
    assert_eq!(log(&s), ["2$A$1", "new", "1$C$3"]);
}
