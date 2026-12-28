//! Data-only XLSB import, implemented from Microsoft's public MS-XLSB specification:
//! <https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xlsb/acc8aa92-1f02-4167-99f5-84f9f676b95a>.
//! Formula caches become constants. Styles, macros and other workbook features are not run or imported.

use std::collections::BTreeMap;
use std::sync::Arc;

use celdas_core::{CellError, CellRef, DateSystem, RangeRef, Value};
use celdas_model::{Cell, Sheet, Visibility, Workbook};
use nodalia_sheet::xlsb::{self, Item, Reader};
use nodalia_xml::Event;

use crate::package::{Package, Rel, normalize, resolve, split_dir};
use crate::{IoError, ReadReport};

const MAIN: &str = "application/vnd.ms-excel.main";
const BINARY_MAIN: &str = "application/vnd.ms-excel.sheet.binary.macroEnabled.main";
const WORKSHEET: &str = "application/vnd.ms-excel.worksheet";
const STRINGS: &str = "application/vnd.ms-excel.sharedStrings";
const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL_TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const STRICT_REL_TYPE: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships/";
const MS_REL_TYPE: &str = "http://schemas.microsoft.com/office/2006/relationships/";
const MAX_META: u64 = 1024 * 1024;

fn invalid(msg: impl Into<String>) -> IoError {
    IoError::Format(format!("XLSB: {}", msg.into()))
}

fn part_error(path: &str, error: xlsb::Error) -> IoError {
    let detail = format!("XLSB part {path}: {error}");
    if !error.limit {
        return IoError::Format(detail);
    }
    if error.reason == "decoded text exceeds its limit" {
        return IoError::TooLarge(format!("{detail} (64 MiB per workbook)"));
    }
    IoError::TooLarge(detail)
}

fn cell_value(value: nodalia_sheet::Value) -> Value {
    use nodalia_sheet::Value as Scalar;
    match value {
        Scalar::Empty => Value::Empty,
        Scalar::Text(s) => Value::Text(s),
        Scalar::Number(n) => Value::Number(n),
        Scalar::Bool(b) => Value::Bool(b),
        Scalar::Error(e) => Value::Error(CellError::parse(e.as_str()).unwrap_or(CellError::Value)),
    }
}

fn worksheet(data: &[u8], name: String, reader: &mut Reader, report: &mut ReadReport) -> Result<Sheet, xlsb::Error> {
    let mut sheet = Sheet::new(name);
    let at = |p: nodalia_sheet::CellRef| CellRef::new(p.row, p.col);
    reader.worksheet(data, |item| match item {
        Item::Cell(pos, value) => {
            sheet.cells.set(at(pos), Cell::value(cell_value(value)));
        }
        Item::Merge(range) => sheet.merges.push(RangeRef::new(at(range.first), at(range.last))),
        Item::InvalidMerge => report.warn("Invalid XLSB merged ranges were skipped."),
    })?;
    Ok(sheet)
}

/// Imports worksheet scalar values and saved formula results. Number formats are omitted;
/// dates remain serial numbers with the workbook's original date system. Inspect warnings.
pub fn read_xlsb(bytes: &[u8]) -> Result<(Workbook, ReadReport), IoError> {
    let mut package = Package::open(bytes)?;
    let types = content_types(&mut package)?;
    let roots = relationships(&mut package, "")?;
    let mut books = roots.values().filter(|r| r.kind == "officeDocument");
    let root = books.next().ok_or_else(|| invalid("missing workbook relationship"))?;
    if books.next().is_some() {
        return Err(invalid("expected one workbook relationship"));
    }
    if root.external {
        return Err(invalid("external workbook relationship"));
    }
    check_type(&types, &root.target, MAIN)?;
    let mut reader = Reader::default();
    let book = reader.workbook(&required(&mut package, &root.target)?).map_err(|e| part_error(&root.target, e))?;
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut report = ReadReport::default();
    report.warn("XLSB data-only import: formulas become their saved results and will not recalculate. Formatting, charts, images, macros and other features are not imported; dates, currency and percentages may display as numbers. Save a new .xlsx file; XLSB saving is not supported.");
    wb.date_system = if book.date_1904 { DateSystem::D1904 } else { DateSystem::D1900 };
    let rels = relationships(&mut package, &root.target)?;
    let mut tables = rels.values().filter(|rel| rel.kind == "sharedStrings");
    if let Some(rel) = tables.next() {
        if tables.next().is_some() {
            return Err(invalid("multiple shared-string relationships"));
        }
        if rel.external {
            return Err(invalid("external shared-string relationship"));
        }
        check_type(&types, &rel.target, STRINGS)?;
        let data = required(&mut package, &rel.target)?;
        reader.shared_strings(&data).map_err(|e| part_error(&rel.target, e))?;
    }
    for info in book.sheets {
        let visibility = match info.visibility {
            nodalia_sheet::Visibility::Visible => Visibility::Visible,
            nodalia_sheet::Visibility::Hidden => Visibility::Hidden,
            nodalia_sheet::Visibility::VeryHidden => Visibility::VeryHidden,
        };
        let Some(id) = info.rel else {
            if visibility != Visibility::VeryHidden {
                return Err(invalid("worksheet relationship is null"));
            }
            report.warn("XLSB module sheets were skipped.");
            continue;
        };
        let rel = rels.get(&id).ok_or_else(|| invalid("worksheet relationship is missing"))?;
        if rel.external {
            return Err(invalid("external sheet relationship"));
        }
        if rel.kind != "worksheet" {
            if !matches!(rel.kind.as_str(), "chartsheet" | "dialogsheet" | "xlMacrosheet" | "xlIntlMacrosheet") {
                return Err(invalid("unknown sheet relationship type"));
            }
            report.warn("XLSB non-worksheet sheets were skipped.");
            continue;
        }
        check_type(&types, &rel.target, WORKSHEET)?;
        wb.check_sheet_name(&info.name, None).map_err(invalid)?;
        let data = required(&mut package, &rel.target)?;
        let mut sheet = worksheet(&data, info.name, &mut reader, &mut report).map_err(|e| part_error(&rel.target, e))?;
        sheet.visibility = visibility;
        wb.sheets.push(Arc::new(sheet));
    }
    if reader.skipped_extensions() {
        report.warn("Unsupported XLSB future-record and alternate-content blocks were skipped.");
    }
    if wb.sheets.is_empty() {
        return Err(invalid("no supported worksheets"));
    }
    wb.set_active_sheet(wb.sheets.iter().position(|s| s.visibility == Visibility::Visible).unwrap_or(0));
    Ok((wb, report))
}

pub(crate) fn is_xlsb(bytes: &[u8]) -> bool {
    let inspect = || -> Result<bool, IoError> {
        let mut package = Package::open(bytes)?;
        let types = content_types(&mut package)?;
        let roots = relationships(&mut package, "")?;
        let mut books = roots.values().filter(|r| r.kind == "officeDocument");
        let Some(root) = books.next() else { return Ok(false) };
        Ok(books.next().is_none() && !root.external && check_type(&types, &root.target, MAIN).is_ok())
    };
    inspect().unwrap_or(false)
}

fn required(package: &mut Package<'_>, path: &str) -> Result<Vec<u8>, IoError> {
    package.read(path)?.ok_or_else(|| invalid(format!("missing part {path}")))
}

struct Entry {
    name: String,
    attrs: Vec<(String, String)>,
}
impl Entry {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// The two package metadata parts are flat, namespace-qualified XML documents. Keep only
/// direct child entries, and reject truncated XML instead of guessing a partial relationship.
fn metadata(bytes: &[u8], ns: &str, root_name: &str) -> Result<Vec<Entry>, IoError> {
    let data = crate::xml::to_utf8(bytes);
    let options = nodalia_xml::Options { doctype: nodalia_xml::Doctype::Reject, ..Default::default() }.strict();
    let mut events = options.events(&data);
    let mut root_attrs = Vec::new();
    let mut depth = 0usize;
    let mut seen = false;
    let mut entries = Vec::new();
    while let Some(event) = events.next()? {
        match event {
            Event::Start { name, mut attrs } => {
                if depth <= 1 {
                    let (prefix, local) = name.split_once(':').unwrap_or(("", &name));
                    let binding = if prefix.is_empty() { "xmlns".to_owned() } else { format!("xmlns:{prefix}") };
                    let matches = attrs.iter().chain(&root_attrs).find(|(k, _)| k == &binding).is_some_and(|(_, uri)| uri == ns);
                    if depth == 0 {
                        if !matches || local != root_name {
                            return Err(invalid("invalid package metadata root"));
                        }
                        root_attrs = attrs;
                        seen = true;
                    } else if matches {
                        attrs.retain(|(key, _)| !key.contains(':') && key != "xmlns");
                        entries.push(Entry { name: local.to_owned(), attrs });
                    }
                }
                depth += 1;
            }
            Event::End { .. } => depth = depth.checked_sub(1).ok_or_else(|| invalid("unexpected metadata end"))?,
            _ => {}
        }
    }
    if !seen || depth != 0 {
        return Err(invalid("incomplete package metadata"));
    }
    Ok(entries)
}

#[derive(Default)]
struct ContentTypes {
    parts: BTreeMap<String, String>,
    defaults: BTreeMap<String, String>,
}

fn content_types(package: &mut Package<'_>) -> Result<ContentTypes, IoError> {
    let data = package.read_limited("[Content_Types].xml", MAX_META)?.ok_or_else(|| invalid("missing content types"))?;
    let mut types = ContentTypes::default();
    for entry in metadata(&data, CT_NS, "Types")? {
        let mime = entry.attr("ContentType").unwrap_or_default();
        let slot = match entry.name.as_str() {
            "Override" => entry.attr("PartName").map(|p| types.parts.entry(normalize(p))),
            "Default" => entry.attr("Extension").map(|ext| types.defaults.entry(ext.to_ascii_lowercase())),
            _ => None,
        };
        if let Some(slot) = slot {
            slot.or_insert_with(|| mime.to_owned());
        }
    }
    Ok(types)
}

fn check_type(types: &ContentTypes, path: &str, expected: &str) -> Result<(), IoError> {
    let found = types.parts.get(&normalize(path)).or_else(|| {
        let (_, ext) = path.rsplit_once('.')?;
        types.defaults.get(&ext.to_ascii_lowercase())
    });
    let actual = found.map(String::as_str);
    if actual != Some(expected) && !(expected == MAIN && actual == Some(BINARY_MAIN)) {
        return Err(invalid(format!("wrong or missing content type for {path}")));
    }
    Ok(())
}

fn relationships(package: &mut Package<'_>, path: &str) -> Result<BTreeMap<String, Rel>, IoError> {
    let (dir, file) = split_dir(path);
    let relpath = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
    let data = package.read_limited(&relpath, MAX_META)?.ok_or_else(|| invalid(format!("missing relationships for {path}")))?;
    let mut out = BTreeMap::new();
    for e in metadata(&data, REL_NS, "Relationships")? {
        if e.name != "Relationship" {
            continue;
        }
        let id = e.attr("Id").filter(|s| !s.is_empty()).ok_or_else(|| invalid("relationship has no ID"))?;
        let ty = e.attr("Type").ok_or_else(|| invalid("relationship has no type"))?;
        let kind = ty
            .strip_prefix(REL_TYPE)
            .or_else(|| ty.strip_prefix(STRICT_REL_TYPE))
            .or_else(|| ty.strip_prefix(MS_REL_TYPE))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("unsupported:{ty}"));
        let target = e.attr("Target").ok_or_else(|| invalid("relationship has no target"))?;
        let external = e.attr("TargetMode") == Some("External");
        let rel = Rel { id: id.into(), kind, target: if external { target.into() } else { resolve(dir, target) }, external };
        if out.insert(id.to_owned(), rel).is_some() {
            return Err(invalid("duplicate relationship ID"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod metadata_tests {
    use super::*;

    #[test]
    fn only_direct_relationships_and_unqualified_attributes_count() {
        let data = format!(
            r#"<p:Relationships xmlns:p="{REL_NS}" xmlns:q="other">
            <q:Relationship Id="bad"/>
            <p:Relationship xmlns:p="other" Id="shadowed"/>
            <p:Relationship q:Id="wrong" Id="r&#49;"/>
            <wrapper><p:Relationship Id="nested"/></wrapper>
        </p:Relationships>"#
        );
        let entries = metadata(data.as_bytes(), REL_NS, "Relationships").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].attr("Id"), Some("r1"));
        assert!(metadata(data.trim_end_matches("</p:Relationships>").as_bytes(), REL_NS, "Relationships").is_err());
    }
}
