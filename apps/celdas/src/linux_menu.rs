//! The Linux desktop's global menu: Celdas's menus (`menu_tree.rs`) handed to the shared
//! `nodalia-global-menu` exporter, which puts them in the desktop's top bar (Nodalia's). The ribbon
//! stays in the window either way: the global menu only adds to it.
//!
//! A window on Wayland has no global id, so only a registrar that pairs a menu with its window by
//! process can show it: Nodalix's. With any other registrar, or none, nothing is registered.

use celdas_ui_egui::SheetApp;
use celdas_ui_egui::i18n::Language;
use nodalia_global_menu::{Entry as Item, Menu};

use crate::menu_tree::{self, Entry};

/// The exported menu, kept alive with its connection.
pub struct GlobalMenu {
    exporter: nodalia_global_menu::GlobalMenu,
}

impl GlobalMenu {
    /// Runs the items chosen in the desktop's top bar. `viewport` is the active window's viewport.
    pub fn poll(&self, app: &mut SheetApp, ctx: &egui::Context, viewport: egui::ViewportId) {
        for id in self.exporter.take() {
            menu_tree::dispatch(app, ctx, viewport, &id);
        }
    }
}

/// Every menu of the global menu: Celdas's own first, then the menu bar's.
fn menus(language: Language) -> Vec<Menu> {
    menu_tree::translated(language, std::iter::once(menu_tree::app_menu()).chain(menu_tree::tree()).collect())
        .into_iter()
        .map(|(title, entries)| Menu::new(title, entries.into_iter().map(item).collect()))
        .collect()
}

/// A menu-tree row as the shared exporter takes it: `"-"` is a separator.
fn item((label, command, _accelerator): Entry) -> Item {
    if label == "-" { Item::Separator } else { Item::action(command, label) }
}

/// Export the menus and register them with the desktop's registrar, now and whenever a registrar
/// appears. `None` off Wayland, or without a session bus.
pub fn install(ctx: &egui::Context, wayland: bool, language: Language) -> Option<GlobalMenu> {
    if !wayland {
        return None;
    }
    let wake = ctx.clone();
    let exporter = nodalia_global_menu::GlobalMenu::start(&menus(language), move || wake.request_repaint());
    match &exporter {
        Some(e) => log::info!("global menu: {}", if e.shown() { "shown in the desktop's top bar" } else { "no Nodalix top bar to show it" }),
        None => log::info!("global menu: no session bus"),
    }
    exporter.map(|exporter| GlobalMenu { exporter })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn celdas_comes_first_and_every_menu_follows() {
        let menus = menus(Language::En);
        assert_eq!(menus.first().map(|m| m.title.as_str()), Some("Celdas"));
        assert_eq!(menus.len(), menu_tree::tree().len() + 1);
        let about = menus.first().and_then(|m| m.entries.first());
        assert!(matches!(about, Some(Item::Action(a)) if a.label == "About Celdas" && a.id == "dialog:about"));
        assert!(matches!(menus.first().and_then(|m| m.entries.get(1)), Some(Item::Separator)));
    }

    #[test]
    fn the_preferences_command_opens_file_options() {
        let menus = menus(Language::En);
        let id = menus
            .iter()
            .flat_map(|m| &m.entries)
            .find_map(|e| match e {
                Item::Action(a) if a.id == "dialog:backstage:options" => Some(a.id.clone()),
                _ => None,
            })
            .unwrap_or_default();
        assert_eq!(id, "dialog:backstage:options");
        let mut app = SheetApp::new(celdas_engine::Session::new(), Default::default());
        menu_tree::dispatch(&mut app, &egui::Context::default(), egui::ViewportId::ROOT, &id);
        assert!(app.backstage.is_some(), "Preferences opens File › Options");
    }
}
