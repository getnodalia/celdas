// SPDX-License-Identifier: MIT OR Apache-2.0
//! Format Chart sections for axis scaling and error bars. Everything goes through `chart.set`.

use celdas_engine::model::{Chart, ChartAxis, ErrorBarDir, ErrorBarKind};
use egui::Ui;
use serde_json::{Value as Json, json};

use crate::SheetApp;
use crate::grid::single;
use crate::i18n::ui_tr;

/// The number a field shows: the shortest text that parses back to the same value.
fn shown(v: Option<f64>) -> String {
    v.map(crate::regional::show).unwrap_or_default()
}

/// What to send for text typed in a number field: empty is automatic, a number is a number, and
/// anything else goes as text so the command reports it.
fn number_or_text(text: &str) -> Json {
    let t = text.trim();
    if t.is_empty() {
        return Json::Null;
    }
    match crate::regional::parse(t) {
        Some(n) => json!(n),
        None => json!(t),
    }
}

fn axis_section(app: &mut SheetApp, ui: &mut Ui, kept: &mut single::Controls, id: u32, key: &str, axis: &ChartAxis) {
    let number = |app: &mut SheetApp, ui: &mut Ui, kept: &mut single::Controls, label: &str, field: &str, current: Option<f64>| {
        ui.horizontal(|ui| {
            let name = ui_tr(ui, label);
            ui.label(name);
            let draft = egui::Id::unique(("celdas.chart_axis", id, key, field));
            if let Some(text) = single::committed(kept, ui, draft, &shown(current), Some(90.0), name)
                && text.trim() != shown(current)
            {
                app.run_or_alert("chart.set", json!({"chart": id, key: {field: number_or_text(&text)}}));
            }
        });
    };
    number(app, ui, kept, "Axis minimum:", "min", axis.min);
    number(app, ui, kept, "Axis maximum:", "max", axis.max);
    number(app, ui, kept, "Axis major unit:", "majorUnit", axis.major_unit);
    let mut log = axis.log_base.is_some();
    if single::tick(kept, ui, ui.scope_id().with((key, "log")), ui_tr(ui, "Logarithmic scale"), &mut log, true) {
        app.run_or_alert("chart.set", json!({"chart": id, key: {"logBase": if log { json!(10) } else { Json::Null }}}));
    }
    ui.horizontal(|ui| {
        let name = ui_tr(ui, "Axis number format:");
        ui.label(name);
        let draft = egui::Id::unique(("celdas.chart_axis", id, key, "numberFormat"));
        if let Some(text) = single::committed(kept, ui, draft, axis.number_format.as_deref().unwrap_or(""), Some(120.0), name)
            && text.trim() != axis.number_format.as_deref().unwrap_or("")
        {
            let v = if text.trim().is_empty() { Json::Null } else { json!(text.trim()) };
            app.run_or_alert("chart.set", json!({"chart": id, key: {"numberFormat": v}}));
        }
    });
    if !axis.is_auto() && single::small(kept, ui, ui.scope_id().with((key, "reset")), ui_tr(ui, "Reset axis to automatic")) {
        app.run_or_alert(
            "chart.set",
            json!({"chart": id, key: {"min": null, "max": null, "majorUnit": null, "logBase": null, "numberFormat": null}}),
        );
    }
}

/// Charts whose value axis takes options (the ones the chart engine reads them for).
fn has_value_axis(kind: celdas_chart::ChartKind) -> bool {
    use celdas_chart::ChartKind::*;
    !matches!(kind, Pie | Doughnut | Radar | Funnel | Treemap | Sunburst | Histogram)
}

/// `Axis Options` and `Error Bars` as two collapsing sections of the pane.
pub(super) fn show(app: &mut SheetApp, ui: &mut Ui, chart: &Chart, kept: &mut single::Controls) {
    let id = chart.id;
    let scatter = matches!(
        chart.kind,
        celdas_chart::ChartKind::Scatter
            | celdas_chart::ChartKind::ScatterLines
            | celdas_chart::ChartKind::ScatterLinesMarkers
            | celdas_chart::ChartKind::Bubble
    );
    if has_value_axis(chart.kind) {
        ui.collapsing(ui_tr(ui, "Axis Options"), |ui| {
            if scatter {
                ui.strong(ui_tr(ui, "Horizontal (X) axis"));
                axis_section(app, ui, kept, id, "xAxis", &chart.axes.x);
                ui.separator();
            }
            ui.strong(ui_tr(ui, "Value (Y) axis"));
            axis_section(app, ui, kept, id, "valueAxis", &chart.axes.value);
        });
        ui.collapsing(ui_tr(ui, "Error Bars"), |ui| error_bars(app, ui, chart, kept));
    }
}

fn error_bars(app: &mut SheetApp, ui: &mut Ui, chart: &Chart, kept: &mut single::Controls) {
    let id = chart.id;
    let current = chart.series.first().and_then(|s| s.error_bars.clone());
    let mut on = current.is_some();
    if single::tick(kept, ui, ui.scope_id().with("errorBars"), ui_tr(ui, "Show error bars"), &mut on, true) {
        let v = if on { json!({"type": "stdErr"}) } else { Json::Null };
        app.run_or_alert("chart.set", json!({"chart": id, "errorBars": v}));
    }
    let Some(bars) = current else { return };
    let (kind_key, amount) = match &bars.kind {
        ErrorBarKind::Fixed(v) => ("fixed", Some(*v)),
        ErrorBarKind::Percent(v) => ("percent", Some(*v)),
        ErrorBarKind::StdDev(v) => ("stdDev", Some(*v)),
        ErrorBarKind::StdErr => ("stdErr", None),
        ErrorBarKind::Custom { .. } => ("custom", None),
    };
    let dir_key = match bars.dir {
        ErrorBarDir::Both => "both",
        ErrorBarDir::Plus => "plus",
        ErrorBarDir::Minus => "minus",
    };
    // Re-sends the whole description with one part changed, so the others stay as they are.
    let resend = |app: &mut SheetApp, kind: &str, amount: Option<f64>, dir: &str, cap: bool| {
        let mut e = json!({"type": kind, "direction": dir, "cap": cap});
        if let Some(a) = amount {
            e["value"] = json!(a);
        }
        app.run_or_alert("chart.set", json!({"chart": id, "errorBars": e}));
    };
    if kind_key == "custom" {
        ui.label(ui_tr(ui, "Custom ranges"));
    } else {
        ui.horizontal_wrapped(|ui| {
            ui.label(ui_tr(ui, "Error bar type:"));
            for (label, k) in
                [("Fixed value", "fixed"), ("Percent of value", "percent"), ("Standard deviations", "stdDev"), ("Standard error", "stdErr")]
            {
                if single::choice(kept, ui, ui.scope_id().with(("errorKind", k)), ui_tr(ui, label), kind_key == k) && kind_key != k {
                    let default = match k {
                        "percent" => Some(5.0),
                        "fixed" | "stdDev" => Some(1.0),
                        _ => None,
                    };
                    resend(app, k, default, dir_key, bars.cap);
                }
            }
        });
    }
    if let Some(a) = amount {
        ui.horizontal(|ui| {
            let name = ui_tr(ui, "Error amount:");
            ui.label(name);
            let draft = egui::Id::unique(("celdas.chart_error_amount", id));
            if let Some(text) = single::committed(kept, ui, draft, &crate::regional::show(a), Some(90.0), name)
                && let Some(n) = crate::regional::parse(&text)
                && n >= 0.0
                && n != a
            {
                resend(app, kind_key, Some(n), dir_key, bars.cap);
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(ui_tr(ui, "Error bar direction:"));
        for (label, d) in [("Both directions", "both"), ("Plus only", "plus"), ("Minus only", "minus")] {
            if single::choice(kept, ui, ui.scope_id().with(("errorDir", d)), ui_tr(ui, label), dir_key == d) && dir_key != d {
                resend(app, kind_key, amount, d, bars.cap);
            }
        }
    });
    let mut cap = bars.cap;
    if single::tick(kept, ui, ui.scope_id().with("errorCap"), ui_tr(ui, "Draw end caps"), &mut cap, true) {
        resend(app, kind_key, amount, dir_key, cap);
    }
}
