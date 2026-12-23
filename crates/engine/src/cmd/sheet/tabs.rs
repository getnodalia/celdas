use celdas_model::Workbook;

use super::{Arc, CellRef, Ctx, EngineError, Json, Result, Session, Sheet, Visibility, bad, bool_param, edit, json, ok, str_param, target_sheet};

pub(super) fn insert_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let name = match str_param(p, "name") {
        Some(n) => n.to_string(),
        None => s.doc()?.wb.next_sheet_name(),
    };
    s.doc()?.wb.check_sheet_name(&name, None).map_err(EngineError::Other)?;
    let d = s.doc_mut()?;
    let before = p.get("before").and_then(Json::as_u64).map(|v| v as usize);
    let idx = edit_doc(d, |cx| {
        // Excel inserts before the active sheet; the "+" button appends after it.
        let at = before.unwrap_or(cx.wb.active_sheet() + 1).min(cx.wb.sheets.len());
        cx.wb.sheets.insert(at, Arc::new(Sheet::new(name.clone())));
        // Names scoped to later sheets shift.
        for n in cx.wb.names.iter_mut() {
            if let Some(sc) = n.scope.as_mut()
                && *sc >= at
            {
                *sc += 1;
            }
        }
        cx.wb.set_active_sheet(at);
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        Ok(at)
    })?;
    d.sheet_selections.insert(idx.min(d.sheet_selections.len()), crate::Selection::default());
    Ok(json!({"index": idx, "name": name}))
}

fn edit_doc<R>(d: &mut crate::DocState, f: impl FnOnce(&mut Ctx) -> Result<R>) -> Result<R> {
    crate::cmd::commit(d, f)
}

pub(super) fn delete_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let d = s.doc()?;
    if d.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    if !d.wb.sheets.iter().enumerate().any(|(n, s)| n != i && s.visibility == Visibility::Visible) {
        return Err(EngineError::Other("A workbook must contain at least one visible worksheet.".into()));
    }
    let name = d.wb.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
    let order: Vec<String> = d.wb.sheets.iter().map(|s| s.name.clone()).collect();
    let d = s.doc_mut()?;
    edit_doc(d, |cx| {
        cx.wb.sheets.remove(i);
        for si in 0..cx.wb.sheets.len() {
            let keys: Vec<(CellRef, Arc<celdas_model::Formula>)> =
                cx.wb.sheets.get(si).map(|s| s.cells.iter().filter_map(|(c, x)| x.formula.clone().map(|f| (c, f))).collect()).unwrap_or_default();
            let Some(sh) = cx.wb.sheet_mut(si) else { continue };
            for (c, f) in keys {
                // Only formulas whose tree changes are rewritten; the others keep their text.
                let changed = f.with_expr(|e| Some(celdas_formula::adjust::delete_sheet(e.clone(), &name, &order)).filter(|ne| ne != e));
                if let Some(Some(ne)) = changed
                    && let Some(cell) = sh.cells.get_mut(c)
                {
                    cell.formula = Some(Arc::new(celdas_model::Formula::from_expr(ne)));
                }
            }
        }
        crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|_, e| celdas_formula::adjust::delete_sheet(e, &name, &order))?;
        // Chart series into the deleted sheet become #REF!, like formulas.
        crate::cmd::edit::rewrite_cell_links(&mut cx.wb, |_, e| celdas_formula::adjust::delete_sheet(e, &name, &order));
        cx.wb.names.retain(|n| n.scope != Some(i));
        for n in cx.wb.names.iter_mut() {
            if let Some(sc) = n.scope.as_mut()
                && *sc > i
            {
                *sc -= 1;
            }
            // Names referring to the sheet become #REF!.
            if let Ok(e) = celdas_formula::parse_name(&n.formula) {
                let ne = celdas_formula::adjust::delete_sheet(e.clone(), &name, &order);
                if ne != e {
                    n.formula = celdas_formula::print(&ne);
                }
            }
        }
        if cx.wb.active_sheet() >= cx.wb.sheets.len() || cx.wb.active_sheet() > i {
            cx.wb.set_active_sheet(cx.wb.active_sheet().saturating_sub(1).min(cx.wb.sheets.len().saturating_sub(1)));
        }
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        Ok(())
    })?;
    if i < d.sheet_selections.len() {
        d.sheet_selections.remove(i);
    }
    ok()
}

pub(super) fn rename_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let Some(name) = str_param(p, "name").map(|n| n.trim().to_string()) else { return Err(bad("sheet.rename", "missing `name`")) };
    s.doc()?.wb.check_sheet_name(&name, Some(i)).map_err(EngineError::Other)?;
    edit(s, |cx| {
        let old = cx.wb.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
        cx.sheet_mut(i)?.name = name.clone();
        for si in 0..cx.wb.sheets.len() {
            let keys: Vec<(CellRef, Arc<celdas_model::Formula>)> =
                cx.wb.sheets.get(si).map(|s| s.cells.iter().filter_map(|(c, x)| x.formula.clone().map(|f| (c, f))).collect()).unwrap_or_default();
            let Some(sh) = cx.wb.sheet_mut(si) else { continue };
            for (c, f) in keys {
                // Compares trees, so unchanged formulas are not printed; they keep their text.
                let changed = f.with_expr(|e| Some(celdas_formula::adjust::rename_sheet(e.clone(), &old, &name)).filter(|ne| ne != e));
                if let Some(Some(ne)) = changed
                    && let Some(cell) = sh.cells.get_mut(c)
                {
                    cell.formula = Some(Arc::new(celdas_model::Formula::from_expr(ne)));
                }
            }
            for ch in sh.charts.iter_mut() {
                // A PivotChart follows its PivotTable's sheet.
                if let Some((sheet, pivot)) = ch.pivot.as_deref().and_then(crate::pivot::parse_chart_link)
                    && sheet.eq_ignore_ascii_case(&old)
                {
                    ch.pivot = Some(crate::pivot::chart_link(&name, &pivot));
                }
            }
        }
        crate::cmd::edit::rewrite_cell_links(&mut cx.wb, |_, e| celdas_formula::adjust::rename_sheet(e, &old, &name));
        for n in cx.wb.names.iter_mut() {
            if let Ok(e) = celdas_formula::parse_name(&n.formula) {
                n.formula = celdas_formula::print(&celdas_formula::adjust::rename_sheet(e, &old, &name));
            }
        }
        crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|_, e| celdas_formula::adjust::rename_sheet(e, &old, &name))?;
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// `Name (2)`, or the next number that is free: the name is shortened so the suffix fits in
/// Excel's 31 characters.
fn copy_name(wb: &Workbook, base: &str) -> String {
    (2..)
        .map(|k| {
            let suffix = format!(" ({k})");
            let keep = 31usize.saturating_sub(suffix.chars().count());
            format!("{}{suffix}", base.chars().take(keep).collect::<String>().trim_end())
        })
        .find(|nm| wb.sheet_index(nm).is_none())
        .unwrap_or_else(|| base.to_string())
}

/// Gives the objects of a sheet that is about to join `wb` ids that nothing there has.
fn fresh_object_ids(wb: &Workbook, sh: &mut Sheet) -> Result<()> {
    // Object ids are unique across the workbook (selection and the `{kind, id}` commands
    // rely on it), so the copied objects get fresh ones (free ones, even when a file used
    // the largest id).
    let count = sh.charts.len() + sh.images.len() + sh.shapes.len() + sh.slicers.len() + sh.controls.len() + sh.tables.len();
    let ids = wb.free_object_ids(count);
    if ids.len() < count {
        return Err(bad("sheet.move", "no free object ids are left for the copied objects"));
    }
    let mut ids = ids.into_iter();
    let mut fresh = || ids.next().unwrap_or(u32::MAX);
    sh.charts.iter_mut().for_each(|o| o.id = fresh());
    sh.images.iter_mut().for_each(|o| o.id = fresh());
    sh.shapes.iter_mut().for_each(|o| o.id = fresh());
    sh.slicers.iter_mut().for_each(|o| o.id = fresh());
    sh.controls.iter_mut().for_each(|o| o.id = fresh());
    sh.tables.iter_mut().for_each(|o| o.id = fresh());
    Ok(())
}

fn table_name_taken(wb: &Workbook, name: &str) -> bool {
    wb.table(name).is_some() || wb.names.iter().any(|x| x.name.eq_ignore_ascii_case(name)) || CellRef::parse(name).is_some()
}

/// The name of a table's copy: the same word with the first number from 2 that is free.
fn table_copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let stem = if stem.is_empty() { "Table" } else { stem };
    (2u32..).map(|k| format!("{stem}{k}")).find(|n| !taken(n)).unwrap_or_else(|| format!("{stem}_copy"))
}

/// The only sheet of the workbook in `from`, with nothing left in it that reads another sheet, as a
/// sheet of the workbook in `s` at `at`, where it becomes the active one. Its name and its
/// tables' change if the workbook has them already; a name of the workbook that is taken becomes
/// the sheet's own, as in Excel.
pub(crate) fn adopt_sheet(s: &mut Session, from: &mut Session, at: usize) -> Result<()> {
    let into = s.doc()?.wb.clone();
    if into.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let wb = from.doc()?.wb.clone();
    let sh = wb.sheet(0).ok_or_else(|| bad("sheet.move", "no such sheet"))?;
    // Renamed where they are, so that everything that says their name follows.
    if into.sheet_index(&sh.name).is_some() {
        from.execute("sheet.rename", json!({"sheet": 0, "name": copy_name(&into, &sh.name)}))?;
    }
    for t in &sh.tables {
        if table_name_taken(&into, &t.name) {
            let name = table_copy_name(&t.name, |n| table_name_taken(&into, n) || table_name_taken(&wb, n));
            from.execute("table.rename", json!({"table": t.name, "name": name}))?;
        }
    }
    let wb = from.doc()?.wb.clone();
    let mut sh = wb.sheet(0).cloned().ok_or_else(|| bad("sheet.move", "no such sheet"))?;
    sh.uid = celdas_model::SheetUid::fresh();
    sh.file_id = 0;
    sh.code_name = None;
    sh.preserved = None; // kept file content (OLE objects, query tables…) stays with the original
    let names = names_that_travel(&wb, &sh);
    edit(s, |cx| {
        fresh_object_ids(&cx.wb, &mut sh)?;
        restyle(&wb, &mut cx.wb, &mut sh);
        let at = at.min(cx.wb.sheets.len());
        for sc in cx.wb.names.iter_mut().filter_map(|nm| nm.scope.as_mut()) {
            if *sc >= at {
                *sc += 1;
            }
        }
        for mut nm in names {
            let taken = cx.wb.names.iter().any(|x| x.scope.is_none() && x.name.eq_ignore_ascii_case(&nm.name)) || cx.wb.table(&nm.name).is_some();
            if nm.scope.is_some() || taken {
                nm.scope = Some(at);
            }
            cx.wb.names.push(nm);
        }
        for ph in &wb.phonetics {
            if !cx.wb.phonetics.iter().any(|x| x.text == ph.text) {
                cx.wb.phonetics.push(ph.clone());
            }
        }
        cx.wb.sheets.insert(at, Arc::new(sh));
        cx.wb.set_active_sheet(at);
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        cx.recalc_all = true;
        Ok(())
    })
}

/// The sheet's styles, found or added in the workbook it goes to.
fn restyle(from: &Workbook, to: &mut Workbook, sh: &mut Sheet) {
    let mut known: std::collections::HashMap<celdas_model::StyleId, celdas_model::StyleId> = std::collections::HashMap::new();
    let mut find = |id: celdas_model::StyleId| *known.entry(id).or_insert_with(|| to.styles.intern(from.styles.get(id).clone()));
    let cells: Vec<CellRef> = sh.cells.iter().map(|(at, _)| at).collect();
    for at in cells {
        if let Some(cell) = sh.cells.get_mut(at) {
            cell.style = find(cell.style);
        }
    }
    for id in sh.cols.values_mut().chain(sh.rows.values_mut()).filter_map(|line| line.style.as_mut()) {
        *id = find(*id);
    }
}

fn note_names(e: celdas_formula::Expr, into: &mut std::collections::HashSet<String>) {
    e.map(&mut |x| {
        if let celdas_formula::Expr::Name(n) = &x {
            into.insert(n.to_lowercase());
        }
        x
    });
}

/// The names that go with a sheet to another workbook: its own, those that point at it and those
/// its formulas use.
fn names_that_travel(wb: &Workbook, sh: &Sheet) -> Vec<celdas_model::DefinedName> {
    let mut used: std::collections::HashSet<String> = std::collections::HashSet::new();
    for f in sh.cells.iter().filter_map(|(_, c)| c.formula.as_ref()) {
        if let Some(e) = f.expr() {
            note_names(e, &mut used);
        }
    }
    let quoted = format!("'{}'!", sh.name.replace('\'', "''"));
    let plain = format!("{}!", sh.name);
    let points = |n: &celdas_model::DefinedName| n.formula.contains(&quoted) || n.formula.contains(&plain);
    // A name may be made of others.
    for _ in 0..8 {
        let more: Vec<_> =
            wb.names.iter().filter(|n| used.contains(&n.name.to_lowercase())).filter_map(|n| celdas_formula::parse_name(&n.formula).ok()).collect();
        let before = used.len();
        for e in more {
            note_names(e, &mut used);
        }
        if used.len() == before {
            break;
        }
    }
    wb.names.iter().filter(|n| n.scope.is_some() || points(n) || used.contains(&n.name.to_lowercase())).cloned().collect()
}

pub(super) fn move_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let copy = bool_param(p, "copy").unwrap_or(false);
    let to = p.get("to").and_then(Json::as_u64).map(|v| v as usize).ok_or_else(|| bad("sheet.move", "missing `to`"))?;
    edit(s, |cx| {
        let n = cx.wb.sheets.len();
        let Some(src) = cx.wb.sheets.get(i).cloned() else { return Err(bad("sheet.move", "no such sheet")) };
        if copy {
            let mut sh = (*src).clone();
            // The copy is a sheet of its own, not the one it was copied from.
            sh.uid = celdas_model::SheetUid::fresh();
            // The code behind the original stays with it; a project gives the copy its own.
            sh.code_name = None;
            let base = sh.name.clone();
            sh.name = copy_name(&cx.wb, &base);
            sh.preserved = None; // kept file content (form controls, OLE objects…) stays with the original
            fresh_object_ids(&cx.wb, &mut sh)?;
            // The copied tables get names of their own, and what the copy says about them follows.
            let mut given: Vec<(String, String)> = Vec::new();
            for t in &sh.tables {
                let name = table_copy_name(&t.name, |n| table_name_taken(&cx.wb, n) || given.iter().any(|(_, x)| x.eq_ignore_ascii_case(n)));
                given.push((t.name.clone(), name));
            }
            for (old, new) in &given {
                let shadowed = cx.wb.name(old, i).is_some();
                crate::cmd::insert::retarget_table(&mut sh, old, new, shadowed);
            }
            for t in &mut sh.tables {
                if let Some((_, new)) = given.iter().find(|(old, _)| *old == t.name) {
                    t.name = new.clone();
                }
            }
            for sl in &mut sh.slicers {
                if let Some((_, new)) = given.iter().find(|(old, _)| old.eq_ignore_ascii_case(&sl.table)) {
                    sl.table = new.clone();
                }
            }
            let at = to.min(n);
            // The copy gets its own copies of the sheet's names, referring to the copy.
            let copies: Vec<celdas_model::DefinedName> = cx
                .wb
                .names
                .iter()
                .filter(|nm| nm.scope == Some(i))
                .map(|nm| {
                    let formula = celdas_formula::parse_name(&nm.formula)
                        .map(|e| celdas_formula::print(&celdas_formula::adjust::rename_sheet(e, &base, &sh.name)))
                        .unwrap_or_else(|_| nm.formula.clone());
                    celdas_model::DefinedName { scope: Some(at), formula, ..nm.clone() }
                })
                .collect();
            for nm in cx.wb.names.iter_mut() {
                if let Some(sc) = nm.scope.as_mut()
                    && *sc >= at
                {
                    *sc += 1;
                }
            }
            cx.wb.names.extend(copies);
            cx.wb.sheets.insert(at, Arc::new(sh));
            cx.wb.set_active_sheet(at);
        } else {
            let sh = cx.wb.sheets.remove(i);
            let at = to.min(n - 1);
            cx.wb.sheets.insert(at, sh);
            cx.wb.set_active_sheet(at);
            // Sheet-level names follow their sheet.
            for nm in cx.wb.names.iter_mut() {
                if let Some(sc) = nm.scope.as_mut() {
                    *sc = match *sc {
                        x if x == i => at,
                        x if i < x && x <= at => x - 1,
                        x if at <= x && x < i => x + 1,
                        x => x,
                    };
                }
            }
        }
        cx.structural = true;
        Ok(Json::Null)
    })
}

pub(super) fn tab_color(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let c = crate::cmd::format::color_param(p.get("color"));
    edit(s, |cx| {
        cx.sheet_mut(i)?.tab_color = c.filter(|c| *c != celdas_model::Color::Auto);
        Ok(Json::Null)
    })
}

pub(super) fn hide_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let to = if bool_param(p, "veryHidden").unwrap_or(false) { Visibility::VeryHidden } else { Visibility::Hidden };
    if !s.doc()?.wb.sheets.iter().enumerate().any(|(n, s)| n != i && s.visibility == Visibility::Visible) {
        return Err(EngineError::Other("A workbook must contain at least one visible worksheet.".into()));
    }
    edit(s, |cx| {
        cx.sheet_mut(i)?.visibility = to;
        if cx.wb.active_sheet() == i {
            cx.wb.set_active_sheet(cx.wb.sheets.iter().position(|s| s.visibility == Visibility::Visible).unwrap_or(0));
        }
        Ok(Json::Null)
    })
}

pub(super) fn unhide_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    if p.get("sheet").is_none() {
        let hidden: Vec<String> = s.doc()?.wb.sheets.iter().filter(|s| s.visibility != Visibility::Visible).map(|s| s.name.clone()).collect();
        if hidden.is_empty() {
            return Err(EngineError::Other("No sheets are hidden.".into()));
        }
        s.ui_requests.push(crate::UiRequest::Dialog("unhideSheet".into(), json!({"sheets": hidden})));
        return ok();
    }
    let activate = bool_param(p, "activate").unwrap_or(true);
    let i = target_sheet(s, p)?;
    edit(s, |cx| {
        cx.sheet_mut(i)?.visibility = Visibility::Visible;
        if activate {
            cx.wb.set_active_sheet(i);
        }
        Ok(Json::Null)
    })
}

pub(super) fn activate(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let d = s.doc_mut()?;
    d.wb_switch_sheet(i);
    Ok(json!({"sheet": i, "name": d.wb.active().map(|s| s.name.clone())}))
}

pub(super) fn step_sheet(s: &mut Session, dir: isize) -> Result<Json> {
    let d = s.doc()?;
    let mut i = d.wb.active_sheet();
    while let Some(next) = i.checked_add_signed(dir) {
        let Some(sheet) = d.wb.sheet(next) else { break };
        if sheet.visibility == Visibility::Visible {
            s.doc_mut()?.wb_switch_sheet(next);
            return ok();
        }
        i = next;
    }
    // No visible sheet in this direction: keep the current sheet and its selection.
    ok()
}
