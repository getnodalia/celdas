//! VBA's own functions (`Left`, `Format`, `UBound`, `DateAdd`…) and its named constants.

use std::collections::HashMap;
use std::sync::OnceLock;

use celdas_core::date::{self, DateSystem};

use crate::host::CallArg;
use crate::interp::Vm;
use crate::value::{Result, VArray, Value, VbError, round_even, val_prefix};

/// The value of a VBA constant (`vbCrLf`, `vbYes`, `True`…), by lower-case name.
pub fn vb_constant(name: &str) -> Option<Value> {
    let long = |n: i32| Some(Value::Long(n));
    match name {
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        "vbcrlf" | "vbnewline" => Some(Value::str("\r\n")),
        "vbcr" => Some(Value::str("\r")),
        "vblf" => Some(Value::str("\n")),
        "vbtab" => Some(Value::str("\t")),
        "vbnullstring" => Some(Value::str("")),
        "vbnullchar" => Some(Value::str("\0")),
        "vbback" => Some(Value::str("\u{8}")),
        "vbformfeed" => Some(Value::str("\u{c}")),
        "vbverticaltab" => Some(Value::str("\u{b}")),
        // The buttons and icon of MsgBox, and which button Enter presses.
        "vbokonly" | "vbdefaultbutton1" | "vbapplicationmodal" => long(0),
        "vbokcancel" => long(1),
        "vbabortretryignore" => long(2),
        "vbyesnocancel" => long(3),
        "vbyesno" => long(4),
        "vbretrycancel" => long(5),
        "vbcritical" => long(16),
        "vbquestion" => long(32),
        "vbexclamation" => long(48),
        "vbinformation" => long(64),
        "vbdefaultbutton2" => long(256),
        "vbdefaultbutton3" => long(512),
        "vbdefaultbutton4" => long(768),
        "vbsystemmodal" => long(4096),
        "vbmsgboxsetforeground" => long(65536),
        // What MsgBox answers.
        "vbok" => long(1),
        "vbcancel" => long(2),
        "vbabort" => long(3),
        "vbretry" => long(4),
        "vbignore" => long(5),
        "vbyes" => long(6),
        "vbno" => long(7),
        "vbbinarycompare" => long(0),
        "vbtextcompare" => long(1),
        "vbusesystem" | "vbusesystemdayofweek" => long(0),
        "vbsunday" => long(1),
        "vbmonday" => long(2),
        "vbtuesday" => long(3),
        "vbwednesday" => long(4),
        "vbthursday" => long(5),
        "vbfriday" => long(6),
        "vbsaturday" => long(7),
        "vbfirstjan1" => long(1),
        "vbfirstfourdays" => long(2),
        "vbfirstfullweek" => long(3),
        "vbgeneralnumber" | "vbgeneraldate" => long(0),
        "vblongdate" => long(1),
        "vbshortdate" => long(2),
        "vblongtime" => long(3),
        "vbshorttime" => long(4),
        "vbtrue" => long(-1),
        "vbfalse" => long(0),
        "vbusedefault" => long(-2),
        "vbuppercase" => long(1),
        "vblowercase" => long(2),
        "vbpropercase" => long(3),
        // What VarType answers.
        "vbempty" => long(0),
        "vbnull" => long(1),
        "vbinteger" => long(2),
        "vblong" => long(3),
        "vbsingle" => long(4),
        "vbdouble" => long(5),
        "vbcurrency" => long(6),
        "vbdate" => long(7),
        "vbstring" => long(8),
        "vbobject" => long(9),
        "vberror" => long(10),
        "vbboolean" => long(11),
        "vbvariant" => long(12),
        "vbbyte" => long(17),
        "vbarray" => long(8192),
        // File attributes.
        "vbnormal" => long(0),
        "vbreadonly" => long(1),
        "vbhidden" => long(2),
        "vbsystem" => long(4),
        "vbvolume" => long(8),
        "vbdirectory" => long(16),
        "vbarchive" => long(32),
        "vbblack" => long(0),
        "vbred" => long(0xFF),
        "vbgreen" => long(0xFF00),
        "vbyellow" => long(0xFFFF),
        "vbblue" => long(0x00FF_0000),
        "vbmagenta" => long(0x00FF_00FF),
        "vbcyan" => long(0x00FF_FF00),
        "vbwhite" => long(0x00FF_FFFF),
        "vbmethod" => long(1),
        "vbget" => long(2),
        "vblet" => long(4),
        "vbset" => long(8),
        "vbdecimal" => long(14),
        "vbuserdefinedtype" => long(36),
        "vbobjecterror" => long(-2_147_221_504),
        _ => crate::forms::constant(name).map(Value::Long),
    }
}

fn opt(v: &[Value], i: usize) -> Option<&Value> {
    v.get(i).filter(|x| !matches!(x, Value::Missing))
}

fn need(v: &[Value], i: usize) -> Result<&Value> {
    opt(v, i).ok_or_else(|| VbError::new(449, "Argument not optional"))
}

fn num(v: &[Value], i: usize) -> Result<f64> {
    need(v, i)?.to_f64()
}

fn text(v: &[Value], i: usize) -> Result<String> {
    need(v, i)?.to_text()
}

fn int_or(v: &[Value], i: usize, default: i32) -> Result<i32> {
    opt(v, i).map_or(Ok(default), |x| x.to_i32())
}

fn finite(n: f64) -> Result<Value> {
    if n.is_finite() { Ok(Value::Double(n)) } else { Err(VbError::overflow()) }
}

/// A number result that keeps the integer type of an integer argument.
fn same_kind(arg: &Value, n: f64) -> Value {
    match arg {
        Value::Int(_) if n.abs() <= f64::from(i16::MAX) => Value::Int(n as i16),
        Value::Long(_) if n.abs() <= f64::from(i32::MAX) => Value::Long(n as i32),
        Value::Byte(_) if (0.0..=255.0).contains(&n) => Value::Byte(n as u8),
        Value::Single(_) => Value::Single(n as f32),
        Value::Currency(_) => crate::ops::coerce(&crate::ast::VType::Currency, Value::Double(n)).unwrap_or(Value::Double(n)),
        Value::Date(_) => Value::Date(n),
        _ => Value::Double(n),
    }
}

/// The names of the arguments of a function, as the catalog that the editor uses has them.
fn parameters(function: &str) -> &'static [String] {
    static NAMES: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        let name = |p: &str| p.trim_matches([' ', '[', ']']).to_lowercase();
        let catalog = crate::ide::Catalog::vba();
        catalog.globals.iter().map(|g| (g.name.to_lowercase(), g.params.split(',').map(name).collect())).collect()
    });
    names.get(function.trim_end_matches('$')).map_or(&[], Vec::as_slice)
}

/// `args` in the order that the function `name` has them; those left out are missing.
fn in_order(name: &str, args: &[CallArg]) -> Result<Vec<Value>> {
    let mut out: Vec<Value> = args.iter().filter(|a| a.name.is_none()).map(|a| a.value.clone()).collect();
    let names = parameters(name);
    for a in args {
        let Some(given) = &a.name else { continue };
        let at = names.iter().position(|n| n == given).ok_or_else(|| VbError::new(448, crate::errors::message(448)))?;
        if out.len() <= at {
            out.resize(at + 1, Value::Missing);
        }
        if let Some(slot) = out.get_mut(at) {
            *slot = a.value.clone();
        }
    }
    Ok(out)
}

impl Vm<'_> {
    /// A built-in function by lower-case name, or `None` when it is not one.
    pub(crate) fn builtin(&mut self, name: &str, args: &[CallArg]) -> Option<Result<Value>> {
        if name == "callbyname" {
            return Some(self.call_by_name(args));
        }
        let given = match in_order(name, args) {
            Ok(given) => given,
            // It may be a function of the host's by the same name.
            Err(_) => return None,
        };
        let (fold, base) = (self.fold, self.base);
        let mut v = Vec::with_capacity(given.len());
        for (i, a) in given.into_iter().enumerate() {
            // These are given the object itself, and `IIf` and `Choose` can answer with one.
            let as_it_is = matches!(name, "typename" | "isobject" | "array") || (i > 0 && matches!(name, "iif" | "choose" | "switch"));
            if as_it_is {
                v.push(a);
                continue;
            }
            match self.rvalue_arg(a) {
                Ok(x) => v.push(x),
                Err(e) => return Some(Err(e)),
            }
        }
        if let Some(r) = math(name, &v) {
            return Some(r);
        }
        if let Some(r) = convert(name, &v) {
            return Some(r);
        }
        if let Some(r) = strings(name, &v, fold) {
            return Some(r);
        }
        if let Some(r) = info(name, &v, base) {
            return Some(r);
        }
        if let Some(r) = dates(self, name, &v) {
            return Some(r);
        }
        if let Some(r) = crate::finance::call(name, &v) {
            return Some(r);
        }
        self.interaction(name, &v)
    }

    /// Arrays and `Nothing` pass through untouched; other objects give their default value.
    fn rvalue_arg(&mut self, v: Value) -> Result<Value> {
        match v {
            Value::Object(None) | Value::Array(_) => Ok(v),
            Value::Object(Some(_)) => self.rvalue(v.clone()).or(Ok(v)),
            other => Ok(other),
        }
    }

    fn interaction(&mut self, name: &str, v: &[Value]) -> Option<Result<Value>> {
        Some(match name {
            "msgbox" => self.msg_box(v),
            "inputbox" => {
                let prompt = text(v, 0).unwrap_or_default();
                let title = opt(v, 1).map(Value::to_text).transpose().map(Option::unwrap_or_default);
                let default = opt(v, 2).map(Value::to_text).transpose().map(Option::unwrap_or_default);
                match (title, default) {
                    (Ok(t), Ok(d)) => self.host.input_box(&prompt, &t, &d).map(|t| Value::string(t.unwrap_or_default())),
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            }
            "error" | "error$" => match opt(v, 0) {
                None => Ok(Value::string(self.err.description.clone())),
                Some(n) => n.to_i32().map(|n| Value::str(if n == 0 { "" } else { crate::errors::message(n) })),
            },
            "createobject" => text(v, 0).and_then(|p| self.new_object(&p.to_lowercase().replace("scripting.", ""))),
            "getobject" => Err(VbError::new(429, "ActiveX component can't create object")),
            "freefile" => Ok(Value::Long((1..=255).find(|n| !self.files.contains(n)).unwrap_or(1))),
            "eof" => int_or(v, 0, 0).and_then(|n| self.host.file_eof(n)).map(Value::Bool),
            "dir" => {
                let pattern = opt(v, 0).map(Value::to_text).transpose();
                let attrs = int_or(v, 1, 0);
                match (pattern, attrs) {
                    (Ok(p), Ok(a)) => self.host.dir(&p.unwrap_or_default(), a).map(Value::string),
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            }
            "mkdir" => text(v, 0).and_then(|p| self.host.make_dir(&p)).map(|()| Value::Empty),
            "kill" => text(v, 0).and_then(|p| self.host.remove_file(&p)).map(|()| Value::Empty),
            "environ" | "environ$" => text(v, 0).map(|n| Value::string(self.host.environ(&n))),
            "doevents" | "chdir" | "chdrive" | "beep" | "randomize" => {
                if name == "randomize" {
                    self.memory.rng ^= 0x9E37_79B9_7F4A_7C15 ^ self.host.now().to_bits();
                }
                Ok(Value::Empty)
            }
            "rnd" => {
                self.memory.rng ^= self.memory.rng << 13;
                self.memory.rng ^= self.memory.rng >> 7;
                self.memory.rng ^= self.memory.rng << 17;
                self.memory.last_rnd = (self.memory.rng >> 11) as f64 / (1u64 << 53) as f64;
                Ok(Value::Single(self.memory.last_rnd as f32))
            }
            "timer" => {
                let now = self.host.now();
                Ok(Value::Single(((now - now.floor()) * 86_400.0) as f32))
            }
            _ => return None,
        })
    }

    fn msg_box(&mut self, v: &[Value]) -> Result<Value> {
        let prompt = text(v, 0)?;
        let buttons = int_or(v, 1, 0)?;
        let title = match opt(v, 2) {
            Some(t) => t.to_text()?,
            None => String::new(),
        };
        self.host.msg_box(&prompt, buttons, &title).map(Value::Long)
    }
}

fn math(name: &str, v: &[Value]) -> Option<Result<Value>> {
    Some(match name {
        "abs" => need(v, 0).and_then(|a| a.to_f64().map(|n| same_kind(a, n.abs()))),
        "sqr" => num(v, 0).and_then(|n| if n < 0.0 { Err(VbError::invalid_call()) } else { Ok(Value::Double(n.sqrt())) }),
        "sin" => num(v, 0).map(|n| Value::Double(n.sin())),
        "cos" => num(v, 0).map(|n| Value::Double(n.cos())),
        "tan" => num(v, 0).map(|n| Value::Double(n.tan())),
        "atn" => num(v, 0).map(|n| Value::Double(n.atan())),
        "exp" => num(v, 0).and_then(|n| finite(n.exp())),
        "log" => num(v, 0).and_then(|n| if n <= 0.0 { Err(VbError::invalid_call()) } else { Ok(Value::Double(n.ln())) }),
        "int" => need(v, 0).and_then(|a| a.to_f64().map(|n| same_kind(a, n.floor()))),
        "fix" => need(v, 0).and_then(|a| a.to_f64().map(|n| same_kind(a, n.trunc()))),
        "sgn" => num(v, 0).map(|n| {
            Value::Int(if n > 0.0 {
                1
            } else if n < 0.0 {
                -1
            } else {
                0
            })
        }),
        "round" => round(v),
        _ => return None,
    })
}

fn round(v: &[Value]) -> Result<Value> {
    let n = num(v, 0)?;
    let digits = int_or(v, 1, 0)?;
    if !(0..=15).contains(&digits) {
        return Err(VbError::invalid_call());
    }
    let scale = 10f64.powi(digits);
    Ok(same_kind(need(v, 0)?, round_even(n * scale) / scale))
}

fn convert(name: &str, v: &[Value]) -> Option<Result<Value>> {
    use crate::ast::VType;
    let to = |ty: VType| need(v, 0).and_then(|a| crate::ops::coerce(&ty, a.clone()));
    Some(match name {
        "cint" => to(VType::Integer),
        "clng" => to(VType::Long),
        "cdbl" | "cdec" => to(VType::Double),
        "ccur" => to(VType::Currency),
        "csng" => to(VType::Single),
        "cstr" => to(VType::String),
        "cbool" => to(VType::Boolean),
        "cbyte" => to(VType::Byte),
        "cdate" | "cvdate" => to(VType::Date),
        "cvar" => need(v, 0).cloned(),
        "val" => text(v, 0).map(|s| Value::Double(val_prefix(&s))),
        "str" | "str$" => num(v, 0).and_then(|n| {
            let t = Value::Double(n).to_text()?;
            Ok(Value::string(if n >= 0.0 { format!(" {t}") } else { t }))
        }),
        "hex" | "hex$" => need(v, 0).and_then(bits).map(|n| Value::string(format!("{n:X}"))),
        "oct" | "oct$" => need(v, 0).and_then(bits).map(|n| Value::string(format!("{n:o}"))),
        "chr" | "chr$" | "chrw" | "chrw$" => num(v, 0).and_then(|n| {
            // `ChrW` takes the codes that `AscW` gives, which are negative past &H7FFF.
            let n = if (-32_768.0..0.0).contains(&n) { n + 65_536.0 } else { n };
            let code = u32::try_from(n as i64).map_err(|_| VbError::invalid_call())?;
            char::from_u32(code).map(|c| Value::string(c.to_string())).ok_or_else(VbError::invalid_call)
        }),
        "asc" | "ascw" => text(v, 0).and_then(|s| s.encode_utf16().next().map(|c| Value::Int(c as i16)).ok_or_else(VbError::invalid_call)),
        _ => return None,
    })
}

/// The bits that `Hex` and `Oct` write: an Integer has 16, others 32.
fn bits(v: &Value) -> Result<u32> {
    match v {
        Value::Int(n) => Ok(u32::from(*n as u16)),
        other => Ok(other.to_i32()? as u32),
    }
}

fn strings(name: &str, v: &[Value], fold: bool) -> Option<Result<Value>> {
    Some(match name {
        "len" | "lenb" => need(v, 0).and_then(|a| match a {
            Value::Null => Ok(Value::Null),
            other => other.to_text().map(|s| Value::Long(if name == "lenb" { 2 * s.encode_utf16().count() } else { s.chars().count() } as i32)),
        }),
        "left" | "left$" => left_right(v, true),
        "right" | "right$" => left_right(v, false),
        "mid" | "mid$" => mid(v),
        "ucase" | "ucase$" => text(v, 0).map(|s| Value::string(s.to_uppercase())),
        "lcase" | "lcase$" => text(v, 0).map(|s| Value::string(s.to_lowercase())),
        "trim" | "trim$" => text(v, 0).map(|s| Value::string(s.trim_matches(' ').to_string())),
        "ltrim" | "ltrim$" => text(v, 0).map(|s| Value::string(s.trim_start_matches(' ').to_string())),
        "rtrim" | "rtrim$" => text(v, 0).map(|s| Value::string(s.trim_end_matches(' ').to_string())),
        "space" | "space$" => count(v, 0).map(|n| Value::string(" ".repeat(n))),
        "string" | "string$" => string_fn(v),
        "strreverse" => text(v, 0).map(|s| Value::string(s.chars().rev().collect())),
        "instr" => instr(v, fold),
        "instrrev" => instr_rev(v, fold),
        "replace" | "replace$" => replace(v, fold),
        "strcomp" => str_comp(v, fold),
        "strconv" => str_conv(v),
        "split" => split(v, fold),
        "join" => join(v),
        "filter" => filter(v, fold),
        "partition" => partition(v),
        "format" | "format$" => need(v, 0).and_then(|a| {
            let code = opt(v, 1).map(Value::to_text).transpose()?.unwrap_or_default();
            crate::format::format(a, &code).map(Value::string)
        }),
        "formatnumber" => format_fixed(v, "", ""),
        "formatpercent" => format_fixed(v, "", "%"),
        "formatcurrency" => format_fixed(v, "$", ""),
        "formatdatetime" => format_date_time(v),
        _ => return None,
    })
}

/// `StrConv(text, vbUpperCase | vbLowerCase | vbProperCase)`.
fn str_conv(v: &[Value]) -> Result<Value> {
    let t = need(v, 0)?.to_text()?;
    Ok(Value::string(match need(v, 1)?.to_i32()? {
        1 => t.to_uppercase(),
        2 => t.to_lowercase(),
        3 => {
            let mut out = String::with_capacity(t.len());
            let mut start = true;
            for c in t.chars() {
                if start {
                    out.extend(c.to_uppercase())
                } else {
                    out.extend(c.to_lowercase())
                }
                start = c.is_whitespace() || c == '\0';
            }
            out
        }
        _ => return Err(VbError::invalid_call()),
    }))
}

/// A length argument: non-negative, and small enough not to exhaust memory.
fn count(v: &[Value], i: usize) -> Result<usize> {
    let n = need(v, i)?.to_i32()?;
    if !(0..=10_000_000).contains(&n) {
        return Err(VbError::invalid_call());
    }
    Ok(n as usize)
}

fn left_right(v: &[Value], left: bool) -> Result<Value> {
    let s = text(v, 0)?;
    let n = need(v, 1)?.to_i32()?;
    if n < 0 {
        return Err(VbError::invalid_call());
    }
    let n = n as usize;
    let len = s.chars().count();
    let out: String = if left { s.chars().take(n).collect() } else { s.chars().skip(len.saturating_sub(n)).collect() };
    Ok(Value::string(out))
}

fn mid(v: &[Value]) -> Result<Value> {
    let s = text(v, 0)?;
    let start = need(v, 1)?.to_i32()?;
    if start < 1 {
        return Err(VbError::invalid_call());
    }
    let skip = (start - 1) as usize;
    let out: String = match opt(v, 2) {
        Some(l) => {
            let l = l.to_i32()?;
            if l < 0 {
                return Err(VbError::invalid_call());
            }
            s.chars().skip(skip).take(l as usize).collect()
        }
        None => s.chars().skip(skip).collect(),
    };
    Ok(Value::string(out))
}

fn string_fn(v: &[Value]) -> Result<Value> {
    let n = count(v, 0)?;
    let c = match need(v, 1)? {
        Value::Str(s) => s.chars().next(),
        other => char::from_u32(other.to_i32()?.unsigned_abs()),
    };
    let c = c.ok_or_else(VbError::invalid_call)?;
    Ok(Value::string(std::iter::repeat_n(c, n).collect()))
}

/// Where `needle` first occurs in `hay` at or after char index `from`, comparing with `fold`.
fn find_from(hay: &[char], needle: &[char], from: usize, fold: bool) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    let same = |a: char, b: char| if fold { a.to_lowercase().eq(b.to_lowercase()) } else { a == b };
    (from..hay.len().checked_sub(needle.len())? + 1).find(|&i| needle.iter().enumerate().all(|(k, &c)| hay.get(i + k).is_some_and(|&h| same(h, c))))
}

fn instr(v: &[Value], fold: bool) -> Result<Value> {
    // InStr([start,] hay, needle [, compare]): a numeric first argument is the start.
    let has_start = matches!(v.first(), Some(a) if !matches!(a, Value::Str(_)) && v.len() >= 3) || (v.len() == 4);
    let (start, rest) = if has_start { (need(v, 0)?.to_i32()?, v.get(1..).unwrap_or(&[])) } else { (1, v) };
    if start < 1 {
        return Err(VbError::invalid_call());
    }
    let hay: Vec<char> = text(rest, 0)?.chars().collect();
    let needle: Vec<char> = text(rest, 1)?.chars().collect();
    let fold = int_or(rest, 2, i32::from(fold))? == 1;
    let from = (start - 1) as usize;
    if from > hay.len() {
        return Ok(Value::Long(0));
    }
    Ok(Value::Long(find_from(&hay, &needle, from, fold).map_or(0, |i| i as i32 + 1)))
}

fn instr_rev(v: &[Value], fold: bool) -> Result<Value> {
    let hay: Vec<char> = text(v, 0)?.chars().collect();
    let needle: Vec<char> = text(v, 1)?.chars().collect();
    let start = int_or(v, 2, -1)?;
    let fold = int_or(v, 3, i32::from(fold))? == 1;
    let last = if start < 0 { hay.len() } else { (start as usize).min(hay.len()) };
    if needle.is_empty() {
        return Ok(Value::Long(last as i32));
    }
    let mut best = 0;
    let mut from = 0;
    while let Some(i) = find_from(&hay, &needle, from, fold) {
        if i + needle.len() > last {
            break;
        }
        best = i as i32 + 1;
        from = i + 1;
    }
    Ok(Value::Long(best))
}

fn replace(v: &[Value], fold: bool) -> Result<Value> {
    let s = text(v, 0)?;
    let find: Vec<char> = text(v, 1)?.chars().collect();
    let with = text(v, 2)?;
    let start = int_or(v, 3, 1)?;
    let limit = int_or(v, 4, -1)?;
    let fold = int_or(v, 5, i32::from(fold))? == 1;
    if start < 1 {
        return Err(VbError::invalid_call());
    }
    let hay: Vec<char> = s.chars().collect();
    let skip = ((start - 1) as usize).min(hay.len());
    if find.is_empty() {
        return Ok(Value::string(hay.iter().skip(skip).collect()));
    }
    let mut out = String::new();
    let mut i = skip;
    let mut done = 0;
    while let Some(at) = find_from(&hay, &find, i, fold) {
        if limit >= 0 && done >= limit {
            break;
        }
        out.extend(hay.get(i..at).unwrap_or(&[]));
        out.push_str(&with);
        i = at + find.len();
        done += 1;
    }
    out.extend(hay.get(i..).unwrap_or(&[]));
    Ok(Value::string(out))
}

fn str_comp(v: &[Value], fold: bool) -> Result<Value> {
    let (a, b) = (text(v, 0)?, text(v, 1)?);
    let ord = if int_or(v, 2, i32::from(fold))? == 1 { a.to_lowercase().cmp(&b.to_lowercase()) } else { a.cmp(&b) };
    Ok(Value::Int(ord as i16))
}

fn split(v: &[Value], fold: bool) -> Result<Value> {
    let s = text(v, 0)?;
    let delim = match opt(v, 1) {
        Some(d) => d.to_text()?,
        None => " ".to_string(),
    };
    let limit = int_or(v, 2, -1)?;
    let fold = int_or(v, 3, i32::from(fold))? == 1;
    let parts = split_text(&s, &delim, limit, fold);
    Ok(strings_array(parts))
}

fn split_text(s: &str, delim: &str, limit: i32, fold: bool) -> Vec<String> {
    if s.is_empty() {
        return Vec::new();
    }
    if delim.is_empty() || limit == 1 {
        return vec![s.to_string()];
    }
    let hay: Vec<char> = s.chars().collect();
    let needle: Vec<char> = delim.chars().collect();
    let mut out = Vec::new();
    let mut from = 0;
    while limit < 0 || (out.len() as i32) < limit - 1 {
        let Some(at) = find_from(&hay, &needle, from, fold) else { break };
        out.push(hay.get(from..at).unwrap_or(&[]).iter().collect());
        from = at + needle.len();
    }
    out.push(hay.get(from..).unwrap_or(&[]).iter().collect());
    out
}

fn join(v: &[Value]) -> Result<Value> {
    let Value::Array(a) = need(v, 0)? else { return Err(VbError::type_mismatch()) };
    let delim = match opt(v, 1) {
        Some(d) => d.to_text()?,
        None => " ".to_string(),
    };
    let parts = a.borrow().data.iter().map(Value::to_text).collect::<Result<Vec<_>>>()?;
    Ok(Value::string(parts.join(&delim)))
}

/// `Filter(strings, match, include, compare)`.
fn filter(v: &[Value], fold: bool) -> Result<Value> {
    let Value::Array(a) = need(v, 0)? else { return Err(VbError::type_mismatch()) };
    let wanted: Vec<char> = text(v, 1)?.chars().collect();
    let include = opt(v, 2).map_or(Ok(true), Value::to_bool)?;
    let fold = int_or(v, 3, i32::from(fold))? == 1;
    let mut found = Vec::new();
    for x in &a.borrow().data {
        let x = x.to_text()?;
        let hay: Vec<char> = x.chars().collect();
        if find_from(&hay, &wanted, 0, fold).is_some() == include {
            found.push(x);
        }
    }
    Ok(strings_array(found))
}

fn strings_array(items: Vec<String>) -> Value {
    let mut a = VArray::from_vec(items.into_iter().map(Value::string).collect(), 0);
    a.ty = crate::ast::VType::String;
    Value::array(a)
}

/// `Partition(number, start, stop, interval)`: the range that the number falls in, as `"10:19"`.
fn partition(v: &[Value]) -> Result<Value> {
    let whole = |i| need(v, i).and_then(Value::to_i32).map(i64::from);
    let (n, start, stop, interval) = (whole(0)?, whole(1)?, whole(2)?, whole(3)?);
    if start < 0 || stop <= start || interval < 1 {
        return Err(VbError::invalid_call());
    }
    let wide = (stop + 1).to_string().len().max((start - 1).to_string().len());
    let (from, to) = if n < start {
        (String::new(), (start - 1).to_string())
    } else if n > stop {
        ((stop + 1).to_string(), String::new())
    } else {
        let from = start + (n - start) / interval * interval;
        (from.to_string(), (from + interval - 1).min(stop).to_string())
    };
    Ok(Value::string(format!("{from:>wide$}:{to:>wide$}")))
}

fn format_fixed(v: &[Value], before: &str, after: &str) -> Result<Value> {
    let n = need(v, 0)?.to_f64()?;
    // -1 is the default of the system's settings, which are two decimals here.
    let digits = match int_or(v, 1, -1)? {
        -1 => 2,
        d => d.clamp(0, 15) as usize,
    };
    let units = match (int_or(v, 4, -2)?, int_or(v, 2, -2)?) {
        (0, 0) => "#",
        (0, _) => "0",
        (_, 0) => "#,###",
        _ => "#,##0",
    };
    let dot = if digits > 0 { "." } else { "" };
    let code = format!("{before}{units}{dot}{}{after}", "0".repeat(digits));
    // Amounts of money put a negative in brackets unless told otherwise.
    let brackets = int_or(v, 3, if before.is_empty() { 0 } else { -1 })? == -1;
    let code = if brackets { format!("{code};({code})") } else { code };
    crate::format::format(&Value::Double(n), &code).map(Value::string)
}

fn format_date_time(v: &[Value]) -> Result<Value> {
    let code = match int_or(v, 1, 0)? {
        0 => "general date",
        1 => "long date",
        2 => "short date",
        3 => "long time",
        4 => "short time",
        _ => return Err(VbError::invalid_call()),
    };
    crate::format::format(&Value::Date(moment(v, 0)?), code).map(Value::string)
}

/// `Mid(text, start, length) = with`: the text with that part written over.
pub(crate) fn replace_mid(v: &[Value], with: &str) -> Result<String> {
    let mut s: Vec<char> = text(v, 0)?.chars().collect();
    let start = need(v, 1)?.to_i32()?;
    let length = int_or(v, 2, i32::MAX)?;
    let at = usize::try_from(start).ok().and_then(|n| n.checked_sub(1)).filter(|n| *n < s.len()).ok_or_else(VbError::invalid_call)?;
    let length = usize::try_from(length).map_err(|_| VbError::invalid_call())?;
    for (slot, c) in s.iter_mut().skip(at).take(length).zip(with.chars()) {
        *slot = c;
    }
    Ok(s.into_iter().collect())
}

fn info(name: &str, v: &[Value], base: i32) -> Option<Result<Value>> {
    let first = || need(v, 0);
    let flag = |f: &dyn Fn(&Value) -> bool| first().map(|a| Value::Bool(f(a)));
    Some(match name {
        "isnumeric" => flag(&|a| match a {
            Value::Str(s) => crate::value::parse_number(s).is_some(),
            Value::Null | Value::Date(_) | Value::Error(_) | Value::Array(_) | Value::Object(_) | Value::Missing => false,
            _ => true,
        }),
        "isdate" => flag(&|a| match a {
            Value::Date(_) => true,
            Value::Str(s) => crate::lexer::parse_date_literal(s).is_some(),
            _ => false,
        }),
        "isempty" => flag(&|a| matches!(a, Value::Empty | Value::Missing)),
        "isnull" => flag(&|a| matches!(a, Value::Null)),
        "iserror" => flag(&|a| matches!(a, Value::Error(_))),
        "isarray" => flag(&|a| matches!(a, Value::Array(_))),
        "isobject" => flag(&|a| matches!(a, Value::Object(_))),
        "ismissing" => Ok(Value::Bool(matches!(v.first(), Some(Value::Missing) | None))),
        "typename" => first().map(|a| Value::string(a.type_name())),
        "vartype" => first().map(|a| Value::Int(a.var_type() as i16)),
        "array" => Ok(Value::array(VArray::from_vec(v.iter().cloned().map(crate::objects::fresh).collect(), base))),
        "lbound" => bound(v, true),
        "ubound" => bound(v, false),
        "iif" => iif(v),
        "choose" => choose(v),
        "switch" => switch(v),
        "rgb" => rgb(v),
        "cverr" => first().and_then(|a| a.to_i32()).map(Value::Error),
        _ => return None,
    })
}

fn bound(v: &[Value], lower: bool) -> Result<Value> {
    let Value::Array(a) = need(v, 0)? else { return Err(VbError::type_mismatch()) };
    let dim = int_or(v, 1, 1)?;
    let a = a.borrow();
    let idx = usize::try_from(dim - 1).map_err(|_| VbError::subscript())?;
    let b = a.bounds.get(idx).ok_or_else(VbError::subscript)?;
    Ok(Value::Long(if lower { b.0 } else { b.1 }))
}

fn iif(v: &[Value]) -> Result<Value> {
    let pick = if need(v, 0)?.to_bool()? { 1 } else { 2 };
    need(v, pick).cloned()
}

fn choose(v: &[Value]) -> Result<Value> {
    let n = need(v, 0)?.to_i32()?;
    match usize::try_from(n) {
        Ok(i) if i >= 1 => Ok(v.get(i).cloned().unwrap_or(Value::Null)),
        _ => Ok(Value::Null),
    }
}

/// `Switch(condition, value, …)`: the value after the first condition that holds.
fn switch(v: &[Value]) -> Result<Value> {
    if !v.len().is_multiple_of(2) {
        return Err(VbError::invalid_call());
    }
    for pair in v.chunks(2) {
        if let [condition, value] = pair
            && condition.to_bool()?
        {
            return Ok(value.clone());
        }
    }
    Ok(Value::Null)
}

fn rgb(v: &[Value]) -> Result<Value> {
    let c = |i| need(v, i).and_then(Value::to_i32).map(|n| n.clamp(0, 255));
    Ok(Value::Long(c(0)? | (c(1)? << 8) | (c(2)? << 16)))
}

fn dates(vm: &mut Vm<'_>, name: &str, v: &[Value]) -> Option<Result<Value>> {
    Some(match name {
        "now" => Ok(Value::Date(vm.host.now())),
        "date" => Ok(Value::Date(vm.host.now().floor())),
        "time" => {
            let now = vm.host.now();
            Ok(Value::Date(now - now.floor()))
        }
        "year" | "month" | "day" | "hour" | "minute" | "second" | "weekday" => date_part(name, v),
        "datepart" => text(v, 0).and_then(|unit| {
            let first = int_or(v, 2, 1)?;
            interval_part(&unit.to_lowercase(), moment(v, 1)?, if first == 0 { 1 } else { first.clamp(1, 7) }, int_or(v, 3, 1)?)
        }),
        "dateserial" => date_serial(v),
        "timeserial" => {
            let (h, m, s) = (num(v, 0), num(v, 1), num(v, 2));
            match (h, m, s) {
                (Ok(h), Ok(m), Ok(s)) => Ok(Value::Date(date::time_fraction(h, m, s).rem_euclid(1.0))),
                (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => Err(e),
            }
        }
        "datevalue" => {
            text(v, 0).and_then(|s| crate::lexer::parse_date_literal(&s).map(|n| Value::Date(n.floor())).ok_or_else(VbError::type_mismatch))
        }
        "timevalue" => {
            text(v, 0).and_then(|s| crate::lexer::parse_date_literal(&s).map(|n| Value::Date(n - n.floor())).ok_or_else(VbError::type_mismatch))
        }
        "dateadd" => date_add(v),
        "datediff" => date_diff(v),
        "monthname" => num(v, 0).and_then(|n| month_name(n as i32, opt(v, 1).is_some_and(|a| a.to_bool().unwrap_or(false)))),
        "weekdayname" => num(v, 0).and_then(|n| weekday_name(n as i32, opt(v, 1).is_some_and(|a| a.to_bool().unwrap_or(false)), int_or(v, 2, 1)?)),
        _ => return None,
    })
}

fn parts(serial: f64) -> Result<date::DateTime> {
    date::datetime_from_serial(DateSystem::D1900, serial).ok_or_else(VbError::invalid_call)
}

/// A moment given as a date, a number or the text of one.
fn moment(v: &[Value], i: usize) -> Result<f64> {
    match need(v, i)? {
        Value::Str(s) => crate::lexer::parse_date_literal(s).or_else(|| crate::value::parse_number(s)).ok_or_else(VbError::type_mismatch),
        other => other.to_f64(),
    }
}

/// A part of a date, which is an Integer.
fn short(n: i32) -> Value {
    i16::try_from(n).map_or(Value::Long(n), Value::Int)
}

/// `DatePart`: `first` is the first day of the week, `week` what the first week of a year is.
fn interval_part(unit: &str, serial: f64, first: i32, week: i32) -> Result<Value> {
    let p = parts(serial)?;
    Ok(short(match unit {
        "yyyy" => p.year,
        "q" => (p.month as i32 - 1) / 3 + 1,
        "m" => p.month as i32,
        "d" => p.day as i32,
        "h" => p.hour as i32,
        "n" => p.minute as i32,
        "s" => p.second as i32,
        "y" => (serial.floor() - new_year(p.year)?) as i32 + 1,
        "w" => (p.weekday as i32 + 7 - (first - 1)) % 7 + 1,
        "ww" => {
            let day = serial.floor();
            let mut start = first_week(p.year, first, week)?;
            if day < start {
                start = first_week(p.year - 1, first, week)?;
            } else if week == 2 && day >= first_week(p.year + 1, first, week)? {
                return Ok(Value::Int(1));
            }
            ((day - start) / 7.0).floor() as i32 + 1
        }
        _ => return Err(VbError::invalid_call()),
    }))
}

fn new_year(year: i32) -> Result<f64> {
    date::serial_from_ymd(DateSystem::D1900, i64::from(year), 1, 1).ok_or_else(VbError::invalid_call)
}

/// The day that week 1 of `year` starts on.
fn first_week(year: i32, first: i32, week: i32) -> Result<f64> {
    let jan1 = new_year(year)?;
    let into = (parts(jan1)?.weekday as i32 + 7 - (first - 1)) % 7;
    let start = jan1 - f64::from(into);
    // The week of 1 January counts whole, from four days of it, or only when all of it does.
    let counts = match week {
        2 => into <= 3,
        3 => into == 0,
        _ => true,
    };
    Ok(if counts { start } else { start + 7.0 })
}

fn date_part(name: &str, v: &[Value]) -> Result<Value> {
    if matches!(v.first(), Some(Value::Null)) {
        return Ok(Value::Null);
    }
    let p = parts(moment(v, 0)?)?;
    Ok(short(match name {
        "year" => p.year,
        "month" => p.month as i32,
        "day" => p.day as i32,
        "hour" => p.hour as i32,
        "minute" => p.minute as i32,
        "second" => p.second as i32,
        _ => {
            // Weekday(date, firstDayOfWeek): 1 = Sunday by default.
            let first = int_or(v, 1, 1)?.clamp(1, 7);
            let first = if first == 0 { 1 } else { first };
            ((p.weekday as i32 + 7 - (first - 1)) % 7) + 1
        }
    }))
}

fn date_serial(v: &[Value]) -> Result<Value> {
    let (y, m, d) = (need(v, 0)?.to_i64()?, need(v, 1)?.to_i64()?, need(v, 2)?.to_i64()?);
    // Two digits are a year from 1930 to 2029.
    let y = match y {
        0..=29 => y + 2000,
        30..=99 => y + 1900,
        _ => y,
    };
    date::serial_from_ymd(DateSystem::D1900, y, m, d).map(Value::Date).ok_or_else(VbError::invalid_call)
}

fn date_add(v: &[Value]) -> Result<Value> {
    let unit = text(v, 0)?.to_lowercase();
    let n = need(v, 1)?.to_f64()?.trunc();
    let serial = moment(v, 2)?;
    let out = match unit.as_str() {
        "d" | "y" | "w" => serial + n,
        "ww" => serial + 7.0 * n,
        "h" => serial + n / 24.0,
        "n" => serial + n / 1440.0,
        "s" => serial + n / 86_400.0,
        "m" | "q" | "yyyy" => {
            let months = match unit.as_str() {
                "q" => n * 3.0,
                "yyyy" => n * 12.0,
                _ => n,
            };
            let p = parts(serial)?;
            let target = i64::from(p.month) - 1 + months as i64;
            let (year, month) = (i64::from(p.year) + target.div_euclid(12), target.rem_euclid(12) + 1);
            let last = i64::from(date::days_in_month(year as i32, month as u32));
            let day = i64::from(p.day).min(last);
            let base = date::serial_from_ymd(DateSystem::D1900, year, month, day).ok_or_else(VbError::overflow)?;
            base + (serial - serial.floor())
        }
        _ => return Err(VbError::invalid_call()),
    };
    Ok(Value::Date(out))
}

fn date_diff(v: &[Value]) -> Result<Value> {
    let unit = text(v, 0)?.to_lowercase();
    let (a, b) = (moment(v, 1)?, moment(v, 2)?);
    // How many times a clock passes the hour, or the minute, between the two.
    let turns = |per_day: f64| ((b * 86_400.0).round() / (86_400.0 / per_day)).floor() - ((a * 86_400.0).round() / (86_400.0 / per_day)).floor();
    let n = match unit.as_str() {
        "d" | "y" => b.floor() - a.floor(),
        "w" => ((b.floor() - a.floor()) / 7.0).trunc(),
        "ww" => {
            let first = match int_or(v, 3, 1)? {
                0 => 1,
                d => d.clamp(1, 7),
            };
            let week = |serial: f64| parts(serial).map(|p| serial.floor() - f64::from((p.weekday as i32 + 7 - (first - 1)) % 7));
            (week(b)? - week(a)?) / 7.0
        }
        "h" => turns(24.0),
        "n" => turns(1440.0),
        "s" => ((b - a) * 86_400.0).round(),
        "m" | "q" | "yyyy" => {
            let (pa, pb) = (parts(a)?, parts(b)?);
            let months = f64::from((pb.year - pa.year) * 12 + pb.month as i32 - pa.month as i32);
            match unit.as_str() {
                "q" => f64::from((pb.year - pa.year) * 4 + (pb.month as i32 - 1) / 3 - (pa.month as i32 - 1) / 3),
                "yyyy" => f64::from(pb.year - pa.year),
                _ => months,
            }
        }
        _ => return Err(VbError::invalid_call()),
    };
    Ok(Value::Long(n as i32))
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn month_name(n: i32, short: bool) -> Result<Value> {
    let name = usize::try_from(n - 1).ok().and_then(|i| MONTHS.get(i)).ok_or_else(VbError::invalid_call)?;
    Ok(Value::str(if short { name.get(..3).unwrap_or(name) } else { name }))
}

fn weekday_name(n: i32, short: bool, first: i32) -> Result<Value> {
    let first = if first == 0 { 1 } else { first.clamp(1, 7) };
    let name =
        usize::try_from(n - 1).ok().filter(|i| *i < 7).and_then(|i| DAYS.get((i + first as usize - 1) % 7)).ok_or_else(VbError::invalid_call)?;
    Ok(Value::str(if short { name.get(..3).unwrap_or(name) } else { name }))
}
