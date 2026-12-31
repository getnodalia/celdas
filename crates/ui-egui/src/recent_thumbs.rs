//! Thumbnails of the recent workbooks on File › Home and Open, from the shared
//! `nodalia_theme::thumbs`: the top of the sheet the workbook opens on, drawn on a background
//! thread, cached on disk by path, size and time, and bounded. Files that cannot be read without
//! asking (a password) or at all, and the web build, keep the icon.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use nodalia_theme::thumbs::{self, Thumbnail, Thumbs};

/// Workbooks larger than this keep the icon: the whole file is read to draw its first cells.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// The canvas the sheet is painted on, in points: larger than the thumbnail, then averaged down.
const CANVAS: (u32, u32) = (640, 400);

/// The canvas of the large picture on Home, in points, and its pixels per point: few enough cells to
/// read them.
const LARGE_CANVAS: (u32, u32) = (500, 350);
const LARGE_SCALE: f32 = 1.8;

/// The interface's fonts, for the painter on the background thread.
type Fonts = Arc<Mutex<egui::FontDefinitions>>;

/// The stores behind the Recent lists and the large workbook on Home, one pair per window.
pub(crate) struct RecentThumbs {
    store: Thumbs,
    large: Thumbs,
    fonts: Fonts,
}

impl Default for RecentThumbs {
    fn default() -> Self {
        let fonts: Fonts = Arc::default();
        let renderer = |size: Size| {
            let given = fonts.clone();
            Arc::new(move |path: &Path| {
                let fonts = given.lock().unwrap_or_else(PoisonError::into_inner).clone();
                render(path, fonts, size)
            })
        };
        let (small, large) = (renderer(Size::Small), renderer(Size::Large));
        Self { store: Thumbs::new("celdas", small), large: Thumbs::large("celdas", large), fonts }
    }
}

impl RecentThumbs {
    /// Before a list is drawn: whether thumbnails are on, and the fonts to draw new ones with.
    pub(crate) fn begin(&mut self, ctx: &egui::Context, enabled: bool) {
        for store in [&mut self.store, &mut self.large] {
            if store.enabled() != enabled {
                store.set_enabled(enabled);
            }
        }
        if enabled {
            // The font files are shared, so this copies names, not fonts.
            *self.fonts.lock().unwrap_or_else(PoisonError::into_inner) = ctx.fonts(|f| f.definitions().clone());
        }
    }

    /// The thumbnail of `path` (its texture and size) once it is drawn; the first call starts it.
    pub(crate) fn get(&mut self, ctx: &egui::Context, path: &str) -> Option<(egui::TextureId, egui::Vec2)> {
        self.store.get(ctx, path)
    }

    /// The same sheet, large and sharp: the last workbook on File › Home.
    pub(crate) fn large(&mut self, ctx: &egui::Context, path: &str) -> Option<(egui::TextureId, egui::Vec2)> {
        self.large.get(ctx, path)
    }

    /// Empty the disk cache (File › Preferences › General).
    pub(crate) fn clear(&mut self) -> u64 {
        self.store.clear().saturating_add(self.large.clear())
    }

    /// The size of the disk cache, as text ("1.2 MB").
    pub(crate) fn cache_size(&self) -> String {
        thumbs::size_text(self.store.cache_bytes().saturating_add(self.large.cache_bytes()))
    }
}

/// Which picture of a workbook.
#[derive(Clone, Copy)]
enum Size {
    /// A row of the Recent lists.
    Small,
    /// The last workbook on Home.
    Large,
}

/// Read a workbook and paint the sheet it opens on.
fn render(path: &Path, fonts: egui::FontDefinitions, size: Size) -> Option<Thumbnail> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let (mut wb, _) = celdas_engine::io::open_bytes(path.file_name()?.to_str()?, &bytes).ok()?;
    let sheet = wb.active_sheet();
    let ((width, height), scale, side) = match size {
        Size::Small => (CANVAS, 1.0, thumbs::SIZE),
        Size::Large => (LARGE_CANVAS, LARGE_SCALE, thumbs::LARGE),
    };
    crate::fonts::with_only(&fonts, || {
        thumbs::paint_scaled(width, height, scale, side, Some(fonts.clone()), egui::Color32::WHITE, |p, rect| {
            crate::grid::paint_preview(p, rect, &mut wb, sheet);
        })
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use serde_json::json;

    fn colours(t: &Thumbnail) -> usize {
        t.rgba.as_chunks::<4>().0.iter().collect::<std::collections::HashSet<_>>().len()
    }

    #[test]
    fn a_workbook_is_drawn_and_other_files_are_not() {
        let dir = std::env::temp_dir().join(format!("celdas-recent-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let book = dir.join("sales.xlsx");
        let mut session = celdas_engine::Session::new();
        session.execute("file.new", json!({"sample": "sales"})).unwrap();
        session.execute("cell.set", json!({"cell": "A1", "input": "Título"})).unwrap();
        session.execute("home.fillColor", json!({"range": "A1:C3", "color": "#D00000"})).unwrap();
        session.execute("file.save", json!({"path": book.to_str().unwrap()})).unwrap();
        // A font the painter was not given must not be asked for, whatever else is bound.
        let fonts = crate::theme::pinned_font_definitions();
        let drawn = render(&book, fonts.clone(), Size::Small).expect("a thumbnail");
        assert_eq!((drawn.width, drawn.height), (256, 160));
        assert!(colours(&drawn) > 20, "text and fills, not a blank page");
        let red = drawn.rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 180 && p[1] < 60 && p[2] < 60).count();
        assert!(red > 100, "the filled cells: {red}");

        let large = render(&book, fonts.clone(), Size::Large).expect("a large picture");
        assert_eq!((large.width, large.height), (900, 630));
        assert!(colours(&large) > 20);

        let junk = dir.join("junk.xlsx");
        std::fs::write(&junk, b"PK\x03\x04 not a workbook").unwrap();
        assert!(render(&junk, fonts.clone(), Size::Small).is_none());
        assert!(render(&dir.join("gone.xlsx"), fonts, Size::Small).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
