// SPDX-License-Identifier: MIT OR Apache-2.0
//! PivotTables from VBA, with the code Excel's recorder writes and the code people write.

use serde_json::json;

use super::table_tests::run;
use crate::Session;

/// Zona, Producto, Fecha, Ventas in A1:D9 of the sheet Datos, and an empty sheet Informe.
fn sales() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute(
        "range.setValues",
        json!({"range": "A1", "values": [
            ["Zona", "Producto", "Fecha", "Ventas"],
            ["Norte", "Pan", "1/15/2026", 10], ["Sur", "Pan", "2/10/2026", 20],
            ["Norte", "Sal", "3/3/2026", 30], ["Este", "Sal", "4/20/2026", 40],
            ["Sur", "Sal", "5/5/2026", 50], ["Este", "Pan", "6/30/2026", 60],
            ["Norte", "Pan", "7/4/2026", 70], ["Sur", "Pan", "8/8/2026", 80]
        ]}),
    )
    .unwrap();
    s.execute("sheet.rename", json!({"name": "Datos"})).unwrap();
    s.execute("home.insertSheet", json!({"name": "Informe"})).unwrap();
    s.execute("sheet.activate", json!({"sheet": "Datos"})).unwrap();
    s
}

const MAKE: &str = "Dim pc As Object, pt As Object, pf As Object, pi As Object\n\
    Set pc = ActiveWorkbook.PivotCaches.Create(SourceType:=xlDatabase, SourceData:=Worksheets(\"Datos\").Range(\"A1\").CurrentRegion)\n\
    Set pt = pc.CreatePivotTable(TableDestination:=Worksheets(\"Informe\").Range(\"B5\"), TableName:=\"Resumen\")\n";
/// Zona in the rows, Producto in the columns and the sum of Ventas.
const FILL: &str = "pt.PivotFields(\"Zona\").Orientation = xlRowField\n\
    pt.PivotFields(\"Producto\").Orientation = xlColumnField\n\
    pt.AddDataField pt.PivotFields(\"Ventas\"), \"Total\", xlSum\n";

fn printed(body: &str) -> Vec<String> {
    run(&mut sales(), &format!("{MAKE}{FILL}{body}")).unwrap()
}

fn fails(body: &str) -> String {
    run(&mut sales(), &format!("{MAKE}{FILL}{body}")).unwrap_err()
}

#[test]
fn a_recorded_macro_makes_a_pivot_table() {
    // As Excel's recorder writes it, with the block of settings it always adds.
    let body = "Sheets.Add\nActiveSheet.Name = \"Nueva\"\n\
        ActiveWorkbook.PivotCaches.Create(SourceType:=xlDatabase, SourceData:= _\n\"Datos!R1C1:R9C4\", Version:=8).CreatePivotTable TableDestination:= _\n\
        \"Nueva!R3C1\", TableName:=\"TablaDinámica1\", DefaultVersion:=8\n\
        Sheets(\"Nueva\").Select\nCells(3, 1).Select\n\
        With ActiveSheet.PivotTables(\"TablaDinámica1\")\n.ColumnGrand = True\n.HasAutoFormat = True\n.DisplayErrorString = False\n\
        .DisplayNullString = True\n.EnableDrilldown = True\n.ErrorString = \"\"\n.MergeLabels = False\n.NullString = \"\"\n.PageFieldOrder = 2\n\
        .PageFieldWrapCount = 0\n.PreserveFormatting = True\n.RowGrand = True\n.SaveData = True\n.PrintTitles = False\n\
        .RepeatItemsOnEachPrintedPage = True\n.TotalsAnnotation = False\n.CompactRowIndent = 1\n.InGridDropZones = False\n\
        .DisplayFieldCaptions = True\n.DisplayMemberPropertyTooltips = False\n.DisplayContextTooltips = True\n.ShowDrillIndicators = True\n\
        .PrintDrillIndicators = False\n.AllowMultipleFilters = False\n.SortUsingCustomLists = True\n.FieldListSortAscending = False\n\
        .ShowValuesRow = False\n.CalculatedMembersInFilters = False\n.RowAxisLayout xlCompactRow\nEnd With\n\
        With ActiveSheet.PivotTables(\"TablaDinámica1\").PivotCache\n.RefreshOnFileOpen = False\n.MissingItemsLimit = xlMissingItemsDefault\nEnd With\n\
        ActiveSheet.PivotTables(\"TablaDinámica1\").RepeatAllLabels xlRepeatLabels\n\
        With ActiveSheet.PivotTables(\"TablaDinámica1\").PivotFields(\"Zona\")\n.Orientation = xlRowField\n.Position = 1\nEnd With\n\
        ActiveSheet.PivotTables(\"TablaDinámica1\").AddDataField ActiveSheet.PivotTables( _\n\"TablaDinámica1\").PivotFields(\"Ventas\"), \"Suma de Ventas\", xlSum\n\
        With ActiveSheet.PivotTables(\"TablaDinámica1\").PivotFields(\"Suma de Ventas\")\n.Caption = \"Media de Ventas\"\n.Function = xlAverage\n\
        .NumberFormat = \"0.00\"\nEnd With\n\
        Debug.Print Range(\"A4\").Value, Range(\"B4\").Text, Range(\"A7\").Value, ActiveSheet.PivotTables(1).TableRange1.Address";
    assert_eq!(run(&mut sales(), body).unwrap(), ["Este\t50.00\tGrand Total\t$A$3:$B$7"]);
}

#[test]
fn a_pivot_is_made_filled_and_read() {
    let out = printed(
        "Debug.Print ActiveSheet.Name, TypeName(pt), pt.Name, pt.Parent.Name, Worksheets(\"Informe\").PivotTables.Count\n\
         Debug.Print pt.TableRange1.Address, pt.DataBodyRange.Address, pt.RowRange.Address, pt.ColumnRange.Address, pt.PageRange Is Nothing\n\
         Debug.Print pt.PivotFields.Count, pt.RowFields.Count, pt.ColumnFields(1).Name, pt.DataFields(1).Name, pt.DataFields(1).SourceName, pt.PageFields.Count\n\
         Debug.Print pt.GetPivotData(\"Total\", \"Zona\", \"Norte\", \"Producto\", \"Pan\").Value, pt.GetPivotData(\"Total\", \"Zona\", \"Sur\").Value, pt.GetPivotData(\"Total\").Value\n\
         Debug.Print pt.SourceData, pc.RecordCount, pt.PivotCache.Index, ActiveWorkbook.PivotCaches.Count\n\
         Debug.Print pt.DataBodyRange(1, 2).Value, Worksheets(\"Informe\").Range(\"C7\").PivotTable.Name, pt.Location",
    );
    assert_eq!(
        out,
        [
            "Datos\tPivotTable\tResumen\tInforme\t1",
            "$B$5:$E$10\t$C$7:$E$10\t$B$6:$B$10\t$C$5:$E$6\tTrue",
            "4\t1\tProducto\tTotal\tVentas\t0",
            "80\t150\t360",
            "Datos!R1C1:R9C4\t8\t1\t1",
            "40\tResumen\tInforme!$B$5",
        ]
    );
}

#[test]
fn fields_change_place_and_leave() {
    let out = printed(
        "pt.PivotFields(\"Producto\").Orientation = xlRowField\npt.PivotFields(\"Producto\").Position = 1\n\
         Debug.Print pt.RowFields(1).Name, pt.RowFields(2).Name, pt.PivotFields(\"Zona\").Position, pt.ColumnFields.Count\n\
         pt.PivotFields(\"Zona\").Orientation = xlHidden\nDebug.Print pt.RowFields.Count, pt.PivotFields(\"Zona\").Orientation, pt.HiddenFields.Count\n\
         With pt.PivotFields(\"Ventas\")\n.Orientation = xlDataField\n.Function = xlMax\n.NumberFormat = \"0.0\"\n.Caption = \"Ventas \"\nEnd With\n\
         Debug.Print pt.DataFields.Count, pt.DataFields(2).Name & \"|\", pt.DataFields(2).Function = xlMax, pt.ColumnFields(1).Name\n\
         pt.DataPivotField.Orientation = xlRowField\nDebug.Print pt.DataPivotField.Orientation, pt.RowFields.Count\n\
         For Each pf In pt.DataFields\npf.Orientation = xlHidden\nNext\nDebug.Print pt.DataFields.Count\n\
         pt.AddFields RowFields:=Array(\"Zona\", \"Producto\"), PageFields:=\"Fecha\"\n\
         Debug.Print pt.RowFields(1).Name, pt.RowFields(2).Name, pt.PageFields(1).Name, pt.PageRange.Address\n\
         pt.ClearTable\nDebug.Print pt.VisibleFields.Count",
    );
    assert_eq!(out, ["Producto\tZona\t2\t0", "1\t0\t2", "2\tVentas |\tTrue\tValues", "1\t2", "0", "Zona\tProducto\tFecha\t$B$3:$C$3", "0"]);
}

#[test]
fn a_field_a_macro_holds_follows_its_captions() {
    let out = printed(
        "Set pf = pt.DataFields(1)\npf.Caption = \"A\"\npf.Caption = \"B\"\npf.Caption = \"Total\"\npf.Function = xlCount\nDebug.Print pf.Caption, pf.Function\n\
         Set pi = pt.AddDataField(pt.PivotFields(\"Ventas\"))\nDebug.Print pi.Caption\npi.Function = xlMin\nDebug.Print pi.Caption, pi.DataRange.Cells(1, 1).Value",
    );
    assert_eq!(out[0], "Total\t-4112");
    assert_eq!(out[1], "Sum of Ventas");
    assert_eq!(out[2], "Min of Ventas\t60");
}

#[test]
fn items_filter_and_one_always_stays() {
    let out = printed(
        "Set pf = pt.PivotFields(\"Zona\")\nDebug.Print pf.PivotItems.Count, pf.PivotItems(1).Name, pf.PivotItems(\"sur\").Position\n\
         pf.PivotItems(\"Este\").Visible = False\nDebug.Print pf.VisibleItems.Count, pf.HiddenItems(1).Name, pt.GetPivotData(\"Total\").Value\n\
         For Each pi In pf.PivotItems\nDebug.Print pi.Name, pi.Visible\nNext\n\
         pf.PivotItems(\"Este\").Visible = True\nDebug.Print pf.HiddenItems.Count\n\
         pf.PivotItems(\"Sur\").Visible = False\npf.ClearAllFilters\nDebug.Print pf.VisibleItems.Count\n\
         pf.Orientation = xlPageField\npf.CurrentPage = \"Norte\"\nDebug.Print pf.CurrentPage, pf.CurrentPage.Name, pt.GetPivotData(\"Total\").Value\n\
         pf.CurrentPage = \"(All)\"\nDebug.Print pf.CurrentPage, pt.GetPivotData(\"Total\").Value\n\
         pf.CurrentPage = \"Sur\"\npt.ClearAllFilters\nDebug.Print pt.GetPivotData(\"Total\").Value",
    );
    assert_eq!(out, ["3\tEste\t3", "2\tEste\t260", "Este\tFalse", "Norte\tTrue", "Sur\tTrue", "0", "3", "Norte\tNorte\t110", "(All)\t360", "360"]);
    assert!(fails("For Each pi In pt.PivotFields(\"Zona\").PivotItems\npi.Visible = False\nNext").contains("Unable to set the Visible property"));
    assert!(fails("pt.PivotFields(\"Zona\").PivotItems(\"Nadie\").Visible = False").contains("PivotItems"));
}

#[test]
fn the_report_is_sorted_laid_out_and_styled() {
    let out = printed(
        "pt.PivotFields(\"Zona\").AutoSort xlDescending, \"Total\"\n\
         Debug.Print pt.RowRange.Cells(2, 1).Value, pt.PivotFields(\"Zona\").AutoSortOrder, pt.PivotFields(\"Zona\").AutoSortField\n\
         pt.PivotFields(\"Zona\").AutoSort xlDescending, \"Zona\"\nDebug.Print pt.RowRange.Cells(2, 1).Value, pt.PivotFields(\"Zona\").PivotItems(1).Name\n\
         pt.PivotFields(\"Producto\").Orientation = xlRowField\npt.RowAxisLayout xlTabularRow\npt.RepeatAllLabels xlRepeatLabels\n\
         Debug.Print pt.PivotFields(\"Zona\").Subtotals(1), pt.TableRange1.Rows.Count\n\
         pt.PivotFields(\"Zona\").Subtotals = Array(False, False, False, False, False, False, False, False, False, False, False, False)\n\
         Debug.Print pt.PivotFields(\"Zona\").Subtotals(1), pt.TableRange1.Rows.Count, pt.TableRange1.Cells(3, 1).Value\n\
         pt.PivotFields(\"Zona\").Subtotals(1) = True\nDebug.Print pt.PivotFields(\"Zona\").Subtotals(1)\n\
         pt.ColumnGrand = False\npt.RowGrand = False\nDebug.Print pt.ColumnGrand, pt.RowGrand\n\
         pt.TableStyle2 = \"PivotStyleMedium9\"\npt.Name = \"Otra\"\nDebug.Print pt.TableStyle2, Worksheets(\"Informe\").PivotTables(\"otra\").Name\n\
         pt.PivotFields(\"Zona\").PivotItems(\"Sur\").ShowDetail = False\nDebug.Print pt.PivotFields(\"Zona\").PivotItems(\"Sur\").ShowDetail, pt.PivotFields(\"Zona\").ShowDetail\n\
         pt.DataFields(1).Calculation = xlPercentOfTotal\nDebug.Print pt.DataFields(1).Calculation",
    );
    assert_eq!(
        out,
        ["Sur\t2\tTotal", "Sur\tSur", "True\t11", "False\t8\tSur", "True", "False\tFalse", "PivotStyleMedium9\tOtra", "False\tFalse", "8"]
    );
}

#[test]
fn a_pivot_follows_its_data() {
    let out = printed(
        "Worksheets(\"Datos\").Range(\"D2\").Value = 1010\npt.RefreshTable\nDebug.Print pt.GetPivotData(\"Total\").Value\n\
         Worksheets(\"Datos\").Range(\"D2\").Value = 10\npt.PivotCache.Refresh\nDebug.Print pt.GetPivotData(\"Total\").Value\n\
         Worksheets(\"Datos\").Range(\"A10:D10\").Value = Array(\"Oeste\", \"Pan\", 46000, 5)\n\
         pt.ChangePivotCache ActiveWorkbook.PivotCaches.Create(xlDatabase, \"Datos!A1:D10\")\nDebug.Print pt.GetPivotData(\"Total\").Value, pt.SourceData\n\
         Worksheets(\"Datos\").Range(\"D10\").Value = 6\nActiveWorkbook.RefreshAll\nDebug.Print pt.GetPivotData(\"Total\").Value\n\
         pt.CalculatedFields.Add \"Doble\", \"=Ventas*2\"\npt.PivotFields(\"Doble\").Orientation = xlDataField\n\
         Debug.Print pt.CalculatedFields.Count, pt.CalculatedFields(1).Formula, pt.GetPivotData(\"Sum of Doble\").Value\n\
         pt.TableRange2.Clear\nDebug.Print Worksheets(\"Informe\").PivotTables.Count, Application.CountA(Worksheets(\"Informe\").Cells)",
    );
    assert_eq!(out, ["1360", "360", "365\tDatos!R1C1:R10C4", "366", "1\t=Ventas*2\t732", "0\t0"]);
}

#[test]
fn sources_and_places_are_understood_however_they_are_written() {
    let out = run(
        &mut sales(),
        "Worksheets(\"Datos\").ListObjects.Add(1, Worksheets(\"Datos\").Range(\"A1:D9\"), , 1).Name = \"Lista\"\n\
         Dim pt As Object\nSet pt = ActiveWorkbook.PivotCaches.Create(xlDatabase, \"Lista\").CreatePivotTable(\"'Informe'!R3C2\")\n\
         pt.AddDataField pt.PivotFields(\"Ventas\")\nDebug.Print pt.SourceData, pt.TableRange1.Address, pt.PivotFields(4).Name\n\
         Set pt = Worksheets(\"Informe\").PivotTableWizard(xlDatabase, \"Datos!C1:C4\", Worksheets(\"Informe\").Range(\"H3\"), \"Entera\")\n\
         pt.AddDataField pt.PivotFields(\"Ventas\")\nDebug.Print pt.SourceData, pt.DataBodyRange.Value\n\
         Set pt = Worksheets(\"Informe\").PivotTables.Add(ActiveWorkbook.PivotCaches(1), Worksheets(\"Informe\").Range(\"M3\"), \"Tercera\")\nDebug.Print pt.PivotCache.Index\n\
         Set pt = ActiveWorkbook.PivotCaches.Create(xlDatabase, \"Lista\").CreatePivotTable(\"\")\nDebug.Print pt.Parent.Name = ActiveSheet.Name, Worksheets.Count",
    )
    .unwrap();
    assert_eq!(out, ["Lista\t$B$3:$B$4\tVentas", "Datos!C1:C4\t360", "1", "True\t3"]);
}

#[test]
fn what_a_pivot_cannot_do_says_so() {
    assert!(fails("pt.PivotFields(\"Nada\").Orientation = xlRowField").contains("Unable to get the PivotFields property"));
    assert!(fails("pt.NullString = \"-\"").contains("nullstring"));
    assert!(fails("pt.PivotFields(\"Zona\").Position = 5").contains("Position"));
    assert!(fails("pt.DataFields(1).Calculation = xlDifferenceFrom").contains("calculation"));
    assert!(fails("pt.PivotFields(\"Zona\").Subtotals(2) = True").contains("Subtotals(1)"));
    assert!(fails("Debug.Print Worksheets(\"Datos\").Range(\"A1\").PivotTable.Name").contains("Unable to get the PivotTable property"));
    assert!(fails("pt.TableRange2.Clear\npt.RefreshTable").contains("the PivotTable is gone"));
    // The report doesn't take cells that hold something, unless the macro turned the warnings off.
    let busy = "Worksheets(\"Informe\").Range(\"C11\").Value = \"x\"\npt.PivotFields(\"Fecha\").Orientation = xlRowField";
    assert!(fails(busy).contains("already data"));
    assert!(printed(&format!("Application.DisplayAlerts = False\n{busy}")).is_empty());
}
