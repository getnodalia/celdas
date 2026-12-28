//! Keep formula import separate from the cached-value reader. Resolve the
//! expression namespace while the XML prefix bindings are still in scope.

use std::sync::Arc;

use celdas_model::{Cell, Formula};
use nodalia_sheet::formula::{RefKind, ods_references, ods_to_a1};
use nodalia_xml::Scope;

use crate::ReadReport;

const FALLBACK: &str = "Some ODS formulas could not be restored. Their saved results remain constants and will not recalculate.";
const LIMIT: &str = "The ODS formula import limit was reached. Additional formulas keep only their saved results.";

/// Unrecognized formula dialects still count as formulas when interpreting the
/// cache. Represent them with an empty marker so they cannot reach the parser.
pub(super) fn normalize(_: &str, key: &str, value: &str, scope: &Scope<'_>) -> Option<String> {
    if key != "table:formula" || value.len() > super::MAX_CELL_TEXT {
        return None;
    }
    let raw = value.trim();
    if raw.starts_with('=') {
        return Some(raw.to_owned());
    }
    if let Some((prefix, body)) = raw.split_once(":=")
        && !prefix.is_empty()
        && matches!(scope.uri(prefix), Some("urn:oasis:names:tc:opendocument:xmlns:of:1.2" | "http://openoffice.org/2004/calc"))
    {
        return Some(format!("={body}"));
    }
    Some(String::new())
}

/// Bound recalculation work as well as parser input. When only one end
/// moves, the largest span occurs at the first or the last copy on that axis.
/// Charge this upper bound for every copy before expanding the block.
fn reference_cost(source: &str, rows: u32, cols: u32) -> Option<u64> {
    fn span(a: u32, fixed_a: bool, b: u32, fixed_b: bool, count: u32) -> u64 {
        let shifted = |v: u32, fixed| u64::from(v) + if fixed { 0 } else { u64::from(count.saturating_sub(1)) };
        u64::from(a.abs_diff(b)).max(shifted(a, fixed_a).abs_diff(shifted(b, fixed_b))) + 1
    }
    let mut total = 0u64;
    for item in ods_references(source) {
        let area = match item.ok()? {
            RefKind::Cell(_) => 1,
            RefKind::Range(a, b) => {
                let height = span(a.row, a.row_abs, b.row, b.row_abs, rows);
                let width = span(a.col, a.col_abs, b.col, b.col_abs, cols);
                height.saturating_mul(width)
            }
            _ => return None,
        };
        total = total.saturating_add(area);
    }
    Some(total.saturating_mul(u64::from(rows) * u64::from(cols)))
}

pub(super) struct ImportMode {
    live: bool,
    cells: u64,
    bytes: u64,
    references: u64,
}

impl ImportMode {
    pub(super) fn new(live: bool) -> Self {
        Self { live, cells: 50_000, bytes: 4 * 1024 * 1024, references: 4_000_000 }
    }

    /// Charge all repeats before retaining the expression. A single block
    /// either receives the full allowance or stays cached.
    pub(super) fn reserve(&mut self, source: Option<String>, (rows, cols): (u32, u32), unsupported: bool, report: &mut ReadReport) -> Option<String> {
        let source = source?;
        if !self.live {
            return None;
        }
        if unsupported || source.is_empty() || source.len() > 8192 {
            report.warn(FALLBACK);
            return None;
        }
        let Some(cost) = reference_cost(&source, rows, cols) else {
            report.warn(FALLBACK);
            return None;
        };
        let copies = u64::from(rows) * u64::from(cols);
        let bytes = copies.saturating_mul(source.len() as u64);
        if copies > self.cells || bytes > self.bytes || cost > self.references {
            report.warn(LIMIT);
            return None;
        }
        self.cells -= copies;
        self.bytes -= bytes;
        self.references -= cost;
        Some(source)
    }
}

/// Keep the saved scalar, format and other cell metadata even when translation fails.
pub(super) fn restore(cached: &Cell, expression: Option<&str>, row: u32, col: u32, report: &mut ReadReport) -> Cell {
    let mut cell = cached.clone();
    if let Some(raw) = expression {
        let formula = ods_to_a1(raw, row, col).map(|a1| Formula::new(&a1)).filter(|f| f.expr.is_some());
        if let Some(parsed) = formula {
            cell.formula = Some(Arc::new(parsed));
        } else {
            report.warn(FALLBACK);
        }
    }
    cell
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_budget_is_charged_before_parsing() {
        let mut mode = ImportMode::new(true);
        let mut report = ReadReport::default();
        assert!(mode.reserve(Some("=1".into()), (50_001, 1), false, &mut report).is_none());
        assert!(mode.reserve(Some("=1".into()), (50_000, 1), false, &mut report).is_some());
        assert!(mode.reserve(Some("=1".into()), (1, 1), false, &mut report).is_none());
        assert!(report.warnings.iter().any(|w| w == LIMIT));
    }

    #[test]
    fn charge_repeated_ranges_before_expansion() {
        assert_eq!(reference_cost("=SUM([.A$1:.B1])", 10, 3), Some(600));
        assert_eq!(reference_cost("=SUM([.$B4:.A$1])", 2, 6), Some(300));
        assert_eq!(reference_cost("=SUM([.A1:.B3];[.C1])", 2, 6), Some(84));
        assert_eq!(reference_cost(r#"="[.A1:.XFD1048576]""#, 2, 3), Some(0));
        let mut mode = ImportMode::new(true);
        let mut report = ReadReport::default();
        let huge = "=SUM([.A1:.XFD1048576])";
        assert!(mode.reserve(Some(huge.into()), (1, 1), false, &mut report).is_none());
        let range = "=SUM([.A1:.A1000])";
        assert!(mode.reserve(Some(range.into()), (4000, 1), false, &mut report).is_some());
        assert!(mode.reserve(Some("=[.A1]".into()), (1, 1), false, &mut report).is_none());
        assert!(mode.reserve(Some("=2+2".into()), (1, 1), false, &mut report).is_some());
    }
}
