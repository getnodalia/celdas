//! Celdas desktop app.
//!
//! Usage: `celdas [--control <port> [--control-token <token>]] [--sample <name>] [--mcp] [files…]`
//!
//! `--control <port>` (or `CELDAS_CONTROL_PORT`) starts a localhost JSON-lines control
//! server: `{"id":1,"method":"ui.inspect","params":{}}` → `{"id":1,"ok":true,"result":…}`.
//! The first line of each connection must carry the token (`docs/control-protocol.md`).
//! See `celdas_ui_egui::control` and `docs/control-protocol.md` for the methods.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod control_server;
#[cfg(any(target_os = "windows", target_os = "macos", test))]
mod graphics;
#[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "dragonfly", target_os = "netbsd", target_os = "openbsd"))]
mod linux_menu;
mod logging;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd", target_os = "dragonfly", target_os = "netbsd", target_os = "openbsd"))]
mod menu_tree;
#[cfg(target_os = "macos")]
mod native_menu;
mod open_requests;
mod print;

use std::cell::RefCell;
use std::rc::Rc;

use celdas_engine::Session;
use celdas_ui_egui::doc_windows::DocWindows;
use celdas_ui_egui::{Services, SheetApp};
use serde_json::json;

/// The app, its native window per workbook window, and the menu bar: macOS's with the Finder's
/// events, or (Linux and the BSDs) the global menu in the desktop's top bar.
struct App(
    SheetApp,
    DocWindows,
    // Documents the file manager opened with the running app, and quit requests (see `open_requests`).
    nodalia_open::Inbox,
    #[cfg(target_os = "macos")] Option<native_menu::NativeMenu>,
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "dragonfly", target_os = "netbsd", target_os = "openbsd"))]
    Option<linux_menu::GlobalMenu>,
);

impl eframe::App for App {
    /// The theme's window colour, so nothing shows through the islands' gaps or behind the
    /// first frame (eframe's default is a translucent near-black).
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            if self.3.is_none() && std::env::var_os("CELDAS_NO_NATIVE_MENU").is_none() {
                self.3 = Some(native_menu::NativeMenu::install(ctx, self.0.ui.language));
            }
            if let Some(m) = &mut self.3 {
                m.poll(&mut self.0, ctx, self.1.focused_viewport());
            }
        }
        open_requests::poll(&self.2, &mut self.0, ctx);
        #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "dragonfly", target_os = "netbsd", target_os = "openbsd"))]
        if let Some(m) = &self.3 {
            m.poll(&mut self.0, ctx, self.1.focused_viewport());
        }
        self.0.logic(ctx);
        self.1.logic(&mut self.0, ctx);
        if ctx.input(|input| input.viewport().close_requested()) && self.0.printing.busy() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }
    /// Forwards raw input to the shared app, then opens every non-empty dropped file path as a workbook.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.0.raw_input_hook(ctx, raw);
        // Files dropped on the window open as workbooks.
        for f in std::mem::take(&mut raw.dropped_files) {
            if let Some(p) = f.path().to_str().map(str::to_string).filter(|p| !p.is_empty()) {
                self.0.open_path_in_background(&p);
            }
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.1.show(&mut self.0, ui);
    }
    fn on_exit(&mut self) {
        print::finish_pending_jobs();
        // An AutoSave still being written ends first.
        let _ = self.0.session.finish_background_save();
        save_prefs(&self.0);
        // macOS (#117): end the process here, before eframe tears the window down. AccessKit's
        // macOS adapter subclasses the window's content view and restores its class on teardown;
        // AppKit's Touch Bar support observes that view (KVO), so in the next display cycle
        // `-[_NSTouchBarFinderObservation invalidate]` throws "not registered" and the quit ends
        // in a crash report. eframe calls `on_exit` on every way of quitting (Quit/⌘Q, the Dock,
        // the close button, `app.quit`), and nothing after it is needed: the preferences are
        // saved and the log file is unbuffered. eframe does the same when it doesn't
        // run-and-return. `on_exit` only runs once the app exists, never on a failed start.
        #[cfg(target_os = "macos")]
        std::process::exit(0);
    }
}

fn config_dir() -> Option<std::path::PathBuf> {
    if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join("Library/Application Support/Celdas"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|a| std::path::PathBuf::from(a).join("Celdas"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))
            .map(|c| c.join("celdas"))
    }
}

/// Runs without preferences (`CELDAS_NO_PREFS`, agents' test runs) neither read nor write
/// them, and keep no log file.
fn prefs_enabled() -> bool {
    std::env::var_os("CELDAS_NO_PREFS").is_none()
}

/// Where the log files live: `logs` in the settings folder, next to `ui.json` (see `logging`).
fn log_dir() -> Option<std::path::PathBuf> {
    Some(config_dir()?.join("logs"))
}

fn load_prefs(app: &mut SheetApp) {
    if prefs_enabled() {
        read_prefs(app);
    }
    // Numbers, dates and money as the system (or Options) says.
    app.apply_region();
}

fn read_prefs(app: &mut SheetApp) {
    // First run (or a ui.json without a usable language): follow the desktop's language.
    app.ui.language = celdas_ui_egui::i18n::Language::system();
    // ...and its light or dark appearance (#239), until a theme is chosen and saved in ui.json.
    app.ui.system_theme = true;
    let Some(dir) = config_dir() else { return };
    if let Ok(b) = std::fs::read(dir.join("ui.json"))
        && let Ok(ui) = serde_json::from_slice::<celdas_ui_egui::UiState>(&b)
    {
        let saved = serde_json::from_slice(&b).ok().and_then(|v| celdas_ui_egui::i18n::saved_language(&v));
        let language = saved.unwrap_or(app.ui.language);
        app.ui = ui.at_startup();
        app.ui.language = language;
    }
    if let Ok(b) = std::fs::read(dir.join("prefs.json"))
        && let Ok(p) = serde_json::from_slice(&b)
    {
        app.session.prefs = p;
    }
}

fn save_prefs(app: &SheetApp) {
    if !prefs_enabled() {
        return;
    }
    let Some(dir) = config_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(b) = serde_json::to_vec_pretty(&app.ui) {
        let _ = std::fs::write(dir.join("ui.json"), b);
    }
    if let Ok(b) = serde_json::to_vec_pretty(&app.session.prefs) {
        let _ = std::fs::write(dir.join("prefs.json"), b);
    }
}

/// Read the system clipboard through the shared handle, creating it on first use.
fn read_clipboard<T>(
    handle: &RefCell<Option<arboard::Clipboard>>,
    read: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
) -> Option<T> {
    let mut clipboard = handle.try_borrow_mut().ok()?;
    if clipboard.is_none() {
        *clipboard = arboard::Clipboard::new().ok();
    }
    read(clipboard.as_mut()?).ok()
}

fn services() -> Services {
    // Keep the owner alive: X11/Wayland serve clipboard data from this handle.
    let clipboard: Rc<RefCell<Option<arboard::Clipboard>>> = Rc::default();
    let (html_clipboard, text_clipboard, image_clipboard) = (clipboard.clone(), clipboard.clone(), clipboard.clone());
    Services {
        copy_html: Some(Box::new(move |html, text| {
            let mut clipboard = clipboard.borrow_mut();
            if clipboard.is_none() {
                *clipboard = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
            }
            clipboard.as_mut().ok_or("clipboard unavailable")?.set_html(html, Some(text)).map_err(|e| e.to_string())
        })),
        paste_html: Some(Box::new(move || read_clipboard(&html_clipboard, |clipboard| clipboard.get().html()))),
        paste_text: Some(Box::new(move || read_clipboard(&text_clipboard, |clipboard| clipboard.get_text()))),
        paste_image: Some(Box::new(move || {
            let image = read_clipboard(&image_clipboard, |clipboard| clipboard.get_image())?;
            image::RgbaImage::from_raw(u32::try_from(image.width).ok()?, u32::try_from(image.height).ok()?, image.bytes.into_owned())
        })),
        pick_open: Some(Box::new(|| {
            rfd::FileDialog::new()
                .add_filter("Spreadsheets", &["xlsx", "cel", "xlsm", "xls", "xlsb", "ods", "csv", "tsv", "txt", "slk", "json"])
                .add_filter("Celdas Workbook", &["cel"])
                .add_filter("Excel Workbook", &["xlsx", "xlsm"])
                .add_filter("Excel 97-2003 Workbook (import)", &["xls"])
                .add_filter("Excel Binary Workbook (data import)", &["xlsb"])
                .add_filter("OpenDocument Spreadsheet (data import)", &["ods"])
                .add_filter("CSV", &["csv"])
                .pick_file()
                .and_then(|p| p.to_str().map(str::to_string))
        })),
        pick_files: Some(Box::new(pick_for_macro)),
        pick_picture: Some(Box::new(|| {
            rfd::FileDialog::new()
                .add_filter("Pictures (PNG, JPEG)", &["png", "jpg", "jpeg"])
                .pick_file()
                .and_then(|p| p.to_str().map(str::to_string))
        })),
        pick_save: Some(Box::new(|suggested: &str| {
            let path = std::path::Path::new(suggested);
            let stem = path.file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Book1").to_string();
            // The suggested name's type (an export asks for .pdf, .csv or .html) comes first.
            const TYPES: [(&str, &str); 5] = [
                ("Excel Workbook (.xlsx)", "xlsx"),
                ("Celdas Workbook (.cel)", "cel"),
                ("CSV UTF-8 (.csv)", "csv"),
                ("Web Page (.html)", "html"),
                ("PDF (.pdf)", "pdf"),
            ];
            let ext = path.extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase).filter(|e| TYPES.iter().any(|(_, x)| x == e));
            let ext = ext.unwrap_or_else(|| "xlsx".to_string());
            let mut dialog = rfd::FileDialog::new().set_file_name(format!("{stem}.{ext}"));
            for (label, x) in TYPES.iter().filter(|(_, x)| *x == ext).chain(TYPES.iter().filter(|(_, x)| *x != ext)) {
                dialog = dialog.add_filter(*label, &[*x]);
            }
            dialog.save_file().and_then(|p| p.to_str().map(str::to_string))
        })),
        open_url: Some(Box::new(|url: &str| open_with_system(url))),
        printers: Some(print::discover()),
        print_native: Some(print::submit()),
        ..Default::default()
    }
}

/// The system's file or folder picker for what a macro asks.
fn pick_for_macro(q: &serde_json::Value) -> Option<Vec<String>> {
    let text = |k: &str| q[k].as_str().filter(|t| !t.is_empty());
    let mut dialog = rfd::FileDialog::new();
    if let Some(t) = text("title") {
        dialog = dialog.set_title(t);
    }
    if let Some(folder) = text("folder") {
        dialog = dialog.set_directory(folder);
    }
    if let Some(name) = text("name") {
        dialog = dialog.set_file_name(name);
    }
    // The picker proposes its first filter, so the macro's choice goes first.
    let mut filters: Vec<&serde_json::Value> = q["filters"].as_array().into_iter().flatten().collect();
    let first = q["filter"].as_u64().and_then(|n| usize::try_from(n).ok()).and_then(|n| n.checked_sub(1)).filter(|n| *n < filters.len());
    if let Some(first) = first {
        let chosen = filters.remove(first);
        filters.insert(0, chosen);
    }
    for f in filters {
        let patterns = f["patterns"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str);
        let types: Vec<&str> = patterns.filter_map(|p| p.rsplit_once('.').map(|(_, x)| x)).collect();
        dialog = dialog.add_filter(f["name"].as_str().unwrap_or("*"), if types.is_empty() { &["*"] } else { types.as_slice() });
    }
    let picked = match q["kind"].as_str()? {
        "folder" => vec![dialog.pick_folder()?],
        "saveFile" => vec![dialog.save_file()?],
        _ if q["multiple"] == true => dialog.pick_files()?,
        _ => vec![dialog.pick_file()?],
    };
    Some(picked.iter().filter_map(|p| p.to_str().map(str::to_string)).collect())
}

/// Opens a URL or file with the system's default application.
fn open_with_system(target: &str) {
    // Last line of defence behind `link.open` and the click prompt: the system only ever gets
    // http, https and mailto addresses.
    let celdas_engine::links::LinkKind::External(target) = celdas_engine::links::classify(target) else {
        log::warn!("refused to open {target:?}: only http, https and mailto links are opened");
        return;
    };
    let target = target.as_str();
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(cmd).arg(target).spawn() {
        log::warn!("{cmd} {target}: {e}");
    }
}

/// `celdas --mcp`: an agent started this copy to reach the window that is open. It carries its
/// messages between standard input and output, and opens no window.
fn agent_pipe() {
    if !nodalia_assistant::live::wanted() {
        return;
    }
    let code = match nodalia_assistant::live::stdio("celdas", "Celdas") {
        Ok(()) => 0,
        Err(e) => {
            let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("celdas: {e}\n"));
            1
        }
    };
    std::process::exit(code);
}

fn main() -> eframe::Result<()> {
    agent_pipe();
    // A confined launcher run (`celdas_sandbox::launch_command`) comes before everything else:
    // it opens no window, writes no log, and becomes the program it confines.
    let raw: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = celdas_sandbox::handle_args(&raw) {
        std::process::exit(code);
    }
    // First, so the panic hook and every start-up warning are recorded (`logging`).
    let logger = logging::install();
    // Commands catch their panics (`Session::execute`), but the default hook only prints to
    // standard error; this one sends every panic, caught or not, to the log file too, with a
    // backtrace when RUST_BACKTRACE is set.
    std::panic::set_hook(Box::new(|info| {
        let trace = std::backtrace::Backtrace::capture();
        let report = if trace.status() == std::backtrace::BacktraceStatus::Captured {
            format!("internal error: {info}\n{trace}")
        } else {
            format!("internal error: {info}")
        };
        // Standard error and the log file; standard error alone when RUST_LOG turned errors off.
        if log::log_enabled!(log::Level::Error) {
            log::error!("{report}");
        } else {
            // `eprintln!` panics on a broken stderr pipe, and a panic inside the panic hook aborts.
            let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("celdas: {report}\n"));
        }
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Celdas {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let mut control_port: Option<u16> = std::env::var("CELDAS_CONTROL_PORT").ok().and_then(|p| p.parse().ok());
    let mut control_token: Option<String> = std::env::var("CELDAS_CONTROL_TOKEN").ok();
    let mut sample: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--control" => {
                i += 1;
                control_port = args.get(i).and_then(|p| p.parse().ok());
            }
            "--control-token" => {
                i += 1;
                control_token = args.get(i).cloned();
            }
            "--sample" => {
                i += 1;
                sample = Some(args.get(i).cloned().unwrap_or_else(|| "sales".into()));
            }
            a if a.starts_with("-psn_") => {}
            a => files.push(a.to_string()),
        }
        i += 1;
    }
    // The log file lives in the settings folder, next to the preferences; opened after the
    // arguments, so `--version` leaves no file behind. Records logged until now are written to it
    // first. Runs without preferences (agents' test runs) log to standard error only, so they
    // don't rotate away the user's own logs.
    if let Some(logger) = logger {
        match log_dir().filter(|_| prefs_enabled()) {
            Some(dir) => match logger.attach_dir(&dir) {
                Ok(path) => log::info!("Celdas {}, log file {}", env!("CARGO_PKG_VERSION"), path.display()),
                // Standard error only by now (`attach_dir` gave up on the file); unlike `eprintln!`, never panics.
                Err(e) => log::warn!("no log file: {e}"),
            },
            None => logger.no_file(),
        }
    }
    let mut session = Session::new();
    if let Some(s) = &sample
        && let Err(e) = session.execute("file.new", json!({"sample": s}))
    {
        log::warn!("sample {s}: {e}");
    }
    let mut app = SheetApp::new(session, services());
    app.watch_desktop_theme();
    app.start_update_check();
    let control_port = control_port;
    load_prefs(&mut app);
    app.after_engine(); // Show warnings from the sample.
    // Files named on the command line (a double-click on Windows and Linux) open as File › Open
    // opens them: a password-protected one asks for its password, and errors are shown, not
    // only logged.
    for f in &files {
        app.open_path_in_background(f);
    }
    // Nothing to open, or nothing that did: File › Home, as every Nodalia office app starts, or
    // a blank workbook when Preferences turn that screen off.
    app.start();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Celdas")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([640.0, 420.0])
        .with_app_id("dev.danielmiguelt.Celdas")
        .with_drag_and_drop(true)
        .with_decorations(!app.window_controls);
    if cfg!(target_os = "macos") {
        viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    // Linux and the BSDs: Celdas's own title bar with Nodalia's window controls, unless the
    // preferences ask for the desktop's. Windows: the same bar with caption buttons in its own
    // style, always. macOS keeps its native controls.
    app.linux_desktop = cfg!(all(unix, not(target_os = "macos")));
    app.ndl_window_controls =
        cfg!(windows) || (app.linux_desktop && app.ui.window_controls == celdas_ui_egui::window_controls::WindowControls::Nodalia);
    if app.ndl_window_controls {
        viewport = viewport.with_decorations(false);
    }
    // The drawing the person chose in Preferences; the official one until they do.
    let icon = nodalia_app_icon::Chooser::load(&nodalia_app_icon::apps::CELDAS, config_dir().filter(|_| prefs_enabled()));
    viewport = viewport.with_icon(icon.window_icon());
    let window_builder = viewport.clone();
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(unix)]
    let mut options = options;
    // Intel Macs: Metal's compiler aborts on wgpu's indirect-validation shaders (see graphics.rs).
    #[cfg(target_os = "macos")]
    graphics::configure_indirect_validation(&mut options, graphics::skips_indirect_validation(true, cfg!(target_arch = "x86_64")));
    // winit has no file drag-and-drop on Wayland (only on X11), so dropping files from the file
    // manager showed a "no" cursor. Run through XWayland when it's there; CELDAS_WAYLAND=1
    // keeps the native Wayland backend.
    #[cfg(all(unix, not(target_os = "macos")))]
    if std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty()) && std::env::var_os("CELDAS_WAYLAND").is_none() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            b.with_x11();
        }));
    }
    // Before eframe creates the wgpu instance: Windows starts on DirectX 12, or OpenGL when
    // DirectX 12 has no GPU driver, and never touches Vulkan unless asked (see graphics.rs).
    #[cfg(target_os = "windows")]
    let backend_override = eframe::wgpu::Backends::from_env();
    #[cfg(target_os = "windows")]
    let (options, first_backends) = {
        let mut options = options;
        let backends = graphics::configure(&mut options, backend_override);
        (options, backends)
    };
    #[cfg(target_os = "windows")]
    let retry_options = options.clone();
    // Registered before the event loop starts, so it catches the Finder event that launched us as
    // well as later ones, and on Linux and Windows hands a launch that only names files to the
    // Celdas already running. Lives until the event loop returns; the app creator only borrows it.
    // An automation run (`--control`) keeps a window of its own.
    let opener = match nodalia_open::Config::new("dev.danielmiguelt.Celdas")
        .hand_over(control_port.is_none())
        .handle_quit(true)
        .handle_reopen(true)
        .start(std::env::args_os().skip(1))
    {
        nodalia_open::Launch::Forwarded => return Ok(()),
        nodalia_open::Launch::Run(opener) => opener,
    };
    let opener = &opener;
    // The app waits here until a start gets as far as creating it; a start that fails before
    // (no graphics adapter, device or surface) leaves it here for the next attempt.
    let pending = std::cell::Cell::new(Some((app, icon)));
    let run = |options: eframe::NativeOptions| {
        eframe::run_native(
            "Celdas",
            options,
            Box::new(|cc| {
                let Some((mut app, icon)) = pending.take() else {
                    return Err("the app was already created".into());
                };
                if let Err(e) = icon.install(&cc.egui_ctx) {
                    log::warn!("the app icon was not shown in the system: {e}");
                }
                SheetApp::setup_context_for_language(&cc.egui_ctx, app.ui.dark, app.ui.language);
                if let Some(port) = control_port {
                    match control_server::start(port, control_token.clone(), cc.egui_ctx.clone()) {
                        Ok(rx) => app.control_rx = Some(rx),
                        Err(e) => log::error!("control channel on port {port}: {e}"),
                    }
                }
                let windows = DocWindows::new(&mut app, window_builder.clone(), DocWindows::platform_quits_with_last_window());
                #[allow(unused_variables)]
                let language = app.ui.language;
                Ok(Box::new(App(
                    app,
                    windows,
                    {
                        let ctx = cc.egui_ctx.clone();
                        opener.set_wake(move || ctx.request_repaint());
                        opener.inbox()
                    },
                    #[cfg(target_os = "macos")]
                    None,
                    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "dragonfly", target_os = "netbsd", target_os = "openbsd"))]
                    linux_menu::install(&cc.egui_ctx, std::env::var_os("WAYLAND_DISPLAY").is_some_and(|d| !d.is_empty()), language),
                )))
            }),
        )
    };
    let result = run(options);
    // A graphics error before the app existed: start once more with the other backend (eframe
    // reuses its event loop for the second run). Errors after that, or from winit, are returned.
    #[cfg(target_os = "windows")]
    if let Err(eframe::Error::Wgpu(e)) = &result
        && let Some(app) = pending.take()
        && let Some(backends) = graphics::fallback_backends(backend_override, first_backends)
    {
        log::error!("graphics: the renderer didn't start on {first_backends:?} ({e}); trying {backends:?}");
        pending.set(Some(app));
        let mut options = retry_options;
        graphics::configure_backends(&mut options, backends);
        return run(options);
    }
    result
}

#[cfg(test)]
mod packaging_tests {
    use celdas_engine::io::FileKind;

    /// The text between `start` and `end` that follows each `marker` in `text`, sorted (e.g. the
    /// `xlsb` in `Classes\.xlsb\OpenWithProgids`).
    fn extensions(text: &str, marker: &str, start: &str, end: char) -> Vec<String> {
        let mut v: Vec<String> = text.split(marker).skip(1).filter_map(|s| s.split_once(start)?.1.split(end).next()).map(str::to_string).collect();
        v.sort();
        v
    }

    /// macOS Open With (`CFBundleDocumentTypes`) offers Celdas for the same files as Windows
    /// Open with, and Celdas opens each of them. #321 added `.xlsb` and `.ods` on Windows and
    /// Linux only.
    #[test]
    fn macos_and_windows_offer_the_same_file_types() {
        let plist = include_str!("../../../packaging/macos/Info.plist.in");
        let wxs = include_str!("../../../packaging/windows/celdas.wxs");
        let mac = extensions(plist, "<key>CFBundleTypeExtensions</key>", "<string>", '<');
        let win = extensions(wxs, "Key=\"Software\\Classes\\.", "", '\\');
        assert!(mac.iter().any(|e| e == "xlsx"), "Info.plist.in extensions not found: {mac:?}");
        assert_eq!(mac, win);
        for ext in &mac {
            assert!(FileKind::from_path(&format!("book.{ext}")).is_some(), "Celdas doesn't open .{ext}");
        }
    }
}
