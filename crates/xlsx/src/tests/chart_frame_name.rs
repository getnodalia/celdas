//! A chart's frame name survives saving: it used to gain a `Chart ` prefix on every save.

use celdas_model::{Anchor, Chart, ChartKind, LegendPos, Series, Sheet, Workbook};
use std::sync::Arc;

use crate::{read_xlsx, write_xlsx};

fn book(kind: ChartKind, name: &str) -> Workbook {
    let mut wb = Workbook::default();
    let mut s = Sheet::new("Data");
    s.charts.push(Chart {
        legend_hidden: Vec::new(),
        axes: Default::default(),
        id: 1,
        kind,
        anchor: Anchor { cell: celdas_core::CellRef::new(0, 3), width: 480.0, height: 300.0, ..Anchor::default() },
        title: None,
        series: vec![Series { values: "Data!$B$2:$B$5".into(), ..Series::default() }],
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
        name: name.into(),
        kept: Default::default(),
    });
    wb.sheets = vec![Arc::new(s)];
    wb
}

fn saved_twice(wb: &Workbook) -> String {
    let (once, _) = read_xlsx(&write_xlsx(wb).unwrap()).unwrap();
    let (twice, _) = read_xlsx(&write_xlsx(&once).unwrap()).unwrap();
    twice.sheets[0].charts[0].name.clone()
}

#[test]
fn a_named_chart_keeps_its_name() {
    assert_eq!(saved_twice(&book(ChartKind::Line, "IncomeAndExpenses")), "IncomeAndExpenses");
}

#[test]
fn an_unnamed_chart_is_named_once() {
    assert_eq!(saved_twice(&book(ChartKind::Line, "")), "Chart 1");
}

#[test]
fn a_named_extended_chart_keeps_its_name() {
    assert_eq!(saved_twice(&book(ChartKind::Waterfall, "Bridge")), "Bridge");
}
