//! File menu: new, open, save, close, export, properties, options.

use std::sync::Arc;

use celdas_model::Workbook;
use serde_json::{Value as Json, json};

use super::{CommandSpec, Result, Session, always, bad, bool_param, cmd, edit, has_doc, ok, str_param, target_sheet, u32_param};
use crate::DocState;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(noundo "file.new", "New Workbook", ["File"], Some("Cmd+N"), "{sample?: \"budget\"|\"sales\"|\"grades\"|\"invoice\"|\"tracker\"|\"loan\"|\"inventory\"|\"timesheet\", lang?: \"en\"|\"es\" (the language a sample is written in; default en), reuseBlank?: bool (when the only open workbook is an untouched blank one, use it instead of opening another: a blank workbook stays as it is, a sample replaces it; a sample does this by default)}", always, new_workbook),
        cmd!(noundo "file.open", "Open…", ["File"], Some("Cmd+O"), "{path} | {name, base64}, plus {password} for a password-protected workbook and {csvAsText?: bool} to keep every csv/tsv/txt field as text, with no number or date conversion, and {copy?: bool} to open its contents as a new workbook with no file (xlsx, xlsm, xls import, xlsb and ods data import, csv, tsv, txt, json)", always, open),
        cmd!(noundo "file.adopt", "Open", [], None, "{path, token?, copy?: bool} (a workbook the interface read in the background; without its token, reads `path` as file.open does)", always, adopt),
        cmd!(noundo "file.save", "Save", ["File"], Some("Cmd+S"), "{path?, discardVba?: bool} (xlsx by default; .csv/.tsv/.json/.html/.pdf by extension; discardVba explicitly permits removing a VBA project when saving .xlsx/.xltx)", has_doc, save),
        cmd!(noundo "file.saveAs", "Save As…", ["File"], Some("Cmd+Shift+S"), "{path, discardVba?: bool} (.xlsx, .xlsm, .xltx, .xltm, .csv, .tsv, .json, .html, or .pdf; discardVba explicitly permits removing VBA when saving .xlsx/.xltx)", has_doc, save_as),
        cmd!(query "file.saveBytes", "Encode Workbook", [], None, "{format?: xlsx|xlsm|xltx|xltm|csv|tsv|json|html, discardVba?: bool} → {base64}", has_doc, save_bytes),
        cmd!(noundo "file.close", "Close", ["File"], Some("Cmd+W"), "{force?: bool, document?: bool} (closes the active window, or with `document` the workbook and all its windows; the workbook closes with its last window)", has_doc, close),
        cmd!(noundo "file.exportCsv", "Export as CSV", ["File", "Export"], None, "{path, sheet?, values?: bool} → {path, bytes}: writes the cells as displayed, like Excel's Save As CSV; `values: true` writes raw values instead (full-precision numbers, ISO 8601 dates and times, TRUE/FALSE)", has_doc, |s, p| export(s, p, "csv")),
        cmd!(noundo "file.exportHtml", "Save as Web Page", ["File", "Export"], None, "{path}", has_doc, |s, p| export(s, p, "html")),
        cmd!("file.properties", "Properties", ["File"], None, "{title?, subject?, author?, company?, keywords?, description?}", has_doc, properties),
        cmd!(
            query "file.options",
            "Options",
            ["File"],
            None,
            "{} → {calculation: {mode, iterative, maxIterations, maxChange, precisionAsDisplayed}} for the active workbook (the interface opens File › Options; change settings with their own commands, e.g. formulas.calculationOptions, view.theme, app.language.set)",
            always,
            options
        ),
        cmd!(noundo "window.activate", "Switch Window", ["Window"], None, "{window} | {doc} | {index} (a window id, a workbook id, or the workbook's position in the list)", has_doc, activate_window),
        cmd!(noundo "window.close", "Close Window", ["Window"], None, "{window?, doc?, force?: bool} → {closed, document}: closes a window (the active one by default); its workbook closes with its last window, asking first when it has unsaved changes unless `force`", has_doc, close_window),
        cmd!(query "window.list", "Windows", ["Window"], None, "{} → [{window, doc, index, title, dirty, active, hidden}]", always, |s, _| Ok(s.window_list())),
    ]
}

/// Whether the only open workbook is a blank one with nothing in it (Book1), which a workbook
/// opened or created from the File view replaces, as Excel does. Looking around in it (another
/// zoom, no gridlines, a selection) leaves it blank; anything typed, formatted or inserted, even
/// if since undone or deleted, does not.
fn only_untouched_blank(s: &Session) -> bool {
    let [d] = s.documents() else { return false };
    d.path.is_none()
        && d.saved.sheets.iter().all(|sh| sh.cells.is_empty())
        && std::iter::once(&d.wb).chain(d.undo.iter().chain(&d.redo).map(|e| &e.wb)).all(|wb| same_but_for_the_view(wb, &d.saved))
}

/// Whether two workbooks hold the same, whatever each one shows of it (zoom, gridlines, frozen
/// panes, the sheet and cell last selected).
fn same_but_for_the_view(a: &Workbook, b: &Workbook) -> bool {
    if a.sheets.len() != b.sheets.len() {
        return false;
    }
    let mut a = a.clone();
    a.view = b.view;
    a.set_active_sheet(b.active_sheet());
    for (sheet, like) in a.sheets.iter_mut().zip(&b.sheets) {
        let sheet = Arc::make_mut(sheet);
        sheet.show_gridlines = like.show_gridlines;
        sheet.show_headings = like.show_headings;
        sheet.show_formulas = like.show_formulas;
        sheet.show_zeros = like.show_zeros;
        sheet.zoom = like.zoom;
        sheet.freeze = like.freeze;
        sheet.view = like.view;
        sheet.view_active = like.view_active;
        sheet.view_top_left = like.view_top_left;
    }
    a == *b
}

fn new_workbook(s: &mut Session, p: &Json) -> Result<Json> {
    let reuse = bool_param(p, "reuseBlank").unwrap_or(str_param(p, "sample").is_some());
    if str_param(p, "sample").is_none() && reuse && only_untouched_blank(s) {
        return Ok(json!({"index": 0, "title": s.doc()?.display_title(), "reused": true}));
    }
    let i = match str_param(p, "sample") {
        Some(name) => {
            let lang = str_param(p, "lang").map(crate::sample::Lang::parse).unwrap_or_default();
            let wb = crate::sample::build_in(name, lang).ok_or_else(|| bad("file.new", format!("unknown sample `{name}`")))?;
            let title = crate::sample::title_in(name, lang);
            if reuse && only_untouched_blank(s) {
                s.close_document(0);
            }
            s.add_document(DocState::new(wb, None, title, crate::Trust::Local))
        }
        None => s.new_workbook(),
    };
    Ok(json!({"index": i, "title": s.doc()?.display_title()}))
}

/// A workbook read and calculated away from the session, ready to be added to it. The interface
/// reads files on a thread ([`read_workbook_file`]) so a big one never freezes the window, and
/// hands the result over with [`Session::stage_loaded`] and `file.adopt`.
#[derive(Debug)]
pub struct LoadedFile {
    /// The path (or, for bytes, the name) it was read from.
    pub name: String,
    doc: DocState,
    warnings: Vec<String>,
}

/// Reads, parses and calculates the workbook at `path`, as `file.open` does.
pub fn read_workbook_file(path: &str) -> Result<LoadedFile> {
    let bytes = crate::io::read_file(path)?;
    load(path, &bytes, &json!({"path": path}))
}

fn load(name: &str, bytes: &[u8], p: &Json) -> Result<LoadedFile> {
    let format = celdas_xlsx::sniff(bytes);
    let encrypted = format == celdas_xlsx::Format::Encrypted;
    let (mut wb, warnings) = crate::io::open_bytes_with(name, bytes, str_param(p, "password"), bool_param(p, "csvAsText").unwrap_or(false))?;
    wb.source_dir = str_param(p, "path").and_then(crate::io::source_dir);
    // What `CELL("filename")` reports (#1489). A workbook opened from bytes knows its name but
    // never a folder, so it reports `[name]Sheet` with none; an import reports the file it came
    // from, as Excel does, even though Save must still ask where to put the .xlsx.
    wb.source_path = match str_param(p, "path") {
        Some(path) => crate::io::source_path(path),
        None => Some(std::path::PathBuf::from(name)),
    };
    let kind = crate::io::FileKind::from_path(name);
    let imported = matches!(kind, Some(crate::io::FileKind::Ods | crate::io::FileKind::Xlsb | crate::io::FileKind::Xls))
        || matches!(format, celdas_xlsx::Format::Ods | celdas_xlsx::Format::Xlsb | celdas_xlsx::Format::Xls);
    let title = if imported {
        format!("{} (imported).xlsx", std::path::Path::new(name).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Book"))
    } else {
        std::path::Path::new(name).file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("Book").to_string()
    };
    // An import has no save target: ordinary Save must ask for a new destination. Neither does a
    // workbook decrypted with its password, so Save never replaces the encrypted original with
    // an unprotected copy.
    let path = str_param(p, "path").filter(|_| !imported && !encrypted).map(str::to_string);
    // Someone else may have made the file: its active content asks before it runs.
    let mut doc = DocState::new(wb, path, title, crate::Trust::FromFile);
    if kind.is_none() && format == celdas_xlsx::Format::Xlsx {
        doc.content_kind = Some(crate::io::FileKind::Xlsx);
    }
    Ok(LoadedFile { name: name.to_string(), doc, warnings })
}

/// The answer of `file.open` for a file that is already open: its window comes forward.
fn switch_to_open(s: &mut Session, path: &str) -> Option<Json> {
    let i = s.documents().iter().position(|d| d.path.as_deref() == Some(path))?;
    s.set_active(i);
    Some(json!({"index": i, "alreadyOpen": true}))
}

fn open(s: &mut Session, p: &Json) -> Result<Json> {
    let copy = bool_param(p, "copy").unwrap_or(false);
    let (name, bytes) = if let Some(b) = str_param(p, "base64") {
        (str_param(p, "name").unwrap_or("Book.xlsx").to_string(), crate::io::base64_decode(b).ok_or_else(|| bad("file.open", "invalid base64"))?)
    } else if let Some(path) = str_param(p, "path") {
        if !copy && let Some(open) = switch_to_open(s, path) {
            return Ok(open);
        }
        (path.to_string(), crate::io::read_file(path)?)
    } else {
        s.ui_requests.push(crate::UiRequest::Dialog("open".into(), json!({})));
        return ok();
    };
    let loaded = load(&name, &bytes, p)?;
    drop(bytes);
    adopt_loaded(s, loaded, copy)
}

/// `file.adopt {path, token?, copy?}`: adds the workbook staged with [`Session::stage_loaded`]. Without
/// it (a replayed journal) the file is read as `file.open` reads it.
fn adopt(s: &mut Session, p: &Json) -> Result<Json> {
    let path = str_param(p, "path").ok_or_else(|| bad("file.adopt", "missing `path`"))?;
    let staged = p.get("token").and_then(Json::as_u64).and_then(|t| s.take_loaded(t)).filter(|f| f.name == path);
    let copy = bool_param(p, "copy").unwrap_or(false);
    if !copy && let Some(open) = switch_to_open(s, path) {
        return Ok(open);
    }
    let loaded = match staged {
        Some(f) => f,
        None => read_workbook_file(path)?,
    };
    adopt_loaded(s, loaded, copy)
}

/// Adds the workbook read. A `copy` is a new workbook with the file's contents: it has no file of
/// its own, so Save asks for one and the original stays as it is.
fn adopt_loaded(s: &mut Session, f: LoadedFile, copy: bool) -> Result<Json> {
    let LoadedFile { mut doc, warnings, .. } = f;
    if copy {
        doc.path = None;
        doc.content_kind = None;
    }
    // Replace an untouched blank Book1 like Excel does.
    if only_untouched_blank(s) {
        s.close_document(0);
    }
    if copy {
        doc.title = s.next_title();
    }
    let i = s.add_document(doc);
    // What needs no answer (decrypted, macros kept) is for the info bar, not a message box.
    let quiet = [crate::io::DECRYPTED_NOTICE, celdas_xlsx::VBA_KEPT];
    let shown: Vec<&str> = warnings.iter().map(String::as_str).filter(|w| !quiet.contains(w)).collect();
    if !shown.is_empty() {
        let mut message = shown.iter().take(5).copied().collect::<Vec<_>>().join("\n\n");
        if shown.len() > 5 {
            message.push_str(&format!("\n\n{} additional import warnings.", shown.len() - 5));
        }
        s.ui_requests.push(crate::UiRequest::Message(message));
    }
    let d = s.doc()?;
    Ok(
        json!({"index": i, "title": d.display_title(), "sheets": d.wb.sheets.iter().map(|s| s.name.clone()).collect::<Vec<_>>(), "warnings": warnings}),
    )
}

fn save(s: &mut Session, p: &Json) -> Result<Json> {
    let path = match str_param(p, "path").map(str::to_string).or_else(|| s.active().and_then(|d| d.path.clone())) {
        Some(p) => p,
        None => {
            s.ui_requests.push(crate::UiRequest::Dialog("saveAs".into(), json!({})));
            return ok();
        }
    };
    // A PDF is a print of the sheet (Page Setup applies), not a copy of the workbook: the
    // document keeps its file and its unsaved changes.
    if std::path::Path::new(&path).extension().and_then(std::ffi::OsStr::to_str).is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return super::print::export_pdf(s, &json!({"path": path}));
    }
    // An AutoSave still writing an older state must not land on top of this one.
    s.finish_background_save();
    let d = s.doc_mut()?;
    // The document's own file keeps the format its content had when opened; any other path
    // goes by its extension. Relative paths to linked workbooks are rewritten for the new folder.
    let kind = crate::io::FileKind::from_path(&path).or(d.content_kind.filter(|_| d.path.as_deref() == Some(path.as_str())));
    check_vba_save(&d.wb, &path, kind, bool_param(p, "discardVba").unwrap_or(false))?;
    let rebased = crate::io::source_dir(&path).and_then(|f| celdas_xlsx::rebase_links(&d.wb, &f));
    let wb = rebased.as_ref().unwrap_or(&d.wb);
    let bytes = match kind {
        Some(kind) => crate::io::save_bytes_as(wb, &path, kind)?,
        None => crate::io::save_bytes(wb, &path)?,
    };
    crate::io::write_file(&path, &bytes)?;
    // Only a full-fidelity format clears the dirty flag and becomes the document's file.
    if matches!(kind, Some(crate::io::FileKind::Xlsx | crate::io::FileKind::Json)) {
        // The new file is the workbook's own now, so `CELL("filename")` reports it (#1489). Set
        // before the `saved` snapshot, or the workbook would read as dirty the moment it was
        // saved; and only when it changes, so an ordinary Save does not clone the workbook.
        let file = crate::io::source_path(&path);
        if d.wb.source_path != file {
            std::sync::Arc::make_mut(&mut d.wb).source_path = file;
        }
        d.saved = d.wb.clone();
        d.path = Some(path.clone());
    }
    Ok(json!({"path": path, "bytes": bytes.len()}))
}

/// Do not silently strip VBA when changing to a macro-free Excel workbook or template.
fn check_vba_save(wb: &celdas_model::Workbook, path: &str, kind: Option<crate::io::FileKind>, discard: bool) -> Result<()> {
    if wb.vba_project.is_some()
        && matches!(kind, Some(crate::io::FileKind::Xlsx))
        && !celdas_xlsx::XlsxKind::from_path(path).is_macro_enabled()
        && !discard
    {
        return Err(bad("file.save", "This workbook contains VBA. Save as .xlsm or .xltm to keep it."));
    }
    Ok(())
}

fn save_as(s: &mut Session, p: &Json) -> Result<Json> {
    if str_param(p, "path").is_none() {
        s.ui_requests.push(crate::UiRequest::Dialog("saveAs".into(), json!({})));
        return ok();
    }
    save(s, p)
}

fn save_bytes(s: &mut Session, p: &Json) -> Result<Json> {
    let fmt = str_param(p, "format").unwrap_or("xlsx");
    let d = s.doc()?;
    let name = format!("{}.{fmt}", std::path::Path::new(&d.display_title()).file_stem().and_then(|x| x.to_str()).unwrap_or("Book"));
    check_vba_save(&d.wb, &name, crate::io::FileKind::from_path(&name), bool_param(p, "discardVba").unwrap_or(false))?;
    // The file name goes into a PivotChart's link to its PivotTable.
    let bytes = crate::io::save_bytes(&d.wb, &name)?;
    Ok(json!({"name": name, "base64": crate::io::base64_encode(&bytes), "bytes": bytes.len()}))
}

/// File › Close closes the active window; the workbook closes with its last window.
fn close(s: &mut Session, p: &Json) -> Result<Json> {
    if !bool_param(p, "document").unwrap_or(false)
        && let Some(id) = s.active_window()
        && let Some(doc) = s.window(id).map(|w| w.doc_uid)
        && s.windows().iter().filter(|w| w.doc_uid == doc).count() > 1
    {
        s.close_window(id);
        return Ok(json!({"closed": true, "document": false}));
    }
    // What an AutoSave is writing counts as saved once it is written.
    let _ = s.finish_background_save();
    let force = bool_param(p, "force").unwrap_or(false);
    let d = s.doc()?;
    if d.is_dirty() && !force {
        s.ui_requests.push(crate::UiRequest::Dialog("saveChanges".into(), json!({"title": d.display_title()})));
        return Ok(json!({"closed": false, "dirty": true}));
    }
    let i = s.active_index();
    s.close_document(i);
    Ok(json!({"closed": true}))
}

fn export(s: &mut Session, p: &Json, ext: &str) -> Result<Json> {
    let path = str_param(p, "path").ok_or_else(|| bad("file.export", "missing `path`"))?.to_string();
    let d = s.doc()?;
    let wb = (*d.wb).clone();
    if p.get("sheet").is_some() {
        wb.set_active_sheet(target_sheet(s, p)?);
    }
    let target = if path.ends_with(&format!(".{ext}")) { path.clone() } else { format!("{path}.{ext}") };
    let bytes = if ext == "csv" && bool_param(p, "values").unwrap_or(false) {
        crate::io::csv_values_bytes(&wb)?
    } else {
        crate::io::save_bytes(&wb, &target)?
    };
    crate::io::write_file(&target, &bytes)?;
    Ok(json!({"path": target, "bytes": bytes.len()}))
}

fn properties(s: &mut Session, p: &Json) -> Result<Json> {
    edit(s, |cx| {
        let pr = &mut cx.wb.props;
        for (k, slot) in [
            ("title", &mut pr.title),
            ("subject", &mut pr.subject),
            ("author", &mut pr.author),
            ("company", &mut pr.company),
            ("keywords", &mut pr.keywords),
            ("description", &mut pr.description),
        ] {
            if let Some(v) = str_param(p, k) {
                *slot = v.to_string();
            }
        }
        Ok(serde_json::to_value(&cx.wb.props).unwrap_or_default())
    })
}

/// File › Options: reports the workbook-level settings and asks the interface to show its Options
/// page. Nothing changes here; every setting has its own command.
fn options(s: &mut Session, _: &Json) -> Result<Json> {
    s.ui_requests.push(crate::UiRequest::Dialog("options".into(), json!({})));
    let calculation = s.active().map(|d| {
        let c = &d.wb.calc;
        let mode = match c.mode {
            celdas_model::CalcMode::Automatic => "automatic",
            celdas_model::CalcMode::AutomaticExceptTables => "automaticExceptTables",
            celdas_model::CalcMode::Manual => "manual",
        };
        json!({"mode": mode, "iterative": c.iterative, "maxIterations": c.max_iterations, "maxChange": c.max_change, "precisionAsDisplayed": c.precision_as_displayed})
    });
    Ok(json!({"calculation": calculation}))
}

fn activate_window(s: &mut Session, p: &Json) -> Result<Json> {
    let id = match u32_param(p, "index").filter(|_| p.get("window").is_none_or(Json::is_null) && p.get("doc").is_none_or(Json::is_null)) {
        Some(i) => {
            let uid = s.documents().get(i as usize).map(|d| d.uid).ok_or_else(|| bad("window.activate", "no such window"))?;
            s.doc_window(uid).ok_or_else(|| bad("window.activate", "no such window"))?
        }
        None if p.get("window").is_none_or(Json::is_null) && p.get("doc").is_none_or(Json::is_null) => {
            return Err(bad("window.activate", "missing `window`"));
        }
        None => super::extra::window_param(s, "window.activate", p)?,
    };
    s.unhide_window(id);
    ok()
}

fn close_window(s: &mut Session, p: &Json) -> Result<Json> {
    let id = super::extra::window_param(s, "window.close", p)?;
    let doc = s.window(id).map(|w| w.doc_uid).unwrap_or_default();
    if s.windows().iter().filter(|w| w.doc_uid == doc).count() > 1 {
        s.close_window(id);
        return Ok(json!({"closed": true, "document": false}));
    }
    // What an AutoSave is writing counts as saved once it is written.
    let _ = s.finish_background_save();
    let force = bool_param(p, "force").unwrap_or(false);
    let d = s.documents().iter().find(|d| d.uid == doc).ok_or(crate::EngineError::NoDocument)?;
    if d.is_dirty() && !force {
        let title = d.display_title();
        s.activate_window(id);
        s.ui_requests.push(crate::UiRequest::Dialog("saveChanges".into(), json!({"title": title})));
        return Ok(json!({"closed": false, "dirty": true}));
    }
    s.close_window(id);
    Ok(json!({"closed": true, "document": true}))
}

#[cfg(test)]
mod tests;
