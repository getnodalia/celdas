// SPDX-License-Identifier: MIT OR Apache-2.0
//! `ChartObjects`, the active chart, its source data, axes, legend and data labels, and the
//! `Format` of series and shapes.

use std::rc::Rc;

use celdas_core::RangeRef;
use celdas_model::{Chart, ChartAxis, ChartDataTable, ChartKind, Color, LegendPos, Series};
use celdas_vba::{CallArg, VArray, Value, VbError, arg};

use super::app::{Item, item_arg, object_of};
use super::colors::{color_of, vba_color};
use super::host::{ExcelHost, same_name, to_vba};
use super::objects::{PaintPart, ShapeKey, X, XObj};
use super::shapes::{chart_kind, default_name, kind_number, other_err};
use crate::EngineError;
use crate::cmd::insert::{scatter_x_from_first, series_from_range};

type Result<T> = std::result::Result<T, VbError>;

/// Most cells `SetSourceData` turns into series.
const MAX_SOURCE_CELLS: u64 = 1_000_000;

fn is_scatter(k: ChartKind) -> bool {
    matches!(k, ChartKind::Scatter | ChartKind::ScatterLines | ChartKind::ScatterLinesMarkers | ChartKind::Bubble)
}

/// Kinds that can share a chart with others.
fn mixes(k: ChartKind) -> bool {
    use ChartKind::{
        Area, AreaStacked, AreaStacked100, ColumnClustered, ColumnStacked, ColumnStacked100, Line, LineMarkers, LineStacked, Scatter, ScatterLines,
        ScatterLinesMarkers,
    };
    matches!(
        k,
        ColumnClustered
            | ColumnStacked
            | ColumnStacked100
            | Line
            | LineMarkers
            | LineStacked
            | Area
            | AreaStacked
            | AreaStacked100
            | Scatter
            | ScatterLines
            | ScatterLinesMarkers
    )
}

/// The kind series `i` is drawn as.
fn kind_of(c: &Chart, i: usize) -> ChartKind {
    let own = c.series.get(i).and_then(|s| s.kind);
    own.unwrap_or(if c.kind == ChartKind::Combo { ChartKind::ColumnClustered } else { c.kind })
}

/// Makes every series say its own kind, so one can differ.
fn as_combo(c: &mut Chart) -> std::result::Result<(), EngineError> {
    let kinds: Vec<ChartKind> = (0..c.series.len()).map(|i| kind_of(c, i)).collect();
    if !kinds.iter().all(|k| mixes(*k)) {
        return Err(EngineError::Other("Some chart types cannot be combined with other chart types. Select a different chart type.".into()));
    }
    for (s, k) in c.series.iter_mut().zip(kinds) {
        s.kind = Some(k);
    }
    c.kind = ChartKind::Combo;
    Ok(())
}

/// A chart whose series are all alike on one axis is not a combination any more.
fn settle(c: &mut Chart) {
    let first = c.series.first().and_then(|s| s.kind);
    if let Some(k) = first.filter(|k| c.series.iter().all(|s| s.kind == Some(*k) && !s.secondary)) {
        c.kind = k;
        for s in &mut c.series {
            s.kind = None;
        }
    }
}

/// `MsoThemeColorIndex` as a place in the theme.
fn mso_theme(n: i32) -> Option<u8> {
    Some(match n {
        1 | 13 => 1,
        2 | 14 => 0,
        3 | 15 => 3,
        4 | 16 => 2,
        5..=12 => u8::try_from(n - 1).ok()?,
        _ => return None,
    })
}

fn no_axis(what: &str) -> VbError {
    VbError::app(format!("This axis has no {what}."))
}

impl ExcelHost<'_> {
    /// The charts of a sheet and the names they go by.
    pub(super) fn charts_of(&mut self, book: usize, sheet: &Rc<str>) -> Result<Vec<(ShapeKey, String)>> {
        self.flush()?;
        self.with_sheet(book, sheet, |sh, _| {
            let name = |c: &Chart| if c.name.is_empty() { default_name(None, c.id) } else { c.name.clone() };
            sh.charts.iter().map(|c| (ShapeKey { book, sheet: sheet.clone(), id: c.id }, name(c))).collect()
        })
    }

    pub(super) fn chart_objects_member(&mut self, book: usize, sheet: &Rc<str>, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(Value::Long(self.charts_of(book, sheet)?.len() as i32)),
            "" | "item" => {
                let all = self.charts_of(book, sheet)?;
                let hit = match item_arg(args)? {
                    Item::Name(n) => all.into_iter().find(|(_, x)| same_name(x, &n)),
                    Item::Index(i) => all.into_iter().nth(i - 1),
                };
                hit.map(|(k, _)| X::value(XObj::Shape(k)))
                    .ok_or_else(|| VbError::app("Unable to get the ChartObjects property of the Worksheet class"))
            }
            "add" => {
                let mut to = vec![CallArg::positional(Value::Long(51))];
                for (i, n) in ["left", "top", "width", "height"].into_iter().enumerate() {
                    to.push(CallArg::positional(arg(args, i, n).cloned().ok_or_else(VbError::invalid_call)?));
                }
                self.shapes_member(book, sheet, "addchart", &to)
            }
            "delete" => {
                for (k, _) in self.charts_of(book, sheet)? {
                    self.chart_member(&k, "delete", &[], None)?;
                }
                Ok(Value::Empty)
            }
            "parent" => Ok(X::value(XObj::Sheet(book, sheet.clone()))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// `Application.ActiveChart`: the chart the macro activated or selected, or Nothing.
    pub(super) fn active_chart(&mut self) -> Result<Value> {
        let Some(k) = self.active_chart.clone() else { return Ok(Value::nothing()) };
        // Gone, or on a sheet that is no longer in front.
        let front = self.active_book == k.book && self.active_sheet_name(k.book)? == k.sheet;
        let there = front && self.charts_of(k.book, &k.sheet)?.iter().any(|(x, _)| *x == k);
        Ok(if there { X::value(XObj::Chart(k)) } else { Value::nothing() })
    }

    /// `SetSourceData(Source, PlotBy)`, and `PlotBy` when it changes.
    fn set_source(&mut self, k: &ShapeKey, book: usize, sheet: &Rc<str>, r: RangeRef, by_rows: Option<bool>) -> Result<()> {
        self.flush()?;
        if r.count() > MAX_SOURCE_CELLS {
            return Err(VbError::app("The range is too large for a chart."));
        }
        if book != k.book {
            return Err(VbError::app("The data has to be in the workbook of the chart."));
        }
        let by_rows = by_rows.unwrap_or(r.width() > r.height() + 1);
        let mut series = self.with_sheet(book, sheet, |sh, _| series_from_range(sh, r, by_rows))?;
        let source = format!("{}!{}", celdas_core::quote_sheet(sheet), r.a1());
        self.edit_chart(k, |c| {
            scatter_x_from_first(if c.kind == ChartKind::Combo { ChartKind::ColumnClustered } else { c.kind }, &mut series);
            // The looks of the series that were there stay with the ones that take their place.
            for (new, old) in series.iter_mut().zip(&c.series) {
                new.color = old.color;
                new.kind = old.kind;
                new.secondary = old.secondary;
                new.smooth = old.smooth;
            }
            if c.kind == ChartKind::Combo {
                for s in &mut series {
                    s.kind = s.kind.or(Some(ChartKind::ColumnClustered));
                }
            }
            c.series = series;
            c.source = Some(source);
            c.by_rows = by_rows;
            Ok(())
        })
    }

    /// The members of a chart that are not in `shapes.rs`; `None` when `name` is not one of them.
    pub(super) fn chart_extra(&mut self, k: &ShapeKey, name: &str, args: &[CallArg], assign: Option<&Value>) -> Result<Option<Value>> {
        let on = assign.filter(|_| name.starts_with("has")).map(Value::to_bool).transpose()?;
        Ok(Some(match name {
            "setsourcedata" => {
                let Some(XObj::Range(r)) = arg(args, 0, "source").and_then(object_of) else { return Err(VbError::type_mismatch()) };
                // xlRows 1, xlColumns 2.
                let by = arg(args, 1, "plotby").map(Value::to_i32).transpose()?.map(|n| n == 1);
                self.set_source(k, r.book, &r.sheet, r.r, by)?;
                Value::Empty
            }
            "plotby" => match assign {
                None => Value::Long(if self.read_chart(k, |c| c.by_rows)? { 1 } else { 2 }),
                Some(v) => {
                    let by = v.to_i32()? == 1;
                    let source = self.read_chart(k, |c| c.source.clone())?;
                    let part = source.as_deref().map(celdas_core::split_sheet);
                    let Some((sheet, Some(r))) = part.map(|(s, r)| (s, RangeRef::parse(r))) else {
                        return Err(VbError::app("The series of this chart don't come from one range."));
                    };
                    let sheet = sheet.map_or_else(|| k.sheet.clone(), |s| Rc::from(s.as_str()));
                    self.set_source(k, k.book, &sheet, r, Some(by))?;
                    Value::Empty
                }
            },
            "axes" => {
                let kind = arg(args, 0, "type").map(Value::to_i32).transpose()?.unwrap_or(1);
                if arg(args, 1, "axisgroup").map(Value::to_i32).transpose()?.unwrap_or(1) != 1 {
                    return Err(VbError::app("Celdas can't change the secondary axis of a chart yet."));
                }
                if self.read_chart(k, |c| matches!(c.kind, ChartKind::Pie | ChartKind::Doughnut))? || !(1..=2).contains(&kind) {
                    return Err(VbError::app("Method 'Axes' of object '_Chart' failed"));
                }
                X::value(XObj::Axis(k.clone(), kind == 1))
            }
            "legend" => {
                if self.read_chart(k, |c| c.legend == LegendPos::None)? {
                    return Err(VbError::app("Unable to get the Legend property of the Chart class"));
                }
                X::value(XObj::Legend(k.clone()))
            }
            "hasdatatable" => match on {
                None => Value::Bool(self.read_chart(k, |c| c.data_table.is_some())?),
                Some(on) => {
                    self.set_data_table(k, on, false)?;
                    Value::Empty
                }
            },
            "applydatalabels" => {
                self.set_labels(k, true)?;
                Value::Empty
            }
            // The numbered styles past 48 are designs only Excel has.
            "chartstyle" => match assign {
                None => Value::Long(self.read_chart(k, |c| c.style)? as i32),
                Some(v) => {
                    if let Some(n) = u32::try_from(v.to_i32()?).ok().filter(|n| (1..=48).contains(n)) {
                        self.edit_chart(k, |c| {
                            c.style = n;
                            Ok(())
                        })?;
                    }
                    Value::Empty
                }
            },
            "name" => {
                if assign.is_some() {
                    return self.shape_member(k, "name", &[], assign.cloned()).map(Some);
                }
                let own = self.shape_member(k, "name", &[], None)?.to_text()?;
                Value::string(format!("{} {own}", k.sheet))
            }
            "clearcontents" => {
                self.edit_chart(k, |c| {
                    c.series.clear();
                    c.source = None;
                    Ok(())
                })?;
                Value::Empty
            }
            "setelement" => {
                let n = arg(args, 0, "element").ok_or_else(VbError::invalid_call)?.to_i32()?;
                self.set_element(k, n)?;
                Value::Empty
            }
            _ => return Ok(None),
        }))
    }

    fn set_labels(&mut self, k: &ShapeKey, on: bool) -> Result<()> {
        self.edit_chart(k, |c| {
            c.data_labels = on;
            Ok(())
        })
    }

    fn set_data_table(&mut self, k: &ShapeKey, on: bool, keys: bool) -> Result<()> {
        self.edit_chart(k, |c| {
            if on && !c.supports_data_table() {
                return Err(EngineError::Other("This type of chart can't have a data table.".into()));
            }
            let old = c.data_table.take();
            c.data_table =
                on.then(|| old.unwrap_or(ChartDataTable { show_keys: keys, horizontal_border: true, vertical_border: true, outline: true }));
            Ok(())
        })
    }

    /// `SetElement(MsoChartElementType)`, how Excel records the Add Chart Element menu.
    fn set_element(&mut self, k: &ShapeKey, n: i32) -> Result<()> {
        match n {
            500 => return self.set_data_table(k, false, false),
            501 | 502 => return self.set_data_table(k, true, n == 502),
            _ => {}
        }
        self.edit_chart(k, |c| {
            let named = |t: &mut Option<String>, on: bool| *t = if on { Some(t.take().unwrap_or_else(|| "Axis Title".into())) } else { None };
            match n {
                0 => c.title = Some(String::new()),
                1 | 2 => {
                    if c.title.as_deref().is_none_or(str::is_empty) {
                        c.title = Some("Chart Title".into());
                    }
                }
                100 => c.legend = LegendPos::None,
                101 | 105 => c.legend = LegendPos::Right,
                102 => c.legend = LegendPos::Top,
                103 | 106 => c.legend = LegendPos::Left,
                104 => c.legend = LegendPos::Bottom,
                200 => c.data_labels = false,
                201..=209 => c.data_labels = true,
                300 => named(&mut c.x_title, false),
                301..=305 => named(&mut c.x_title, true),
                306 => named(&mut c.y_title, false),
                307..=311 => named(&mut c.y_title, true),
                328 => c.gridlines = false,
                330 => c.gridlines = true,
                _ => return Err(EngineError::Other(format!("Celdas doesn't have the chart element {n} yet."))),
            }
            Ok(())
        })
    }

    pub(super) fn legend_member(&mut self, k: &ShapeKey, name: &str, assign: Option<Value>) -> Result<Value> {
        const PLACES: [(i32, LegendPos); 4] =
            [(-4107, LegendPos::Bottom), (-4160, LegendPos::Top), (-4131, LegendPos::Left), (-4152, LegendPos::Right)];
        match (name, assign) {
            ("position", None) => {
                let at = self.read_chart(k, |c| c.legend)?;
                Ok(Value::Long(PLACES.iter().find(|(_, p)| *p == at).map_or(-4107, |(n, _)| *n)))
            }
            ("position", Some(v)) => {
                let n = v.to_i32()?;
                // xlLegendPositionCorner 2: at the top right.
                let to = if n == 2 { Some(LegendPos::Right) } else { PLACES.iter().find(|(i, _)| *i == n).map(|(_, p)| *p) };
                let to = to.ok_or_else(|| VbError::app("Unable to set the Position property of the Legend class"))?;
                self.edit_chart(k, |c| {
                    c.legend = to;
                    Ok(())
                })
                .map(|()| Value::Empty)
            }
            ("delete", None) => self
                .edit_chart(k, |c| {
                    c.legend = LegendPos::None;
                    Ok(())
                })
                .map(|()| Value::Empty),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// Changes the scale of an axis; the category axis of a chart that isn't of points has none.
    fn edit_scale(&mut self, k: &ShapeKey, x: bool, f: impl FnOnce(&mut ChartAxis)) -> Result<Value> {
        self.scale(k, x)?;
        self.edit_chart(k, |c| {
            let a = if x { &mut c.axes.x } else { &mut c.axes.value };
            f(a);
            if let (Some(lo), Some(hi)) = (a.min, a.max)
                && lo >= hi
            {
                return Err(EngineError::Other("The minimum of an axis has to be less than its maximum.".into()));
            }
            Ok(())
        })
        .map(|()| Value::Empty)
    }

    fn scale(&mut self, k: &ShapeKey, x: bool) -> Result<ChartAxis> {
        self.read_chart(k, |c| (!x || is_scatter(c.kind)).then(|| if x { c.axes.x.clone() } else { c.axes.value.clone() }))?
            .ok_or_else(|| no_axis("scale of numbers"))
    }

    pub(super) fn axis_member(&mut self, k: &ShapeKey, x: bool, name: &str, assign: Option<Value>) -> Result<Value> {
        let number = |v: &Value| v.to_f64().and_then(|n| if n.is_finite() { Ok(n) } else { Err(VbError::type_mismatch()) });
        match (name, assign) {
            ("hastitle", None) => Ok(Value::Bool(self.axis_title(k, x)?.is_some())),
            ("hastitle", Some(v)) => {
                let on = v.to_bool()?;
                let old = self.axis_title(k, x)?;
                self.set_axis_title(k, x, on.then(|| old.unwrap_or_else(|| "Axis Title".into())))
            }
            ("axistitle", None) => {
                self.axis_title(k, x)?.ok_or_else(|| VbError::app("Unable to get the AxisTitle property of the Axis class"))?;
                Ok(X::value(XObj::AxisTitle(k.clone(), x)))
            }
            ("ticklabels", None) => Ok(X::value(XObj::TickLabels(k.clone(), x))),
            ("type", None) => Ok(Value::Long(if x { 1 } else { 2 })),
            ("axisgroup", None) => Ok(Value::Long(1)),
            ("parent", None) => Ok(X::value(XObj::Chart(k.clone()))),
            ("hasmajorgridlines", None) => Ok(Value::Bool(!x && self.read_chart(k, |c| c.gridlines)?)),
            ("hasmajorgridlines", Some(v)) => {
                let on = v.to_bool()?;
                if x {
                    return if on { Err(VbError::app("Celdas draws the gridlines of the value axis only.")) } else { Ok(Value::Empty) };
                }
                self.edit_chart(k, |c| {
                    c.gridlines = on;
                    Ok(())
                })
                .map(|()| Value::Empty)
            }
            ("hasminorgridlines", None) => Ok(Value::Bool(false)),
            ("hasminorgridlines", Some(v)) if !v.to_bool()? => Ok(Value::Empty),
            ("minimumscaleisauto", None) => Ok(Value::Bool(self.scale(k, x)?.min.is_none())),
            ("maximumscaleisauto", None) => Ok(Value::Bool(self.scale(k, x)?.max.is_none())),
            ("majorunitisauto", None) => Ok(Value::Bool(self.scale(k, x)?.major_unit.is_none())),
            ("minimumscale" | "maximumscale" | "majorunit", None) => {
                let a = self.scale(k, x)?;
                let v = match name {
                    "minimumscale" => a.min,
                    "maximumscale" => a.max,
                    _ => a.major_unit,
                };
                // Better no answer than a made-up one: the number is chosen when the chart is drawn.
                v.map(Value::Double).ok_or_else(|| VbError::app(format!("{name} is automatic: Celdas works it out when it draws the chart.")))
            }
            ("minimumscaleisauto" | "maximumscaleisauto" | "majorunitisauto", Some(v)) => {
                if !v.to_bool()? {
                    return Err(VbError::app("Give the axis a number instead: that is what stops it being automatic."));
                }
                self.edit_scale(k, x, |a| match name {
                    "minimumscaleisauto" => a.min = None,
                    "maximumscaleisauto" => a.max = None,
                    _ => a.major_unit = None,
                })
            }
            ("minimumscale", Some(v)) => {
                let n = number(&v)?;
                self.edit_scale(k, x, |a| a.min = Some(n))
            }
            ("maximumscale", Some(v)) => {
                let n = number(&v)?;
                self.edit_scale(k, x, |a| a.max = Some(n))
            }
            ("majorunit", Some(v)) => {
                let n = number(&v)?;
                if n <= 0.0 {
                    return Err(VbError::app("Unable to set the MajorUnit property of the Axis class"));
                }
                self.edit_scale(k, x, |a| a.major_unit = Some(n))
            }
            // xlLinear -4132, xlLogarithmic -4133.
            ("scaletype", None) => Ok(Value::Long(if self.scale(k, x)?.log_base.is_some() { -4133 } else { -4132 })),
            ("scaletype", Some(v)) => {
                let log = v.to_i32()? == -4133;
                self.edit_scale(k, x, |a| a.log_base = log.then(|| a.log_base.unwrap_or(10.0)))
            }
            ("logbase", None) => Ok(Value::Double(self.scale(k, x)?.log_base.unwrap_or(10.0))),
            ("logbase", Some(v)) => {
                let n = number(&v)?;
                if !(2.0..=1000.0).contains(&n) {
                    return Err(VbError::app("Unable to set the LogBase property of the Axis class"));
                }
                self.edit_scale(k, x, |a| a.log_base = Some(n))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    fn axis_title(&mut self, k: &ShapeKey, x: bool) -> Result<Option<String>> {
        self.read_chart(k, |c| if x { c.x_title.clone() } else { c.y_title.clone() })
    }

    fn set_axis_title(&mut self, k: &ShapeKey, x: bool, to: Option<String>) -> Result<Value> {
        self.edit_chart(k, |c| {
            *(if x { &mut c.x_title } else { &mut c.y_title }) = to;
            Ok(())
        })
        .map(|()| Value::Empty)
    }

    pub(super) fn axis_title_member(&mut self, k: &ShapeKey, x: bool, name: &str, assign: Option<Value>) -> Result<Value> {
        match (name, assign) {
            ("text" | "caption", None) => Ok(Value::string(self.axis_title(k, x)?.unwrap_or_default())),
            ("text" | "caption", Some(v)) => self.set_axis_title(k, x, Some(v.to_text()?)),
            ("delete", None) => self.set_axis_title(k, x, None),
            // `AxisTitle.Characters.Text`, as older macros write it.
            ("characters", None) => Ok(X::value(XObj::AxisTitle(k.clone(), x))),
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn tick_labels_member(&mut self, k: &ShapeKey, x: bool, name: &str, assign: Option<Value>) -> Result<Value> {
        match (name, assign) {
            ("numberformat", None) => Ok(Value::string(self.scale(k, x)?.number_format.unwrap_or_else(|| "General".into()))),
            ("numberformat", Some(v)) => {
                let code = v.to_text()?;
                if code.len() > 255 {
                    return Err(VbError::app("Unable to set the NumberFormat property of the TickLabels class"));
                }
                self.edit_scale(k, x, |a| a.number_format = Some(code))
            }
            ("numberformatlinked", None) => Ok(Value::Bool(self.scale(k, x)?.number_format.is_none())),
            ("numberformatlinked", Some(v)) if v.to_bool()? => self.edit_scale(k, x, |a| a.number_format = None),
            _ => Err(VbError::no_member(name)),
        }
    }

    // ---- series

    fn edit_series(&mut self, k: &ShapeKey, i: usize, f: impl FnOnce(&mut Series)) -> Result<Value> {
        self.edit_chart(k, |c| {
            f(c.series.get_mut(i).ok_or_else(|| other_err("series"))?);
            Ok(())
        })
        .map(|()| Value::Empty)
    }

    fn read_series<R>(&mut self, k: &ShapeKey, i: usize, f: impl FnOnce(&Series) -> R) -> Result<R> {
        self.read_chart(k, |c| c.series.get(i).map(f))?.ok_or_else(VbError::subscript)
    }

    /// What a formula of a series gives, as the array `Values` and `XValues` read.
    fn series_values(&mut self, k: &ShapeKey, text: &str) -> Result<Value> {
        let sheet = k.sheet.clone();
        let d = self.session(k.book)?.doc().map_err(super::host::engine_err)?;
        let i = d.wb.sheet_index(&sheet).ok_or_else(VbError::subscript)?;
        let v = celdas_calc::evaluate(&d.wb, i, celdas_core::CellRef::default(), text);
        let items = match &v {
            celdas_core::Value::Array(a) => a.iter().map(|x| to_vba(x, false)).collect(),
            one => vec![to_vba(one, false)],
        };
        Ok(Value::array(VArray::from_vec(items, 1)))
    }

    /// The members of a series that are not in `shapes.rs`; `None` when `name` is not one of them.
    pub(super) fn series_extra(&mut self, k: &ShapeKey, i: usize, name: &str, assign: Option<&Value>) -> Result<Option<Value>> {
        Ok(Some(match (name, assign) {
            ("name", None) => {
                let n = self.read_series(k, i, |s| s.name.clone())?.unwrap_or_default();
                // A reference is read as the text of its cell.
                if n.contains('!') {
                    let v = self.series_values(k, &n)?;
                    let first = match &v {
                        Value::Array(a) => a.borrow().data.first().cloned(),
                        _ => None,
                    };
                    return first.map_or(Ok(Value::string(String::new())), |v| v.to_text().map(Value::string)).map(Some);
                }
                Value::string(if n.is_empty() { format!("Series{}", i + 1) } else { n })
            }
            ("values", None) => {
                let f = self.read_series(k, i, |s| s.values.clone())?;
                self.series_values(k, &f)?
            }
            ("xvalues", None) => match self.read_series(k, i, |s| s.categories.clone())? {
                Some(f) => self.series_values(k, &f)?,
                None => {
                    let f = self.read_series(k, i, |s| s.values.clone())?;
                    let n = match self.series_values(k, &f)? {
                        Value::Array(a) => a.borrow().data.len(),
                        _ => 0,
                    };
                    Value::array(VArray::from_vec((1..=n).map(|n| Value::Double(n as f64)).collect(), 1))
                }
            },
            ("formula", None) => {
                let (n, c, v) = self.read_series(k, i, |s| (s.name.clone(), s.categories.clone(), s.values.clone()))?;
                let n = n.map_or_else(String::new, |n| if n.contains('!') { n } else { format!("\"{}\"", n.replace('"', "\"\"")) });
                Value::string(format!("=SERIES({n},{},{v},{})", c.unwrap_or_default(), i + 1))
            }
            ("plotorder", None) => Value::Long(i as i32 + 1),
            ("parent", None) => X::value(XObj::Chart(k.clone())),
            ("format", None) => X::value(XObj::Paint(k.clone(), Some(i), PaintPart::Format)),
            ("smooth", None) => Value::Bool(self.read_series(k, i, |s| s.smooth)?),
            ("smooth", Some(v)) => {
                let on = v.to_bool()?;
                self.edit_series(k, i, |s| s.smooth = on)?
            }
            ("charttype", None) => Value::Long(kind_number(self.read_chart(k, |c| kind_of(c, i))?)),
            ("charttype", Some(v)) => {
                let (kind, smooth) = chart_kind(v.to_i32()?)?;
                self.edit_chart(k, |c| {
                    if c.series.len() > 1 {
                        as_combo(c)?;
                        if !mixes(kind) {
                            return Err(EngineError::Other(
                                "Some chart types cannot be combined with other chart types. Select a different chart type.".into(),
                            ));
                        }
                    }
                    let s = c.series.get_mut(i).ok_or_else(|| other_err("series"))?;
                    s.kind = Some(kind);
                    s.smooth = smooth;
                    settle(c);
                    Ok(())
                })?;
                Value::Empty
            }
            ("axisgroup", None) => Value::Long(if self.read_series(k, i, |s| s.secondary)? { 2 } else { 1 }),
            ("axisgroup", Some(v)) => {
                let second = v.to_i32()? == 2;
                self.edit_chart(k, |c| {
                    as_combo(c)?;
                    if second && c.series.iter().enumerate().all(|(j, s)| j == i || s.secondary) {
                        return Err(EngineError::Other("One series has to stay on the primary axis.".into()));
                    }
                    c.series.get_mut(i).ok_or_else(|| other_err("series"))?.secondary = second;
                    settle(c);
                    Ok(())
                })?;
                Value::Empty
            }
            // The labels are the chart's: they show on every series.
            ("hasdatalabels", None) => Value::Bool(self.read_chart(k, |c| c.data_labels)?),
            ("hasdatalabels", Some(v)) => {
                let on = v.to_bool()?;
                self.set_labels(k, on)?;
                Value::Empty
            }
            ("applydatalabels", None) => {
                self.set_labels(k, true)?;
                Value::Empty
            }
            _ => return Ok(None),
        }))
    }

    // ---- Format.Fill and Format.Line

    fn painted(&mut self, k: &ShapeKey, series: Option<usize>, line: bool) -> Result<Color> {
        self.flush()?;
        if let Some(i) = series {
            // The colour the theme gives a series nobody painted.
            return self.read_series(k, i, |s| s.color.unwrap_or(Color::Theme(4 + (i % 6) as u8, 0)));
        }
        let id = k.id;
        let c = self.with_sheet(k.book, &k.sheet, |sh, _| sh.shapes.iter().find(|s| s.id == id).map(|s| if line { s.line } else { s.fill }))?;
        c.ok_or_else(|| VbError::app("Celdas can't change the fill or the border of a whole chart yet."))
    }

    fn paint(&mut self, k: &ShapeKey, series: Option<usize>, line: bool, c: Color) -> Result<Value> {
        if let Some(i) = series {
            return self.edit_series(k, i, |s| s.color = Some(c));
        }
        self.edit_shape(k, |s| {
            if line {
                s.line = c;
                s.format.no_line = false;
            } else {
                s.fill = c;
            }
        })
    }

    fn edit_shape(&mut self, k: &ShapeKey, f: impl FnOnce(&mut celdas_model::Shape)) -> Result<Value> {
        let id = k.id;
        self.edit_sheet(k.book, &k.sheet, |sh, _| {
            f(sh.shapes.iter_mut().find(|s| s.id == id).ok_or_else(|| other_err("shape"))?);
            Ok(())
        })
        .map(|()| Value::Empty)
    }

    pub(super) fn paint_member(&mut self, k: &ShapeKey, series: Option<usize>, part: PaintPart, name: &str, assign: Option<Value>) -> Result<Value> {
        let to = |p| Ok(X::value(XObj::Paint(k.clone(), series, p)));
        let line = matches!(part, PaintPart::Line | PaintPart::LineColor);
        match (part, name) {
            (PaintPart::Format, "fill") => return to(PaintPart::Fill),
            (PaintPart::Format, "line") => return to(PaintPart::Line),
            (PaintPart::Fill, "forecolor") => return to(PaintPart::FillColor),
            (PaintPart::Line, "forecolor") => return to(PaintPart::LineColor),
            (PaintPart::Fill, "solid") => return Ok(Value::Empty),
            (PaintPart::Fill | PaintPart::Line, "visible") => {
                let of_shape = line && series.is_none();
                let id = k.id;
                let hidden = of_shape && self.with_sheet(k.book, &k.sheet, |sh, _| sh.shapes.iter().any(|s| s.id == id && s.format.no_line))?;
                let Some(v) = assign else { return Ok(Value::Long(if hidden { 0 } else { -1 })) };
                let on = v.to_bool()?;
                return match (of_shape, on) {
                    (true, _) => self.edit_shape(k, |s| s.format.no_line = !on),
                    (false, true) => Ok(Value::Empty),
                    (false, false) => Err(VbError::app("Celdas can't take away the fill of a shape or a series yet.")),
                };
            }
            (PaintPart::FillColor | PaintPart::LineColor, _) => {}
            _ => return Err(VbError::no_member(name)),
        }
        let old = self.painted(k, series, line)?;
        match (name, assign) {
            ("rgb", None) => {
                let theme = self.theme(k.book)?;
                Ok(vba_color(old, &theme, 0))
            }
            ("rgb", Some(v)) => self.paint(k, series, line, color_of(v.to_i64()?)),
            ("objectthemecolor", None) => Ok(Value::Long(match old {
                Color::Theme(i, _) => (1..=12).find(|n| mso_theme(*n) == Some(i)).unwrap_or(0),
                _ => 0,
            })),
            ("objectthemecolor", Some(v)) => {
                let i = mso_theme(v.to_i32()?).ok_or_else(VbError::invalid_call)?;
                self.paint(k, series, line, Color::Theme(i, 0))
            }
            ("tintandshade" | "brightness", None) => Ok(Value::Double(match old {
                Color::Theme(_, t) => f64::from(t) / 1000.0,
                _ => 0.0,
            })),
            ("tintandshade" | "brightness", Some(v)) => {
                let c = super::colors::Paint::read("tintandshade", &v)?.apply(old, None);
                self.paint(k, series, line, c)
            }
            _ => Err(VbError::no_member(name)),
        }
    }
}
