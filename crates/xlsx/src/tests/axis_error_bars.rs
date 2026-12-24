//! Axis options (min, max, major unit, log scale, number format) and error bars round-trip through XLSX.

use std::io::Read;
use std::sync::Arc;

use celdas_core::{CellRef, Value};
use celdas_model::{Anchor, Chart, ChartAxes, ChartAxis, ChartKind, Color, ErrorBarDir, ErrorBarKind, ErrorBars, LegendPos, Series, Sheet, Workbook};

use crate::{read_xlsx, write_xlsx};

fn chart(id: u32, kind: ChartKind, error_bars: Option<ErrorBars>, axes: ChartAxes) -> Chart {
    Chart {
        legend_hidden: Vec::new(),
        axes,
        id,
        kind,
        anchor: Anchor { cell: CellRef::new(id * 16, 3), width: 480.0, height: 300.0, ..Anchor::default() },
        title: None,
        series: vec![Series {
            name: Some("Data!$B$1".into()),
            categories: Some("Data!$A$2:$A$6".into()),
            values: "Data!$B$2:$B$6".into(),
            bubble_sizes: None,
            color: Some(Color::Rgb(0x4472C4)),
            secondary: false,
            kind: None,
            quartiles: Default::default(),
            smooth: false,
            trendlines: Vec::new(),
            error_bars,
        }],
        legend: LegendPos::Bottom,
        data_labels: false,
        data_table: None,
        gridlines: true,
        style: 2,
        hole_size: 75,
        first_slice_angle: 0,
        x_title: None,
        y_title: None,
        source: None,
        by_rows: false,
        pivot: None,
        name: String::new(),
        kept: Default::default(),
    }
}

fn axes() -> ChartAxes {
    ChartAxes {
        value: ChartAxis { min: Some(1.0), max: Some(1000.0), major_unit: None, log_base: Some(10.0), number_format: Some("0.0E+00".into()) },
        x: ChartAxis { min: Some(-2.5), max: Some(9.0), major_unit: Some(0.5), log_base: None, number_format: Some("0.00".into()) },
    }
}

fn error_kinds() -> Vec<ErrorBars> {
    vec![
        ErrorBars::new(ErrorBarKind::Fixed(2.5)),
        ErrorBars { kind: ErrorBarKind::Percent(10.0), dir: ErrorBarDir::Plus, cap: false },
        ErrorBars { kind: ErrorBarKind::StdDev(2.0), dir: ErrorBarDir::Minus, cap: true },
        ErrorBars::new(ErrorBarKind::StdErr),
        ErrorBars::new(ErrorBarKind::Custom { plus: Some("Data!$C$2:$C$6".into()), minus: Some("Data!$D$2:$D$6".into()) }),
    ]
}

const KINDS: [ChartKind; 4] = [ChartKind::ColumnClustered, ChartKind::BarClustered, ChartKind::Line, ChartKind::Scatter];

fn workbook() -> Workbook {
    let mut s = Sheet::new("Data");
    for r in 1..=5u32 {
        s.set_value(CellRef::new(r, 0), Value::Number(f64::from(r)));
        s.set_value(CellRef::new(r, 1), Value::Number(f64::from(r * r)));
        s.set_value(CellRef::new(r, 2), Value::Number(0.5));
        s.set_value(CellRef::new(r, 3), Value::Number(0.25));
    }
    let mut id = 1;
    for k in KINDS {
        s.charts.push(chart(id, k, None, axes()));
        id += 1;
    }
    for e in error_kinds() {
        s.charts.push(chart(id, ChartKind::ColumnClustered, Some(e), ChartAxes::default()));
        id += 1;
    }
    Workbook { sheets: vec![Arc::new(s)], ..Workbook::default() }
}

fn chart_parts(bytes: &[u8]) -> Vec<String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
    let mut names: Vec<String> = (0..z.len())
        .map(|i| z.name_for_index(i).unwrap().expect("valid ZIP entry name").into_owned())
        .filter(|n| n.starts_with("xl/charts/chart"))
        .collect();
    names.sort();
    names
        .iter()
        .map(|n| {
            let mut s = String::new();
            z.by_name(n).unwrap().read_to_string(&mut s).unwrap();
            s
        })
        .collect()
}

#[test]
fn axis_options_round_trip() {
    let (back, _) = read_xlsx(&write_xlsx(&workbook()).unwrap()).unwrap();
    let charts = &back.sheets[0].charts;
    for (c, k) in charts.iter().zip(KINDS) {
        let scatter = k == ChartKind::Scatter;
        assert_eq!(c.axes.value, axes().value, "{k:?} value axis");
        let x = if scatter { axes().x } else { ChartAxis::default() };
        assert_eq!(c.axes.x, x, "{k:?} x axis");
    }
}

#[test]
fn error_bars_round_trip() {
    let (back, _) = read_xlsx(&write_xlsx(&workbook()).unwrap()).unwrap();
    let charts = &back.sheets[0].charts;
    for (c, e) in charts[KINDS.len()..].iter().zip(error_kinds()) {
        assert_eq!(c.series[0].error_bars.as_ref(), Some(&e));
    }
    assert!(charts[0].series[0].error_bars.is_none());
}

#[test]
fn second_save_is_stable() {
    let first = write_xlsx(&workbook()).unwrap();
    let (back, _) = read_xlsx(&first).unwrap();
    assert_eq!(chart_parts(&write_xlsx(&back).unwrap()), chart_parts(&first));
}

#[test]
fn axis_options_follow_the_schema_sequence() {
    let parts = chart_parts(&write_xlsx(&workbook()).unwrap());
    let xml = &parts[0][parts[0].find("<c:valAx>").expect("value axis")..];
    let at = |t: &str| xml.find(t).unwrap_or_else(|| panic!("missing {t}"));
    // CT_Scaling: logBase, orientation, max, min.
    assert!(at("<c:logBase") < at("<c:orientation") && at("<c:orientation") < at("<c:max ") && at("<c:max ") < at("<c:min "));
    // The number format comes after the title/gridlines and before the tick settings.
    assert!(at("<c:numFmt") < at("<c:crossAx"));
}

#[test]
fn error_bars_follow_the_series_schema_sequence() {
    let parts = chart_parts(&write_xlsx(&workbook()).unwrap());
    let xml = &parts[KINDS.len()];
    let at = |t: &str| xml.find(t).unwrap_or_else(|| panic!("missing {t}"));
    assert!(at("<c:errBars>") < at("<c:cat>"));
    assert!(at("<c:errBars>") < at("<c:val>"));
}

#[test]
fn ignores_out_of_range_axis_values() {
    let mut wb = workbook();
    let mut s = (*wb.sheets[0]).clone();
    s.charts[0].axes.value =
        ChartAxis { min: Some(f64::NAN), max: Some(f64::INFINITY), major_unit: Some(-1.0), log_base: Some(1.0), number_format: None };
    wb.sheets[0] = Arc::new(s);
    let (back, _) = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap();
    let a = &back.sheets[0].charts[0].axes.value;
    assert!(a.min.is_none_or(f64::is_finite) && a.max.is_none_or(f64::is_finite));
    assert!(a.log_base.is_none());
}

#[test]
fn an_axis_format_with_text_in_it_leaves_a_readable_chart() {
    let own = ChartAxis { number_format: Some("0\"°\" & <x>".into()), ..ChartAxis::default() };
    let mut s = Sheet::new("Data");
    s.charts.push(chart(1, ChartKind::Line, None, ChartAxes { value: own.clone(), ..ChartAxes::default() }));
    let bytes = write_xlsx(&Workbook { sheets: vec![Arc::new(s)], ..Workbook::default() }).unwrap();
    // The format was written with its quotes bare, which no XML reader accepts.
    assert!(chart_parts(&bytes)[0].contains("formatCode=\"0&quot;°&quot; &amp; &lt;x&gt;\""), "{}", chart_parts(&bytes)[0]);
    assert_eq!(read_xlsx(&bytes).unwrap().0.sheets[0].charts[0].axes.value, own);
}
