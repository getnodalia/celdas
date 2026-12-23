//! A VBA interpreter: the language and its own library, with the application's object model left to
//! a [`Host`].
//!
//! [`Project`] holds the modules of a workbook's `vbaProject.bin`; a [`Vm`] runs one of its
//! procedures against a host. Nothing here touches files, windows or the clock except through the
//! host, so the crate builds for the web.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod ast;
mod builtins;
mod calls;
pub mod debug;
mod errors;
mod files;
mod finance;
mod format;
pub mod forms;
pub mod host;
pub mod ide;
mod interp;
mod lexer;
mod memory;
mod native;
mod objects;
mod ops;
mod parser;
pub mod project;
mod regexp;
mod regexp_objects;
mod rewrite;
pub mod value;

pub use host::{CallArg, Disk, EventCall, HOLD_SIGNAL, Host, NoHost, arg};
pub use interp::{DEFAULT_MAX_STEPS, ErrorSite, Vm};
pub use lexer::parse_date_literal;
pub use memory::Memory;
pub use project::{ModuleKind, ProcInfo, Project, SourceModule};
pub use rewrite::rewrite_bin;
pub use value::{HostObject, Obj, VArray, Value, VbError};
