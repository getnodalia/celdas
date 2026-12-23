//! Tokens to a [`Module`]: a recursive-descent parser for the VBA statements and expressions
//! macros use.

use std::borrow::Cow;
use std::collections::HashMap;
use std::rc::Rc;

#[allow(clippy::wildcard_imports)]
use crate::ast::*;
use crate::lexer::{SyntaxError, Tok, Token, lex};
use crate::ops;
use crate::value::Value;

type PResult<T> = Result<T, SyntaxError>;

/// Deepest nesting of expressions and blocks the parser follows.
const MAX_DEPTH: u32 = 150;

pub fn parse_module(name: &str, src: &str) -> PResult<Module> {
    let tokens = lex(&conditional(src)?)?;
    let mut p = Parser::new(tokens);
    let mut module = Module { name: name.to_string(), ..Module::default() };
    p.module(&mut module)?;
    Ok(module)
}

/// The constants conditional compilation knows without a `#Const`: those of the 64-bit Windows
/// Office, which is what most macros are written for.
const COMPILER_CONSTANTS: [(&str, bool); 6] = [("vba6", true), ("vba7", true), ("win16", false), ("win32", true), ("win64", true), ("mac", false)];

/// `src` with the lines `#If` leaves out, and the directives themselves, blanked: every other line
/// keeps its number.
fn conditional(src: &str) -> PResult<Cow<'_, str>> {
    if !src.lines().any(|l| l.trim_start().starts_with('#')) {
        return Ok(Cow::Borrowed(src));
    }
    let mut constants: HashMap<Name, Value> = COMPILER_CONSTANTS.iter().map(|(n, v)| (Name::from(*n), Value::Bool(*v))).collect();
    // For each open `#If`: whether its text is read now, whether a branch was taken already, and
    // whether what is around it is read.
    let mut open: Vec<(bool, bool, bool)> = Vec::new();
    let mut out = String::with_capacity(src.len());
    for (i, line) in crate::lexer::physical_lines(src).into_iter().enumerate() {
        let number = u32::try_from(i + 1).unwrap_or(u32::MAX);
        let reading = open.last().is_none_or(|o| o.0);
        let words = line.trim_start().strip_prefix('#').map(|l| l.trim().to_lowercase()).unwrap_or_default();
        let test = |text: &str, constants: &HashMap<Name, Value>| -> PResult<bool> {
            let text = text.split('\'').next().unwrap_or_default().trim().trim_end_matches("then");
            let e = parse_expression(text).map_err(|e| SyntaxError { line: number, message: e.message })?;
            Ok(constant(&e, constants).and_then(|v| v.to_bool().ok()).unwrap_or(false))
        };
        let unmatched = || SyntaxError { line: number, message: "`#If` is missing".into() };
        if let Some(cond) = words.strip_prefix("if ") {
            let on = reading && test(cond, &constants)?;
            open.push((on, on, reading));
        } else if let Some(cond) = words.strip_prefix("elseif ") {
            let (_, taken, outer) = open.pop().ok_or_else(unmatched)?;
            let on = outer && !taken && test(cond, &constants)?;
            open.push((on, taken || on, outer));
        } else if is_directive(&words, "else") {
            let (_, taken, outer) = open.pop().ok_or_else(unmatched)?;
            open.push((outer && !taken, true, outer));
        } else if is_directive(&words, "end if") || is_directive(&words, "endif") {
            open.pop().ok_or_else(unmatched)?;
        } else if let Some((name, value)) = words.strip_prefix("const ").and_then(|c| c.split_once('=')) {
            let e = parse_expression(value.split('\'').next().unwrap_or_default()).map_err(|e| SyntaxError { line: number, message: e.message })?;
            if reading {
                constants.insert(Name::from(name.trim()), constant(&e, &constants).unwrap_or(Value::Empty));
            }
        } else if reading {
            out.push_str(line);
        }
        out.push('\n');
    }
    if open.is_empty() { Ok(Cow::Owned(out)) } else { Err(SyntaxError { line: 1, message: "`#End If` is missing".into() }) }
}

fn is_directive(words: &str, directive: &str) -> bool {
    words.strip_prefix(directive).is_some_and(|rest| rest.trim_start().is_empty() || rest.trim_start().starts_with('\''))
}

/// The value of an expression made of literals and of `names`; a name that is not there is Empty.
fn constant(e: &Expr, names: &HashMap<Name, Value>) -> Option<Value> {
    match e {
        Expr::Lit(v) => Some(v.clone()),
        Expr::Name(n) => Some(names.get(n).cloned().unwrap_or(Value::Empty)),
        Expr::Paren(x) => constant(x, names),
        Expr::Unary(op, x) => ops::unary(*op, &constant(x, names)?).ok(),
        Expr::Binary(op, a, b) => {
            let (a, b) = (constant(a, names)?, constant(b, names)?);
            match op {
                Bin::Add | Bin::Sub | Bin::Mul | Bin::Div | Bin::IntDiv | Bin::Mod | Bin::Pow => ops::arith(*op, &a, &b),
                Bin::Concat => ops::concat(&a, &b),
                Bin::Eq | Bin::Ne | Bin::Lt | Bin::Gt | Bin::Le | Bin::Ge => ops::comparison(*op, &a, &b, false),
                Bin::Like | Bin::Is => return None,
                _ => ops::logic(*op, &a, &b),
            }
            .ok()
        }
        _ => None,
    }
}

/// Lets the other modules see what `m` declares from its `from`th declaration on.
fn share(m: &mut Module, from: usize) {
    let names = m.decls.iter().skip(from).map(|d| match d {
        Decl::Var(item) => item.name.clone(),
        Decl::Const(name, _) => name.clone(),
    });
    m.shared.extend(names);
}

/// Statements typed on their own (the Immediate window), numbered from line 1.
pub(crate) fn parse_snippet(src: &str) -> PResult<Vec<Stmt>> {
    let mut p = Parser::new(lex(src)?);
    let out = p.block()?;
    if p.peek().is_some() {
        return p.err("unexpected text");
    }
    Ok(out)
}

/// One expression typed on its own (a watch).
pub(crate) fn parse_expression(src: &str) -> PResult<Expr> {
    let mut p = Parser::new(lex(src)?);
    let e = p.expr()?;
    p.skip_eols();
    if p.peek().is_some() {
        return p.err("unexpected text after the expression");
    }
    Ok(e)
}

struct Parser {
    toks: Vec<Token>,
    /// Each identifier as it was spelled, for the names a person sees (`toks` holds them lower case).
    spelled: Vec<Option<Rc<str>>>,
    pos: usize,
    depth: u32,
    /// The constants declared so far, for the `n` of `String * n`.
    constants: HashMap<Name, Value>,
    /// The members named by `Attribute x.VB_UserMemId`, and what it says of them.
    member_ids: Vec<(Name, i32)>,
    /// Where the argument list that was read last starts.
    brackets: usize,
}

/// Keywords that end a block; the construct that opened it checks which one it got.
fn is_block_end_word(w: &str) -> bool {
    matches!(w, "else" | "elseif" | "next" | "loop" | "wend" | "case")
}

impl Parser {
    fn new(mut toks: Vec<Token>) -> Parser {
        let mut spelled = Vec::with_capacity(toks.len());
        for t in &mut toks {
            if let Tok::Ident(n, _) = &mut t.tok {
                spelled.push(Some(n.clone()));
                *n = Rc::from(n.to_lowercase().as_str());
            } else {
                spelled.push(None);
            }
        }
        Parser { toks, spelled, pos: 0, depth: 0, constants: HashMap::new(), member_ids: Vec::new(), brackets: 0 }
    }

    // ---- token access ----

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.tok)
    }

    fn peek_at(&self, n: usize) -> Option<&Tok> {
        self.toks.get(self.pos + n).map(|t| &t.tok)
    }

    fn line(&self) -> u32 {
        self.toks.get(self.pos).or_else(|| self.toks.last()).map_or(0, |t| t.line)
    }

    fn err<T>(&self, message: impl Into<String>) -> PResult<T> {
        Err(SyntaxError { line: self.line(), message: message.into() })
    }

    fn advance(&mut self) {
        self.pos += 1;
    }

    fn at_eol(&self) -> bool {
        matches!(self.peek(), None | Some(Tok::Eol))
    }

    /// The current token as a keyword (lower case), when it is an identifier.
    fn word(&self) -> Option<&str> {
        match self.peek() {
            Some(Tok::Ident(n, _)) => Some(n),
            _ => None,
        }
    }

    fn word_at(&self, n: usize) -> Option<&str> {
        match self.peek_at(n) {
            Some(Tok::Ident(w, _)) => Some(w),
            _ => None,
        }
    }

    fn is_word(&self, w: &str) -> bool {
        self.word() == Some(w)
    }

    fn accept_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_word(&mut self, w: &str) -> PResult<()> {
        if self.accept_word(w) { Ok(()) } else { self.err(format!("expected `{w}`")) }
    }

    fn is_p(&self, p: &str) -> bool {
        matches!(self.peek(), Some(Tok::P(q)) if *q == p)
    }

    fn accept_p(&mut self, p: &str) -> bool {
        if self.is_p(p) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_p(&mut self, p: &str) -> PResult<()> {
        if self.accept_p(p) { Ok(()) } else { self.err(format!("expected `{p}`")) }
    }

    fn ident(&mut self) -> PResult<Name> {
        match self.peek() {
            Some(Tok::Ident(n, _)) => {
                let n = n.clone();
                self.advance();
                Ok(n)
            }
            _ => self.err("expected a name"),
        }
    }

    fn skip_eols(&mut self) {
        while matches!(self.peek(), Some(Tok::Eol)) {
            self.advance();
        }
    }

    fn skip_line(&mut self) {
        while !self.at_eol() {
            self.advance();
        }
    }

    fn end_of_statement(&mut self) -> PResult<()> {
        if self.at_eol() {
            self.skip_eols();
            return Ok(());
        }
        if self.accept_p(":") {
            return Ok(());
        }
        if self.is_word("else") {
            return Ok(());
        }
        self.err("unexpected text at the end of the statement")
    }

    fn enter(&mut self) -> PResult<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH { self.err("the code is nested too deeply") } else { Ok(()) }
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    // ---- module level ----

    fn module(&mut self, m: &mut Module) -> PResult<()> {
        loop {
            self.skip_eols();
            if self.peek().is_none() {
                let member = |id: i32| self.member_ids.iter().find(|(_, i)| *i == id).map(|(n, _)| n.clone());
                (m.default_member, m.enumerator) = (member(0), member(-4));
                return Ok(());
            }
            self.declaration(m)?;
        }
    }

    fn declaration(&mut self, m: &mut Module) -> PResult<()> {
        let mut public = true;
        let (mut is_static, mut shared) = (false, false);
        let from = self.pos;
        loop {
            match self.word() {
                Some("public" | "global") => (public, shared) = (true, true),
                Some("private" | "friend") => public = false,
                Some("static") => is_static = true,
                _ => break,
            }
            self.advance();
        }
        match self.word() {
            Some("option") => {
                match self.word_at(1) {
                    Some("explicit") => m.explicit = true,
                    Some("base") => m.base = if self.peek_at(2) == Some(&Tok::Num(Value::Int(1))) { 1 } else { 0 },
                    Some("compare") => m.text_compare = self.word_at(2) == Some("text"),
                    _ => {}
                }
                self.skip_line();
                Ok(())
            }
            Some("attribute") => {
                match self.word_at(1) {
                    // Every class of the project has this same base.
                    Some("vb_base") => {
                        m.document = Some(!matches!(self.peek_at(3), Some(Tok::Str(s)) if s.to_lowercase().contains("fcfb3d2a-a0fa-1068")))
                    }
                    Some("vb_predeclaredid") => m.predeclared = self.word_at(3) == Some("true"),
                    _ => self.member_attribute(),
                }
                self.skip_line();
                Ok(())
            }
            Some("implements") => {
                self.advance();
                if let VType::Object(n) = self.type_name()? {
                    m.implements.push(n);
                }
                self.end_of_statement()
            }
            Some("event" | "declare" | "deftype" | "defint" | "deflng" | "defdbl" | "defstr" | "defbool" | "defvar") => {
                self.skip_line();
                Ok(())
            }
            Some("sub" | "function" | "property") => {
                let p = self.procedure(public, is_static)?;
                m.procs.push(p);
                Ok(())
            }
            Some("dim") | Some("const") => self.module_decl(m, shared),
            Some("type") if self.word_at(1).is_some() => self.record_type(m),
            Some("enum") => {
                let from = m.decls.len();
                self.enumeration(m)?;
                if public {
                    share(m, from);
                }
                Ok(())
            }
            Some(_)
                if self.word_at(1).is_some()
                    || self.peek_at(1) == Some(&Tok::P("("))
                    || self.peek_at(1) == Some(&Tok::P("="))
                    || self.peek_at(1) == Some(&Tok::P(","))
                    || (self.pos > from && matches!(self.peek_at(1), None | Some(Tok::Eol | Tok::P(":")))) =>
            {
                // `Public x As Long` after the modifier was taken.
                self.module_decl(m, shared)
            }
            _ => self.err("a statement outside of any procedure"),
        }
    }

    /// `Attribute Value.VB_UserMemId = 0`, at the cursor.
    fn member_attribute(&mut self) {
        let (Some(member), Some("vb_usermemid")) = (self.word_at(1).map(Name::from), self.word_at(3)) else { return };
        let negative = self.peek_at(5) == Some(&Tok::P("-"));
        if let Some(Tok::Num(n)) = self.peek_at(if negative { 6 } else { 5 })
            && let Ok(n) = n.to_i32()
        {
            self.member_ids.push((member, if negative { -n } else { n }));
        }
    }

    fn record_type(&mut self, m: &mut Module) -> PResult<()> {
        self.advance();
        let display = self.spelling();
        let name = self.ident()?;
        let mut fields = Vec::new();
        loop {
            self.skip_eols();
            if self.peek().is_none() {
                return self.err("`End Type` is missing");
            }
            if self.is_word("end") && self.word_at(1) == Some("type") {
                self.skip_line();
                m.types.push(TypeDef { name, display, fields });
                return Ok(());
            }
            fields.push(self.dim_item()?);
            self.end_of_statement()?;
        }
    }

    /// The name at the cursor as it was written.
    fn spelling(&self) -> String {
        self.spelled.get(self.pos).and_then(|s| s.as_ref()).map(|s| s.to_string()).unwrap_or_default()
    }

    fn enumeration(&mut self, m: &mut Module) -> PResult<()> {
        self.advance();
        m.enums.push(self.ident()?);
        self.skip_line();
        let mut next = 0i32;
        loop {
            self.skip_eols();
            if self.peek().is_none() {
                return self.err("`End Enum` is missing");
            }
            if self.is_word("end") {
                self.skip_line();
                return Ok(());
            }
            let name = self.ident()?;
            if self.accept_p("=") {
                let e = self.expr()?;
                if let Some(n) = constant(&e, &self.constants).and_then(|v| v.to_i32().ok()) {
                    next = n;
                }
                self.constants.insert(name.clone(), Value::Long(next));
                m.decls.push(Decl::Const(name, e));
            } else {
                self.constants.insert(name.clone(), Value::Long(next));
                m.decls.push(Decl::Const(name, Expr::Lit(Value::Long(next))));
            }
            next = next.saturating_add(1);
            self.skip_line();
        }
    }

    fn module_decl(&mut self, m: &mut Module, shared: bool) -> PResult<()> {
        let from = m.decls.len();
        if self.accept_word("const") {
            for (n, e) in self.const_items()? {
                m.decls.push(Decl::Const(n, e));
            }
        } else {
            self.accept_word("dim");
            for item in self.dim_items()? {
                m.decls.push(Decl::Var(item));
            }
        }
        if shared {
            share(m, from);
        }
        self.end_of_statement()
    }

    fn procedure(&mut self, public: bool, is_static: bool) -> PResult<Proc> {
        let line = self.line();
        let kind = match self.word() {
            Some("sub") => ProcKind::Sub,
            Some("function") => ProcKind::Function,
            _ => {
                self.advance();
                match self.word() {
                    Some("get") => ProcKind::PropertyGet,
                    Some("let") => ProcKind::PropertyLet,
                    Some("set") => ProcKind::PropertySet,
                    _ => return self.err("expected Get, Let or Set"),
                }
            }
        };
        self.advance();
        let display = match (self.peek(), self.spelled.get(self.pos)) {
            (Some(Tok::Ident(n, _)), Some(spelled)) => spelled.as_ref().map_or_else(|| n.to_string(), |s| s.to_string()),
            _ => return self.err("expected the procedure's name"),
        };
        let suffix = self.suffix();
        let name = self.ident()?;
        let params = if self.is_p("(") { self.params()? } else { Vec::new() };
        let returns = if self.accept_word("as") { self.type_name()? } else { suffix_type(suffix) };
        let returns_array = self.accept_p("(");
        if returns_array {
            self.expect_p(")")?;
        }
        self.skip_line();
        self.skip_eols();
        let body = self.block()?;
        if !self.is_word("end") {
            return self.err(format!("`End {}` is missing", if kind == ProcKind::Sub { "Sub" } else { "Function" }));
        }
        self.skip_line();
        Ok(Proc { name, display, kind, public, is_static, params, returns, returns_array, body, line })
    }

    fn params(&mut self) -> PResult<Vec<Param>> {
        self.expect_p("(")?;
        let mut out = Vec::new();
        while !self.is_p(")") {
            out.push(self.param()?);
            if !self.accept_p(",") {
                break;
            }
        }
        self.expect_p(")")?;
        Ok(out)
    }

    fn param(&mut self) -> PResult<Param> {
        let (mut optional, mut by_val, mut param_array) = (false, false, false);
        loop {
            match self.word() {
                Some("optional") => optional = true,
                Some("byval") => by_val = true,
                Some("byref") => by_val = false,
                Some("paramarray") => param_array = true,
                _ => break,
            }
            self.advance();
        }
        let suffix = self.suffix();
        let name = self.ident()?;
        if self.accept_p("(") {
            self.expect_p(")")?;
        }
        let ty = if self.accept_word("as") { self.type_name()? } else { suffix_type(suffix) };
        let default = if self.accept_p("=") { Some(self.expr()?) } else { None };
        Ok(Param { name, by_val, optional, param_array, ty, default })
    }

    /// `Long`, `Excel.Range`, `String * 10`.
    fn type_name(&mut self) -> PResult<VType> {
        let mut name = self.ident()?;
        while self.is_p(".") {
            self.advance();
            name = self.ident()?;
        }
        if self.is_p("*") && &*name == "string" {
            self.advance();
            let n = self.primary()?;
            return match constant(&n, &self.constants).and_then(|v| v.to_i32().ok()).and_then(|n| u32::try_from(n).ok()) {
                Some(n) if (1..=65_535).contains(&n) => Ok(VType::FixedString(n)),
                _ => self.err("the length of a fixed-length string must be a constant from 1 to 65535"),
            };
        }
        Ok(VType::from_name(&name))
    }

    // ---- declarations ----

    fn const_items(&mut self) -> PResult<Vec<(Name, Expr)>> {
        let mut out = Vec::new();
        loop {
            let name = self.ident()?;
            if self.accept_word("as") {
                self.type_name()?;
            }
            self.expect_p("=")?;
            let e = self.expr()?;
            if let Some(v) = constant(&e, &self.constants) {
                self.constants.insert(name.clone(), v);
            }
            out.push((name, e));
            if !self.accept_p(",") {
                return Ok(out);
            }
        }
    }

    fn dim_items(&mut self) -> PResult<Vec<DimItem>> {
        let mut out = Vec::new();
        loop {
            let with_events = self.word_at(1).is_some_and(|w| w != "as") && self.accept_word("withevents");
            out.push(DimItem { with_events, ..self.dim_item()? });
            if !self.accept_p(",") {
                return Ok(out);
            }
        }
    }

    fn dim_item(&mut self) -> PResult<DimItem> {
        let suffix = self.suffix();
        let name = self.ident()?;
        let (mut bounds, mut dynamic) = (None, false);
        if self.accept_p("(") {
            if self.accept_p(")") {
                dynamic = true;
            } else {
                bounds = Some(self.bounds()?);
            }
        }
        let (mut ty, mut is_new) = (suffix_type(suffix), false);
        if self.accept_word("as") {
            is_new = self.accept_word("new");
            ty = self.type_name()?;
        }
        Ok(DimItem { name, ty, bounds, dynamic, is_new, with_events: false })
    }

    /// `1 To 5, 3)`: the bounds of an array, after its `(`.
    fn bounds(&mut self) -> PResult<Vec<(Option<Expr>, Expr)>> {
        let mut dims = Vec::new();
        loop {
            let first = self.expr()?;
            if self.accept_word("to") {
                dims.push((Some(first), self.expr()?));
            } else {
                dims.push((None, first));
            }
            if !self.accept_p(",") {
                break;
            }
        }
        self.expect_p(")")?;
        Ok(dims)
    }

    fn redim_items(&mut self) -> PResult<Vec<ReDimItem>> {
        let mut out = Vec::new();
        loop {
            let mut target = if self.accept_p(".") { Expr::WithMember(self.member_name()?) } else { Expr::Name(self.ident()?) };
            loop {
                if self.accept_p(".") {
                    target = Expr::Member(Box::new(target), self.member_name()?);
                } else if self.is_p("(") && self.after_parens() == Some(&Tok::P(".")) {
                    target = Expr::Call(Box::new(target), self.paren_args()?);
                } else {
                    break;
                }
            }
            self.expect_p("(")?;
            let bounds = self.bounds()?;
            let ty = if self.accept_word("as") { self.type_name()? } else { VType::Variant };
            out.push(ReDimItem { target, bounds, ty });
            if !self.accept_p(",") {
                return Ok(out);
            }
        }
    }

    /// What comes after the parenthesis at the cursor closes.
    fn after_parens(&self) -> Option<&Tok> {
        let mut open = 0usize;
        for (i, t) in self.toks.iter().enumerate().skip(self.pos) {
            match &t.tok {
                Tok::P("(") => open += 1,
                Tok::P(")") => {
                    open = open.saturating_sub(1);
                    if open == 0 {
                        return self.toks.get(i + 1).map(|t| &t.tok);
                    }
                }
                Tok::Eol => return None,
                _ => {}
            }
        }
        None
    }

    /// A label: a name, or a line number.
    fn label(&mut self) -> PResult<Name> {
        if let Some(n) = self.line_number(0) {
            self.advance();
            return Ok(n);
        }
        self.ident()
    }

    fn line_number(&self, at: usize) -> Option<Name> {
        match self.peek_at(at) {
            Some(Tok::Num(v @ (Value::Int(_) | Value::Long(_)))) => v.to_text().ok().map(|t| Name::from(t.as_str())),
            _ => None,
        }
    }

    // ---- statements ----

    /// Statements up to a block-ending keyword (left unconsumed).
    fn block(&mut self) -> PResult<Vec<Stmt>> {
        self.enter()?;
        let mut out = Vec::new();
        loop {
            self.skip_eols();
            while self.accept_p(":") {}
            if self.peek().is_none() || self.at_block_end() {
                break;
            }
            let line = self.line();
            // `10 x = 1`: the number is a label, and what `Erl` tells.
            if self.starts_line()
                && let Some(n) = self.line_number(0)
            {
                self.advance();
                self.accept_p(":");
                out.push(Stmt { line, kind: StmtKind::Label(n) });
                continue;
            }
            let kind = self.statement()?;
            let label = matches!(kind, StmtKind::Label(_));
            out.push(Stmt { line, kind });
            // `Oops: MsgBox Err`: the colon was the label's.
            if !label {
                self.after_statement(false)?;
            }
        }
        self.leave();
        Ok(out)
    }

    fn starts_line(&self) -> bool {
        self.pos.checked_sub(1).and_then(|i| self.toks.get(i)).is_none_or(|t| t.tok == Tok::Eol)
    }

    fn at_block_end(&self) -> bool {
        match self.word() {
            Some(w) if is_block_end_word(w) => true,
            Some("end") => matches!(self.word_at(1), Some("if" | "sub" | "function" | "select" | "with" | "property" | "type" | "enum")),
            _ => false,
        }
    }

    /// Statements of a single-line `If` branch: up to the end of the line or an `Else`.
    fn inline_statements(&mut self) -> PResult<Vec<Stmt>> {
        let mut out = Vec::new();
        loop {
            if self.at_eol() || self.is_word("else") {
                return Ok(out);
            }
            let line = self.line();
            let kind = self.statement()?;
            out.push(Stmt { line, kind });
            self.after_statement(true)?;
        }
    }

    /// What may follow a statement: the end of the line, a `:` (and then more statements), or in
    /// a single-line `If` an `Else`.
    fn after_statement(&mut self, inline: bool) -> PResult<()> {
        if self.accept_p(":") || self.at_eol() || (inline && self.is_word("else")) {
            return Ok(());
        }
        self.err("unexpected text at the end of the statement")
    }

    fn statement(&mut self) -> PResult<StmtKind> {
        if self.at_label() {
            let name = self.ident()?;
            self.advance();
            return Ok(StmtKind::Label(name));
        }
        let kw = self.word().map(str::to_string);
        // `line = 3` assigns to a variable that happens to be named like a keyword.
        let keyword_use = !matches!(self.peek_at(1), Some(Tok::P("=")));
        if let Some(k) = kw
            && keyword_use
            && let Some(stmt) = self.keyword_statement(&k)?
        {
            return Ok(stmt);
        }
        self.expression_statement()
    }

    fn at_label(&self) -> bool {
        matches!(self.peek(), Some(Tok::Ident(..)))
            && matches!(self.peek_at(1), Some(Tok::P(":")))
            && !matches!(self.word(), Some("case" | "else" | "default"))
            && !matches!(self.peek_at(2), Some(Tok::P("=")))
    }

    fn keyword_statement(&mut self, k: &str) -> PResult<Option<StmtKind>> {
        Ok(Some(match k {
            "dim" | "static" => {
                self.advance();
                StmtKind::Dim { items: self.dim_items()?, is_static: k == "static" }
            }
            "const" => {
                self.advance();
                StmtKind::Const(self.const_items()?)
            }
            "redim" => {
                self.advance();
                let preserve = self.accept_word("preserve");
                StmtKind::ReDim { preserve, items: self.redim_items()? }
            }
            "set" => {
                self.advance();
                let target = self.postfix()?;
                self.expect_p("=")?;
                StmtKind::SetAssign(target, self.expr()?)
            }
            "let" => {
                self.advance();
                let target = self.postfix()?;
                self.expect_p("=")?;
                StmtKind::Assign(target, self.expr()?)
            }
            "call" => {
                self.advance();
                StmtKind::Call(self.postfix()?)
            }
            "if" => self.if_statement()?,
            "for" => self.for_statement()?,
            "do" => self.do_statement()?,
            "while" => {
                self.advance();
                let cond = self.expr()?;
                let body = self.block()?;
                self.expect_word("wend")?;
                StmtKind::While(cond, body)
            }
            "select" => self.select_statement()?,
            "with" => {
                self.advance();
                let target = self.expr()?;
                let body = self.block()?;
                self.end_block("with")?;
                StmtKind::With(target, body)
            }
            "exit" => self.exit_statement()?,
            "on" => self.on_statement()?,
            "goto" => {
                self.advance();
                StmtKind::Goto(self.label()?)
            }
            "gosub" => {
                self.advance();
                StmtKind::GoSub(self.label()?)
            }
            "return" if self.at_end_after_word() => {
                self.advance();
                StmtKind::Return
            }
            "raiseevent" => {
                self.advance();
                let name = self.ident()?;
                let args = if self.is_p("(") { self.paren_args()? } else { Vec::new() };
                StmtKind::RaiseEvent(name, args)
            }
            "lset" | "rset" => {
                self.advance();
                let target = self.postfix()?;
                self.expect_p("=")?;
                StmtKind::Align { target, value: self.expr()?, right: k == "rset" }
            }
            "attribute" if self.word_at(1).is_some() => {
                self.member_attribute();
                self.skip_line();
                StmtKind::Nop
            }
            // `Error 13` raises it.
            "error" if self.peek_at(1).is_some_and(|t| matches!(t, Tok::Num(_) | Tok::Ident(..))) => {
                self.advance();
                let n = self.expr()?;
                let raise = Expr::Member(Box::new(Expr::Name(Rc::from("err"))), Rc::from("raise"));
                StmtKind::Call(Expr::Call(Box::new(raise), vec![Arg { name: None, value: Some(n) }]))
            }
            "resume" => {
                self.advance();
                StmtKind::Resume(if self.accept_word("next") {
                    Resume::Next
                } else if self.at_eol() || self.is_p(":") || self.is_word("else") {
                    Resume::Same
                } else {
                    match self.label()? {
                        zero if &*zero == "0" => Resume::Same,
                        label => Resume::Label(label),
                    }
                })
            }
            "open" => self.open_statement()?,
            "close" => {
                self.advance();
                let mut v = Vec::new();
                while !self.at_eol() && !self.is_p(":") {
                    self.accept_p("#");
                    v.push(self.expr()?);
                    if !self.accept_p(",") {
                        break;
                    }
                }
                StmtKind::File(FileStmt::Close(v))
            }
            "print" | "write" if matches!(self.peek_at(1), Some(Tok::P("#"))) => self.print_statement(k == "write")?,
            "debug" if matches!(self.peek_at(1), Some(Tok::P("."))) && self.word_at(2) == Some("print") => self.debug_print()?,
            "line" if self.word_at(1) == Some("input") => {
                self.advance();
                self.advance();
                self.accept_p("#");
                let number = self.expr()?;
                self.expect_p(",")?;
                StmtKind::File(FileStmt::LineInput { number, target: self.postfix()? })
            }
            "input" | "width" | "lock" | "unlock" if matches!(self.peek_at(1), Some(Tok::P("#"))) => {
                let what = k.to_string();
                StmtKind::File(self.numbered_file_statement(&what)?)
            }
            // Words of the language: nothing of the macro's own can have these names.
            "get" | "put" | "seek" if !matches!(self.peek_at(1), None | Some(Tok::Eol | Tok::P("=" | "." | "(" | ":"))) => {
                let what = k.to_string();
                StmtKind::File(self.numbered_file_statement(&what)?)
            }
            "name" if matches!(self.peek_at(1), Some(Tok::Str(_) | Tok::Ident(..))) => {
                self.advance();
                let from = self.expr()?;
                self.expect_word("as")?;
                StmtKind::File(FileStmt::Name { from, to: self.expr()? })
            }
            "erase" => {
                self.advance();
                let mut v = vec![self.postfix()?];
                while self.accept_p(",") {
                    v.push(self.postfix()?);
                }
                StmtKind::Erase(v)
            }
            "end" if matches!(self.peek_at(1), None | Some(Tok::Eol) | Some(Tok::P(":"))) => {
                self.advance();
                StmtKind::End
            }
            "stop" => {
                self.advance();
                StmtKind::Stop
            }
            "randomize" | "doevents" if self.at_end_after_word() => {
                self.advance();
                StmtKind::Nop
            }
            _ => return Ok(None),
        }))
    }

    fn at_end_after_word(&self) -> bool {
        matches!(self.peek_at(1), None | Some(Tok::Eol) | Some(Tok::P(":")))
    }

    fn end_block(&mut self, what: &str) -> PResult<()> {
        if self.is_word("end") && self.word_at(1) == Some(what) {
            self.advance();
            self.advance();
            Ok(())
        } else {
            self.err(format!("`End {what}` is missing"))
        }
    }

    fn if_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        let cond = self.expr()?;
        self.expect_word("then")?;
        if !self.at_eol() {
            // Single-line form.
            let then = self.inline_statements()?;
            let otherwise = if self.accept_word("else") { Some(self.inline_statements()?) } else { None };
            return Ok(StmtKind::If { branches: vec![(cond, then)], otherwise });
        }
        let mut branches = vec![(cond, self.block()?)];
        let mut otherwise = None;
        loop {
            if self.accept_word("elseif") {
                let c = self.expr()?;
                self.expect_word("then")?;
                branches.push((c, self.block()?));
            } else if self.accept_word("else") {
                if self.word() == Some("if") {
                    // `Else If` on one line behaves like `ElseIf`.
                    self.advance();
                    let c = self.expr()?;
                    self.expect_word("then")?;
                    branches.push((c, self.block()?));
                    continue;
                }
                otherwise = Some(self.block()?);
            } else {
                break;
            }
        }
        self.end_block("if")?;
        Ok(StmtKind::If { branches, otherwise })
    }

    fn for_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        if self.accept_word("each") {
            let var = self.postfix()?;
            self.expect_word("in")?;
            let collection = self.expr()?;
            let body = self.block()?;
            self.finish_next()?;
            return Ok(StmtKind::ForEach { var, collection, body });
        }
        let var = self.postfix()?;
        self.expect_p("=")?;
        let from = self.expr()?;
        self.expect_word("to")?;
        let to = self.expr()?;
        let step = if self.accept_word("step") { Some(self.expr()?) } else { None };
        let body = self.block()?;
        self.finish_next()?;
        Ok(StmtKind::For { var, from, to, step, body })
    }

    /// `Next [i[, j]]`: the counters are optional and ignored.
    fn finish_next(&mut self) -> PResult<()> {
        self.expect_word("next")?;
        while !self.at_eol() && !self.is_p(":") {
            self.advance();
        }
        Ok(())
    }

    fn do_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        let mut cond = None;
        let mut until = false;
        let mut post = false;
        if self.is_word("while") || self.is_word("until") {
            until = self.is_word("until");
            self.advance();
            cond = Some(self.expr()?);
        }
        let body = self.block()?;
        self.expect_word("loop")?;
        if cond.is_none() && (self.is_word("while") || self.is_word("until")) {
            until = self.is_word("until");
            self.advance();
            cond = Some(self.expr()?);
            post = true;
        }
        Ok(StmtKind::Do { cond, until, post, body })
    }

    fn select_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        self.expect_word("case")?;
        let subject = self.expr()?;
        self.skip_line();
        self.skip_eols();
        let mut cases = Vec::new();
        let mut otherwise = None;
        while self.is_word("case") {
            self.advance();
            if self.accept_word("else") {
                self.accept_p(":");
                otherwise = Some(self.block()?);
                continue;
            }
            let tests = self.case_tests()?;
            self.accept_p(":");
            cases.push((tests, self.block()?));
        }
        self.end_block("select")?;
        Ok(StmtKind::Select { subject, cases, otherwise })
    }

    fn case_tests(&mut self) -> PResult<Vec<CaseTest>> {
        let mut out = Vec::new();
        loop {
            if self.accept_word("is") {
                let op = match self.peek() {
                    Some(Tok::P("=")) => Bin::Eq,
                    Some(Tok::P("<>")) => Bin::Ne,
                    Some(Tok::P("<")) => Bin::Lt,
                    Some(Tok::P(">")) => Bin::Gt,
                    Some(Tok::P("<=")) => Bin::Le,
                    Some(Tok::P(">=")) => Bin::Ge,
                    _ => return self.err("expected a comparison after `Is`"),
                };
                self.advance();
                out.push(CaseTest::Is(op, self.expr()?));
            } else {
                let first = self.expr()?;
                if self.accept_word("to") {
                    out.push(CaseTest::Range(first, self.expr()?));
                } else {
                    out.push(CaseTest::Value(first));
                }
            }
            if !self.accept_p(",") {
                return Ok(out);
            }
        }
    }

    fn exit_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        let kind = match self.word() {
            Some("sub") => ExitKind::Sub,
            Some("function") => ExitKind::Function,
            Some("property") => ExitKind::Property,
            Some("for") => ExitKind::For,
            Some("do") => ExitKind::Do,
            _ => return self.err("expected Sub, Function, For or Do after Exit"),
        };
        self.advance();
        Ok(StmtKind::Exit(kind))
    }

    fn on_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        if !self.is_word("error") || matches!(self.peek_at(1), Some(Tok::P(_))) {
            let selector = self.expr()?;
            let gosub = self.accept_word("gosub");
            if !gosub {
                self.expect_word("goto")?;
            }
            let mut labels = vec![self.label()?];
            while self.accept_p(",") {
                labels.push(self.label()?);
            }
            return Ok(StmtKind::OnJump { selector, labels, gosub });
        }
        self.expect_word("error")?;
        if self.accept_word("resume") {
            self.expect_word("next")?;
            return Ok(StmtKind::OnError(OnError::ResumeNext));
        }
        self.expect_word("goto")?;
        match self.peek() {
            Some(Tok::Num(v)) if v.as_number() == Some(0.0) => {
                self.advance();
                Ok(StmtKind::OnError(OnError::Goto0))
            }
            Some(Tok::P("-")) => {
                // On Error GoTo -1
                self.advance();
                self.advance();
                Ok(StmtKind::OnError(OnError::Done))
            }
            _ => Ok(StmtKind::OnError(OnError::Goto(self.label()?))),
        }
    }

    fn open_statement(&mut self) -> PResult<StmtKind> {
        self.advance();
        let path = self.expr()?;
        self.expect_word("for")?;
        let mode = match self.word() {
            Some("input") => FileMode::Input,
            Some("output") => FileMode::Output,
            Some("append") => FileMode::Append,
            Some("binary") => FileMode::Binary,
            Some("random") => FileMode::Random,
            _ => return self.err("expected Input, Output or Append"),
        };
        self.advance();
        let (mut reads, mut writes) = (true, true);
        if self.accept_word("access") {
            reads = self.accept_word("read");
            writes = self.accept_word("write");
        }
        // `Shared`, `Lock Read`…: nobody else has the file while it is in memory.
        while !self.is_word("as") && !self.at_eol() {
            self.advance();
        }
        self.expect_word("as")?;
        self.accept_p("#");
        let number = self.expr()?;
        let record = if self.accept_word("len") {
            self.expect_p("=")?;
            Some(self.expr()?)
        } else {
            None
        };
        Ok(StmtKind::File(FileStmt::Open { path, mode, reads, writes, number, record }))
    }

    /// `Get`, `Put`, `Seek`, `Input`, `Width`, `Lock` and `Unlock`: the file number and what follows.
    fn numbered_file_statement(&mut self, what: &str) -> PResult<FileStmt> {
        self.advance();
        self.accept_p("#");
        let number = self.expr()?;
        if matches!(what, "lock" | "unlock") {
            // Which records: it makes no difference.
            while !self.at_eol() && !self.is_p(":") {
                self.advance();
            }
            return Ok(FileStmt::Lock(number));
        }
        self.expect_p(",")?;
        Ok(match what {
            "seek" => FileStmt::Seek { number, to: self.expr()? },
            "width" => FileStmt::Width { number, to: self.expr()? },
            "input" => {
                let mut targets = vec![self.postfix()?];
                while self.accept_p(",") {
                    targets.push(self.postfix()?);
                }
                FileStmt::Input { number, targets }
            }
            _ => {
                let at = if self.is_p(",") { None } else { Some(self.expr()?) };
                self.expect_p(",")?;
                if what == "get" { FileStmt::Get { number, at, target: self.postfix()? } } else { FileStmt::Put { number, at, value: self.expr()? } }
            }
        })
    }

    fn print_statement(&mut self, quoted: bool) -> PResult<StmtKind> {
        self.advance();
        self.expect_p("#")?;
        let number = self.expr()?;
        let items = if self.accept_p(",") { self.print_items()? } else { Vec::new() };
        Ok(StmtKind::File(FileStmt::Print { number, items, quoted }))
    }

    /// `Debug.Print …`
    fn debug_print(&mut self) -> PResult<StmtKind> {
        for _ in 0..3 {
            self.advance();
        }
        Ok(StmtKind::DebugPrint(self.print_items()?))
    }

    fn print_items(&mut self) -> PResult<Vec<PrintItem>> {
        let mut items = Vec::new();
        while !self.at_eol() && !self.is_p(":") && !self.is_word("else") {
            let call = matches!(self.peek_at(1), Some(Tok::P("(")));
            if self.accept_p(";") {
                items.push(PrintItem::Join);
            } else if self.accept_p(",") {
                items.push(PrintItem::Zone);
            } else if call && (self.is_word("spc") || self.is_word("tab")) {
                let spaces = self.is_word("spc");
                self.advance();
                self.advance();
                let n = self.expr()?;
                self.expect_p(")")?;
                items.push(if spaces { PrintItem::Spaces(n) } else { PrintItem::Column(n) });
            } else {
                items.push(PrintItem::Value(self.expr()?));
            }
        }
        Ok(items)
    }

    /// An assignment or a call written as a statement.
    fn expression_statement(&mut self) -> PResult<StmtKind> {
        let target = self.postfix()?;
        if self.accept_p("=") {
            return Ok(StmtKind::Assign(target, self.expr()?));
        }
        let callable = matches!(target, Expr::Name(_) | Expr::Member(..) | Expr::WithMember(_) | Expr::Call(..));
        if !callable {
            return self.err("a statement was expected");
        }
        // `Name (a)` and `Name (a), b` give `a` by value: the brackets are part of the argument.
        let target = match target {
            Expr::Call(name, args) if matches!(args.as_slice(), [Arg { name: None, value: Some(_) }]) => {
                self.pos = self.brackets;
                *name
            }
            other => other,
        };
        if self.at_eol() || self.is_p(":") || self.is_word("else") {
            return Ok(StmtKind::Call(target));
        }
        // `Name arg, arg`: a call without parentheses.
        let args = self.command_args()?;
        Ok(StmtKind::Call(attach_args(target, args)))
    }

    fn command_args(&mut self) -> PResult<Vec<Arg>> {
        let mut out = Vec::new();
        loop {
            if self.is_p(",") {
                out.push(Arg { name: None, value: None });
                self.advance();
                continue;
            }
            out.push(self.arg()?);
            if !self.accept_p(",") {
                return Ok(out);
            }
        }
    }

    fn arg(&mut self) -> PResult<Arg> {
        // `Input(5, #1)`
        self.accept_p("#");
        if matches!(self.peek(), Some(Tok::Ident(..))) && matches!(self.peek_at(1), Some(Tok::P(":="))) {
            let name = self.ident()?;
            self.advance();
            return Ok(Arg { name: Some(name), value: Some(self.expr()?) });
        }
        Ok(Arg { name: None, value: Some(self.expr()?) })
    }

    fn paren_args(&mut self) -> PResult<Vec<Arg>> {
        self.expect_p("(")?;
        let mut out = Vec::new();
        if self.accept_p(")") {
            return Ok(out);
        }
        loop {
            if self.is_p(",") || self.is_p(")") {
                out.push(Arg { name: None, value: None });
            } else {
                out.push(self.arg()?);
            }
            if self.accept_p(",") {
                if self.is_p(")") {
                    out.push(Arg { name: None, value: None });
                }
                continue;
            }
            break;
        }
        self.expect_p(")")?;
        Ok(out)
    }

    // ---- expressions ----

    pub fn expr(&mut self) -> PResult<Expr> {
        self.enter()?;
        let e = self.binary(0);
        self.leave();
        e
    }

    /// The operator at the cursor and its precedence level (higher binds tighter).
    fn operator(&self) -> Option<(Bin, u8)> {
        Some(match self.peek()? {
            Tok::P(p) => match *p {
                "^" => (Bin::Pow, 12),
                "*" => (Bin::Mul, 10),
                "/" => (Bin::Div, 10),
                "\\" => (Bin::IntDiv, 9),
                "+" => (Bin::Add, 7),
                "-" => (Bin::Sub, 7),
                "&" => (Bin::Concat, 6),
                "=" => (Bin::Eq, 5),
                "<>" => (Bin::Ne, 5),
                "<" => (Bin::Lt, 5),
                ">" => (Bin::Gt, 5),
                "<=" => (Bin::Le, 5),
                ">=" => (Bin::Ge, 5),
                _ => return None,
            },
            Tok::Ident(n, _) => match &**n {
                "mod" => (Bin::Mod, 8),
                "like" => (Bin::Like, 5),
                "is" => (Bin::Is, 5),
                "and" => (Bin::And, 3),
                "or" => (Bin::Or, 2),
                "xor" => (Bin::Xor, 2),
                "eqv" => (Bin::Eqv, 1),
                "imp" => (Bin::Imp, 0),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Precedence climbing; `min` is the lowest level this call accepts.
    fn binary(&mut self, min: u8) -> PResult<Expr> {
        let mut lhs = self.unary()?;
        while let Some((op, level)) = self.operator() {
            if level < min {
                break;
            }
            self.advance();
            // `^` and the others are left-associative in VBA.
            let rhs = self.binary(level + 1)?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<Expr> {
        if self.is_word("not") {
            self.advance();
            // `Not` binds looser than comparison but tighter than `And`.
            let e = self.binary(4)?;
            return Ok(Expr::Unary(Un::Not, Box::new(e)));
        }
        if self.is_p("-") || self.is_p("+") {
            let neg = self.is_p("-");
            self.advance();
            // Unary minus binds tighter than `*` but looser than `^`.
            let e = self.binary(11)?;
            return Ok(Expr::Unary(if neg { Un::Neg } else { Un::Plus }, Box::new(e)));
        }
        self.postfix()
    }

    /// A primary expression followed by member accesses and argument lists.
    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.is_p(".") && !matches!(self.peek_at(1), Some(Tok::Num(_))) {
                self.advance();
                let name = self.member_name()?;
                e = Expr::Member(Box::new(e), name);
            } else if self.is_p("!") && matches!(self.peek_at(1), Some(Tok::Ident(..))) {
                self.advance();
                let name = self.ident()?;
                e = Expr::Call(Box::new(e), vec![Arg { name: None, value: Some(Expr::Lit(Value::string(name.to_string()))) }]);
            } else if self.is_p("(") {
                let start = self.pos;
                let args = self.paren_args()?;
                self.brackets = start;
                e = Expr::Call(Box::new(e), args);
            } else {
                return Ok(e);
            }
        }
    }

    /// The type character at the cursor's name (`total#`).
    fn suffix(&self) -> Option<char> {
        match self.peek() {
            Some(Tok::Ident(_, s)) => *s,
            _ => None,
        }
    }

    fn member_name(&mut self) -> PResult<Name> {
        self.ident()
    }

    fn primary(&mut self) -> PResult<Expr> {
        let tok = match self.peek() {
            Some(t) => t.clone(),
            None => return self.err("an expression was expected"),
        };
        match tok {
            Tok::Num(v) => {
                self.advance();
                Ok(Expr::Lit(v))
            }
            Tok::Str(s) => {
                self.advance();
                Ok(Expr::Lit(Value::Str(s)))
            }
            Tok::Date(d) => {
                self.advance();
                Ok(Expr::Lit(Value::Date(d)))
            }
            Tok::P("(") => {
                self.advance();
                let e = self.expr()?;
                self.expect_p(")")?;
                // `(a)(1)` and `(x).y` go on from what is inside.
                let goes_on = self.is_p(".") || self.is_p("(") || self.is_p("!");
                let has_place = matches!(e, Expr::Name(_) | Expr::Member(..) | Expr::WithMember(_) | Expr::Call(..));
                Ok(if has_place && !goes_on { Expr::Paren(Box::new(e)) } else { e })
            }
            Tok::P(".") => {
                self.advance();
                let name = self.member_name()?;
                Ok(Expr::WithMember(name))
            }
            Tok::Ident(n, _) => {
                self.advance();
                match &*n {
                    "new" => {
                        let mut class = self.ident()?;
                        while self.accept_p(".") {
                            class = self.ident()?;
                        }
                        Ok(Expr::New(class))
                    }
                    "typeof" => {
                        let e = self.binary(6)?;
                        self.expect_word("is")?;
                        let mut class = self.ident()?;
                        while self.accept_p(".") {
                            class = self.ident()?;
                        }
                        Ok(Expr::TypeOf(Box::new(e), class))
                    }
                    "true" => Ok(Expr::Lit(Value::Bool(true))),
                    "false" => Ok(Expr::Lit(Value::Bool(false))),
                    _ => Ok(Expr::Name(n)),
                }
            }
            _ => self.err("an expression was expected"),
        }
    }
}

/// What a type character declares.
fn suffix_type(suffix: Option<char>) -> VType {
    match suffix {
        Some('$') => VType::String,
        Some('%') => VType::Integer,
        Some('&') => VType::Long,
        Some('!') => VType::Single,
        Some('#') => VType::Double,
        Some('@') => VType::Currency,
        _ => VType::Variant,
    }
}

/// Adds the arguments of a command-style call to the expression it names.
fn attach_args(target: Expr, args: Vec<Arg>) -> Expr {
    match target {
        // `obj.Method a, b` or `Name a, b`: the arguments belong to the last member or name.
        Expr::Member(..) | Expr::Name(_) | Expr::WithMember(_) => Expr::Call(Box::new(target), args),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(src: &str) -> Module {
        parse_module("M", src).unwrap()
    }

    #[test]
    fn procedures_and_parameters() {
        let m = parse(
            "Option Explicit\nPublic Function F(ByVal a As Double, Optional b = 2) As Double\n F = a + b\nEnd Function\nPrivate Sub S()\nEnd Sub\n",
        );
        assert_eq!(m.procs.len(), 2);
        assert_eq!(m.procs[0].params.len(), 2);
        assert!(m.procs[0].params[0].by_val);
        assert!(m.procs[0].params[1].optional);
        assert!(!m.procs[1].public);
    }

    #[test]
    fn module_level_declaration_with_several_names_and_no_dim() {
        // `Public a, b As String` (no `Dim`) is a module-level declaration, as in real workbooks.
        let m = parse("Public SH_General, SH_DetSheet As String\nPrivate x As Long, y\nSub S()\nEnd Sub\n");
        assert_eq!(m.decls.len(), 4);
        assert_eq!(m.procs.len(), 1);
    }

    #[test]
    fn blocks_and_single_line_if() {
        let m = parse(
            "Sub S()\nIf a > 1 Then b = 2 Else b = 3\nIf a Then\n x = 1\nElseIf b Then\n x = 2\nElse\n x = 3\nEnd If\nFor i = 1 To 10 Step 2\n s = s + i\nNext i\nDo\n x = x + 1\nLoop While x < 5\nEnd Sub",
        );
        assert_eq!(m.procs[0].body.len(), 4);
    }

    #[test]
    fn commands_without_parentheses_and_named_arguments() {
        let m = parse("Sub S()\nMsgBox \"x\", vbExclamation\nwb.SaveAs Filename:=p, FileFormat:=51\nws.Range(\"A1\").Value = 1\nEnd Sub");
        assert_eq!(m.procs[0].body.len(), 3);
        assert!(matches!(m.procs[0].body[1].kind, StmtKind::Call(Expr::Call(..))));
        assert!(matches!(m.procs[0].body[2].kind, StmtKind::Assign(..)));
    }

    #[test]
    fn precedence_follows_vba() {
        // -2 ^ 2 is -(2 ^ 2), and Not binds looser than comparison.
        let m = parse("Sub S()\nx = -2 ^ 2\ny = Not a = b\nEnd Sub");
        match &m.procs[0].body[0].kind {
            StmtKind::Assign(_, Expr::Unary(Un::Neg, inner)) => assert!(matches!(**inner, Expr::Binary(Bin::Pow, ..))),
            other => panic!("{other:?}"),
        }
        match &m.procs[0].body[1].kind {
            StmtKind::Assign(_, Expr::Unary(Un::Not, inner)) => assert!(matches!(**inner, Expr::Binary(Bin::Eq, ..))),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn with_select_and_labels() {
        let m = parse(
            "Sub S()\nWith ws.Range(\"A1\")\n .Value = 1\nEnd With\nSelect Case n\nCase 1, 2\n x = 1\nCase Is > 5\n x = 2\nCase Else\n x = 3\nEnd Select\nOn Error GoTo Oops\nExit Sub\nOops:\nx = 0\nEnd Sub",
        );
        assert_eq!(m.procs[0].body.len(), 6);
        assert!(matches!(m.procs[0].body[3].kind, StmtKind::Exit(_)));
        assert!(matches!(m.procs[0].body[4].kind, StmtKind::Label(_)));
    }

    #[test]
    fn file_statements() {
        let m = parse("Sub S()\nOpen p For Output As #n\nPrint #n, \"a\" & vbTab & b\nClose #n\nEnd Sub");
        assert!(matches!(m.procs[0].body[0].kind, StmtKind::File(FileStmt::Open { .. })));
        assert!(matches!(m.procs[0].body[1].kind, StmtKind::File(FileStmt::Print { .. })));
    }

    #[test]
    fn deep_nesting_is_refused() {
        let src = format!("Sub S()\nx = {}1{}\nEnd Sub", "(".repeat(400), ")".repeat(400));
        assert!(parse_module("M", &src).is_err());
    }
}
