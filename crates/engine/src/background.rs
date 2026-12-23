//! Work on big workbooks that must not hold up the window: adopting a workbook read on another
//! thread, and AutoSave writing the file while the person keeps working.
//!
//! A workbook is copy-on-write, so AutoSave takes the state it saves in no time and encodes it on
//! its own thread. Anything that writes or lets go of the same workbook waits for it first
//! ([`Session::finish_background_save`]), so an older state never lands on top of a newer one.

use std::sync::Arc;

use celdas_model::Workbook;

use crate::cmd::file::LoadedFile;
use crate::{Result, Session};

/// An AutoSave being written.
pub(crate) struct BackgroundSave {
    doc: u64,
    saved: Arc<Workbook>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: std::thread::JoinHandle<Result<()>>,
}

impl Session {
    /// Keeps a workbook read on another thread ([`crate::cmd::file::read_workbook_file`]) until
    /// `file.adopt` with the returned token adds it. Only the latest few wait.
    pub fn stage_loaded(&mut self, f: LoadedFile) -> u64 {
        const KEEP: usize = 4;
        self.next_loaded = self.next_loaded.wrapping_add(1);
        if self.loaded.len() >= KEEP {
            self.loaded.remove(0);
        }
        self.loaded.push((self.next_loaded, f));
        self.next_loaded
    }

    pub(crate) fn take_loaded(&mut self, token: u64) -> Option<LoadedFile> {
        let i = self.loaded.iter().position(|(t, _)| *t == token)?;
        Some(self.loaded.remove(i).1)
    }

    /// Whether an AutoSave is being written.
    pub fn saving_in_background(&self) -> bool {
        self.background_save.is_some()
    }

    /// Starts saving the active workbook over its own `.xlsx` file on another thread and calls
    /// `wake` when it is written. `false` when it can't be done that way (no such file, a VBA
    /// project whose save macros have to run, another save still being written, no threads): the
    /// caller runs `file.save`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_in_background(&mut self, wake: impl FnOnce() + Send + 'static) -> bool {
        if self.background_save.is_some() {
            return false;
        }
        let Some(d) = self.active() else { return false };
        let Some(path) = d.path.clone().filter(|p| p.ends_with(".xlsx")) else { return false };
        if d.wb.vba_project.is_some() {
            return false;
        }
        let (doc, saved) = (d.uid, d.wb.clone());
        let wb = saved.clone();
        let worker = std::thread::Builder::new().name("celdas-autosave".into()).stack_size(WORKER_STACK).spawn(move || {
            let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let bytes = crate::io::save_file_bytes(&wb, &path)?;
                crate::io::write_file(&path, &bytes)
            }));
            // The session keeps the workbook: letting go of this copy first never frees it here.
            drop(wb);
            wake();
            written.unwrap_or_else(|_| Err(crate::EngineError::Internal("file.save".into(), "panic".into())))
        });
        let Ok(worker) = worker else { return false };
        self.background_save = Some(BackgroundSave { doc, saved, worker });
        true
    }

    /// Takes the result of a finished AutoSave: the workbook is clean when it has not changed since.
    /// `None` while there is none or it is still being written.
    pub fn poll_background_save(&mut self) -> Option<Result<()>> {
        #[cfg(not(target_arch = "wasm32"))]
        if self.background_save.as_ref().is_some_and(|b| !b.worker.is_finished()) {
            return None;
        }
        self.finish_background_save()
    }

    /// [`Session::poll_background_save`], waiting for the AutoSave being written.
    pub fn finish_background_save(&mut self) -> Option<Result<()>> {
        let b = self.background_save.take()?;
        #[cfg(not(target_arch = "wasm32"))]
        let written = b.worker.join().unwrap_or_else(|_| Err(crate::EngineError::Internal("file.save".into(), "panic".into())));
        #[cfg(target_arch = "wasm32")]
        let written = Ok(());
        if written.is_ok()
            && let Some(d) = self.docs.iter_mut().find(|d| d.uid == b.doc)
        {
            d.saved = b.saved;
        }
        Some(written)
    }
}

/// Room for the recursion the readers, writers and formulas were bounded for on a main thread.
#[cfg(not(target_arch = "wasm32"))]
pub const WORKER_STACK: usize = 16 << 20;

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use serde_json::json;

    use crate::Session;

    fn temp(name: &str) -> String {
        std::env::temp_dir().join(format!("celdas-background-{}-{name}", std::process::id())).to_string_lossy().into_owned()
    }

    fn a1(path: &str) -> f64 {
        let mut s = Session::new();
        s.execute("file.open", json!({"path": path})).unwrap();
        s.execute("sheet.read", json!({"range": "A1"})).unwrap()["values"][0][0].as_f64().unwrap()
    }

    fn saved_book(path: &str) -> Session {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("cell.set", json!({"cell": "A1", "input": "1"})).unwrap();
        s.execute("file.save", json!({"path": path})).unwrap();
        s
    }

    #[test]
    fn a_background_save_writes_the_state_it_started_from() {
        let path = temp("state.xlsx");
        let mut s = saved_book(&path);
        s.execute("cell.set", json!({"cell": "A1", "input": "2"})).unwrap();
        assert!(s.save_in_background(|| ()));
        // An edit made while it is being written is not in the file, so the workbook stays dirty.
        s.execute("cell.set", json!({"cell": "A1", "input": "3"})).unwrap();
        s.finish_background_save().unwrap().unwrap();
        assert!(s.active().unwrap().is_dirty());
        assert_eq!(a1(&path), 2.0);
        assert!(s.save_in_background(|| ()));
        s.finish_background_save().unwrap().unwrap();
        assert!(!s.active().unwrap().is_dirty());
        assert_eq!(a1(&path), 3.0);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_save_waits_for_the_background_one() {
        let path = temp("order.xlsx");
        let mut s = saved_book(&path);
        for n in 2..12 {
            s.execute("cell.set", json!({"cell": "A1", "input": n.to_string()})).unwrap();
            assert!(s.save_in_background(|| ()));
            s.execute("cell.set", json!({"cell": "A1", "input": (n * 100).to_string()})).unwrap();
            s.execute("file.save", json!({})).unwrap();
            assert!(!s.saving_in_background());
            assert!(!s.active().unwrap().is_dirty());
            assert_eq!(a1(&path), f64::from(n * 100));
        }
        // Closing the workbook lets the save end first, so nothing writes the file afterwards.
        s.execute("cell.set", json!({"cell": "A1", "input": "5"})).unwrap();
        assert!(s.save_in_background(|| ()));
        s.execute("file.close", json!({"force": true})).unwrap();
        assert!(!s.saving_in_background());
        assert_eq!(a1(&path), 5.0);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn a_failed_background_save_leaves_the_workbook_dirty() {
        let path = temp("gone/book.xlsx");
        std::fs::create_dir_all(temp("gone")).unwrap();
        let mut s = saved_book(&path);
        s.execute("cell.set", json!({"cell": "A1", "input": "2"})).unwrap();
        std::fs::remove_dir_all(temp("gone")).unwrap();
        assert!(s.save_in_background(|| ()));
        assert!(s.finish_background_save().unwrap().is_err());
        assert!(s.active().unwrap().is_dirty());
    }

    #[test]
    fn a_workbook_read_on_a_thread_opens_as_file_open_does() {
        let path = temp("adopt.xlsx");
        saved_book(&path);
        let file = path.clone();
        let read = std::thread::spawn(move || crate::cmd::file::read_workbook_file(&file).unwrap()).join().unwrap();
        let (mut s, mut direct) = (Session::new(), Session::new());
        s.new_workbook();
        direct.new_workbook();
        let token = s.stage_loaded(read);
        let adopted = s.execute("file.adopt", json!({"path": path, "token": token})).unwrap();
        assert_eq!(adopted, direct.execute("file.open", json!({"path": path})).unwrap());
        assert_eq!(s.documents().len(), 1, "it replaces the untouched blank workbook");
        assert_eq!(s.active().unwrap().path.as_deref(), Some(path.as_str()));
        // Again, or with a token that is gone: the open workbook comes forward.
        assert_eq!(s.execute("file.adopt", json!({"path": path, "token": token})).unwrap()["alreadyOpen"], true);
        assert!(s.execute("file.adopt", json!({"path": temp("missing.xlsx"), "token": 99})).is_err());
        std::fs::remove_file(&path).ok();
    }
}
