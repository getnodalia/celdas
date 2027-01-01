// SPDX-License-Identifier: MIT OR Apache-2.0
//! Use the same byte commands, trust prompts and macro preservation checks as the file picker.
use crate::SheetApp;
use egui::Ui;
use nodalia_cloud_ui::copies::excel::Source;
use serde_json::json;

pub(crate) mod live;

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
    nodalia_cloud_ui::copies::excel::open(ui, "celdas", lang, |name, data, source| {
        read_copy(app, name, data)?;
        if let Some(doc) = app.session.active() {
            match source {
                Source::Microsoft(book) => app.microsoft.bind(doc, book),
                Source::WebDav(remote) => app.cloud_saves.bind(doc.uid, remote),
                Source::Copy => {}
            }
        }
        Ok(())
    })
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

pub(crate) fn tick(app: &mut SheetApp, ctx: &egui::Context) {
    live::tick(app, ctx);
    app.cloud_saves.retain(|key| app.session.documents().iter().any(|d| d.uid == key && d.path.is_none()));
    let Some(id) = app.session.active().map(|d| d.uid) else { return };
    let lang = app.ui.language.code();
    if let Some((saved, message)) = app.cloud_saves.poll(ctx, "celdas", id, lang) {
        if let Some(doc) = app.session.active_mut()
            && saved == Some(doc.revision)
        {
            doc.saved = doc.wb.clone();
        }
        app.toast = Some((message, crate::now_ms()));
    }
    if app.dialog.is_some() || app.message.is_some() || app.ide.is_some() || app.backstage.is_some() {
        return;
    }
    let Some(_name) = app.cloud_saves.shortcut(ctx, id) else { return };
    if !app.commit_edit(0, 0, false, false) {
        return;
    }
    let Some(revision) = app.session.active().filter(|d| d.uid == id).map(|d| d.revision) else { return };
    match write_copy(app) {
        Ok(data) => app.cloud_saves.save(ctx, "celdas", id, revision, data),
        Err(message) => {
            app.toast = Some((message, crate::now_ms()));
        }
    }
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
