// SPDX-License-Identifier: MIT OR Apache-2.0
//! Ranges of several areas: `Union`, `Intersect`, `Range("A1,C3")` and `Range.Areas`. What a
//! macro sets or runs on such a range happens to each area; what it reads comes from the first
//! one, as in Excel, except the count, the address and the cells of `For Each`, which cover all.

use celdas_core::RangeRef;
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::json;

use super::app::object_of;
use super::host::ExcelHost;
use super::objects::{RangeObj, Span, Styled, X, XObj};
use super::range::address;

type Result<T> = std::result::Result<T, VbError>;

/// The most areas one range holds.
pub(super) const MAX_AREAS: usize = 20_000;

/// Methods that run on each area of the range.
const EACH: &[&str] =
    &["clear", "clearcontents", "clearformats", "clearcomments", "merge", "unmerge", "autofit", "filldown", "fillright", "fillup", "fillleft"];
/// Methods Excel refuses on a range of several areas, or that Celdas has only for one.
const ONE_ONLY: &[&str] = &["cut", "pastespecial", "sort", "autofilter", "insert", "find", "currentregion", "resize"];

/// Adds an area to a list, leaving out what an area already covers and growing one that the new
/// area continues, so cells added one by one make one block (`Union` in a loop).
fn add_area(areas: &mut Vec<RangeRef>, r: RangeRef) {
    if areas.iter().any(|a| a.union(&r) == *a) {
        return;
    }
    let joins = |a: &RangeRef| !a.intersects(&r) && a.union(&r).count() == a.count().saturating_add(r.count());
    // The latest area first: a loop grows the one it last added to.
    match areas.iter().rposition(joins) {
        Some(i) => {
            if let Some(a) = areas.get_mut(i) {
                *a = a.union(&r);
            }
        }
        None => areas.push(r),
    }
}

impl ExcelHost<'_> {
    /// The ranges given to `Union` or `Intersect`: two or more, all on one sheet.
    fn ranges_of(args: &[CallArg], what: &str) -> Result<Vec<RangeObj>> {
        let ranges: Vec<RangeObj> = args
            .iter()
            .filter(|a| !matches!(a.value, Value::Missing))
            .map(|a| match object_of(&a.value) {
                Some(XObj::Range(r)) => Ok(r),
                _ => Err(VbError::type_mismatch()),
            })
            .collect::<Result<_>>()?;
        let one_sheet = ranges.windows(2).all(|w| matches!(w, [a, b] if a.book == b.book && a.sheet == b.sheet));
        if ranges.is_empty() || !one_sheet {
            return Err(VbError::app(format!("Method '{what}' of object '_Global' failed")));
        }
        Ok(ranges)
    }

    pub(super) fn union(&self, args: &[CallArg]) -> Result<Value> {
        let ranges = Self::ranges_of(args, "Union")?;
        let Some(first) = ranges.first() else { return Err(VbError::invalid_call()) };
        let mut areas = first.areas();
        for r in ranges.iter().skip(1).flat_map(RangeObj::areas) {
            add_area(&mut areas, r);
        }
        if areas.len() > MAX_AREAS {
            return Err(VbError::new(7, "Out of memory"));
        }
        // Whole rows stay rows (`Union(...).Delete` removes them) when every part is rows.
        let span = if ranges.iter().all(|r| r.span == first.span) { first.span } else { Span::Cells };
        let whole = first.with_areas(areas).map(|r| RangeObj { span, ..r });
        Ok(whole.map_or(Value::nothing(), |r| X::value(XObj::Range(r))))
    }

    /// `Intersect`: the cells every range has, or `Nothing`.
    pub(super) fn intersect(&self, args: &[CallArg]) -> Result<Value> {
        let ranges = Self::ranges_of(args, "Intersect")?;
        let Some(first) = ranges.first() else { return Err(VbError::invalid_call()) };
        let mut areas = first.areas();
        for r in ranges.iter().skip(1) {
            let other = r.areas();
            let mut both = Vec::new();
            for a in &areas {
                for hit in other.iter().filter_map(|b| a.intersection(b)) {
                    add_area(&mut both, hit);
                    if both.len() > MAX_AREAS {
                        return Err(VbError::new(7, "Out of memory"));
                    }
                }
            }
            areas = both;
        }
        let whole = first.with_areas(areas).map(|r| RangeObj { span: Span::Cells, ..r });
        Ok(whole.map_or(Value::nothing(), |r| X::value(XObj::Range(r))))
    }

    /// Sets a property on every area of `r`, or reads it from the first.
    pub(super) fn each_area(
        &mut self,
        r: &RangeObj,
        assign: Option<Value>,
        mut f: impl FnMut(&mut Self, &RangeObj, Option<Value>) -> Result<Value>,
    ) -> Result<Value> {
        let Some(v) = assign else { return f(self, &r.area(r.r), None) };
        for a in r.areas() {
            f(self, &r.area(a), Some(v.clone()))?;
        }
        Ok(Value::Empty)
    }

    /// A member of a range of several areas.
    pub(super) fn areas_range_member(&mut self, r: &RangeObj, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        // The name belongs to the whole range, not to each area.
        if name == "name" {
            return self.range_name(r, assign);
        }
        if assign.is_some() {
            return self.each_area(r, assign, |h, one, v| h.range_member(one, name, args, v));
        }
        match name {
            "areas" => self.areas_member(r, "item_or_all", args),
            "font" => Ok(X::value(XObj::Font(Styled::Cells(r.clone())))),
            "interior" => Ok(X::value(XObj::Interior(Styled::Cells(r.clone())))),
            "borders" => {
                let index = arg(args, 0, "index").map(Value::to_i32).transpose()?;
                Ok(X::value(XObj::Borders(Styled::Cells(r.clone()), index)))
            }
            "count" | "countlarge" => {
                let n = r.areas().iter().fold(0u64, |n, a| {
                    n.saturating_add(match r.span {
                        Span::Rows => u64::from(a.height()),
                        Span::Cols => u64::from(a.width()),
                        Span::Cells => a.count(),
                    })
                });
                Ok(i32::try_from(n).map_or(Value::Double(n as f64), Value::Long))
            }
            "address" => Ok(Value::string(r.areas().iter().map(|a| address(a, args)).collect::<Vec<_>>().join(","))),
            "cells" if args.is_empty() => Ok(X::value(XObj::Range(RangeObj { span: Span::Cells, ..r.clone() }))),
            "entirerow" | "entirecolumn" | "offset" => {
                let mut areas = Vec::new();
                let mut span = r.span;
                for a in r.areas() {
                    if let Some(XObj::Range(moved)) = object_of(&self.range_member(&r.area(a), name, args, None)?) {
                        span = moved.span;
                        add_area(&mut areas, moved.r);
                    }
                }
                let whole = r.with_areas(areas).map(|r| RangeObj { span, ..r });
                Ok(whole.map_or(Value::nothing(), |r| X::value(XObj::Range(r))))
            }
            "select" | "activate" => {
                let list = r.areas().iter().map(RangeRef::a1).collect::<Vec<_>>().join(",");
                self.run(r.book, "sheet.activate", json!({"sheet": &*r.sheet}))?;
                self.run(r.book, "selection.set", json!({"range": list, "sheet": &*r.sheet}))?;
                Ok(Value::Empty)
            }
            // From the bottom (and the right) up, so what is left to delete stays where it was.
            "delete" => {
                let mut areas = r.areas();
                areas.sort_by_key(|a| std::cmp::Reverse((a.start.row, a.start.col)));
                if areas.iter().enumerate().any(|(i, a)| areas.iter().skip(i + 1).any(|b| a.intersects(b))) {
                    return Err(VbError::app("That command cannot be used on overlapping selections."));
                }
                for a in areas {
                    self.range_member(&r.area(a), name, args, None)?;
                }
                Ok(Value::Empty)
            }
            _ if EACH.contains(&name) => {
                for a in r.areas() {
                    self.range_member(&r.area(a), name, args, None)?;
                }
                Ok(Value::Empty)
            }
            "copy" => Ok(self.range_action(r, name, args, None)?.unwrap_or(Value::Empty)),
            "specialcells" => {
                let mut areas = Vec::new();
                for a in r.areas() {
                    match self.special_cells(&r.area(a), args) {
                        Ok(v) => areas
                            .extend(object_of(&v).into_iter().filter_map(|o| if let XObj::Range(x) = o { Some(x.areas()) } else { None }).flatten()),
                        Err(e) if e.number == 1004 && e.description == super::filters::NO_CELLS => {}
                        Err(e) => return Err(e),
                    }
                }
                let found = r.with_areas(areas).map(|r| RangeObj { span: Span::Cells, ..r });
                found.map(|r| X::value(XObj::Range(r))).ok_or_else(|| VbError::app(super::filters::NO_CELLS))
            }
            _ if ONE_ONLY.contains(&name) => Err(VbError::app("That command cannot be used on multiple selections.")),
            _ => self.range_member(&r.area(r.r), name, args, None),
        }
    }

    /// `Range.Areas` (`item_or_all`, with an index or without) and its members.
    pub(super) fn areas_member(&mut self, r: &RangeObj, name: &str, args: &[CallArg]) -> Result<Value> {
        let areas = r.areas();
        match name {
            "count" => Ok(Value::Long(i32::try_from(areas.len()).unwrap_or(i32::MAX))),
            "item_or_all" if args.is_empty() => Ok(X::value(XObj::Areas(r.clone()))),
            "" | "item" | "item_or_all" => {
                let i = arg(args, 0, "index").ok_or_else(VbError::invalid_call)?.to_i32()?;
                let i = usize::try_from(i).ok().and_then(|i| i.checked_sub(1)).ok_or_else(VbError::subscript)?;
                areas.get(i).map(|a| X::value(XObj::Range(r.area(*a)))).ok_or_else(VbError::subscript)
            }
            _ => Err(VbError::no_member(name)),
        }
    }
}
