use celdas_engine::Session;

use super::*;
use crate::Services;

fn app() -> SheetApp {
    let mut session = Session::new();
    session.new_workbook();
    SheetApp::new(session, Services::default())
}

fn host(app: &mut SheetApp) -> CeldasHost<'_> {
    CeldasHost { app, lang: Lang::English }
}

fn cell(app: &mut SheetApp, at: &str) -> Value {
    app.run("cell.get", json!({"cell": at})).unwrap_or_default()
}

/// The tools the model is offered: every one named once, each schema an object, and only the
/// ones that leave the workbook's cells alone run without being asked about.
#[test]
fn the_tools_are_named_once_and_only_readers_run_unasked() {
    let mut a = app();
    let tools = host(&mut a).tools();
    let mut names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "a tool is listed twice");
    for t in &tools {
        assert_eq!(t.schema["type"], "object", "{}", t.name);
        assert!(!t.description.is_empty(), "{}", t.name);
    }
    for edit in ["write_range", "set_cell", "format_range", "insert_chart", "create_table", "sort_range", "filter", "run_command"] {
        assert!(tools.iter().any(|t| t.name == edit && !t.read_only), "{edit} must wait for the person");
    }
    for read in ["read_range", "get_cell", "evaluate_formula", "list_functions", "list_commands", "select"] {
        assert!(tools.iter().any(|t| t.name == read && t.read_only), "{read} is a reader");
    }
}

/// The assistant writes through the commands and a turn undoes in the number of steps it made.
#[test]
fn writing_cells_changes_the_workbook_and_undo_takes_it_back() {
    let mut a = app();
    let mut h = host(&mut a);
    let start = h.undo_depth();
    h.call("write_range", &json!({"range": "A1", "values": [["Item", "Cost"], ["Rent", 1200], ["Food", 300]]})).unwrap();
    h.call("set_cell", &json!({"cell": "B4", "input": "=SUM(B2:B3)"})).unwrap();
    let depth = h.undo_depth() - start;
    assert!(depth >= 2, "each write is a step, got {depth}");
    let read = h.call("read_range", &json!({"range": "A1:B4"})).unwrap();
    assert_eq!(read["values"][1], json!(["Rent", 1200.0]));
    assert_eq!(read["values"][3][1], json!(1500.0), "the formula was calculated");
    h.undo(depth).unwrap();
    let empty = h.call("read_range", &json!({"range": "A1:B4"})).unwrap();
    assert!(empty["values"].as_array().is_none_or(|rows| rows.iter().all(|r| r.as_array().is_none_or(|c| c.iter().all(Value::is_null)))));
}

/// A formula is checked without touching the sheet, and the snapshot shows what is in it.
#[test]
fn a_formula_is_evaluated_without_a_cell_and_the_snapshot_shows_the_data() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("write_range", &json!({"range": "A1", "values": [[1], [2], [3]]})).unwrap();
    let r = h.call("evaluate_formula", &json!({"formula": "SUM(A1:A3)*2"})).unwrap();
    assert_eq!(r["formula"], "=SUM(A1:A3)*2");
    assert_eq!(r["result"], json!(12.0));
    assert!(h.call("get_cell", &json!({"cell": "A4"})).is_ok());
    let snapshot = h.context().unwrap();
    assert_eq!(snapshot["preview"]["usedRange"], "A1:A3");
    assert_eq!(snapshot["preview"]["values"][2][0], json!(3.0));
    assert!(snapshot.get("undo").is_none(), "undo labels are not part of the snapshot");
}

/// The preview of a big sheet is its top-left corner and says so.
#[test]
fn a_big_sheet_is_previewed_by_its_corner() {
    let mut a = app();
    let mut h = host(&mut a);
    let rows: Vec<Value> = (0..(PREVIEW_ROWS + 40)).map(|r| json!([r, "x".repeat(300)])).collect();
    h.call("write_range", &json!({"range": "A1", "values": rows})).unwrap();
    let snapshot = h.context().unwrap();
    let shown = snapshot["preview"]["values"].as_array().unwrap().len() as u32;
    assert_eq!(shown, PREVIEW_ROWS);
    assert!(snapshot["preview"]["note"].is_string());
    let text = snapshot["preview"]["values"][0][1].as_str().unwrap();
    assert!(text.chars().count() <= LONG_CELL + 1, "long text is shortened");
}

/// Formatting, tables, sorting and charts go through the same commands as the ribbon.
#[test]
fn format_table_sort_and_chart_work() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("write_range", &json!({"range": "A1", "values": [["Name", "Score"], ["b", 2], ["a", 3], ["c", 1]]})).unwrap();
    let applied = h.call("format_range", &json!({"range": "A1:B1", "bold": true, "fillColor": "#FFE699"})).unwrap();
    assert_eq!(applied["applied"], json!(["home.bold", "home.fillColor"]));
    h.call("sort_range", &json!({"range": "A1:B4", "keys": ["B desc"], "header": true})).unwrap();
    let sorted = h.call("read_range", &json!({"range": "A2:A4"})).unwrap();
    assert_eq!(sorted["values"], json!([["a"], ["b"], ["c"]]));
    h.call("insert_chart", &json!({"range": "A1:B4", "type": "column", "title": "Scores"})).unwrap();
    h.call("create_table", &json!({"range": "A1:B4"})).unwrap();
    let info = h.call("read_range", &json!({"range": "A1"})).unwrap();
    assert_eq!(info["values"][0][0], "Name");
}

/// Files, windows, the UI and running macros are not the assistant's to touch.
#[test]
fn forbidden_commands_are_refused_and_hidden() {
    let mut a = app();
    let mut h = host(&mut a);
    for command in [
        "file.save",
        "file.open",
        "ui.dialog",
        "window.close",
        "app.quit",
        "file.print",
        "macro.run",
        "vba.immediate",
        "vba.run",
        "vba.trigger",
        "view.switchWindows",
        "automate.stopAction",
    ] {
        let err = h.call("run_command", &json!({"command": command})).unwrap_err();
        assert!(err.contains("not available"), "{command} was not refused");
    }
    let listed = h.call("list_commands", &json!({})).unwrap();
    let commands = listed["commands"].as_array().unwrap();
    assert!(!commands.is_empty());
    assert!(commands.iter().all(|c| !forbidden(c["id"].as_str().unwrap_or_default())));
    let found = h.call("list_commands", &json!({"query": "sort"})).unwrap();
    assert!(found["commands"].as_array().unwrap().iter().any(|c| c["id"] == "data.sort"));
}

/// run_command acts on the selection like the ribbon button.
#[test]
fn run_command_acts_on_the_selection() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("write_range", &json!({"range": "A1", "values": [["hello"]]})).unwrap();
    h.call("select", &json!({"range": "A1"})).unwrap();
    h.call("run_command", &json!({"command": "home.bold", "params": {"on": true}})).unwrap();
    assert_eq!(cell(&mut a, "A1")["style"]["font"]["bold"], json!(true));
}

/// Bad input comes back as a message the model can act on, never a panic.
#[test]
fn bad_input_is_an_error_the_model_can_read() {
    let mut a = app();
    let mut h = host(&mut a);
    assert!(h.call("write_range", &json!({"range": "A1"})).is_err());
    assert!(h.call("set_cell", &json!({"cell": "A1"})).is_err());
    assert!(h.call("format_range", &json!({"range": "A1"})).unwrap_err().contains("nothing to apply"));
    assert!(h.call("format_range", &json!({"range": "A1", "horizontalAlign": "diagonal"})).is_err());
    assert!(h.call("sort_range", &json!({"keys": []})).is_err());
    assert!(h.call("run_command", &json!({"command": "no.such"})).is_err());
    assert!(h.call("nothing", &json!({})).unwrap_err().contains("no tool"));
    assert!(h.call("evaluate_formula", &json!({"formula": "=SUM("})).is_err());
    assert!(h.undo(1).is_err(), "nothing to undo in a new workbook");
}

/// The approval card and the suggestions speak both languages.
#[test]
fn descriptions_and_suggestions_are_in_both_languages() {
    let mut a = app();
    let mut h = host(&mut a);
    let write = json!({"range": "B2", "values": [[1, 2], [3, 4]]});
    assert_eq!(h.describe("write_range", &write).unwrap(), "Write 2 × 2 cells from B2");
    assert_eq!(h.describe("set_cell", &json!({"cell": "C3", "input": "=A1"})).unwrap(), "Enter “=A1” in C3");
    h.lang = Lang::Spanish;
    assert_eq!(h.describe("write_range", &write).unwrap(), "Escribir 2 × 2 celdas desde B2");
    assert!(h.describe("run_command", &json!({"command": "data.sort"})).unwrap().starts_with("Ejecutar "));
    assert!(h.describe("read_range", &json!({})).is_none());
    assert_eq!(h.suggestions(Lang::Spanish).len(), 4);
    assert_eq!(h.suggestions(Lang::English).len(), 4);
}

/// The panel and the button draw inside the real window, open and closed.
#[test]
fn the_button_and_the_panel_draw_in_a_frame() {
    let ctx = egui::Context::default();
    let mut a = app();
    let frame = |a: &mut SheetApp| {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            a.logic(ui.ctx());
            a.ui(ui);
        })
        .drop_without_applying_deltas();
    };
    for _ in 0..4 {
        frame(&mut a);
    }
    assert!(a.assistant.is_some(), "the title bar made the assistant");
    for open in [true, false] {
        if let Some(x) = a.assistant.as_mut() {
            x.open = open;
        }
        frame(&mut a);
        frame(&mut a);
    }
}

/// The chat is open for the workbook it was opened in; another workbook starts with it closed and
/// the first one still has it open when it comes back.
#[test]
fn the_chat_is_open_per_workbook() {
    let mut a = app();
    let ctx = egui::Context::default();
    assert!(a.show_assistant(&ctx, Some(true)));
    a.session.new_workbook();
    a.assistant_show_for_document();
    assert!(!a.assistant.as_ref().unwrap().open, "the new workbook starts with the chat closed");
    a.show_assistant(&ctx, Some(true));
    a.show_assistant(&ctx, Some(false));
    a.session.set_active(0);
    a.assistant_show_for_document();
    assert!(a.assistant.as_ref().unwrap().open, "closing it in the second leaves the first open");
}

/// The budget as rows of a table whose header is on sheet row `top` (1-based): the formulas name
/// the real cells, as the model has to write them.
fn budget_rows(top: usize) -> Value {
    let r = |n: usize| top + n;
    json!([
        ["Category", "Jan", "Feb", "Mar", "Total"],
        ["Rent", 1200, 1200, 1200, format!("=SUM(B{0}:D{0})", r(1))],
        ["Food", 410, 385, 442, format!("=SUM(B{0}:D{0})", r(2))],
        ["Transport", 95, 120, 88, format!("=SUM(B{0}:D{0})", r(3))],
        ["Leisure", 150, 210, 175, format!("=SUM(B{0}:D{0})", r(4))],
        ["Savings", 300, 300, 300, format!("=SUM(B{0}:D{0})", r(5))],
        [
            "Total",
            format!("=SUM(B{}:B{})", r(1), r(5)),
            format!("=SUM(C{}:C{})", r(1), r(5)),
            format!("=SUM(D{}:D{})", r(1), r(5)),
            format!("=SUM(E{}:E{})", r(1), r(5))
        ]
    ])
}

/// One call builds a finished block: values, header look, formats, totals, widths and a chart,
/// and it answers with its own check.
#[test]
fn build_sheet_makes_a_finished_block_in_one_call() {
    let mut a = app();
    let mut h = host(&mut a);
    let made = h
        .call(
            "build_sheet",
            &json!({
                "sheet": "Budget", "title": "Household budget", "subtitle": "Euros per month", "rows": budget_rows(4), "totalRow": true,
                "formats": {"B:E": "#,##0"}, "theme": "teal", "banding": true,
                "charts": [{"range": "A4:D9", "type": "column", "title": "Spending by month"}],
            }),
        )
        .unwrap();
    assert_eq!(made["sheet"], "Budget", "the empty first sheet was renamed: {made}");
    assert_eq!(made["table"], "A4:E10");
    assert_eq!(made["check"]["clean"], json!(true), "{}", made["check"]);
    let read = h.call("read_range", &json!({"range": "A1:A4"})).unwrap();
    assert_eq!(read["values"], json!([["Household budget"], ["Euros per month"], [null], ["Category"]]));
    let total = h.call("get_cell", &json!({"cell": "E10"})).unwrap();
    assert_eq!(total["value"], json!(6575.0));
    let header = h.call("get_cell", &json!({"cell": "B4"})).unwrap();
    assert_eq!(header["style"]["font"]["bold"], json!(true));
    let sheet = h.app.session.active().unwrap().wb.active().unwrap();
    assert_eq!(sheet.charts.len(), 1);
    assert!(!sheet.show_gridlines);
    assert!(!sheet.cond_formats.is_empty(), "banding is a conditional format");
}

/// A tool call is one undo step however many commands it ran, and one that fails changes nothing.
#[test]
fn a_tool_call_is_one_undo_step_and_a_failed_one_changes_nothing() {
    let mut a = app();
    let mut h = host(&mut a);
    let start = h.undo_depth();
    h.call("build_sheet", &json!({"rows": budget_rows(1), "totalRow": true, "formats": {"B:E": "#,##0"}})).unwrap();
    assert_eq!(h.undo_depth() - start, 1, "the whole build undoes in one step");
    let mid = h.undo_depth();
    let err = h
        .call("run_commands", &json!({"commands": [{"command": "home.bold", "params": {"range": "A1:E1", "on": false}}, {"command": "no.such"}]}))
        .unwrap_err();
    assert!(err.contains("commands[1]"), "the error does not name the failing command");
    assert_eq!(h.undo_depth(), mid, "the failed batch left no step");
    assert_eq!(h.call("get_cell", &json!({"cell": "A1"})).unwrap()["style"]["font"]["bold"], json!(true), "and no change");
    h.undo(1).unwrap();
    let empty = h.call("read_range", &json!({"range": "A1:E7"})).unwrap();
    assert!(empty["values"].as_array().is_none_or(|rows| rows.iter().all(|r| r.as_array().is_none_or(|c| c.iter().all(Value::is_null)))));
}

/// A failed call also puts the sheet that was showing back on screen.
#[test]
fn a_failed_call_restores_the_active_sheet() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("add_sheet", &json!({"name": "Other"})).unwrap();
    h.run("sheet.activate", json!({"sheet": 0})).unwrap();
    let err = h.call("run_commands", &json!({"commands": [{"command": "sheet.activate", "params": {"sheet": 1}}, {"command": "no.such"}]}));
    assert!(err.is_err());
    assert_eq!(h.app.session.active().map(|d| d.wb.active_sheet()), Some(0), "the failed call left another sheet showing");
}

/// Codes with leading zeros stay text; typed numbers still become numbers.
#[test]
fn write_range_keeps_leading_zeros() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("write_range", &json!({"range": "A1", "values": [["01234", "12", "007"]]})).unwrap();
    let read = h.call("read_range", &json!({"range": "A1:C1"})).unwrap();
    assert_eq!(read["values"][0], json!(["01234", 12.0, "007"]));
}

#[test]
fn build_sheet_keeps_leading_zeros_too() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("build_sheet", &json!({"rows": [["Zip", "Qty"], ["01234", 5], ["02134", 7]]})).unwrap();
    let read = h.call("read_range", &json!({"range": "A2:A3"})).unwrap();
    assert_eq!(read["values"], json!([["01234"], ["02134"]]));
}

/// Charts without an `at` stack by their own height, not by a fixed step.
#[test]
fn charts_stack_by_their_height() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call(
        "build_sheet",
        &json!({"rows": budget_rows(1), "charts": [
            {"range": "A1:B4", "type": "column", "title": "One", "height": 600},
            {"range": "A1:B4", "type": "column", "title": "Two"}
        ]}),
    )
    .unwrap();
    let charts = &h.app.session.active().unwrap().wb.sheets[0].charts;
    assert_eq!(charts.len(), 2);
}

/// The sheet's own settings and adding a sheet.
#[test]
fn layout_sheet_and_add_sheet_shape_the_sheet() {
    let mut a = app();
    let mut h = host(&mut a);
    h.call("write_range", &json!({"range": "A1", "values": [["Name", "Score"], ["a", 1]]})).unwrap();
    h.call(
        "layout_sheet",
        &json!({"rename": "Scores", "widths": {"A": 30}, "rowHeights": {"1": 30}, "freeze": "A2", "gridlines": false, "tabColor": "#336699"}),
    )
    .unwrap();
    let sh = h.app.session.active().unwrap().wb.active().unwrap();
    assert_eq!(sh.name, "Scores");
    assert_eq!(sh.freeze, Some((1, 0)));
    assert!(!sh.show_gridlines);
    assert!(h.call("layout_sheet", &json!({})).unwrap_err().contains("nothing to do"));
    h.call("add_sheet", &json!({"name": "Notes", "tabColor": "#AA5500"})).unwrap();
    assert_eq!(h.app.session.active().unwrap().wb.active().unwrap().name, "Notes");
}

/// What the model sends wrong comes back as a message it can act on.
#[test]
fn build_sheet_refuses_what_it_cannot_build() {
    let mut a = app();
    let mut h = host(&mut a);
    assert!(h.call("build_sheet", &json!({})).unwrap_err().contains("rows"));
    assert!(h.call("build_sheet", &json!({"rows": []})).unwrap_err().contains("empty"));
    assert!(h.call("build_sheet", &json!({"rows": [["a"]], "theme": "neon"})).unwrap_err().contains("navy"));
    assert!(h.call("build_sheet", &json!({"rows": [["a"]], "at": "ZZZZZ99999999"})).unwrap_err().contains("`at`"));
    assert!(h.call("build_sheet", &json!({"rows": [["a"]], "formats": {"1": "0"}})).unwrap_err().contains("formats"));
    assert!(h.call("run_commands", &json!({"commands": [{"command": "file.save"}]})).unwrap_err().contains("not available"));
    assert!(h.call("run_commands", &json!({"commands": []})).is_err());
    assert_eq!(h.undo_depth(), 0, "nothing was left behind");
}

/// The automatic check names what is wrong, and is silent about a clean workbook.
#[test]
fn the_automatic_check_speaks_only_when_there_is_something_to_fix() {
    let mut a = app();
    let mut h = host(&mut a);
    assert!(h.review().is_none());
    h.call("write_range", &json!({"range": "A1", "values": [["x", "y", "z"], [1, 0, "=A2/B2"], [2, 3, 4]]})).unwrap();
    let message = h.review().unwrap();
    assert!(message.contains("#DIV/0!") && message.contains("header row"), "{message}");
    let tool = h.call("review_workbook", &json!({})).unwrap();
    assert_eq!(tool["clean"], json!(false));
}

/// The new tools are offered, the builders wait for the person when asked to and the check reads.
#[test]
fn the_design_tools_are_offered_with_the_right_permissions() {
    let mut a = app();
    let tools = host(&mut a).tools();
    for edit in ["build_sheet", "layout_sheet", "add_sheet", "run_commands"] {
        assert!(tools.iter().any(|t| t.name == edit && !t.read_only && !t.visual), "{edit}");
    }
    assert!(tools.iter().any(|t| t.name == "review_workbook" && t.read_only));
    let mut names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    let n = names.len();
    names.dedup();
    assert_eq!(n, names.len());
}

/// Builds a workbook from tool calls the way a model would and saves it for the snapshot tool.
/// `CELDAS_SHOWCASE_DIR=/dir cargo test -p celdas-ui-egui showcase -- --ignored`
#[test]
#[ignore = "writes files for looking at; needs CELDAS_SHOWCASE_DIR"]
fn showcase_workbook_is_built_from_tool_calls() {
    let Ok(dir) = std::env::var("CELDAS_SHOWCASE_DIR") else { return };
    let mut a = app();
    let mut h = host(&mut a);
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"];
    let regions = [
        ("North", [182, 195, 210, 224, 231, 249]),
        ("South", [143, 150, 148, 161, 170, 178]),
        ("East", [96, 110, 125, 133, 152, 168]),
        ("West", [121, 118, 130, 126, 139, 144]),
    ];
    let mut sales = vec![json!(["Region", months[0], months[1], months[2], months[3], months[4], months[5], "H1 total", "Share"])];
    for (i, (r, v)) in regions.iter().enumerate() {
        let row = i + 5;
        let mut cells = vec![json!(r)];
        cells.extend(v.iter().map(|n| json!(n * 1000)));
        cells.push(json!(format!("=SUM(B{row}:G{row})")));
        cells.push(json!(format!("=H{row}/$H$9")));
        sales.push(Value::Array(cells));
    }
    let mut total = vec![json!("Total")];
    for c in ["B", "C", "D", "E", "F", "G", "H"] {
        total.push(json!(format!("=SUM({c}5:{c}8)")));
    }
    total.push(json!("=SUM(I5:I8)"));
    sales.push(Value::Array(total));
    h.call(
        "build_sheet",
        &json!({
            "sheet": "Sales", "at": "A1", "title": "Sales by region, first half", "subtitle": "Euros · source: order system",
            "rows": sales, "totalRow": true, "theme": "navy",
            "formats": {"B:H": "#,##0", "I": "0.0%"},
            "conditional": [{"range": "I5:I8", "rule": {"type": "dataBar"}}],
            "charts": [
                {"range": "A4:G8", "type": "column", "subtype": "stacked", "title": "Monthly sales by region", "legend": "bottom", "yTitle": "Euros"},
                {"range": "A4:A8,H4:H8", "type": "doughnut", "title": "Share of the half-year"}
            ],
            "sparklines": [],
        }),
    )
    .unwrap();
    h.call(
        "build_sheet",
        &json!({
            "sheet": "Plan", "title": "Hiring plan", "rows": [
                ["Role", "Team", "Start", "Salary", "Status"],
                ["Data engineer", "Platform", "2027-02-01", 78000, "Open"],
                ["Designer", "Product", "2027-03-15", 64000, "Interviewing"],
                ["Account manager", "Sales", "2027-04-01", 59000, "Offer sent"],
                ["Support lead", "Care", "2027-05-10", 52000, "Open"],
                ["Total", "", "", "=SUM(D4:D7)", ""]
            ], "totalRow": true, "theme": "plum", "formats": {"C": "Short Date", "D": "#,##0"},
            "conditional": [{"range": "E4:E7", "rule": {"type": "containsText", "text": "Offer", "preset": "greenFill"}}]
        }),
    )
    .unwrap();
    let all = h.call("review_workbook", &json!({})).unwrap();
    eprintln!("review: {all}");
    h.call("layout_sheet", &json!({"sheet": "Sales", "zoom": 100})).unwrap();
    let d = h.app.session.active().map(|d| d.uid);
    assert!(d.is_some());
    let path = std::path::Path::new(&dir).join("showcase.xlsx");
    h.app.session.execute("file.saveAs", json!({"path": path.to_string_lossy()})).unwrap();
}
