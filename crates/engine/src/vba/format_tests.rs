// SPDX-License-Identifier: MIT OR Apache-2.0
//! Colours, conditional formats, validation, sorting, goal seek and charts from VBA.

use celdas_core::CellRef;
use celdas_model::{CfRule, ChartKind, Color, LegendPos, PatternType};
use serde_json::json;

use super::consts::excel_constant;
use super::table_tests::{self, list};
use crate::Session;

/// What `body` prints, its columns separated by a blank.
fn run(s: &mut Session, body: &str) -> Result<Vec<String>, String> {
    table_tests::run(s, body).map(|out| out.iter().map(|l| l.replace('\t', " ")).collect())
}

fn printed(body: &str) -> Vec<String> {
    run(&mut list(), body).unwrap()
}

/// Runs `body` on the list and gives the workbook back.
fn after(body: &str) -> Session {
    let mut s = list();
    run(&mut s, body).unwrap();
    s
}

fn fails(body: &str) -> String {
    run(&mut list(), body).unwrap_err()
}

#[test]
fn colours_are_said_in_four_ways() {
    let out = printed(
        "Debug.Print Range(\"A1\").Interior.Color, Range(\"A1\").Interior.ColorIndex, Range(\"A1\").Interior.Pattern\n\
         Range(\"A1\").Interior.ColorIndex = 6\nRange(\"A1\").Font.ColorIndex = 3\n\
         Debug.Print Range(\"A1\").Interior.Color, Range(\"A1\").Interior.ColorIndex, Range(\"A1\").Interior.Pattern, Range(\"A1\").Font.Color\n\
         Range(\"A2\").Interior.ThemeColor = xlThemeColorAccent1\nRange(\"A2\").Interior.TintAndShade = 0.4\n\
         Debug.Print Range(\"A2\").Interior.ThemeColor, Range(\"A2\").Interior.TintAndShade, Range(\"A2\").Interior.Color > 0\n\
         Range(\"A1\").Interior.Pattern = xlNone\nDebug.Print Range(\"A1\").Interior.Color",
    );
    assert_eq!(out, ["16777215 -4142 -4142", "65535 6 1 255", "5 0.4 True", "16777215"]);
}

#[test]
fn a_recorded_pattern_keeps_the_colour_under_its_lines() {
    let s = after(
        "With Range(\"B2:B3\").Interior\n.Pattern = xlGray25\n.PatternColorIndex = xlAutomatic\n.Color = 65535\n.TintAndShade = 0\n.PatternTintAndShade = 0\nEnd With\n\
         Range(\"B2\").Interior.PatternColor = 255",
    );
    let wb = &s.doc().unwrap().wb;
    let sh = wb.sheet(0).unwrap();
    let f = wb.styles.get(sh.style_id(CellRef::new(1, 1))).fill;
    assert_eq!((f.pattern, f.fg, f.bg), (PatternType::Gray25, Color::rgb(255, 0, 0), Color::rgb(255, 255, 0)));
}

#[test]
fn the_tab_has_a_colour_and_loses_it() {
    let out = printed(
        "Debug.Print ActiveSheet.Tab.Color, ActiveSheet.Tab.ColorIndex\nActiveSheet.Tab.Color = 255\nDebug.Print ActiveSheet.Tab.Color, ActiveSheet.Tab.ColorIndex\n\
         ActiveSheet.Tab.ColorIndex = xlNone\nDebug.Print ActiveSheet.Tab.Color",
    );
    assert_eq!(out, ["False -4142", "255 3", "False"]);
}

#[test]
fn a_conditional_format_is_made_as_excel_records_it() {
    let mut s = list();
    let out = run(
        &mut s,
        "Range(\"B2:B6\").Select\nSelection.FormatConditions.Add Type:=xlCellValue, Operator:=xlGreater, Formula1:=\"=25\"\n\
         Selection.FormatConditions(Selection.FormatConditions.Count).SetFirstPriority\n\
         With Selection.FormatConditions(1).Font\n.Color = -16383844\n.TintAndShade = 0\n.Bold = True\nEnd With\n\
         With Selection.FormatConditions(1).Interior\n.PatternColorIndex = xlAutomatic\n.Color = 13551615\n.TintAndShade = 0\nEnd With\n\
         Selection.FormatConditions(1).StopIfTrue = False\n\
         Set r = Selection.FormatConditions(1)\nDebug.Print TypeName(r), r.Type, r.Operator, r.Formula1, r.StopIfTrue, r.Interior.Color, r.Font.Bold, r.AppliesTo.Address\n\
         Debug.Print Range(\"D1\").FormatConditions.Count, Range(\"B3\").FormatConditions.Count",
    )
    .unwrap();
    assert_eq!(out, ["FormatCondition 1 5 =25 False 13551615 True $B$2:$B$6", "0 1"]);
    let sh = s.doc().unwrap().wb.sheet(0).unwrap();
    let CfRule::CellIs { a, style, .. } = &sh.cond_formats[0].rule else { panic!("{:?}", sh.cond_formats[0]) };
    assert_eq!((a.as_str(), style.fill.fg, style.font.color), ("25", Color::rgb(0xFF, 0xC7, 0xCE), Color::rgb(0x9C, 0, 6)));
    // One step to undo it all.
    s.execute("edit.undo", json!({})).unwrap();
    assert!(s.doc().unwrap().wb.sheet(0).unwrap().cond_formats.is_empty());
}

#[test]
fn a_formula_rule_is_written_for_the_active_cell() {
    let s = after("Range(\"A2\").Select\nRange(\"A2:C6\").FormatConditions.Add Type:=xlExpression, Formula1:=\"=$B2>25\"");
    let c = &s.doc().unwrap().wb.sheet(0).unwrap().cond_formats[0];
    assert!(matches!(&c.rule, CfRule::Expression { formula, .. } if formula == "$B2>25"), "{c:?}");
    let s = after("Range(\"A1\").Select\nRange(\"A2:C6\").FormatConditions.Add Type:=xlExpression, Formula1:=\"=$B1>25\"");
    let c = &s.doc().unwrap().wb.sheet(0).unwrap().cond_formats[0];
    assert!(matches!(&c.rule, CfRule::Expression { formula, .. } if formula == "$B2>25"), "{c:?}");
}

#[test]
fn every_kind_of_rule_is_made_and_read() {
    let out = printed(
        "With Range(\"B2:B6\")\n\
         .FormatConditions.AddColorScale ColorScaleType:=3\n.FormatConditions(1).ColorScaleCriteria(2).Type = xlConditionValuePercentile\n\
         .FormatConditions(1).ColorScaleCriteria(2).Value = 40\n.FormatConditions(1).ColorScaleCriteria(1).FormatColor.Color = 255\n\
         Debug.Print .FormatConditions(1).Type, .FormatConditions(1).ColorScaleCriteria.Count, .FormatConditions(1).ColorScaleCriteria(2).Value, .FormatConditions(1).ColorScaleCriteria(1).FormatColor.Color\n\
         Set x = .FormatConditions.AddDatabar\nx.BarColor.Color = 65280\nx.ShowValue = False\nx.BarFillType = xlDataBarFillSolid\nx.MinPoint.Modify newtype:=xlConditionValueNumber, newvalue:=5\n\
         Debug.Print x.Type, x.BarColor.Color, x.ShowValue, x.BarFillType, x.MinPoint.Value\n\
         Set x = .FormatConditions.AddIconSetCondition\nx.IconSet = ActiveWorkbook.IconSets(xl5Arrows)\nx.ReverseOrder = True\nx.IconCriteria(2).Value = 15\n\
         Debug.Print x.Type, x.IconSet.ID, x.ReverseOrder, x.IconCriteria(2).Value, x.IconCriteria.Count\n\
         Set x = .FormatConditions.AddTop10\nx.TopBottom = xlTop10Bottom\nx.Rank = 2\nDebug.Print x.Type, x.TopBottom, x.Rank, x.Percent\n\
         Set x = .FormatConditions.AddUniqueValues\nx.DupeUnique = xlDuplicate\nDebug.Print x.Type, x.DupeUnique\n\
         Set x = .FormatConditions.AddAboveAverage\nx.AboveBelow = xlBelowAverage\nDebug.Print x.Type, x.AboveBelow\n\
         Set x = .FormatConditions.Add(Type:=xlTextString, String:=\"No\", TextOperator:=xlBeginsWith)\nDebug.Print x.Type, x.Text, x.TextOperator\n\
         Set x = .FormatConditions.Add(Type:=xlTimePeriod, DateOperator:=xlLastWeek)\nDebug.Print x.Type, x.DateOperator\n\
         Debug.Print .FormatConditions.Count\nx.Delete\nDebug.Print .FormatConditions.Count\nEnd With\n\
         Range(\"B2:B3\").FormatConditions.Delete\nDebug.Print Range(\"B2:B3\").FormatConditions.Count, Range(\"B2:B6\").FormatConditions.Count, Range(\"B4\").FormatConditions(1).AppliesTo.Address",
    );
    assert_eq!(out, ["3 3 40 255", "4 65280 False 0 5", "6 14 True 15 5", "5 0 2 False", "8 1", "12 1", "9 No 2", "11 4", "8", "7", "0 7 $B$4:$B$6"]);
}

#[test]
fn precedence_is_what_the_macro_says() {
    let s = after(
        "Range(\"B2:B6\").FormatConditions.Add xlCellValue, xlLess, \"=1\"\nSet x = Range(\"B2:B6\").FormatConditions.Add(xlCellValue, xlLess, \"=2\")\nx.SetFirstPriority\nx.Font.Bold = True",
    );
    let sh = s.doc().unwrap().wb.sheet(0).unwrap();
    let shown: Vec<_> =
        sh.cond_formats.iter().map(|c| (c.priority, matches!(&c.rule, CfRule::CellIs { a, style, .. } if a == "2" && style.font.bold))).collect();
    assert_eq!(shown, [(1, true), (2, false)]);
}

#[test]
fn a_bad_rule_is_an_error_the_macro_can_handle() {
    assert!(fails("Range(\"A1\").FormatConditions.Add Type:=99").contains('5'));
    assert!(fails("Range(\"A1\").FormatConditions(1).Delete").contains('9'));
    assert!(fails("Range(\"A1\").FormatConditions.Add Type:=xlExpression, Formula1:=\"=SUM(\"").len() > 5);
    assert!(fails("Set x = Range(\"A1\").FormatConditions.AddColorScale(3)\nx.Font.Bold = True").contains("font"));
}

#[test]
fn validation_is_made_read_changed_and_deleted() {
    let mut s = list();
    let out = run(
        &mut s,
        "With Range(\"A2:A6\").Validation\n.Delete\n.Add Type:=xlValidateList, AlertStyle:=xlValidAlertStop, Operator:=xlBetween, Formula1:=\"Norte,Sur,Este\"\n\
         .IgnoreBlank = True\n.InCellDropdown = True\n.ErrorTitle = \"Zona\"\n.ErrorMessage = \"No existe\"\n.ShowError = True\n\
         Debug.Print .Type, .Formula1, .AlertStyle, .ErrorTitle, .Value\nEnd With\n\
         Range(\"B2:B6\").Validation.Add xlValidateWholeNumber, xlValidAlertWarning, xlBetween, 1, 45\n\
         Debug.Print Range(\"B3\").Validation.Formula1, Range(\"B3\").Validation.Formula2, Range(\"B2:B6\").Validation.Value\n\
         Range(\"B2:B6\").Validation.Modify xlValidateWholeNumber, xlValidAlertStop, xlGreater, \"5\"\n\
         Debug.Print Range(\"B3\").Validation.Operator, Range(\"B3\").Validation.Formula1, Range(\"B3\").Validation.AlertStyle\n\
         Range(\"A3\").Validation.Delete\nOn Error Resume Next\ni = Range(\"A3\").Validation.Type\nDebug.Print Err.Number",
    )
    .unwrap();
    assert_eq!(out, ["3 Norte,Sur,Este 1 Zona True", "1 45 False", "5 5 1", "1004"]);
    let answer = s.execute("data.validate", json!({"cell": "A4", "input": "Oeste"})).unwrap();
    assert_eq!(answer["ok"], false, "{answer}");
    // Excel refuses a second rule on cells that have one.
    assert!(fails("Range(\"A1\").Validation.Add 3, , , \"a,b\"\nRange(\"A1:A2\").Validation.Add 3, , , \"a,b\"").contains("1004"));
}

#[test]
fn a_list_from_cells_is_written_for_the_active_cell() {
    let s = after("Range(\"E2\").Select\nRange(\"E2:E4\").Validation.Add Type:=xlValidateList, Formula1:=\"=$A$2:$A$5\"");
    assert_eq!(s.doc().unwrap().wb.sheet(0).unwrap().validations[0].f1, "$A$2:$A$5");
}

#[test]
fn a_sheet_sorts_as_excel_records_it() {
    let mut s = list();
    run(
        &mut s,
        "ActiveSheet.Sort.SortFields.Clear\n\
         ActiveSheet.Sort.SortFields.Add2 Key:=Range(\"A2:A6\"), SortOn:=xlSortOnValues, Order:=xlAscending, DataOption:=xlSortNormal\n\
         ActiveSheet.Sort.SortFields.Add2 Key:=Range(\"B2:B6\"), SortOn:=xlSortOnValues, Order:=xlDescending, DataOption:=xlSortNormal\n\
         With ActiveSheet.Sort\n.SetRange Range(\"A1:C6\")\n.Header = xlYes\n.MatchCase = False\n.Orientation = xlTopToBottom\n.SortMethod = xlPinYin\n.Apply\nEnd With",
    )
    .unwrap();
    let sh = s.doc().unwrap().wb.sheet(0).unwrap();
    let col = |c: u32| (0..6).map(|r| sh.value(CellRef::new(r, c)).display()).collect::<Vec<_>>();
    assert_eq!(col(0), ["Zona", "Este", "Norte", "Norte", "Sur", ""]);
    assert_eq!(col(1), ["Ventas", "40", "30", "10", "20", "50"]);
}

#[test]
fn a_sort_can_go_by_colour_and_by_a_custom_order() {
    let mut s = list();
    run(
        &mut s,
        "Range(\"B4\").Interior.Color = 255\nWith ActiveSheet.Sort\n.SortFields.Clear\n.SortFields.Add(Range(\"B2:B6\"), xlSortOnCellColor, xlAscending).SortOnValue.Color = 255\n\
         .SetRange Range(\"A1:C6\")\n.Header = xlYes\n.Apply\nEnd With\nDebug.Print Range(\"B2\").Value",
    )
    .map(|out| assert_eq!(out, ["30"]))
    .unwrap();
    let out = printed(
        "With ActiveSheet.Sort\n.SortFields.Add Key:=Range(\"A2\"), CustomOrder:=\"Sur,Este,Norte\"\n.SetRange Range(\"A2:C5\")\n.Header = xlNo\n.Apply\nEnd With\nDebug.Print Range(\"A2\"), Range(\"A3\"), Range(\"A4\")",
    );
    assert_eq!(out, ["Sur Este Norte"]);
}

#[test]
fn tables_and_filters_sort_too() {
    let out = printed(
        "Set t = ActiveSheet.ListObjects.Add(1, Range(\"A1:C6\"), , 1)\nt.Sort.SortFields.Add Key:=t.ListColumns(2).Range, Order:=xlDescending\nt.Sort.Apply\nDebug.Print Range(\"B2\"), Range(\"B6\"), TypeName(t.Sort), t.Sort.SortFields.Count",
    );
    assert_eq!(out, ["50 10 Sort 1"]);
    let out = printed(
        "Range(\"A1:C6\").AutoFilter\nActiveSheet.AutoFilter.Sort.SortFields.Add Key:=Range(\"B1:B6\"), Order:=xlDescending\nActiveSheet.AutoFilter.Sort.Apply\nDebug.Print Range(\"B1\"), Range(\"B2\")",
    );
    assert_eq!(out, ["Ventas 50"]);
}

#[test]
fn goal_seek_says_whether_it_got_there() {
    let out = printed(
        "Range(\"E1\").Value = 1\nRange(\"F1\").Formula = \"=E1*3+4\"\nDebug.Print Range(\"F1\").GoalSeek(Goal:=25, ChangingCell:=Range(\"E1\")), Round(Range(\"E1\").Value, 2)",
    );
    assert_eq!(out, ["True 7"]);
    assert!(fails("x = Range(\"A1\").GoalSeek(3, Range(\"B1\"))").contains("formula"));
}

#[test]
fn a_chart_is_built_the_way_excel_records_it() {
    let mut s = list();
    run(
        &mut s,
        "Range(\"A1:C5\").Select\nActiveSheet.Shapes.AddChart2(201, xlColumnClustered).Select\nActiveChart.SetSourceData Source:=Range(\"$A$1:$C$5\")",
    )
    .unwrap();
    let out = run(
        &mut s,
        "Set x = ActiveSheet.ChartObjects(1).Chart\n\
         x.HasTitle = True\nx.ChartTitle.Text = \"Ventas\"\n\
         With x.Axes(xlValue)\n.HasTitle = True\n.AxisTitle.Text = \"Euros\"\n.MinimumScale = 0\n.MaximumScale = 60\n.MajorUnit = 20\n.TickLabels.NumberFormat = \"0.0\"\n.HasMajorGridlines = False\nEnd With\n\
         x.Axes(xlCategory).HasTitle = True\nx.Axes(xlCategory).AxisTitle.Characters.Text = \"Zona\"\n\
         x.HasLegend = True\nx.Legend.Position = xlLegendPositionRight\n\
         x.SeriesCollection(2).ChartType = xlLine\nx.SeriesCollection(2).AxisGroup = 2\n\
         x.SeriesCollection(1).Format.Fill.ForeColor.RGB = RGB(1, 2, 3)\n\
         Debug.Print x.SeriesCollection.Count, x.SeriesCollection(1).Name, x.SeriesCollection(2).ChartType, x.SeriesCollection(1).ChartType, x.SeriesCollection(1).Values(3), x.SeriesCollection(1).XValues(2)\n\
         Debug.Print x.Axes(xlValue).MaximumScale, x.Axes(xlValue).MinimumScaleIsAuto, x.Axes(xlValue).AxisTitle.Text, x.Legend.Position, x.SeriesCollection(1).Format.Fill.ForeColor.RGB, x.PlotBy\n\
         Debug.Print x.SeriesCollection(1).Formula",
    )
    .unwrap();
    assert_eq!(out[0], "2 Ventas 4 51 30 Sur");
    assert_eq!(out[1], "60 False Euros -4152 197121 2");
    assert!(out[2].starts_with("=SERIES(") && out[2].ends_with(",1)"), "{}", out[2]);
    let c = &s.doc().unwrap().wb.sheet(0).unwrap().charts[0];
    assert_eq!((c.kind, c.legend, c.gridlines), (ChartKind::Combo, LegendPos::Right, false));
    assert_eq!((c.x_title.as_deref(), c.y_title.as_deref()), (Some("Zona"), Some("Euros")));
    assert!(c.series[1].secondary && c.series[1].kind == Some(ChartKind::Line));
}

#[test]
fn chart_objects_are_a_collection() {
    let out = printed(
        "Set x = ActiveSheet.ChartObjects.Add(10, 20, 300, 200)\nx.Name = \"Uno\"\nx.Chart.ChartType = xlPie\nx.Chart.SetSourceData Range(\"A1:B5\"), xlColumns\n\
         Debug.Print ActiveSheet.ChartObjects.Count, ActiveSheet.ChartObjects(\"Uno\").Width, x.Chart.HasTitle\n\
         x.Chart.HasTitle = False\nDebug.Print x.Chart.HasTitle, ActiveChart Is Nothing\nx.Activate\nDebug.Print ActiveChart.ChartType\n\
         For Each t In ActiveSheet.ChartObjects\nDebug.Print t.Name\nNext\nActiveSheet.ChartObjects(\"Uno\").Delete\nDebug.Print ActiveSheet.ChartObjects.Count, ActiveChart Is Nothing",
    );
    assert_eq!(out, ["1 300 True", "False True", "5", "Uno", "0 True"]);
}

#[test]
fn series_take_arrays_and_plain_text() {
    let mut s = list();
    let out = run(
        &mut s,
        "Set x = ActiveSheet.ChartObjects.Add(0, 0, 300, 200).Chart\nx.ChartType = xlLine\nx.SeriesCollection.NewSeries\nWith x.SeriesCollection(1)\n.Name = \"Mano\"\n.Values = Array(3, 5, 8)\n.XValues = Array(\"a\", \"b\", \"c\")\n.Smooth = True\nEnd With\n\
         Debug.Print x.SeriesCollection(1).Values(2), x.SeriesCollection(1).XValues(3), x.SeriesCollection(1).Smooth, UBound(x.SeriesCollection(1).Values)\n\
         x.SetElement msoElementLegendNone\nx.SetElement msoElementDataLabelShow\nDebug.Print x.HasLegend, x.SeriesCollection(1).HasDataLabels",
    );
    assert_eq!(out.unwrap(), ["5 c True 3", "False True"]);
    // Rows and columns can only change places when the data is one range; the failed run is put back.
    let was = s.doc().unwrap().wb.sheet(0).unwrap().charts[0].clone();
    let e = run(&mut s, "Set x = ActiveSheet.ChartObjects(1).Chart\nx.HasLegend = True\nx.PlotBy = xlRows").unwrap_err();
    assert!(e.contains("one range"), "{e}");
    assert_eq!(s.doc().unwrap().wb.sheet(0).unwrap().charts[0], was);
}

#[test]
fn a_shape_is_painted() {
    let out = printed(
        "Set x = ActiveSheet.Shapes.AddShape(msoShapeRectangle, 10, 10, 50, 50)\nx.Fill.ForeColor.RGB = RGB(255, 0, 0)\nx.Line.ForeColor.ObjectThemeColor = msoThemeColorAccent2\nx.Line.Visible = msoFalse\n\
         Debug.Print x.Fill.ForeColor.RGB, x.Line.ForeColor.ObjectThemeColor, x.Line.Visible, x.Fill.Visible",
    );
    assert_eq!(out, ["255 6 0 -1"]);
}

#[test]
fn what_a_chart_cannot_do_is_said() {
    let start = "Set x = ActiveSheet.ChartObjects.Add(0, 0, 300, 200).Chart\nx.SetSourceData Range(\"A1:C5\")\n";
    assert!(fails(&format!("{start}x.ChartType = 9999")).contains("9999"));
    assert!(fails(&format!("{start}x.SeriesCollection(1).ChartType = xlPie")).contains("combined"));
    assert!(fails(&format!("{start}x.Axes(xlValue).MinimumScale = 9\nx.Axes(xlValue).MaximumScale = 3")).contains("less than"));
    assert!(fails(&format!("{start}x.Axes(xlCategory).MinimumScale = 1")).contains("scale"));
    assert!(fails(&format!("{start}x.ChartType = xlPie\nx.Axes(1).HasTitle = True")).contains("Axes"));
}

#[test]
fn constants_have_their_published_numbers() {
    for (name, n) in [
        ("xlthemecoloraccent1", 5),
        ("xlconditionvaluepercentile", 5),
        ("xl5quarters", 17),
        ("xlvalidatelist", 3),
        ("xlsortoncellcolor", 1),
        ("xltoptobottom", 1),
        ("xllogarithmic", -4133),
        ("msoelementlegendnone", 100),
        ("msothemecoloraccent6", 10),
        ("xllinestacked", 63),
    ] {
        assert_eq!(excel_constant(name), Some(n), "{name}");
    }
}

#[test]
fn clearing_part_of_a_rule_keeps_the_rest() {
    let s = after(
        "Range(\"A2\").Select\nRange(\"A2:C6\").FormatConditions.Add Type:=xlExpression, Formula1:=\"=$B2>25\"\nRange(\"A2:C3\").FormatConditions.Delete",
    );
    let c = &s.doc().unwrap().wb.sheet(0).unwrap().cond_formats[0];
    let areas: Vec<String> = c.ranges.iter().map(|r| r.a1()).collect();
    assert_eq!(areas, ["A4:C6"]);
    assert!(matches!(&c.rule, CfRule::Expression { formula, .. } if formula == "$B4>25"), "{c:?}");
}
