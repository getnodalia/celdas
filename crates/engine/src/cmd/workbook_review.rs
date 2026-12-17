// SPDX-License-Identifier: MIT OR Apache-2.0
//! `review.workbook`: a check of how a workbook is built and how it looks, the way a careful
//! colleague would read it before it goes out. It reports what is wrong and what would fix it:
//! formulas that return errors, numbers that would show as `####`, text cut off by its
//! neighbour, a typed number sitting among formulas, numbers stored as text, a header row that
//! looks like the data, unreadable colours, charts without a title, and empty or default-named
//! sheets. Findings are grouped, so a column of twenty cells is one finding.
//!
//! The command only reads. The assistant runs it after it builds something (and a person can
//! run it from the command list); it is not a promise that nothing else is wrong.

use std::collections::BTreeMap;

use celdas_core::{CellRef, Value};
use celdas_model::{Color, Sheet};
use serde_json::{Value as Json, json};

use super::{CommandSpec, Result, Session, bad, cmd, has_doc};

/// Most findings one run reports.
const MAX_FINDINGS: usize = 60;
/// Most cells one run reads per sheet; a bigger sheet is checked by its top rows.
const MAX_CELLS: usize = 200_000;
/// Cells a grouped finding names before it says "and N more".
const NAMED: usize = 6;
/// Pixels one digit of the default font takes, and the padding a cell adds.
const DIGIT_PX: f32 = 7.0;
const PAD_PX: f32 = 6.0;
/// Rows after which a sheet with a header wants its panes frozen.
const TALL: u32 = 25;
/// Contrast below which text on a fill is hard to read (WCAG large-text minimum).
const MIN_CONTRAST: f32 = 3.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![cmd!(
        query "review.workbook",
        "Check Workbook",
        ["Review", "Accessibility"],
        None,
        "{sheet?: index (default: every sheet)} → {findings: [{sheet, at?, issue, fix}], total, clean}",
        has_doc,
        review
    )]
}

struct Finding {
    sheet: String,
    at: Option<String>,
    issue: String,
    fix: String,
}

#[derive(Default)]
struct Found(Vec<Finding>);

impl Found {
    fn add(&mut self, sheet: &str, at: Option<String>, issue: impl Into<String>, fix: impl Into<String>) {
        self.0.push(Finding { sheet: sheet.to_string(), at, issue: issue.into(), fix: fix.into() });
    }
}

/// The cells named in a finding: the first few, then how many more.
fn named(cells: &[CellRef]) -> String {
    let mut s: Vec<String> = cells.iter().take(NAMED).map(CellRef::a1).collect();
    if cells.len() > NAMED {
        s.push(format!("and {} more", cells.len() - NAMED));
    }
    s.join(", ")
}

fn luminance(rgb: [u8; 3]) -> f32 {
    let lin = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn review(s: &mut Session, p: &Json) -> Result<Json> {
    let d = s.doc()?;
    let only = p.get("sheet").and_then(Json::as_u64).and_then(|i| usize::try_from(i).ok());
    if let Some(o) = only
        && o >= d.wb.sheets.len()
    {
        return Err(bad("review.workbook", format!("sheet {o} does not exist: the workbook has {} sheets (0-based)", d.wb.sheets.len())));
    }
    let mut found = Found::default();
    let many = d.wb.sheets.len() > 1;
    for (i, sh) in d.wb.sheets.iter().enumerate() {
        if only.is_some_and(|o| o != i) {
            continue;
        }
        check_sheet(&d.wb, sh, many, &mut found);
    }
    let total = found.0.len();
    let findings: Vec<Json> = found
        .0
        .iter()
        .take(MAX_FINDINGS)
        .map(|f| {
            let mut o = json!({"sheet": f.sheet, "issue": f.issue, "fix": f.fix});
            if let Some(at) = &f.at {
                o["at"] = json!(at);
            }
            o
        })
        .collect();
    Ok(json!({"findings": findings, "total": total, "sheets": d.wb.sheets.len(), "clean": total == 0}))
}

fn check_sheet(wb: &celdas_model::Workbook, sh: &Sheet, many: bool, out: &mut Found) {
    let name = sh.name.as_str();
    let objects = !sh.charts.is_empty() || !sh.images.is_empty() || !sh.shapes.is_empty() || !sh.pivots.is_empty();
    // Charts are checked whether or not the sheet has cells of its own: a chart-only sheet is real.
    check_charts(sh, out);
    let Some(used) = sh.used_range() else {
        if many && !objects {
            out.add(name, None, "the sheet is empty", "fill it or delete it (home.deleteSheet)");
        }
        return;
    };
    if sh.cells.len() > MAX_CELLS {
        out.add(
            name,
            None,
            format!("the sheet has {} cells and only the first {MAX_CELLS} were checked", sh.cells.len()),
            "check the rest by asking for a smaller range or splitting the data across sheets",
        );
    }
    if many && name.strip_prefix("Sheet").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit())) {
        out.add(name, None, "the sheet still has its default name", "give it a name that says what it holds (sheet.rename)");
    }

    let mut errors: Vec<(CellRef, String)> = vec![];
    let mut too_narrow: Vec<CellRef> = vec![];
    let mut cut_off: Vec<CellRef> = vec![];
    let mut as_text: BTreeMap<u32, Vec<CellRef>> = BTreeMap::new();
    let mut by_col: BTreeMap<u32, Vec<(u32, bool, bool)>> = BTreeMap::new(); // (row, formula, number)
    let mut long_decimals: BTreeMap<u32, Vec<CellRef>> = BTreeMap::new();
    let mut unreadable: Vec<CellRef> = vec![];

    for (at, cell) in sh.cells.iter().take(MAX_CELLS) {
        let value = sh.value(at);
        let style = wb.styles.get(sh.style_id(at));
        let is_formula = cell.formula.is_some();
        match &value {
            Value::Error(e) => {
                let text = cell.formula.as_ref().map_or_else(String::new, |f| format!("={}", f.text));
                errors.push((at, format!("{} ({})", e.as_str(), text)));
            }
            Value::Number(n) => {
                by_col.entry(at.col).or_default().push((at.row, is_formula, true));
                let shown = crate::display::cell_text(wb, sh, at);
                let width = sh.col_width(at.col);
                let scale = (style.font.size / 11.0).max(0.5);
                // A General number rounds to fit its column; only a fixed format shows ####.
                if style.num_fmt.0.as_ref() != "General"
                    && !shown.starts_with('#')
                    && shown.chars().count() as f32 * DIGIT_PX * scale + PAD_PX > width
                    && width > 0.0
                {
                    too_narrow.push(at);
                }
                let general = style.num_fmt.0.as_ref() == "General";
                if general && is_formula && (n.fract() * 1000.0).fract().abs() > 1e-9 && n.fract().abs() > 0.0 && shown.chars().count() > 8 {
                    long_decimals.entry(at.col).or_default().push(at);
                }
            }
            Value::Text(t) => {
                if t.trim().parse::<f64>().is_ok() && !t.trim().is_empty() && !is_formula {
                    as_text.entry(at.col).or_default().push(at);
                }
                let width = sh.col_width(at.col);
                let right = CellRef::new(at.row, at.col.saturating_add(1));
                let blocked = sh.value_ref(right).is_some_and(|v| !v.is_empty());
                let wrapped = style.align.wrap || style.align.shrink || sh.merge_at(at).is_some();
                if blocked
                    && !wrapped
                    && t.chars().count() as f32 * DIGIT_PX * (style.font.size / 11.0).max(0.5) * 0.9 + PAD_PX > width
                    && width > 0.0
                {
                    cut_off.push(at);
                }
            }
            _ => {}
        }
        if let (Some(bg), true) = (style.fill.fg.resolve(&wb.theme), style.fill.pattern != celdas_model::PatternType::None) {
            let fg = if style.font.color == Color::Auto { Some([0, 0, 0]) } else { style.font.color.resolve(&wb.theme) };
            if let Some(fg) = fg
                && !value.is_empty()
                && contrast(fg, bg) < MIN_CONTRAST
            {
                unreadable.push(at);
            }
        }
    }

    if !errors.is_empty() {
        let list: Vec<String> = errors.iter().take(NAMED).map(|(c, e)| format!("{}: {e}", c.a1())).collect();
        let more = if errors.len() > NAMED { format!(" and {} more", errors.len() - NAMED) } else { String::new() };
        out.add(name, None, format!("{} cell(s) show an error: {}{more}", errors.len(), list.join("; ")), "fix the formula or the cell it points at");
    }
    if !too_narrow.is_empty() {
        out.add(
            name,
            Some(named(&too_narrow)),
            "numbers are too wide for their column and show as ####",
            "widen the columns (home.autofitColumnWidth, or home.columnWidth)",
        );
    }
    if !cut_off.is_empty() {
        out.add(name, Some(named(&cut_off)), "text is cut off by the cell next to it", "widen the column, turn on wrap text, or shorten the text");
    }
    for (col, cells) in &as_text {
        if cells.len() >= 2 || by_col.get(col).is_some_and(|c| c.len() >= 2) {
            out.add(
                name,
                Some(named(cells)),
                "numbers are stored as text, so they do not add up or sort as numbers",
                "write them as numbers (no quotes) with write_range",
            );
        }
    }
    for cells in long_decimals.values() {
        if cells.len() >= 2 {
            out.add(
                name,
                Some(named(cells)),
                "results show a long tail of decimals",
                "give them a number format (format_range numberFormat: \"#,##0.00\", \"0%\", Currency…)",
            );
        }
    }
    if !unreadable.is_empty() {
        out.add(
            name,
            Some(named(&unreadable)),
            "text is hard to read on its fill",
            "use a light text colour on a dark fill, or a dark one on a light fill",
        );
    }
    // A typed number inside a run of formulas: a total that stopped following its data.
    for (col, cells) in &by_col {
        let formulas: Vec<u32> = cells.iter().filter(|c| c.1).map(|c| c.0).collect();
        if formulas.len() < 3 {
            continue;
        }
        let (lo, hi) = (formulas.iter().copied().min().unwrap_or(0), formulas.iter().copied().max().unwrap_or(0));
        let typed: Vec<CellRef> = cells.iter().filter(|c| !c.1 && c.0 > lo && c.0 < hi).map(|c| CellRef::new(c.0, *col)).collect();
        if !typed.is_empty() {
            out.add(
                name,
                Some(named(&typed)),
                "a typed number sits among formulas",
                "replace it with the formula its neighbours use, so it follows the data",
            );
        }
    }

    // The header row: the first row of text over rows with numbers, looking like the data.
    let first = used.start.row;
    let in_table = sh.table_at(CellRef::new(first, used.start.col)).is_some();
    if !in_table && used.end.row >= first.saturating_add(2) {
        let header: Vec<CellRef> =
            (used.start.col..=used.end.col).map(|c| CellRef::new(first, c)).filter(|c| matches!(sh.value(*c), Value::Text(_))).collect();
        let below_numbers = (used.start.col..=used.end.col).any(|c| matches!(sh.value(CellRef::new(first + 1, c)), Value::Number(_)));
        if header.len() >= 2 && below_numbers {
            let plain = header.iter().all(|c| {
                let st = wb.styles.get(sh.style_id(*c));
                !st.font.bold && st.fill.pattern == celdas_model::PatternType::None
            });
            if plain {
                out.add(
                    name,
                    Some(format!("{}:{}", header[0].a1(), header[header.len() - 1].a1())),
                    "the header row looks like the data",
                    "make it bold with a fill (format_range) or turn the data into a table (create_table)",
                );
            }
        }
        if used.end.row >= TALL && sh.freeze.is_none() && sh.autofilter.is_none() && header.len() >= 2 {
            out.add(name, None, "a long list scrolls its header out of sight", "freeze the header row (view.freezeTopRow)");
        }
    }
}

fn check_charts(sh: &Sheet, out: &mut Found) {
    for chart in &sh.charts {
        if chart.title.as_deref().is_none_or(|t| t.trim().is_empty() || t.trim() == "Chart Title") {
            out.add(
                &sh.name,
                None,
                format!("chart {} has no title of its own", chart.id),
                "give it a title that says what it shows (chart.set title)",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s
    }

    fn findings(s: &mut Session) -> Vec<String> {
        let r = s.execute("review.workbook", json!({})).unwrap();
        r["findings"].as_array().unwrap().iter().map(|f| f["issue"].as_str().unwrap().to_string()).collect()
    }

    fn has(list: &[String], part: &str) -> bool {
        list.iter().any(|i| i.contains(part))
    }

    #[test]
    fn a_clean_workbook_has_no_findings() {
        let mut s = book();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Item", "Cost"], ["Rent", 1200], ["Food", 300], ["Total", "=SUM(B2:B3)"]]}))
            .unwrap();
        s.execute("home.bold", json!({"range": "A1:B1", "on": true})).unwrap();
        s.execute("home.fillColor", json!({"range": "A1:B1", "color": "#1F3A5F"})).unwrap();
        s.execute("home.fontColor", json!({"range": "A1:B1", "color": "#FFFFFF"})).unwrap();
        s.execute("home.columnWidth", json!({"cols": "A:B", "width": 120})).unwrap();
        let r = s.execute("review.workbook", json!({})).unwrap();
        assert_eq!(r["clean"], json!(true), "{r}");
    }

    #[test]
    fn a_sheet_that_does_not_exist_is_an_error_not_a_clean_bill() {
        let mut s = book();
        assert!(s.execute("review.workbook", json!({"sheet": 99})).is_err());
    }

    #[test]
    fn errors_are_reported_with_the_formula_that_made_them() {
        let mut s = book();
        s.execute("range.setValues", json!({"range": "A1", "values": [[1, 0, "=A1/B1"]]})).unwrap();
        let list = findings(&mut s);
        assert!(has(&list, "#DIV/0!") && has(&list, "C1"), "{list:?}");
    }

    #[test]
    fn a_plain_header_a_typed_total_and_numbers_as_text_are_found() {
        let mut s = book();
        s.execute(
            "range.setValues",
            json!({"range": "A1", "values": [["Item", "Cost", "Tax"], ["A", 10, "=B2*0.2"], ["B", 20, "=B3*0.2"], ["C", 30, 99], ["D", 40, "=B5*0.2"]]}),
        )
        .unwrap();
        s.execute("range.setValues", json!({"range": "E1", "values": [["x"]], "parse": false})).unwrap();
        s.execute("range.setValues", json!({"range": "F2", "values": [["12"], ["13"]], "parse": false})).unwrap();
        let list = findings(&mut s);
        assert!(has(&list, "header row looks like the data"), "{list:?}");
        assert!(has(&list, "typed number sits among formulas"), "{list:?}");
        assert!(has(&list, "stored as text"), "{list:?}");
    }

    #[test]
    fn a_number_wider_than_its_column_is_found_and_widening_it_clears_it() {
        let mut s = book();
        s.execute("range.setValues", json!({"range": "A1", "values": [[1234567890.5]]})).unwrap();
        s.execute("home.numberFormat", json!({"range": "A1", "format": "#,##0.00"})).unwrap();
        s.execute("home.columnWidth", json!({"cols": "A:A", "width": 30})).unwrap();
        assert!(has(&findings(&mut s), "####"));
        s.execute("home.columnWidth", json!({"cols": "A:A", "width": 140})).unwrap();
        assert!(!has(&findings(&mut s), "####"));
    }

    #[test]
    fn a_general_number_rounds_to_fit_so_it_is_not_reported_as_hashes() {
        let mut s = book();
        s.execute("range.setValues", json!({"range": "A1", "values": [[1234567890.5]]})).unwrap();
        s.execute("home.columnWidth", json!({"cols": "A:A", "width": 30})).unwrap();
        assert!(!has(&findings(&mut s), "####"));
    }

    #[test]
    fn a_chart_on_a_sheet_without_cells_is_still_checked() {
        let mut s = book();
        s.execute("range.setValues", json!({"range": "A1", "values": [["a", "b"], [1, 2], [3, 4]]})).unwrap();
        s.execute("insert.chart", json!({"range": "A1:B3", "type": "column"})).unwrap();
        s.execute("edit.clearAll", json!({"range": "A1:B3"})).unwrap();
        let list = findings(&mut s);
        assert!(has(&list, "no title of its own"), "{list:?}");
    }

    #[test]
    fn unreadable_text_on_a_fill_and_an_untitled_chart_are_found() {
        let mut s = book();
        s.execute("range.setValues", json!({"range": "A1", "values": [["a", "b"], [1, 2], [3, 4]]})).unwrap();
        s.execute("home.fillColor", json!({"range": "A1:B1", "color": "#1F3A5F"})).unwrap();
        s.execute("insert.chart", json!({"range": "A1:B3", "type": "column"})).unwrap();
        let list = findings(&mut s);
        assert!(has(&list, "hard to read"), "automatic black text on dark blue: {list:?}");
        assert!(has(&list, "no title of its own"), "{list:?}");
    }

    #[test]
    fn empty_and_default_named_sheets_are_found_only_in_a_workbook_of_several() {
        let mut s = book();
        assert!(findings(&mut s).is_empty(), "one empty sheet is a new workbook");
        s.execute("home.insertSheet", json!({"name": "Data"})).unwrap();
        let list = findings(&mut s);
        assert!(has(&list, "sheet is empty"), "{list:?}");
    }
}
