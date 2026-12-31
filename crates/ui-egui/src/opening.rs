//! Opening a workbook without holding up the window: the file is read on its own thread while a
//! small window names it and counts the seconds. Cancel (or Escape) gives the window back at once;
//! the abandoned read ends on its thread and is dropped.

use std::collections::VecDeque;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};

use crate::SheetApp;

/// The workbook being read, and the ones asked for meanwhile, which open after it in order.
#[derive(Default)]
pub struct Openings {
    #[cfg(not(target_arch = "wasm32"))]
    current: Option<Opening>,
    waiting: VecDeque<Ask>,
}

/// A workbook to open.
#[derive(Clone, PartialEq, Eq)]
struct Ask {
    path: String,
    /// Its contents as a new workbook with no file, instead of the file itself.
    copy: bool,
}

#[cfg(not(target_arch = "wasm32"))]
struct Opening {
    ask: Ask,
    started_ms: f64,
    rx: Receiver<Read>,
}

#[cfg(not(target_arch = "wasm32"))]
type Read = celdas_engine::Result<celdas_engine::cmd::file::LoadedFile>;

/// Most workbooks are read within this time: they open in the same frame, with no window flashing.
#[cfg(not(target_arch = "wasm32"))]
const AT_ONCE: std::time::Duration = std::time::Duration::from_millis(120);

impl Openings {
    /// Whether a workbook is being read, with its window over everything else.
    pub fn busy(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.current.is_some();
        #[cfg(target_arch = "wasm32")]
        false
    }
}

impl SheetApp {
    /// Opens `path` as [`SheetApp::open_path`] does, reading a big file on another thread.
    pub fn open_path_in_background(&mut self, path: &str) {
        self.open_in_background(Ask { path: path.to_owned(), copy: false });
    }

    /// Opens the contents of `path` as a new workbook that isn't saved yet; the file stays as it is.
    pub fn open_copy_in_background(&mut self, path: &str) {
        self.open_in_background(Ask { path: path.to_owned(), copy: true });
    }

    fn open_in_background(&mut self, ask: Ask) {
        if self.opening.busy() {
            if !self.opening.waiting.contains(&ask) {
                self.opening.waiting.push_back(ask);
            }
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if (ask.copy || !self.session.documents().iter().any(|d| d.path.as_deref() == Some(ask.path.as_str()))) && self.start_reading(&ask) {
            return;
        }
        if ask.copy {
            let opened = self.run("file.open", serde_json::json!({"path": ask.path, "copy": true}));
            self.opened(&ask.path, opened);
        } else {
            self.open_path(&ask.path);
        }
    }

    /// Reads the workbook on a thread. `false` when the system gives no thread.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_reading(&mut self, ask: &Ask) -> bool {
        let (tx, rx) = std::sync::mpsc::channel();
        let file = ask.path.clone();
        let reader = std::thread::Builder::new().name("celdas-open".into()).stack_size(celdas_engine::WORKER_STACK).spawn(move || {
            // Nobody listens any more after Cancel: the workbook is dropped here.
            let _ = tx.send(celdas_engine::cmd::file::read_workbook_file(&file));
        });
        if reader.is_err() {
            return false;
        }
        match rx.recv_timeout(AT_ONCE) {
            Ok(read) => self.finish_opening(ask, read),
            Err(RecvTimeoutError::Disconnected) => self.finish_opening(ask, Err(stopped(&ask.path))),
            Err(RecvTimeoutError::Timeout) => {
                self.opening.current = Some(Opening { ask: ask.clone(), started_ms: crate::monotonic_ms(), rx });
            }
        }
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finish_opening(&mut self, ask: &Ask, read: Read) {
        let opened = read.map_err(|e| e.to_string()).and_then(|f| {
            // Into the session through a command, as `file.open` goes: recorded and guarded.
            let token = self.session.stage_loaded(f);
            self.run("file.adopt", serde_json::json!({"path": ask.path, "token": token, "copy": ask.copy}))
        });
        self.opened(&ask.path, opened);
    }

    /// Takes the workbook that was read, once it has arrived, and goes on with the next one.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_opening(&mut self, ctx: &egui::Context) {
        let Some(o) = &self.opening.current else { return };
        let read = match o.rx.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(stopped(&o.ask.path)),
        };
        let ask = o.ask.clone();
        self.opening.current = None;
        self.finish_opening(&ask, read);
        self.open_waiting();
        ctx.request_repaint();
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_waiting(&mut self) {
        while !self.opening.busy() {
            let Some(next) = self.opening.waiting.pop_front() else { return };
            self.open_in_background(next);
        }
    }

    /// Stops waiting for the workbook being read; the open ones stay as they are.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn cancel_opening(&mut self) {
        self.opening.current = None;
        self.open_waiting();
    }

    /// The window over everything while a workbook is read.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn opening_ui(&mut self, ctx: &egui::Context) {
        let Some(o) = &self.opening.current else { return };
        let name = std::path::Path::new(&o.ask.path).file_name().map_or_else(|| o.ask.path.clone(), |n| n.to_string_lossy().into_owned());
        let seconds = ((crate::monotonic_ms() - o.started_ms) / 1000.0).max(0.0);
        let lang = self.ui.language;
        let mut cancel = false;
        let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(18.0);
        egui::Modal::new(egui::Id::unique("celdas.opening")).frame(frame).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(18.0));
                ui.add(egui::Label::new(lang.tr_fill("Opening {name}…", &[("name", &name)])).truncate());
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.weak(format!("{seconds:.0} s"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui.add(egui::Button::new(lang.tr("Cancel")).min_size(egui::vec2(88.0, 0.0))).clicked();
                });
            });
        });
        if cancel || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.cancel_opening();
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn stopped(path: &str) -> celdas_engine::EngineError {
    celdas_engine::EngineError::Internal("file.open".into(), path.to_owned())
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use celdas_engine::Session;
    use egui_kittest::kittest::Queryable as _;
    use serde_json::json;

    use super::*;

    fn saved_book(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("celdas-opening-{}-{name}.xlsx", std::process::id())).to_string_lossy().into_owned();
        let mut s = Session::new();
        s.new_workbook();
        s.execute("cell.set", json!({"cell": "A1", "input": name})).unwrap();
        s.execute("file.save", json!({"path": path})).unwrap();
        path
    }

    fn app() -> SheetApp {
        let mut s = Session::new();
        s.new_workbook();
        SheetApp::new(s, Default::default())
    }

    /// A read that answers when the test says so.
    fn reading(app: &mut SheetApp, path: &str) -> std::sync::mpsc::Sender<Read> {
        let (tx, rx) = std::sync::mpsc::channel();
        app.opening.current = Some(Opening { ask: Ask { path: path.to_owned(), copy: false }, started_ms: crate::monotonic_ms(), rx });
        tx
    }

    fn settle(app: &mut SheetApp) {
        let ctx = egui::Context::default();
        for _ in 0..500 {
            app.poll_opening(&ctx);
            if !app.opening.busy() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("opening did not finish");
    }

    #[test]
    fn a_workbook_read_on_a_thread_opens_and_is_listed_as_recent() {
        let path = saved_book("one");
        let mut app = app();
        app.open_path_in_background(&path);
        settle(&mut app);
        assert_eq!(app.session.documents().len(), 1, "it replaces the blank workbook");
        assert_eq!(app.session.active().unwrap().path.as_deref(), Some(path.as_str()));
        assert_eq!(app.ui.recent.first(), Some(&path));
        std::fs::remove_file(&path).ok();
    }

    /// Its own workbook, beside the file if that one is open too, and nothing to save over.
    #[test]
    fn a_copy_is_a_new_workbook_and_leaves_the_file_alone() {
        let path = saved_book("copied");
        let mut app = app();
        app.open_path_in_background(&path);
        settle(&mut app);
        app.open_copy_in_background(&path);
        settle(&mut app);
        assert_eq!(app.session.documents().len(), 2);
        let copy = app.session.active().unwrap();
        assert_eq!((copy.path.as_deref(), copy.title.as_str()), (None, "Book1"));
        let cell = app.run("cell.get", json!({"cell": "A1"})).unwrap();
        assert!(cell.to_string().contains("copied"), "{cell}");
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn files_asked_for_meanwhile_open_afterwards_in_order() {
        let (a, b, c) = (saved_book("a"), saved_book("b"), saved_book("c"));
        let mut app = app();
        let tx = reading(&mut app, &a);
        app.open_path_in_background(&b);
        app.open_path_in_background(&c);
        app.open_path_in_background(&b);
        assert!(app.session.documents().iter().all(|d| d.path.is_none()));
        assert!(tx.send(celdas_engine::cmd::file::read_workbook_file(&a)).is_ok());
        settle(&mut app);
        let open: Vec<_> = app.session.documents().iter().filter_map(|d| d.path.clone()).collect();
        assert_eq!(open, [a.clone(), b.clone(), c.clone()]);
        for p in [a, b, c] {
            std::fs::remove_file(p).ok();
        }
    }

    #[test]
    fn a_file_that_does_not_open_says_why() {
        let mut app = app();
        app.open_path_in_background("/nonexistent/celdas/missing.xlsx");
        settle(&mut app);
        assert_eq!(app.session.documents().len(), 1);
        assert!(app.message.is_some());
    }

    /// While the workbook is read its window has the keyboard: typing does not reach the sheet, and
    /// Cancel leaves everything as it was.
    #[test]
    fn the_window_names_the_file_takes_the_keyboard_and_cancels() {
        let mut app = app();
        let tx = reading(&mut app, "/books/Big book.xlsx");
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1000.0, 700.0)).build_ui_state(
            |ui, app: &mut SheetApp| {
                let ctx = ui.ctx().clone();
                app.logic(&ctx);
                app.ui(ui);
            },
            app,
        );
        h.run_steps(3);
        h.get_by_label("Opening Big book.xlsx…");
        h.event(egui::Event::Text("9".into()));
        h.key_press(egui::Key::Delete);
        h.run_steps(2);
        assert!(h.state().editor.is_none(), "typing waits");
        // The formula bar has a Cancel button too: the window's is the one in front.
        h.get_all_by_label("Cancel").last().unwrap().click();
        h.run_steps(2);
        assert!(!h.state().opening.busy());
        assert_eq!(h.state().session.documents().len(), 1);
        assert!(tx.send(Err(stopped("late"))).is_err(), "the late answer is dropped");
    }
}
