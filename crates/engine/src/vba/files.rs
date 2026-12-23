//! What a macro does with the disk: the files it opens (`celdas_vba` keeps them in memory while
//! they are open), `Dir`, `Kill`, `Name`, `FileCopy`, folders and attributes. Each is done once,
//! however many times the run starts again ([`super::tape`]), and only where macros may use files.

use std::collections::VecDeque;
use std::path::Path;

use celdas_vba::host::Disk;
use celdas_vba::{Value, VbError};

use super::fso;
use super::tape::Tape;

type Result<T> = std::result::Result<T, VbError>;

/// The path as the platform spells it: a macro written on Windows uses backslashes.
pub(super) fn norm(path: &str) -> String {
    if cfg!(windows) { path.to_string() } else { path.replace('\\', "/") }
}

/// Refuses `path` where no command may touch the file system, as reading and writing files do.
pub(super) fn allowed(path: &str) -> std::result::Result<(), String> {
    crate::io::script_sandbox_check(path).map_err(|e| e.to_string())
}

#[derive(Default)]
pub struct Files {
    listing: VecDeque<String>,
    /// The folder `ChDir` went to; the application's own when it is empty.
    folder: String,
}

/// How many bytes one file a macro writes may hold.
pub(super) const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;

pub(super) fn text_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        // Files an older macro wrote in the Windows code page: every byte is a character.
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

/// Why a file can't be read or written.
fn refused(path: &str, reading: bool, why: &str) -> VbError {
    let there = Path::new(path).exists();
    if reading && !there && in_a_folder(path) {
        VbError::new(53, format!("File not found: {path}"))
    } else if !there && !in_a_folder(path) {
        VbError::new(76, format!("Path not found: {path}"))
    } else {
        VbError::new(75, format!("Path/File access error: {why}"))
    }
}

fn in_a_folder(path: &str) -> bool {
    match Path::new(path).parent() {
        Some(p) if !p.as_os_str().is_empty() => p.is_dir(),
        _ => true,
    }
}

impl Files {
    /// `path` as the platform spells it, from the folder `ChDir` went to.
    pub(super) fn place(&self, path: &str) -> String {
        let path = norm(path);
        if self.folder.is_empty() || path.is_empty() || Path::new(&path).is_absolute() {
            return path;
        }
        Path::new(&self.folder).join(path).to_string_lossy().into_owned()
    }

    pub fn read(&mut self, tape: &mut Tape, path: &str) -> Result<Vec<u8>> {
        let path = self.place(path);
        allowed(&path).map_err(|e| VbError::new(70, e))?;
        match tape.read_file(&path) {
            Ok(b) => Ok(b.to_vec()),
            Err(e) => Err(tape.fact("unread", || refused(&path, true, &e))),
        }
    }

    pub fn write(&mut self, tape: &mut Tape, path: &str, bytes: &[u8]) -> Result<String> {
        let path = self.place(path);
        allowed(&path).map_err(|e| VbError::new(70, e))?;
        match tape.write_file(&path, bytes) {
            Ok(()) => Ok(path),
            Err(e) => Err(tape.fact("unwritten", || refused(&path, false, &e))),
        }
    }

    /// `Dir(pattern, attributes)`: the first match, or with no pattern the next one.
    pub fn dir(&mut self, tape: &mut Tape, pattern: &str, attributes: i32) -> Result<String> {
        if pattern.is_empty() {
            return Ok(self.listing.pop_front().unwrap_or_default());
        }
        let pattern = self.place(pattern);
        allowed(&pattern).map_err(|e| VbError::new(70, e))?;
        self.listing = tape.fact("dir", || list(&pattern, attributes & 16 != 0)).into();
        Ok(self.listing.pop_front().unwrap_or_default())
    }

    pub fn disk(&mut self, tape: &mut Tape, what: Disk<'_>) -> Result<Value> {
        let at = |path: &str| {
            let path = self.place(path);
            allowed(&path).map_err(|e| VbError::new(70, e))?;
            if path.is_empty() { Err(VbError::new(75, "Path/File access error")) } else { Ok(path) }
        };
        let done = |r: Result<()>| r.map(|()| Value::Empty);
        match what {
            Disk::Delete(p) => {
                let p = at(p)?;
                tape.fact("kill", || done(kill(&p)))
            }
            Disk::Copy(from, to) => {
                let (from, to) = (at(from)?, at(to)?);
                tape.fact("copy", || done(fso::copy_file(&from, &to, true)))
            }
            Disk::Rename(from, to) => {
                let (from, to) = (at(from)?, at(to)?);
                tape.fact("rename", || done(rename(&from, &to)))
            }
            Disk::Length(p) => {
                let p = at(p)?;
                tape.fact("length", || {
                    if Path::new(&p).is_file() { fso::meta(&p).map(|m| fso::size_value(m.len())) } else { Err(VbError::new(53, "File not found")) }
                })
            }
            Disk::Changed(p) => {
                let p = at(p)?;
                tape.fact("changed", || fso::meta(&p).and_then(|m| fso::date_value(m.modified())))
            }
            Disk::Attributes(p) => {
                let p = at(p)?;
                tape.fact("attributes", || fso::meta(&p).map(|m| Value::Long(fso::attributes(p.trim_end_matches(['/', '\\']), &m))))
            }
            Disk::SetAttributes(p, to) => {
                let p = at(p)?;
                tape.fact("set attributes", || done(set_attributes(&p, to)))
            }
            Disk::MakeFolder(p) => {
                let p = at(p)?;
                tape.fact("mkdir", || done(make_dir(&p)))
            }
            Disk::RemoveFolder(p) => {
                let p = at(p)?;
                tape.fact("rmdir", || done(remove_dir(&p)))
            }
            Disk::Folder => Ok(Value::string(if self.folder.is_empty() { tape.fact("folder", current_folder) } else { self.folder.clone() })),
            Disk::GoTo(p) => {
                let p = at(p)?;
                let whole = tape.fact("chdir", || Path::new(&p).is_dir().then(|| fso::absolute(&p)));
                self.folder = whole.ok_or_else(|| VbError::new(76, "Path not found"))?;
                Ok(Value::Empty)
            }
        }
    }
}

fn current_folder() -> String {
    std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn kill(path: &str) -> Result<()> {
    let folder = path.rfind(['/', '\\']).and_then(|i| path.get(..=i)).unwrap_or("");
    let names = list(path, false);
    if names.is_empty() {
        return Err(VbError::new(53, format!("File not found: {path}")));
    }
    names.iter().try_for_each(|n| fso::delete_file(&format!("{folder}{n}"), false))
}

/// `Name from As to`, which moves the file when the folder is another.
fn rename(from: &str, to: &str) -> Result<()> {
    let source = Path::new(from);
    if !source.exists() {
        return Err(VbError::new(53, format!("File not found: {from}")));
    }
    fso::move_to(from, to, source.is_dir())
}

fn remove_dir(path: &str) -> Result<()> {
    if !Path::new(path).is_dir() {
        return Err(VbError::new(76, format!("Path not found: {path}")));
    }
    if fso::is_vital(path) {
        return Err(VbError::new(70, format!("Permission denied: a macro can't delete or move '{path}'")));
    }
    std::fs::remove_dir(path).map_err(|e| VbError::new(75, format!("Path/File access error: {e}")))
}

/// Read-only, on or off; the others are the system's.
fn set_attributes(path: &str, to: i32) -> Result<()> {
    let mut may = fso::meta(path)?.permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        may.set_mode(if to & 1 != 0 { may.mode() & !0o222 } else { may.mode() | 0o200 });
    }
    #[cfg(not(unix))]
    may.set_readonly(to & 1 != 0);
    std::fs::set_permissions(path, may).map_err(|e| VbError::new(75, format!("Path/File access error: {e}")))
}

/// Whether `name` matches `pattern`, where `*` is any run of characters and `?` any one; case does not matter.
pub(super) fn glob(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|i| glob(rest, name.get(i..).unwrap_or(&[]))),
        Some((p, rest)) => name.split_first().is_some_and(|(n, tail)| (*p == '?' || p.to_lowercase().eq(n.to_lowercase())) && glob(rest, tail)),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn list(pattern: &str, directories: bool) -> Vec<String> {
    let (dir, file) = pattern.rsplit_once(['/', '\\']).map_or((".", pattern), |(d, f)| (if d.is_empty() { "/" } else { d }, f));
    if file.is_empty() {
        return if directories && std::path::Path::new(dir).is_dir() { vec![".".into()] } else { Vec::new() };
    }
    let pat: Vec<char> = file.chars().collect();
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file() || (directories && t.is_dir())))
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| glob(&pat, &n.chars().collect::<Vec<_>>()))
                .collect()
        })
        .unwrap_or_default();
    names.sort_unstable();
    names
}

#[cfg(target_arch = "wasm32")]
fn list(_pattern: &str, _directories: bool) -> Vec<String> {
    Vec::new()
}

fn make_dir(path: &str) -> Result<()> {
    // `MkDir` needs the parent to exist and refuses a folder that is there already.
    std::fs::create_dir(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => VbError::new(75, "Path/File access error: the folder already exists"),
        _ => VbError::new(76, format!("Path not found: {path}")),
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub fn environ(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
pub fn environ(_name: &str) -> String {
    String::new()
}

/// The user's Desktop folder (`WScript.Shell.SpecialFolders("Desktop")`), or the home folder when there is none.
pub fn desktop() -> String {
    let home = if cfg!(windows) { environ("USERPROFILE") } else { environ("HOME") };
    if home.is_empty() {
        return String::new();
    }
    let desktop = format!("{home}{}Desktop", if cfg!(windows) { '\\' } else { '/' });
    #[cfg(not(target_arch = "wasm32"))]
    if !std::path::Path::new(&desktop).is_dir() {
        return home;
    }
    desktop
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_like_dir() {
        let g = |p: &str, n: &str| glob(&p.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>());
        assert!(g("*.txt", "Datos.TXT"));
        assert!(g("Rebanada_??.xlsx", "Rebanada_01.xlsx"));
        assert!(!g("*.txt", "a.xlsx"));
        assert!(g("*", "anything"));
    }
}
