// SPDX-License-Identifier: MIT OR Apache-2.0
//! Which regional formats are in force: for display, and for reading typed input.

use std::cell::Cell;
use std::sync::{PoisonError, RwLock};

pub use nodalia_region::{DateOrder, Grouping, Region, all, default_region, find, lookup, system};

/// What [`set_current`] chose, for every thread.
static CHOSEN: RwLock<Option<&'static Region>> = RwLock::new(None);

thread_local! {
    static SCOPE: Cell<Option<&'static Region>> = const { Cell::new(None) };
    static ENTRY: Cell<Option<&'static Region>> = const { Cell::new(None) };
}

/// The region numbers and dates are shown in: the innermost [`with`], else [`set_current`]'s,
/// else US English.
pub fn current() -> &'static Region {
    SCOPE.get().or_else(|| *CHOSEN.read().unwrap_or_else(PoisonError::into_inner)).unwrap_or_else(default_region)
}

/// Sets the current region; inside a [`with`] scope, for that scope only.
pub fn set_current(region: &'static Region) {
    if SCOPE.get().is_some() {
        SCOPE.set(Some(region));
    } else {
        *CHOSEN.write().unwrap_or_else(PoisonError::into_inner) = Some(region);
    }
}

/// Puts a thread's override back when its scope ends, however it ends.
struct Restore {
    cell: &'static std::thread::LocalKey<Cell<Option<&'static Region>>>,
    was: Option<&'static Region>,
}

impl Drop for Restore {
    fn drop(&mut self) {
        self.cell.set(self.was);
    }
}

fn scoped<T>(cell: &'static std::thread::LocalKey<Cell<Option<&'static Region>>>, region: Option<&'static Region>, f: impl FnOnce() -> T) -> T {
    let _restore = Restore { cell, was: cell.replace(region) };
    f()
}

/// Runs `f` with `region` as this thread's current region.
pub fn with<T>(region: &'static Region, f: impl FnOnce() -> T) -> T {
    scoped(&SCOPE, Some(region), f)
}

/// The region typed input is read in: US English unless [`with_entry`] says otherwise.
pub fn entry() -> &'static Region {
    ENTRY.get().unwrap_or_else(default_region)
}

/// Runs `f` reading typed input in `region`, or in US English for `None`.
pub fn with_entry<T>(region: Option<&'static Region>, f: impl FnOnce() -> T) -> T {
    scoped(&ENTRY, region, f)
}

/// The current region if it has this tag, else the region the tag names.
pub fn typed_in(tag: &str) -> &'static Region {
    let current = current();
    if current.tag == tag { current } else { lookup(tag) }
}

/// What separates function arguments: a semicolon where the comma marks decimals.
pub fn list_separator(region: &Region) -> char {
    if region.decimal == ',' { ';' } else { ',' }
}
