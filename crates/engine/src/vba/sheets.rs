// SPDX-License-Identifier: MIT OR Apache-2.0
//! What a macro does with a sheet as a whole: hiding, copying, moving and protecting it, its tab
//! and its neighbours.

use std::rc::Rc;
use std::sync::Arc;

use celdas_model::{Cell, Color, SheetProtection, SheetUid, Visibility};
use celdas_vba::{CallArg, Value, VbError, arg};
use serde_json::json;

use super::app::object_of;
use super::colors::{Paint, is_color, read_color};
use super::host::{ExcelHost, engine_err, text_arg};
use super::objects::{X, XObj};
use crate::{DocState, Session, Trust};

type Result<T> = std::result::Result<T, VbError>;

/// The arguments of `Worksheet.Protect` from the sixth on, and what each lets the person do.
const ALLOW: [(&str, &str); 11] = [
    ("allowformattingcells", "formatCells"),
    ("allowformattingcolumns", "formatColumns"),
    ("allowformattingrows", "formatRows"),
    ("allowinsertingcolumns", "insertColumns"),
    ("allowinsertingrows", "insertRows"),
    ("allowinsertinghyperlinks", ""),
    ("allowdeletingcolumns", "deleteColumns"),
    ("allowdeletingrows", "deleteRows"),
    ("allowsorting", "sort"),
    ("allowfiltering", "autofilter"),
    ("allowusingpivottables", ""),
];

impl ExcelHost<'_> {
    /// Takes the protection off the sheets the macro may edit anyway, and gives it back to
    /// [`ExcelHost::close_again`].
    pub(super) fn open_for_macro(&mut self, book: usize) -> Result<Vec<(SheetUid, SheetProtection)>> {
        let d = self.session(book)?.doc_mut().map_err(engine_err)?;
        if d.macro_may_edit.is_empty() {
            return Ok(Vec::new());
        }
        let may = d.macro_may_edit.clone();
        let wb = Arc::make_mut(&mut d.wb);
        let mut open = Vec::new();
        for sh in wb.sheets.iter_mut().filter(|sh| sh.protection.is_some() && may.contains(&sh.uid)) {
            let uid = sh.uid;
            if let Some(p) = Arc::make_mut(sh).protection.take() {
                open.push((uid, p));
            }
        }
        Ok(open)
    }

    pub(super) fn close_again(&mut self, book: usize, open: Vec<(SheetUid, SheetProtection)>) -> Result<()> {
        if open.is_empty() {
            return Ok(());
        }
        let d = self.session(book)?.doc_mut().map_err(engine_err)?;
        let wb = Arc::make_mut(&mut d.wb);
        for (uid, p) in open {
            if let Some(sh) = wb.sheets.iter_mut().find(|sh| sh.uid == uid) {
                Arc::make_mut(sh).protection = Some(p);
            }
        }
        Ok(())
    }

    pub(super) fn sheet_more(&mut self, book: usize, sheet: &Rc<str>, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        if let Some(v) = self.sheet_filter_member(book, sheet, name, assign.as_ref())? {
            return Ok(v);
        }
        match name {
            "visible" => match assign {
                Some(v) => {
                    let (id, p) = match v.to_i32()? {
                        0 => ("sheet.hide", json!({"sheet": &**sheet})),
                        2 => ("sheet.hide", json!({"sheet": &**sheet, "veryHidden": true})),
                        _ => ("sheet.unhide", json!({"sheet": &**sheet, "activate": false})),
                    };
                    self.run_value(book, id, p)
                }
                None => Ok(Value::Long(match self.with_sheet(book, sheet, |sh, _| sh.visibility)? {
                    Visibility::Visible => -1,
                    Visibility::Hidden => 0,
                    Visibility::VeryHidden => 2,
                })),
            },
            "copy" | "move" => self.copy_or_move(book, sheet, name == "copy", args).map(|()| Value::Empty),
            "next" | "previous" => {
                let names = self.sheet_names(book)?;
                let at = names.iter().position(|n| *n == **sheet).ok_or_else(VbError::subscript)?;
                let at = if name == "next" { at.checked_add(1) } else { at.checked_sub(1) };
                Ok(at.and_then(|i| names.get(i)).map_or(Value::nothing(), |n| X::value(XObj::Sheet(book, Rc::from(n.as_str())))))
            }
            "codename" => Ok(Value::string(self.with_sheet(book, sheet, |sh, _| sh.code_name.clone().unwrap_or_default())?)),
            // xlWorksheet
            "type" => Ok(Value::Long(-4167)),
            "application" => Ok(X::value(XObj::Application)),
            "tab" => Ok(X::value(XObj::Tab(book, sheet.clone()))),
            "pivottables" if args.is_empty() => Ok(X::value(XObj::PivotTables(book, sheet.clone()))),
            "pivottables" => self.pivot_tables_member(book, sheet, "item", args),
            "pivottablewizard" => self.pivot_wizard(book, args),
            "listobjects" if args.is_empty() => Ok(X::value(XObj::ListObjects(book, sheet.clone()))),
            "listobjects" => self.list_objects_member(book, sheet, "item", args),
            "protect" => self.protect(book, sheet, args),
            "unprotect" => {
                let password = text_arg(args, 0, "password")?.unwrap_or_default();
                self.run(book, "review.unprotectSheet", json!({"sheet": &**sheet, "password": password}))?;
                self.may_edit(book, sheet, false)?;
                Ok(Value::Empty)
            }
            "protectcontents" => Ok(Value::Bool(self.with_sheet(book, sheet, |sh, _| sh.protection.is_some())?)),
            "protectionmode" => {
                let uid = self.with_sheet(book, sheet, |sh, _| sh.uid)?;
                let d = self.session(book)?.doc().map_err(engine_err)?;
                Ok(Value::Bool(d.macro_may_edit.contains(&uid)))
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    pub(super) fn tab_member(&mut self, book: usize, sheet: &Rc<str>, name: &str, assign: Option<Value>) -> Result<Value> {
        match (name, assign) {
            (_, None) if is_color(name) => {
                let c = self.with_sheet(book, sheet, |sh, _| sh.tab_color)?;
                let theme = self.theme(book)?;
                Ok(match (name, c) {
                    ("color", None) => Value::Bool(false),
                    _ => read_color(name, c.unwrap_or(Color::Auto), &theme, (0, -4142)),
                })
            }
            (_, Some(v)) if is_color(name) => {
                let paint = match v {
                    Value::Bool(false) if name == "color" => Paint::Fixed(Color::Auto),
                    v => Paint::read(name, &v)?,
                };
                self.edit_sheet(book, sheet, |sh, _| {
                    let to = paint.apply(sh.tab_color.unwrap_or(Color::Auto), None);
                    sh.tab_color = (to != Color::Auto).then_some(to);
                    Ok(())
                })
                .map(|()| Value::Empty)
            }
            ("parent", None) => Ok(X::value(XObj::Sheet(book, sheet.clone()))),
            _ => Err(VbError::no_member(name)),
        }
    }

    /// Notes whether a macro may edit the sheet while it is protected.
    fn may_edit(&mut self, book: usize, sheet: &Rc<str>, on: bool) -> Result<()> {
        let uid = self.with_sheet(book, sheet, |sh, _| sh.uid)?;
        let d = self.session(book)?.doc_mut().map_err(engine_err)?;
        d.macro_may_edit.retain(|x| *x != uid);
        if on {
            d.macro_may_edit.push(uid);
        }
        Ok(())
    }

    /// `Protect(Password, DrawingObjects, Contents, Scenarios, UserInterfaceOnly, Allow…)`.
    fn protect(&mut self, book: usize, sheet: &Rc<str>, args: &[CallArg]) -> Result<Value> {
        let flag = |i: usize, name: &str, default: bool| -> Result<bool> {
            Ok(arg(args, i, name).filter(|v| !matches!(v, Value::Missing)).map(Value::to_bool).transpose()?.unwrap_or(default))
        };
        let password = text_arg(args, 0, "password")?.unwrap_or_default();
        if !flag(2, "contents", true)? {
            return Err(VbError::app("Celdas can't protect a sheet's drawings without its cells."));
        }
        // A sheet that has this password already takes the new options.
        let locked = |p: &SheetProtection| p.password.is_some() || p.legacy_password_hash.is_some();
        if self.with_sheet(book, sheet, |sh, _| sh.protection.as_ref().is_some_and(locked))? {
            self.run(book, "review.unprotectSheet", json!({"sheet": &**sheet, "password": &password}))?;
        }
        let mut p = json!({"sheet": &**sheet, "password": password});
        for (i, (name, key)) in ALLOW.iter().enumerate() {
            if flag(i + 5, name, false)? && !key.is_empty() {
                p[*key] = json!(true);
            }
        }
        self.run(book, "review.protectSheet", p)?;
        self.may_edit(book, sheet, flag(4, "userinterfaceonly", false)?)?;
        Ok(Value::Empty)
    }

    /// `Copy` and `Move`, `Before` or `After` a sheet, or to a workbook of its own.
    fn copy_or_move(&mut self, book: usize, sheet: &Rc<str>, copy: bool, args: &[CallArg]) -> Result<()> {
        let place = |i: usize, name: &str| -> Result<Option<(usize, Rc<str>)>> {
            match arg(args, i, name).filter(|v| !matches!(v, Value::Missing)) {
                None => Ok(None),
                Some(v) => match object_of(v) {
                    Some(XObj::Sheet(b, n)) => Ok(Some((b, n))),
                    _ => Err(VbError::type_mismatch()),
                },
            }
        };
        let (target, after) = match (place(0, "before")?, place(1, "after")?) {
            (Some(t), _) => (t, false),
            (None, Some(t)) => (t, true),
            (None, None) => return self.sheet_to_new_book(book, sheet, copy),
        };
        if target.0 != book {
            return self.sheet_to_other_book(book, sheet, copy, target, after);
        }
        let names = self.sheet_names(book)?;
        let from = names.iter().position(|n| *n == **sheet).ok_or_else(VbError::subscript)?;
        let mut to = names.iter().position(|n| *n == *target.1).ok_or_else(VbError::subscript)? + usize::from(after);
        // Where it goes once it has left its place.
        if !copy && to > from {
            to -= 1;
        }
        self.run(book, "sheet.move", json!({"sheet": &**sheet, "to": to, "copy": copy}))?;
        Ok(())
    }

    /// The sheet as the only one of a new workbook, which becomes the active one. Excel links the
    /// formulas that read other sheets to the workbook they came from; here they keep their value.
    fn sheet_to_new_book(&mut self, book: usize, sheet: &Rc<str>, copy: bool) -> Result<()> {
        let sub = self.take_sheet(book, sheet, copy)?;
        self.books.push(Some(sub));
        self.active_book = self.books.len();
        Ok(())
    }

    /// The sheet next to `target`, a sheet of another open workbook, which becomes the active one.
    fn sheet_to_other_book(&mut self, book: usize, sheet: &Rc<str>, copy: bool, target: (usize, Rc<str>), after: bool) -> Result<()> {
        let (other, next_to) = target;
        let at = self.sheet_names(other)?.iter().position(|n| *n == *next_to).ok_or_else(VbError::subscript)? + usize::from(after);
        // Refused before the sheet leaves its workbook.
        if self.session(other)?.doc().map_err(engine_err)?.wb.protected_structure {
            return Err(VbError::app("The workbook is protected and cannot be changed."));
        }
        let mut sub = self.take_sheet(book, sheet, copy)?;
        crate::cmd::sheet::adopt_sheet(self.session(other)?, &mut sub, at).map_err(engine_err)?;
        self.active_book = other;
        Ok(())
    }

    /// A workbook with the sheet alone, which leaves the one it was in unless it is a `copy`.
    fn take_sheet(&mut self, book: usize, sheet: &Rc<str>, copy: bool) -> Result<Session> {
        self.flush()?;
        if !copy {
            // Refused before the new workbook exists.
            let others = self.sheet_names(book)?.len();
            if others < 2 {
                return Err(VbError::app("A workbook must contain at least one visible worksheet."));
            }
        }
        let title = format!("Book{}", self.books.len() + 1);
        let d = self.session(book)?.doc().map_err(engine_err)?;
        let trust: Trust = d.trust;
        let mut wb = (*d.wb).clone();
        // The code stays behind, as when Excel saves the new workbook as .xlsx.
        wb.vba_project = None;
        wb.code_name = None;
        wb.protected_structure = false;
        let others: Vec<String> = wb.sheets.iter().filter(|sh| sh.name != **sheet).map(|sh| sh.name.clone()).collect();
        let index = wb.sheets.iter().position(|sh| sh.name == **sheet).ok_or_else(VbError::subscript)?;
        let mut before: Vec<(celdas_core::CellRef, Cell)> = Vec::new();
        if let Some(sh) = wb.sheet_mut(index) {
            sh.visibility = Visibility::Visible;
            sh.code_name = None;
            before = sh.cells.iter().filter(|(_, c)| c.formula.is_some()).map(|(at, c)| (at, c.clone())).collect();
        }
        wb.set_active_sheet(index);
        let mut sub = Session::new();
        sub.add_document(DocState::new(wb, None, title, trust));
        for name in others {
            sub.execute("home.deleteSheet", json!({"sheet": name})).map_err(engine_err)?;
        }
        // First the formulas that named what stayed behind, then any that still fail without it.
        for changed in [true, false] {
            crate::cmd::edit(&mut sub, |cx| {
                cx.wb.names.retain(|n| !n.formula.contains("#REF!"));
                let sh = cx.sheet_mut(0)?;
                for (at, old) in &before {
                    let Some(now) = sh.cells.get_mut(*at).filter(|c| c.formula.is_some()) else { continue };
                    let lost = if changed {
                        now.formula.as_ref().map(|f| &f.text) != old.formula.as_ref().map(|f| &f.text)
                    } else {
                        matches!(now.value, celdas_core::Value::Error(_)) && !matches!(old.value, celdas_core::Value::Error(_))
                    };
                    if lost {
                        now.formula = None;
                        now.value = old.value.clone();
                    }
                }
                cx.structural = true;
                Ok(())
            })
            .map_err(engine_err)?;
        }
        if !copy {
            self.run(book, "home.deleteSheet", json!({"sheet": &**sheet}))?;
        }
        Ok(sub)
    }
}
