// SPDX-License-Identifier: MIT OR Apache-2.0
//! `Scripting.FileSystemObject`: folders, files and text streams. The files follow the rules of the
//! macro's other files ([`super::files`]): a file it writes goes to disk whole, when it is closed.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use celdas_vba::{CallArg, Value, VbError, arg};

use super::files::{MAX_FILE_BYTES, allowed, environ, glob, norm, text_of};
use super::host::{ExcelHost, text_arg};
use super::objects::{X, XObj};
use super::tape::Tape;

type Result<T> = std::result::Result<T, VbError>;

/// Deepest folder tree a copy or a size goes into.
const MAX_TREE_DEPTH: usize = 128;
/// Most entries a copy or a size visits.
const MAX_TREE_ENTRIES: usize = 1_000_000;
/// Most text streams open at once.
const MAX_STREAMS: usize = 512;

fn no_file() -> VbError {
    VbError::new(53, "File not found")
}

fn no_path() -> VbError {
    VbError::new(76, "Path not found")
}

fn exists_already() -> VbError {
    VbError::new(58, "File already exists")
}

fn denied(e: &std::io::Error) -> VbError {
    match e.kind() {
        std::io::ErrorKind::NotFound => no_path(),
        std::io::ErrorKind::AlreadyExists => exists_already(),
        _ => VbError::new(70, format!("Permission denied: {e}")),
    }
}

fn separator() -> char {
    if cfg!(windows) { '\\' } else { '/' }
}

fn is_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

/// The path of an argument, where this macro may use files.
fn path_arg(args: &[CallArg], i: usize, names: &[&str]) -> Result<String> {
    let text = raw_path(args, i, names)?;
    allowed(&text).map_err(|e| VbError::new(70, e))?;
    if text.is_empty() {
        return Err(VbError::invalid_call());
    }
    Ok(norm(&text))
}

/// The text of a path argument, for the functions that only take it apart.
fn raw_path(args: &[CallArg], i: usize, names: &[&str]) -> Result<String> {
    names.iter().find_map(|n| arg(args, i, n)).ok_or_else(VbError::invalid_call)?.to_text()
}

fn flag(args: &[CallArg], i: usize, name: &str, default: bool) -> Result<bool> {
    Ok(arg(args, i, name).map(Value::to_bool).transpose()?.unwrap_or(default))
}

/// `path` without `.`, `..` or a trailing separator, from the current folder when it is relative.
pub(super) fn absolute(path: &str) -> String {
    let whole = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
    let mut out = PathBuf::new();
    for c in whole.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out.to_string_lossy().into_owned()
}

/// The last part of a path, as `GetFileName` gives it.
fn file_name(path: &str) -> &str {
    path.trim_end_matches(is_separator).rsplit(is_separator).next().unwrap_or("")
}

/// The name without its extension, and the extension.
fn split_extension(name: &str) -> (&str, &str) {
    name.rsplit_once('.').unwrap_or((name, ""))
}

fn parent(path: &str) -> &str {
    let t = path.trim_end_matches(is_separator);
    match t.rfind(is_separator) {
        // The root keeps its separator.
        Some(0) if t.len() > 1 => t.get(..1).unwrap_or(""),
        Some(i) => t.get(..i).unwrap_or(""),
        None => "",
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() || folder.ends_with(is_separator) { format!("{folder}{name}") } else { format!("{folder}{}{name}", separator()) }
}

fn is_file(path: &str) -> bool {
    Path::new(path).is_file()
}

fn is_dir(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// The names in a folder, files or folders, in alphabetical order.
fn entries(folder: &str, folders: bool) -> Result<Vec<String>> {
    allowed(folder).map_err(|e| VbError::new(70, e))?;
    let mut out: Vec<String> = std::fs::read_dir(folder)
        .map_err(|e| denied(&e))?
        .filter_map(std::result::Result::ok)
        .filter(|e| if folders { e.path().is_dir() } else { e.path().is_file() })
        .filter_map(|e| e.file_name().into_string().ok())
        .take(MAX_TREE_ENTRIES)
        .collect();
    out.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    Ok(out)
}

/// What a path with `*` or `?` in its last part names; a plain path names itself.
fn matching(path: &str, folders: bool) -> Result<Vec<String>> {
    let name = file_name(path);
    if !name.contains(['*', '?']) {
        let there = if folders { is_dir(path) } else { is_file(path) };
        return if there { Ok(vec![path.to_string()]) } else { Err(if folders { no_path() } else { no_file() }) };
    }
    let folder = parent(path);
    let folder = if folder.is_empty() { "." } else { folder };
    let pattern: Vec<char> = name.chars().collect();
    let found: Vec<String> =
        entries(folder, folders)?.into_iter().filter(|n| glob(&pattern, &n.chars().collect::<Vec<_>>())).map(|n| join(folder, &n)).collect();
    if found.is_empty() { Err(if folders { no_path() } else { no_file() }) } else { Ok(found) }
}

/// A folder no macro deletes or moves: the root, the user's home and what holds it.
pub(super) fn is_vital(path: &str) -> bool {
    let real = |p: &str| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(absolute(p)));
    let target = real(path);
    if target.parent().is_none() {
        return true;
    }
    let home = environ(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    !home.is_empty() && real(&home).starts_with(&target)
}

pub(super) fn delete_folder(path: &str) -> Result<()> {
    if is_vital(path) {
        return Err(VbError::new(70, format!("Permission denied: a macro can't delete or move '{path}'")));
    }
    // A link goes, never what it points to.
    let link = std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink());
    if link { std::fs::remove_file(path) } else { std::fs::remove_dir_all(path) }.map_err(|e| denied(&e))
}

pub(super) fn delete_file(path: &str, force: bool) -> Result<()> {
    if !force && std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(VbError::new(70, "Permission denied"));
    }
    std::fs::remove_file(path).map_err(|e| denied(&e))
}

pub(super) fn copy_file(from: &str, to: &str, overwrite: bool) -> Result<()> {
    if !is_file(from) {
        return Err(no_file());
    }
    if is_dir(to) {
        return Err(VbError::new(70, "Permission denied"));
    }
    if Path::new(to).exists() {
        if !overwrite {
            return Err(exists_already());
        }
        // Copying a file over itself would empty it.
        if matches!((std::fs::canonicalize(from), std::fs::canonicalize(to)), (Ok(a), Ok(b)) if a == b) {
            return Err(VbError::new(70, "Permission denied"));
        }
    }
    std::fs::copy(from, to).map(|_| ()).map_err(|e| denied(&e))
}

/// Copies what is in `from` into `to`, which is made when it isn't there.
fn copy_tree(from: &Path, to: &Path, overwrite: bool, depth: usize, left: &mut usize) -> Result<()> {
    if depth > MAX_TREE_DEPTH {
        return Err(VbError::new(76, "Path not found: the folders are nested too deep"));
    }
    if !to.is_dir() {
        std::fs::create_dir(to).map_err(|e| denied(&e))?;
    }
    for e in std::fs::read_dir(from).map_err(|e| denied(&e))? {
        let e = e.map_err(|e| denied(&e))?;
        *left = left.checked_sub(1).ok_or_else(|| VbError::new(7, "Out of memory"))?;
        let kind = e.file_type().map_err(|e| denied(&e))?;
        let target = to.join(e.file_name());
        if kind.is_dir() {
            copy_tree(&e.path(), &target, overwrite, depth + 1, left)?;
        } else {
            copy_file(&e.path().to_string_lossy(), &target.to_string_lossy(), overwrite)?;
        }
    }
    Ok(())
}

fn copy_folder(from: &str, to: &str, overwrite: bool) -> Result<()> {
    if Path::new(&absolute(to)).starts_with(absolute(from)) {
        return Err(VbError::new(70, "Permission denied: a folder can't be copied into itself"));
    }
    copy_tree(Path::new(from), Path::new(to), overwrite, 0, &mut MAX_TREE_ENTRIES.clone())
}

pub(super) fn move_to(from: &str, to: &str, folder: bool) -> Result<()> {
    if folder && is_vital(from) {
        return Err(VbError::new(70, format!("Permission denied: a macro can't delete or move '{from}'")));
    }
    if Path::new(to).exists() {
        return Err(exists_already());
    }
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another disk: copied, then deleted.
    if folder {
        copy_folder(from, to, false)?;
        delete_folder(from)
    } else {
        copy_file(from, to, false)?;
        delete_file(from, true)
    }
}

/// The size of everything in a folder; links count for nothing.
fn tree_size(folder: &Path, depth: usize, left: &mut usize) -> u64 {
    if depth > MAX_TREE_DEPTH {
        return 0;
    }
    let Ok(list) = std::fs::read_dir(folder) else { return 0 };
    let mut n = 0u64;
    for e in list.filter_map(std::result::Result::ok) {
        let Some(rest) = left.checked_sub(1) else { break };
        *left = rest;
        n = n.saturating_add(match e.file_type() {
            Ok(t) if t.is_dir() => tree_size(&e.path(), depth + 1, left),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        });
    }
    n
}

pub(super) fn size_value(n: u64) -> Value {
    i32::try_from(n).map_or(Value::Double(n as f64), Value::Long)
}

pub(super) fn date_value(t: std::io::Result<std::time::SystemTime>) -> Result<Value> {
    let ms = match t.map_err(|e| denied(&e))?.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as f64,
        Err(before) => -(before.duration().as_millis() as f64),
    };
    // VBA dates hold whole seconds.
    Ok(Value::Date(celdas_core::date::local_serial_from_unix_ms((ms / 1000.0).floor() * 1000.0)))
}

/// What the system says of a file or a folder.
pub(super) fn meta(path: &str) -> Result<std::fs::Metadata> {
    std::fs::metadata(path).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { no_file() } else { denied(&e) })
}

/// `GetFile(...).Attributes`: read-only, hidden, folder.
pub(super) fn attributes(path: &str, m: &std::fs::Metadata) -> i32 {
    i32::from(m.permissions().readonly()) | if file_name(path).starts_with('.') { 2 } else { 0 } | if m.is_dir() { 16 } else { 32 }
}

// ---- text streams

/// A `TextStream`: a file being read, or the text of one to write when it closes.
struct Stream {
    path: String,
    text: Vec<char>,
    at: usize,
    /// The file's size so far, when it is being written.
    writing: Option<usize>,
    utf16: bool,
}

/// The text streams a macro has open.
#[derive(Default)]
pub struct Streams {
    open: BTreeMap<u32, Stream>,
    /// The number of the last one opened.
    pub(super) next: u32,
}

/// The text of a file and whether it is UTF-16: its byte order mark says so, or `Format` does.
fn decode(bytes: &[u8], utf16: bool) -> (String, bool) {
    let wide = |b: &[u8], big: bool| {
        let units: Vec<u16> = b.as_chunks::<2>().0.iter().map(|p| if big { u16::from_be_bytes(*p) } else { u16::from_le_bytes(*p) }).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => (wide(rest, false), true),
        [0xFE, 0xFF, rest @ ..] => (wide(rest, true), true),
        [0xEF, 0xBB, 0xBF, rest @ ..] => (text_of(rest), false),
        b if utf16 => (wide(b, false), true),
        b => (text_of(b), false),
    }
}

impl Stream {
    fn encoded(&self) -> Vec<u8> {
        if self.utf16 {
            let text: String = self.text.iter().collect();
            return [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        }
        self.text.iter().collect::<String>().into_bytes()
    }

    fn write(&mut self, text: &str) -> Result<()> {
        let Some(size) = self.writing.as_mut() else { return Err(VbError::new(54, "Bad file mode")) };
        *size = size.saturating_add(text.len());
        if *size > MAX_FILE_BYTES {
            return Err(VbError::new(61, "Disk full"));
        }
        self.text.extend(text.chars());
        self.at = self.text.len();
        Ok(())
    }

    /// The characters up to the end of the line, and past its break.
    fn line(&mut self) -> String {
        let rest = self.text.get(self.at..).unwrap_or(&[]);
        let end = rest.iter().position(|c| *c == '\n').unwrap_or(rest.len());
        let line = rest.get(..end).unwrap_or(&[]);
        let line: String = line.strip_suffix(&['\r']).unwrap_or(line).iter().collect();
        self.at = (self.at + end + 1).min(self.text.len());
        line
    }

    fn take(&mut self, n: usize) -> String {
        let end = self.at.saturating_add(n).min(self.text.len());
        let out = self.text.get(self.at..end).unwrap_or(&[]).iter().collect();
        self.at = end;
        out
    }

    fn at_end(&self) -> bool {
        self.at >= self.text.len()
    }
}

impl ExcelHost<'_> {
    /// Closes every text stream, writing the files.
    pub(super) fn close_streams(&mut self) -> Result<()> {
        let open: Vec<u32> = self.streams.open.keys().copied().collect();
        let mut first = Ok(());
        for id in open {
            let r = self.close_stream(id);
            first = first.and(r);
        }
        first
    }

    fn close_stream(&mut self, id: u32) -> Result<()> {
        let Some(s) = self.streams.open.remove(&id) else { return Ok(()) };
        if s.writing.is_some() {
            self.tape.write_file(&s.path, &s.encoded()).map_err(|e| VbError::new(70, e))?;
            self.written.push(s.path);
        }
        Ok(())
    }

    /// Opens a text stream: mode 1 reads, 2 writes, 8 appends.
    fn open_stream(&mut self, path: &str, mode: i32, create: bool, utf16: bool) -> Result<Value> {
        if self.streams.open.len() >= MAX_STREAMS {
            return Err(VbError::new(67, "Too many files"));
        }
        let there = self.tape.fact("is file", || is_file(path));
        if !there && (mode == 1 || !create) {
            return Err(no_file());
        }
        let tape = &mut self.tape;
        let read = |tape: &mut Tape| -> Result<(String, bool)> {
            let bytes = tape.read_file(path).map_err(|e| VbError::new(70, e))?;
            Ok(decode(&bytes, utf16))
        };
        let stream = match mode {
            1 => {
                let (text, utf16) = read(tape)?;
                Stream { path: path.into(), text: text.chars().collect(), at: 0, writing: None, utf16 }
            }
            2 | 8 => {
                let (text, utf16) = if mode == 8 && there { read(tape)? } else { (String::new(), utf16) };
                if text.is_empty() {
                    // A write that can't land fails here, not when the macro ends.
                    tape.write_file(path, b"")
                        .map_err(|_| if is_dir(parent(&absolute(path))) { VbError::new(70, "Permission denied") } else { no_path() })?;
                }
                let text: Vec<char> = text.chars().collect();
                Stream { path: path.into(), at: text.len(), writing: Some(text.len()), text, utf16 }
            }
            _ => return Err(VbError::invalid_call()),
        };
        self.streams.next = self.streams.next.checked_add(1).ok_or_else(|| VbError::new(67, "Too many files"))?;
        self.streams.open.insert(self.streams.next, stream);
        Ok(X::value(XObj::TextStream(self.streams.next)))
    }

    pub(super) fn stream_member(&mut self, id: u32, name: &str, args: &[CallArg]) -> Result<Value> {
        if name == "close" {
            return self.close_stream(id).map(|()| Value::Empty);
        }
        let s = self.streams.open.get_mut(&id).ok_or_else(|| VbError::new(91, "The text stream is closed"))?;
        let count = |n: &str| -> Result<usize> {
            let n = arg(args, 0, n).ok_or_else(VbError::invalid_call)?.to_i32()?;
            usize::try_from(n).map_err(|_| VbError::invalid_call())
        };
        let done = Ok(Value::Empty);
        match name {
            "write" => {
                s.write(&text_arg(args, 0, "text")?.ok_or_else(VbError::invalid_call)?)?;
                done
            }
            "writeline" => {
                s.write(&(text_arg(args, 0, "text")?.unwrap_or_default() + "\r\n"))?;
                done
            }
            "writeblanklines" => {
                let n = count("lines")?;
                if n > MAX_FILE_BYTES / 2 {
                    return Err(VbError::new(61, "Disk full"));
                }
                s.write(&"\r\n".repeat(n))?;
                done
            }
            "line" => Ok(size_value(s.text.iter().take(s.at).filter(|c| **c == '\n').count() as u64 + 1)),
            "column" => Ok(size_value(s.text.iter().take(s.at).rev().take_while(|c| **c != '\n').count() as u64 + 1)),
            "readline" | "readall" | "read" | "skipline" | "skip" | "atendofstream" | "atendofline" if s.writing.is_some() => {
                if name == "atendofstream" { Ok(Value::Bool(true)) } else { Err(VbError::new(54, "Bad file mode")) }
            }
            "atendofstream" => Ok(Value::Bool(s.at_end())),
            "atendofline" => Ok(Value::Bool(matches!(s.text.get(s.at), None | Some('\r' | '\n')))),
            "readline" | "readall" | "read" | "skipline" | "skip" if s.at_end() => Err(VbError::new(62, "Input past end of file")),
            "readline" => Ok(Value::string(s.line())),
            "skipline" => {
                s.line();
                done
            }
            "readall" => Ok(Value::string(s.take(usize::MAX))),
            "read" => {
                let n = count("characters")?;
                Ok(Value::string(s.take(n)))
            }
            "skip" => {
                let n = count("characters")?;
                s.take(n);
                done
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    // ---- the object itself

    pub(super) fn fso_member(&mut self, name: &str, args: &[CallArg]) -> Result<Value> {
        let text = |s: &str| Ok(Value::str(s));
        let done = Ok(Value::Empty);
        match name {
            // Taking a path apart doesn't touch the disk.
            "getfilename" => text(file_name(&raw_path(args, 0, &["path", "pathspec"])?)),
            "getbasename" => text(split_extension(file_name(&raw_path(args, 0, &["path"])?)).0),
            "getextensionname" => text(split_extension(file_name(&raw_path(args, 0, &["path"])?)).1),
            "getparentfoldername" => text(parent(&raw_path(args, 0, &["path"])?)),
            "getdrivename" => {
                let p = raw_path(args, 0, &["path"])?;
                text(p.get(..2).filter(|d| d.ends_with(':')).unwrap_or(""))
            }
            "getabsolutepathname" => Ok(Value::string(absolute(&norm(&raw_path(args, 0, &["pathspec", "path"])?)))),
            "buildpath" => {
                let (folder, last) = (raw_path(args, 0, &["path"])?, raw_path(args, 1, &["name"])?);
                Ok(Value::string(join(&folder, last.trim_start_matches(is_separator))))
            }
            "gettempname" => {
                let bits = celdas_core::date::unix_now_ms().unwrap_or(0.0).to_bits() ^ u64::from(self.streams.next).rotate_left(17);
                self.streams.next = self.streams.next.wrapping_add(1);
                Ok(Value::string(format!("rad{:05X}.tmp", (bits.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 44) & 0xF_FFFF)))
            }
            "getspecialfolder" => match arg(args, 0, "folderspec").map(Value::to_i32).transpose()? {
                Some(2) => Ok(X::value(XObj::Folder(std::env::temp_dir().to_string_lossy().trim_end_matches(is_separator).into()))),
                Some(0 | 1) => Err(VbError::new(70, "Permission denied: a macro doesn't reach the system's folders")),
                _ => Err(VbError::invalid_call()),
            },
            "fileexists" => Ok(Value::Bool(is_file(&path_arg(args, 0, &["filespec"])?))),
            "folderexists" => Ok(Value::Bool(is_dir(&path_arg(args, 0, &["folderspec"])?))),
            "getfile" => {
                let p = absolute(&path_arg(args, 0, &["filepath", "filespec"])?);
                if is_file(&p) { Ok(X::value(XObj::File(p.into()))) } else { Err(no_file()) }
            }
            "getfolder" => {
                let p = absolute(&path_arg(args, 0, &["folderpath", "folderspec"])?);
                if is_dir(&p) { Ok(X::value(XObj::Folder(p.into()))) } else { Err(no_path()) }
            }
            "createfolder" => {
                let p = path_arg(args, 0, &["path", "foldername"])?;
                std::fs::create_dir(&p).map_err(|e| denied(&e))?;
                Ok(X::value(XObj::Folder(absolute(&p).into())))
            }
            "createtextfile" => {
                let p = path_arg(args, 0, &["filename"])?;
                if !flag(args, 1, "overwrite", true)? && self.tape.fact("exists", || Path::new(&p).exists()) {
                    return Err(exists_already());
                }
                self.open_stream(&p, 2, true, flag(args, 2, "unicode", false)?)
            }
            "opentextfile" => {
                let p = path_arg(args, 0, &["filename"])?;
                let mode = arg(args, 1, "iomode").map(Value::to_i32).transpose()?.unwrap_or(1);
                let create = flag(args, 2, "create", false)?;
                let format = arg(args, 3, "format").map(Value::to_i32).transpose()?.unwrap_or(0);
                self.open_stream(&p, mode, create, format == -1)
            }
            "deletefile" => {
                let force = flag(args, 1, "force", false)?;
                matching(&path_arg(args, 0, &["filespec"])?, false)?.iter().try_for_each(|p| delete_file(p, force))?;
                done
            }
            "deletefolder" => {
                matching(path_arg(args, 0, &["folderspec"])?.trim_end_matches(is_separator), true)?.iter().try_for_each(|p| delete_folder(p))?;
                done
            }
            "copyfile" | "movefile" | "copyfolder" | "movefolder" => {
                let folder = name.ends_with("folder");
                let from = path_arg(args, 0, &["source"])?;
                let to = path_arg(args, 1, &["destination"])?;
                let overwrite = flag(args, 2, "overwritefiles", true)? && flag(args, 2, "overwrite", true)?;
                let list = matching(if folder { from.trim_end_matches(is_separator) } else { &from }, folder)?;
                // A destination that ends in a separator, or that takes several, is a folder.
                let into = to.ends_with(is_separator) || file_name(&from).contains(['*', '?']);
                if into && !is_dir(&to) {
                    return Err(no_path());
                }
                for p in &list {
                    let target = if into { join(&to, file_name(p)) } else { to.clone() };
                    transfer(p, &target, folder, name.starts_with("move"), overwrite)?;
                }
                done
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    /// A member of a `File` or a `Folder`.
    pub(super) fn entry_member(&mut self, path: &Rc<str>, folder: bool, name: &str, args: &[CallArg], assign: Option<Value>) -> Result<Value> {
        allowed(path).map_err(|e| VbError::new(70, e))?;
        let object = |p: String| X::value(if folder { XObj::Folder(p.into()) } else { XObj::File(p.into()) });
        if let Some(v) = assign {
            // Renaming: the object goes on naming what it named, as its path is text here.
            if name != "name" {
                return Err(VbError::new(438, "Object doesn't support this property or method"));
            }
            let to = v.to_text()?;
            if to.is_empty() || to.contains(is_separator) {
                return Err(VbError::invalid_call());
            }
            move_to(path, &join(parent(path), &to), folder)?;
            return Ok(Value::Empty);
        }
        let meta = || std::fs::metadata(&**path).map_err(|_| if folder { no_path() } else { no_file() });
        match name {
            "" | "path" | "shortpath" => Ok(Value::str(path)),
            "name" | "shortname" => Ok(Value::str(file_name(path))),
            "parentfolder" => Ok(match parent(path) {
                "" => Value::nothing(),
                p => X::value(XObj::Folder(p.into())),
            }),
            "size" if folder => {
                meta()?;
                Ok(size_value(tree_size(Path::new(&**path), 0, &mut MAX_TREE_ENTRIES.clone())))
            }
            "size" => Ok(size_value(meta()?.len())),
            "datelastmodified" => date_value(meta()?.modified()),
            "datelastaccessed" => date_value(meta()?.accessed()),
            // Not every file system keeps when a file was made.
            "datecreated" => {
                let m = meta()?;
                date_value(m.created().or_else(|_| m.modified()))
            }
            "attributes" => Ok(Value::Long(attributes(path, &meta()?))),
            "type" if folder => Ok(Value::str("File folder")),
            "type" => Ok(Value::string(match split_extension(file_name(path)).1 {
                "" => "File".into(),
                ext => format!("{} File", ext.to_uppercase()),
            })),
            "isrootfolder" if folder => Ok(Value::Bool(parent(path).is_empty())),
            "files" if folder => Ok(X::value(XObj::Entries(path.clone(), false))),
            "subfolders" if folder => Ok(X::value(XObj::Entries(path.clone(), true))),
            "createtextfile" if folder => {
                let p = join(path, &path_arg(args, 0, &["filename"])?);
                if !flag(args, 1, "overwrite", true)? && self.tape.fact("exists", || Path::new(&p).exists()) {
                    return Err(exists_already());
                }
                self.open_stream(&p, 2, true, flag(args, 2, "unicode", false)?)
            }
            "openastextstream" if !folder => {
                let mode = arg(args, 0, "iomode").map(Value::to_i32).transpose()?.unwrap_or(1);
                let format = arg(args, 1, "format").map(Value::to_i32).transpose()?.unwrap_or(0);
                self.open_stream(path, mode, false, format == -1)
            }
            "delete" => {
                if folder {
                    delete_folder(path)?;
                } else {
                    delete_file(path, flag(args, 0, "force", false)?)?;
                }
                Ok(Value::Empty)
            }
            "copy" | "move" => {
                let to = path_arg(args, 0, &["destination"])?;
                let target = if to.ends_with(is_separator) { join(&to, file_name(path)) } else { to };
                transfer(path, &target, folder, name == "move", flag(args, 1, "overwritefiles", true)?)?;
                Ok(if name == "move" { object(absolute(&target)) } else { Value::Empty })
            }
            _ => Err(VbError::no_member(name)),
        }
    }

    /// A member of a `Files` or a `Folders` collection.
    pub(super) fn entries_member(&mut self, folder: &Rc<str>, folders: bool, name: &str, args: &[CallArg]) -> Result<Value> {
        match name {
            "count" => Ok(size_value(entries(folder, folders)?.len() as u64)),
            "" | "item" => {
                let wanted = text_arg(args, 0, "key")?.ok_or_else(VbError::invalid_call)?;
                let found = entries(folder, folders)?.into_iter().find(|n| n.eq_ignore_ascii_case(&wanted));
                found.map(|n| entry(folder, &n, folders)).ok_or_else(if folders { no_path } else { no_file })
            }
            "add" if folders => {
                let p = join(folder, &path_arg(args, 0, &["name"])?);
                std::fs::create_dir(&p).map_err(|e| denied(&e))?;
                Ok(X::value(XObj::Folder(p.into())))
            }
            _ => Err(VbError::no_member(name)),
        }
    }
}

fn entry(folder: &str, name: &str, folders: bool) -> Value {
    let p: Rc<str> = join(folder, name).into();
    X::value(if folders { XObj::Folder(p) } else { XObj::File(p) })
}

/// What `For Each` visits in `Files` or `SubFolders`.
pub(super) fn entry_list(folder: &str, folders: bool) -> Result<Vec<Value>> {
    Ok(entries(folder, folders)?.iter().map(|n| entry(folder, n, folders)).collect())
}

fn transfer(from: &str, to: &str, folder: bool, moves: bool, overwrite: bool) -> Result<()> {
    match (moves, folder) {
        (true, _) => move_to(from, to, folder),
        (false, true) => copy_folder(from, to, overwrite),
        (false, false) => copy_file(from, to, overwrite),
    }
}
