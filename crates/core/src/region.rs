//! The region whose formats are typed and shown: decimal separator, digit grouping, dates, money.
//!
//! The app sets it once from the system (or from Options › Region) and every document follows it.
//! The command line and scripts keep the default, English (United States), so they give the same
//! result on every machine. Files and commands always hold the canonical spelling.

use std::cell::Cell;
use std::sync::RwLock;

pub use nodalia_region::{DateOrder, Grouping, Region, all, default_region, find, lookup, system};

static CURRENT: RwLock<Option<&'static Region>> = RwLock::new(None);

thread_local! {
    static SCOPED: Cell<Option<&'static Region>> = const { Cell::new(None) };
    static ENTRY: Cell<Option<&'static Region>> = const { Cell::new(None) };
}

/// The region text is read and shown in.
pub fn current() -> &'static Region {
    if let Some(r) = SCOPED.try_with(Cell::get).ok().flatten() {
        return r;
    }
    CURRENT.read().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(default_region())
}

/// Sets the region for the whole program. Formulas that turn text into numbers (or back) need a
/// recalculation afterwards. Inside [`with`] it changes that scope alone, so a test can switch
/// regions without touching the others.
pub fn set_current(region: &'static Region) {
    if SCOPED.try_with(|s| s.get().is_some() && s.replace(Some(region)).is_some()).unwrap_or(false) {
        return;
    }
    *CURRENT.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(region);
}

/// Runs `f` on this thread as if `region` were the current one.
pub fn with<T>(region: &'static Region, f: impl FnOnce() -> T) -> T {
    scoped(&SCOPED, Some(region), f)
}

/// The region the text a command gives is spelled in: the canonical one, except while a command
/// carries what a person typed ([`with_entry`]).
pub fn entry() -> &'static Region {
    ENTRY.try_with(Cell::get).ok().flatten().unwrap_or(default_region())
}

/// The region a command names in `typedIn`: the current one when it is that one, with the
/// separators the person set for it, or else the usual one of that name.
pub fn typed_in(tag: &str) -> &'static Region {
    let current = current();
    if current.tag == tag { current } else { lookup(tag) }
}

/// Runs `f` on this thread reading command text as typed in `region`, or as canonical (`None`).
pub fn with_entry<T>(region: Option<&'static Region>, f: impl FnOnce() -> T) -> T {
    scoped(&ENTRY, region, f)
}

type Slot = std::thread::LocalKey<Cell<Option<&'static Region>>>;

fn scoped<T>(slot: &'static Slot, region: Option<&'static Region>, f: impl FnOnce() -> T) -> T {
    /// Puts the previous region back, also when `f` panics.
    struct Restore(&'static Slot, Option<&'static Region>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = self.0.try_with(|s| s.set(self.1));
        }
    }
    let _restore = Restore(slot, slot.try_with(|s| s.replace(region)).ok().flatten());
    f()
}

/// What separates the arguments of a function and the fields of a CSV file: a semicolon where the
/// comma marks the decimals.
pub fn list_separator(region: &Region) -> char {
    if region.decimal == ',' { ';' } else { ',' }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scoped_region_ends_with_its_scope() {
        assert_eq!(current().tag, "en-US");
        with(lookup("es-ES"), || {
            assert_eq!(current().tag, "es-ES");
            with(lookup("de-CH"), || assert_eq!(current().tag, "de-CH"));
            assert_eq!(current().tag, "es-ES");
        });
        let _ = std::panic::catch_unwind(|| with(lookup("es-ES"), || panic!("inside")));
        assert_eq!(current().tag, "en-US");
    }
}
