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

/// A conditional format: its sheet and its place in the sheet's list.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleKey {
    pub book: usize,
    pub sheet: Rc<str>,
    pub at: usize,
}

/// What a font, a fill or borders belong to: cells, or what a conditional format puts on them.
#[derive(Clone, Debug, PartialEq)]
pub enum Styled {
    Cells(RangeObj),
    Rule(RuleKey),
}

impl Styled {
    pub fn book(&self) -> usize {
        match self {
            Styled::Cells(r) => r.book,
            Styled::Rule(k) => k.book,
        }
    }

    /// The range, when it has several areas.
    pub fn several(&self) -> Option<&RangeObj> {
        match self {
            Styled::Cells(r) if r.more.is_some() => Some(r),
            _ => None,
        }
    }
}

/// Which sort: the sheet's, its filter's or a table's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SortId {
    pub book: usize,
    pub sheet: Rc<str>,
    pub of: SortOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortOf {
    Sheet,
    Filter,
    Table(u32),
}

/// A step of `Format.Fill.ForeColor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintPart {
    Format,
    Fill,
    Line,
    FillColor,
    LineColor,
}

/// A shape or chart on a sheet (they share one id space in a workbook).
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeKey {
    pub book: usize,
    pub sheet: Rc<str>,
    pub id: u32,
}

/// The fields of a PivotTable a collection holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotSet {
    All,
    Row,
    Column,
    Page,
    Data,
    Visible,
    Hidden,
    Calculated,
}

/// A field of a PivotTable: a column of its source (or a calculated field), one of its values by
/// its caption, or Σ Values.
#[derive(Clone, Debug, PartialEq)]
pub enum PivotKey {
    Source(Rc<str>),
    Data(Rc<str>),
    Values,
}

#[derive(Clone, Debug, PartialEq)]
pub enum XObj {
    Application,
    WorksheetFunction,
    Workbooks,
    /// `Application.CommandBars`, a bar by its name, what is in it (or in a menu of it) and one of those.
    CommandBars,
    CommandBar(Rc<str>),
    CommandBarControls(Rc<str>, Option<u32>),
    CommandBarControl(u32),
    Shell,
    /// `Scripting.FileSystemObject`, and a file, a folder, the files or folders in one (`true` for
    /// folders) and an open text stream.
    FileSystem,
    File(Rc<str>),
    Folder(Rc<str>),
    Entries(Rc<str>, bool),
    TextStream(u32),
    /// `Application.FileDialog` of a type, its filters and what was picked in it.
    FileDialog(i32),
    FileFilters(i32),
    SelectedItems(i32),
    Workbook(usize),
    Sheets(usize),
    Sheet(usize, Rc<str>),
    Range(RangeObj),
    /// `Range.Areas`.
    Areas(RangeObj),
    /// The filter of a sheet, or of the table with this id on it.
    AutoFilter(usize, Rc<str>, Option<u32>),
    /// `AutoFilter.Filters` and what it shows of one column, from 0.
    Filters(usize, Rc<str>, Option<u32>),
    Filter(usize, Rc<str>, Option<u32>, u32),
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
    /// The data of a workbook's PivotTables, one by what it reads, the PivotTables of a sheet and
    /// one by its id.
    PivotCaches(usize),
    PivotCache(usize, Rc<str>),
    PivotTables(usize, Rc<str>),
    PivotTable(usize, u32),
    PivotFields(usize, u32, PivotSet),
    PivotField(usize, u32, PivotKey),
    /// The items of a field: all, those that show (`true`) or those that don't; and one by its label.
    PivotItems(usize, u32, Rc<str>, Option<bool>),
    PivotItem(usize, u32, Rc<str>, Rc<str>),
    /// The defined names of a workbook, or of one sheet of it.
    Names(usize, Option<Rc<str>>),
    /// A defined name: its workbook, the sheet it belongs to (`None` for the workbook) and its name.
    Name(usize, Option<Rc<str>>, Rc<str>),
    Font(Styled),
    Interior(Styled),
    /// The borders of a range: all of them, or the one with this `xlBordersIndex`.
    Borders(Styled, Option<i32>),
    /// The conditional formats of a range, one of them, the stops of its colour scale (or the ends
    /// of its bar, or the steps of its icons) and one of those, from 0.
    Rules(RangeObj),
    Rule(RuleKey),
    Stops(RuleKey),
    Stop(RuleKey, usize),
    /// The colour of a stop or of a data bar (`None`).
    StopColor(RuleKey, Option<usize>),
    /// `Workbook.IconSets` and one of them, by its place.
    IconSets(usize),
    IconSet(usize),
    /// An icon of one of them, by its place, from 0.
    Icon(usize, u32),
    /// `Range.Validation`.
    Validation(RangeObj),
    /// The sort of a sheet, its filter or a table, its keys, one of them, and the colour it
    /// puts first.
    Sort(SortId),
    SortFields(SortId),
    SortField(SortId, usize),
    SortOnValue(SortId, usize),
    ChartObjects(usize, Rc<str>),
    /// An axis of a chart: `true` for the category (X) one. Its title, its lines and its labels.
    Axis(ShapeKey, bool),
    AxisTitle(ShapeKey, bool),
    TickLabels(ShapeKey, bool),
    Legend(ShapeKey),
    /// `Format` and its `Fill`, `Line` and their colour, of a series or a drawing.
    Paint(ShapeKey, Option<usize>, PaintPart),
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
            XObj::CommandBars => "CommandBars",
            XObj::CommandBar(_) => "CommandBar",
            XObj::CommandBarControls(..) => "CommandBarControls",
            XObj::CommandBarControl(_) => "CommandBarControl",
            XObj::Shell => "IWshShell3",
            XObj::FileSystem => "FileSystemObject",
            XObj::File(_) => "File",
            XObj::Folder(_) => "Folder",
            XObj::Entries(_, false) => "Files",
            XObj::Entries(_, true) => "Folders",
            XObj::TextStream(_) => "TextStream",
            XObj::FileDialog(_) => "FileDialog",
            XObj::FileFilters(_) => "FileDialogFilters",
            XObj::SelectedItems(_) => "FileDialogSelectedItems",
            XObj::Workbook(_) => "Workbook",
            XObj::Sheets(_) => "Sheets",
            XObj::Sheet(..) => "Worksheet",
            XObj::Range(_) => "Range",
            XObj::Areas(_) => "Areas",
            XObj::AutoFilter(..) => "AutoFilter",
            XObj::Filters(..) => "Filters",
            XObj::Filter(..) => "Filter",
            XObj::Tab(..) => "Tab",
            XObj::ListObjects(..) => "ListObjects",
            XObj::ListObject(..) => "ListObject",
            XObj::ListColumns(..) => "ListColumns",
            XObj::ListColumn(..) => "ListColumn",
            XObj::ListRows(..) => "ListRows",
            XObj::ListRow(..) => "ListRow",
            XObj::PivotCaches(_) => "PivotCaches",
            XObj::PivotCache(..) => "PivotCache",
            XObj::PivotTables(..) => "PivotTables",
            XObj::PivotTable(..) => "PivotTable",
            XObj::PivotFields(_, _, PivotSet::Calculated) => "CalculatedFields",
            XObj::PivotFields(..) => "PivotFields",
            XObj::PivotField(..) => "PivotField",
            XObj::PivotItems(..) => "PivotItems",
            XObj::PivotItem(..) => "PivotItem",
            XObj::Names(..) => "Names",
            XObj::Name(..) => "Name",
            XObj::Font(_) => "Font",
            XObj::Interior(_) => "Interior",
            XObj::Borders(_, None) => "Borders",
            XObj::Borders(_, Some(_)) => "Border",
            XObj::Rules(_) => "FormatConditions",
            XObj::Rule(_) => "FormatCondition",
            XObj::Stops(_) => "ColorScaleCriteria",
            XObj::Stop(..) => "ColorScaleCriterion",
            XObj::StopColor(..) => "FormatColor",
            XObj::IconSets(_) => "IconSets",
            XObj::IconSet(_) => "IconSet",
            XObj::Icon(..) => "Icon",
            XObj::Validation(_) => "Validation",
            XObj::Sort(_) => "Sort",
            XObj::SortFields(_) => "SortFields",
            XObj::SortField(..) => "SortField",
            XObj::SortOnValue(..) => "SortOnValue",
            XObj::ChartObjects(..) => "ChartObjects",
            XObj::Axis(..) => "Axis",
            XObj::AxisTitle(..) => "AxisTitle",
            XObj::TickLabels(..) => "TickLabels",
            XObj::Legend(_) => "Legend",
            XObj::Paint(_, _, PaintPart::Format) => "ChartFormat",
            XObj::Paint(_, _, PaintPart::Fill) => "FillFormat",
            XObj::Paint(_, _, PaintPart::Line) => "LineFormat",
            XObj::Paint(..) => "ColorFormat",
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
