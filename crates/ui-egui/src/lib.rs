//! Celdas's egui frontend: an Excel-style window (title bar with Quick Access Toolbar,
//! ribbon, formula bar, grid, sheet tabs, status bar) over `celdas-engine`.
//!
//! The UI is thin: it reads engine state and acts through [`SheetApp::run`] (engine commands by
//! id). Everything it can do is also reachable over the control channel ([`control`]).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

/// Where this app's releases live, for the in-app updates (`updates_ui`).
#[cfg(not(target_arch = "wasm32"))]
pub const UPDATE_APP: nodalia_update::App =
    nodalia_update::App { name: "Celdas", repo: "getnodalia/celdas", bundle: "Celdas.app", version: env!("CARGO_PKG_VERSION"), edition: None };

#[cfg(not(target_arch = "wasm32"))]
mod assistant;
pub mod backstage;
mod border_preview;
mod cell_pictures;
mod chartcache;
pub mod chartview;
pub mod code_editor;
pub mod control;
pub mod control_ui;
pub mod dialogs;
pub mod dnd;
#[cfg(not(target_arch = "wasm32"))]
pub mod doc_windows;
pub mod editor;
pub mod equation;
mod floating_pictures;
pub mod fonts;
pub mod form_controls;
pub mod formula_bar;
mod formula_locale;
pub mod function_library;
pub mod grid;
pub mod i18n;
pub mod icons;
mod ink;
pub mod keymap;
pub mod keytips;
pub mod macro_ask;
mod macro_bars;
pub mod macro_editor;
mod macro_form;
pub mod macro_ui;
mod nodalia_fonts_policy;
pub mod objects;
pub mod opening;
pub mod outline;
mod own;
pub mod panes;
pub mod paper_view;
pub mod pivot_pane;
pub mod printing;
pub(crate) mod recent_thumbs;
mod regional;
pub mod ribbon;
pub mod selection_glide;
pub mod tabs;
pub mod text_box;
mod text_direction;
pub mod theme;
#[cfg(not(target_arch = "wasm32"))]
mod updates_ui;
pub mod vba_ide;
pub mod widgets;
pub mod window_controls;
mod window_ui;
pub mod wordart;

pub use window_ui::WindowUi;

use std::collections::HashMap;

use celdas_engine::core::{CellRef, RangeRef};
use celdas_engine::{Session, UiRequest};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

pub use control::{ControlRequest, ControlResponse};

mod app;
mod clock;
mod services;
mod state;

pub use clock::{monotonic_ms, now_ms};
pub use services::{Chrome, Inbox, Services};
pub use state::{NoticeKind, OpenWindow, SaveAnswer, SheetView};
pub mod desktop_theme;

fn parse_resize_direction(value: &str) -> Option<egui::ResizeDirection> {
    match value {
        "north" => Some(egui::ResizeDirection::North),
        "south" => Some(egui::ResizeDirection::South),
        "east" => Some(egui::ResizeDirection::East),
        "west" => Some(egui::ResizeDirection::West),
        "northeast" => Some(egui::ResizeDirection::NorthEast),
        "northwest" => Some(egui::ResizeDirection::NorthWest),
        "southeast" => Some(egui::ResizeDirection::SouthEast),
        "southwest" => Some(egui::ResizeDirection::SouthWest),
        _ => None,
    }
}

/// Persisted UI preferences.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiState {
    /// The manual preference, retained when following the system appearance.
    pub dark: bool,
    pub system_theme: bool,
    pub ribbon_tab: String,
    pub ribbon_collapsed: bool,
    pub formula_bar_expanded: bool,
    /// Lines the expanded formula bar shows: the height its bottom edge was last dragged to.
    /// Expanding it again (the chevron, Ctrl+Shift+U) returns to that height.
    pub formula_bar_lines: usize,
    pub status_bar: bool,
    /// Motion in the UI: the selection outline glides to a new selection (View ▸ Animations).
    pub animations: bool,
    /// Enable AutoComplete for cell values (File ▸ Options ▸ Editing): typed text is completed
    /// from the one matching entry in the same column.
    pub autocomplete: bool,
    /// Tint the active cell's whole row (File ▸ Options ▸ General), on every sheet and workbook, so
    /// the eye keeps its place across a wide table. A preference: nothing goes into the file.
    pub highlight_active_row: bool,
    /// Show File › Home when Celdas starts with nothing to open (File › Preferences › General),
    /// as the other Nodalia office apps do; off, it starts on a blank workbook.
    pub start_screen: bool,
    /// Show a picture of each workbook in the recent lists (File › Preferences › General); off,
    /// they show the file icon.
    pub recent_thumbnails: bool,
    /// AutoSave (the title-bar switch): save saved-to-file .xlsx workbooks shortly after every
    /// change. A preference like the rest of this struct — it stays on across restarts (#1901).
    pub autosave: bool,
    /// Let TRANSLATE, DETECTLANGUAGE and COPILOT ask the AI model chosen in Preferences. Off by
    /// default: the text of the cells goes to that provider.
    pub ai_functions: bool,
    /// Let WEBSERVICE fetch web addresses. Off by default: the address goes to that server.
    pub web_functions: bool,
    /// How many recent workbooks File › Home remembers.
    pub recent_limit: usize,
    /// How fast the wheel scrolls the sheet, in percent of the system's own speed.
    pub wheel_speed: u16,
    pub recent: Vec<String>,
    /// One-shot keytip request for a ribbon control: set when a keytip action resolves to
    /// [`keytips::Action::Control`], consumed (and cleared) by the control's render site.
    #[serde(skip)]
    pub keytip_invoke: Option<&'static str>,
    /// A keytip control request for the next frame: its tab was switched to this frame, so its
    /// control is drawn only then.
    #[serde(skip)]
    pub keytip_invoke_next: Option<&'static str>,
    /// Interface language. English by default (so tests and headless renders never depend on the
    /// host's locale); the desktop app starts from [`i18n::Language::system`] when `ui.json` has
    /// no usable language (see [`i18n::saved_language`]). An unknown saved value reads as English
    /// rather than failing the whole `UiState`.
    #[serde(deserialize_with = "i18n::lenient")]
    pub language: i18n::Language,
    /// The region numbers, dates and money are typed and shown in, as a tag (`es-ES`); empty
    /// follows the system. Applied by [`SheetApp::apply_region`].
    pub region: String,
    /// Interface size in percent on top of the desktop's scale (100 = Auto), applied as egui's
    /// zoom factor so the ribbon, menus, dialogs and grid grow together. Kept within
    /// [`INTERFACE_SCALE_MIN`]..=[`INTERFACE_SCALE_MAX`]; a malformed saved value reads as 100.
    #[serde(deserialize_with = "lenient_interface_scale")]
    pub interface_scale: u16,
    /// Linux and the BSDs: Nodalia's window controls in Celdas's own title bar, or the desktop's
    /// (File › Options › General). Takes effect at the next start.
    pub window_controls: window_controls::WindowControls,
}

/// The recent workbooks and the wheel speed Preferences accepts.
pub const RECENT_RANGE: std::ops::RangeInclusive<usize> = 5..=50;
pub const WHEEL_RANGE: std::ops::RangeInclusive<u16> = 25..=300;

pub const INTERFACE_SCALE_MIN: u16 = 75;
pub const INTERFACE_SCALE_MAX: u16 = 200;

/// A requested interface size, rounded and clamped to the supported range; `None` when it isn't
/// a finite number.
pub fn clamp_interface_scale(percent: f64) -> Option<u16> {
    percent.is_finite().then(|| percent.round().clamp(INTERFACE_SCALE_MIN as f64, INTERFACE_SCALE_MAX as f64) as u16)
}

fn lenient_interface_scale<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let v = Json::deserialize(d)?;
    Ok(v.as_f64().and_then(clamp_interface_scale).unwrap_or(100))
}

impl Default for UiState {
    fn default() -> Self {
        UiState {
            dark: false,
            system_theme: false,
            ribbon_tab: "Home".into(),
            ribbon_collapsed: false,
            formula_bar_expanded: false,
            formula_bar_lines: formula_bar::MAX_LINES,
            status_bar: true,
            animations: true,
            autocomplete: true,
            highlight_active_row: false,
            start_screen: true,
            recent_thumbnails: true,
            autosave: false,
            ai_functions: false,
            web_functions: false,
            recent_limit: 20,
            wheel_speed: 100,
            recent: vec![],
            keytip_invoke: None,
            keytip_invoke_next: None,
            language: i18n::Language::En,
            region: String::new(),
            interface_scale: 100,
            window_controls: window_controls::WindowControls::default(),
        }
    }
}

impl UiState {
    /// The state saved by an earlier run, as the app starts with it. The ribbon tab is written to
    /// the preferences but not restored: Excel opens on Home every launch, so a contextual tab
    /// (Table Design) cannot come back with nothing selected to justify it.
    pub fn at_startup(mut self) -> Self {
        self.ribbon_tab = "Home".into();
        self
    }

    pub fn theme_preference(&self) -> egui::ThemePreference {
        if self.system_theme {
            egui::ThemePreference::System
        } else if self.dark {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        }
    }

    /// The zoom factor for the interface size preference.
    pub fn zoom_factor(&self) -> f32 {
        clamp_interface_scale(self.interface_scale as f64).unwrap_or(100) as f32 / 100.0
    }

    /// Remembers `path` as the workbook opened last.
    pub fn remember(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_string());
        self.recent.truncate(self.recent_limit.clamp(*RECENT_RANGE.start(), *RECENT_RANGE.end()));
    }

    /// What a wheel movement is multiplied by.
    pub fn wheel_factor(&self) -> f32 {
        f32::from(self.wheel_speed.clamp(*WHEEL_RANGE.start(), *WHEEL_RANGE.end())) / 100.0
    }

    pub fn theme_mode(&self) -> &'static str {
        if self.system_theme {
            "system"
        } else if self.dark {
            "dark"
        } else {
            "light"
        }
    }
}

/// A dismissible bar under the ribbon, in the spirit of Excel's message bar. Used to tell the
/// user what an opened file carried that Celdas handled differently (e.g. preserved macros).
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub kind: NoticeKind,
    /// Optional button: `(label, dialog name)` — opens that dialog when clicked.
    pub action: Option<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Perf {
    pub frame_ms: f64,
    pub grid_ms: f64,
    pub fps: f64,
    last: f64,
}

/// The two ends of the channel the AI answers travel on.
#[cfg(not(target_arch = "wasm32"))]
type AiAnswers = (std::sync::mpsc::Sender<(String, Result<String, String>)>, std::sync::mpsc::Receiver<(String, Result<String, String>)>);

pub struct SheetApp {
    pub session: Session,
    pub ui: UiState,
    /// The desktop app on Linux and the BSDs, where Celdas can draw its own window controls.
    pub linux_desktop: bool,
    /// The window has no OS decorations and Celdas draws Nodalia's window controls.
    pub ndl_window_controls: bool,
    /// The window chrome to draw (see [`Chrome`]).
    pub chrome: Chrome,
    /// Scroll position per (window id, sheet uid): each sheet keeps its own when sheets are
    /// inserted, deleted or moved.
    pub views: HashMap<(u64, u64), SheetView>,
    pub editor: Option<editor::EditState>,
    pub text_box_editor: Option<text_box::EditState>,
    pub dialog: Option<dialogs::Dialog>,
    /// The Zoom dialog's components, while it is open.
    zoom_view: Option<Box<dialogs::ZoomView>>,
    /// The components of an open form that has moved to Nodui's own.
    own_form: Option<Box<dialogs::OwnForm>>,
    /// The filter menu's lists: its values, its date tree and "Select All".
    filter_list: Option<Box<grid::filter_list::FilterList>>,
    filter_tree: Option<Box<grid::filter_list::FilterList>>,
    filter_all: Option<Box<grid::filter_list::FilterList>>,
    /// The filter menu's buttons: sorting above, clearing and applying below.
    filter_sort: Option<Box<grid::button_strip::ButtonStrip>>,
    filter_ok: Option<Box<grid::button_strip::ButtonStrip>>,
    filter_presets: grid::menus::PresetLists,
    filter_search: Option<Box<grid::search_box::SearchBox>>,
    object_list: Option<Box<panes::object_list::ObjectList>>,
    watch_add: Option<Box<grid::button_strip::ButtonStrip>>,
    comment_cards: std::collections::HashMap<String, panes::CommentCard>,
    pane_controls: grid::single::Controls,
    /// The buttons that close the dialog in front.
    dialog_footer: grid::single::Controls,
    watch_table: Option<Box<panes::watch_table::WatchTable>>,
    /// The File tab's Backstage view, when open (UI-only; replaces the ribbon, grid and tabs).
    pub backstage: Option<backstage::Backstage>,
    /// The Start screen shows because no workbook has been opened yet (see [`SheetApp::start`]).
    starting: bool,
    /// The VBA editor, when open (UI-only; takes the window below the title bar like File does).
    pub ide: Option<Box<vba_ide::Ide>>,
    pub message: Option<(String, String)>,
    pub toast: Option<(String, f64)>,
    /// Dismissible info bar under the ribbon (open-time notices).
    pub notice: Option<Notice>,
    pub services: Services,
    pub printing: printing::State,
    print_feedback_seen: Option<printing::Feedback>,
    /// Synthetic input from agents, one batch per step (drags need several steps).
    pub synthetic: std::collections::VecDeque<Vec<egui::Event>>,
    /// The front synthetic batch was injected into `RawInput` but no `ui` pass has applied it
    /// yet. eframe retains that unconsumed input across hidden logic-only ticks; the flag makes
    /// the hook offer it once and asks for a hidden paint until a UI pass applies it.
    pub(crate) synthetic_pending: bool,
    /// `cumulative_pass_nr` when the front batch was last injected. A completed egui pass that
    /// did not apply it (the font gate's early return) consumed the events with `begin_pass`
    /// without reaching input handling, so the hook must offer the same step again.
    pub(crate) synthetic_injected_at_pass: Option<u64>,
    pub control_rx: Option<std::sync::mpsc::Receiver<ControlRequest>>,
    pub grid: grid::GridState,
    pub perf: Perf,
    pub fonts_ready: bool,
    fonts_set: bool,
    /// Test harness set: rebuilds use the deterministic pinned font set instead of the host scan.
    prepared_fonts: bool,
    /// Workbook fonts bound into the current font set; a change rebinds (installed fonts only).
    fonts_bound: Vec<String>,
    /// The open workbooks' (uid, revision), folded, that `fonts_bound` was computed for, so the
    /// style tables are walked only when a workbook changes.
    fonts_seen: (u64, u64),
    /// Set while a font-set change is pending activation: skip this frame's paint, like the
    /// startup `fonts_ready` gate (egui applies new definitions at the next pass).
    fonts_rebind: bool,
    /// Han face order the installed fonts were built with; a language switch rebuilds the fonts
    /// only when it changes this (see `theme::HanOrder`).
    fonts_han: Option<theme::HanOrder>,
    effective_dark: bool,
    /// The desktop's light/dark choice, watched while the app runs (Linux has no winit answer).
    desktop_theme: desktop_theme::DesktopTheme,
    /// The last answer [`desktop_theme`] gave, so a frame that asks costs nothing.
    desktop_dark: Option<bool>,
    pub name_box: Option<String>,
    /// Transient ribbon keyboard navigation; never saved with UI preferences.
    pub keytips: keytips::KeyTips,
    pub(crate) shots: control::Shots,
    /// Monotonic epoch of [`control::CaptureGeometry`]: any resize/DPI/zoom/surface change bumps
    /// it, including a change back to an earlier value, so a capture taken in another layout is
    /// never saved against the current geometry.
    pub(crate) capture_epoch: u64,
    /// The geometry `capture_epoch` describes; `None` before the first frame.
    pub(crate) capture_geometry: Option<control::CaptureGeometry>,
    /// The recorded geometry came from a native `RawInput` frame (see `raw_input_hook`). When
    /// false (a bare test/embedder that never runs the hook) capture code falls back to egui's
    /// current input instead of reusing a stale recorded value.
    pub(crate) capture_geometry_from_raw: bool,
    /// The floating object selected on the sheet (chart, picture, shape, equation or slicer).
    pub selected_object: Option<celdas_engine::model::ObjRef>,
    /// Rendered charts kept between frames ([`chartcache`]).
    pub(crate) chart_cache: std::sync::Mutex<chartcache::ChartCache>,
    /// File › Home and Open: a picture of each recent workbook.
    /// The workbook being read in the background, if any.
    pub opening: opening::Openings,
    pub(crate) stats_cache: std::cell::RefCell<tabs::StatsCache>,
    pub(crate) recent_thumbs: recent_thumbs::RecentThumbs,
    /// The system clipboard's text when Celdas last copied without publishing to it (a
    /// control-channel or MCP `edit.copy`/`edit.cut`). While the system clipboard still holds this
    /// text, Celdas's copy is the newer one and Paste uses it.
    clipboard_text_at_copy: Option<String>,
    /// The system clipboard's text right after Celdas's last cut (the published text, or the
    /// text noted for an unpublished cut); `None` after a copy, or once the clipboard is seen
    /// holding other text. Once the cut has been pasted, Paste leaves this text alone.
    cut_text: Option<String>,
    /// A run of Tabs: (doc uid, sheet, column it started in, cell the last Tab landed on).
    /// Enter on that cell goes to the next row in the starting column, as in Excel (#911).
    tab_run: Option<(u64, usize, u32, CellRef)>,
    /// Automate › Macros: relative recording, recent macros, a macro's question.
    pub macros: macro_ui::MacroUi,
    pub started: f64,
    /// Every unsaved workbook has been answered for quitting (or `app.quit` asked): the next
    /// window close goes through.
    pub allow_close: bool,
    /// Linux/BSD: the window has no system frame; the title bar draws minimize, maximize and
    /// close, and the window resizes from its edges (`ribbon::window_frame`).
    pub window_controls: bool,
    viewport_commands: Vec<egui::ViewportCommand>,
    /// A quit question is waiting in the active window: [`doc_windows`] brings its native window
    /// to the front, also when the app is hidden or the window minimized (a Dock quit).
    pub bring_forward: bool,
    /// View › Switch Windows opens its list on the next frame the View tab draws (asked for by a
    /// key tip, the command search or a menu, possibly while another tab was showing).
    pub(crate) open_switch_windows: bool,
    /// The window whose interface state the per-window fields above hold (see [`WindowUi`]).
    ui_window: Option<u64>,
    /// The other windows' interface state, by window id.
    parked: HashMap<u64, WindowUi>,
    /// Each window is a native window of its own ([`doc_windows`] on the desktop): a window's
    /// close button closes that window, and quitting is asked for separately. Without it (web,
    /// tests, embedding hosts) one window shows the active workbook window, and its close button
    /// quits.
    pub native_windows: bool,
    /// View › Arrange All's layout and windows, waiting for the native windows to move.
    pub arrange_windows: Option<(String, Vec<u64>)>,
    /// The update check, the startup prompt and a running self-update (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    updates_rt: updates_ui::Runtime,
    /// The AI assistant chat, made the first time it is asked for (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) assistant: Option<nodalia_assistant::Assistant>,
    /// The documents with the assistant\'s chat open: the chat is one for the app, but whether it
    /// shows belongs to the document in front, so another document starts with it closed.
    #[cfg(not(target_arch = "wasm32"))]
    assistant_open_docs: std::collections::HashSet<u64>,
    /// Answers of the AI model to the questions worksheet functions asked (key, answer).
    #[cfg(not(target_arch = "wasm32"))]
    ai_answers: AiAnswers,
}

/// Strips the engine's error prefixes for message boxes.
pub fn clean_error(e: &str) -> String {
    if let Some(rest) = e.split_once("`: ").map(|(_, r)| r) {
        return rest.to_string();
    }
    e.to_string()
}

pub fn cell(r: u32, c: u32) -> CellRef {
    CellRef::new(r, c)
}

#[cfg(test)]
mod viewport_command_tests {
    use super::parse_resize_direction;

    #[test]
    fn resize_direction_parser_accepts_all_edges_and_rejects_unknown_values() {
        for name in ["north", "south", "east", "west", "northeast", "northwest", "southeast", "southwest"] {
            assert!(parse_resize_direction(name).is_some(), "{name}");
        }
        assert!(parse_resize_direction("middle").is_none());
    }

    #[test]
    fn window_commands_queue_viewport_commands_without_a_workbook() {
        use egui::ViewportCommand;
        let mut a = crate::SheetApp::new(celdas_engine::Session::new(), crate::Services::default());
        for (id, params, expected) in [
            ("ui.window.minimize", serde_json::json!({}), ViewportCommand::Minimized(true)),
            ("ui.window.maximize", serde_json::json!({"on": true}), ViewportCommand::Maximized(true)),
            ("ui.window.close", serde_json::json!({}), ViewportCommand::Close),
            ("ui.window.beginResize", serde_json::json!({"direction": "east"}), ViewportCommand::BeginResize(egui::ResizeDirection::East)),
        ] {
            assert!(a.run(id, params).is_ok(), "{id} should route without a workbook");
            assert!(a.viewport_commands.contains(&expected), "{id} queues {expected:?}");
        }
        assert!(a.run("ui.window.beginResize", serde_json::json!({"direction": "diagonal"})).is_err());
    }
}
