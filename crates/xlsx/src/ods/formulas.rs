//! Keep formula import separate from the cached-value reader. Resolve the
//! expression namespace while the XML prefix bindings are still in scope.

use std::sync::Arc;

use celdas_model::{Cell, Formula};
use nodalia_sheet::formula::ods_to_a1;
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

pub(super) struct ImportMode {
    live: bool,
    cells: u64,
    bytes: u64,
}

impl ImportMode {
    pub(super) fn new(live: bool) -> Self {
        Self { live, cells: 50_000, bytes: 4 * 1024 * 1024 }
    }

    /// Charge all repeats before retaining the expression. A single block
    /// either receives the full allowance or stays cached.
    pub(super) fn reserve(&mut self, source: Option<String>, copies: u64, unsupported: bool, report: &mut ReadReport) -> Option<String> {
        let source = source?;
        if !self.live {
            return None;
        }
        if unsupported || source.is_empty() || source.len() > 8192 {
            report.warn(FALLBACK);
            return None;
        }
        let bytes = copies.saturating_mul(source.len() as u64);
        if copies > self.cells || bytes > self.bytes {
            report.warn(LIMIT);
            return None;
        }
        self.cells -= copies;
        self.bytes -= bytes;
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
        assert!(mode.reserve(Some("=1".into()), 50_001, false, &mut report).is_none());
        assert!(mode.reserve(Some("=1".into()), 50_000, false, &mut report).is_some());
        assert!(mode.reserve(Some("=1".into()), 1, false, &mut report).is_none());
        assert!(report.warnings.iter().any(|w| w == LIMIT));
    }
}
