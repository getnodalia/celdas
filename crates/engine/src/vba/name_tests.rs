// SPDX-License-Identifier: MIT OR Apache-2.0
//! Defined names, ranges of several areas and R1C1 formulas from VBA.

use serde_json::json;

use crate::Session;

/// Runs `body` as a macro of a workbook with sheets Sheet1 and Ventas; column H holds `Out`'s lines.
fn macro_out(body: &str) -> (Session, Vec<String>) {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("home.insertSheet", json!({"name": "Ventas"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Sheet1"})).unwrap();
    s.execute("vba.create", json!({"code": format!("Sub M()\n{body}\nEnd Sub\n")})).unwrap();
    let r = s.execute("vba.run", json!({"procedure": "M"})).unwrap_or_else(|e| panic!("{e}"));
    let out = r["output"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect();
    (s, out)
}

fn text(s: &Session, sheet: usize, a1: &str) -> String {
    let d = s.doc().unwrap();
    crate::display::value_text(&d.wb, d.wb.sheet(sheet).unwrap(), celdas_core::CellRef::parse(a1).unwrap())
}

#[test]
fn names_are_added_listed_used_and_deleted() {
    let (s, out) = macro_out(
        "Dim n As Name\n\
         Range(\"A1\").Value = 3: Range(\"A2\").Value = 4\n\
         ActiveWorkbook.Names.Add Name:=\"Total\", RefersTo:=\"=Sheet1!$A$1:$A$2\"\n\
         Names.Add \"Celda\", Range(\"A2\")\n\
         Names.Add Name:=\"Iva\", RefersTo:=0.21, Visible:=False\n\
         Names.Add Name:=\"Relativo\", RefersToR1C1:=\"=Sheet1!R1C2\"\n\
         Worksheets(\"Ventas\").Names.Add \"Local\", \"=Ventas!$B$2\"\n\
         Range(\"C1:C3\").Name = \"Bloque\"\n\
         For Each n In ActiveWorkbook.Names\nDebug.Print n.Name & \" \" & n.RefersTo & \" \" & n.Visible\nNext\n\
         Debug.Print Range(\"Total\").Address & \" \" & WorksheetFunction.Sum(Range(\"Total\"))\n\
         Debug.Print Range(\"C1:C3\").Name.Name\n\
         Debug.Print Names(\"Celda\").RefersToRange.Value\n\
         Names(\"Celda\").Name = \"Otra\"\n\
         Names(\"Otra\").RefersTo = \"=Sheet1!$A$1\"\n\
         Debug.Print Range(\"Otra\").Value\n\
         Names(\"Iva\").Delete\n\
         Debug.Print Names.Count\n\
         On Error Resume Next\nDebug.Print Names(\"Iva\").RefersTo\nDebug.Print Err.Number",
    );
    assert_eq!(
        out,
        [
            "Bloque =Sheet1!$C$1:$C$3 True",
            "Celda =Sheet1!$A$2 True",
            "Iva =0.21 False",
            "Ventas!Local =Ventas!$B$2 True",
            "Relativo =Sheet1!$B$1 True",
            "Total =Sheet1!$A$1:$A$2 True",
            "$A$1:$A$2 7",
            "Bloque",
            "4",
            "3",
            "5",
            "1004",
        ]
    );
    assert_eq!(s.doc().unwrap().wb.names.len(), 5);
}

#[test]
fn several_areas_are_written_counted_and_walked() {
    let (s, out) = macro_out(
        "Dim r As Range, c As Range, a As Range, t As String\n\
         Range(\"A1:A2,C3\").Value = 5\n\
         Set r = Union(Range(\"A1\"), Range(\"B5:B6\"), Range(\"A2\"))\n\
         Debug.Print r.Address & \" \" & r.Count & \" \" & r.Areas.Count\n\
         For Each c In r\nt = t & c.Address(False, False) & \" \"\nNext\nDebug.Print t\n\
         For Each a In r.Areas\na.Interior.Color = vbRed\nNext\n\
         r.Font.Bold = True\n\
         Debug.Print Range(\"B6\").Font.Bold & \" \" & Range(\"B6\").Interior.Color\n\
         Debug.Print Intersect(Range(\"A1:C3\"), Range(\"B2:D9\")).Address\n\
         Debug.Print (Intersect(Range(\"A1\"), Range(\"B2\")) Is Nothing)\n\
         Union(Rows(1), Rows(5)).Delete\n\
         Debug.Print Range(\"A1\").Value & \" \" & Range(\"C2\").Value\n\
         Range(\"A1,C2\").ClearContents\n\
         Range(\"A1,C2\").Select\nDebug.Print Selection.Address",
    );
    assert_eq!(out, ["$A$1:$A$2,$B$5:$B$6 4 2", "A1 A2 B5 B6 ", "True 255", "$B$2:$C$3", "True", "5 5", "$A$1,$C$2"]);
    assert_eq!((text(&s, 0, "A1"), text(&s, 0, "C2")), (String::new(), String::new()));
}

#[test]
fn r1c1_formulas_are_written_and_read() {
    let (s, out) = macro_out(
        "Range(\"A1\").Value = 2: Range(\"A2\").Value = 3\n\
         Range(\"A3\").FormulaR1C1 = \"=SUM(R[-2]C:R[-1]C)\"\n\
         Range(\"B1:B2\").FormulaR1C1 = \"=RC[-1]*R1C1\"\n\
         Debug.Print Range(\"A3\").Formula & \" \" & Range(\"B2\").Formula & \" \" & Range(\"B2\").FormulaR1C1",
    );
    assert_eq!(out, ["=SUM(A1:A2) =A2*$A$1 =RC[-1]*R1C1"]);
    assert_eq!((text(&s, 0, "A3"), text(&s, 0, "B2")), ("5".into(), "6".into()));
}

#[test]
fn an_object_given_to_an_untyped_parameter_stays_an_object() {
    let mut s = Session::new();
    s.new_workbook();
    let code = "Sub Mark(cell)\ncell.Value = cell.Row\nEnd Sub\nFunction Twice(x)\nTwice = x * 2\nEnd Function\n\
        Sub M()\nMark Range(\"A3\")\nRange(\"B1\").Value = Twice(Range(\"A3\"))\nEnd Sub\n";
    s.execute("vba.create", json!({"code": code})).unwrap();
    s.execute("vba.run", json!({"procedure": "M"})).unwrap();
    assert_eq!((text(&s, 0, "A3"), text(&s, 0, "B1")), ("3".into(), "6".into()));
}
