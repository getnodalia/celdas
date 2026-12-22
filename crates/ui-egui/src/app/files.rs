use super::{Json, Notice, NoticeKind, OpenWindow, SheetApp, clean_error, json};

/// The least time between two AutoSaves, in milliseconds.
const AUTOSAVE_MS: f64 = 2000.0;

/// How long to leave a workbook that took `took` milliseconds to write before saving it again.
fn autosave_interval(took: f64) -> f64 {
    (took * 4.0).clamp(AUTOSAVE_MS, 120_000.0)
}

impl SheetApp {
    pub fn open_path(&mut self, path: &str) {
        let opened = self.run("file.open", json!({"path": path}));
        self.opened(path, opened);
    }

    /// Shows the workbook opened from `path`, or why it didn't open.
    pub(crate) fn opened(&mut self, path: &str, opened: Result<Json, String>) {
        match opened {
            Ok(r) => self.after_open(Some(path), &r),
            // A password-protected workbook: ask for the password; the dialog opens it.
            Err(e) if e.contains(celdas_engine::io::PASSWORD_REQUIRED) => self.open_dialog("openPassword", json!({"path": path})),
            Err(e) => self.message = Some(("Celdas".into(), clean_error(&e))),
        }
        self.after_engine();
    }

    /// A click on the Dock icon of the running app (macOS keeps it running with no window after the
    /// last one closes): with no window left, the Start screen opens, as at startup; otherwise
    /// the windows come forward.
    pub fn reopen(&mut self) {
        self.start();
        self.bring_forward = true;
    }

    /// Starts with nothing to open: the Start screen (File › Home), with no workbook behind it
    /// until one is chosen there; or a blank workbook when the preference turns that screen off.
    /// With a workbook open, does nothing.
    pub fn start(&mut self) {
        if !self.session.documents().is_empty() {
            return;
        }
        if self.ui.start_screen && self.chrome.file_tab {
            self.starting = true;
            self.keep_start_screen();
        } else {
            self.session.new_workbook();
            self.after_engine();
        }
    }

    /// Whether the window shows the Start screen with no workbook open.
    pub fn on_start_screen(&self) -> bool {
        self.starting && self.session.documents().is_empty()
    }

    /// Closes the Start screen's window without choosing a workbook.
    pub fn leave_start_screen(&mut self) {
        self.starting = false;
        self.backstage = None;
    }

    /// The Start screen lasts until a workbook opens: there is no sheet to go back to, so what
    /// closes the File view (a password question, a script) brings File › Home back.
    pub(crate) fn keep_start_screen(&mut self) {
        if !self.session.documents().is_empty() {
            self.starting = false;
        } else if self.starting && self.backstage.is_none() {
            self.backstage = Some(crate::backstage::Backstage::new(crate::backstage::Page::Home));
        }
    }

    /// What follows a successful `file.open`: the workbook shows (not the Backstage), the Recent
    /// list (for a file on disk) and the open warnings notice. Shared by File › Open, the
    /// password dialog and the control channel.
    pub fn after_open(&mut self, path: Option<&str>, r: &Json) {
        self.backstage = None;
        if let Some(path) = path {
            self.ui.recent.retain(|p| p != path);
            self.ui.recent.insert(0, path.to_string());
            self.ui.recent.truncate(20);
        }
        self.show_open_warnings(r);
        crate::macro_ui::ask_about_events(self);
    }

    /// Turns the `warnings` a `file.open` result carries into an info-bar notice, choosing the
    /// most important one (a preserved VBA project outranks, say, a skipped optional part).
    /// Kept deliberately generic: any open-time warning can reach the user this way.
    pub fn show_open_warnings(&mut self, r: &Json) {
        // The opened workbook's window shows them, however it was opened (a script may have run
        // `file.open` on the session directly).
        self.follow_active_window();
        let Some(list) = r.get("warnings").and_then(Json::as_array) else {
            self.notice = None;
            return;
        };
        let msgs: Vec<&str> = list.iter().filter_map(Json::as_str).collect();
        if msgs.is_empty() {
            // A clean open clears any notice left over from the previous document.
            self.notice = None;
            return;
        }
        let vba: Vec<&str> = msgs.iter().copied().filter(|m| m.to_lowercase().contains("macro") || m.contains("VBA")).collect();
        if !vba.is_empty() {
            // The reader says "dropped" when the VBA project was missing or unreadable; never promise to keep it then.
            let dropped = vba.iter().any(|m| m.contains("dropped"));
            let text = if dropped {
                "This workbook's VBA macros could not be loaded and were dropped, so they will not be in the saved file. Keep the original file."
            } else {
                "This workbook contains VBA macros. Celdas asks before it runs them from Macros, and keeps them when you save as .xlsm."
            };
            let lang = self.ui.language;
            self.notice = Some(Notice {
                text: lang.tr(text).into(),
                kind: NoticeKind::Warning,
                action: Some((lang.tr("What this means").into(), "macros".into())),
            });
        } else {
            let lang = self.ui.language;
            let first = lang.tr_error(msgs[0]);
            let text = if msgs.len() == 1 {
                first
            } else {
                lang.tr_fill("{n} items in this file were handled differently. First: {first}", &[("n", &msgs.len().to_string()), ("first", &first)])
            };
            self.notice = Some(Notice { text, kind: NoticeKind::Info, action: None });
        }
    }

    /// The open windows in order, for the Switch Windows lists.
    pub fn open_windows(&self) -> Vec<OpenWindow> {
        let active = self.session.active_window();
        self.session
            .windows()
            .iter()
            .filter_map(|w| {
                let d = self.session.documents().iter().find(|d| d.uid == w.doc_uid)?;
                let title = self.session.window_title(w.id)?;
                Some(OpenWindow { window: w.id, doc: d.uid, title, dirty: d.is_dirty(), active: active == Some(w.id) })
            })
            .collect()
    }

    /// Opens files that arrived asynchronously (web file picker, dropped files).
    pub(super) fn poll_async_opens(&mut self) {
        let arrived: Vec<(String, Vec<u8>)> = self
            .services
            .inbox
            .as_ref()
            .map(|i| std::mem::take(&mut *i.lock().unwrap_or_else(std::sync::PoisonError::into_inner)))
            .unwrap_or_default();
        for (name, bytes) in arrived {
            let b64 = celdas_engine::io::base64_encode(&bytes);
            match self.run("file.open", json!({"name": &name, "base64": &b64})) {
                // A file picked from File › Open (web) arrives here: show it, not the Backstage.
                Ok(r) => self.after_open(None, &r),
                Err(e) if e.contains(celdas_engine::io::PASSWORD_REQUIRED) => {
                    self.backstage = None;
                    self.open_dialog("openPassword", json!({"name": name, "base64": b64}));
                }
                Err(e) => self.message = Some(("Celdas".into(), clean_error(&e))),
            }
            self.after_engine();
        }
    }

    /// AutoSave: save workbooks that have a file shortly after they change. This decision lives in
    /// `logic` so a hidden or logic-only frame still saves; the monotonic timestamp check keeps a
    /// forced hidden UI pass from saving the same change twice. The file is written on its own
    /// thread, and a workbook that takes long to write is saved less often.
    pub(super) fn autosave(&mut self, ctx: &egui::Context) {
        let now = crate::monotonic_ms();
        if self.session.poll_background_save().is_some() {
            self.grid.autosave_every = autosave_interval(now - self.grid.last_autosave);
            self.grid.last_autosave = now;
        }
        if !self.ui.autosave || self.session.saving_in_background() {
            return;
        }
        if !self.session.active().is_some_and(|d| d.is_dirty() && d.path.as_deref().is_some_and(|p| p.ends_with(".xlsx"))) {
            return;
        }
        let wait = self.grid.autosave_every.max(AUTOSAVE_MS) - (now - self.grid.last_autosave);
        if wait >= 0.0 || self.editor.is_some() || self.text_box_editor.is_some() {
            // Keep checking even when no input arrives while the window is hidden.
            ctx.request_repaint_after(std::time::Duration::from_millis(wait.max(AUTOSAVE_MS) as u64));
            return;
        }
        self.grid.last_autosave = now;
        self.store_view_state();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ctx = ctx.clone();
            if self.session.save_in_background(move || ctx.request_repaint()) {
                return;
            }
        }
        let _ = self.session.run("file.save", json!({}));
        self.grid.autosave_every = autosave_interval(crate::monotonic_ms() - now);
        self.grid.last_autosave = crate::monotonic_ms();
    }

    /// Flip AutoSave (title-bar switch / Options ▸ Save). Persisted with the other UI
    /// preferences, so it stays as the user left it across restarts (#1901).
    pub fn toggle_autosave(&mut self) {
        self.ui.autosave = !self.ui.autosave;
    }
}
