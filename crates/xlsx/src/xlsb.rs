//! Data-only XLSB import, implemented from Microsoft's public MS-XLSB specification:
//! <https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xlsb/acc8aa92-1f02-4167-99f5-84f9f676b95a>.
//! Formula caches become constants. Styles, macros and other workbook features are not run or imported.

mod parts;

use std::sync::Arc;

use celdas_core::{CellError, CellRef, DateSystem, RangeRef, Value};
use celdas_model::{Cell, Sheet, Visibility, Workbook};
use nodalia_sheet::xlsb::{self, Item, Reader};

use crate::{IoError, ReadReport};
use parts::Parts;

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
    let (mut parts, root) = Parts::open(bytes)?;
    let mut reader = Reader::default();
    let book = reader.workbook(&parts.read(&root)?).map_err(|e| part_error(&root, e))?;
    let mut wb = Workbook::new();
    wb.sheets.clear();
    let mut report = ReadReport::default();
    report.warn("XLSB data-only import: formulas become their saved results and will not recalculate. Formatting, charts, images, macros and other features are not imported; dates, currency and percentages may display as numbers. Save a new .xlsx file; XLSB saving is not supported.");
    wb.date_system = if book.date_1904 { DateSystem::D1904 } else { DateSystem::D1900 };
    let links = parts.links(&root)?;
    if let Some(table) = parts.table(&links)? {
        reader.shared_strings(&parts.read(table)?).map_err(|e| part_error(table, e))?;
    }
    let mut first_visible = None;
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
        let Some(target) = parts.sheet(&links, &id)? else {
            report.warn("XLSB non-worksheet sheets were skipped.");
            continue;
        };
        wb.check_sheet_name(&info.name, None).map_err(invalid)?;
        let data = parts.read(target)?;
        let mut sheet = worksheet(&data, info.name, &mut reader, &mut report).map_err(|e| part_error(target, e))?;
        sheet.visibility = visibility;
        if first_visible.is_none() && sheet.visibility == Visibility::Visible {
            first_visible = Some(wb.sheets.len());
        }
        wb.sheets.push(Arc::new(sheet));
    }
    if reader.skipped_extensions() {
        report.warn("Unsupported XLSB future-record and alternate-content blocks were skipped.");
    }
    if wb.sheets.is_empty() {
        return Err(invalid("no supported worksheets"));
    }
    wb.set_active_sheet(first_visible.unwrap_or(0));
    Ok((wb, report))
}

pub(crate) fn is_xlsb(bytes: &[u8]) -> bool {
    Parts::open(bytes).is_ok()
}
