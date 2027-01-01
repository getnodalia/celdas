// SPDX-License-Identifier: MIT OR Apache-2.0
//! A Microsoft session belongs to one open document. Keep Graph off the UI thread.
//! Never send an XLSX package or infer the expected value from a fresh read.
use crate::SheetApp;
use celdas_engine::{
    DocState,
    core::{CellRef, Value},
    model::{Sheet, Workbook},
};
use nodalia_cloud_ui::copies::excel::{self, Error, Grid, Workbook as Remote};
use serde_json::{Value as Json, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

// This module is compiled only for the native File tab. Keep the clock out of WASM.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::disallowed_methods)]
fn desktop_now() -> Instant {
    Instant::now()
}

const QUIET: Duration = Duration::from_millis(1300);
const REFRESH: Duration = Duration::from_secs(8);
const MAX_CHANGES: usize = 32;

struct Change {
    name: String,
    address: String,
    expected: Json,
    value: Json,
}

fn simple(sheet: &Sheet, c: CellRef) -> Option<Json> {
    if sheet.cell_pictures.contains_key(&c) || sheet.spill.contains_key(&c) || sheet.merge_at(c).is_some() {
        return None;
    }
    let Some(cell) = sheet.cells.get(c) else { return Some(Json::Null) };
    if cell.formula.is_some() || cell.py.is_some() {
        return None;
    }
    match &cell.value {
        Value::Text(s) => Some(json!(s.as_ref())),
        Value::Number(n) if n.is_finite() => Some(json!(*n)),
        Value::Bool(v) => Some(json!(*v)),
        Value::Empty => Some(Json::Null),
        _ => None,
    }
}

// Reconstruct the proposed document using only changes Graph can represent here.
// Never acknowledge a formatting, structure or formula edit as a value-only save.
fn changes(base: &Workbook, now: &Workbook) -> Result<Vec<Change>, Error> {
    let mut result = Vec::new();
    let mut check = base.clone();
    check.set_active_sheet(now.active_sheet());
    for (i, (before, after)) in base.sheets.iter().zip(&now.sheets).enumerate() {
        if Arc::ptr_eq(before, after) {
            continue;
        }
        if before.uid.get() != after.uid.get() || before.name != after.name {
            return Err(Error::Unsupported);
        }
        let sheet = check.sheet_mut(i).ok_or(Error::Unsupported)?;
        sheet.view_top_left = after.view_top_left;
        sheet.view_active = after.view_active;
        for c in before.cells.diff(&after.cells) {
            if let (Some(old), Some(new)) = (before.cells.get(c), after.cells.get(c))
                && old.formula.is_some()
                && old.formula == new.formula
                && old.style == new.style
                && old.py == new.py
            {
                // A dependent formula's cached result can change with its inputs.
                sheet.cells.set(c, new.clone());
                continue;
            }
            let expected = simple(before, c).ok_or(Error::Unsupported)?;
            let value = simple(after, c).ok_or(Error::Unsupported)?;
            if expected == value {
                continue;
            }
            if result.len() >= MAX_CHANGES || !Remote::accepts(&value) {
                return Err(Error::Value);
            }
            let cell = after.cells.get(c).ok_or(Error::Value)?;
            sheet.set_value(c, cell.value.clone());
            result.push(Change { name: after.name.clone(), address: c.a1(), expected, value });
        }
    }
    if check != *now {
        return Err(Error::Unsupported);
    }
    Ok(result)
}

fn decode(value: &Json) -> Option<Value> {
    match value {
        Json::Null => Some(Value::Empty),
        Json::Bool(v) => Some(Value::Bool(*v)),
        Json::Number(v) => v.as_f64().filter(|n| n.is_finite()).map(Value::Number),
        Json::String(v) => Some(Value::text(v.as_str())),
        _ => None,
    }
}

fn receive(doc: &mut DocState, starting: &Arc<Workbook>, index: usize, cells: impl Iterator<Item = (CellRef, Json)>) -> usize {
    if doc.is_dirty() || !Arc::ptr_eq(&doc.wb, starting) || doc.sheet_index() != index {
        return 0;
    }
    let Some(sheet) = doc.wb.sheet(index) else { return 0 };
    let mut updates = Vec::new();
    for (c, incoming) in cells {
        if let (Some(current), Some(new)) = (simple(sheet, c), decode(&incoming))
            && decode(&current).as_ref() != Some(&new)
        {
            updates.push((c, new));
        }
    }
    let count = updates.len();
    if count == 0 {
        return 0;
    }
    let mut wb = (*doc.wb).clone();
    let Some(sheet) = wb.sheet_mut(index) else { return 0 };
    for (c, value) in updates {
        sheet.set_value(c, value);
    }
    doc.calc.recalc_all(&mut wb);
    doc.wb = Arc::new(wb);
    doc.saved = doc.wb.clone();
    doc.revision = doc.revision.saturating_add(1);
    // Undo snapshots predate the external change. Restoring one could republish
    // somebody else's previous value without an intentional edit to that cell.
    doc.undo.clear();
    doc.redo.clear();
    count
}

enum Done {
    Saved(Arc<Workbook>),
    Area(Arc<Workbook>, usize, Grid),
    Failed(Error, usize, String),
}
struct Task {
    rx: mpsc::Receiver<Done>,
    stop: Arc<AtomicBool>,
    writing: bool,
}
impl Drop for Task {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
fn send(book: &Remote, base: &Workbook, now: Arc<Workbook>, stop: &AtomicBool) -> Done {
    let edits = match changes(base, &now) {
        Ok(v) => v,
        Err(e) => return Done::Failed(e, 0, String::new()),
    };
    let mut plan = Vec::with_capacity(edits.len());
    for edit in edits {
        let Some(i) = book.sheets().iter().position(|s| s.name() == edit.name) else {
            return Done::Failed(Error::Unsupported, 0, String::new());
        };
        plan.push((i, edit));
    }
    for (n, (i, edit)) in plan.into_iter().enumerate() {
        if stop.load(Ordering::Acquire) {
            return Done::Failed(Error::Cancelled, n, edit.address);
        }
        if let Err(e) = book.write_constant(i, &edit.address, &edit.expected, &edit.value) {
            return Done::Failed(e, n, format!("{}!{}", edit.name, edit.address));
        }
    }
    Done::Saved(now)
}

#[derive(Default)]
pub(crate) struct Bindings(BTreeMap<u64, Binding>);
struct Binding {
    book: Remote,
    base: Arc<Workbook>,
    revision: u64,
    changed: Instant,
    next: Instant,
    pending: Option<Task>,
    auto: bool,
    force: bool,
    blocked: bool,
    note: String,
}
impl Bindings {
    pub(super) fn bind(&mut self, doc: &DocState, book: Remote) {
        self.0.insert(
            doc.uid,
            Binding {
                book,
                base: doc.wb.clone(),
                revision: doc.revision,
                changed: desktop_now(),
                next: desktop_now(),
                pending: None,
                auto: true,
                force: false,
                blocked: false,
                note: String::new(),
            },
        );
    }
}
fn tr(es: bool, spanish: &'static str, english: &'static str) -> &'static str {
    if es { spanish } else { english }
}

impl Binding {
    fn start(&mut self, ctx: &egui::Context, writing: bool, work: impl FnOnce(Remote, Arc<AtomicBool>) -> Done + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.pending = Some(Task { rx, stop: stop.clone(), writing });
        let ctx = ctx.clone();
        let book = self.book.clone();
        let _ = std::thread::Builder::new().name("celdas-microsoft".into()).stack_size(celdas_engine::WORKER_STACK).spawn(move || {
            let _ = tx.send(work(book, stop));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, doc: &mut DocState, es: bool, ready: bool) {
        let Some(job) = self.pending.as_ref() else { return };
        let writing = job.writing;
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Done::Failed(Error::Unconfirmed, 0, String::new()),
        };
        self.pending = None;
        self.next = desktop_now() + REFRESH;
        match result {
            Done::Saved(snapshot) => {
                // The user may already be editing the next revision.
                doc.saved = snapshot.clone();
                self.base = snapshot;
                self.note = tr(es, "Guardado en Microsoft 365", "Saved to Microsoft 365").into();
            }
            Done::Area(initial, index, grid) => {
                if !ready || !Arc::ptr_eq(&self.base, &initial) {
                    return;
                }
                let cells = grid.rows().iter().flatten().filter_map(|cell| Some((CellRef::parse(cell.address())?, cell.constant()?)));
                let count = receive(doc, &initial, index, cells);
                if count > 0 {
                    self.base = doc.wb.clone();
                    self.note = format!("{} · {count}", tr(es, "Valores recibidos", "Values received"));
                } else if !doc.is_dirty() {
                    self.note = tr(es, "Zona consultada", "Area checked").into();
                }
            }
            Done::Failed(err, count, address) => {
                self.blocked = writing;
                if let Error::Busy(seconds) = err {
                    self.next = desktop_now() + Duration::from_secs(seconds.clamp(8, 3600));
                }
                let reason = match err {
                    Error::Unsupported | Error::Value if writing => tr(
                        es,
                        "Solo valores sencillos, hasta 32 por vez. Guarda una copia para conservar los demás cambios.",
                        "Simple values only, up to 32 at a time. Save a copy to keep other edits.",
                    ),
                    _ => excel::message(err, es),
                };
                self.note = if writing {
                    format!("{} · {count} · {address} {reason}", tr(es, "En pausa. Celdas confirmadas", "Paused. Cells confirmed"))
                } else {
                    reason.into()
                };
            }
        }
    }
}

pub(crate) fn request(app: &mut SheetApp) -> bool {
    let Some(doc) = app.session.active().filter(|d| d.path.is_none()) else {
        return false;
    };
    let Some(b) = app.microsoft.0.get_mut(&doc.uid) else {
        return false;
    };
    if b.blocked {
        app.toast = Some((b.note.clone(), crate::now_ms()));
    } else {
        b.force = true;
    }
    true
}

pub(super) fn tick(app: &mut SheetApp, ctx: &egui::Context) {
    app.microsoft.0.retain(|id, _| app.session.documents().iter().any(|d| d.uid == *id && d.path.is_none()));
    let Some(id) = app.session.active().map(|d| d.uid).filter(|id| app.microsoft.0.contains_key(id)) else {
        return;
    };
    let free = app.dialog.is_none() && app.message.is_none() && app.ide.is_none() && app.backstage.is_none() && !app.session.in_group(id);
    if free
        && ctx.input_mut(|input| {
            let m = input.modifiers;
            !m.alt && !m.shift && (m.command || m.ctrl) && input.consume_key(m, egui::Key::S)
        })
        && app.commit_edit(0, 0, false, false)
    {
        request(app);
    }
    let es = app.ui.language.code().starts_with("es");
    let ready = free && app.editor.is_none() && app.text_box_editor.is_none();
    let Some(doc) = app.session.active_mut().filter(|d| d.uid == id) else {
        return;
    };
    let Some(b) = app.microsoft.0.get_mut(&id) else {
        return;
    };
    b.poll(doc, es, ready);
    if b.revision != doc.revision {
        b.revision = doc.revision;
        b.changed = desktop_now();
    }
    if !ready || b.blocked || b.pending.is_some() {
        return;
    }
    let snapshot = doc.wb.clone();
    if !Arc::ptr_eq(&snapshot, &b.base) {
        if !b.force {
            if !b.auto {
                return;
            }
            if let Some(wait) = QUIET.checked_sub(b.changed.elapsed()) {
                ctx.request_repaint_after(wait);
                return;
            }
        }
        let base = b.base.clone();
        b.force = false;
        b.start(ctx, true, move |book, stop| send(&book, &base, snapshot, &stop));
    } else {
        if !b.force && b.next > desktop_now() {
            ctx.request_repaint_after(b.next.saturating_duration_since(desktop_now()));
            return;
        }
        b.force = false;
        let index = doc.sheet_index();
        let Some(sheet) = snapshot.sheet(index) else {
            return;
        };
        let Some(remote) = b.book.sheets().iter().position(|s| s.name() == sheet.name) else {
            b.note = excel::message(Error::Unsupported, es).into();
            b.next = desktop_now() + REFRESH;
            ctx.request_repaint_after(REFRESH);
            return;
        };
        let c = doc.selection.active;
        let anchor = CellRef::new(c.row.saturating_sub(12), c.col.saturating_sub(6)).a1();
        b.start(ctx, false, move |book, _| match book.window(remote, &anchor) {
            Ok(grid) => Done::Area(snapshot, index, grid),
            Err(err) => Done::Failed(err, 0, String::new()),
        });
    }
}

pub(crate) fn bar(app: &mut SheetApp, ui: &mut egui::Ui) {
    let Some(doc) = app.session.active() else {
        return;
    };
    let Some(b) = app.microsoft.0.get_mut(&doc.uid) else {
        return;
    };
    let es = app.ui.language.code().starts_with("es");
    let dirty = !Arc::ptr_eq(&doc.wb, &b.base);
    let status = if b.blocked {
        b.note.as_str()
    } else if b.pending.as_ref().is_some_and(|job| job.writing) {
        tr(es, "Guardando…", "Saving…")
    } else if dirty {
        tr(es, "Cambios pendientes", "Unsaved edits")
    } else if b.pending.is_some() {
        tr(es, "Actualizando…", "Refreshing…")
    } else {
        b.note.as_str()
    };
    let mut copy = false;
    egui::Panel::top("microsoft_book").frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(12, 2))).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Microsoft 365");
            ui.add_enabled(!b.blocked, egui::Checkbox::new(&mut b.auto, tr(es, "Autoguardado", "AutoSave")));
            ui.label(status);
            if !b.blocked {
                let action = if dirty { tr(es, "Guardar ahora", "Save now") } else { tr(es, "Actualizar", "Refresh") };
                if ui.add_enabled(b.pending.is_none(), egui::Button::new(action)).clicked() {
                    b.force = true;
                    ui.ctx().request_repaint();
                }
            }
            if ui.button(tr(es, "Guardar una copia", "Save a copy")).clicked() {
                copy = true;
            }
            ui.small(tr(es, "Solo valores · Consulta cerca de la selección", "Values only · Checks near selection")).on_hover_text(tr(
                es,
                "Al recibir cambios se reinicia Deshacer. Reabre para ver fórmulas y formatos nuevos.",
                "Incoming changes reset Undo. Reopen to see new formulas and formatting.",
            ));
        });
    });
    if copy {
        app.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::SaveAs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use celdas_engine::Session;

    #[test]
    fn native_xlsx_edit_outside_first_screen_and_stale_ack() -> Result<(), String> {
        let mut session = Session::new();
        session.new_workbook();
        session.run("cell.set", json!({"cell":"AB123","input":"7"}))?;
        let mut app = SheetApp::new(session, Default::default());
        let bytes = super::super::write_copy(&mut app)?;
        super::super::read_copy(&mut app, "Equipo.xlsx", &bytes)?;
        let base = app.session.doc().map_err(|e| e.to_string())?.wb.clone();
        app.session.run("cell.set", json!({"cell":"AB123","input":"9"}))?;
        let sent = app.session.doc().map_err(|e| e.to_string())?.wb.clone();
        let edits = changes(&base, &sent).map_err(|e| format!("{e:?}"))?;
        assert_eq!(edits.len(), 1);
        assert!(edits.first().is_some_and(|e| e.address == "AB123" && e.expected.as_f64() == Some(7.0) && e.value.as_f64() == Some(9.0)));
        app.session.run("cell.set", json!({"cell":"C5","input":"Nueva"}))?;
        let d = app.session.doc_mut().map_err(|e| e.to_string())?;
        d.saved = sent;
        assert!(d.is_dirty());
        assert_eq!(receive(d, &base, 0, std::iter::once((CellRef::new(4, 2), json!(42)))), 0);
        Ok(())
    }

    #[test]
    fn no_false_ack_for_formulas_or_structural_changes() -> Result<(), String> {
        let mut session = Session::new();
        session.new_workbook();
        let base = session.doc().map_err(|e| e.to_string())?.wb.clone();
        session.run("cell.set", json!({"cell":"A1","input":"=1+1"}))?;
        assert!(changes(&base, &session.doc().map_err(|e| e.to_string())?.wb).is_err());
        let mut moved = (*base).clone();
        moved.sheets.clear();
        assert!(changes(&base, &moved).is_err());
        Ok(())
    }

    #[test]
    fn confirmed_remote_updates_are_not_new_local_edits() -> Result<(), String> {
        let mut session = Session::new();
        session.new_workbook();
        let d = session.doc_mut().map_err(|e| e.to_string())?;
        let base = d.wb.clone();
        let cell = CellRef::new(88, 26);
        assert_eq!(receive(d, &base, 0, std::iter::once((cell, json!(42)))), 1);
        assert!(!d.is_dirty());
        assert_eq!(d.wb.sheet(0).and_then(|s| simple(s, cell)).and_then(|v| v.as_f64()), Some(42.0));
        assert_eq!(receive(d, &base, 0, std::iter::once((cell, json!(43)))), 0);
        Ok(())
    }
}
