//! What a person types and sees follows their region; what is stored and saved does not.
use celdas_engine::{
    Session,
    core::{CellRef, Value, region},
};
use celdas_ui_egui::{SheetApp, UiState, i18n::Language};
use serde_json::json;

fn app() -> SheetApp {
    let mut session = Session::new();
    session.new_workbook();
    crate::common::app(session)
}
fn enter(app: &mut SheetApp, cell: &str, text: &str) {
    app.run("selection.set", json!({"range": cell})).unwrap();
    app.begin_edit(Some(text.into()), false);
    assert!(app.commit_edit(0, 0, false, false), "{text}");
}
fn at(cell: &str) -> CellRef {
    CellRef::parse(cell).unwrap()
}
fn value(app: &SheetApp, cell: &str) -> Value {
    app.session.active().unwrap().wb.active().unwrap().value(at(cell))
}
fn shown(app: &SheetApp, cell: &str) -> String {
    let d = app.session.active().unwrap();
    celdas_engine::display::cell_text(&d.wb, d.wb.active().unwrap(), at(cell))
}
fn editor_text(app: &mut SheetApp, cell: &str) -> String {
    app.run("selection.set", json!({"range": cell})).unwrap();
    app.begin_edit(None, false);
    let text = app.editor.as_ref().unwrap().text.clone();
    app.cancel_edit();
    text
}

#[test]
fn numbers_and_dates_are_typed_and_shown_as_the_region_writes_them() {
    region::with(region::lookup("es-ES"), || {
        let mut app = app();
        // The interface stays in English: the region is a setting of its own.
        app.ui.language = Language::En;
        for (cell, typed, stored, text) in [
            ("A1", "1,5", 1.5, "1,5"),
            ("A2", "1.234,56", 1234.56, "1.234,56"),
            ("A3", "12,5%", 0.125, "12,50%"),
            ("A4", "3/2/2026", 46056.0, "03/02/2026"),
            ("A5", "=A1*2", 3.0, "3"),
            ("A6", "=SUM(1,5;2)", 3.5, "3,5"),
        ] {
            enter(&mut app, cell, typed);
            assert_eq!(value(&app, cell), Value::Number(stored), "{typed}");
            assert_eq!(shown(&app, cell), text, "{typed}");
        }
        assert_eq!(editor_text(&mut app, "A1"), "1,5");
        assert_eq!(editor_text(&mut app, "A4"), "03/02/2026");
        assert_eq!(editor_text(&mut app, "A6"), "=SUM(1,5;2)");
        // Editing and accepting changes nothing.
        for cell in ["A1", "A2", "A3", "A4", "A6"] {
            let before = value(&app, cell);
            let text = editor_text(&mut app, cell);
            enter(&mut app, cell, &text);
            assert_eq!(value(&app, cell), before, "{cell}");
        }
    });
}

#[test]
fn a_saved_workbook_means_the_same_in_another_region() {
    region::with(region::lookup("es-ES"), || {
        let mut app = app();
        enter(&mut app, "A1", "1234,5");
        enter(&mut app, "A2", "3/2/2026");
        enter(&mut app, "A3", "=A1&\"\"");
        assert_eq!(value(&app, "A3"), Value::text("1234,5"));
        let saved = app.run("file.save", json!({"format": "xlsx"})).unwrap();
        app.run("app.region.set", json!({"region": "en-US"})).unwrap();
        assert_eq!(value(&app, "A3"), Value::text("1234.5"), "an open workbook follows a new region");
        app.run("file.open", json!({"name": "region.xlsx", "base64": saved["base64"]})).unwrap();
        assert_eq!(value(&app, "A1"), Value::Number(1234.5));
        assert_eq!(shown(&app, "A2"), "2/3/2026");
    });
}

#[test]
fn a_date_typed_in_a_narrow_column_widens_it_and_a_chosen_width_stays() {
    region::with(region::lookup("es-ES"), || {
        let mut app = app();
        app.session.text_width = Some(std::sync::Arc::new(|text, _, _| text.chars().count() as f32 * 7.0));
        let width = |app: &SheetApp, col| app.session.active().unwrap().wb.active().unwrap().col_width(col);
        let usual = width(&app, 0);
        enter(&mut app, "A1", "14/2/2026");
        assert_eq!(width(&app, 0), 76.0, "ten characters and the margins");
        app.run("edit.undo", json!({})).unwrap();
        assert_eq!(width(&app, 0), usual, "one step undoes both");
        enter(&mut app, "B1", "1234567890,5");
        assert_eq!(width(&app, 1), usual, "General rounds to the column");
        app.run("selection.set", json!({"range": "C1"})).unwrap();
        app.run("home.columnWidth", json!({"width": 40})).unwrap();
        enter(&mut app, "C1", "14/2/2026");
        assert_eq!(width(&app, 2), 40.0);
    });
}

#[test]
fn a_command_without_a_region_is_canonical_wherever_it_runs() {
    region::with(region::lookup("es-ES"), || {
        let mut app = app();
        app.run("cell.set", json!({"cell": "A1", "input": "1.5"})).unwrap();
        assert_eq!(value(&app, "A1"), Value::Number(1.5));
        app.run("cell.set", json!({"cell": "A1", "input": "2,5", "typedIn": "es-ES"})).unwrap();
        assert_eq!(value(&app, "A1"), Value::Number(2.5));
    });
}

#[test]
fn the_chosen_region_is_kept_and_an_unknown_one_is_refused() {
    region::with(region::default_region(), || {
        let mut app = app();
        assert!(app.run("app.region.set", json!({"region": "xx-XX"})).is_err());
        assert_eq!(app.ui.region, "");
        app.run("app.region.set", json!({"region": "de-DE"})).unwrap();
        assert_eq!(region::current().tag, "de-DE");
        let state: UiState = serde_json::from_str(&serde_json::to_string(&app.ui).unwrap()).unwrap();
        assert_eq!(state.region, "de-DE");
        app.run("app.region.set", json!({"region": "system"})).unwrap();
        assert_eq!(app.ui.region, "");
    });
}
