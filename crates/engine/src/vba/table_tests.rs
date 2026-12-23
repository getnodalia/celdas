// SPDX-License-Identifier: MIT OR Apache-2.0
//! Tables, filters, `SpecialCells` and whole sheets from VBA.

use celdas_core::{CellRef, Value};
use celdas_model::Visibility;
use serde_json::json;

use crate::Session;

/// A workbook with a list in A1:C6 (Zona, Ventas, Coste) and a second sheet.
pub(super) fn list() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1:C6", "values": [
            ["Zona", "Ventas", "Coste"], ["Norte", 10, 1], ["Sur", 20, 2], ["Norte", 30, 3], ["Este", 40, 4], ["", 50, "=B6*2"]
        ]}),
    )
    .unwrap();
    s
}

pub(super) fn run(s: &mut Session, body: &str) -> Result<Vec<String>, String> {
    let code = format!("Sub M()\nDim t As Object, r As Object, x As Object, i As Long\n{body}\nEnd Sub\n");
    let again = s.doc().unwrap().wb.vba_project.is_some();
    s.execute(if again { "vba.save" } else { "vba.create" }, json!({"code": code, "module": "Module1"})).map_err(|e| e.to_string())?;
    let r = s.execute("vba.run", json!({"procedure": "M"})).map_err(|e| e.to_string())?;
    Ok(r["output"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect())
}

fn printed(body: &str) -> Vec<String> {
    run(&mut list(), body).unwrap()
}

#[test]
fn a_table_is_made_read_and_grown() {
    let out = printed(
        "Set t = ActiveSheet.ListObjects.Add(1, Range(\"A1:C6\"), , 1)\nt.Name = \"Ventas\"\n\
         Debug.Print TypeName(t), t.Range.Address, t.DataBodyRange.Address, t.HeaderRowRange.Address, t.TotalsRowRange Is Nothing\n\
         Debug.Print ActiveSheet.ListObjects.Count, ActiveSheet.ListObjects(\"ventas\").Name, Range(\"B3\").ListObject.Name, Range(\"Z9\").ListObject Is Nothing\n\
         Debug.Print t.ListColumns.Count, t.ListColumns(\"ventas\").Index, t.ListColumns(2).DataBodyRange.Address, t.ListColumns(3).Name\n\
         Debug.Print t.ListRows.Count, t.ListRows(2).Range.Address, t.ListRows(2).Range(1, 2).Value\n\
         Set r = t.ListRows.Add\nr.Range(1, 2).Value = 60\nDebug.Print r.Index, t.Range.Address, Range(\"C7\").Formula\n\
         t.ListRows.Add 1\nDebug.Print t.ListRows.Count, Range(\"B3\").Value\nt.ListRows(1).Delete\n\
         For Each x In t.ListColumns\nDebug.Print x.Name;\nNext\nDebug.Print\n\
         Set x = t.ListColumns.Add(2)\nx.Name = \"Mes\"\nDebug.Print t.HeaderRowRange(1, 2).Value, t.Range.Address\nx.Delete\n\
         t.ShowTotals = True\nt.ListColumns(2).TotalsCalculation = 1\n\
         Debug.Print t.TotalsRowRange.Address, t.ListColumns(2).Total.Value, t.ListColumns(2).TotalsCalculation\n\
         Debug.Print Application.WorksheetFunction.Sum(Range(\"Ventas[Ventas]\")), Range(\"Ventas[[#Headers],[Coste]]\").Address, Range(\"Ventas[#All]\").Address",
    );
    assert_eq!(out[0], "ListObject\t$A$1:$C$6\t$A$2:$C$6\t$A$1:$C$1\tTrue");
    assert_eq!(out[1], "1\tVentas\tVentas\tTrue");
    assert_eq!(out[2], "3\t2\t$B$2:$B$6\tCoste");
    assert_eq!(out[3], "5\t$A$3:$C$3\t20");
    assert!(out[4].starts_with("6\t$A$1:$C$7"), "{}", out[4]);
    assert_eq!(out[5], "7\t10");
    assert_eq!(out[6], "ZonaVentasCoste");
    assert_eq!(out[7], "Mes\t$A$1:$D$7");
    assert_eq!(out[8], "$A$8:$C$8\t210\t1");
    assert_eq!(out[9], "210\t$C$1\t$A$1:$C$8");
}

#[test]
fn a_table_is_resized_emptied_and_taken_away() {
    let out = printed(
        "Set t = ActiveSheet.ListObjects.Add(1, Range(\"A1:C6\"), , 1)\nt.TableStyle = \"TableStyleLight9\"\nt.ShowTableStyleRowStripes = False\n\
         Debug.Print t.TableStyle, t.ShowTableStyleRowStripes, t.ShowAutoFilter\n\
         t.Resize Range(\"A1:D8\")\nDebug.Print t.Range.Address, t.ListColumns(4).Name\n\
         Do While t.ListRows.Count > 0\nt.ListRows(1).Delete\ni = i + 1\nIf i > 20 Then Exit Do\nLoop\n\
         Debug.Print i, t.ListRows.Count, t.DataBodyRange Is Nothing, t.Range.Address\n\
         t.ListRows.Add.Range(1, 1).Value = \"uno\"\nDebug.Print t.ListRows.Count, t.Range.Address\n\
         t.Delete\nDebug.Print ActiveSheet.ListObjects.Count, IsEmpty(Range(\"A1\").Value)\n\
         On Error Resume Next\nDebug.Print t.Name\nDebug.Print Err.Number\nErr.Clear\n\
         Debug.Print ActiveSheet.ListObjects(1).Name\nDebug.Print Err.Number",
    );
    assert_eq!(out[0], "TableStyleLight9\tFalse\tTrue");
    assert!(out[1].starts_with("$A$1:$D$8"), "{}", out[1]);
    assert_eq!(out[2], "6\t0\tTrue\t$A$1:$D$2");
    assert_eq!(out[3], "1\t$A$1:$D$2");
    assert_eq!(out[4], "0\tTrue");
    assert_eq!(out[5..], ["424", "9"]);
}

#[test]
fn a_filter_takes_every_kind_of_criterion() {
    let body = |filter: &str| {
        format!("Range(\"A1:C6\").AutoFilter {filter}\nFor i = 2 To 6\nIf Not Rows(i).Hidden Then Debug.Print Cells(i, 2).Value;\nNext\nDebug.Print")
    };
    for (filter, rows) in [
        ("1, \"Norte\"", " 10  30 "),
        ("Field:=1, Criteria1:=\"<>Norte\"", " 20  40  50 "),
        ("2, \">=20\", xlAnd, \"<50\"", " 20  30  40 "),
        ("2, \"<20\", xlOr, \">40\"", " 10  50 "),
        ("1, Array(\"Sur\", \"Este\"), xlFilterValues", " 20  40 "),
        ("1, Array(\"Sur\", \"=\"), xlFilterValues", " 20  50 "),
        ("1, \"=\"", " 50 "),
        ("1, \"<>\"", " 10  20  30  40 "),
        ("1, \"*or*\"", " 10  30 "),
        ("2, 2, xlTop10Items", " 40  50 "),
        ("2, 1, xlBottom10Items", " 10 "),
        ("2, xlFilterAboveAverage, xlFilterDynamic", " 40  50 "),
        ("2, 30", " 30 "),
    ] {
        assert_eq!(printed(&body(filter)).concat(), rows, "{filter}");
    }
    assert_eq!(printed(&format!("Range(\"A3:C4\").Interior.Color = vbYellow\n{}", body("1, vbYellow, xlFilterCellColor"))), [" 20  30 "]);
}

#[test]
fn a_sheets_filter_is_read_cleared_and_taken_off() {
    let out = printed(
        "Debug.Print ActiveSheet.AutoFilterMode, ActiveSheet.AutoFilter Is Nothing\n\
         Range(\"A1\").AutoFilter 1, \"Norte\"\nRange(\"A1\").AutoFilter 2, \">10\"\n\
         Debug.Print ActiveSheet.AutoFilter.Range.Address, ActiveSheet.FilterMode, Rows(2).Hidden, Rows(4).Hidden\n\
         Debug.Print Range(\"A2:C6\").SpecialCells(xlCellTypeVisible).Address\n\
         Range(\"A1\").AutoFilter 2\nDebug.Print Rows(2).Hidden, Rows(3).Hidden\n\
         ActiveSheet.ShowAllData\nDebug.Print ActiveSheet.FilterMode, ActiveSheet.AutoFilterMode, Rows(3).Hidden\n\
         ActiveSheet.AutoFilterMode = False\nDebug.Print ActiveSheet.AutoFilterMode\n\
         On Error Resume Next\nActiveSheet.ShowAllData\nDebug.Print Err.Number\nErr.Clear\nRange(\"A1:C6\").AutoFilter 9, 1\nDebug.Print Err.Number",
    );
    assert_eq!(out, ["False\tTrue", "$A$1:$C$6\tTrue\tTrue\tFalse", "$A$4:$C$4", "False\tTrue", "False\tTrue\tFalse", "False", "1004", "1004"]);
}

#[test]
fn the_visible_rows_are_copied_and_deleted() {
    let mut s = list();
    let out = run(
        &mut s,
        "Range(\"A1:C6\").AutoFilter 1, \"Norte\"\nRange(\"A1:C6\").SpecialCells(12).Copy Range(\"H1\")\n\
         Debug.Print Range(\"H2\").Value, Range(\"I3\").Value, IsEmpty(Range(\"H4\").Value)\n\
         Range(\"A2:C6\").SpecialCells(xlCellTypeVisible).EntireRow.Delete\nActiveSheet.AutoFilterMode = False\n\
         Debug.Print Range(\"A2\").Value, Range(\"A3\").Value, Range(\"B4\").Value",
    )
    .unwrap();
    assert_eq!(out, ["Norte\t30\tTrue", "Sur\tEste\t50"]);
}

#[test]
fn special_cells_finds_each_kind() {
    let out = printed(
        "Range(\"E3\").Value = True\nRange(\"E4\").Formula = \"=1/0\"\n\
         Debug.Print Range(\"A1:C6\").SpecialCells(xlCellTypeBlanks).Address\n\
         Debug.Print Cells.SpecialCells(xlCellTypeFormulas).Address\n\
         Debug.Print Cells.SpecialCells(xlCellTypeFormulas, xlErrors).Address\n\
         Debug.Print Range(\"A1\").SpecialCells(xlCellTypeConstants, xlNumbers).Address\n\
         Debug.Print Cells.SpecialCells(2, xlLogical).Address\n\
         Debug.Print Cells.SpecialCells(xlCellTypeLastCell).Address\n\
         On Error Resume Next\nDebug.Print Range(\"A1:B3\").SpecialCells(xlCellTypeFormulas).Address\nDebug.Print Err.Number, Err.Description",
    );
    assert_eq!(out, ["$A$6", "$E$4,$C$6", "$E$4", "$B$2:$C$5,$B$6", "$E$3", "$E$6", "1004\tNo cells were found."]);
}

#[test]
fn sheets_hide_copy_and_move() {
    let mut s = list();
    let out = run(
        &mut s,
        "ActiveSheet.Name = \"Datos\"\nWorksheets.Add(After:=Sheets(1)).Name = \"Dos\"\n\
         Sheets(\"Datos\").Copy After:=Sheets(2)\nDebug.Print Sheets.Count, ActiveSheet.Name, Range(\"A2\").Value\n\
         ActiveSheet.Name = \"Copia\"\nSheets(\"Copia\").Move Before:=Sheets(1)\n\
         Debug.Print Sheets(1).Name, Sheets(2).Name, Sheets(3).Name, Sheets(1).Next.Name, Sheets(1).Previous Is Nothing\n\
         Sheets(\"Dos\").Visible = xlSheetVeryHidden\nDebug.Print Sheets(\"Dos\").Visible, Sheets(\"Datos\").Visible\n\
         Sheets(\"Datos\").Visible = False\nDebug.Print Sheets(\"Datos\").Visible\n\
         Sheets(\"Dos\").Visible = True\nDebug.Print Sheets(\"Dos\").Visible, ActiveSheet.Name\n\
         Sheets(\"Copia\").Tab.Color = vbRed\nDebug.Print Sheets(\"Copia\").Tab.Color, Sheets(\"Dos\").Tab.Color",
    )
    .unwrap();
    assert_eq!(out[0], "3\tDatos (2)\tNorte");
    assert_eq!(out[1], "Copia\tDatos\tDos\tDatos\tTrue");
    assert_eq!(out[2..], ["2\t-1", "0", "-1\tCopia", "255\tFalse"]);
    assert_eq!(s.doc().unwrap().wb.sheets[1].visibility, Visibility::Hidden);
}

#[test]
fn a_sheet_goes_to_a_workbook_of_its_own() {
    let mut s = list();
    let out = run(
        &mut s,
        "ActiveSheet.Name = \"Datos\"\nWorksheets.Add(After:=Sheets(1)).Name = \"Dos\"\nRange(\"A1\").Formula = \"=Datos!B2*3\"\nRange(\"A2\").Formula = \"=A1+1\"\n\
         ActiveSheet.Copy\nDebug.Print Workbooks.Count, ActiveWorkbook.Sheets.Count, ActiveSheet.Name, Range(\"A1\").Value, Range(\"A1\").HasFormula, Range(\"A2\").Formula\n\
         ActiveWorkbook.Close False\nDebug.Print ThisWorkbook.Sheets.Count",
    )
    .unwrap();
    assert_eq!(out, ["2\t1\tDos\t30\tFalse\t=A1+1", "2"]);
}

#[test]
fn a_sheet_goes_to_another_open_workbook() {
    let mut s = list();
    s.execute("home.bold", json!({"range": "B2"})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Doble", "refersTo": "=2"})).unwrap();
    s.execute("formulas.defineName", json!({"name": "Sobra", "refersTo": "=9"})).unwrap();
    s.execute("insert.table", json!({"range": "A1:C6"})).unwrap();
    let out = run(
        &mut s,
        "Dim otro As Workbook\nThisWorkbook.Worksheets.Add(After:=ThisWorkbook.Sheets(1)).Name = \"Dos\"\nRange(\"A1\").Value = 5\n\
         ThisWorkbook.Sheets(1).Range(\"E1\").Formula = \"=Dos!A1*3\"\nThisWorkbook.Sheets(1).Range(\"E2\").Formula = \"=B2*Doble\"\n\
         ThisWorkbook.Sheets(1).Range(\"E3\").Formula = \"=ROWS(Table1)\"\n\
         Set otro = Workbooks.Add\nDim nombre As String\nnombre = ThisWorkbook.Sheets(1).Name\n\
         ThisWorkbook.Sheets(1).Copy After:=otro.Sheets(1)\n\
         Debug.Print ActiveWorkbook Is ThisWorkbook, otro.Sheets.Count, ActiveSheet.Name = nombre & \" (2)\", Range(\"A2\").Value, Range(\"B2\").Font.Bold, Range(\"B3\").Font.Bold\n\
         Debug.Print Range(\"E1\").Value, Range(\"E1\").HasFormula, Range(\"E2\").Formula, Range(\"E2\").Value, Range(\"E3\").Formula, Range(\"E3\").Value\n\
         ThisWorkbook.Sheets(1).Copy Before:=otro.Sheets(1)\n\
         Debug.Print otro.Sheets.Count, ActiveSheet.Index, ActiveSheet.ListObjects(1).Name, Range(\"E3\").Formula, otro.Names.Count\n\
         ThisWorkbook.Sheets(\"Dos\").Move Before:=otro.Sheets(1)\n\
         Debug.Print otro.Sheets(1).Name, otro.Sheets(1).Range(\"A1\").Value, ThisWorkbook.Sheets.Count, ThisWorkbook.Sheets(1).Range(\"E1\").Formula\n\
         On Error Resume Next\nThisWorkbook.Sheets(1).Move Before:=otro.Sheets(1)\nDebug.Print Err.Number, otro.Sheets.Count",
    )
    .unwrap();
    assert_eq!(out[0], "False\t2\tTrue\tNorte\tTrue\tFalse");
    assert!(out[1].starts_with("15\tFalse\t=B2*Doble\t"), "{out:?}");
    assert!(out[1].ends_with("\t=ROWS(Table1)\t5"), "{out:?}");
    // The second copy finds its table's name and the workbook's taken.
    assert_eq!(out[2], "3\t1\tTable2\t=ROWS(Table2)\t2");
    assert_eq!(out[3], "Dos\t5\t1\t=#REF!*3");
    assert_eq!(out[4], "1004\t4");
}

#[test]
fn a_macro_edits_a_sheet_protected_from_the_person_only() {
    let mut s = list();
    let out = run(
        &mut s,
        "ActiveSheet.Protect \"clave\"\nDebug.Print ActiveSheet.ProtectContents, ActiveSheet.ProtectionMode\n\
         On Error Resume Next\nRange(\"A2\").Value = \"no\"\nDebug.Print Err.Number <> 0, Range(\"A2\").Value\nErr.Clear\n\
         ActiveSheet.Unprotect \"mal\"\nDebug.Print Err.Number <> 0, ActiveSheet.ProtectContents\nErr.Clear\n\
         ActiveSheet.Protect Password:=\"clave\", UserInterfaceOnly:=True\nDebug.Print Err.Number, ActiveSheet.ProtectionMode\n\
         Range(\"A2\").Value = \"si\"\nDebug.Print Err.Number, Range(\"A2\").Value, ActiveSheet.ProtectContents",
    )
    .unwrap();
    assert_eq!(out, ["True\tFalse", "True\tNorte", "True\tTrue", "0\tTrue", "0\tsi\tTrue"]);
    // The person still can't.
    assert!(s.execute("cell.set", json!({"cell": "A2", "input": "x"})).is_err());
    assert_eq!(s.doc().unwrap().wb.sheets[0].value(CellRef::parse("A2").unwrap()), Value::text("si"));
    let out = run(&mut s, "ActiveSheet.Unprotect \"clave\"\nDebug.Print ActiveSheet.ProtectContents, ActiveSheet.ProtectionMode").unwrap();
    assert_eq!(out, ["False\tFalse"]);
}

#[test]
fn a_range_is_indexed_like_a_collection() {
    let out = printed(
        "Set r = Range(\"A1:C6\")\nDebug.Print r(2, 2).Value, r(4).Value, r.Item(3, 1).Address, r.Cells(3, \"B\").Value, r.Rows.Item(2).Address\n\
         r(2, 2) = 11\nr.Item(3, 2).Value = 21\nDebug.Print Range(\"B2\").Value, Range(\"B3\").Value",
    );
    assert_eq!(out, ["10\tNorte\t$A$3\t20\t$A$2:$C$2", "11\t21"]);
}

#[test]
fn a_filter_shows_dates_by_period_and_by_group() {
    let list = "Range(\"A1\").Value = \"Fecha\"\nFor i = 2 To 6\nCells(i, 1).Value = Array(Date, Date - 1, DateSerial(1999, 3, 15), DateSerial(1999, 4, 2), \"sin fecha\")(i - 2)\nNext\n";
    let shown = "\nFor i = 2 To 6\nIf Not Rows(i).Hidden Then Debug.Print i;\nNext\nDebug.Print";
    for (filter, rows) in [
        ("1, xlFilterToday, xlFilterDynamic", " 2 "),
        ("1, xlFilterYesterday, xlFilterDynamic", " 3 "),
        ("1, Operator:=xlFilterValues, Criteria2:=Array(0, \"1/1/1999\")", " 4  5 "),
        ("1, Operator:=xlFilterValues, Criteria2:=Array(1, \"4/1/1999\", 2, \"3/15/1999\")", " 4  5 "),
        ("1, Array(\"sin fecha\"), xlFilterValues, Array(1, DateSerial(1999, 3, 1))", " 4  6 "),
    ] {
        assert_eq!(printed(&format!("Cells.Clear\n{list}Range(\"A1:A6\").AutoFilter {filter}{shown}")).concat(), rows, "{filter}");
    }
    let march = printed(&format!(
        "Cells.Clear\n{list}Range(\"A1:A6\").AutoFilter 1, xlFilterAllDatesInPeriodFebruray, xlFilterDynamic\nRange(\"A1:A6\").AutoFilter 1, xlFilterAllDatesInPeriodMarch, xlFilterDynamic\nDebug.Print Rows(4).Hidden, Rows(5).Hidden"
    ));
    assert_eq!(march, ["False\tTrue"]);
}

#[test]
fn what_each_column_shows_can_be_read() {
    let out = printed(
        "Dim f As Object\nRange(\"A1:C6\").AutoFilter 2, \">=20\", xlAnd, \"<50\"\n\
         Set f = ActiveSheet.AutoFilter.Filters\nDebug.Print f.Count, f(1).On, f(2).On, f(2).Criteria1, f(2).Operator, f(2).Criteria2\n\
         Range(\"A1:C6\").AutoFilter 1, Array(\"Sur\", \"Este\"), xlFilterValues\nDebug.Print f(1).Operator, f(1).Criteria1(1), f(1).Criteria1(2)\n\
         Range(\"A1:C6\").AutoFilter 1, \"Norte\"\nDebug.Print f(1).Criteria1\n\
         On Error Resume Next\nDebug.Print f(3).Criteria1\nDebug.Print Err.Number\nErr.Clear\nDebug.Print f(9).On\nDebug.Print Err.Number",
    );
    assert_eq!(out, ["3\tFalse\tTrue\t>=20\t1\t<50", "7\t=Sur\t=Este", "=Norte", "1004", "9"]);
}

#[test]
fn a_filter_shows_the_rows_with_an_icon() {
    let out = printed(
        "Range(\"B2:B6\").FormatConditions.AddIconSetCondition.IconSet = ActiveWorkbook.IconSets(xl3TrafficLights1)\n\
         Range(\"A1:C6\").AutoFilter 2, ActiveWorkbook.IconSets(xl3TrafficLights1).Item(3), xlFilterIcon\n\
         For i = 2 To 6\nIf Not Rows(i).Hidden Then Debug.Print Cells(i, 2).Value;\nNext\nDebug.Print\n\
         Debug.Print ActiveSheet.AutoFilter.Filters(2).Criteria1.Index",
    );
    assert_eq!(out, [" 40  50 ", "3"]);
}

#[test]
fn application_calls_a_worksheet_function_and_gives_its_error_back() {
    let out = printed(
        "Debug.Print Application.Match(\"Sur\", Range(\"A1:A6\"), 0), IsError(Application.Match(\"Nada\", Range(\"A1:A6\"), 0)), Application.Sum(Range(\"B2:B6\"))\n\
         Debug.Print Application.Pi, WorksheetFunction.Norm_S_Dist(0, True), Application.StDev_P(1, 3)",
    );
    assert_eq!(out, ["3\tTrue\t150", "3.14159265358979\t0.5\t1"]);
    assert!(
        run(&mut list(), "Debug.Print WorksheetFunction.Match(\"Nada\", Range(\"A1:A6\"), 0)")
            .unwrap_err()
            .contains("Unable to get the match property")
    );
    assert!(run(&mut list(), "Application.Nothing_Like_It").unwrap_err().contains("438"));
}
