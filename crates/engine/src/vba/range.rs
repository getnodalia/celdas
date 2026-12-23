//! `Range`: cells, their values and formulas, formatting, and the structural calls on them.

use celdas_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef, Value as Cv, col_to_letters};
use celdas_model::{BorderLine, BorderStyle, HAlign, Style, Underline, VAlign};
use celdas_vba::{CallArg, VArray, Value, VbError, arg};
use serde_json::{Value as Json, json};

use super::colors::{Paint, is_color, read_color};
use super::host::{ExcelHost, WRITE_LIMIT, array_rows, engine_err, to_json, to_vba};
use super::objects::{RangeObj, Span, Styled, X, XObj};

type Result<T> = std::result::Result<T, VbError>;

/// Most cells one read may return as an array.
const READ_LIMIT: u64 = 5_000_000;

fn failed(what: &str) -> VbError {
    VbError::app(format!("{what} method of Range class failed"))
}

fn h_align(v: i32) -> Result<HAlign> {
    Ok(match v {
        1 => HAlign::General,
        -4131 => HAlign::Left,
        -4108 => HAlign::Center,
        -4152 => HAlign::Right,
        5 => HAlign::Fill,
        -4130 => HAlign::Justify,
        7 => HAlign::CenterAcross,
        -4117 => HAlign::Distributed,
        _ => return Err(VbError::app("Unable to set the HorizontalAlignment property of the Range class")),
    })
}

fn h_align_value(a: HAlign) -> i32 {
    match a {
        HAlign::General => 1,
        HAlign::Left => -4131,
        HAlign::Center => -4108,
        HAlign::Right => -4152,
        HAlign::Fill => 5,
        HAlign::Justify => -4130,
        HAlign::CenterAcross => 7,
        HAlign::Distributed => -4117,
    }
}

fn v_align(v: i32) -> Result<VAlign> {
    Ok(match v {
        -4160 => VAlign::Top,
        -4108 => VAlign::Center,
        -4107 => VAlign::Bottom,
        -4130 => VAlign::Justify,
        -4117 => VAlign::Distributed,
        _ => return Err(VbError::app("Unable to set the VerticalAlignment property of the Range class")),
    })
}

fn v_align_value(a: VAlign) -> i32 {
    match a {
        VAlign::Top => -4160,
        VAlign::Center => -4108,
        VAlign::Bottom => -4107,
        VAlign::Justify => -4130,
        VAlign::Distributed => -4117,
    }
}

/// The border style a line style and weight make.
fn border_style(line: i32, weight: Option<i32>) -> BorderStyle {
    match line {
        -4142 => BorderStyle::None,
        -4115 => {
            if weight == Some(-4138) {
                BorderStyle::MediumDashed
            } else {
                BorderStyle::Dashed
            }
        }
        -4118 => BorderStyle::Dotted,
        -4119 => BorderStyle::Double,
        4 => {
            if weight == Some(-4138) {
                BorderStyle::MediumDashDot
            } else {
                BorderStyle::DashDot
            }
        }
        5 => BorderStyle::DashDotDot,
        13 => BorderStyle::SlantDashDot,
        _ => match weight {
            Some(1) => BorderStyle::Hair,
            Some(-4138) => BorderStyle::Medium,
            Some(4) => BorderStyle::Thick,
            _ => BorderStyle::Thin,
        },
    }
}

fn line_style_value(s: BorderStyle) -> i32 {
    match s {
        BorderStyle::None => -4142,
        BorderStyle::Dashed | BorderStyle::MediumDashed => -4115,
        BorderStyle::Dotted | BorderStyle::Hair => -4118,
        BorderStyle::Double => -4119,
        BorderStyle::DashDot | BorderStyle::MediumDashDot => 4,
        BorderStyle::DashDotDot => 5,
        BorderStyle::SlantDashDot => 13,
        _ => 1,
    }
}

fn weight_value(s: BorderStyle) -> i32 {
    match s {
        BorderStyle::Hair => 1,
        BorderStyle::Medium | BorderStyle::MediumDashed | BorderStyle::MediumDashDot => -4138,
        BorderStyle::Thick | BorderStyle::Double => 4,
        _ => 2,
    }
}

/// Which side of a cell a border index names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
    DiagDown,
    DiagUp,
}

fn line_mut(b: &mut celdas_model::Borders, side: Side) -> &mut BorderLine {
    match side {
        Side::Left => &mut b.left,
        Side::Right => &mut b.right,
        Side::Top => &mut b.top,
        Side::Bottom => &mut b.bottom,
        Side::DiagDown => &mut b.diag_down,
        Side::DiagUp => &mut b.diag_up,
    }
}

/// A border line to put on `side`: what changes of the line that is there.
#[derive(Clone, Copy)]
enum Edit {
    Line(i32),
    Weight(i32),
    Color(Paint),
}

fn edited(old: BorderLine, e: Edit) -> BorderLine {
    match e {
        Edit::Line(l) => BorderLine { style: border_style(l, (old.style != BorderStyle::None).then_some(weight_value(old.style))), color: old.color },
        Edit::Weight(w) => BorderLine { style: border_style(line_style_value(old.style), Some(w)), color: old.color },
        Edit::Color(c) => {
            BorderLine { style: if old.style == BorderStyle::None { BorderStyle::Thin } else { old.style }, color: c.apply(old.color, Some(1)) }
        }
    }
}

/// The most cells that are looked at to see whether they need a format.
const PLAIN_CHECK: u64 = 10_000;

/// `Value2` knows neither dates nor amounts of money: they are plain numbers.
fn as_number(v: Value) -> Value {
    match v {
        Value::Date(n) => Value::Double(n),
        Value::Currency(_) => v.to_f64().map_or(v, Value::Double),
        Value::Array(a) => {
            let mut plain = a.borrow().clone();
            plain.data = plain.data.into_iter().map(as_number).collect();
            Value::array(plain)
        }
        v => v,
    }
}

/// The number format of a value that is a date, a time or an amount of money.
fn written_format(v: &Value) -> Option<&'static str> {
    match v {
        Value::Date(n) if (0.0..1.0).contains(n) => Some("h:mm:ss AM/PM"),
        Value::Date(n) if n.fract() != 0.0 => Some("m/d/yyyy h:mm"),
        Value::Date(_) => Some("m/d/yyyy"),
        Value::Currency(_) => Some("$#,##0.00"),
        _ => None,
    }
}

impl ExcelHost<'_> {
    fn range_a1(r: &RangeObj) -> serde_json::Value {
        json!({"sheet": &*r.sheet, "range": r.r.a1()})
    }

    /// Applies `f` to the style of the cells of `r`.
    pub(super) fn restyle(&mut self, r: &RangeObj, f: impl Fn(&mut Style)) -> Result<()> {
        self.flush()?;
        let p = Self::range_a1(r);
        let s = self.session(r.book)?;
        crate::cmd::format::apply_style(s, &p, f).map_err(engine_err)?;
        Ok(())
    }

    /// The style of the first cell of `r`.
    pub(super) fn first_style(&mut self, r: &RangeObj) -> Result<Style> {
        self.flush()?;
        let at = r.r.start;
        self.with_sheet(r.book, &r.sheet, |sh, wb| wb.styles.get(sh.style_id(at)).clone())
    }

    fn number_of_cells(r: &RangeObj) -> u64 {
        r.r.count()
    }

    /// The cell at 1-based (`row`, `col`) counted from the top left of `r`.
    fn relative_cell(r: &RangeObj, row: i32, col: i32) -> Result<CellRef> {
        let dr = i64::from(row) - 1;
        let dc = i64::from(col) - 1;
        r.r.start.offset(dr, dc).filter(|c| c.is_valid()).ok_or_else(|| VbError::app("Application-defined or object-defined error"))
    }

    pub(super) fn sub_range(&self, r: &RangeObj, area: RangeRef, span: Span) -> Value {
        self.range_obj(r.book, r.sheet.clone(), area, span)
    }

    /// `Range("A1:C9")(2, 3)`, `.Item(4)` and `Rows.Item(2)`.
    fn range_item(&mut self, r: &RangeObj, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        let one = match r.span {
            Span::Rows => "rows",
            Span::Cols => "columns",
            Span::Cells => "cells",
        };
        let v = self.range_member(r, one, args, None)?;
        match (assign, super::app::object_of(&v)) {
            (Some(new), Some(XObj::Range(r))) => self.range_member(&r, "value", &[], Some(new)),
            _ => Ok(v),
        }
    }

    /// `Range.Cells(RowIndex, ColumnIndex)`, where the column can be its letters.
    fn cells_member(&self, r: &RangeObj, args: &[CallArg]) -> Result<Value> {
        let at = match (arg(args, 0, "rowindex"), arg(args, 1, "columnindex")) {
            (None, _) => return Ok(self.sub_range(r, r.r, Span::Cells)),
            (Some(row), Some(col)) => {
                let letters = match col {
                    Value::Str(s) => celdas_core::letters_to_col(s.trim()).and_then(|c| i32::try_from(c).ok()),
                    _ => None,
                };
                let col = match letters {
                    Some(c) => c.saturating_add(1),
                    None => col.to_i32()?,
                };
                Self::relative_cell(r, row.to_i32()?, col)?
            }
            (Some(n), None) => {
                let n = i64::from(n.to_i32()?) - 1;
                let w = i64::from(r.r.width()).max(1);
                r.r.start.offset(n / w, n % w).filter(|c| c.is_valid()).ok_or_else(VbError::subscript)?
            }
        };
        Ok(self.sub_range(r, RangeRef::cell(at), Span::Cells))
    }

    fn insert_or_delete(&mut self, r: &RangeObj, insert: bool, args: &[CallArg]) -> Result<Value> {
        let sheet = &*r.sheet;
        let (id, params) = match r.span {
            Span::Rows => (if insert { "home.insertRows" } else { "home.deleteRows" }, json!({"sheet": sheet, "rows": r.r.a1()})),
            Span::Cols => (if insert { "home.insertColumns" } else { "home.deleteColumns" }, json!({"sheet": sheet, "cols": r.r.a1()})),
            Span::Cells => {
                let shift = Self::shift_of(args, if insert { "down" } else { "up" })?;
                (if insert { "home.insertCells" } else { "home.deleteCells" }, json!({"sheet": sheet, "range": r.r.a1(), "shift": shift}))
            }
        };
        self.run_value(r.book, id, params)
    }

    pub(super) fn range_member(&mut self, r: &RangeObj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        if r.more.is_some() {
            return self.areas_range_member(r, name, args, assign);
        }
        if name == "item" || (name.is_empty() && !args.is_empty()) {
            return self.range_item(r, args, assign);
        }
        match name {
            "" | "value" => match assign {
                Some(v) => self.set_values(r, &v).map(|()| Value::Empty),
                None => self.read_values(r, args),
            },
            "value2" => match assign {
                Some(v) => self.set_values(r, &as_number(v)).map(|()| Value::Empty),
                None => self.read_values(r, args).map(as_number),
            },
            "formular1c1" | "formular1c1local" => {
                let at = r.r.start;
                match assign {
                    Some(v) => {
                        let text = super::r1c1::to_a1(&v.to_text()?, at)?;
                        self.set_formula(r, &Value::string(text)).map(|()| Value::Empty)
                    }
                    None => {
                        self.flush()?;
                        let t = self.with_sheet(r.book, &r.sheet, |sh, wb| {
                            let expr = sh.cell(at).and_then(|c| c.formula.as_ref()).and_then(|f| f.expr());
                            expr.map_or_else(|| crate::display::edit_text(wb, sh, at), |e| format!("={}", celdas_formula::print_r1c1(&e, at)))
                        })?;
                        Ok(Value::string(t))
                    }
                }
            }
            "formula" | "formulalocal" | "formulaarray" => match assign {
                Some(v) => self.set_formula(r, &v).map(|()| Value::Empty),
                None => {
                    self.flush()?;
                    let at = r.r.start;
                    let t = self.with_sheet(r.book, &r.sheet, |sh, wb| crate::display::edit_text(wb, sh, at))?;
                    Ok(Value::string(t))
                }
            },
            "text" => {
                self.flush()?;
                let at = r.r.start;
                let t = self.with_sheet(r.book, &r.sheet, |sh, wb| crate::display::cell_text(wb, sh, at))?;
                Ok(Value::string(t))
            }
            "hasformula" => {
                self.flush()?;
                let at = r.r.start;
                Ok(Value::Bool(self.with_sheet(r.book, &r.sheet, |sh, _| sh.cell(at).is_some_and(|c| c.formula.is_some()))?))
            }
            "numberformat" | "numberformatlocal" => match assign {
                Some(v) => {
                    let code = v.to_text()?;
                    self.run(r.book, "home.numberFormat", json!({"sheet": &*r.sheet, "range": r.r.a1(), "code": code}))?;
                    Ok(Value::Empty)
                }
                None => Ok(Value::string(self.first_style(r)?.num_fmt.as_str().to_string())),
            },
            "count" => {
                let n = match r.span {
                    Span::Rows => u64::from(r.r.height()),
                    Span::Cols => u64::from(r.r.width()),
                    Span::Cells => Self::number_of_cells(r),
                };
                Ok(i32::try_from(n).map_or(Value::Double(n as f64), Value::Long))
            }
            "row" => Ok(Value::Long(r.r.start.row as i32 + 1)),
            "column" => Ok(Value::Long(r.r.start.col as i32 + 1)),
            "address" => Ok(Value::string(address(&r.r, args))),
            "left" | "top" | "width" | "height" => {
                let rr = r.r;
                let v = self.with_sheet(r.book, &r.sheet, |sh, _| match name {
                    "left" => sh.col_left(rr.start.col),
                    "top" => sh.row_top(rr.start.row),
                    "width" => sh.col_left(rr.end.col.saturating_add(1)) - sh.col_left(rr.start.col),
                    _ => sh.row_top(rr.end.row.saturating_add(1)) - sh.row_top(rr.start.row),
                })?;
                Ok(Value::Double(v))
            }
            "cells" => self.cells_member(r, args),
            "rows" | "columns" | "entirerow" | "entirecolumn" => {
                let cols = name == "columns" || name == "entirecolumn";
                let span = if cols { Span::Cols } else { Span::Rows };
                let whole = name.starts_with("entire");
                match arg(args, 0, "index") {
                    _ if whole => {
                        let area = if cols { RangeRef::cols(r.r.start.col, r.r.end.col) } else { RangeRef::rows(r.r.start.row, r.r.end.row) };
                        Ok(self.sub_range(r, area, span))
                    }
                    None => Ok(self.sub_range(r, r.r, span)),
                    Some(Value::Str(s)) if !cols || r.r.is_full_cols() || r.r.start.col == 0 => {
                        let t = s.trim();
                        let single = format!("{t}:{t}");
                        let area =
                            RangeRef::parse(t).filter(|x| x.is_full_cols()).or_else(|| RangeRef::parse(&single)).ok_or_else(|| failed("Columns"))?;
                        Ok(self.sub_range(r, area, span))
                    }
                    Some(v) => {
                        let i = i64::from(v.to_i32()?) - 1;
                        let area = if cols {
                            let c = i64::from(r.r.start.col) + i;
                            let c = u32::try_from(c).ok().filter(|c| *c <= r.r.end.col.max(MAX_COLS - 1)).ok_or_else(VbError::subscript)?;
                            RangeRef::new(CellRef::new(r.r.start.row, c), CellRef::new(r.r.end.row, c))
                        } else {
                            let w = i64::from(r.r.start.row) + i;
                            let w = u32::try_from(w).ok().filter(|w| *w < MAX_ROWS).ok_or_else(VbError::subscript)?;
                            RangeRef::new(CellRef::new(w, r.r.start.col), CellRef::new(w, r.r.end.col))
                        };
                        Ok(self.sub_range(r, area, span))
                    }
                }
            }
            "offset" => {
                let dr = arg(args, 0, "rowoffset").map(Value::to_i32).transpose()?.unwrap_or(0);
                let dc = arg(args, 1, "columnoffset").map(Value::to_i32).transpose()?.unwrap_or(0);
                let a = r.r.start.offset(i64::from(dr), i64::from(dc)).filter(|c| c.is_valid());
                let b = r.r.end.offset(i64::from(dr), i64::from(dc)).filter(|c| c.is_valid());
                match (a, b) {
                    (Some(a), Some(b)) => Ok(self.sub_range(r, RangeRef::new(a, b), r.span)),
                    _ => Err(VbError::app("Application-defined or object-defined error")),
                }
            }
            "resize" => {
                let rows = arg(args, 0, "rowsize").map(Value::to_i32).transpose()?.unwrap_or(r.r.height() as i32);
                let cols = arg(args, 1, "columnsize").map(Value::to_i32).transpose()?.unwrap_or(r.r.width() as i32);
                if rows < 1 || cols < 1 {
                    return Err(VbError::invalid_call());
                }
                let end = r.r.start.offset(i64::from(rows) - 1, i64::from(cols) - 1).filter(|c| c.is_valid()).ok_or_else(VbError::invalid_call)?;
                Ok(self.sub_range(r, RangeRef::new(r.r.start, end), Span::Cells))
            }
            "range" => {
                let inner = self.range_from_args(r.book, &r.sheet, args)?.r;
                let origin = r.r.start;
                let a = origin.offset(i64::from(inner.start.row), i64::from(inner.start.col));
                let b = origin.offset(i64::from(inner.end.row), i64::from(inner.end.col));
                match (a, b) {
                    (Some(a), Some(b)) if a.is_valid() && b.is_valid() => Ok(self.sub_range(r, RangeRef::new(a, b), Span::Cells)),
                    _ => Err(failed("Range")),
                }
            }
            "end" => {
                let dir = arg(args, 0, "direction").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let (dr, dc) = match dir {
                    -4162 => (-1, 0),
                    -4121 => (1, 0),
                    -4159 => (0, -1),
                    -4161 => (0, 1),
                    _ => return Err(VbError::invalid_call()),
                };
                self.flush()?;
                let start = r.r.start;
                let at = self.with_sheet(r.book, &r.sheet, |sh, _| end_of(sh, start, dr, dc))?;
                Ok(self.sub_range(r, RangeRef::cell(at), Span::Cells))
            }
            "currentregion" => {
                self.flush()?;
                let start = r.r.start;
                let area = self.with_sheet(r.book, &r.sheet, |sh, _| current_region(sh, start))?;
                Ok(self.sub_range(r, area, Span::Cells))
            }
            "clearcontents" => self.simple(r, "edit.clearContents"),
            "clearformats" => self.simple(r, "edit.clearFormats"),
            "clear" => self.simple(r, "edit.clearAll"),
            "clearcomments" => self.simple(r, "edit.clearComments"),
            "merge" => {
                let across = arg(args, 0, "across").map(Value::to_bool).transpose()?.unwrap_or(false);
                self.simple(r, if across { "home.mergeAcross" } else { "home.mergeCells" })
            }
            "unmerge" => self.simple(r, "home.unmergeCells"),
            "mergecells" => {
                self.flush()?;
                let at = r.r.start;
                Ok(Value::Bool(self.with_sheet(r.book, &r.sheet, |sh, _| sh.merge_at(at).is_some())?))
            }
            "autofit" => match r.span {
                Span::Cols => self.run_value(r.book, "home.autofitColumnWidth", json!({"sheet": &*r.sheet, "cols": r.r.a1()})),
                Span::Rows => self.run_value(r.book, "home.autofitRowHeight", json!({"sheet": &*r.sheet, "rows": r.r.a1()})),
                Span::Cells => Err(failed("AutoFit")),
            },
            "rowheight" => match assign {
                Some(v) => {
                    let h = v.to_f64()?;
                    let rows = RangeRef::rows(r.r.start.row, r.r.end.row).a1();
                    self.run_value(r.book, "home.rowHeight", json!({"sheet": &*r.sheet, "rows": rows, "points": h}))
                }
                None => {
                    let row = r.r.start.row;
                    Ok(Value::Double(f64::from(self.with_sheet(r.book, &r.sheet, |sh, _| sh.row_height(row))?)))
                }
            },
            "columnwidth" => match assign {
                Some(v) => {
                    let w = v.to_f64()?;
                    let cols = RangeRef::cols(r.r.start.col, r.r.end.col).a1();
                    self.run_value(r.book, "home.columnWidth", json!({"sheet": &*r.sheet, "cols": cols, "chars": w}))
                }
                None => {
                    let col = r.r.start.col;
                    let pts = self.with_sheet(r.book, &r.sheet, |sh, _| sh.col_width(col))?;
                    Ok(Value::Double(celdas_model::points_to_chars(f64::from(pts))))
                }
            },
            "horizontalalignment" => match assign {
                Some(v) => {
                    let a = h_align(v.to_i32()?)?;
                    self.restyle(r, move |st| st.align.h = a).map(|()| Value::Empty)
                }
                None => Ok(Value::Long(h_align_value(self.first_style(r)?.align.h))),
            },
            "verticalalignment" => match assign {
                Some(v) => {
                    let a = v_align(v.to_i32()?)?;
                    self.restyle(r, move |st| st.align.v = a).map(|()| Value::Empty)
                }
                None => Ok(Value::Long(v_align_value(self.first_style(r)?.align.v))),
            },
            "wraptext" => match assign {
                Some(v) => {
                    let on = v.to_bool()?;
                    self.restyle(r, move |st| st.align.wrap = on).map(|()| Value::Empty)
                }
                None => Ok(Value::Bool(self.first_style(r)?.align.wrap)),
            },
            "shrinktofit" => match assign {
                Some(v) => {
                    let on = v.to_bool()?;
                    self.restyle(r, move |st| st.align.shrink = on).map(|()| Value::Empty)
                }
                None => Ok(Value::Bool(self.first_style(r)?.align.shrink)),
            },
            "indentlevel" => match assign {
                Some(v) => {
                    let n = u8::try_from(v.to_i32()?.clamp(0, 15)).unwrap_or(0);
                    self.restyle(r, move |st| st.align.indent = n).map(|()| Value::Empty)
                }
                None => Ok(Value::Long(i32::from(self.first_style(r)?.align.indent))),
            },
            "areas" => self.areas_member(r, "item_or_all", args),
            "listobject" => self.table_at(r),
            "pivottable" => self.pivot_at(r),
            "specialcells" => self.special_cells(r, args),
            "name" => self.range_name(r, assign),
            "font" | "interior" => Ok(self.look(Styled::Cells(r.clone()), name)),
            "borders" => match arg(args, 0, "index") {
                None => Ok(self.look(Styled::Cells(r.clone()), name)),
                Some(v) => Ok(X::value(XObj::Borders(Styled::Cells(r.clone()), Some(v.to_i32()?)))),
            },
            "formatconditions" => match arg(args, 0, "index") {
                None => Ok(X::value(XObj::Rules(r.clone()))),
                Some(_) => self.rules_member(r, "item", args),
            },
            "validation" => Ok(X::value(XObj::Validation(r.clone()))),
            "goalseek" => self.goal_seek(r, args),
            "worksheet" | "parent" => Ok(X::value(XObj::Sheet(r.book, r.sheet.clone()))),
            "select" | "activate" => {
                self.run(r.book, "sheet.activate", json!({"sheet": &*r.sheet}))?;
                self.run(r.book, "selection.set", json!({"range": r.r.a1(), "sheet": &*r.sheet}))?;
                Ok(Value::Empty)
            }
            "delete" | "insert" => self.insert_or_delete(r, name == "insert", args),
            _ => match self.range_action(r, name, args, assign)? {
                Some(v) => Ok(v),
                None => Err(VbError::no_member(name)),
            },
        }
    }

    pub(super) fn simple(&mut self, r: &RangeObj, id: &str) -> Result<Value> {
        self.run_value(r.book, id, Self::range_a1(r))
    }

    pub(super) fn run_value(&mut self, book: usize, id: &str, params: Json) -> Result<Value> {
        self.run(book, id, params).map(|_| Value::Empty)
    }

    // ---- values

    /// The cells of `r` as a list, row by row (what `For Each` visits).
    pub(super) fn range_cells(&mut self, r: &RangeObj) -> Result<Vec<Value>> {
        let areas = r.areas();
        let n = areas.iter().fold(0u64, |n, a| n.saturating_add(a.count()));
        if n > READ_LIMIT {
            return Err(VbError::new(7, "Out of memory"));
        }
        Ok(areas.iter().flat_map(RangeRef::iter).map(|c| self.range_obj(r.book, r.sheet.clone(), RangeRef::cell(c), Span::Cells)).collect())
    }

    fn read_values(&mut self, r: &RangeObj, args: &[CallArg]) -> Result<Value> {
        let _ = args;
        if r.r.is_single()
            && let Some(v) = self.pending_value(r.book, &r.sheet, r.r.start)
        {
            let at = r.r.start;
            let date = |sh: &celdas_model::Sheet, wb: &celdas_model::Workbook| {
                crate::display::parsed(wb.styles.get(sh.style_id(at)).num_fmt.as_str()).is_date()
            };
            return Ok(match v {
                Value::Double(n) if self.with_sheet(r.book, &r.sheet, date)? => Value::Date(n),
                v => v,
            });
        }
        self.flush()?;
        let n = r.r.count();
        if n > READ_LIMIT {
            return Err(VbError::new(7, "Out of memory"));
        }
        let rr = r.r;
        let rows = self.with_sheet(r.book, &r.sheet, |sh, wb| {
            let mut out: Vec<Vec<Value>> = Vec::with_capacity(rr.height() as usize);
            for row in rr.start.row..=rr.end.row {
                let mut line = Vec::with_capacity(rr.width() as usize);
                for col in rr.start.col..=rr.end.col {
                    let at = CellRef::new(row, col);
                    let v = sh.value(at);
                    let date = matches!(v, Cv::Number(_)) && crate::display::parsed(wb.styles.get(sh.style_id(at)).num_fmt.as_str()).is_date();
                    line.push(to_vba(&v, date));
                }
                out.push(line);
            }
            out
        })?;
        if r.r.is_single() {
            return Ok(rows.into_iter().next().and_then(|l| l.into_iter().next()).unwrap_or(Value::Empty));
        }
        let (h, w) = (rows.len() as i32, rr.width() as i32);
        let mut arr = VArray::new(vec![(1, h), (1, w)], Value::Empty)?;
        for (i, line) in rows.into_iter().enumerate() {
            for (j, v) in line.into_iter().enumerate() {
                arr.set(&[i as i32 + 1, j as i32 + 1], v)?;
            }
        }
        Ok(Value::array(arr))
    }

    /// Gives the cells of `r` that have no number format the one that Excel gives a date or an
    /// amount of money that a macro writes in them.
    fn dress(&mut self, r: &RangeObj, code: &'static str) -> Result<()> {
        let plain = |st: &Style| st.num_fmt.as_str().eq_ignore_ascii_case("general");
        // Cells beyond the ones in use share the style of their row or column.
        if r.r.count() <= PLAIN_CHECK && !self.with_sheet(r.book, &r.sheet, |sh, wb| r.r.iter().any(|at| plain(wb.styles.get(sh.style_id(at)))))? {
            return Ok(());
        }
        let format = celdas_model::NumFmt::new(code);
        self.restyle(r, move |st| {
            if plain(st) {
                st.num_fmt = format.clone();
            }
        })
    }

    /// [`ExcelHost::dress`] for the values of an array: each run of one kind down a column.
    fn dress_rows(&mut self, r: &RangeObj, rows: &[Vec<Value>]) -> Result<()> {
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        for col in 0..width {
            let code = |row: usize| rows.get(row).and_then(|line| line.get(col)).and_then(written_format);
            let mut row = 0;
            while row < rows.len() {
                let start = row;
                let kind = code(row);
                while row < rows.len() && code(row) == kind {
                    row += 1;
                }
                let Some(kind) = kind else { continue };
                let corner = |row: usize| r.r.start.offset(row as i64, col as i64).filter(|c| c.is_valid());
                if let (Some(a), Some(b)) = (corner(start), corner(row - 1)) {
                    let run = RangeObj { r: RangeRef::new(a, b), span: Span::Cells, more: None, ..r.clone() };
                    self.dress(&run, kind)?;
                }
            }
        }
        Ok(())
    }

    fn set_values(&mut self, r: &RangeObj, v: &Value) -> Result<()> {
        if let Some(rows) = array_rows(v) {
            let width = rows.iter().map(Vec::len).max().unwrap_or(0) as u64;
            if (rows.len() as u64).saturating_mul(width) > WRITE_LIMIT {
                return Err(VbError::new(7, "Out of memory"));
            }
            self.dress_rows(r, &rows)?;
            for (i, line) in rows.iter().enumerate() {
                for (j, cell) in line.iter().enumerate() {
                    let at =
                        r.r.start
                            .offset(i as i64, j as i64)
                            .filter(|c| c.is_valid())
                            .ok_or_else(|| VbError::app("Application-defined or object-defined error"))?;
                    self.queue_write(r.book, &r.sheet, at, to_json(cell)?)?;
                }
            }
            return self.wrote(r);
        }
        let j = to_json(v)?;
        if r.r.count() > WRITE_LIMIT {
            return Err(VbError::new(7, "Out of memory"));
        }
        if let Some(code) = written_format(v) {
            self.dress(r, code)?;
        }
        for at in r.r.iter() {
            self.queue_write(r.book, &r.sheet, at, j.clone())?;
        }
        self.wrote(r)
    }

    fn set_formula(&mut self, r: &RangeObj, v: &Value) -> Result<()> {
        let text = v.to_text()?;
        if r.r.is_single() {
            self.queue_write(r.book, &r.sheet, r.r.start, Json::String(text))?;
            return self.wrote(r);
        }
        self.flush()?;
        self.run(r.book, "range.fill", json!({"sheet": &*r.sheet, "range": r.r.a1(), "input": text, "origin": r.r.start.a1()}))?;
        Ok(())
    }

    // ---- font, interior, borders

    pub(super) fn font_member(&mut self, of: &Styled, name: &str, assign: Option<Value>) -> Result<Value> {
        if let Some(r) = of.several() {
            return self.each_area(r, assign, |h, one, v| h.font_member(&Styled::Cells(one.clone()), name, v));
        }
        match name {
            "bold" => match assign {
                Some(v) => {
                    let (on, says) = (v.to_bool()?, matches!(of, Styled::Rule(_)));
                    self.restyle_any(of, move |st| {
                        st.font.bold = on;
                        st.dxf_stated.bold = says && !on;
                    })
                    .map(|()| Value::Empty)
                }
                None => Ok(Value::Bool(self.style_of(of)?.font.bold)),
            },
            "italic" => match assign {
                Some(v) => {
                    let (on, says) = (v.to_bool()?, matches!(of, Styled::Rule(_)));
                    self.restyle_any(of, move |st| {
                        st.font.italic = on;
                        st.dxf_stated.italic = says && !on;
                    })
                    .map(|()| Value::Empty)
                }
                None => Ok(Value::Bool(self.style_of(of)?.font.italic)),
            },
            "strikethrough" => match assign {
                Some(v) => {
                    let (on, says) = (v.to_bool()?, matches!(of, Styled::Rule(_)));
                    self.restyle_any(of, move |st| {
                        st.font.strike = on;
                        st.dxf_stated.strike = says && !on;
                    })
                    .map(|()| Value::Empty)
                }
                None => Ok(Value::Bool(self.style_of(of)?.font.strike)),
            },
            "underline" => match assign {
                Some(v) => {
                    // xlUnderlineStyleNone is -4142, Double -4119, SingleAccounting 4 and
                    // DoubleAccounting 5; any other value is a single underline.
                    let u = match v.to_i32()? {
                        -4142 => Underline::None,
                        -4119 => Underline::Double,
                        4 => Underline::SingleAccounting,
                        5 => Underline::DoubleAccounting,
                        _ => Underline::Single,
                    };
                    self.restyle_any(of, move |st| st.font.underline = u).map(|()| Value::Empty)
                }
                None => Ok(Value::Long(match self.style_of(of)?.font.underline {
                    Underline::None => -4142,
                    Underline::Single => 2,
                    Underline::Double => -4119,
                    Underline::SingleAccounting => 4,
                    Underline::DoubleAccounting => 5,
                })),
            },
            "size" => match assign {
                Some(v) => {
                    let n = v.to_f64()?;
                    if !(1.0..=409.0).contains(&n) {
                        return Err(VbError::app("Unable to set the Size property of the Font class"));
                    }
                    self.restyle_any(of, move |st| st.font.size = n as f32).map(|()| Value::Empty)
                }
                None => Ok(Value::Double(f64::from(self.style_of(of)?.font.size))),
            },
            "name" => match assign {
                Some(v) => {
                    let n = v.to_text()?;
                    self.restyle_any(of, move |st| st.font.name = n.clone()).map(|()| Value::Empty)
                }
                None => Ok(Value::string(self.style_of(of)?.font.name)),
            },
            _ if is_color(name) => self.font_color(of, name, assign),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// The border lines of `r` that an index names, as the strips of cells each belongs to.
    fn border_strips(r: &RangeObj, index: Option<i32>) -> Result<Vec<(RangeRef, Side)>> {
        let a = r.r;
        let top = RangeRef::new(a.start, CellRef::new(a.start.row, a.end.col));
        let bottom = RangeRef::new(CellRef::new(a.end.row, a.start.col), a.end);
        let left = RangeRef::new(a.start, CellRef::new(a.end.row, a.start.col));
        let right = RangeRef::new(CellRef::new(a.start.row, a.end.col), a.end);
        let mut out = Vec::new();
        let inside_h = |out: &mut Vec<(RangeRef, Side)>| {
            if a.height() > 1 {
                out.push((RangeRef::new(a.start, CellRef::new(a.end.row - 1, a.end.col)), Side::Bottom));
                out.push((RangeRef::new(CellRef::new(a.start.row + 1, a.start.col), a.end), Side::Top));
            }
        };
        let inside_v = |out: &mut Vec<(RangeRef, Side)>| {
            if a.width() > 1 {
                out.push((RangeRef::new(a.start, CellRef::new(a.end.row, a.end.col - 1)), Side::Right));
                out.push((RangeRef::new(CellRef::new(a.start.row, a.start.col + 1), a.end), Side::Left));
            }
        };
        match index {
            None => {
                out.extend([(top, Side::Top), (bottom, Side::Bottom), (left, Side::Left), (right, Side::Right)]);
                inside_h(&mut out);
                inside_v(&mut out);
            }
            Some(7) => out.push((left, Side::Left)),
            Some(8) => out.push((top, Side::Top)),
            Some(9) => out.push((bottom, Side::Bottom)),
            Some(10) => out.push((right, Side::Right)),
            Some(11) => inside_v(&mut out),
            Some(12) => inside_h(&mut out),
            Some(5) => out.push((a, Side::DiagDown)),
            Some(6) => out.push((a, Side::DiagUp)),
            Some(_) => return Err(VbError::subscript()),
        }
        Ok(out)
    }

    /// A border property as text of the line it is read from.
    fn read_border(&mut self, book: usize, name: &str, line: BorderLine) -> Result<Value> {
        Ok(match name {
            "linestyle" => Value::Long(line_style_value(line.style)),
            "weight" => Value::Long(weight_value(line.style)),
            _ => {
                let theme = self.theme(book)?;
                let none = if line.style == BorderStyle::None { -4142 } else { -4105 };
                read_color(name, line.color, &theme, (0, none))
            }
        })
    }

    pub(super) fn borders_member(&mut self, of: &Styled, index: Option<i32>, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        // `Borders(xlEdgeLeft)` reached through the collection's default member.
        if name.is_empty() || name == "item" {
            let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
            return Ok(X::value(XObj::Borders(of.clone(), Some(i))));
        }
        if let Some(r) = of.several() {
            return self.each_area(r, assign, |h, one, v| h.borders_member(&Styled::Cells(one.clone()), index, name, args, v));
        }
        // `Value` of the collection is its line style.
        let name = if name == "value" { "linestyle" } else { name };
        if !is_color(name) && name != "linestyle" && name != "weight" {
            return Err(VbError::no_member(name));
        }
        let e = match &assign {
            None => None,
            Some(v) if name == "linestyle" => Some(Edit::Line(v.to_i32()?)),
            Some(v) if name == "weight" => Some(Edit::Weight(v.to_i32()?)),
            // Recorded macros say which line they mean by "automatic": the line stays, in the text's colour.
            Some(v) => Some(Edit::Color(Paint::read(name, v)?)),
        };
        let r = match of {
            Styled::Cells(r) => r,
            Styled::Rule(_) => {
                let sides = rule_sides(index)?;
                let Some(e) = e else {
                    let mut st = self.style_of(of)?;
                    let line = sides.first().map(|s| *line_mut(&mut st.borders, *s)).unwrap_or_default();
                    return self.read_border(of.book(), name, line);
                };
                self.restyle_any(of, |st| {
                    for side in &sides {
                        let l = line_mut(&mut st.borders, *side);
                        *l = edited(*l, e);
                    }
                })?;
                return Ok(Value::Empty);
            }
        };
        let Some(e) = e else {
            let strips = Self::border_strips(r, index)?;
            let Some((_, side)) = strips.first().copied() else { return Ok(Value::Empty) };
            let mut style = self.first_style(r)?;
            let line = *line_mut(&mut style.borders, side);
            return self.read_border(r.book, name, line);
        };
        for (area, side) in Self::border_strips(r, index)? {
            let sub = RangeObj { book: r.book, sheet: r.sheet.clone(), r: area, span: Span::Cells, more: None };
            self.restyle(&sub, move |st| {
                let l = line_mut(&mut st.borders, side);
                *l = edited(*l, e);
            })?;
            // A line is shared by the two cells it lies between: taking it away takes it from the
            // neighbour too (the Borders command does the same).
            if matches!(e, Edit::Line(-4142)) {
                let (dr, dc, facing) = match side {
                    Side::Top => (-1, 0, Side::Bottom),
                    Side::Bottom => (1, 0, Side::Top),
                    Side::Left => (0, -1, Side::Right),
                    Side::Right => (0, 1, Side::Left),
                    _ => continue,
                };
                let (a, b) = (area.start.offset(dr, dc).filter(|c| c.is_valid()), area.end.offset(dr, dc).filter(|c| c.is_valid()));
                if let (Some(a), Some(b)) = (a, b) {
                    let next = RangeObj { book: r.book, sheet: r.sheet.clone(), r: RangeRef::new(a, b), span: Span::Cells, more: None };
                    self.restyle(&next, move |st| *line_mut(&mut st.borders, facing) = BorderLine::default())?;
                }
            }
        }
        Ok(Value::Empty)
    }
}

/// The sides of a rule's border an index names (`xlLeft`… or `xlEdgeLeft`…).
fn rule_sides(index: Option<i32>) -> Result<Vec<Side>> {
    Ok(match index {
        None => vec![Side::Left, Side::Right, Side::Top, Side::Bottom],
        Some(-4131 | 7) => vec![Side::Left],
        Some(-4152 | 10) => vec![Side::Right],
        Some(-4160 | 8) => vec![Side::Top],
        Some(-4107 | 9) => vec![Side::Bottom],
        Some(_) => return Err(VbError::subscript()),
    })
}

/// `A1`-style address of `r` as `Range.Address` writes it: absolute unless the arguments say not.
pub(super) fn address(r: &RangeRef, args: &[CallArg]) -> String {
    let row_abs = arg(args, 0, "rowabsolute").and_then(|v| v.to_bool().ok()).unwrap_or(true);
    let col_abs = arg(args, 1, "columnabsolute").and_then(|v| v.to_bool().ok()).unwrap_or(true);
    let cell = |c: CellRef| format!("{}{}{}{}", if col_abs { "$" } else { "" }, col_to_letters(c.col), if row_abs { "$" } else { "" }, c.row + 1);
    let row = |n: u32| format!("{}{}", if row_abs { "$" } else { "" }, n + 1);
    let col = |n: u32| format!("{}{}", if col_abs { "$" } else { "" }, col_to_letters(n));
    // Whole rows and columns are named without the other half.
    if r.is_full_rows() {
        format!("{}:{}", row(r.start.row), row(r.end.row))
    } else if r.is_full_cols() {
        format!("{}:{}", col(r.start.col), col(r.end.col))
    } else if r.is_single() {
        cell(r.start)
    } else {
        format!("{}:{}", cell(r.start), cell(r.end))
    }
}

/// `Range.End(direction)`: where Ctrl+Arrow lands from `start`.
fn end_of(sh: &celdas_model::Sheet, start: CellRef, dr: i64, dc: i64) -> CellRef {
    let empty = |c: CellRef| sh.value(c).is_empty();
    let next = |c: CellRef| c.offset(dr, dc).filter(|n| n.is_valid());
    let mut c = start;
    let Some(n) = next(c) else { return c };
    if !empty(c) && !empty(n) {
        c = n;
        while let Some(n) = next(c).filter(|n| !empty(*n)) {
            c = n;
        }
    } else {
        c = n;
        while empty(c) {
            match next(c) {
                Some(n) => c = n,
                None => break,
            }
        }
    }
    c
}

/// The block of cells around `start` that no empty row and column separate (`CurrentRegion`).
fn current_region(sh: &celdas_model::Sheet, start: CellRef) -> RangeRef {
    let mut r = RangeRef::cell(start);
    loop {
        let mut grown = false;
        let ring =
            |r: &RangeRef| (r.start.row.saturating_sub(1), r.end.row.saturating_add(1), r.start.col.saturating_sub(1), r.end.col.saturating_add(1));
        let (t, b, l, rt) = ring(&r);
        let wider = RangeRef::new(CellRef::new(t, l), CellRef::new(b.min(MAX_ROWS - 1), rt.min(MAX_COLS - 1)));
        // A neighbouring row or column that holds anything next to the block joins it.
        if r.start.row > 0 && (wider.start.col..=wider.end.col).any(|c| !sh.value(CellRef::new(t, c)).is_empty()) {
            r.start.row = t;
            grown = true;
        }
        if r.end.row + 1 < MAX_ROWS && (wider.start.col..=wider.end.col).any(|c| !sh.value(CellRef::new(b, c)).is_empty()) {
            r.end.row = b;
            grown = true;
        }
        if r.start.col > 0 && (r.start.row..=r.end.row).any(|row| !sh.value(CellRef::new(row, l)).is_empty()) {
            r.start.col = l;
            grown = true;
        }
        if r.end.col + 1 < MAX_COLS && (r.start.row..=r.end.row).any(|row| !sh.value(CellRef::new(row, rt)).is_empty()) {
            r.end.col = rt;
            grown = true;
        }
        if !grown {
            return r;
        }
    }
}
