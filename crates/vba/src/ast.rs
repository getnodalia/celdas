//! The syntax tree of a VBA module. Names are lower-cased: VBA is not case-sensitive.

use std::rc::Rc;

use crate::value::Value;

pub type Name = Rc<str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Un {
    Neg,
    Plus,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bin {
    Add,
    Sub,
    Mul,
    Div,
    IntDiv,
    Mod,
    Pow,
    Concat,
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
    Like,
    Is,
    And,
    Or,
    Xor,
    Eqv,
    Imp,
}

/// One argument of a call: positional or `Name:=value`, or omitted (`f(a, , c)`).
#[derive(Clone, Debug)]
pub struct Arg {
    pub name: Option<Name>,
    pub value: Option<Expr>,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Lit(Value),
    /// A variable, a constant, or a procedure called without arguments.
    Name(Name),
    /// `.name` inside a `With` block.
    WithMember(Name),
    Member(Box<Expr>, Name),
    /// `target(args)`: an array element, a function call, or a parameterized member.
    Call(Box<Expr>, Vec<Arg>),
    Unary(Un, Box<Expr>),
    Binary(Bin, Box<Expr>, Box<Expr>),
    New(Name),
    TypeOf(Box<Expr>, Name),
    /// `(x)` around something that has a place of its own. As an argument it is given by value.
    Paren(Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum VType {
    Variant,
    Boolean,
    Byte,
    Integer,
    Long,
    Single,
    Double,
    Currency,
    Date,
    String,
    /// `String * n`: text of exactly `n` characters.
    FixedString(u32),
    /// Any class, or a `Type` or `Enum` of the project: `Worksheet`, `Range`, `Object`, `Collection`…
    Object(Name),
}

/// VBA's own enumerations, whose variables hold a Long.
const VB_ENUMS: [&str; 13] = [
    "vbmsgboxresult",
    "vbmsgboxstyle",
    "vbvartype",
    "vbdayofweek",
    "vbcomparemethod",
    "vbstrconv",
    "vbfileattribute",
    "vbtristate",
    "vbdatetimeformat",
    "vbfirstweekofyear",
    "vbcalltype",
    "vbcalendar",
    "vbqueryclose",
];

impl VType {
    pub fn from_name(name: &str) -> VType {
        match name {
            "variant" => VType::Variant,
            "boolean" => VType::Boolean,
            "byte" => VType::Byte,
            "integer" => VType::Integer,
            "long" | "longlong" | "longptr" => VType::Long,
            "single" => VType::Single,
            "double" | "decimal" => VType::Double,
            "currency" => VType::Currency,
            "date" => VType::Date,
            "string" => VType::String,
            // The application's enumerations (`XlCalculation`, `VbMsgBoxResult`, `MsoShapeType`).
            other if other.starts_with("xl") || other.starts_with("mso") || VB_ENUMS.contains(&other) => VType::Long,
            other => VType::Object(Rc::from(other)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DimItem {
    pub name: Name,
    pub ty: VType,
    /// `Dim a(1 To 5)`: lower and upper bound per dimension (the lower is `None` when omitted).
    pub bounds: Option<Vec<(Option<Expr>, Expr)>>,
    /// `Dim a()`: a dynamic array.
    pub dynamic: bool,
    /// `As New Class`.
    pub is_new: bool,
    /// `WithEvents`: the module handles what the object it holds raises.
    pub with_events: bool,
}

/// `ReDim target(bounds) As type`.
#[derive(Clone, Debug)]
pub struct ReDimItem {
    pub target: Expr,
    pub bounds: Vec<(Option<Expr>, Expr)>,
    pub ty: VType,
}

#[derive(Clone, Debug)]
pub enum CaseTest {
    Value(Expr),
    Range(Expr, Expr),
    Is(Bin, Expr),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitKind {
    Sub,
    Function,
    Property,
    For,
    Do,
}

#[derive(Clone, Debug)]
pub enum OnError {
    ResumeNext,
    Goto0,
    Goto(Name),
    /// `On Error GoTo -1`: the error being handled is over.
    Done,
}

/// Where `Resume` goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resume {
    /// The statement that failed, again.
    Same,
    Next,
    Label(Name),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMode {
    Input,
    Output,
    Append,
    Binary,
    Random,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub line: u32,
    pub kind: StmtKind,
}

/// What a `Print` statement writes, in order.
#[derive(Clone, Debug)]
pub enum PrintItem {
    Value(Expr),
    /// `;`: the next value goes right after.
    Join,
    /// `,`: the next value goes in the next print zone.
    Zone,
    /// `Spc(n)`
    Spaces(Expr),
    /// `Tab(n)`
    Column(Expr),
}

/// A statement about a file.
#[derive(Clone, Debug)]
pub enum FileStmt {
    Open {
        path: Expr,
        mode: FileMode,
        /// `Access Read`, `Access Write` or both.
        reads: bool,
        writes: bool,
        number: Expr,
        /// `Len = n`
        record: Option<Expr>,
    },
    Close(Vec<Expr>),
    /// `Print #n, …` and `Write #n, …` (`quoted`).
    Print {
        number: Expr,
        items: Vec<PrintItem>,
        quoted: bool,
    },
    LineInput {
        number: Expr,
        target: Expr,
    },
    /// `Input #n, a, b…`
    Input {
        number: Expr,
        targets: Vec<Expr>,
    },
    Get {
        number: Expr,
        at: Option<Expr>,
        target: Expr,
    },
    Put {
        number: Expr,
        at: Option<Expr>,
        value: Expr,
    },
    Seek {
        number: Expr,
        to: Expr,
    },
    Width {
        number: Expr,
        to: Expr,
    },
    /// `Lock #n …` and `Unlock #n …`
    Lock(Expr),
    /// `Name a As b`
    Name {
        from: Expr,
        to: Expr,
    },
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Dim {
        items: Vec<DimItem>,
        is_static: bool,
    },
    Const(Vec<(Name, Expr)>),
    ReDim {
        preserve: bool,
        items: Vec<ReDimItem>,
    },
    Assign(Expr, Expr),
    SetAssign(Expr, Expr),
    Call(Expr),
    If {
        branches: Vec<(Expr, Vec<Stmt>)>,
        otherwise: Option<Vec<Stmt>>,
    },
    For {
        var: Expr,
        from: Expr,
        to: Expr,
        step: Option<Expr>,
        body: Vec<Stmt>,
    },
    ForEach {
        var: Expr,
        collection: Expr,
        body: Vec<Stmt>,
    },
    /// `Do [While|Until c] … Loop [While|Until c]`: `until` flips the sense of `cond`; `post`
    /// says the test comes after the body.
    Do {
        cond: Option<Expr>,
        until: bool,
        post: bool,
        body: Vec<Stmt>,
    },
    While(Expr, Vec<Stmt>),
    Select {
        subject: Expr,
        cases: Vec<(Vec<CaseTest>, Vec<Stmt>)>,
        otherwise: Option<Vec<Stmt>>,
    },
    With(Expr, Vec<Stmt>),
    Exit(ExitKind),
    OnError(OnError),
    Goto(Name),
    Label(Name),
    Resume(Resume),
    GoSub(Name),
    Return,
    /// `On n GoTo a, b` and `On n GoSub a, b`.
    OnJump {
        selector: Expr,
        labels: Vec<Name>,
        gosub: bool,
    },
    /// `LSet x = e` and `RSet x = e` (`right`).
    Align {
        target: Expr,
        value: Expr,
        right: bool,
    },
    RaiseEvent(Name, Vec<Arg>),
    File(FileStmt),
    DebugPrint(Vec<PrintItem>),
    Erase(Vec<Expr>),
    End,
    /// `Stop`: ends the run, except under a debugger, where it is a breakpoint.
    Stop,
    Nop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcKind {
    Sub,
    Function,
    PropertyGet,
    PropertyLet,
    PropertySet,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: Name,
    pub by_val: bool,
    pub optional: bool,
    pub param_array: bool,
    pub ty: VType,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub name: Name,
    /// The name as written, for messages and lists.
    pub display: String,
    pub kind: ProcKind,
    pub public: bool,
    /// `Static Sub`: its variables keep their values between calls.
    pub is_static: bool,
    pub params: Vec<Param>,
    pub returns: VType,
    /// `As T()`: it returns an array.
    pub returns_array: bool,
    pub body: Vec<Stmt>,
    pub line: u32,
}

/// A `Type … End Type`.
#[derive(Clone, Debug)]
pub struct TypeDef {
    pub name: Name,
    /// The name as written.
    pub display: String,
    pub fields: Vec<DimItem>,
}

/// A module-level `Dim`/`Public`/`Const`.
#[derive(Clone, Debug)]
pub enum Decl {
    Var(DimItem),
    Const(Name, Expr),
}

#[derive(Clone, Debug, Default)]
pub struct Module {
    pub name: String,
    pub procs: Vec<Proc>,
    pub decls: Vec<Decl>,
    /// The names in `decls` that other modules see too.
    pub shared: Vec<Name>,
    /// `Option Explicit` is on: a name that is not declared is an error, not an empty Variant.
    pub explicit: bool,
    /// `Option Base 1`.
    pub base: i32,
    /// `Option Compare Text`: text is compared without regard to case.
    pub text_compare: bool,
    pub types: Vec<TypeDef>,
    /// The names of its enumerations.
    pub enums: Vec<Name>,
    /// The interfaces it `Implements`.
    pub implements: Vec<Name>,
    /// The member that stands for the object (`VB_UserMemId = 0`), and the one `For Each` goes
    /// through (`-4`).
    pub default_member: Option<Name>,
    pub enumerator: Option<Name>,
    /// `VB_PredeclaredId`: the class's name is an object of it.
    pub predeclared: bool,
    /// Whether the file says it is the code behind the workbook, a sheet or a form (or, `false`, a
    /// class of its own). `None` when it says nothing.
    pub document: Option<bool>,
}
