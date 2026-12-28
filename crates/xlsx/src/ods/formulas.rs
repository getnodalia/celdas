//! Keep formula import separate from the cached-value reader. Resolve the
//! expression namespace while the XML prefix bindings are still in scope.

use std::sync::Arc;

use celdas_model::{Cell, Formula};
use nodalia_sheet::formula::OdsFormula;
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

/// An invariant expression can share its syntax tree, even when only one
/// axis is fixed. Each cell retains its own saved value and formatting.
pub(super) enum Expression {
    Shared(Arc<Formula>),
    Relative(OdsFormula),
}

fn parse_at(plan: &OdsFormula, row: u32, col: u32) -> Option<Arc<Formula>> {
    let a1 = plan.to_a1(row, col)?;
    let parsed = Formula::new(&a1);
    parsed.expr.is_some().then(|| Arc::new(parsed))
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
    pub(super) fn reserve(
        &mut self,
        source: Option<String>,
        (rows, cols): (u32, u32),
        unsupported: bool,
        report: &mut ReadReport,
    ) -> Option<Expression> {
        let source = source?;
        if !self.live {
            return None;
        }
        if unsupported || source.is_empty() || source.len() > 8192 {
            report.warn(FALLBACK);
            return None;
        }
        let copies = u64::from(rows) * u64::from(cols);
        let bytes = copies.saturating_mul(source.len() as u64);
        if copies > self.cells || bytes > self.bytes {
            report.warn(LIMIT);
            return None;
        }
        let Some(plan) = OdsFormula::parse(&source) else {
            report.warn(FALLBACK);
            return None;
        };
        let cost = plan.reference_cost(rows, cols);
        if cost > self.references {
            report.warn(LIMIT);
            return None;
        }
        self.cells -= copies;
        self.bytes -= bytes;
        self.references -= cost;
        if !plan.is_invariant(rows, cols) {
            return Some(Expression::Relative(plan));
        }
        let parsed = parse_at(&plan, 0, 0);
        if parsed.is_none() {
            report.warn(FALLBACK);
        }
        parsed.map(Expression::Shared)
    }
}

/// Keep the saved scalar, format and other cell metadata even when translation fails.
pub(super) fn restore(cached: &Cell, expression: Option<&Expression>, row: u32, col: u32, report: &mut ReadReport) -> Cell {
    let mut cell = cached.clone();
    if let Some(expr) = expression {
        let formula = match expr {
            Expression::Shared(parsed) => Some(Arc::clone(parsed)),
            Expression::Relative(plan) => parse_at(plan, row, col),
        };
        if let Some(parsed) = formula {
            cell.formula = Some(parsed);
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
    fn charge_growing_ranges_without_rejecting_blocks_that_fit() {
        let mut mode = ImportMode::new(true);
        let mut report = ReadReport::default();
        let range = "=SUM([.A$1:.A1])";
        assert!(mode.reserve(Some(range.into()), (3000, 1), false, &mut report).is_none());
        assert_eq!(mode.references, 4_000_000);
        assert!(mode.reserve(Some(range.into()), (2500, 1), false, &mut report).is_some());
        assert_eq!(mode.references, 4_000_000 - 3_126_250);
        assert_eq!(mode.cells, 47_500);
    }

    #[test]
    fn charge_repeated_ranges_before_expansion() {
        let reference_cost = |raw: &str, rows, cols| OdsFormula::parse(raw).map(|p| p.reference_cost(rows, cols));
        assert_eq!(reference_cost("=SUM([.A$1:.B1])", 10, 3), Some(330));
        assert_eq!(reference_cost("=SUM([.$B4:.A$1])", 2, 6), Some(153));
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
