use nodui_kit_core::reactive::Signal;
use nodui_kit_core::view::{Align, column_with, row_with};

use super::show::ok_cancel;
use super::{Dialog, Json, json};
use crate::SheetApp;
use crate::own::{Look, ROW};

/// Zoom's Magnification presets, as `preset` values and labels, in Excel's order.
const ZOOM_PRESETS: [(&str, &str); 5] = [("200", "200%"), ("100", "100%"), ("75", "75%"), ("50", "50%"), ("25", "25%")];

/// Space between the lines of the dialog.
const GAP: f32 = 2.0;

/// The `preset` that shows a zoom percentage: its Magnification entry, or Custom.
pub(super) fn zoom_preset(percent: f64) -> &'static str {
    ZOOM_PRESETS.iter().map(|(val, _)| *val).find(|val| val.parse::<f64>().ok() == Some(percent)).unwrap_or("custom")
}

/// What each choice stores in `preset`, in the order they are listed.
const CHOICES: [&str; 7] = ["200", "100", "75", "50", "25", "fit", "custom"];

/// The Zoom dialog's body on Nodui's own core, kept while the dialog stays open.
pub(crate) struct ZoomView {
    host: nodui_kit_egui::Host,
    chosen: Signal<usize>,
    text: Signal<String>,
    /// The percentage and the box's text as last seen, to tell which of the two changed.
    percent: i64,
    typed: String,
    look: Look,
    language: crate::i18n::Language,
    /// The window and pass it was last shown in: after a gap the dialog has been opened again.
    shown: (egui::ViewportId, u64),
}

/// The percentage the dialog holds. Whole percentages, as Excel shows them.
fn percent_of(d: &Dialog) -> i64 {
    d.values.get("percent").and_then(Json::as_f64).unwrap_or(100.0).round() as i64
}

impl ZoomView {
    fn new(look: Look, language: crate::i18n::Language, percent: i64) -> Self {
        let chosen = Signal::new(0);
        let typed = percent.to_string();
        let text = Signal::new(typed.clone());
        let mut lines = vec![look.text(language.tr("Magnification"))];
        for (value, (_, name)) in ZOOM_PRESETS.iter().enumerate() {
            lines.push(look.choice(language.tr(name), value, chosen.clone()));
        }
        lines.push(look.choice(language.tr("Fit selection"), 5, chosen.clone()));
        lines.push(row_with(
            6.0,
            Align::Center,
            [
                look.choice(&format!("{}:", language.tr("Custom")), 6, chosen.clone()),
                look.number(language.tr("Custom"), text.clone(), 3),
                look.text("%"),
            ],
        ));
        let host = nodui_kit_egui::Host::new(column_with(GAP, Align::Start, lines));
        Self { host, chosen, text, percent, typed, look, language, shown: (egui::ViewportId::ROOT, 0) }
    }

    fn show(&mut self, ui: &mut egui::Ui, d: &mut Dialog) {
        let percent = percent_of(d);
        if percent != self.percent {
            self.percent = percent;
            self.text.set(percent.to_string());
        }
        let preset = d.values.get("preset").and_then(Json::as_str).unwrap_or("custom");
        let before = CHOICES.iter().position(|c| *c == preset).unwrap_or(CHOICES.len() - 1);
        self.chosen.set(before);
        let lines = 8.0;
        self.host.show(ui, egui::vec2(ui.available_width(), lines * ROW + (lines - 1.0) * GAP));
        if let Some(value) = CHOICES.get(self.chosen.get()).filter(|_| self.chosen.get() != before) {
            d.set_value("preset", json!(value));
            ui.ctx().request_repaint();
        }
        let text = self.text.get();
        if text != self.typed {
            // The engine clamps to 10..400 as well. A half-typed number stays in the box as written.
            if let Ok(n) = text.trim().parse::<i64>()
                && n != self.percent
            {
                self.percent = n.clamp(10, 400);
                d.set_value("percent", json!(self.percent));
                ui.ctx().request_repaint();
            }
            self.typed = text;
        }
    }
}

/// View › Zoom, laid out as Excel's: one Magnification column of 200% to 25%, Fit selection and
/// Custom with its percentage box. The current zoom is pre-selected; typing a percentage
/// selects Custom; Fit selection zooms so the selected cells fill the grid.
pub(super) fn zoom(app: &mut SheetApp, ui: &mut egui::Ui, d: &mut Dialog, confirm: &mut bool, open: &mut bool) {
    let language = crate::i18n::current(ui.ctx());
    let size = egui::TextStyle::Body.resolve(ui.style()).size;
    let look = Look { tokens: crate::theme::Tokens::get(ui.ctx()), size };
    let now = (ui.ctx().viewport_id(), ui.ctx().cumulative_pass_nr());
    let kept =
        app.zoom_view.take().filter(|v| v.look == look && v.language == language && v.shown.0 == now.0 && now.1.saturating_sub(v.shown.1) <= 1);
    let mut view = kept.unwrap_or_else(|| Box::new(ZoomView::new(look, language, percent_of(d))));
    view.shown = now;
    view.show(ui, d);
    app.zoom_view = Some(view);
    ok_cancel(ui, confirm, open);
}
