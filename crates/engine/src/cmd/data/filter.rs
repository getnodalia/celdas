use super::periods::{groups_param, in_groups, in_period, period_param};
use super::sort::sort_key;
use super::{
    AutoFilter, CellRef, EngineError, FilterCriterion, Json, Ordering, RangeRef, Result, Session, Sheet, Value, Workbook, bad, bool_param, col_param,
    current_region, data_target, edit, json, str_param, target_range, target_sheet,
};

// ---------------------------------------------------------------- filter

pub(super) fn toggle_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, r) = data_target(s, p, "data.filter")?;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    // The active cell belongs to the active sheet: on another sheet the table is the one at `range`.
    let at = if sheet == s.doc()?.wb.active_sheet() { s.doc()?.selection.active } else { r.start };
    let has = s.doc()?.wb.sheet(sheet).is_some_and(|sh| sh.autofilter.is_some());
    let in_table = s.doc()?.wb.sheet(sheet).and_then(|sh| sh.table_at(at).map(|t| t.name.clone()));
    if let Some(name) = in_table {
        return edit(s, |cx| {
            let sh = cx.sheet_mut(sheet)?;
            if let Some(t) = sh.tables.iter_mut().find(|t| t.name == name) {
                t.filter_button = !t.filter_button;
                if !t.filter_button {
                    t.filter.clear();
                }
            }
            Ok(Json::Null)
        });
    }
    if has {
        return edit(s, |cx| {
            let sh = cx.sheet_mut(sheet)?;
            // Rows hidden by hand or by a collapsed group stay hidden.
            reveal_filtered(sh);
            sh.autofilter = None;
            cx.structural = true;
            Ok(json!({"filter": false}))
        });
    }
    install_filter(s, p)
}

/// Turn a sheet AutoFilter on over `p.range`, or over the data range of the selection.
fn install_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, mut r) = data_target(s, p, "data.filter")?;
    // A selected header row filters the data below it (#201).
    if p.get("range").is_none() && r.height() == 1 {
        let d = s.doc()?;
        let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
        let below = current_region(sh, r.start).end.row;
        if below > r.end.row {
            r = RangeRef::new(r.start, CellRef::new(below, r.end.col));
        }
    }
    edit(s, |cx| {
        cx.sheet_mut(sheet)?.autofilter = Some(AutoFilter { range: r, criteria: vec![] });
        Ok(json!({"filter": true, "range": r.a1()}))
    })
}

/// Shows the rows the sheet's filter hides, and only those.
fn reveal_filtered(sh: &mut Sheet) {
    let filtered: Vec<u32> = sh.rows.keys().copied().filter(|r| sh.is_row_filtered(*r)).collect();
    for r in filtered {
        if let Some(info) = sh.rows.get_mut(&r) {
            info.hidden = false;
        }
    }
}

/// Filters one column. With a `range` the sheet's filter doesn't touch, that range becomes the
/// filter first, all in one undo step.
pub(super) fn filter_by(s: &mut Session, p: &Json) -> Result<Json> {
    s.grouped("Filter Column", |s| filter_column(s, p))
}

fn filter_column(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    let Some(sh) = s.doc()?.wb.sheet(sheet) else { return Err(EngineError::NoDocument) };
    let wanted = p.get("range").map(|_| target_range(s, p)).transpose()?;
    let af = match &sh.autofilter {
        Some(a) if wanted.is_none_or(|r| r.intersects(&a.range)) => a.clone(),
        _ => {
            edit(s, |cx| {
                let sh = cx.sheet_mut(sheet)?;
                reveal_filtered(sh);
                sh.autofilter = None;
                cx.structural = true;
                Ok(Json::Null)
            })?;
            let target = match wanted {
                Some(r) => json!({"sheet": sheet, "range": r.a1()}),
                None => json!({"sheet": sheet}),
            };
            install_filter(s, &target)?;
            s.doc()?.wb.sheet(sheet).and_then(|sh| sh.autofilter.clone()).ok_or_else(|| EngineError::Other("no filter".into()))?
        }
    };
    let outside = || bad("data.filterBy", "column outside the filter range");
    let col = if let Some(n) = p.get("field").and_then(Json::as_u64) {
        let off = n.checked_sub(1).and_then(|n| u32::try_from(n).ok()).ok_or_else(outside)?;
        af.range.start.col.checked_add(off).ok_or_else(outside)?
    } else {
        match col_param(p.get("column"), af.range.start.col) {
            Some(c) => c,
            // A number too large to be a column is outside the filter range, not a missing parameter.
            None if p.get("column").is_some_and(|v| v.as_u64().is_some()) => return Err(outside()),
            None => return Err(bad("data.filterBy", "missing `column` or `field`")),
        }
    };
    if col < af.range.start.col || col > af.range.end.col {
        return Err(outside());
    }
    let off = col - af.range.start.col;
    let crit = if bool_param(p, "clear").unwrap_or(false) {
        None
    } else if let Some(period) = period_param(p)? {
        Some(FilterCriterion::Period(period))
    } else if let Some(c) = list_criterion(p)? {
        Some(c)
    } else if let Some(c) = p.get("custom") {
        let sys = s.doc()?.wb.date_system;
        let value = |key: &str| c.get(key).map(|v| crate::cmd::canonical_entry(&crate::cmd::edit::json_to_input(v), sys)).unwrap_or_default();
        let a = (c.get("op").and_then(Json::as_str).unwrap_or("=").to_string(), value("value"));
        let b = c.get("op2").and_then(Json::as_str).map(|o| (o.to_string(), value("value2")));
        Some(FilterCriterion::Custom { a, b, and: c.get("and").and_then(Json::as_bool).unwrap_or(true) })
    } else if let Some(t) = p.get("top") {
        Some(FilterCriterion::Top10 {
            bottom: t.get("bottom").and_then(Json::as_bool).unwrap_or(false),
            percent: t.get("percent").and_then(Json::as_bool).unwrap_or(false),
            count: t.get("count").and_then(Json::as_u64).unwrap_or(10) as u32,
        })
    } else if let Some(c) = crate::cmd::format::color_param(p.get("fillColor")) {
        Some(FilterCriterion::FillColor(c))
    } else if let Some(c) = crate::cmd::format::color_param(p.get("fontColor")) {
        Some(FilterCriterion::FontColor(c))
    } else if let Some(i) = p.get("icon") {
        let set = str_param(i, "set").ok_or_else(|| bad("data.filterBy", "`icon` needs `set`, such as \"3TrafficLights1\""))?;
        Some(FilterCriterion::Icon { set: set.to_string(), id: i.get("id").and_then(Json::as_u64).and_then(|n| u32::try_from(n).ok()) })
    } else {
        bool_param(p, "aboveAverage").map(FilterCriterion::AboveAverage)
    };
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        if let Some(a) = sh.autofilter.as_mut() {
            a.criteria.retain(|(o, _)| *o != off);
            if let Some(c) = crit.clone() {
                a.criteria.push((off, c));
            }
        }
        apply_filter(&mut cx.wb, sheet);
        cx.structural = true;
        Ok(Json::Null)
    })?;
    let hidden = s.doc()?.wb.sheet(sheet).map(|sh| sh.rows.values().filter(|r| r.hidden).count()).unwrap_or(0);
    Ok(json!({"hiddenRows": hidden}))
}

/// The criterion of a list of texts, of dates, or of both.
fn list_criterion(p: &Json) -> Result<Option<FilterCriterion>> {
    let values = p.get("values").and_then(Json::as_array).map(|l| l.iter().map(crate::cmd::edit::json_to_input).collect::<Vec<_>>());
    let blanks = bool_param(p, "blanks").unwrap_or(false);
    Ok(match (groups_param(p)?, values) {
        (Some(groups), values) => Some(FilterCriterion::Dates { groups, values: values.unwrap_or_default(), blanks }),
        (None, Some(values)) => Some(FilterCriterion::Values { values, blanks }),
        (None, None) => None,
    })
}

/// Does a value pass a custom comparison (`>`, `=*abc*`, `<>x`…)?
fn custom_ok(v: &Value, text: &str, op: &str, crit: &str) -> bool {
    let num = celdas_core::parse::parse_canonical_number(crit);
    let cmp = match (v.as_f64(), num) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        // A numeric ordering comparison only matches numbers; blanks and text never do.
        (None, Some(_)) if matches!(op, "<" | "<=" | ">" | ">=") => None,
        _ => Some(celdas_core::compare_text(text, crit)),
    };
    let wild = || crate::cmd::edit::wildcard(&text.to_lowercase(), &crit.to_lowercase());
    match op {
        "=" => {
            if crit.contains(['*', '?']) {
                wild()
            } else {
                cmp == Some(Ordering::Equal)
            }
        }
        "<>" => {
            if crit.contains(['*', '?']) {
                !wild()
            } else {
                cmp != Some(Ordering::Equal)
            }
        }
        ">" => cmp == Some(Ordering::Greater),
        "<" => cmp == Some(Ordering::Less),
        ">=" => matches!(cmp, Some(Ordering::Greater | Ordering::Equal)),
        "<=" => matches!(cmp, Some(Ordering::Less | Ordering::Equal)),
        "beginsWith" => text.to_lowercase().starts_with(&crit.to_lowercase()),
        "endsWith" => text.to_lowercase().ends_with(&crit.to_lowercase()),
        "contains" => text.to_lowercase().contains(&crit.to_lowercase()),
        "notContains" => !text.to_lowercase().contains(&crit.to_lowercase()),
        _ => true,
    }
}

/// The filter's "(Blanks)" group: truly empty cells and zero-length text such as a `=""` result.
fn filter_blank(v: &Value) -> bool {
    v.is_empty() || matches!(v, Value::Text(t) if t.is_empty())
}

/// Excel grows an AutoFilter range when a value is entered in the row right below it, in one of its columns (#2342).
/// A table's own filter is left to the table, and a row typed after a blank row does not count.
/// A formula counts before it is calculated: this runs inside the edit, ahead of the recalc.
pub(crate) fn grow_autofilter(sh: &mut Sheet, at: CellRef) {
    // The AutoFilter checks come first: they are cheap, and most sheets have none.
    let Some(af) = sh.autofilter.as_ref() else { return };
    let r = af.range;
    if r.end.row.checked_add(1) != Some(at.row) || at.col < r.start.col || at.col > r.end.col || sh.tables.iter().any(|t| t.range == r) {
        return;
    }
    if !sh.cells.get(at).is_some_and(|c| !filter_blank(&c.value) || c.formula.is_some()) {
        return;
    }
    let grown = RangeRef::new(r.start, CellRef::new(at.row, r.end.col));
    if let Some(af) = sh.autofilter.as_mut() {
        af.range = grown;
    }
}

/// Whether two colours look the same: a theme colour matches the same colour given as RGB.
fn same_color(wb: &Workbook, a: celdas_model::Color, b: celdas_model::Color) -> bool {
    a == b || a.resolve(&wb.theme).is_some_and(|x| b.resolve(&wb.theme) == Some(x))
}

/// Whether the list of a filter has this cell's text.
fn listed(v: &Value, text: &str, values: &[String], blanks: bool) -> bool {
    if filter_blank(v) {
        blanks
    } else {
        values.iter().any(|x| x.eq_ignore_ascii_case(text) || x.eq_ignore_ascii_case(&v.display()) || x.eq_ignore_ascii_case(&v.canonical_text()))
    }
}

/// Hides rows of the autofilter range that fail any criterion.
pub(crate) fn apply_filter(wb: &mut Workbook, sheet: usize) {
    let Some(sh) = wb.sheet(sheet) else { return };
    let Some(af) = sh.autofilter.clone() else { return };
    // An imported range can name rows past the grid; none of those exist to hide.
    let r = RangeRef::new(af.range.start, CellRef::new(af.range.end.row.min(celdas_core::MAX_ROWS - 1), af.range.end.col));
    let mut hide = Vec::new();
    // Precompute per-criterion top10 threshold and average once, not per row.
    let mut col_stats: std::collections::HashMap<usize, (Option<f64>, f64)> = std::collections::HashMap::new();
    for (i, (off, c)) in af.criteria.iter().enumerate() {
        if matches!(c, FilterCriterion::Top10 { .. } | FilterCriterion::AboveAverage(_)) {
            let col = r.start.col + off;
            let mut nums: Vec<f64> = (r.start.row + 1..=r.end.row).filter_map(|row| sh.value(CellRef::new(row, col)).as_f64()).collect();
            let avg = if nums.is_empty() { 0.0 } else { nums.iter().sum::<f64>() / nums.len() as f64 };
            let thr = match c {
                FilterCriterion::Top10 { bottom, percent, count } => {
                    nums.sort_by(|a, b| if *bottom { a.partial_cmp(b) } else { b.partial_cmp(a) }.unwrap_or(Ordering::Equal));
                    let k = if *percent { ((nums.len() as f64) * (*count as f64) / 100.0).ceil() as usize } else { *count as usize };
                    let k = k.clamp(1, nums.len().max(1));
                    nums.get(k - 1).copied()
                }
                _ => None,
            };
            col_stats.insert(i, (thr, avg));
        }
    }
    let now = celdas_calc::now_serial();
    let mut icons = crate::cf::CfCache::new();
    for row in r.start.row + 1..=r.end.row {
        let mut visible = true;
        for (i, (off, crit)) in af.criteria.iter().enumerate() {
            let c = CellRef::new(row, r.start.col + off);
            let v = sh.value(c);
            let text = crate::display::cell_text(wb, sh, c);
            let ok = match crit {
                FilterCriterion::Values { values, blanks } => listed(&v, &text, values, *blanks),
                FilterCriterion::Dates { groups, values, blanks } => listed(&v, &text, values, *blanks) || in_groups(groups, &v, wb.date_system),
                FilterCriterion::Period(period) => in_period(period, &v, wb.date_system, now),
                FilterCriterion::Custom { a, b, and } => {
                    let x = custom_ok(&v, &text, &a.0, &a.1);
                    match b {
                        Some(b) => {
                            let y = custom_ok(&v, &text, &b.0, &b.1);
                            if *and { x && y } else { x || y }
                        }
                        None => x,
                    }
                }
                FilterCriterion::Top10 { bottom, .. } => match (v.as_f64(), col_stats.get(&i)) {
                    (Some(n), Some((thr, _))) => {
                        let thr = thr.unwrap_or(n);
                        if *bottom { n <= thr } else { n >= thr }
                    }
                    _ => false,
                },
                FilterCriterion::AboveAverage(above) => match (v.as_f64(), col_stats.get(&i)) {
                    (Some(n), Some((_, avg))) => {
                        if *above {
                            n > *avg
                        } else {
                            n < *avg
                        }
                    }
                    _ => false,
                },
                FilterCriterion::FillColor(col) => same_color(wb, wb.styles.get(sh.style_id(c)).fill.fg, *col),
                FilterCriterion::FontColor(col) => same_color(wb, wb.styles.get(sh.style_id(c)).font.color, *col),
                FilterCriterion::Icon { set, id } => {
                    let shown = icons.look(wb, sheet, c).and_then(|l| l.icon);
                    match id {
                        Some(id) => shown.is_some_and(|(s, i)| s == *set && u32::try_from(i) == Ok(*id)),
                        None => shown.is_none(),
                    }
                }
            };
            if !ok {
                visible = false;
                break;
            }
        }
        hide.push((row, !visible));
    }
    let Some(shm) = wb.sheet_mut(sheet) else { return };
    for (row, h) in hide {
        if h {
            shm.rows.entry(row).or_default().hidden = true;
        } else if let Some(e) = shm.rows.get_mut(&row) {
            e.hidden = false;
        }
    }
}

pub(super) fn clear_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        if let Some(a) = sh.autofilter.as_mut() {
            a.criteria.clear();
        }
        apply_filter(&mut cx.wb, sheet);
        cx.structural = true;
        Ok(Json::Null)
    })
}

pub(super) fn reapply(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = target_sheet(s, p)?;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    edit(s, |cx| {
        apply_filter(&mut cx.wb, sheet);
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// Whether most of what a filter column holds is dates, so that filtering by period makes sense.
pub fn filters_dates(wb: &Workbook, sheet: usize, col: u32) -> bool {
    mostly(wb, sheet, col, |v, format| v.as_f64().is_some() && crate::fill::is_date_format(format))
}

/// Whether most of what a filter column holds is numbers, which offers Number Filters rather than
/// Text Filters.
pub fn filters_numbers(wb: &Workbook, sheet: usize, col: u32) -> bool {
    mostly(wb, sheet, col, |v, _| v.as_f64().is_some())
}

/// Whether most of the filled cells of a filter column pass `test`, given each value and number format.
fn mostly(wb: &Workbook, sheet: usize, col: u32, test: impl Fn(&Value, &str) -> bool) -> bool {
    let Some(sh) = wb.sheet(sheet) else { return false };
    let Some(af) = &sh.autofilter else { return false };
    // Enough to know: the menu asks on every frame.
    let rows = af.range.start.row.saturating_add(1)..=af.range.end.row.min(af.range.start.row.saturating_add(200));
    let (mut hits, mut filled) = (0_u32, 0_u32);
    for c in rows.map(|row| CellRef::new(row, col)) {
        let v = sh.value(c);
        if !filter_blank(&v) {
            filled += 1;
            hits += u32::from(test(&v, wb.styles.get(sh.style_id(c)).num_fmt.as_str()));
        }
    }
    hits > filled / 2
}

/// A day in the tree of dates of a filter column, and whether the filter shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterDay {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub on: bool,
}

/// What the dropdown of a column of dates lists: its days, oldest first, and apart from them the
/// values that are not dates, as [`filter_values`] gives them.
pub fn filter_date_list(wb: &Workbook, sheet: usize, col: u32) -> (Vec<FilterDay>, Vec<(String, bool)>) {
    let none = (Vec::new(), Vec::new());
    let Some(sh) = wb.sheet(sheet) else { return none };
    let Some(af) = &sh.autofilter else { return none };
    let off = col.saturating_sub(af.range.start.col);
    let selected: Option<&FilterCriterion> = af.criteria.iter().find(|(o, _)| *o == off).map(|(_, c)| c);
    let mut days = std::collections::BTreeMap::new();
    let mut others = std::collections::BTreeSet::new();
    for row in af.range.start.row + 1..=af.range.end.row.min(af.range.start.row + 1_000_000) {
        let c = CellRef::new(row, col);
        let v = sh.value(c);
        let date = v
            .as_f64()
            .filter(|_| crate::fill::is_date_format(wb.styles.get(sh.style_id(c)).num_fmt.as_str()))
            .and_then(|n| celdas_core::date::datetime_from_serial(wb.date_system, n))
            .and_then(|d| u32::try_from(d.year).ok().filter(|y| *y >= 1900).map(|y| (y, d.month, d.day)));
        let shown = |text: &str| match selected {
            Some(FilterCriterion::Values { values, blanks }) => listed(&v, text, values, *blanks),
            Some(FilterCriterion::Dates { groups, values, blanks }) => listed(&v, text, values, *blanks) || in_groups(groups, &v, wb.date_system),
            _ => true,
        };
        match date {
            // A day with several times is on if any of them is shown.
            Some(day) => {
                let on = days.entry(day).or_insert(false);
                *on = *on || shown(&crate::display::cell_text(wb, sh, c));
            }
            None => {
                others.insert(if filter_blank(&v) { "(Blanks)".to_string() } else { crate::display::cell_text(wb, sh, c) });
            }
        }
    }
    let values = filter_values(wb, sheet, col).into_iter().filter(|(t, _)| others.contains(t)).collect();
    (days.into_iter().map(|((year, month, day), on)| FilterDay { year, month, day, on }).collect(), values)
}

/// The checked days as the shortest list of `dates` of `data.filterBy`: a year or a month that is
/// whole is named alone. `days` must be in order.
pub fn date_groups(days: &[FilterDay]) -> Vec<String> {
    let mut groups = Vec::new();
    for year in days.chunk_by(|a, b| a.year == b.year) {
        if year.iter().all(|d| d.on) {
            groups.extend(year.first().map(|d| d.year.to_string()));
            continue;
        }
        for month in year.chunk_by(|a, b| a.month == b.month) {
            if month.iter().all(|d| d.on) {
                groups.extend(month.first().map(|d| format!("{}-{:02}", d.year, d.month)));
            } else {
                groups.extend(month.iter().filter(|d| d.on).map(|d| format!("{}-{:02}-{:02}", d.year, d.month, d.day)));
            }
        }
    }
    groups
}

/// Distinct display values of a filter column (for the dropdown list).
pub fn filter_values(wb: &Workbook, sheet: usize, col: u32) -> Vec<(String, bool)> {
    let Some(sh) = wb.sheet(sheet) else { return vec![] };
    let Some(af) = &sh.autofilter else { return vec![] };
    let off = col.saturating_sub(af.range.start.col);
    let selected: Option<&FilterCriterion> = af.criteria.iter().find(|(o, _)| *o == off).map(|(_, c)| c);
    let mut seen = std::collections::BTreeMap::new();
    for row in af.range.start.row + 1..=af.range.end.row.min(af.range.start.row + 1_000_000) {
        let c = CellRef::new(row, col);
        let v = sh.value(c);
        let blank = filter_blank(&v);
        let t = if blank { "(Blanks)".to_string() } else { crate::display::cell_text(wb, sh, c) };
        let on = match selected {
            Some(FilterCriterion::Values { values, blanks }) => {
                if blank {
                    *blanks
                } else {
                    values.iter().any(|x| x.eq_ignore_ascii_case(&t))
                }
            }
            Some(FilterCriterion::Dates { groups, values, blanks }) => listed(&v, &t, values, *blanks) || in_groups(groups, &v, wb.date_system),
            _ => true,
        };
        let key = if blank { sort_key(&Value::Empty) } else { sort_key(&v) };
        seen.entry((key, t)).or_insert(on);
    }
    let mut values: Vec<_> = seen.into_iter().collect();
    values.sort_by(|((a, ta), _), ((b, tb), _)| {
        a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then_with(|| celdas_core::compare_text(&a.2, &b.2)).then_with(|| ta.cmp(tb))
    });
    values.into_iter().map(|((_, t), on)| (t, on)).collect()
}
