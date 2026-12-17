// SPDX-License-Identifier: MIT OR Apache-2.0
//! The assistant's tools for making a sheet that is finished and well designed: `build_sheet`
//! writes a block of data, formats it with a palette (header, banding, totals, number formats,
//! widths, frozen header), adds conditional formats, charts and sparklines in one call;
//! `layout_sheet` handles the sheet itself; `run_commands` is a batch; `review_workbook` is the
//! check of how it came out.
//!
//! Everything here goes through the command registry, like a person on the ribbon would. One
//! tool call is one undo step, and a call that fails leaves the workbook as it was
//! (`CeldasHost::call`).

use celdas_engine::core::{CellRef, RangeRef, col_to_letters};
use nodalia_assistant::ToolSpec;
use serde_json::{Value, json};

use super::{CeldasHost, flag, forbidden, object, str_arg, text, tool};

/// Most rows and columns one `build_sheet` call writes.
const MAX_ROWS: usize = 2000;
const MAX_COLS: usize = 60;
/// Most items one list in a call takes (charts, conditional formats, commands).
const MAX_ITEMS: usize = 40;
/// Most commands one `run_commands` call runs.
const MAX_BATCH: usize = 60;
/// Findings the automatic check hands back in one message.
const REVIEW_LINES: usize = 14;
/// Height in pixels of a header row, and the rows a default chart covers.
const HEADER_HEIGHT: f64 = 26.0;
const CHART_ROWS: u32 = 16;
/// Pixels added to a fitted column, and the height of a data row in a built table.
const COLUMN_AIR: f64 = 16.0;
const DATA_ROW_HEIGHT: f64 = 22.0;

/// The colours of one look: the header, the text on it, the light band, the total row, the thin
/// lines and the series of a chart.
struct Palette {
    name: &'static str,
    header: &'static str,
    on_header: &'static str,
    band: &'static str,
    total: &'static str,
    line: &'static str,
    series: [&'static str; 6],
}

const PALETTES: [Palette; 6] = [
    Palette {
        name: "navy",
        header: "#1F3A5F",
        on_header: "#FFFFFF",
        band: "#EFF3F9",
        total: "#DCE5F2",
        line: "#D3DAE6",
        series: ["#2F6DB5", "#E08A2C", "#4FA37B", "#8A6BB8", "#C9514B", "#5FA8C9"],
    },
    Palette {
        name: "teal",
        header: "#0F5C5C",
        on_header: "#FFFFFF",
        band: "#EAF5F4",
        total: "#D3EAE7",
        line: "#CFE0DE",
        series: ["#188A8A", "#E3A02E", "#B65A4A", "#5C7CB8", "#7DA64F", "#8F6BAE"],
    },
    Palette {
        name: "graphite",
        header: "#2B2F36",
        on_header: "#FFFFFF",
        band: "#F2F3F5",
        total: "#E1E3E7",
        line: "#D5D8DD",
        series: ["#4B5563", "#D9822B", "#3B82A0", "#7C9A5E", "#B5546B", "#8D7AB5"],
    },
    Palette {
        name: "forest",
        header: "#2E5E3E",
        on_header: "#FFFFFF",
        band: "#EEF5EF",
        total: "#D8E8DC",
        line: "#D0DED4",
        series: ["#3F8A57", "#D9A02E", "#4C7FB0", "#B65E4A", "#8A6BB0", "#6FA8A0"],
    },
    Palette {
        name: "plum",
        header: "#5B2A63",
        on_header: "#FFFFFF",
        band: "#F5EEF6",
        total: "#E6D6E9",
        line: "#E0D4E3",
        series: ["#8A3F96", "#E08A2C", "#3F8AA6", "#5FA37B", "#C9514B", "#7C84C9"],
    },
    Palette {
        name: "sunset",
        header: "#A9432A",
        on_header: "#FFFFFF",
        band: "#FBF0EC",
        total: "#F3D9CF",
        line: "#EBD6CE",
        series: ["#D2603F", "#2F6DB5", "#E3A02E", "#4FA37B", "#8A6BB8", "#5C7A8F"],
    },
];

fn palette(input: &Value) -> Result<&'static Palette, String> {
    match input.get("theme").and_then(Value::as_str) {
        None => Ok(&PALETTES[0]),
        Some(name) => PALETTES
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| format!("theme `{name}` is not a look; choose one of {}", PALETTES.iter().map(|p| p.name).collect::<Vec<_>>().join(", "))),
    }
}

/// The number formats Celdas knows by name; anything else goes in as a format code.
const FORMAT_NAMES: [&str; 11] =
    ["General", "Number", "Currency", "Accounting", "Short Date", "Long Date", "Time", "Percentage", "Fraction", "Scientific", "Text"];

fn number_format(spec: &str) -> Value {
    if FORMAT_NAMES.contains(&spec) { json!({"format": spec}) } else { json!({"code": spec}) }
}

/// A row of the model's `rows` as cell values: numbers, booleans, null and text pass through.
fn cell_rows(input: &Value) -> Result<(Vec<Vec<Value>>, usize), String> {
    let rows = input.get("rows").and_then(Value::as_array).ok_or("`rows` must be an array of rows, each an array of cell values")?;
    if rows.is_empty() {
        return Err("`rows` is empty".into());
    }
    if rows.len() > MAX_ROWS {
        return Err(format!("`rows` has {} rows; one call writes at most {MAX_ROWS} (write the rest with write_range)", rows.len()));
    }
    let mut out = Vec::with_capacity(rows.len());
    let mut width = 0;
    for (i, row) in rows.iter().enumerate() {
        let cells = row.as_array().ok_or_else(|| format!("row {i} of `rows` is not an array"))?;
        width = width.max(cells.len());
        out.push(cells.clone());
    }
    if width == 0 || width > MAX_COLS {
        return Err(format!("`rows` must have between 1 and {MAX_COLS} columns, it has {width}"));
    }
    for row in &mut out {
        row.resize(width, Value::Null);
    }
    Ok((out, width))
}

fn is_number_like(v: &Value) -> bool {
    match v {
        Value::Number(_) => true,
        Value::String(s) => s.starts_with('=') || s.trim().trim_end_matches('%').replace(',', "").parse::<f64>().is_ok(),
        _ => false,
    }
}

fn up_to_20(list: Option<&Value>, what: &str) -> Result<Vec<Value>, String> {
    let Some(list) = list else { return Ok(vec![]) };
    let list = list.as_array().ok_or_else(|| format!("`{what}` must be an array"))?;
    if list.len() > MAX_ITEMS {
        return Err(format!("`{what}` has {} items; at most {MAX_ITEMS}", list.len()));
    }
    Ok(list.clone())
}

pub(super) fn tools() -> Vec<ToolSpec> {
    let themes = PALETTES.iter().map(|p| p.name).collect::<Vec<_>>().join(", ");
    vec![
        tool(
            "build_sheet",
            &format!(
                "Build a finished, designed block of data on a sheet in ONE call: writes `rows` (the first row is the header; text starting with = is a formula that names the REAL cells: a table starts at `at`, or three rows lower when there is a title and a subtitle, two when there is only a title, so count that before you write SUM(B5:B9)), then styles it as a professional report. A header row in the `theme` colour, light banding that survives sorting, thin lines, totals row, number formats per column, column widths fitted to the content, a frozen header, and optionally a title, conditional formats, charts and sparklines next to it. Looks: {themes}. Use this instead of write_range + format_range whenever you make or rebuild a table. It checks itself and answers with what it found; fix that and finish."
            ),
            object(
                json!({
                    "sheet": text("Sheet name. Created if it does not exist; the empty first sheet of a new workbook is renamed. Default: the active sheet"),
                    "at": text("Top-left cell of the table (or of the title), default \"A1\""),
                    "title": text("A title above the table (bold, large, in the theme colour)"),
                    "subtitle": text("A line of context under the title (units, period, source)"),
                    "rows": {"type": "array", "description": "Rows of cells, the header first. Numbers, booleans, null, text, or =formulas written in English with commas", "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}}},
                    "theme": {"type": "string", "enum": PALETTES.iter().map(|p| p.name).collect::<Vec<_>>(), "description": "The look (default navy)"},
                    "headerRows": {"type": "integer", "minimum": 0, "maximum": 3, "description": "How many leading rows are headers (default 1; 0 for none)"},
                    "totalRow": flag("The last row holds totals: bold, filled, with a rule above and a double rule below"),
                    "formats": {"type": "object", "description": "Number format by column letter or span, e.g. {\"C\":\"#,##0\", \"D:E\":\"0.0%\", \"F\":\"Short Date\", \"G\":\"Currency\"}. Dates and money and percentages always get one"},
                    "widths": {"type": "object", "description": "Column width in characters by letter or span, e.g. {\"A\":30,\"B:D\":14}. Columns not listed are fitted to their content"},
                    "font": text("Font family for the block (default: the workbook's)"),
                    "banding": flag("Light band on every second row (default true from 6 rows up)"),
                    "freezeHeader": flag("Freeze the rows above the data (default true from 12 rows up)"),
                    "gridlines": flag("Show the sheet's gridlines (default false: the lines of the table are enough)"),
                    "conditional": {"type": "array", "description": "Conditional formats: {range, rule} as home.conditionalFormat takes them, e.g. {\"range\":\"E2:E30\",\"rule\":{\"type\":\"dataBar\"}} or {\"type\":\"cellIs\",\"operator\":\"lessThan\",\"value\":0,\"preset\":\"lightRedFillDarkRedText\"}", "items": {"type": "object"}},
                    "charts": {"type": "array", "description": "Charts: {range, type, title, at?, width?, height?, legend?, dataLabels?, xTitle?, yTitle?, colors?}. `range` includes the header row and first column (series names and categories). Without `at` they stack to the right of the table", "items": {"type": "object"}},
                    "sparklines": {"type": "array", "description": "Sparklines: {range, location, type?: line|column|winLoss}", "items": {"type": "object"}},
                }),
                &["rows"],
            ),
            false,
        ),
        tool(
            "layout_sheet",
            "Shape the sheet itself in one call: column widths in characters, fit columns to their content, row heights in pixels, freeze panes, gridlines, tab colour, zoom, rename. Every key is optional.",
            object(
                json!({
                    "sheet": text("Sheet name (default: the active sheet)"),
                    "rename": text("A new name for the sheet"),
                    "widths": {"type": "object", "description": "Characters by letter or span, e.g. {\"A\":30,\"B:D\":14}"},
                    "autofit": {"type": "array", "items": {"type": "string"}, "description": "Spans to fit to their content, e.g. [\"A:F\"]"},
                    "rowHeights": {"type": "object", "description": "Pixels by row or span, e.g. {\"1\":30,\"2:20\":22}"},
                    "freeze": text("A cell: rows above it and columns left of it freeze (\"A2\" freezes the top row); \"none\" unfreezes"),
                    "gridlines": flag("Show gridlines"),
                    "tabColor": text("\"#RRGGBB\" or \"none\""),
                    "zoom": {"type": "integer", "minimum": 25, "maximum": 300},
                }),
                &[],
            ),
            false,
        ),
        tool(
            "add_sheet",
            "Add a sheet and make it the active one. Name it for what it holds.",
            object(json!({"name": text("Sheet name"), "tabColor": text("\"#RRGGBB\"")}), &["name"]),
            false,
        ),
        tool(
            "run_commands",
            "Run several Celdas commands in order as ONE undo step: [{command, params}]. If one fails, none of them applies. Use it for what the other tools do not cover (data validation, pivot tables, named ranges, merge, outline…).",
            object(
                json!({"commands": {"type": "array", "description": "The commands in order", "items": {"type": "object", "properties": {"command": {"type": "string"}, "params": {"type": "object"}}, "required": ["command"]}}}),
                &["commands"],
            ),
            false,
        ),
        tool(
            "review_workbook",
            "Check the workbook the way a careful colleague would before it goes out: formulas that return errors, numbers too wide for their column (####), text cut off, a typed number among formulas, numbers stored as text, a header that looks like the data, unreadable colours, charts without a title, empty or default-named sheets. Answers with what is wrong and how to fix it.",
            object(json!({"sheet": {"type": "integer", "description": "Only this sheet, by index from 0 (default: all)"}}), &[]),
            true,
        ),
    ]
}

/// A span of columns or rows as the commands take it: `"B"` is `"B:B"`.
fn span(key: &str) -> String {
    if key.contains(':') { key.to_string() } else { format!("{key}:{key}") }
}

/// The letters a span starts and ends at, as column numbers.
fn columns_of(spec: &str) -> Option<(u32, u32)> {
    let (a, b) = spec.split_once(':').unwrap_or((spec, spec));
    let col = |s: &str| CellRef::parse(&format!("{}1", s.trim())).map(|c| c.col);
    Some((col(a)?, col(b)?))
}

impl CeldasHost<'_> {
    /// Runs the commands in order, naming the one that failed.
    fn steps(&mut self, steps: Vec<(&str, Value)>) -> Result<(), String> {
        for (id, params) in steps {
            self.edit(id, params).map_err(|e| format!("{id}: {e}"))?;
        }
        Ok(())
    }

    /// Makes `name` the active sheet, creating it when there is none. The first sheet of a new
    /// workbook, empty and still called `Sheet1`, becomes the sheet asked for.
    fn go_to_sheet(&mut self, name: &str) -> Result<(), String> {
        let wb = &self.app.session.active().ok_or("no workbook is open")?.wb;
        // Sheet names compare without regard to case, as the workbook does.
        if let Some(existing) = wb.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(name)).map(|s| s.name.clone()) {
            return self.edit("sheet.activate", json!({"sheet": existing})).map(drop);
        }
        let blank =
            wb.sheets.len() == 1 && wb.sheets.first().is_some_and(|s| s.used_range().is_none() && s.charts.is_empty() && s.name.starts_with("Sheet"));
        if blank {
            self.edit("sheet.rename", json!({"name": name})).map(drop)
        } else {
            self.edit("home.insertSheet", json!({"name": name}))?;
            self.edit("sheet.activate", json!({"sheet": name})).map(drop)
        }
    }

    pub(super) fn build_sheet(&mut self, input: &Value) -> Result<Value, String> {
        let look = palette(input)?;
        let (rows, width) = cell_rows(input)?;
        let origin = match input.get("at").and_then(Value::as_str) {
            Some(a) => CellRef::parse(a).ok_or_else(|| format!("`at` must be a cell like \"B3\", not `{a}`"))?,
            None => CellRef::new(0, 0),
        };
        let title = input.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty());
        let subtitle = input.get("subtitle").and_then(Value::as_str).filter(|t| !t.trim().is_empty());
        let lead = u32::from(title.is_some()) + u32::from(subtitle.is_some());
        let top = origin.row + if lead > 0 { lead + 1 } else { 0 };
        let first_col = origin.col;
        let last_col = first_col + width as u32 - 1;
        let first_row = top;
        let last_row = top + rows.len() as u32 - 1;
        let table = RangeRef::new(CellRef::new(first_row, first_col), CellRef::new(last_row, last_col));
        let header_rows = input.get("headerRows").and_then(Value::as_u64).map_or(1, |n| n.min(3) as u32).min(rows.len() as u32);
        let total_row = input.get("totalRow").and_then(Value::as_bool).unwrap_or(false) && rows.len() as u32 > header_rows + 1;
        let data_first = first_row + header_rows;
        let data_last = if total_row { last_row - 1 } else { last_row };
        let sheet_name = input.get("sheet").and_then(Value::as_str);
        let columns = format!("{}:{}", col_to_letters(first_col), col_to_letters(last_col));

        if let Some(name) = sheet_name {
            self.go_to_sheet(name)?;
        }
        self.edit("range.setValues", json!({"range": CellRef::new(first_row, first_col).a1(), "values": rows}))
            .map_err(|e| format!("range.setValues: {e}"))?;
        self.keep_leading_zeros(&CellRef::new(first_row, first_col).a1(), &rows)?;

        let mut steps: Vec<(&str, Value)> = Vec::new();
        if let Some(font) = input.get("font").and_then(Value::as_str) {
            steps.push(("home.fontName", json!({"range": table.a1(), "name": font})));
        }
        // Number formats first: the column widths below are fitted to what they display.
        if let Some(formats) = input.get("formats").and_then(Value::as_object) {
            for (cols, code) in formats {
                let code = code.as_str().ok_or_else(|| format!("the format of `{cols}` must be text"))?;
                let (a, b) = columns_of(cols).ok_or_else(|| format!("`formats` key `{cols}` is not a column or a span like \"C\" or \"D:E\""))?;
                let range = RangeRef::new(CellRef::new(data_first, a), CellRef::new(last_row, b));
                let mut params = number_format(code);
                params["range"] = json!(range.a1());
                steps.push(("home.numberFormat", params));
            }
        }
        // The header: the colour, bold, and its text over its column (numbers on the right).
        if header_rows > 0 {
            let header = RangeRef::new(CellRef::new(first_row, first_col), CellRef::new(first_row + header_rows - 1, last_col));
            steps.push(("home.fillColor", json!({"range": header.a1(), "color": look.header})));
            steps.push(("home.fontColor", json!({"range": header.a1(), "color": look.on_header})));
            steps.push(("home.bold", json!({"range": header.a1(), "on": true})));
            steps.push(("home.alignMiddle", json!({"range": header.a1()})));
            steps.push(("home.wrapText", json!({"range": header.a1(), "on": true})));
            for c in 0..width {
                let numeric = rows[header_rows as usize..].iter().filter(|r| !r[c].is_null()).filter(|r| is_number_like(&r[c])).count();
                let filled = rows[header_rows as usize..].iter().filter(|r| !r[c].is_null()).count();
                let at =
                    RangeRef::new(CellRef::new(first_row, first_col + c as u32), CellRef::new(first_row + header_rows - 1, first_col + c as u32));
                if filled > 0 && numeric * 2 >= filled {
                    steps.push(("home.alignRight", json!({"range": at.a1()})));
                } else {
                    steps.push(("home.alignLeft", json!({"range": at.a1()})));
                }
            }
            steps.push(("home.rowHeight", json!({"rows": format!("{}:{}", first_row + 1, first_row + header_rows), "height": HEADER_HEIGHT})));
        }
        if data_last >= data_first {
            let data = RangeRef::new(CellRef::new(data_first, first_col), CellRef::new(last_row, last_col));
            steps.push(("home.alignMiddle", json!({"range": data.a1()})));
            steps.push(("home.rowHeight", json!({"rows": format!("{}:{}", data_first + 1, last_row + 1), "height": DATA_ROW_HEIGHT})));
            steps.push(("home.borders", json!({"range": data.a1(), "preset": "insideHorizontal", "style": "thin", "color": look.line})));
            steps.push(("home.borders", json!({"range": table.a1(), "preset": "bottom", "style": "thin", "color": look.header})));
        }
        if total_row {
            let total = RangeRef::new(CellRef::new(last_row, first_col), CellRef::new(last_row, last_col));
            steps.push(("home.bold", json!({"range": total.a1(), "on": true})));
            steps.push(("home.fillColor", json!({"range": total.a1(), "color": look.total})));
            steps.push(("home.borders", json!({"range": total.a1(), "preset": "topDoubleBottom"})));
        }
        self.steps(steps)?;

        // Banding follows the rows, so it stays right when the data is sorted or grows.
        let band = input.get("banding").and_then(Value::as_bool).unwrap_or(data_last >= data_first + 5);
        if band && data_last > data_first {
            let data = RangeRef::new(CellRef::new(data_first, first_col), CellRef::new(data_last, last_col));
            let formula = format!("=MOD(ROW()-{},2)=1", data_first + 1);
            self.edit(
                "home.conditionalFormat",
                json!({"range": data.a1(), "rule": {"type": "expression", "formula": formula, "style": {"fill": look.band}}}),
            )
            .map_err(|e| format!("banding: {e}"))?;
        }

        // Widths: asked for, else fitted to the content.
        let mut fitted: Vec<String> = Vec::new();
        let mut asked: Vec<(String, f64)> = Vec::new();
        if let Some(widths) = input.get("widths").and_then(Value::as_object) {
            for (cols, chars) in widths {
                let chars = chars.as_f64().ok_or_else(|| format!("the width of `{cols}` must be a number of characters"))?;
                asked.push((span(cols), chars.clamp(2.0, 120.0)));
            }
        }
        if asked.is_empty() {
            fitted.push(columns.clone());
        } else {
            let covered: Vec<(u32, u32)> = asked.iter().filter_map(|(s, _)| columns_of(s)).collect();
            for c in first_col..=last_col {
                if !covered.iter().any(|(a, b)| (*a..=*b).contains(&c)) {
                    fitted.push(format!("{0}:{0}", col_to_letters(c)));
                }
            }
        }
        for span in fitted {
            self.edit("home.autofitColumnWidth", json!({"cols": span})).map_err(|e| format!("home.autofitColumnWidth: {e}"))?;
            // A fitted column has no air: give each a little, so a number does not touch the
            // text of its neighbour.
            let Some((a, b)) = columns_of(&span) else { continue };
            for c in a..=b {
                let px = self.app.session.active().and_then(|d| d.wb.active()).map_or(0.0, |sh| f64::from(sh.col_width(c)));
                if px > 0.0 {
                    self.edit("home.columnWidth", json!({"cols": format!("{0}:{0}", col_to_letters(c)), "width": (px + COLUMN_AIR).round()}))
                        .map_err(|e| format!("home.columnWidth: {e}"))?;
                }
            }
        }
        for (cols, chars) in asked {
            self.edit("home.columnWidth", json!({"cols": cols, "chars": chars})).map_err(|e| format!("home.columnWidth: {e}"))?;
        }

        // The title is written last so that fitting the columns ignores its length.
        if let Some(t) = title {
            let at = CellRef::new(origin.row, first_col);
            self.edit("range.setValues", json!({"range": at.a1(), "values": [[t]], "parse": false}))?;
            self.steps(vec![
                ("home.bold", json!({"range": at.a1(), "on": true})),
                ("home.fontSize", json!({"range": at.a1(), "size": 18})),
                ("home.fontColor", json!({"range": at.a1(), "color": look.header})),
                ("home.rowHeight", json!({"rows": format!("{0}:{0}", origin.row + 1), "height": 34})),
                ("home.alignMiddle", json!({"range": at.a1()})),
            ])?;
        }
        if let Some(t) = subtitle {
            let at = CellRef::new(origin.row + u32::from(title.is_some()), first_col);
            self.edit("range.setValues", json!({"range": at.a1(), "values": [[t]], "parse": false}))?;
            self.steps(vec![
                ("home.italic", json!({"range": at.a1(), "on": true})),
                ("home.fontColor", json!({"range": at.a1(), "color": "#6B7280"})),
            ])?;
        }

        let freeze = input.get("freezeHeader").and_then(Value::as_bool).unwrap_or(header_rows > 0 && rows.len() >= 12);
        let mut steps: Vec<(&str, Value)> = Vec::new();
        if freeze && header_rows > 0 {
            steps.push(("view.freezePanes", json!({"cell": CellRef::new(first_row + header_rows, 0).a1()})));
        }
        steps.push(("view.gridlines", json!({"on": input.get("gridlines").and_then(Value::as_bool).unwrap_or(false)})));
        steps.push(("sheet.tabColor", json!({"color": look.header})));
        self.steps(steps)?;

        for item in up_to_20(input.get("conditional"), "conditional")? {
            let range = str_arg(&item, "range")?;
            let rule = item.get("rule").cloned().ok_or("a conditional format needs `rule`")?;
            self.edit("home.conditionalFormat", json!({"range": range, "rule": rule})).map_err(|e| format!("conditional format of {range}: {e}"))?;
        }
        let mut charts = Vec::new();
        let mut next_row = first_row;
        for item in up_to_20(input.get("charts"), "charts")?.iter() {
            charts.push(self.add_chart(item, look, next_row, CellRef::new(first_row, last_col + 2).col)?);
            // The next chart starts below this one, whatever height it was given.
            let rows = item
                .get("height")
                .and_then(Value::as_f64)
                .filter(|h| h.is_finite() && *h > 0.0)
                .map_or(CHART_ROWS, |h| (h / DATA_ROW_HEIGHT).ceil().min(200.0) as u32 + 1);
            next_row = next_row.saturating_add(rows);
        }
        for item in up_to_20(input.get("sparklines"), "sparklines")? {
            self.edit("insert.sparkline", super::pick(&item, &["range", "location", "type", "markers"])).map_err(|e| format!("sparkline: {e}"))?;
        }
        self.edit("selection.set", json!({"range": origin.a1()}))?;

        let sheet = self.app.session.active().and_then(|d| d.wb.active()).map(|s| s.name.clone()).unwrap_or_default();
        Ok(json!({
            "sheet": sheet,
            "table": table.a1(),
            "header": (header_rows > 0).then(|| RangeRef::new(CellRef::new(first_row, first_col), CellRef::new(first_row + header_rows - 1, last_col)).a1()),
            "dataRows": (data_last >= data_first).then(|| data_last - data_first + 1),
            "charts": charts,
            "theme": look.name,
            "check": self.review_json(),
        }))
    }

    /// One chart of `build_sheet`, in the look's colours, placed to the right of the table.
    fn add_chart(&mut self, item: &Value, look: &Palette, row: u32, col: u32) -> Result<Value, String> {
        let range = str_arg(item, "range")?;
        let at = match item.get("at").and_then(Value::as_str) {
            Some(a) => a.to_string(),
            None => CellRef::new(row, col).a1(),
        };
        let mut params = super::pick(item, &["range", "type", "subtype", "title", "width", "height"]);
        params["at"] = json!(at);
        let made = self.edit("insert.chart", params).map_err(|e| format!("chart of {range}: {e}"))?;
        let id = made.get("chart").cloned().unwrap_or(Value::Null);
        let mut set = super::pick(item, &["legend", "dataLabels", "xTitle", "yTitle", "gridlines"]);
        if let Some(o) = set.as_object_mut()
            && !o.is_empty()
        {
            o.insert("chart".into(), id.clone());
            self.edit("chart.set", set).map_err(|e| format!("chart.set: {e}"))?;
        }
        let colors = match item.get("colors") {
            Some(Value::Array(c)) => Value::Array(c.clone()),
            _ => json!(look.series),
        };
        self.edit("chart.changeColors", json!({"chart": id, "colors": colors})).map_err(|e| format!("chart.changeColors: {e}"))?;
        Ok(json!({"id": id, "at": at}))
    }

    pub(super) fn layout_sheet(&mut self, input: &Value) -> Result<Value, String> {
        if let Some(name) = input.get("sheet").and_then(Value::as_str) {
            self.go_to_sheet(name)?;
        }
        let mut steps: Vec<(&str, Value)> = Vec::new();
        if let Some(name) = input.get("rename").and_then(Value::as_str) {
            steps.push(("sheet.rename", json!({"name": name})));
        }
        if let Some(widths) = input.get("widths").and_then(Value::as_object) {
            for (cols, chars) in widths {
                let chars = chars.as_f64().ok_or_else(|| format!("the width of `{cols}` must be a number of characters"))?;
                steps.push(("home.columnWidth", json!({"cols": span(cols), "chars": chars.clamp(2.0, 120.0)})));
            }
        }
        if let Some(list) = input.get("autofit").and_then(Value::as_array) {
            for s in list.iter().filter_map(Value::as_str) {
                steps.push(("home.autofitColumnWidth", json!({"cols": span(s)})));
            }
        }
        if let Some(heights) = input.get("rowHeights").and_then(Value::as_object) {
            for (rows, px) in heights {
                let px = px.as_f64().ok_or_else(|| format!("the height of `{rows}` must be a number of pixels"))?;
                steps.push(("home.rowHeight", json!({"rows": span(rows), "height": px.clamp(4.0, 400.0)})));
            }
        }
        match input.get("freeze").and_then(Value::as_str) {
            Some("none") => steps.push(("view.unfreezePanes", json!({}))),
            Some(cell) => steps.push(("view.freezePanes", json!({"cell": cell}))),
            None => {}
        }
        if let Some(on) = input.get("gridlines").and_then(Value::as_bool) {
            steps.push(("view.gridlines", json!({"on": on})));
        }
        if let Some(color) = input.get("tabColor").and_then(Value::as_str) {
            steps.push(("sheet.tabColor", json!({"color": color})));
        }
        if let Some(percent) = input.get("zoom").and_then(Value::as_u64) {
            steps.push(("view.zoom", json!({"percent": percent.clamp(25, 300)})));
        }
        if steps.is_empty() {
            return Err("nothing to do: give at least one of rename, widths, autofit, rowHeights, freeze, gridlines, tabColor, zoom".into());
        }
        let n = steps.len();
        self.steps(steps)?;
        Ok(json!({"applied": n}))
    }

    pub(super) fn add_sheet(&mut self, input: &Value) -> Result<Value, String> {
        let name = str_arg(input, "name")?;
        self.edit("home.insertSheet", json!({"name": name}))?;
        self.edit("sheet.activate", json!({"sheet": name}))?;
        if let Some(color) = input.get("tabColor").and_then(Value::as_str) {
            self.edit("sheet.tabColor", json!({"color": color}))?;
        }
        Ok(json!({"sheet": name}))
    }

    pub(super) fn run_commands(&mut self, input: &Value) -> Result<Value, String> {
        let list = input.get("commands").and_then(Value::as_array).ok_or("`commands` must be an array of {command, params}")?;
        if list.is_empty() || list.len() > MAX_BATCH {
            return Err(format!("`commands` takes between 1 and {MAX_BATCH} commands, it has {}", list.len()));
        }
        let mut done = Vec::new();
        for (i, item) in list.iter().enumerate() {
            let command = str_arg(item, "command").map_err(|e| format!("commands[{i}]: {e}"))?;
            if forbidden(command) {
                return Err(format!(
                    "commands[{i}]: `{command}` is not available to the assistant: files, windows, printing and macros are the person's to handle"
                ));
            }
            let params = item.get("params").cloned().unwrap_or_else(|| json!({}));
            self.edit(command, params).map_err(|e| format!("commands[{i}] `{command}`: {e}"))?;
            done.push(command.to_string());
        }
        Ok(json!({"ran": done}))
    }

    /// The findings of the workbook check, as the tools answer with them.
    pub(super) fn review_json(&mut self) -> Value {
        self.run("review.workbook", json!({})).unwrap_or(Value::Null)
    }

    pub(super) fn review_workbook(&mut self, input: &Value) -> Result<Value, String> {
        self.run("review.workbook", super::pick(input, &["sheet"]))
    }

    /// The check of the whole workbook, worded for the model, once it thinks it is done.
    pub(super) fn review_message(&mut self) -> Option<String> {
        let found = self.run("review.workbook", json!({})).ok()?;
        let list = found.get("findings")?.as_array()?;
        if list.is_empty() {
            return None;
        }
        let mut lines: Vec<String> = list
            .iter()
            .take(REVIEW_LINES)
            .map(|f| {
                let sheet = f.get("sheet").and_then(Value::as_str).unwrap_or("");
                let at = f.get("at").and_then(Value::as_str).map(|a| format!(" {a}")).unwrap_or_default();
                let issue = f.get("issue").and_then(Value::as_str).unwrap_or("");
                let fix = f.get("fix").and_then(Value::as_str).unwrap_or("");
                format!("- {sheet}{at}: {issue}. {fix}.")
            })
            .collect();
        if list.len() > REVIEW_LINES {
            lines.push(format!("- … and {} more; run review_workbook for all of them.", list.len() - REVIEW_LINES));
        }
        Some(format!("Check of the workbook found {} problem(s):\n{}\nFix what matters, then finish.", list.len(), lines.join("\n")))
    }
}
