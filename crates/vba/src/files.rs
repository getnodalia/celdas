// SPDX-License-Identifier: MIT OR Apache-2.0
//! The files a macro opens with `Open`: text (`Print #`, `Write #`, `Input #`, `Line Input #`),
//! and bytes and records (`Get`, `Put`). A file is held whole in memory and the host writes it, in
//! one go, when the macro closes it or ends: a macro that fails half way leaves no half-written
//! file behind.
//!
//! Text goes to a new file as UTF-8, and to one that isn't UTF-8 as the Windows code page it is in.
//! `Get` and `Put` give each character of a text one byte of that code page, as Excel does.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use crate::ast::{Expr, FileMode, FileStmt, PrintItem, VType};
use crate::calls::Place;
use crate::host::Disk;
use crate::interp::{Frame, Vm};
use crate::objects::{Record, as_record};
use crate::ops;
use crate::value::{Result, VArray, Value, VbError, parse_number, val_prefix};

/// Most bytes a file may hold.
const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;
/// How wide a print zone is, for `,` in a `Print #` statement.
const PRINT_ZONE: usize = 14;
/// Most spaces that one `Spc` or `Tab` writes.
const MAX_PRINT_SPACES: usize = 32_767;
/// The record length of a `Random` file that gives none.
const DEFAULT_RECORD: usize = 128;
/// What `Loc` counts a text file in.
const TEXT_BLOCK: usize = 128;
const CODE_PAGE: u16 = 1252;

fn error(number: i32) -> VbError {
    VbError::new(number, crate::errors::message(number))
}

/// `bytes` as the Windows code page has them: every byte is a character.
pub(crate) fn from_ansi(bytes: &[u8]) -> String {
    crate::project::decode_text(CODE_PAGE, bytes)
}

/// The bytes of `text` in the Windows code page; `?` for what it doesn't have.
pub(crate) fn to_ansi(text: &str) -> Vec<u8> {
    static TABLE: OnceLock<HashMap<char, u8>> = OnceLock::new();
    let table = TABLE.get_or_init(|| (0..=255u8).rev().map(|b| (nodalia_codepage::code_page_byte(CODE_PAGE, b), b)).collect());
    text.chars().map(|c| if c.is_ascii() { c as u8 } else { table.get(&c).copied().unwrap_or(b'?') }).collect()
}

fn is_text_mode(mode: FileMode) -> bool {
    !matches!(mode, FileMode::Binary | FileMode::Random)
}

pub(crate) struct OpenFile {
    pub(crate) path: String,
    mode: FileMode,
    data: Vec<u8>,
    /// Where the next byte is read or written.
    pos: usize,
    /// Where the text ends: a text file ends at its first Ctrl+Z.
    end: usize,
    record: usize,
    /// Text is UTF-8; otherwise the Windows code page.
    utf8: bool,
    reads: bool,
    writes: bool,
    changed: bool,
    /// The last read found fewer bytes than it wanted.
    short: bool,
    /// The column `Print #` is at, and the one `Width #` ends lines at (0 for none).
    column: usize,
    width: usize,
}

impl OpenFile {
    fn at_end(&self) -> bool {
        match self.mode {
            FileMode::Input => self.pos >= self.end,
            FileMode::Output | FileMode::Append => true,
            FileMode::Binary | FileMode::Random => self.short,
        }
    }

    fn text(&self, bytes: &[u8]) -> String {
        match std::str::from_utf8(bytes) {
            Ok(t) if self.utf8 => t.to_string(),
            _ => from_ansi(bytes),
        }
    }

    /// The character at `at`, and the bytes it takes.
    fn char_at(&self, at: usize) -> Option<(char, usize)> {
        let rest = self.data.get(at..self.end)?;
        let first = *rest.first()?;
        let long = match first {
            0xC0..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xFF => 4,
            _ => 1,
        };
        if self.utf8
            && let Some(c) = rest.get(..long).and_then(|b| std::str::from_utf8(b).ok()).and_then(|t| t.chars().next())
        {
            return Some((c, long));
        }
        Some((nodalia_codepage::code_page_byte(CODE_PAGE, first), 1))
    }

    /// Text is read from here on: fails when the file isn't open for that, or at its end.
    fn start_text(&mut self) -> Result<()> {
        if !self.reads || self.mode == FileMode::Random {
            return Err(error(54));
        }
        if self.pos >= self.end {
            self.short = true;
            return Err(error(62));
        }
        Ok(())
    }

    fn end_text(&mut self, at: usize) {
        self.pos = at;
        self.short = at >= self.end;
    }

    /// Past the end of the line at `at`.
    fn past_line(&self, at: usize) -> usize {
        match (self.data.get(at), self.data.get(at + 1)) {
            (Some(b'\r'), Some(b'\n')) => at + 2,
            (Some(b'\r' | b'\n'), _) => at + 1,
            _ => at,
        }
        .min(self.end.max(at))
    }

    /// Up to the next carriage return: a line feed of its own ends no line.
    fn line(&mut self) -> Result<String> {
        self.start_text()?;
        let rest = self.data.get(self.pos..self.end).unwrap_or_default();
        let stop = self.pos + rest.iter().position(|b| *b == b'\r').unwrap_or(rest.len());
        let line = self.text(self.data.get(self.pos..stop).unwrap_or_default());
        self.end_text(self.past_line(stop));
        Ok(line)
    }

    /// `Input(n, #f)`. `n` may count the bytes (`LOF`) of a text that has fewer characters.
    fn characters(&mut self, n: usize) -> Result<String> {
        if n == 0 {
            return Ok(String::new());
        }
        self.start_text()?;
        if n > self.end - self.pos {
            self.short = true;
            return Err(error(62));
        }
        let (mut out, mut at) = (String::with_capacity(n), self.pos);
        for _ in 0..n {
            let Some((c, long)) = self.char_at(at) else { break };
            out.push(c);
            at += long;
        }
        self.end_text(at);
        Ok(out)
    }

    fn bytes(&mut self, n: usize) -> Result<Vec<u8>> {
        self.start_text()?;
        let out = self.pos.checked_add(n).and_then(|to| self.data.get(self.pos..to)).ok_or_else(|| error(62))?.to_vec();
        self.end_text(self.pos + n);
        Ok(out)
    }

    /// The next value of `Input #`; a space ends it too when it goes into a number.
    fn field(&mut self, number: bool) -> Result<Field> {
        self.start_text()?;
        let mut at = self.pos;
        while matches!(self.data.get(at), Some(b' ' | b'\t')) && at < self.end {
            at += 1;
        }
        let quoted = at < self.end && self.data.get(at) == Some(&b'"');
        let from = at + usize::from(quoted);
        at = from;
        let dated = !quoted && self.data.get(at) == Some(&b'#');
        let ends = |b: u8| {
            if quoted { b == b'"' } else { matches!(b, b',' | b'\r' | b'\n') || (number && !dated && matches!(b, b' ' | b'\t')) }
        };
        while at < self.end && !self.data.get(at).is_some_and(|b| ends(*b)) {
            at += 1;
        }
        let text = self.text(self.data.get(from..at).unwrap_or_default());
        at = (at + usize::from(quoted)).min(self.end);
        while matches!(self.data.get(at), Some(b' ' | b'\t')) && at < self.end {
            at += 1;
        }
        let at = if at < self.end && self.data.get(at) == Some(&b',') { at + 1 } else { self.past_line(at) };
        self.end_text(at);
        Ok(Field { text, quoted })
    }

    /// Writes at the place of the next byte, filling with zeros what lies between.
    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        let to = self.pos.checked_add(bytes.len()).filter(|n| *n <= MAX_FILE_BYTES).ok_or_else(|| error(61))?;
        if self.data.len() < to {
            self.data.resize(to, 0);
        }
        if let Some(place) = self.data.get_mut(self.pos..to) {
            place.copy_from_slice(bytes);
        }
        self.pos = to;
        self.end = self.data.len();
        self.changed = true;
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        if !self.writes || self.mode == FileMode::Random {
            return Err(error(54));
        }
        if self.utf8 { self.put(text.as_bytes()) } else { self.put(&to_ansi(text)) }
    }

    /// Goes to record or byte `n`, from 1.
    fn seek(&mut self, n: i32) -> Result<()> {
        let n = usize::try_from(n).ok().and_then(|n| n.checked_sub(1)).ok_or_else(|| error(63))?;
        let unit = if self.mode == FileMode::Random { self.record } else { 1 };
        self.pos = n.checked_mul(unit).filter(|at| *at <= MAX_FILE_BYTES).ok_or_else(|| error(63))?;
        self.short = false;
        Ok(())
    }

    /// `Seek(n)`: the byte or the record that comes next.
    fn next(&self) -> usize {
        if self.mode == FileMode::Random { self.pos / self.record + 1 } else { self.pos + 1 }
    }

    /// `Loc(n)`
    fn last(&self) -> usize {
        match self.mode {
            FileMode::Random => self.pos / self.record,
            FileMode::Binary => self.pos,
            _ => self.pos / TEXT_BLOCK,
        }
    }
}

struct Field {
    text: String,
    quoted: bool,
}

impl Field {
    /// The value as a variable of type `ty` takes it.
    fn value(self, ty: &VType) -> Result<Value> {
        let text = self.text;
        if self.quoted || matches!(ty, VType::String | VType::FixedString(_)) {
            return if is_number(ty) { ops::coerce(ty, Value::Double(val_prefix(&text))) } else { Ok(Value::string(text)) };
        }
        let text = text.trim();
        let marked = text.strip_prefix('#').and_then(|t| t.strip_suffix('#'));
        let value = match marked.map(str::to_ascii_uppercase).as_deref() {
            Some("TRUE") => Value::Bool(true),
            Some("FALSE") => Value::Bool(false),
            Some("NULL") => Value::Null,
            Some(t) => match t.strip_prefix("ERROR ") {
                Some(n) => Value::Error(n.trim().parse().map_err(|_| VbError::type_mismatch())?),
                None => Value::Date(crate::lexer::parse_date_literal(t).ok_or_else(VbError::type_mismatch)?),
            },
            None if is_number(ty) => Value::Double(val_prefix(text)),
            None if text.is_empty() => Value::Empty,
            None => match parse_number(text) {
                Some(n) if n.fract() == 0.0 && n.abs() <= f64::from(i16::MAX) => Value::Int(n as i16),
                Some(n) if n.fract() == 0.0 && n.abs() <= f64::from(i32::MAX) => Value::Long(n as i32),
                Some(n) => Value::Double(n),
                None => Value::str(text),
            },
        };
        ops::coerce(ty, value)
    }
}

fn is_number(ty: &VType) -> bool {
    matches!(ty, VType::Byte | VType::Integer | VType::Long | VType::Single | VType::Double | VType::Currency | VType::Boolean)
}

// ---- `Get` and `Put`: values as bytes ----

/// The type a value is written with when it comes from no variable.
fn type_of(v: &Value) -> VType {
    match v {
        Value::Bool(_) => VType::Boolean,
        Value::Byte(_) => VType::Byte,
        Value::Int(_) => VType::Integer,
        Value::Long(_) => VType::Long,
        Value::Single(_) => VType::Single,
        Value::Double(_) => VType::Double,
        Value::Currency(_) => VType::Currency,
        Value::Date(_) => VType::Date,
        Value::Str(_) => VType::String,
        _ => VType::Variant,
    }
}

/// The bytes a `Get` reads.
struct Source<'d> {
    data: &'d [u8],
    at: usize,
    /// Where the record ends, in a `Random` file.
    limit: Option<usize>,
    short: bool,
}

impl Source<'_> {
    /// The next `n` bytes, with zeros for those that aren't there.
    fn take(&mut self, n: usize) -> Result<Vec<u8>> {
        let to = self.at.checked_add(n).filter(|to| *to <= self.limit.unwrap_or(MAX_FILE_BYTES * 2)).ok_or_else(|| error(59))?;
        let mut out = self.data.get(self.at.min(self.data.len())..to.min(self.data.len())).unwrap_or_default().to_vec();
        self.short |= out.len() < n;
        out.resize(n, 0);
        self.at = to;
        Ok(out)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        let b = self.take(N)?;
        Ok(std::array::from_fn(|i| b.get(i).copied().unwrap_or(0)))
    }

    fn counted_text(&mut self) -> Result<Value> {
        let n = u16::from_le_bytes(self.fixed()?);
        Ok(Value::string(from_ansi(&self.take(usize::from(n))?)))
    }

    /// A value of type `ty` for the place that holds `held`. `inside` a `Type`, or in a `Random`
    /// file, a text says how long it is.
    fn value(&mut self, ty: &VType, held: &Value, inside: bool) -> Result<Value> {
        let described = inside || self.limit.is_some();
        if let Value::Array(a) = held {
            self.array(a, described)?;
            return Ok(held.clone());
        }
        if let Some(r) = as_record(held) {
            let mut fields = r.fields.borrow().clone();
            for (_, v) in &mut fields {
                v.value = self.value(&v.ty, &v.value, true)?;
            }
            return Ok(Value::object(r.like(fields)));
        }
        Ok(match ty {
            VType::Boolean => Value::Bool(i16::from_le_bytes(self.fixed()?) != 0),
            VType::Byte => Value::Byte(u8::from_le_bytes(self.fixed()?)),
            VType::Integer => Value::Int(i16::from_le_bytes(self.fixed()?)),
            VType::Long => Value::Long(i32::from_le_bytes(self.fixed()?)),
            VType::Single => Value::Single(f32::from_le_bytes(self.fixed()?)),
            VType::Double => Value::Double(f64::from_le_bytes(self.fixed()?)),
            VType::Currency => Value::Currency(i64::from_le_bytes(self.fixed()?)),
            VType::Date => Value::Date(f64::from_le_bytes(self.fixed()?)),
            VType::FixedString(n) => Value::string(from_ansi(&self.take(*n as usize)?)),
            VType::String if described => self.counted_text()?,
            VType::String => Value::string(from_ansi(&self.take(held.to_text()?.chars().count())?)),
            VType::Variant => self.tagged()?,
            VType::Object(_) => return Err(VbError::type_mismatch()),
        })
    }

    /// A `Variant`: what it holds, and then the value.
    fn tagged(&mut self) -> Result<Value> {
        let ty = match u16::from_le_bytes(self.fixed()?) {
            0 => return Ok(Value::Empty),
            1 => return Ok(Value::Null),
            2 => VType::Integer,
            3 => VType::Long,
            4 => VType::Single,
            5 => VType::Double,
            6 => VType::Currency,
            7 => VType::Date,
            8 => return self.counted_text(),
            10 => return Ok(Value::Error(i32::from_le_bytes(self.fixed()?))),
            11 => VType::Boolean,
            17 => VType::Byte,
            _ => return Err(error(458)),
        };
        self.value(&ty, &Value::Empty, false)
    }

    /// Reads into every element of `a`, the first index changing fastest.
    fn array(&mut self, a: &Rc<RefCell<VArray>>, described: bool) -> Result<()> {
        if described && !a.borrow().fixed {
            let dims = u16::from_le_bytes(self.fixed()?);
            if dims > 60 {
                return Err(error(59));
            }
            let mut bounds = Vec::new();
            for _ in 0..dims {
                let (n, lo) = (i32::from_le_bytes(self.fixed()?), i32::from_le_bytes(self.fixed()?));
                bounds.push((lo, lo.checked_add(n).and_then(|x| x.checked_sub(1)).ok_or_else(VbError::subscript)?));
            }
            let ty = a.borrow().ty.clone();
            if bounds != a.borrow().bounds {
                if matches!(ty, VType::Object(_)) {
                    return Err(error(458));
                }
                // Each element takes a byte at least: more of them than bytes is not a real array.
                let n = bounds.iter().try_fold(1i64, |n, (lo, hi)| n.checked_mul(i64::from(*hi) - i64::from(*lo) + 1));
                if n.is_none_or(|n| n < 0 || n as u64 > self.data.len() as u64) {
                    return Err(error(59));
                }
                let mut new = if bounds.is_empty() { VArray::unallocated(ty.clone()) } else { VArray::new(bounds, ops::default_value(&ty))? };
                new.ty = ty;
                *a.borrow_mut() = new;
            }
        }
        let mut a = a.borrow_mut();
        let ty = a.ty.clone();
        if ty == VType::Byte && a.bounds.len() < 2 {
            let bytes = self.take(a.data.len())?;
            for (x, b) in a.data.iter_mut().zip(bytes) {
                *x = Value::Byte(b);
            }
            return Ok(());
        }
        for at in a.turn() {
            if let Some(x) = a.data.get_mut(at) {
                *x = self.value(&ty, x, described)?;
            }
        }
        Ok(())
    }
}

fn give_text(out: &mut Vec<u8>, text: &str) -> Result<()> {
    let bytes = to_ansi(text);
    out.extend_from_slice(&u16::try_from(bytes.len()).map_err(|_| error(59))?.to_le_bytes());
    out.extend_from_slice(&bytes);
    Ok(())
}

/// Adds the bytes of `v`, kept as a `ty`.
fn give(out: &mut Vec<u8>, ty: &VType, v: &Value, inside: bool, random: bool) -> Result<()> {
    if out.len() > MAX_FILE_BYTES {
        return Err(error(61));
    }
    let described = inside || random;
    if let Value::Array(a) = v {
        let a = a.borrow();
        if described && !a.fixed {
            out.extend_from_slice(&(a.bounds.len() as u16).to_le_bytes());
            for (lo, hi) in &a.bounds {
                out.extend_from_slice(&hi.saturating_sub(*lo).saturating_add(1).to_le_bytes());
                out.extend_from_slice(&lo.to_le_bytes());
            }
        }
        for at in a.turn() {
            give(out, &a.ty, a.data.get(at).unwrap_or(&Value::Empty), described, random)?;
        }
        return Ok(());
    }
    if let Some(r) = as_record(v) {
        return give_fields(out, r, random);
    }
    if let (VType::Variant, tag) = (ty, v.var_type()) {
        out.extend_from_slice(&u16::try_from(tag).map_err(|_| error(458))?.to_le_bytes());
        return match v {
            Value::Empty | Value::Null | Value::Missing => Ok(()),
            Value::Str(s) => give_text(out, s),
            Value::Error(n) => {
                out.extend_from_slice(&n.to_le_bytes());
                Ok(())
            }
            Value::Object(_) => Err(error(458)),
            other => give(out, &type_of(other), other, false, random),
        };
    }
    match ops::coerce(ty, v.clone())? {
        Value::Bool(b) => out.extend_from_slice(&(-i16::from(b)).to_le_bytes()),
        Value::Byte(n) => out.push(n),
        Value::Int(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Long(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Single(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Double(n) | Value::Date(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Currency(n) => out.extend_from_slice(&n.to_le_bytes()),
        Value::Str(s) if described && *ty == VType::String => give_text(out, &s)?,
        Value::Str(s) => out.extend_from_slice(&to_ansi(&s)),
        _ => return Err(VbError::type_mismatch()),
    }
    Ok(())
}

fn give_fields(out: &mut Vec<u8>, r: &Record, random: bool) -> Result<()> {
    for (_, v) in r.fields.borrow().iter() {
        give(out, &v.ty, &v.value, true, random)?;
    }
    Ok(())
}

// ---- the statements ----

/// How `Print #` and `Debug.Print` write a value; `quoted` is how `Write #` does.
fn print_text(v: &Value, quoted: bool) -> Result<String> {
    Ok(match v {
        Value::Str(s) if quoted => format!("\"{s}\""),
        Value::Str(s) => s.to_string(),
        Value::Bool(b) if quoted => if *b { "#TRUE#" } else { "#FALSE#" }.to_string(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Null => if quoted { "#NULL#" } else { "Null" }.to_string(),
        Value::Error(n) if quoted => format!("#ERROR {n}#"),
        Value::Date(d) if quoted => {
            let code = match (d.trunc() != 0.0, d.fract() != 0.0) {
                (true, false) => "yyyy-mm-dd",
                (false, true) => "hh:nn:ss",
                _ => "yyyy-mm-dd hh:nn:ss",
            };
            format!("#{}#", crate::format::format(v, code)?)
        }
        Value::Empty | Value::Missing => String::new(),
        other => {
            let t = other.to_text()?;
            if quoted || matches!(other, Value::Date(_)) {
                t
            } else if other.as_number().is_some_and(|n| n >= 0.0) {
                format!(" {t} ")
            } else {
                format!("{t} ")
            }
        }
    })
}

impl<'a> Vm<'a> {
    pub(crate) fn exec_file(&mut self, f: &mut Frame<'a>, s: &FileStmt) -> Result<()> {
        match s {
            FileStmt::Open { path, mode, reads, writes, number, record } => {
                let path = self.eval_r(f, path)?.to_text()?;
                let n = self.file_number(f, number)?;
                let record = match record {
                    Some(e) => usize::try_from(self.eval_r(f, e)?.to_i32()?).ok().filter(|n| (1..=32_767).contains(n)).ok_or_else(|| error(59))?,
                    None => DEFAULT_RECORD,
                };
                self.open_file(n, path, *mode, (*reads, *writes), record)
            }
            FileStmt::Close(numbers) if numbers.is_empty() => self.close_files(),
            FileStmt::Close(numbers) => {
                for e in numbers {
                    let n = self.file_number(f, e)?;
                    self.close_file(n)?;
                }
                Ok(())
            }
            FileStmt::Print { number, items, quoted } => self.print_to_file(f, number, items, *quoted),
            FileStmt::LineInput { number, target } => {
                let line = self.file(f, number)?.line()?;
                self.assign(f, target, Value::string(line), false)
            }
            FileStmt::Input { number, targets } => {
                for t in targets {
                    let ty = self.target(f, t)?.1;
                    let value = self.file(f, number)?.field(is_number(&ty))?.value(&ty)?;
                    self.assign(f, t, value, false)?;
                }
                Ok(())
            }
            FileStmt::Get { number, at, target } => self.get_from_file(f, number, at.as_ref(), target),
            FileStmt::Put { number, at, value } => self.put_in_file(f, number, at.as_ref(), value),
            FileStmt::Seek { number, to } => {
                let to = self.eval_r(f, to)?.to_i32()?;
                self.file(f, number)?.seek(to)
            }
            FileStmt::Width { number, to } => {
                let to = usize::from(u8::try_from(self.eval_r(f, to)?.to_i32()?).map_err(|_| VbError::invalid_call())?);
                self.file(f, number)?.width = to;
                Ok(())
            }
            // Nobody else has the file: it is in memory.
            FileStmt::Lock(number) => self.file(f, number).map(|_| ()),
            FileStmt::Name { from, to } => {
                let from = self.eval_r(f, from)?.to_text()?;
                let to = self.eval_r(f, to)?.to_text()?;
                self.not_open(&from)?;
                self.host.disk(Disk::Rename(&from, &to)).map(|_| ())
            }
        }
    }

    fn file_number(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<i32> {
        self.eval_r(f, e)?.to_i32()
    }

    fn file(&mut self, f: &mut Frame<'a>, number: &Expr) -> Result<&mut OpenFile> {
        let n = self.file_number(f, number)?;
        self.open_as(n)
    }

    fn open_as(&mut self, n: i32) -> Result<&mut OpenFile> {
        self.files.get_mut(&n).ok_or_else(|| error(52))
    }

    /// Fails while the macro has the file open.
    fn not_open(&self, path: &str) -> Result<()> {
        if self.files.values().any(|x| x.path == path) { Err(error(55)) } else { Ok(()) }
    }

    fn open_file(&mut self, n: i32, path: String, mode: FileMode, (reads, writes): (bool, bool), record: usize) -> Result<()> {
        if !(1..=511).contains(&n) {
            return Err(error(52));
        }
        let shared = |x: &OpenFile| mode == FileMode::Input && x.mode == FileMode::Input;
        if self.files.contains_key(&n) || self.files.values().any(|x| x.path == path && !shared(x)) {
            return Err(error(55));
        }
        let data = match mode {
            FileMode::Output => Vec::new(),
            _ => match self.host.read_file(&path) {
                Ok(data) => data,
                Err(e) if mode == FileMode::Input || !writes || e.number != 53 => return Err(e),
                Err(_) => Vec::new(),
            },
        };
        if data.len() > MAX_FILE_BYTES {
            return Err(error(7));
        }
        if data.is_empty() && mode != FileMode::Input && writes {
            // A write that can't land (no such folder, no permission) fails here, as it does in Excel.
            self.host.write_file(&path, &[], false)?;
        }
        let end = data.iter().position(|b| *b == 0x1A).filter(|_| mode == FileMode::Input).unwrap_or(data.len());
        let file = OpenFile {
            pos: if mode == FileMode::Append { data.len() } else { 0 },
            end,
            utf8: std::str::from_utf8(&data).is_ok(),
            reads: reads && !matches!(mode, FileMode::Output | FileMode::Append),
            writes: writes && mode != FileMode::Input,
            // What was opened to be written is, even with nothing in it.
            changed: matches!(mode, FileMode::Output | FileMode::Append),
            path,
            mode,
            data,
            record,
            short: false,
            column: 0,
            width: 0,
        };
        self.files.insert(n, file);
        Ok(())
    }

    fn close_file(&mut self, n: i32) -> Result<()> {
        match self.files.remove(&n) {
            Some(x) if x.changed => self.host.write_file(&x.path, &x.data, true),
            _ => Ok(()),
        }
    }

    /// Closes every file, writing them all even when one fails.
    pub(crate) fn close_files(&mut self) -> Result<()> {
        let numbers: Vec<i32> = self.files.keys().copied().collect();
        let mut done = Ok(());
        for n in numbers {
            let closed = self.close_file(n);
            done = done.and(closed);
        }
        done
    }

    /// What the variable `e` holds, and the type it is declared with.
    fn target(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<(Value, VType)> {
        let Some((v, place)) = self.follow(f, e)? else {
            // A name nobody declared, or a member of an object.
            let v = if matches!(e, Expr::Name(_)) { Value::Empty } else { self.eval_r(f, e)? };
            let ty = type_of(&v);
            return Ok((v, ty));
        };
        let ty = match place {
            Some(Place::Var(n)) => self.var(f, &n).map(|v| v.ty.clone()),
            Some(Place::Element(a, _)) => Some(a.borrow().ty.clone()),
            Some(Place::Field(o, n)) => o.downcast::<Record>().and_then(|r| r.field(&n).ok()).map(|v| v.ty),
            None => None,
        };
        let ty = ty.unwrap_or_else(|| type_of(&v));
        Ok((v, ty))
    }

    /// The byte that `Get` and `Put` start at.
    fn go_to(&mut self, f: &mut Frame<'a>, number: &Expr, at: Option<&Expr>) -> Result<&mut OpenFile> {
        let at = at.map(|e| self.eval_r(f, e).and_then(|v| v.to_i32())).transpose()?;
        let file = self.file(f, number)?;
        if is_text_mode(file.mode) {
            return Err(error(54));
        }
        if let Some(at) = at {
            file.seek(at)?;
        }
        Ok(file)
    }

    fn get_from_file(&mut self, f: &mut Frame<'a>, number: &Expr, at: Option<&Expr>, target: &Expr) -> Result<()> {
        let (held, ty) = self.target(f, target)?;
        let file = self.go_to(f, number, at)?;
        if !file.reads {
            return Err(error(75));
        }
        let record = (file.mode == FileMode::Random).then_some(file.pos + file.record);
        let mut from = Source { data: &file.data, at: file.pos, limit: record, short: false };
        let value = from.value(&ty, &held, false)?;
        let (at, short) = (from.at, from.short);
        file.pos = record.unwrap_or(at.min(file.data.len().max(file.pos)));
        file.short = short;
        // An array has its elements already.
        if matches!(value, Value::Array(_)) { Ok(()) } else { self.assign(f, target, value, false) }
    }

    fn put_in_file(&mut self, f: &mut Frame<'a>, number: &Expr, at: Option<&Expr>, value: &Expr) -> Result<()> {
        let (v, ty) = match value {
            Expr::Name(_) | Expr::Member(..) | Expr::WithMember(_) | Expr::Call(..) => {
                let (v, ty) = self.target(f, value)?;
                if matches!(v, Value::Empty) && matches!(value, Expr::Name(_)) {
                    let v = self.eval_r(f, value)?;
                    let ty = if ty == VType::Variant { type_of(&v) } else { ty };
                    (v, ty)
                } else {
                    (v, ty)
                }
            }
            _ => {
                let v = self.eval_r(f, value)?;
                let ty = type_of(&v);
                (v, ty)
            }
        };
        let file = self.go_to(f, number, at)?;
        if !file.writes {
            return Err(error(75));
        }
        let random = file.mode == FileMode::Random;
        let mut out = Vec::new();
        give(&mut out, &ty, &v, false, random)?;
        if random {
            if out.len() > file.record {
                return Err(error(59));
            }
            // What was in the rest of the record stays; a new record is whole.
            let kept = file.data.get(file.pos + out.len()..file.pos + file.record).map(<[u8]>::to_vec).unwrap_or_default();
            out.extend_from_slice(&kept);
            out.resize(file.record, 0);
        }
        file.put(&out)
    }

    fn print_to_file(&mut self, f: &mut Frame<'a>, number: &Expr, items: &[PrintItem], quoted: bool) -> Result<()> {
        let n = self.file_number(f, number)?;
        let (mut column, width) = self.open_as(n).map(|x| (x.column, x.width))?;
        let mut text = String::new();
        let mut first = true;
        for item in items {
            let mut added = String::new();
            match item {
                PrintItem::Value(e) => {
                    let v = self.eval_r(f, e)?;
                    if quoted && !first {
                        added.push(',');
                    }
                    first = false;
                    added.push_str(&print_text(&v, quoted)?);
                }
                PrintItem::Zone if !quoted => added.extend(std::iter::repeat_n(' ', PRINT_ZONE - column % PRINT_ZONE)),
                PrintItem::Join | PrintItem::Zone => {}
                PrintItem::Spaces(e) => added.extend(std::iter::repeat_n(' ', self.print_count(f, e)?)),
                PrintItem::Column(e) => {
                    let to = self.print_count(f, e)?.saturating_sub(1);
                    if to < column {
                        text.push_str("\r\n");
                        column = 0;
                    }
                    text.extend(std::iter::repeat_n(' ', to - column));
                    column = to;
                    continue;
                }
            }
            // `Width #`: what doesn't fit goes on the next line.
            if width > 0 && !quoted && column > 0 && column + added.chars().count() > width {
                text.push_str("\r\n");
                column = 0;
            }
            column = match added.rfind('\n') {
                Some(i) => added.get(i + 1..).unwrap_or_default().chars().count(),
                None => column + added.chars().count(),
            };
            text.push_str(&added);
        }
        if !matches!(items.last(), Some(PrintItem::Join | PrintItem::Zone)) {
            text.push_str("\r\n");
            column = 0;
        }
        let file = self.open_as(n)?;
        file.column = column;
        file.write_text(&text)
    }

    /// The number in `Spc(n)` or `Tab(n)`.
    fn print_count(&mut self, f: &mut Frame<'a>, e: &Expr) -> Result<usize> {
        Ok(usize::try_from(self.eval_r(f, e)?.to_i32()?).unwrap_or(0).min(MAX_PRINT_SPACES))
    }

    /// `Debug.Print`: `,` is a tab in the Immediate window. Numbers keep the space for their sign
    /// only between `;`, where it is what tells them apart.
    pub(crate) fn exec_debug_print(&mut self, f: &mut Frame<'a>, items: &[PrintItem]) -> Result<()> {
        let joined = items.iter().any(|i| matches!(i, PrintItem::Join));
        let mut text = String::new();
        for item in items {
            match item {
                PrintItem::Value(e) => {
                    let v = self.eval_r(f, e)?;
                    text.push_str(&if joined { print_text(&v, false)? } else { v.to_text()? });
                }
                PrintItem::Zone => text.push('\t'),
                PrintItem::Join => {}
                PrintItem::Spaces(e) => text.extend(std::iter::repeat_n(' ', self.print_count(f, e)?)),
                PrintItem::Column(e) => {
                    let to = self.print_count(f, e)?.saturating_sub(1);
                    let before = if self.debug_open { self.debug.last().map_or(0, |l| l.chars().count()) } else { 0 };
                    text.extend(std::iter::repeat_n(' ', to.saturating_sub(before + text.chars().count())));
                }
            }
        }
        match self.debug.last_mut().filter(|_| self.debug_open) {
            Some(line) => line.push_str(&text),
            None => self.debug.push(text),
        }
        self.debug_open = matches!(items.last(), Some(PrintItem::Join | PrintItem::Zone));
        Ok(())
    }

    /// The functions about files, by lower-case name.
    pub(crate) fn file_function(&mut self, name: &str, v: &[Value]) -> Option<Result<Value>> {
        Some(match name {
            "freefile" => self.free_file(v),
            "eof" => self.file_arg(v, 0).map(|x| Value::Bool(x.at_end())),
            "lof" => self.file_arg(v, 0).map(|x| Value::Long(x.data.len() as i32)),
            "loc" => self.file_arg(v, 0).map(|x| Value::Long(x.last() as i32)),
            "seek" => self.file_arg(v, 0).map(|x| Value::Long(x.next() as i32)),
            "input" | "input$" => length(v).and_then(|n| self.file_arg(v, 1)?.characters(n)).map(Value::string),
            "inputb" | "inputb$" => length(v).and_then(|n| self.file_arg(v, 1)?.bytes(n)).map(|b| byte_array(&b)),
            "reset" => self.close_files().map(|()| Value::Empty),
            _ => return self.disk_function(name, v),
        })
    }

    fn free_file(&self, v: &[Value]) -> Result<Value> {
        let from = match v.first() {
            None | Some(Value::Missing) => 1,
            Some(x) => match x.to_i32()? {
                0 => 1,
                1 => 256,
                _ => return Err(VbError::invalid_call()),
            },
        };
        let free = (from..from + 255).find(|n| !self.files.contains_key(n)).ok_or_else(|| error(67))?;
        Ok(Value::Int(i16::try_from(free).unwrap_or(1)))
    }

    fn file_arg(&mut self, v: &[Value], i: usize) -> Result<&mut OpenFile> {
        let n = v.get(i).ok_or_else(|| error(449))?.to_i32()?;
        self.open_as(n)
    }

    /// What needs no open file.
    fn disk_function(&mut self, name: &str, v: &[Value]) -> Option<Result<Value>> {
        let text = |i: usize| match v.get(i) {
            None | Some(Value::Missing) => Err(error(449)),
            Some(x) => x.to_text(),
        };
        let done = |r: Result<Value>| r.map(|_| Value::Empty);
        Some(match name {
            "dir" | "dir$" => {
                let attributes = v.get(1).filter(|x| !matches!(x, Value::Missing)).map_or(Ok(0), Value::to_i32);
                let pattern = if v.is_empty() { Ok(String::new()) } else { text(0) };
                pattern.and_then(|p| self.host.dir(&p, attributes?)).map(Value::string)
            }
            "kill" => done(text(0).and_then(|p| {
                self.not_open(&p)?;
                self.host.disk(Disk::Delete(&p))
            })),
            "filecopy" => done(text(0).and_then(|from| {
                let to = text(1)?;
                self.not_open(&from)?;
                self.not_open(&to)?;
                self.host.disk(Disk::Copy(&from, &to))
            })),
            "filelen" => text(0).and_then(|p| self.host.disk(Disk::Length(&p))),
            "filedatetime" => text(0).and_then(|p| self.host.disk(Disk::Changed(&p))),
            "getattr" => text(0).and_then(|p| self.host.disk(Disk::Attributes(&p))),
            "setattr" => done(text(0).and_then(|p| {
                let to = v.get(1).ok_or_else(|| error(449))?.to_i32()?;
                self.not_open(&p)?;
                self.host.disk(Disk::SetAttributes(&p, to))
            })),
            "mkdir" => done(text(0).and_then(|p| self.host.disk(Disk::MakeFolder(&p)))),
            "rmdir" => done(text(0).and_then(|p| self.host.disk(Disk::RemoveFolder(&p)))),
            "curdir" | "curdir$" => self.host.disk(Disk::Folder),
            "chdir" => done(text(0).and_then(|p| self.host.disk(Disk::GoTo(&p)))),
            _ => return None,
        })
    }
}

fn length(v: &[Value]) -> Result<usize> {
    usize::try_from(v.first().ok_or_else(|| error(449))?.to_i32()?).map_err(|_| VbError::invalid_call())
}

/// The bytes as a `Byte()`.
pub(crate) fn byte_array(bytes: &[u8]) -> Value {
    let mut a = VArray::from_vec(bytes.iter().map(|b| Value::Byte(*b)).collect(), 0);
    a.ty = VType::Byte;
    if bytes.is_empty() {
        a.bounds = vec![(0, -1)];
    }
    Value::array(a)
}
