//! File tab Backstage view (#174): a full-window page that replaces the ribbon, formula bar, grid
//! and sheet tabs until Esc or the back arrow returns to the sheet.
//!
//! A navigation column on the left picks a page (Home, New, Open, Info, Save As, Print, Export,
//! Options, Account); Save and Close act at once. Every action runs an existing command through
//! [`SheetApp::run`] or an existing dialog through [`SheetApp::open_dialog`]; the state here is
//! UI-only and never saved. Recent workbooks are listed by path, with when each was last changed:
//! that is asked of the file system on a thread of its own, never while drawing, and only the
//! files' metadata is read. No workbook is opened until the user picks one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Align2, Key, Modifiers, Rect, RichText, Ui, pos2, vec2};
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::i18n::{self, Language};
use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use nodalia_theme::{office, office_file as file, office_home};

mod options;
mod print;
mod thumbs;

use options::{options, platform};
use print::print;

/// A Backstage page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    New,
    Open,
    Info,
    SaveAs,
    Print,
    Export,
    Options,
    Account,
}

impl Page {
    pub const ALL: [Page; 9] = [Page::Home, Page::New, Page::Open, Page::Info, Page::SaveAs, Page::Print, Page::Export, Page::Options, Page::Account];

    /// The id `ui.backstage` and `ui.dialog {"name": "backstage", "page": …}` take.
    pub fn id(self) -> &'static str {
        match self {
            Page::Home => "home",
            Page::New => "new",
            Page::Open => "open",
            Page::Info => "info",
            Page::SaveAs => "saveAs",
            Page::Print => "print",
            Page::Export => "export",
            Page::Options => "options",
            Page::Account => "account",
        }
    }

    /// Whether the page is about the open workbook, so there is none without one.
    fn needs_doc(self) -> bool {
        matches!(self, Page::Info | Page::SaveAs | Page::Print | Page::Export)
    }

    pub fn parse(id: &str) -> Option<Page> {
        let id = id.trim();
        Page::ALL.into_iter().find(|p| p.id().eq_ignore_ascii_case(id))
    }

    /// English label (navigation entry and page heading); translated when drawn.
    pub fn label(self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::New => "New",
            Page::Open => "Open",
            Page::Info => "Info",
            Page::SaveAs => "Save As",
            Page::Print => "Print",
            Page::Export => "Export",
            Page::Options => "Preferences",
            Page::Account => "Account",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Page::Home => Icon::Home,
            Page::New => Icon::NewFile,
            Page::Open => Icon::OpenFolder,
            Page::Info => Icon::Info,
            Page::SaveAs => Icon::Save,
            Page::Print => Icon::Print,
            Page::Export => Icon::Share,
            Page::Options => Icon::Settings,
            Page::Account => Icon::Info,
        }
    }
}

/// Document properties shown on the Info page: (`file.properties` key, label).
const PROPERTIES: [(&str, &str); 6] = [
    ("title", "Title"),
    ("subject", "Subject"),
    ("author", "Author"),
    ("company", "Company"),
    ("keywords", "Keywords"),
    ("description", "Description"),
];

/// The open Backstage view.
#[derive(Clone, Debug)]
pub struct Backstage {
    pub page: Page,
    /// Info: property drafts while a field is being edited (committed when it loses focus).
    props: [String; 6],
    /// Focus at the end of the previous frame, before egui clears it on Esc.
    text_edit_focused: bool,
    /// Print: the whole workbook rather than the active sheet.
    pub print_all: bool,
    /// Print: fit each sheet on one page.
    pub fit_to_page: bool,
    /// Print: the previewed page (0-based).
    preview_page: usize,
    /// Print: the preview for (document, revision, whole workbook, fit to page).
    preview: Option<((u64, u64, bool, bool), Json)>,
    /// Save As: the chosen file type (an extension from [`SAVE_TYPES`]).
    pub save_format: &'static str,
    /// Home: the filter, the search and what is known of the recent files.
    home: office_home::State,
    /// Open: when the recent workbooks were last changed.
    recent: RecentFiles,
    /// Preferences: the pane being shown (an id from [`options::PANES`]).
    options_pane: &'static str,
}

/// Save As file types: (extension, label). The first is the workbook itself; the others are
/// exports that leave the workbook's own file and unsaved state alone.
pub const SAVE_TYPES: [(&str, &str); 5] = [
    ("xlsx", "Excel Workbook (*.xlsx)"),
    ("cel", "Celdas Workbook (*.cel)"),
    ("csv", "CSV UTF-8 (Comma delimited) (*.csv)"),
    ("html", "Web Page (*.html)"),
    ("pdf", "PDF (*.pdf)"),
];

impl Backstage {
    pub fn new(page: Page) -> Backstage {
        Backstage {
            page,
            props: Default::default(),
            text_edit_focused: false,
            print_all: false,
            fit_to_page: false,
            preview_page: 0,
            preview: None,
            save_format: "xlsx",
            home: office_home::State::default(),
            recent: RecentFiles::default(),
            options_pane: options::PANES[0].0,
        }
    }

    /// Shows a Preferences pane by id; an unknown id leaves the pane as it is.
    pub fn set_options_pane(&mut self, id: &str) {
        if let Some((pane, ..)) = options::PANES.iter().find(|(pane, ..)| *pane == id) {
            self.options_pane = pane;
        }
    }
}

/// What a click asked for, applied after drawing.
#[derive(Default)]
struct Outcome {
    close: bool,
    page: Option<Page>,
}

/// The colours and fonts of the shared office File view, from the current theme.
fn look(t: &Tokens) -> office::Look {
    office::Look::new(theme::palette_of(t)).with_bold(egui::FontFamily::Name(theme::UI_BOLD.into()))
}

/// Ids of the navigation rows that act at once instead of opening a page.
const SAVE: &str = "save";
const CLOSE: &str = "close";

/// Draws the Backstage view in place of the ribbon, formula bar, grid and sheet tabs: the office
/// apps' shared File view (`nodalia_theme::office`), with Celdas's pages inside it.
pub fn show(app: &mut SheetApp, ui: &mut Ui) {
    let Some(mut bs) = app.backstage.take() else { return };
    let ctx = ui.ctx().clone();
    // Esc inside a text field leaves the field; it closes the view only from outside one.
    let typing = bs.text_edit_focused;
    let t = Tokens::get(&ctx);
    let look = look(&t);
    let lang = app.ui.language;
    let mut out = Outcome::default();
    let item = |page: Page| office::Entry::item(page.id(), lang.tr(page.label()), icons::ndl_name(page.icon()));
    // The Start screen has no workbook behind it: nothing to go back to, and only the pages that
    // open or create one, as in Lámina.
    let has_doc = app.session.active().is_some();
    if !has_doc && bs.page.needs_doc() {
        bs.page = Page::Home;
    }
    let mut top = vec![item(Page::Home), item(Page::New), item(Page::Open)];
    if has_doc {
        top.extend([
            office::Entry::Separator,
            item(Page::Info),
            office::Entry::item(SAVE, lang.tr("Save"), icons::ndl_name(Icon::Save)),
            item(Page::SaveAs),
            item(Page::Print),
            item(Page::Export),
            office::Entry::item(CLOSE, lang.tr("Close"), icons::ndl_name(Icon::Close)),
        ]);
    }
    let nav = office::Nav {
        back: if has_doc { lang.tr("Back") } else { "" },
        top,
        // Account sits just above Preferences.
        bottom: vec![item(Page::Account), item(Page::Options)],
        selected: Some(bs.page.id()),
    };
    let picked = office::file_view(ui, &look, &nav, |ui| {
        // Home opens with the last workbook instead of a title, and uses the whole island.
        if bs.page == Page::Home {
            home(app, ui, &mut bs, &mut out);
            return;
        }
        office::page(ui, &look, lang.tr(bs.page.label()), |ui| match bs.page {
            Page::Home => {}
            Page::New => new_page(app, ui, &mut out),
            Page::Open => open_page(app, ui, &mut bs, &mut out),
            Page::Info => info(app, ui, &mut bs),
            Page::SaveAs => save_as(app, ui, &mut bs, &mut out),
            Page::Print => print(app, ui, &mut bs, &mut out),
            Page::Export => export(app, ui, &mut out),
            Page::Options => options(app, ui, &mut bs.options_pane),
            Page::Account => account(app, ui),
        });
    });
    match picked.as_deref() {
        Some(office::BACK) => out.close = true,
        Some(SAVE) => save(app, &mut out),
        Some(CLOSE) => {
            // A cell still being edited is part of the workbook; Close keeps the unsaved prompt.
            if app.commit_edit(0, 0, false, false) {
                app.run_or_alert("file.close", json!({}));
                out.close = true;
            }
        }
        Some(id) => out.page = Page::parse(id).or(out.page),
        None => {}
    }
    bs.text_edit_focused = ctx.text_edit_focused();
    if !typing
        && has_doc
        && app.dialog.is_none()
        && app.message.is_none()
        && !app.opening.busy()
        && !egui::Popup::is_any_open(&ctx)
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        out.close = true;
    }
    if let Some(page) = out.page {
        bs.page = page;
    }
    // A command run from a page may itself have opened (or replaced) the view; keep that.
    if out.close {
        app.backstage = None;
    } else if app.backstage.is_none() {
        app.backstage = Some(bs);
    }
}

/// Save: saves a workbook that has a file and returns to the sheet; a new workbook goes to the
/// Save As page first, like Excel's.
fn save(app: &mut SheetApp, out: &mut Outcome) {
    if !app.commit_edit(0, 0, false, false) {
        return;
    }
    if app.session.active().is_some_and(|d| d.path.is_some()) {
        app.run_or_alert("file.save", json!({}));
        out.close = true;
    } else {
        out.page = Some(Page::SaveAs);
    }
}

// ---------------------------------------------------------------- shared pieces

/// A section of a page: its translated heading, `body`, and the space before the next one.
fn group(ui: &mut Ui, lang: Language, title: &str, body: impl FnOnce(&mut Ui)) {
    let t = Tokens::get(ui.ctx());
    office::section(ui, &look(&t), lang.tr(title), body);
}

fn dim(ui: &mut Ui, text: &str) {
    let t = Tokens::get(ui.ctx());
    office::hint(ui, &look(&t), text);
}

/// The page's main command (Print, Browse…): filled with the accent.
fn primary(ui: &mut Ui, icon: Icon, label: &str, enabled: bool) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    file::button(ui, &look(&t), icons::ndl_name(icon), label, file::ButtonKind::Primary, enabled)
}

/// A secondary command beside or under the main one.
fn quiet(ui: &mut Ui, icon: &str, label: &str) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    file::button(ui, &look(&t), icon, label, file::ButtonKind::Quiet, true)
}

/// A card for one choice among several (icon, title, one-line description).
fn action_row(ui: &mut Ui, icon: &str, title: &str, detail: &str) -> egui::Response {
    let t = Tokens::get(ui.ctx());
    file::action(ui, &look(&t), &file::Action::new(icon, title, detail))
}

/// The open workbook at the top of a page: its name and where it is saved.
fn summary(app: &SheetApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let lang = app.ui.language;
    let Some(d) = app.session.active() else { return };
    let place = d.path.clone().unwrap_or_else(|| lang.tr("Not saved yet").to_string());
    file::summary(ui, &look(&t), icons::ndl_name(Icon::Book), &d.display_title(), &place);
}

/// The language the built-in samples are written in: Spanish in a Spanish interface, else English.
fn sample_lang(lang: Language) -> celdas_engine::sample::Lang {
    if lang == Language::Es { celdas_engine::sample::Lang::Es } else { celdas_engine::sample::Lang::En }
}

/// Starts a workbook from the built-in sample `name`, or a blank one, and closes the view.
fn start_from(app: &mut SheetApp, out: &mut Outcome, name: Option<&str>) {
    let params = match name {
        None => json!({"reuseBlank": true}),
        Some(name) => {
            let spanish = sample_lang(app.ui.language) == celdas_engine::sample::Lang::Es;
            json!({"sample": name, "lang": if spanish { "es" } else { "en" }})
        }
    };
    app.run_or_alert("file.new", params);
    out.close = true;
}

/// Blank workbook and the built-in samples.
fn new_tiles(app: &mut SheetApp, ui: &mut Ui, out: &mut Outcome) {
    let lang = app.ui.language;
    let t = Tokens::get(ui.ctx());
    let samples = celdas_engine::sample::SAMPLES;
    // Thumbnail 0 is the blank workbook; thumbnail k is sample k - 1.
    let draws: Vec<_> = (0..=samples.len())
        .map(|k| {
            move |p: &egui::Painter, r: Rect| {
                thumbs::draw(p, r, &t, k.checked_sub(1).and_then(|i| samples.get(i)).map(|(id, _)| *id));
            }
        })
        .collect();
    let sample_lang = sample_lang(lang);
    let sample_titles: Vec<String> = samples.iter().map(|(name, _)| celdas_engine::sample::title_in(name, sample_lang)).collect();
    let names: Vec<&str> = std::iter::once(lang.tr("Blank workbook")).chain(sample_titles.iter().map(String::as_str)).collect();
    let list: Vec<office::Template> = names.iter().zip(&draws).map(|(name, draw)| office::Template { name, draw }).collect();
    match office::templates(ui, &look(&t), &list) {
        Some(0) => start_from(app, out, None),
        Some(i) => {
            if let Some((name, _)) = samples.get(i - 1) {
                start_from(app, out, Some(name));
            }
        }
        None => {}
    }
}

/// File name and folder of a recent path, split as text.
fn split_path(path: &str) -> (String, String) {
    let p = std::path::Path::new(path);
    let name = p.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or(path).to_string();
    let folder = p.parent().and_then(std::path::Path::to_str).unwrap_or("").to_string();
    (name, folder)
}

/// Recent workbooks, newest first, each with when it was last changed. Opening one is the user's
/// explicit choice.
fn recent_list(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage, out: &mut Outcome) {
    let t = Tokens::get(ui.ctx());
    let lang = app.ui.language;
    let paths = app.ui.recent.clone();
    // What the file system has said so far; the rest arrives in later frames (see `RecentFiles`).
    let known = if paths.is_empty() { HashMap::new() } else { bs.recent.known(ui.ctx(), &app.ui.recent) };
    let now = crate::now_ms() / 1000.0;
    let rows: Vec<(String, String, String)> = paths
        .iter()
        .map(|path| {
            let (name, folder) = split_path(path);
            let when = match known.get(path) {
                Some(Modified::At(seconds)) => age(lang, now - seconds),
                Some(Modified::Unknown) => lang.tr("Not available").to_string(),
                None => String::new(),
            };
            (name, folder, when)
        })
        .collect();
    app.recent_thumbs.begin(ui.ctx(), app.ui.recent_thumbnails);
    let list: Vec<office::Recent> = rows
        .iter()
        .zip(&paths)
        .map(|((name, folder, when), path)| office::Recent { name, folder, when, path, thumb: app.recent_thumbs.get(ui.ctx(), path) })
        .collect();
    // The web build has no files to ask about, so it shows no Modified column.
    let modified = (!cfg!(target_arch = "wasm32")).then(|| lang.tr("Modified"));
    let picked = office::recents_with(
        ui,
        &look(&t),
        &list,
        lang.tr("No recent workbooks yet."),
        modified,
        app.ui.recent_thumbnails && !cfg!(target_arch = "wasm32"),
    );
    if let Some(path) = picked.and_then(|i| paths.get(i)) {
        open_recent(app, out, path);
    }
}

fn open_recent(app: &mut SheetApp, out: &mut Outcome, path: &str) {
    app.open_path_in_background(path);
    if app.session.active().and_then(|d| d.path.as_deref()) == Some(path) {
        out.close = true;
    }
}

/// What the file system said about a recent workbook.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Modified {
    /// When it was last changed, in seconds since 1970.
    At(f64),
    /// It can't be reached: moved, deleted, or on a drive that is away.
    Unknown,
}

/// One thread at a time asks about recent workbooks, so a drive that never answers holds up one
/// thread, not one for every time the view is opened.
static ASKING: AtomicBool = AtomicBool::new(false);

/// When the listed workbooks were last changed, as far as the file system has answered.
///
/// Asking can take long (a network drive that is asleep, a share that is away), so it is never
/// done while drawing: a thread asks, and the list shows each answer as it comes back. Only the
/// files' metadata is read. A view opened anew asks anew.
#[derive(Clone, Debug, Default)]
pub struct RecentFiles {
    /// The list the answers are for.
    asked: Vec<String>,
    found: Arc<Mutex<HashMap<String, Modified>>>,
}

impl RecentFiles {
    /// What is known this frame about the files in `recent`; starts asking when the list is new.
    fn known(&mut self, ctx: &egui::Context, recent: &[String]) -> HashMap<String, Modified> {
        if self.asked != recent && !ASKING.swap(true, Ordering::SeqCst) {
            self.asked = recent.to_vec();
            if !ask(ctx.clone(), recent.to_vec(), self.found.clone()) {
                ASKING.store(false, Ordering::SeqCst);
            }
        }
        self.found.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Starts the thread that asks. Returns whether it started.
#[cfg(not(target_arch = "wasm32"))]
fn ask(ctx: egui::Context, paths: Vec<String>, found: Arc<Mutex<HashMap<String, Modified>>>) -> bool {
    /// Lets the next list ask, however the thread ends.
    struct Done;
    impl Drop for Done {
        fn drop(&mut self) {
            ASKING.store(false, Ordering::SeqCst);
        }
    }
    let asking = std::thread::Builder::new().name("celdas-recent-files".into()).spawn(move || {
        let _done = Done;
        for path in paths {
            let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
            let answer = changed.map_or(Modified::Unknown, |since| Modified::At(since.as_secs_f64()));
            found.lock().unwrap_or_else(PoisonError::into_inner).insert(path, answer);
            ctx.request_repaint();
        }
    });
    asking.is_ok()
}

/// The web build has no file system to ask.
#[cfg(target_arch = "wasm32")]
fn ask(_ctx: egui::Context, _paths: Vec<String>, _found: Arc<Mutex<HashMap<String, Modified>>>) -> bool {
    false
}

/// How long ago, in words. The clock's time zone isn't known here, so the list tells ages rather
/// than dates, which could be a day out. From two days on the counts are never one, so each
/// language needs one form of "days", "weeks", "months" and "years".
fn age(lang: Language, seconds: f64) -> String {
    const DAY: f64 = 86_400.0;
    let s = if seconds.is_finite() { seconds.max(0.0) } else { 0.0 };
    let counted = |pattern: &str, n: f64| lang.tr(pattern).replace("{n}", &(n.floor() as u64).to_string());
    if s < 60.0 {
        lang.tr("Just now").to_string()
    } else if s < 3600.0 {
        counted("{n} min ago", s / 60.0)
    } else if s < DAY {
        counted("{n} h ago", s / 3600.0)
    } else if s < 2.0 * DAY {
        lang.tr("Yesterday").to_string()
    } else if s < 14.0 * DAY {
        counted("{n} days ago", s / DAY)
    } else if s < 61.0 * DAY {
        counted("{n} weeks ago", s / (7.0 * DAY))
    } else if s < 731.0 * DAY {
        counted("{n} months ago", s / (30.44 * DAY))
    } else {
        counted("{n} years ago", s / (365.25 * DAY))
    }
}

// ---------------------------------------------------------------- pages

/// The samples Home offers after the blank workbook (the rest are on New).
const HOME_SAMPLES: [&str; 4] = ["budget", "sales", "planner", "savings"];

/// Home: the last workbook, large, to carry on with; a few ways to start a new one; the recent
/// workbooks as a table with a search field (`nodalia_theme::office_home`, the page the Nodalia
/// office apps share).
fn home(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage, out: &mut Outcome) {
    let lang = app.ui.language;
    let t = Tokens::get(ui.ctx());
    // Celdas writes Serbian in Latin letters.
    let words = office_home::words(if lang == Language::Sr { "sr-latn" } else { lang.code() });
    let titles = HOME_SAMPLES.map(|name| celdas_engine::sample::title_in(name, sample_lang(lang)));
    let draws = HOME_SAMPLES.map(|name| move |p: &egui::Painter, r: Rect| thumbs::draw_small(p, r, name));
    let details = [words.budget, words.sales, words.planner, words.savings];
    let mut starts = vec![office_home::Start { name: lang.tr("Blank workbook"), detail: words.blank, draw: None }];
    for ((name, detail), draw) in titles.iter().zip(details).zip(&draws) {
        starts.push(office_home::Start { name, detail, draw: Some(draw) });
    }
    let recent = app.ui.recent.clone();
    let home = office_home::Home { starts: &starts, recent: &recent, ..office_home::Home::new(words, office_home::Shape::Sheet) };
    app.recent_thumbs.begin(ui.ctx(), app.ui.recent_thumbnails);
    let pictures = &mut app.recent_thumbs;
    let shown = office_home::home(ui, &look(&t), &home, &mut bs.home, &mut |ctx, path, large| {
        if large { pictures.large(ctx, path) } else { pictures.get(ctx, path) }
    });
    match shown.act {
        Some(office_home::Act::Open(i)) => {
            if let Some(path) = recent.get(i) {
                open_recent(app, out, path);
            }
        }
        Some(office_home::Act::OpenCopy(i)) => {
            if let Some(path) = recent.get(i) {
                let before = app.session.active().map(|d| d.uid);
                app.open_copy_in_background(path);
                if app.session.active().map(|d| d.uid) != before {
                    out.close = true;
                }
            }
        }
        Some(office_home::Act::Remove(i)) => {
            if let Some(path) = recent.get(i) {
                app.ui.recent.retain(|p| p != path);
            }
        }
        Some(office_home::Act::Start(i)) => start_from(app, out, i.checked_sub(1).and_then(|i| HOME_SAMPLES.get(i)).copied()),
        Some(office_home::Act::Templates) => out.page = Some(Page::New),
        None => {}
    }
}

fn new_page(app: &mut SheetApp, ui: &mut Ui, out: &mut Outcome) {
    new_tiles(app, ui, out);
}

fn open_page(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage, out: &mut Outcome) {
    let lang = app.ui.language;
    if primary(ui, Icon::OpenFolder, lang.tr("Browse…"), true).clicked() {
        let before = app.session.active().map(|d| d.uid);
        app.open_dialog("open", json!({}));
        // Desktop pickers return at once; the web picker delivers later (see `SheetApp::logic`).
        if app.session.active().map(|d| d.uid) != before {
            out.close = true;
        }
    }
    ui.add_space(22.0);
    group(ui, lang, "Recent", |ui| recent_list(app, ui, bs, out));
}

/// Review › Protect Workbook and File › Info › Protect Workbook: the protect dialog (with an
/// optional password) when the structure is open; when it's locked, the password prompt if one
/// was set, else unprotect right away.
pub fn protect_workbook(app: &mut SheetApp) {
    let (on, password) = app.session.active().map(|d| (d.wb.protected_structure, d.wb.structure_password.is_some())).unwrap_or((false, false));
    if !on {
        app.open_dialog("protectWorkbook", json!({}));
    } else if password {
        app.open_dialog("unprotectWorkbook", json!({}));
    } else {
        app.run_or_alert("review.protectWorkbook", json!({"on": false}));
    }
}

/// Shows the workbook title, path, sheet count and structure protection, plus editable document properties. Committing a changed field after it loses focus runs `file.properties`.
fn info(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage) {
    let t = Tokens::get(ui.ctx());
    let lang = app.ui.language;
    let Some(d) = app.session.active() else {
        dim(ui, lang.tr("No workbook is open."));
        return;
    };
    let path = d.path.clone();
    let sheets = d.wb.sheets.len();
    let protected = d.wb.protected_structure;
    let current: Vec<String> = {
        let pr = &d.wb.props;
        vec![pr.title.clone(), pr.subject.clone(), pr.author.clone(), pr.company.clone(), pr.keywords.clone(), pr.description.clone()]
    };
    let look = look(&t);
    summary(app, ui);
    group(ui, lang, "Protection", |ui| {
        let text = if protected {
            "Sheet structure is locked: sheets can't be added, moved, renamed or deleted."
        } else {
            "Lock the sheet structure so sheets can't be added, moved, renamed or deleted."
        };
        if action_row(ui, icons::ndl_name(Icon::Lock), lang.tr("Protect Workbook"), lang.tr(text)).clicked() {
            protect_workbook(app);
        }
    });
    group(ui, lang, "Properties", |ui| {
        let sheets = sheets.to_string();
        file::facts(
            ui,
            &look,
            "backstage_facts",
            &[(lang.tr("Location"), path.as_deref().unwrap_or(lang.tr("Not saved yet"))), (lang.tr("Sheets"), &sheets)],
        );
        ui.add_space(8.0);
        office::settings(ui, "backstage_props", |ui| {
            for (i, (key, label)) in PROPERTIES.iter().enumerate() {
                let (Some(draft), Some(saved)) = (bs.props.get_mut(i), current.get(i)) else { continue };
                let label = ui.label(RichText::new(lang.tr(label)).font(theme::ui_font(13.5)).color(t.text_dim));
                let id = ui.make_persistent_id(("backstage_prop", *key));
                // Show the workbook's value unless the field is being edited (undo, another window).
                if !ui.ctx().memory(|m| m.has_focus(id)) {
                    draft.clone_from(saved);
                }
                let resp = ui.add(egui::TextEdit::singleline(draft).id(id).desired_width(360.0)).labelled_by(label.id);
                if resp.lost_focus() && draft != saved {
                    let mut params = serde_json::Map::new();
                    params.insert((*key).to_string(), json!(draft.clone()));
                    app.run_or_alert("file.properties", Json::Object(params));
                }
                ui.end_row();
            }
        });
    });
}

/// Draws the Save As type picker and action: xlsx opens the `saveAs` dialog, other types export, and the page closes when the save/export succeeds (or a web download handles it).
fn save_as(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage, out: &mut Outcome) {
    let lang = app.ui.language;
    summary(app, ui);
    dim(ui, lang.tr("Save the workbook under another name or in another folder."));
    ui.add_space(14.0);
    let fmt = bs.save_format;
    let current = SAVE_TYPES.iter().find(|(ext, _)| *ext == fmt).map_or("Excel Workbook (*.xlsx)", |(_, label)| *label);
    office::settings(ui, "backstage_save_as", |ui| {
        let label = ui.label(RichText::new(lang.tr("Save as type")).font(theme::ui_font(13.5)));
        nodalia_ui::ComboBox::from_id_salt("backstage_save_type")
            .width(280.0)
            .selected_text(lang.tr(current))
            .show_ui(ui, |ui| {
                for (ext, label) in SAVE_TYPES {
                    if ui.selectable_label(fmt == ext, lang.tr(label)).clicked() {
                        bs.save_format = ext;
                    }
                }
            })
            .response
            .labelled_by(label.id);
        ui.end_row();
    });
    ui.add_space(18.0);
    // Desktop: the system Save dialog. Web: the file downloads.
    let web = app.services.pick_save.is_none() && app.services.download.is_some();
    let label = if web { format!("{} (.{fmt})", lang.tr("Download")) } else { lang.tr("Browse…").to_string() };
    let icon = if web { Icon::Save } else { Icon::OpenFolder };
    if primary(ui, icon, &label, true).clicked() && app.commit_edit(0, 0, false, false) {
        if fmt == "xlsx" || fmt == "cel" {
            let before = app.session.active().map(|d| (d.path.clone(), d.is_dirty()));
            app.open_dialog("saveAs", json!({"format": fmt}));
            let after = app.session.active().map(|d| (d.path.clone(), d.is_dirty()));
            if after != before || app.services.pick_save.is_none() {
                out.close = true;
            }
        } else if export_as(app, fmt) {
            out.close = true;
        }
    }
    ui.add_space(18.0);
    dim(ui, lang.tr("A CSV file, web page or PDF is a copy: the workbook keeps its own file."));
}

fn export(app: &mut SheetApp, ui: &mut Ui, out: &mut Outcome) {
    let lang = app.ui.language;
    summary(app, ui);
    if action_row(ui, "file-text", lang.tr("Create PDF"), lang.tr("Save the sheet as a PDF document that keeps its page layout.")).clicked()
        && export_as(app, "pdf")
    {
        out.close = true;
    }
    ui.add_space(18.0);
    group(ui, lang, "Change File Type", |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        for (fmt, icon, title, detail) in [
            ("csv", "table", "CSV (Comma delimited)", "Save the active sheet as comma-separated text."),
            ("html", "globe", "Web Page (.html)", "Save the workbook as a web page."),
        ] {
            if action_row(ui, icon, lang.tr(title), lang.tr(detail)).clicked() && export_as(app, fmt) {
                out.close = true;
            }
        }
    });
}

/// Exports the active workbook as `pdf`, `csv` or `html`: through the save picker on the desktop,
/// as a browser download on the web. Returns whether a file was written or handed over.
pub fn export_as(app: &mut SheetApp, fmt: &str) -> bool {
    if !app.commit_edit(0, 0, false, false) {
        return false;
    }
    let id = match fmt {
        "pdf" => "file.exportPdf",
        "csv" => "file.exportCsv",
        "html" => "file.exportHtml",
        _ => return false,
    };
    let title = app.session.active().map(|d| d.display_title()).unwrap_or_else(|| "Book1".into());
    let stem = std::path::Path::new(&title).file_stem().and_then(std::ffi::OsStr::to_str).unwrap_or("Book1").to_string();
    if let Some(pick) = &app.services.pick_save {
        let Some(path) = pick(&format!("{stem}.{fmt}")) else { return false };
        // The picker may suggest a workbook extension; the export writes the chosen format.
        let path = std::path::Path::new(&path).with_extension(fmt).to_string_lossy().into_owned();
        return match app.run(id, json!({"path": path})) {
            Ok(_) => true,
            Err(e) => {
                app.message = Some(("Celdas".into(), crate::clean_error(&e)));
                false
            }
        };
    }
    if app.services.download.is_none() {
        app.message = Some(("Celdas".into(), "Exporting needs a file picker, which this window doesn't have.".into()));
        return false;
    }
    if fmt == "pdf" {
        // Without a path the PDF comes back as bytes, which `SheetApp::run` hands to the browser.
        return match app.run(id, json!({})) {
            Ok(_) => true,
            Err(e) => {
                app.message = Some(("Celdas".into(), crate::clean_error(&e)));
                false
            }
        };
    }
    app.store_view_state();
    match app.session.run("file.saveBytes", json!({"format": fmt})) {
        Ok(r) => {
            let bytes = r.get("base64").and_then(Json::as_str).and_then(celdas_engine::io::base64_decode);
            let name = r.get("name").and_then(Json::as_str).map_or_else(|| format!("{stem}.{fmt}"), str::to_string);
            match (bytes, &app.services.download) {
                (Some(b), Some(dl)) => {
                    dl(&name, &b);
                    true
                }
                _ => false,
            }
        }
        Err(e) => {
            app.message = Some(("Celdas".into(), crate::clean_error(&e)));
            false
        }
    }
}

/// Excel's File › Account: product information and the About window.
fn account(app: &mut SheetApp, ui: &mut Ui) {
    let t = Tokens::get(ui.ctx());
    let lang = app.ui.language;
    let look = look(&t);
    group(ui, lang, "Product Information", |ui| {
        file::summary(ui, &look, icons::ndl_name(Icon::Book), "Celdas", env!("CARGO_PKG_VERSION"));
        let platform = platform();
        file::facts(
            ui,
            &look,
            "backstage_account",
            &[(lang.tr("Version"), env!("CARGO_PKG_VERSION")), (lang.tr("Platform"), &platform), (lang.tr("Licence"), env!("CARGO_PKG_LICENSE"))],
        );
    });
    if action_row(ui, icons::ndl_name(Icon::Info), lang.tr("About Celdas"), lang.tr("Version, website and licence")).clicked() {
        app.open_dialog("about", json!({}));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ages_are_told_in_words() {
        const DAY: f64 = 86_400.0;
        for (seconds, words) in [
            (0.0, "Just now"),
            (59.9, "Just now"),
            (60.0, "1 min ago"),
            (150.0, "2 min ago"),
            (3600.0, "1 h ago"),
            (23.9 * 3600.0, "23 h ago"),
            (DAY, "Yesterday"),
            (1.99 * DAY, "Yesterday"),
            // From here on a count is never one.
            (2.0 * DAY, "2 days ago"),
            (13.9 * DAY, "13 days ago"),
            (14.0 * DAY, "2 weeks ago"),
            (60.9 * DAY, "8 weeks ago"),
            (61.0 * DAY, "2 months ago"),
            (730.9 * DAY, "24 months ago"),
            (731.0 * DAY, "2 years ago"),
            (4000.0 * DAY, "10 years ago"),
            // A clock that is behind the file's, or a number that isn't one.
            (-5.0, "Just now"),
            (f64::NAN, "Just now"),
            (f64::NEG_INFINITY, "Just now"),
            (f64::INFINITY, "Just now"),
        ] {
            assert_eq!(age(Language::En, seconds), words, "{seconds}");
        }
        assert!(age(Language::En, f64::MAX).ends_with(" years ago"));
        // Other languages put the count where their own words want it.
        for lang in Language::ALL {
            assert!(age(lang, 3.0 * DAY).contains('3'), "{lang:?}: {}", age(lang, 3.0 * DAY));
            for seconds in [10.0, 600.0, 7200.0, 1.5 * DAY, 5.0 * DAY, 30.0 * DAY, 200.0 * DAY, 2000.0 * DAY] {
                let words = age(lang, seconds);
                assert!(!words.is_empty() && !words.contains('{'), "{lang:?} {seconds}: {words}");
            }
        }
    }

    #[test]
    fn the_recent_list_learns_when_its_files_were_last_changed() {
        let dir = std::env::temp_dir().join(format!("celdas-recent-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let there = dir.join("There.xlsx").to_string_lossy().into_owned();
        let gone = dir.join("Gone.xlsx").to_string_lossy().into_owned();
        std::fs::write(&there, b"a file, if not a workbook").unwrap();
        let ctx = egui::Context::default();
        let recent = vec![there.clone(), gone.clone()];
        let mut files = RecentFiles::default();
        // Nothing is read while drawing: the answers arrive from a thread, in later frames.
        let mut known = HashMap::new();
        for _ in 0..2_000 {
            known = files.known(&ctx, &recent);
            if known.len() == recent.len() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(matches!(known.get(&there), Some(Modified::At(seconds)) if *seconds > 1.0e9), "{known:?}");
        assert_eq!(known.get(&gone), Some(&Modified::Unknown));
        // The same list is not asked about twice; an empty one is never asked about.
        assert_eq!(files.known(&ctx, &recent), known);
        assert!(RecentFiles::default().known(&ctx, &[]).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn page_ids_round_trip_and_unknown_ids_are_refused() {
        for page in Page::ALL {
            assert_eq!(Page::parse(page.id()), Some(page));
        }
        assert_eq!(Page::parse(" SAVEAS "), Some(Page::SaveAs));
        assert_eq!(Page::parse("feedback"), None);
        assert_eq!(Page::parse(""), None);
    }

    #[test]
    fn recent_paths_split_without_touching_the_disk() {
        assert_eq!(split_path("/home/me/Budget.xlsx"), ("Budget.xlsx".into(), "/home/me".into()));
        assert_eq!(split_path("Budget.xlsx"), ("Budget.xlsx".into(), "".into()));
    }
}
