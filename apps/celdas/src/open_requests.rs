//! Documents the file manager asks the running Celdas to open, and the macOS quit event.
//!
//! Finder double-clicks, Open With, drops on the Dock icon and `open -a Celdas book.xlsx` reach
//! macOS apps as a `kAEOpenDocuments` Apple event rather than as arguments, and on Linux and
//! Windows a second launch that only names files should open them in the window already running.
//! Both arrive through `nodalia-open` (nodalia-design), shared by every Nodalia app; its
//! Objective-C interop is isolated in that crate, so this workspace keeps `unsafe` forbidden.

use celdas_ui_egui::SheetApp;
use nodalia_open::{Inbox, Request};

#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2_app_kit::{NSApplication, NSRequestUserAttentionType};

/// Open the documents and act on the quit requests that arrived since the last frame.
pub fn poll(inbox: &Inbox, app: &mut SheetApp, ctx: &egui::Context) {
    // A click on the Dock icon: with no window left, open one (macOS only sends it).
    if inbox.take_reopen() {
        app.reopen();
        ctx.request_repaint();
    }
    for e in inbox.drain() {
        match e {
            Request::Open(paths) => {
                for p in paths.iter().filter_map(|p| p.to_str()) {
                    app.open_path_in_background(p);
                }
            }
            // Quit from the Dock or the system: each unsaved workbook is asked about in its window.
            Request::Quit => {
                app.request_quit(ctx);
                #[cfg(target_os = "macos")]
                if app.dialog.is_some() {
                    bring_app_forward();
                }
            }
        }
    }
}

/// A Dock quit reaches Celdas behind other apps, hidden or minimized, and its question has to
/// be seen. egui's Focus goes through winit, which skips a minimized window or a hidden app, and
/// macOS may refuse an activation it didn't expect, so ask AppKit directly and bounce the Dock
/// icon until the user switches over.
#[cfg(target_os = "macos")]
fn bring_app_forward() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let ns_app = NSApplication::sharedApplication(mtm);
    ns_app.unhide(None);
    for window in ns_app.windows().to_vec() {
        if window.isMiniaturized() {
            window.deminiaturize(None);
        }
    }
    #[allow(deprecated)] // `activate` needs macOS 14; this works on every supported version.
    ns_app.activateIgnoringOtherApps(true);
    if !ns_app.isActive() {
        ns_app.requestUserAttention(NSRequestUserAttentionType::CriticalRequest);
    }
}
