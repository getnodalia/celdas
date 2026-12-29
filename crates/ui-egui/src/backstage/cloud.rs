// SPDX-License-Identifier: MIT OR Apache-2.0
//! Use the same byte commands, trust prompts and macro preservation checks as the file picker.
use crate::SheetApp;
use egui::Ui;
use serde_json::json;

fn read_copy(app: &mut SheetApp, name: &str, data: &[u8]) -> Result<(), String> {
    let params = json!({"name": name, "base64": celdas_engine::io::base64_encode(data)});
    let report = app.session.run("file.open", params)?;
    app.after_open(None, &report);
    Ok(())
}

fn write_copy(app: &mut SheetApp) -> Result<Vec<u8>, String> {
    let report = app.session.run("file.saveBytes", json!({"format": "xlsx"}))?;
    let encoded = report.get("base64").and_then(|v| v.as_str());
    encoded.and_then(celdas_engine::io::base64_decode).ok_or_else(|| "XLSX".to_string())
}

pub(super) fn open(app: &mut SheetApp, ui: &mut Ui) -> bool {
    let lang = app.ui.language.code();
    nodalia_cloud_ui::copies::open_copy(ui, "celdas", lang, "xlsx", |name, data| read_copy(app, name, data))
}

pub(super) fn save(app: &mut SheetApp, ui: &mut Ui) {
    let lang = app.ui.language.code();
    nodalia_cloud_ui::copies::save_copy(ui, "celdas", lang, "xlsx", |_| {
        if !app.commit_edit(0, 0, false, false) {
            return Err(app.ui.language.tr("Finish editing the cell first.").to_string());
        }
        write_copy(app)
    });
}

#[test]
fn cloud_workbooks_are_copies_with_no_local_save_target() -> Result<(), String> {
    let mut session = celdas_engine::Session::new();
    session.new_workbook();
    session.run("cell.set", json!({"cell": "A1", "input": "Nodalia"}))?;
    let mut app = SheetApp::new(session, Default::default());
    let original = app.session.active().map(|d| d.uid);
    let data = write_copy(&mut app)?;
    assert!(app.session.active().is_some_and(|d| d.is_dirty()));
    read_copy(&mut app, "Libro.xlsx", &data)?;
    assert_ne!(original, app.session.active().map(|d| d.uid));
    assert!(app.session.active().is_some_and(|d| d.path.is_none()));
    Ok(())
}
