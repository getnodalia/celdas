//! The files Celdas opens are the files its installers say it opens: the Linux MIME package, the
//! macOS document types and the Windows registrations name the same extensions, and each of them
//! really opens. `.xlsb` and `.ods` are import-only and have their own fixtures in the engine's
//! unit tests (`xlsb_import_keeps_cached_values_and_reports_limits`,
//! `ods_import_keeps_cached_values_and_reports_limits`); here they are checked to be recognised.

use std::path::Path;

use celdas_engine::Session;
use celdas_engine::io::FileKind;
use serde_json::json;

/// What a double-click in the file manager is meant to open.
const ASSOCIATED: &[&str] = &["cel", "xlsx", "xlsm", "xlsb", "ods", "csv", "tsv"];

fn packaging(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging").join(path);
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

#[test]
fn every_installer_names_every_associated_extension() {
    let mime = packaging("linux/dev.danielmiguelt.Celdas.mime.xml");
    let plist = packaging("macos/Info.plist.in");
    let wix = packaging("windows/celdas.wxs");
    for ext in ASSOCIATED {
        assert!(mime.contains(&format!("pattern=\"*.{ext}\"")), "mime.xml: .{ext}");
        assert!(plist.contains(&format!("<string>{ext}</string>")), "Info.plist.in: .{ext}");
        assert!(wix.contains(&format!("Software\\Classes\\.{ext}\\OpenWithProgids")), "celdas.wxs: .{ext}");
    }
}

#[test]
fn the_desktop_entry_lists_every_declared_mime_type() {
    let mime = packaging("linux/dev.danielmiguelt.Celdas.mime.xml");
    let desktop = packaging("linux/dev.danielmiguelt.Celdas.desktop");
    let line = desktop.lines().find_map(|l| l.strip_prefix("MimeType=")).expect("MimeType=");
    for part in mime.split("<mime-type type=\"").skip(1) {
        let name = part.split('"').next().unwrap_or_default();
        assert!(line.split(';').any(|m| m == name), "{name}");
    }
}

#[test]
fn every_associated_extension_is_one_celdas_recognises() {
    for ext in ASSOCIATED {
        let name = format!("book.{ext}");
        assert!(FileKind::from_path(&name).is_some(), "{name}");
        // Whatever the case the file manager hands over.
        assert!(FileKind::from_path(&name.to_uppercase()).is_some(), "{}", name.to_uppercase());
    }
}

#[test]
fn every_associated_format_celdas_writes_opens_again_with_its_data() {
    for ext in ["xlsx", "xlsm", "csv", "tsv"] {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("cell.set", json!({"cell": "A1", "input": "42"})).unwrap();
        s.execute("cell.set", json!({"cell": "B1", "input": "words"})).unwrap();
        let saved = s.execute("file.saveBytes", json!({"format": ext})).unwrap_or_else(|e| panic!(".{ext}: {e}"));

        let mut reopened = Session::new();
        reopened.execute("file.open", json!({"name": format!("book.{ext}"), "base64": saved["base64"]})).unwrap_or_else(|e| panic!(".{ext}: {e}"));
        assert_eq!(reopened.execute("cell.get", json!({"cell": "A1"})).unwrap()["text"], "42", "{ext} A1");
        assert_eq!(reopened.execute("cell.get", json!({"cell": "B1"})).unwrap()["text"], "words", "{ext} B1");
    }
}

/// `.cel` is Celdas's own extension for the XLSX package: Save As writes it, and it opens again.
#[test]
fn cel_workbooks_save_and_reopen() {
    let dir = std::env::temp_dir().join(format!("celdas-cel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("book.cel").to_string_lossy().into_owned();
    let mut s = Session::new();
    s.execute("file.new", json!({})).unwrap();
    s.execute("cell.set", json!({"cell": "A1", "input": "=2+3"})).unwrap();
    s.execute("file.save", json!({"path": path})).unwrap();
    assert!(std::fs::read(&path).unwrap().starts_with(b"PK"), "the .xlsx package");
    assert_eq!(FileKind::from_path(&path), Some(FileKind::Xlsx));

    let mut t = Session::new();
    t.execute("file.open", json!({"path": path})).unwrap();
    let cell = t.execute("cell.get", json!({"cell": "A1"})).unwrap();
    assert_eq!(cell["value"], json!(5.0), "{cell}");
    std::fs::remove_dir_all(&dir).unwrap();
}
