//! `chart.set` axis scaling and error bars: set, reset to automatic, reject junk, survive undo
//! and a save/reload.

use celdas_model::{Chart, ErrorBarDir, ErrorBarKind};
use serde_json::{Value, json};

use super::{reopen, s};
use crate::Session;

fn chart(s: &Session) -> Chart {
    s.doc().unwrap().wb.active().unwrap().charts[0].clone()
}

fn with_chart(kind: &str) -> Session {
    let mut s = s();
    s.execute("range.setValues", json!({"range": "A1", "values": [["x", "y"], [1, 10], [2, 40], [3, 90], [4, 160]]})).unwrap();
    s.execute("insert.chart", json!({"type": kind, "range": "A1:B5"})).unwrap();
    s
}

#[test]
fn value_axis_options_are_set_reset_and_saved() {
    let mut s = with_chart("column");
    s.execute("chart.set", json!({"valueAxis": {"min": 1, "max": 1000, "logBase": 10, "numberFormat": "0.0E+00"}})).unwrap();
    let a = chart(&s).axes.value;
    assert_eq!((a.min, a.max, a.log_base), (Some(1.0), Some(1000.0), Some(10.0)));
    assert_eq!(a.number_format.as_deref(), Some("0.0E+00"));
    // Unmentioned fields are kept.
    s.execute("chart.set", json!({"valueAxis": {"majorUnit": 100}})).unwrap();
    assert_eq!(chart(&s).axes.value.min, Some(1.0));
    reopen(&mut s);
    let a = chart(&s).axes.value;
    assert_eq!((a.min, a.max, a.major_unit, a.log_base), (Some(1.0), Some(1000.0), Some(100.0), Some(10.0)));
    // null returns a field to automatic.
    s.execute("chart.set", json!({"valueAxis": {"min": null, "max": null, "logBase": null, "majorUnit": null, "numberFormat": null}})).unwrap();
    assert!(chart(&s).axes.is_auto());
}

#[test]
fn scatter_x_axis_is_separate() {
    let mut s = with_chart("scatter");
    s.execute("chart.set", json!({"xAxis": {"min": 0, "max": 10}, "valueAxis": {"max": 200}})).unwrap();
    let c = chart(&s);
    assert_eq!((c.axes.x.min, c.axes.x.max, c.axes.value.max), (Some(0.0), Some(10.0), Some(200.0)));
}

#[test]
fn axis_changes_undo() {
    let mut s = with_chart("line");
    s.execute("chart.set", json!({"valueAxis": {"max": 500}})).unwrap();
    s.execute("edit.undo", json!({})).unwrap();
    assert!(chart(&s).axes.is_auto());
}

#[test]
fn junk_axis_params_fail_and_change_nothing() {
    let mut s = with_chart("column");
    s.execute("chart.set", json!({"valueAxis": {"min": 0, "max": 100}})).unwrap();
    let before = chart(&s);
    let junk: Vec<Value> = vec![
        json!({"valueAxis": 5}),
        json!({"valueAxis": {"min": "low"}}),
        json!({"valueAxis": {"min": 100}}),
        json!({"valueAxis": {"max": -5}}),
        json!({"valueAxis": {"majorUnit": 0}}),
        json!({"valueAxis": {"majorUnit": -3}}),
        json!({"valueAxis": {"logBase": 1}}),
        json!({"valueAxis": {"logBase": 5000}}),
        json!({"valueAxis": {"logBase": 10}}),
        json!({"valueAxis": {"numberFormat": 7}}),
        json!({"valueAxis": {"numberFormat": "x".repeat(300)}}),
        json!({"xAxis": []}),
        json!({"errorBars": 3}),
        json!({"errorBars": {}}),
        json!({"errorBars": {"type": "magic"}}),
        json!({"errorBars": {"type": "fixed", "value": -1}}),
        json!({"errorBars": {"type": "fixed", "value": "a"}}),
        json!({"errorBars": {"type": "fixed", "direction": "sideways"}}),
        json!({"errorBars": {"type": "fixed", "cap": "yes"}}),
        json!({"errorBars": {"type": "fixed", "series": 99}}),
        json!({"errorBars": {"type": "fixed", "series": -1}}),
        json!({"errorBars": {"type": "custom"}}),
        json!({"errorBars": {"type": "custom", "plus": ""}}),
    ];
    for p in junk {
        let mut p = p;
        p["title"] = json!("Changed");
        assert!(s.execute("chart.set", p.clone()).is_err(), "{p}");
        assert_eq!(chart(&s), before, "{p}");
    }
}

#[test]
fn error_bars_apply_to_every_series_or_one() {
    let mut s = with_chart("column");
    s.execute("chart.set", json!({"errorBars": {"type": "percent", "value": 10, "direction": "plus", "cap": false}})).unwrap();
    let e = chart(&s).series[0].error_bars.clone().unwrap();
    assert_eq!((e.kind, e.dir, e.cap), (ErrorBarKind::Percent(10.0), ErrorBarDir::Plus, false));
    s.execute("chart.set", json!({"errorBars": {"type": "custom", "plus": "Sheet1!$B$2:$B$5", "series": 0}})).unwrap();
    assert!(matches!(chart(&s).series[0].error_bars, Some(ref e) if matches!(e.kind, ErrorBarKind::Custom { .. })));
    reopen(&mut s);
    assert!(chart(&s).series[0].error_bars.is_some());
    s.execute("chart.set", json!({"errorBars": null})).unwrap();
    assert!(chart(&s).series.iter().all(|x| x.error_bars.is_none()));
}
