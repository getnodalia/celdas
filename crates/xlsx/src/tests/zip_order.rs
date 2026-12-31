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
fn independent_decoder_reads_every_part_and_its_repack_opens() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{Cursor, Read, Write};

    let mut book = Workbook::new();
    book.props.description = "Símbolos y medidas · Δp & caudal < 4\n".repeat(240) + "fin";
    let bytes = write_xlsx(&book)?;
    let limits = nodalia_zip::Limits { max_entries: 256, max_total_bytes: 8 << 20 };
    let index = nodalia_zip::Archive::open(&bytes, limits)?;
    let mut native = index.clone();
    assert!(!index.has_overlapping_files()?);
    let mut from_disk = nodalia_zip::SeekArchive::open(Cursor::new(&bytes), limits.max_entries)?;
    assert_eq!(from_disk.names(), index.names().map(std::borrow::Cow::into_owned).collect::<Vec<_>>());
    assert!(from_disk.contains("docProps/core.xml"));
    let mut independent = zip::ZipArchive::new(Cursor::new(&bytes))?;
    assert_eq!(index.names().count(), independent.len());
    let mut repack = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut decoded = Vec::new();
    for name in index.names() {
        let label = name.as_ref();
        decoded.clear();
        independent.by_name(label)?.read_to_end(&mut decoded)?;
        let checked = native.read_cow(label, decoded.len() as u64)?;
        assert_eq!(checked.as_deref(), Some(decoded.as_slice()), "{name}");
        assert_eq!(from_disk.read(label, decoded.len() as u64)?.as_deref(), Some(decoded.as_slice()), "{name}");
        if label == "docProps/core.xml" {
            assert!(from_disk.compressed_size(label).is_some_and(|size| size * 4 < decoded.len() as u64));
        }
        repack.start_file(label, zip::write::SimpleFileOptions::default())?;
        repack.write_all(&decoded)?;
    }
    let (opened, _) = crate::read_xlsx(&repack.finish()?.into_inner())?;
    assert_eq!(opened.props.description, book.props.description);
    Ok(())
}
