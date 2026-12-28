//! ODS values, basic cell styles and an optional subset of local formulas.
//! All fixtures are authored in Rust.
//! Format reference: ODF 1.3, part 3, sections 6.1 and 9.1:
//! <https://docs.oasis-open.org/office/OpenDocument/v1.3/os/part3-schema/OpenDocument-v1.3-os-part3-schema.html>.

mod formulas;
mod styles;

use std::sync::Arc;

use celdas_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value};
use celdas_model::{Cell, Sheet, StyleId, Workbook};
use nodalia_xml::{Canonical, Event};

use crate::package::{MAX_ENTRIES, Package};
use crate::{IoError, ReadReport};

const MIME: &[u8] = b"application/vnd.oasis.opendocument.spreadsheet";
const NAMES: Canonical<'static> = Canonical::new(&[
    ("style", "urn:oasis:names:tc:opendocument:xmlns:style:1.0"),
    ("fo", "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"),
    ("office", "urn:oasis:names:tc:opendocument:xmlns:office:1.0"),
    ("table", "urn:oasis:names:tc:opendocument:xmlns:table:1.0"),
    ("text", "urn:oasis:names:tc:opendocument:xmlns:text:1.0"),
    ("calcext", "urn:org:documentfoundation:names:experimental:calc:xmlns:calcext:1.0"),
    ("manifest", "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"),
]);
const MAX_CELLS: u64 = 1_000_000;
const MAX_MERGES: u64 = 100_000;
const MAX_CELL_TEXT: usize = 1024 * 1024;
const MAX_TEXT: u64 = 64 * 1024 * 1024;
const MAX_SHEETS: usize = 1024;

/// Reads only the small, exact mimetype entry, including when the ZIP uses compression.
/// Looking at a filename or at arbitrary bytes inside the archive is not sufficient.
pub(crate) fn has_mimetype(bytes: &[u8]) -> bool {
    let size = MIME.len() as u64;
    let limits = nodalia_zip::Limits { max_entries: MAX_ENTRIES as u64, max_total_bytes: size };
    let Ok(mut archive) = nodalia_zip::Archive::open(bytes, limits) else { return false };
    if archive.has_duplicate_names() || archive.declared_size("mimetype") != Some(size) {
        return false;
    }
    // A standard ODS stores this value uncompressed, so the bytes can be borrowed.
    archive.read_cow("mimetype", size).ok().flatten().as_deref() == Some(MIME)
}

/// Imports ODS sheets, typed values, displayed text, merges and basic cell styles. Cached formula results are
/// imported as constants, so editing their inputs does not recalculate the original formula.
/// Always inspect the returned warnings. Saving to ODS is not supported.
pub fn read_ods(bytes: &[u8]) -> Result<(Workbook, ReadReport), IoError> {
    import_ods(bytes, false)
}

/// Restore supported local formulas while retaining each saved value as a cache.
/// External references, unknown functions and unsupported formulas stay constants.
pub fn read_ods_with_formulas(bytes: &[u8]) -> Result<(Workbook, ReadReport), IoError> {
    import_ods(bytes, true)
}

fn import_ods(bytes: &[u8], live: bool) -> Result<(Workbook, ReadReport), IoError> {
    let mut package = Package::open(bytes)?;
    if !has_mimetype(bytes) {
        return Err(IoError::Format("missing or invalid ODS mimetype".into()));
    }
    if let Some(manifest) = package.read("META-INF/manifest.xml")? {
        check_manifest(&manifest)?;
    }
    let content = package.read("content.xml")?.ok_or_else(|| IoError::Format("ODS content.xml is missing".into()))?;
    let mut import = Import::new(live);
    match package.read_optional_limited("styles.xml", 16 * 1024 * 1024) {
        Ok(None) => {}
        Ok(Some(bytes)) => match styles::Styles::common(&bytes) {
            Ok(styles) => import.styles = styles,
            Err(_) => import.report.warn("Cannot parse ODS styles.xml. Common styles were skipped."),
        },
        Err(_) => import.report.warn("Cannot read ODS styles.xml within the import limits. Common styles were skipped."),
    }
    import.parse(&content)?;
    if import.wb.sheets.is_empty() {
        return Err(IoError::Format("ODS contains no worksheets".into()));
    }
    Ok((import.wb, import.report))
}

fn attr(attrs: &[(String, String)], key: &str) -> Result<Option<String>, IoError> {
    let Some((_, value)) = attrs.iter().find(|(k, _)| k == key) else { return Ok(None) };
    if value.len() > MAX_CELL_TEXT {
        return Err(IoError::TooLarge("ODS attribute exceeds 1 MiB".into()));
    }
    Ok(Some(value.clone()))
}

fn positive(value: Option<String>, default: u32, limit: u32) -> Result<u32, IoError> {
    let n = match value {
        Some(s) => s.parse::<u32>().map_err(|_| IoError::Format("invalid ODS repeat or span count".into()))?,
        None => default,
    };
    if n == 0 || n > limit {
        return Err(IoError::TooLarge("ODS repeat or span exceeds worksheet bounds".into()));
    }
    Ok(n)
}

fn xml_error(e: impl std::fmt::Display) -> IoError {
    IoError::Xml(format!("ODS: {e}"))
}

fn check_manifest(bytes: &[u8]) -> Result<(), IoError> {
    let data = crate::xml::to_utf8(bytes);
    let mut events = crate::xml::qualified(&NAMES).events(&data);
    let mut root = false;
    while let Some(event) = events.next().map_err(xml_error)? {
        if let Event::Start { name, .. } = event {
            if name == "manifest:encryption-data" {
                return Err(IoError::Format("encrypted ODS files are not supported".into()));
            }
            if !root && name != "manifest:manifest" {
                return Err(xml_error("expected one manifest:manifest root"));
            }
            root = true;
        }
    }
    if !root {
        return Err(xml_error("incomplete manifest"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tag {
    Document,
    Body,
    Spreadsheet,
    Table,
    Rows,
    Row,
    Cell,
    Covered,
    Paragraph,
    Inline,
    Space,
    Tab,
    Break,
    Other,
}

fn tag(name: &str) -> Tag {
    match name {
        "office:document-content" => Tag::Document,
        "office:body" => Tag::Body,
        "office:spreadsheet" => Tag::Spreadsheet,
        "table:table" => Tag::Table,
        "table:table-row-group" | "table:table-header-rows" | "table:table-rows" => Tag::Rows,
        "table:table-row" => Tag::Row,
        "table:table-cell" => Tag::Cell,
        "table:covered-table-cell" => Tag::Covered,
        "text:p" | "text:h" => Tag::Paragraph,
        "text:span" | "text:a" | "text:meta" | "text:meta-field" | "text:ruby" | "text:ruby-base" => Tag::Inline,
        "text:s" => Tag::Space,
        "text:tab" => Tag::Tab,
        "text:line-break" => Tag::Break,
        _ => Tag::Other,
    }
}

struct SheetDraft {
    sheet: Sheet,
    depth: usize,
    row: u32,
}
struct RowDraft {
    depth: usize,
    repeat: u32,
    col: u32,
    cells: Vec<RepeatedCell>,
}
struct RepeatedCell {
    col: u32,
    repeat: u32,
    width: u32,
    height: u32,
    cell: Cell,
    expression: Option<formulas::Expression>,
}
struct CellDraft {
    depth: usize,
    repeat: u32,
    width: u32,
    height: u32,
    covered: bool,
    kind: Option<String>,
    raw: Option<String>,
    formula: Option<String>,
    matrix: bool,
    style_name: Option<String>,
    text: String,
    paragraph: Option<usize>,
    paragraphs: usize,
    paragraph_started: bool,
    pending_space: bool,
}
struct Import {
    wb: Workbook,
    report: ReadReport,
    stack: Vec<Tag>,
    sheet: Option<SheetDraft>,
    row: Option<RowDraft>,
    cell: Option<CellDraft>,
    cells: u64,
    merges: u64,
    text: u64,
    styles: styles::Styles,
    formulas: formulas::ImportMode,
    spreadsheet_seen: bool,
}

impl Import {
    fn new(live: bool) -> Self {
        let mut wb = Workbook::new();
        wb.sheets.clear();
        let mut report = ReadReport::default();
        if live {
            report.warn(
                "ODS import restores supported local formulas and basic cell styles. Charts and images are omitted. Save as .xlsx to keep edits.",
            );
        } else {
            report.warn("ODS data-only import: formulas become their saved results and will not recalculate. Only basic cell formatting is imported. Charts, images and other features are omitted. Save a new .xlsx file; ODS saving is not supported.");
        }
        Self {
            wb,
            report,
            stack: vec![],
            sheet: None,
            row: None,
            cell: None,
            cells: 0,
            merges: 0,
            text: 0,
            styles: styles::Styles::default(),
            formulas: formulas::ImportMode::new(live),
            spreadsheet_seen: false,
        }
    }

    fn parse(&mut self, bytes: &[u8]) -> Result<(), IoError> {
        let data = crate::xml::to_utf8(bytes);
        let names = Canonical { attr_value: Some(&formulas::normalize), ..NAMES };
        let mut events = crate::xml::qualified(&names).events(&data);
        while let Some(event) = events.next().map_err(xml_error)? {
            match event {
                Event::Start { name, .. } if name == "office:automatic-styles" && self.stack == [Tag::Document] && !self.spreadsheet_seen => {
                    self.styles.collection(&mut events, true)?;
                }
                Event::Start { name, attrs } => {
                    let t = tag(&name);
                    if self.stack.is_empty() && t != Tag::Document {
                        return Err(xml_error("expected one office:document-content root"));
                    }
                    self.start(t, &attrs)?;
                }
                Event::End { .. } => self.end()?,
                Event::Text(text) | Event::CData(text) => self.append(&text)?,
                Event::Comment(_) | Event::Pi { .. } => {}
            }
        }
        if !self.stack.is_empty() || !self.spreadsheet_seen {
            return Err(xml_error("incomplete ODS document"));
        }
        Ok(())
    }

    fn start(&mut self, t: Tag, attrs: &[(String, String)]) -> Result<(), IoError> {
        let depth = self.stack.len();
        match t {
            Tag::Spreadsheet if self.stack == [Tag::Document, Tag::Body] => {
                if self.spreadsheet_seen {
                    return Err(xml_error("multiple spreadsheets in one document"));
                }
                self.spreadsheet_seen = true;
            }
            Tag::Table if self.stack == [Tag::Document, Tag::Body, Tag::Spreadsheet] => {
                if self.wb.sheets.len() >= MAX_SHEETS {
                    return Err(IoError::TooLarge("ODS contains more than 1024 sheets".into()));
                }
                let original = attr(attrs, "table:name")?.unwrap_or_default();
                let mut name = crate::read::SheetNames::of(&self.wb).unique(original.trim_matches('\''), self.wb.sheets.len());
                if self.wb.check_sheet_name(&name, None).is_err() {
                    name = self.wb.next_sheet_name();
                }
                if name != original {
                    self.report.warn("Some ODS sheet names were shortened or renamed to valid, unique XLSX sheet names.");
                }
                self.sheet = Some(SheetDraft { sheet: Sheet::new(name), depth, row: 0 });
            }
            Tag::Row if self.sheet.as_ref().is_some_and(|s| self.stack.get(s.depth + 1..).is_some_and(|p| p.iter().all(|t| *t == Tag::Rows))) => {
                self.row =
                    Some(RowDraft { depth, repeat: positive(attr(attrs, "table:number-rows-repeated")?, 1, u32::MAX)?, col: 0, cells: vec![] });
            }
            Tag::Cell | Tag::Covered if self.row.as_ref().is_some_and(|r| depth == r.depth + 1) => {
                let kind = if attr(attrs, "calcext:value-type")?.as_deref() == Some("error") {
                    Some("error".into())
                } else {
                    attr(attrs, "office:value-type")?
                };
                let key = match kind.as_deref() {
                    Some("boolean") => "office:boolean-value",
                    Some("date") => "office:date-value",
                    Some("time") => "office:time-value",
                    Some("string") => "office:string-value",
                    _ => "office:value",
                };
                self.cell = Some(CellDraft {
                    depth,
                    repeat: positive(attr(attrs, "table:number-columns-repeated")?, 1, u32::MAX)?,
                    width: positive(attr(attrs, "table:number-columns-spanned")?, 1, MAX_COLS)?,
                    height: positive(attr(attrs, "table:number-rows-spanned")?, 1, MAX_ROWS)?,
                    covered: t == Tag::Covered,
                    kind,
                    raw: attr(attrs, key)?,
                    formula: attr(attrs, "table:formula")?,
                    matrix: attrs
                        .iter()
                        .any(|(name, _)| matches!(name.as_str(), "table:number-matrix-columns-spanned" | "table:number-matrix-rows-spanned")),
                    style_name: attr(attrs, "table:style-name")?,
                    text: String::new(),
                    paragraph: None,
                    paragraphs: 0,
                    paragraph_started: false,
                    pending_space: false,
                });
            }
            Tag::Paragraph if self.cell.as_ref().is_some_and(|c| depth == c.depth + 1) => {
                if let Some(cell) = self.cell.as_mut() {
                    if cell.paragraphs > 0 {
                        push_text(&mut cell.text, "\n")?;
                    }
                    cell.paragraph = Some(depth);
                    cell.paragraphs += 1;
                    cell.paragraph_started = false;
                    cell.pending_space = false;
                }
            }
            Tag::Space | Tag::Tab | Tag::Break if self.captures_text() => {
                let count = if t == Tag::Space {
                    let n = attr(attrs, "text:c")?.map(|s| s.parse::<u32>()).transpose().map_err(xml_error)?.unwrap_or(1);
                    if n as usize > MAX_CELL_TEXT {
                        return Err(IoError::TooLarge("ODS repeated spaces exceed 1 MiB".into()));
                    }
                    n
                } else {
                    1
                };
                let value = match t {
                    Tag::Space => " ",
                    Tag::Tab => "\t",
                    _ => "\n",
                };
                if let Some(cell) = self.cell.as_mut() {
                    if cell.pending_space {
                        push_text(&mut cell.text, " ")?;
                        cell.pending_space = false;
                    }
                    cell.paragraph_started = true;
                    if cell.text.len().saturating_add(count as usize) > MAX_CELL_TEXT {
                        return Err(IoError::TooLarge("ODS cell text exceeds 1 MiB".into()));
                    }
                    for _ in 0..count {
                        cell.text.push_str(value);
                    }
                }
            }
            _ => {}
        }
        self.stack.push(t);
        Ok(())
    }

    fn captures_text(&self) -> bool {
        self.cell
            .as_ref()
            .and_then(|c| c.paragraph)
            .is_some_and(|depth| self.stack.get(depth..).is_some_and(|p| p.iter().all(|t| matches!(t, Tag::Paragraph | Tag::Inline))))
    }

    fn append(&mut self, text: &str) -> Result<(), IoError> {
        if self.captures_text()
            && let Some(cell) = self.cell.as_mut()
        {
            // ODF 1.3 section 6.1.2: collapse XML whitespace across inline runs,
            // but expand explicit text:s/tab/line-break elements separately.
            for ch in text.chars() {
                if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                    cell.pending_space = cell.paragraph_started;
                } else {
                    if cell.pending_space {
                        push_text(&mut cell.text, " ")?;
                        cell.pending_space = false;
                    }
                    push_text(&mut cell.text, ch.encode_utf8(&mut [0; 4]))?;
                    cell.paragraph_started = true;
                }
            }
        }
        Ok(())
    }

    fn end(&mut self) -> Result<(), IoError> {
        self.stack.pop().ok_or_else(|| xml_error("unexpected closing element"))?;
        let depth = self.stack.len();
        if let Some(cell) = self.cell.as_mut()
            && cell.paragraph == Some(depth)
        {
            cell.paragraph = None;
        }
        if self.cell.as_ref().is_some_and(|c| c.depth == depth) {
            self.finish_cell()?;
        }
        if self.row.as_ref().is_some_and(|r| r.depth == depth) {
            self.finish_row()?;
        }
        if self.sheet.as_ref().is_some_and(|s| s.depth == depth)
            && let Some(sheet) = self.sheet.take()
        {
            self.wb.sheets.push(Arc::new(sheet.sheet));
        }
        Ok(())
    }

    fn finish_cell(&mut self) -> Result<(), IoError> {
        let Some(draft) = self.cell.take() else { return Ok(()) };
        let cell = self.convert(&draft);
        let (width, height) = if draft.covered { (1, 1) } else { (draft.width, draft.height) };
        let Some(row) = self.row.as_mut() else { return Ok(()) };
        let kept = !cell.is_blank() || width > 1 || height > 1;
        // Writers pad rows with blank repeats up to their own (possibly wider) sheet edge;
        // blank cells past ours carry no data, so clip them instead of rejecting the file.
        let end = match row.col.checked_add(draft.repeat).filter(|n| *n <= MAX_COLS) {
            Some(end) => end,
            None if !kept => MAX_COLS,
            None => return Err(IoError::TooLarge("ODS row exceeds worksheet width".into())),
        };
        if kept {
            // Charge the text a row keeps before the row is done, so a row of many long cells is
            // refused as it grows; finish_row charges the row's repeats beyond the first.
            if let Value::Text(t) = &cell.value {
                self.text = self.text.saturating_add(u64::from(draft.repeat).saturating_mul(t.len() as u64));
                if self.text > MAX_TEXT {
                    return Err(IoError::TooLarge("ODS expands beyond the import limit (64 MiB of text)".into()));
                }
            }
            let copies = (row.repeat, draft.repeat);
            let expression = self.formulas.reserve(draft.formula, copies, draft.covered || draft.matrix, &mut self.report);
            row.cells.push(RepeatedCell { col: row.col, repeat: draft.repeat, width, height, cell, expression });
        }
        row.col = end;
        Ok(())
    }

    fn convert(&mut self, draft: &CellDraft) -> Cell {
        let raw = draft.raw.as_deref();
        use nodalia_sheet::Value as Scalar;
        let cached = nodalia_sheet::ods::cached_cell(draft.kind.as_deref(), raw, &draft.text, draft.paragraphs > 0, draft.formula.is_some());
        let (value, format) = match cached {
            Some((Scalar::Number(n), format)) => (Some(Value::Number(n)), format),
            Some((Scalar::Bool(b), _)) => (Some(Value::Bool(b)), None),
            Some((Scalar::Text(s), _)) => (Some(Value::Text(s)), None),
            Some((Scalar::Empty, _)) => (Some(Value::Empty), None),
            Some((Scalar::Error(_), _)) | None => (None, None),
        };
        let value = value.unwrap_or_else(|| {
            self.report.warn("Some ODS values or formula caches were unsupported or missing; their displayed text (or raw value) was kept as text. A formula without either is marked [Unavailable ODS formula result].");
            let text = if !draft.text.is_empty() { draft.text.as_str() } else if let Some(raw) = raw { raw } else if draft.formula.is_some() { "[Unavailable ODS formula result]" } else { "[Unsupported ODS value]" };
            Value::Text(Arc::from(text))
        });
        // Default formatting alone must never materialize a sheet's blank padding.
        let style = if value.is_empty() && (draft.style_name.is_none() || draft.covered) {
            StyleId::DEFAULT
        } else {
            self.styles.id(&mut self.wb.styles, draft.style_name.as_deref(), format)
        };
        Cell { style, ..Cell::value(value) }
    }

    fn finish_row(&mut self) -> Result<(), IoError> {
        let Some(row) = self.row.take() else { return Ok(()) };
        let Some(sheet) = self.sheet.as_mut() else { return Ok(()) };
        // Blank trailing row repeats past the sheet edge (e.g. from larger-sheet writers) are clipped.
        let end = match sheet.row.checked_add(row.repeat).filter(|n| *n <= MAX_ROWS) {
            Some(end) => end,
            None if row.cells.is_empty() => MAX_ROWS,
            None => return Err(IoError::TooLarge("ODS exceeds worksheet height".into())),
        };
        for entry in row.cells {
            let count = u64::from(entry.repeat) * u64::from(row.repeat);
            if !entry.cell.is_blank() {
                self.cells = self.cells.saturating_add(count);
                if let Value::Text(t) = &entry.cell.value {
                    let repeats = count.saturating_sub(u64::from(entry.repeat));
                    self.text = self.text.saturating_add(repeats.saturating_mul(t.len() as u64));
                }
            }
            let merged = entry.width > 1 || entry.height > 1;
            if merged {
                self.merges = self.merges.saturating_add(count);
            }
            if self.cells > MAX_CELLS || self.merges > MAX_MERGES || self.text > MAX_TEXT {
                return Err(IoError::TooLarge("ODS expands beyond the import limit (1 million cells, 100000 merges or 64 MiB of text)".into()));
            }
            let last_col = entry.col.checked_add(entry.repeat - 1).and_then(|c| c.checked_add(entry.width - 1));
            let last_row = end.checked_add(entry.height - 1);
            if last_col.is_none_or(|c| c >= MAX_COLS) || last_row.is_none_or(|r| r > MAX_ROWS) {
                return Err(IoError::TooLarge("ODS merged cell exceeds worksheet bounds".into()));
            }
            if merged && ((entry.repeat > 1 && entry.width > 1) || (row.repeat > 1 && entry.height > 1)) {
                return Err(IoError::Format("repeated ODS cells have overlapping merges".into()));
            }
            for r in sheet.row..end {
                for c in entry.col..entry.col + entry.repeat {
                    let pos = CellRef::new(r, c);
                    if !entry.cell.is_blank() {
                        let cell = formulas::restore(&entry.cell, entry.expression.as_ref(), r - sheet.row, c - entry.col, &mut self.report);
                        sheet.sheet.cells.set(pos, cell);
                    }
                    if merged {
                        sheet.sheet.merges.push(RangeRef::new(pos, CellRef::new(r + entry.height - 1, c + entry.width - 1)));
                    }
                }
            }
        }
        sheet.row = end;
        Ok(())
    }
}

fn push_text(out: &mut String, text: &str) -> Result<(), IoError> {
    if out.len().saturating_add(text.len()) > MAX_CELL_TEXT {
        return Err(IoError::TooLarge("ODS cell text exceeds 1 MiB".into()));
    }
    out.push_str(text);
    Ok(())
}

#[cfg(test)]
mod native_tests {
    use super::*;

    #[test]
    fn strict_manifest_checks_aliases_and_rejects_doctypes() {
        let body = r#"<m:manifest xmlns:m="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><m:file-entry/></m:manifest>"#;
        assert!(check_manifest(body.as_bytes()).is_ok());
        assert!(check_manifest(format!("<!DOCTYPE manifest>{body}").as_bytes()).is_err());
        let encrypted = body.replace("file-entry", "encryption-data");
        assert!(matches!(check_manifest(encrypted.as_bytes()), Err(IoError::Format(_))));
        assert!(check_manifest(body.replace("file-entry", "file-entry k='&unknown;'").as_bytes()).is_err());
    }
}
