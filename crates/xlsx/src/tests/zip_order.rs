//! libmagic (PHP `finfo`, `file`) detects an OOXML package from the first zip entries (#1090).

use celdas_model::Workbook;

use crate::write_xlsx;

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[test]
fn package_starts_with_content_types_rels_and_workbook_before_any_large_part() {
    let mut wb = Workbook::new();
    // A long, hard-to-compress description makes docProps/core.xml big.
    wb.props.description =
        (0..20_000).map(|i| char::from(b'a' + (i * 7 % 26) as u8)).chain((0..20_000).map(|i| char::from(b'0' + (i * i % 10) as u8))).collect();
    let bytes = write_xlsx(&wb).unwrap();

    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
    let names: Vec<String> =
        (0..zip.len()).filter_map(|i| zip.by_index(i).ok().map(|f| f.name().expect("valid ZIP entry name").into_owned())).collect();
    assert_eq!(names.first().map(String::as_str), Some("[Content_Types].xml"), "{names:?}");
    assert_eq!(names.get(1).map(String::as_str), Some("_rels/.rels"), "{names:?}");
    assert_eq!(names.get(2).map(String::as_str), Some("xl/_rels/workbook.xml.rels"), "{names:?}");
    assert_eq!(names.get(3).map(String::as_str), Some("xl/workbook.xml"), "{names:?}");

    // No data descriptor (general-purpose bit 3) on the first local header, entry name at offset 30.
    assert_eq!(bytes.get(..4), Some(&b"PK\x03\x04"[..]));
    assert_eq!(bytes.get(6).map(|b| b & 0x08), Some(0));
    assert_eq!(bytes.get(30..49), Some(&b"[Content_Types].xml"[..]));
    // libmagic looks for an `xl/` entry name within the first few KB: keep it well inside that.
    let at = find(&bytes, b"xl/_rels/workbook.xml.rels");
    assert!(at.is_some_and(|p| p < 2048), "xl/ entry at {at:?}");
}

#[test]
fn independent_decoder_reads_every_part_and_its_repack_opens() {
    use std::io::{Cursor, Read};

    let mut book = Workbook::new();
    book.props.description = "Símbolos y medidas · Δp & caudal < 4\n".repeat(240) + "fin";
    let bytes = write_xlsx(&book).unwrap();
    let mut independent = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let limits = nodalia_zip::Limits { max_entries: 256, max_total_bytes: 8 << 20 };
    let mut native = nodalia_zip::Archive::open(&bytes, limits).unwrap();
    assert_eq!(native.names().count(), independent.len());
    let mut parts = Vec::new();
    for index in 0..independent.len() {
        let mut entry = independent.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut decoded = Vec::new();
        entry.read_to_end(&mut decoded).unwrap();
        assert_eq!(native.read(&name, decoded.len() as u64).unwrap().as_deref(), Some(decoded.as_slice()), "{name}");
        parts.push((name, decoded));
    }
    let references: Vec<_> = parts.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect();
    let rebuilt = super::make_zip(&references);
    let (opened, _) = crate::read_xlsx(&rebuilt).unwrap();
    assert_eq!(opened.props.description, book.props.description);
}
