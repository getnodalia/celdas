use super::*;
use celdas_model::{ChartAxis, ErrorBarDir, ErrorBarKind, ErrorBars};

fn ax(f: impl FnOnce(&mut ChartAxis)) -> ChartAxis {
    let mut a = ChartAxis::default();
    f(&mut a);
    a
}

#[test]
fn automatic_axis_is_the_nice_scale() {
    assert_eq!(scale_for(0.0, 87.0, true, &ChartAxis::default()), nice_scale(0.0, 87.0, true));
}

#[test]
fn fixed_minimum_maximum_and_unit_are_used_as_given() {
    let s = scale_for(
        0.0,
        87.0,
        true,
        &ax(|a| {
            a.min = Some(10.0);
            a.max = Some(110.0);
            a.major_unit = Some(25.0);
        }),
    );
    assert_eq!((s.min, s.max, s.step), (10.0, 110.0, 25.0));
    assert_eq!(s.ticks(), vec![10.0, 35.0, 60.0, 85.0, 110.0]);
}

#[test]
fn a_fixed_end_alone_keeps_the_other_automatic_and_picks_a_nice_step() {
    let s = scale_for(0.0, 87.0, true, &ax(|a| a.max = Some(200.0)));
    assert_eq!(s.min, 0.0);
    assert_eq!(s.max, 200.0);
    assert!(s.step > 0.0 && (s.max - s.min) / s.step <= 8.0 + 1e-9);
}

#[test]
fn a_unit_alone_snaps_the_automatic_ends_to_its_grid() {
    let s = scale_for(3.0, 87.0, false, &ax(|a| a.major_unit = Some(30.0)));
    assert_eq!(s.step, 30.0);
    assert_eq!(s.min % 30.0, 0.0);
    assert_eq!(s.max % 30.0, 0.0);
    assert!(s.min <= 3.0 && s.max >= 87.0);
}

#[test]
fn options_that_cannot_apply_fall_back_to_automatic() {
    let auto = nice_scale(0.0, 87.0, true);
    for bad in [
        ax(|a| {
            a.min = Some(50.0);
            a.max = Some(10.0);
        }),
        ax(|a| a.min = Some(500.0)),
        ax(|a| a.min = Some(f64::NAN)),
        ax(|a| a.max = Some(f64::INFINITY)),
        ax(|a| a.major_unit = Some(-3.0)),
        ax(|a| a.major_unit = Some(0.0)),
    ] {
        assert_eq!(scale_for(0.0, 87.0, true, &bad), auto, "{bad:?}");
    }
}

#[test]
fn a_tiny_unit_cannot_ask_for_millions_of_gridlines() {
    let s = scale_for(0.0, 1.0e6, true, &ax(|a| a.major_unit = Some(1e-9)));
    assert!(s.ticks().len() <= 51);
}

#[test]
fn log_scale_spans_whole_powers_and_places_values_by_their_logarithm() {
    let s = scale_for(3.0, 4200.0, false, &ax(|a| a.log_base = Some(10.0)));
    assert_eq!((s.min, s.max), (1.0, 10_000.0));
    assert_eq!(s.ticks(), vec![1.0, 10.0, 100.0, 1_000.0, 10_000.0]);
    assert!((s.frac(100.0) - 0.5).abs() < 1e-6);
    assert!((s.frac(1.0)).abs() < 1e-6 && (s.frac(10_000.0) - 1.0).abs() < 1e-6);
    // Zero and negatives sit on the lower end instead of producing NaN.
    assert_eq!(s.frac(0.0), 0.0);
    assert_eq!(s.frac(-5.0), 0.0);
    assert_eq!(s.label_step(), None);
}

#[test]
fn log_scale_accepts_other_bases_and_fixed_positive_ends() {
    let s = scale_for(3.0, 70.0, false, &ax(|a| a.log_base = Some(2.0)));
    assert_eq!((s.min, s.max), (2.0, 128.0));
    let s = scale_for(
        3.0,
        70.0,
        false,
        &ax(|a| {
            a.log_base = Some(10.0);
            a.min = Some(0.1);
            a.max = Some(1000.0);
        }),
    );
    assert_eq!((s.min, s.max), (0.1, 1000.0));
}

#[test]
fn log_scale_without_positive_data_falls_back_to_linear() {
    let s = scale_for(-9.0, -1.0, false, &ax(|a| a.log_base = Some(10.0)));
    assert!(s.log.is_none());
    let s = scale_for(1.0, 9.0, false, &ax(|a| a.log_base = Some(1.0)));
    assert!(s.log.is_none(), "a base of 1 has no logarithm");
}

#[test]
fn axis_number_format_labels_the_value_axis() {
    let mut c = chart(ChartKind::ColumnClustered);
    c.data_labels = false;
    c.axes.value.number_format = Some("0.0\"%\"".into());
    let p = render(&c, &sample(c.kind), 640.0, 400.0, &ApproxMeasure);
    assert!(texts(&p).iter().any(|t| t.ends_with("%")), "{:?}", texts(&p));
}

#[test]
fn fixed_axis_changes_where_columns_end() {
    let mut c = chart(ChartKind::ColumnClustered);
    c.data_labels = false;
    let d = sample(c.kind);
    let plain = render(&c, &d, 640.0, 400.0, &ApproxMeasure);
    c.axes.value.min = Some(0.0);
    c.axes.value.max = Some(200_000.0);
    let fixed = render(&c, &d, 640.0, 400.0, &ApproxMeasure);
    let tallest = |p: &[Prim]| {
        p.iter()
            .filter_map(|p| match p {
                Prim::Rect { h, fill: Some(f), .. } if *f == [20, 96, 130, 255] => Some(*h),
                _ => None,
            })
            .fold(0.0f32, f32::max)
    };
    assert!(tallest(&fixed) < tallest(&plain) * 0.5, "{} vs {}", tallest(&fixed), tallest(&plain));
    assert!(texts(&fixed).iter().any(|t| t.contains("200,000")));
}

fn bar_series(eb: Option<crate::ErrorData>) -> ChartData {
    let mut d = sample(ChartKind::ColumnClustered);
    d.series.truncate(1);
    if let Some(s) = d.series.first_mut() {
        s.error_bars = eb;
    }
    d
}

#[test]
fn error_bars_draw_a_stem_and_two_caps_per_point() {
    let mut c = chart(ChartKind::ColumnClustered);
    c.data_labels = false;
    c.legend = LegendPos::None;
    let none = render(&c, &bar_series(None), 640.0, 400.0, &ApproxMeasure);
    let eb = crate::ErrorData { plus: vec![Some(2000.0); 6], minus: vec![Some(2000.0); 6], cap: true };
    let with = render(&c, &bar_series(Some(eb.clone())), 640.0, 400.0, &ApproxMeasure);
    let extra = with.len() - none.len();
    assert_eq!(extra, 6 * 2 * 2, "each point: two ends, each a stem and a cap");
    let nocap = render(&c, &bar_series(Some(crate::ErrorData { cap: false, ..eb })), 640.0, 400.0, &ApproxMeasure);
    assert_eq!(nocap.len() - none.len(), 6 * 2);
    assert_sane(&with, 640.0, 400.0);
}

#[test]
fn error_bars_extend_the_automatic_axis() {
    let mut c = chart(ChartKind::ColumnClustered);
    c.data_labels = false;
    let tall = crate::ErrorData { plus: vec![Some(500_000.0); 6], minus: vec![None; 6], cap: true };
    let p = render(&c, &bar_series(Some(tall)), 640.0, 400.0, &ApproxMeasure);
    assert!(texts(&p).iter().any(|t| t.contains("500,000") || t.contains("600,000")), "{:?}", texts(&p));
    assert_sane(&p, 640.0, 400.0);
}

fn wb_with_column(values: &[f64]) -> Workbook {
    let mut wb = Workbook::new();
    for (i, v) in values.iter().enumerate() {
        wb.sheet_mut(0).unwrap().set_value(CellRef::new(i as u32, 0), Value::Number(*v));
    }
    wb
}

fn resolved(kind: ErrorBarKind, dir: ErrorBarDir, values: &[f64]) -> crate::ErrorData {
    let wb = wb_with_column(values);
    let mut c = chart(ChartKind::ColumnClustered);
    c.series = vec![Series {
        values: format!("Sheet1!$A$1:$A${}", values.len()),
        error_bars: Some(ErrorBars { kind, dir, cap: true }),
        ..Series::default()
    }];
    resolve(&wb, 0, &c).series.remove(0).error_bars.expect("error bars resolved")
}

fn approx(a: &[Option<f64>], b: &[f64]) {
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert!((x.expect("amount") - y).abs() < 1e-9, "{a:?} vs {b:?}");
    }
}

#[test]
fn fixed_and_percent_amounts() {
    let e = resolved(ErrorBarKind::Fixed(2.5), ErrorBarDir::Both, &[1.0, 2.0, 3.0]);
    approx(&e.plus, &[2.5; 3]);
    approx(&e.minus, &[2.5; 3]);
    let e = resolved(ErrorBarKind::Percent(10.0), ErrorBarDir::Both, &[10.0, -20.0, 30.0]);
    approx(&e.plus, &[1.0, 2.0, 3.0]);
}

#[test]
fn direction_keeps_only_the_chosen_side() {
    let e = resolved(ErrorBarKind::Fixed(1.0), ErrorBarDir::Plus, &[5.0, 6.0]);
    approx(&e.plus, &[1.0, 1.0]);
    assert!(e.minus.iter().all(Option::is_none));
    let e = resolved(ErrorBarKind::Fixed(1.0), ErrorBarDir::Minus, &[5.0, 6.0]);
    assert!(e.plus.iter().all(Option::is_none));
    approx(&e.minus, &[1.0, 1.0]);
}

#[test]
fn standard_deviation_and_error_use_the_sample_deviation() {
    // Values 2, 4, 4, 4, 5, 5, 7, 9: sample variance 32/7.
    let vals = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
    let sd = (32.0f64 / 7.0).sqrt();
    let e = resolved(ErrorBarKind::StdDev(2.0), ErrorBarDir::Both, &vals);
    approx(&e.plus, &[2.0 * sd; 8]);
    let e = resolved(ErrorBarKind::StdErr, ErrorBarDir::Both, &vals);
    approx(&e.plus, &[sd / 8.0f64.sqrt(); 8]);
    // One value has no deviation, not NaN.
    let e = resolved(ErrorBarKind::StdDev(1.0), ErrorBarDir::Both, &[3.0]);
    approx(&e.plus, &[0.0]);
}

#[test]
fn custom_amounts_come_from_cells_and_a_single_cell_applies_to_every_point() {
    let mut wb = wb_with_column(&[10.0, 20.0, 30.0]);
    for (i, v) in [1.0, 2.0, 3.0].iter().enumerate() {
        wb.sheet_mut(0).unwrap().set_value(CellRef::new(i as u32, 1), Value::Number(*v));
    }
    wb.sheet_mut(0).unwrap().set_value(CellRef::new(0, 2), Value::Number(0.5));
    let mut c = chart(ChartKind::ColumnClustered);
    c.series = vec![Series {
        values: "Sheet1!$A$1:$A$3".into(),
        error_bars: Some(ErrorBars::new(ErrorBarKind::Custom { plus: Some("Sheet1!$B$1:$B$3".into()), minus: Some("Sheet1!$C$1".into()) })),
        ..Series::default()
    }];
    let e = resolve(&wb, 0, &c).series.remove(0).error_bars.expect("resolved");
    approx(&e.plus, &[1.0, 2.0, 3.0]);
    approx(&e.minus, &[0.5, 0.5, 0.5]);
}

#[test]
fn hostile_error_bar_amounts_never_break_rendering() {
    let mut c = chart(ChartKind::ColumnClustered);
    c.legend = LegendPos::None;
    for bad in [f64::NAN, f64::INFINITY, -f64::INFINITY, 1e308, -1e308, 0.0] {
        let eb = crate::ErrorData { plus: vec![Some(bad); 9], minus: vec![Some(bad); 2], cap: true };
        for kind in [ChartKind::ColumnClustered, ChartKind::BarClustered, ChartKind::Line, ChartKind::Scatter] {
            c.kind = kind;
            let mut d = sample(kind);
            if let Some(s) = d.series.first_mut() {
                s.error_bars = Some(eb.clone());
            }
            c.axes.value.log_base = Some(10.0);
            let p = render(&c, &d, 640.0, 400.0, &ApproxMeasure);
            assert_sane(&p, 640.0, 400.0);
        }
    }
}

#[test]
fn log_scale_renders_every_kind_with_finite_geometry() {
    for kind in ALL_KINDS {
        let mut c = chart(kind);
        c.axes.value.log_base = Some(10.0);
        c.axes.x.log_base = Some(10.0);
        c.axes.value.min = Some(-3.0);
        let d = sample(kind);
        let p = render(&c, &d, 640.0, 400.0, &ApproxMeasure);
        assert_sane(&p, 640.0, 400.0);
    }
}
