//! The objects a VBA macro reaches: the application, workbooks, sheets, ranges and drawings. Each
//! one is a small handle (which workbook, which sheet, which cells); the state lives in the
//! workbook, so a handle never goes stale in a way a name lookup can't recover from.

use std::any::Any;
use std::rc::Rc;

use celdas_core::RangeRef;
use celdas_vba::{HostObject, Value};

/// How a range was reached, which decides what `Count`, `AutoFit` and `Delete` mean for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    /// `Range(...)`, `Cells(...)`.
    Cells,
    /// `.Rows(...)`: its rows.
    Rows,
    /// `.Columns(...)`: its columns.
    Cols,
}

/// A block of cells on a sheet of one of the macro's workbooks.
#[derive(Clone, Debug, PartialEq)]
pub struct RangeObj {
    pub book: usize,
    pub sheet: Rc<str>,
    pub r: RangeRef,
    pub span: Span,
    /// The areas after the first, for a range of several (`Union`, `Range("A1,C3")`).
    pub more: Option<Rc<[RangeRef]>>,
}

impl RangeObj {
    /// Every area, in the order the range was built.
    pub fn areas(&self) -> Vec<RangeRef> {
        std::iter::once(self.r).chain(self.more.iter().flat_map(|m| m.iter().copied())).collect()
    }

    /// The range over one of its areas.
    pub fn area(&self, r: RangeRef) -> RangeObj {
        RangeObj { book: self.book, sheet: self.sheet.clone(), r, span: self.span, more: None }
    }

    /// The same range over `areas`; `None` when there are none.
    pub fn with_areas(&self, areas: Vec<RangeRef>) -> Option<RangeObj> {
        let (first, rest) = areas.split_first()?;
        let more = (!rest.is_empty()).then(|| Rc::from(rest));
        Some(RangeObj { book: self.book, sheet: self.sheet.clone(), r: *first, span: self.span, more })
    }
}

/// A shape or chart on a sheet (they share one id space in a workbook).
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeKey {
    pub book: usize,
    pub sheet: Rc<str>,
    pub id: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum XObj {
    Application,
    WorksheetFunction,
    Workbooks,
    Shell,
    /// `Scripting.FileSystemObject`, and a file, a folder, the files or folders in one (`true` for
    /// folders) and an open text stream.
    FileSystem,
    File(Rc<str>),
    Folder(Rc<str>),
    Entries(Rc<str>, bool),
    TextStream(u32),
    Workbook(usize),
    Sheets(usize),
    Sheet(usize, Rc<str>),
    Range(RangeObj),
    /// `Range.Areas`.
    Areas(RangeObj),
    /// The filter of a sheet, or of the table with this id on it.
    AutoFilter(usize, Rc<str>, Option<u32>),
    /// A sheet's tab.
    Tab(usize, Rc<str>),
    /// The tables of a sheet; a table (its workbook and id), its columns and rows, and one of them
    /// by its place, from 0.
    ListObjects(usize, Rc<str>),
    ListObject(usize, u32),
    ListColumns(usize, u32),
    ListColumn(usize, u32, u32),
    ListRows(usize, u32),
    ListRow(usize, u32, u32),
    /// The defined names of a workbook, or of one sheet of it.
    Names(usize, Option<Rc<str>>),
    /// A defined name: its workbook, the sheet it belongs to (`None` for the workbook) and its name.
    Name(usize, Option<Rc<str>>, Rc<str>),
    Font(RangeObj),
    Interior(RangeObj),
    /// The borders of a range: all of them, or the one with this `xlBordersIndex`.
    Borders(RangeObj, Option<i32>),
    Shapes(usize, Rc<str>),
    Shape(ShapeKey),
    TextFrame(ShapeKey),
    TextRange(ShapeKey),
    Chart(ShapeKey),
    SeriesCollection(ShapeKey),
    Series(ShapeKey, usize),
    ChartTitle(ShapeKey),
}

/// The value the interpreter holds for an [`XObj`].
#[derive(Clone, Debug, PartialEq)]
pub struct X(pub XObj);

impl X {
    pub fn value(o: XObj) -> Value {
        Value::object(X(o))
    }
}

impl HostObject for X {
    fn class(&self) -> String {
        match &self.0 {
            XObj::Application => "Application",
            XObj::WorksheetFunction => "WorksheetFunction",
            XObj::Workbooks => "Workbooks",
            XObj::Shell => "IWshShell3",
            XObj::FileSystem => "FileSystemObject",
            XObj::File(_) => "File",
            XObj::Folder(_) => "Folder",
            XObj::Entries(_, false) => "Files",
            XObj::Entries(_, true) => "Folders",
            XObj::TextStream(_) => "TextStream",
            XObj::Workbook(_) => "Workbook",
            XObj::Sheets(_) => "Sheets",
            XObj::Sheet(..) => "Worksheet",
            XObj::Range(_) => "Range",
            XObj::Areas(_) => "Areas",
            XObj::AutoFilter(..) => "AutoFilter",
            XObj::Tab(..) => "Tab",
            XObj::ListObjects(..) => "ListObjects",
            XObj::ListObject(..) => "ListObject",
            XObj::ListColumns(..) => "ListColumns",
            XObj::ListColumn(..) => "ListColumn",
            XObj::ListRows(..) => "ListRows",
            XObj::ListRow(..) => "ListRow",
            XObj::Names(..) => "Names",
            XObj::Name(..) => "Name",
            XObj::Font(_) => "Font",
            XObj::Interior(_) => "Interior",
            XObj::Borders(_, None) => "Borders",
            XObj::Borders(_, Some(_)) => "Border",
            XObj::Shapes(..) => "Shapes",
            XObj::Shape(_) => "Shape",
            XObj::TextFrame(_) => "TextFrame",
            XObj::TextRange(_) => "TextRange",
            XObj::Chart(_) => "Chart",
            XObj::SeriesCollection(_) => "SeriesCollection",
            XObj::Series(..) => "Series",
            XObj::ChartTitle(_) => "ChartTitle",
        }
        .to_string()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn same(&self, other: &dyn HostObject) -> bool {
        other.as_any().downcast_ref::<X>().is_some_and(|o| o == self)
    }
}
