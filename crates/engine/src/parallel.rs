//! Reading a big sheet with every processor: Find and the status bar's statistics visit each cell
//! once, and a workbook can hold millions of them.

use celdas_core::{CellRef, RangeRef, region};
use celdas_model::Sheet;

/// Fewer stored cells than this are read where they are asked for.
#[cfg(not(target_arch = "wasm32"))]
const WORTH_IT: usize = 50_000;

/// Runs `f` over blocks of whole rows of `r` and returns its results in row order. The blocks
/// depend on the sheet alone, not on the machine, so a sum of their sums is the same everywhere.
pub(crate) fn over_rows<T: Send>(sheet: &Sheet, r: RangeRef, f: impl Fn(RangeRef) -> T + Sync) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    if sheet.cells.len() >= WORTH_IT {
        return on_threads(r, &f);
    }
    let _ = sheet;
    vec![f(r)]
}

#[cfg(not(target_arch = "wasm32"))]
fn on_threads<T: Send>(r: RangeRef, f: &(impl Fn(RangeRef) -> T + Sync)) -> Vec<T> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Rows a thread takes at a time: a whole number of the store's 64-row bands.
    const BLOCK: u32 = 2048;
    let blocks: Vec<RangeRef> = (r.start.row / BLOCK..=r.end.row / BLOCK)
        .map(|b| {
            let first = b.saturating_mul(BLOCK);
            let last = first.saturating_add(BLOCK - 1);
            RangeRef::new(CellRef::new(first.max(r.start.row), r.start.col), CellRef::new(last.min(r.end.row), r.end.col))
        })
        .collect();
    let next = AtomicUsize::new(0);
    // The region that reads and shows text is set per thread: the helpers take the caller's.
    let (shown, typed) = (region::current(), region::entry());
    let work = || {
        region::with(shown, || {
            region::with_entry(Some(typed), || {
                let mut done = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(block) = blocks.get(i) else { return done };
                    done.push((i, f(*block)));
                }
            })
        })
    };
    let helpers = std::thread::available_parallelism().map_or(1, usize::from).min(blocks.len()).min(16) - 1;
    let mut done = std::thread::scope(|scope| {
        let threads: Vec<_> =
            (0..helpers).filter_map(|_| std::thread::Builder::new().name("celdas-read".into()).spawn_scoped(scope, work).ok()).collect();
        let mut done = work();
        for t in threads {
            match t.join() {
                Ok(more) => done.extend(more),
                // To the guard around every command, as if it had happened on this thread.
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        done
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::*;

    #[test]
    fn blocks_cover_the_range_once_and_in_order() {
        for (first, last) in [(0, 0), (5, 5), (100, 2047), (2047, 2048), (3, 50_000), (1_048_575, 1_048_575)] {
            let r = RangeRef::new(CellRef::new(first, 2), CellRef::new(last, 9));
            let rows: Vec<u32> = on_threads(r, &|b: RangeRef| {
                assert_eq!((b.start.col, b.end.col), (2, 9));
                (b.start.row..=b.end.row).collect::<Vec<_>>()
            })
            .concat();
            assert_eq!(rows, (first..=last).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_panic_reaches_the_caller() {
        let r = RangeRef::new(CellRef::new(0, 0), CellRef::new(100_000, 0));
        let caught = std::panic::catch_unwind(|| on_threads(r, &|b: RangeRef| assert!(b.start.row != 40_960)));
        assert!(caught.is_err());
    }

    #[test]
    fn helper_threads_read_text_as_the_caller_does() {
        if std::thread::available_parallelism().map_or(1, usize::from) < 2 {
            return;
        }
        // Two blocks that wait for each other, so each one is read on a thread of its own.
        let both = std::sync::Barrier::new(2);
        let r = RangeRef::new(CellRef::new(0, 0), CellRef::new(4_095, 0));
        let es = region::lookup("es-ES");
        let seen = region::with(es, || {
            region::with_entry(Some(es), || {
                on_threads(r, &|_| {
                    both.wait();
                    (region::current().tag, region::entry().tag)
                })
            })
        });
        assert_eq!(seen, vec![("es-ES", "es-ES"); 2]);
    }

    /// A sheet big enough to be read on several threads gives the same hits, in the same order,
    /// and the same statistics as one read on this thread.
    #[test]
    fn a_big_sheet_reads_the_same() {
        const ROWS: u32 = 30_000;
        let mut s = crate::Session::new();
        s.new_workbook();
        s.execute("range.setValues", serde_json::json!({"cell": "A1", "values": (0..ROWS).map(|r| vec![r, r % 7]).collect::<Vec<_>>()})).unwrap();
        let all = RangeRef::new(CellRef::new(0, 0), CellRef::new(ROWS - 1, 1));
        let sheet = s.doc().unwrap().wb.sheet(0).unwrap();
        assert!(sheet.cells.len() >= WORTH_IT);
        let stats = crate::display::stats(sheet, &[all, all]);
        let sum: f64 = (0..ROWS).map(|r| f64::from(r + r % 7)).sum();
        assert_eq!((stats.count, stats.sum, stats.min, stats.max), (60_000, sum, 0.0, 29_999.0));
        let found = s.execute("edit.find", serde_json::json!({"what": "999", "all": true})).unwrap();
        let cells: Vec<String> = found["results"].as_array().unwrap().iter().map(|h| h["cell"].as_str().unwrap().to_string()).collect();
        let want: Vec<String> = (0..ROWS).filter(|r| r.to_string().contains("999")).map(|r| format!("A{}", r + 1)).collect();
        assert_eq!(cells, want);
        assert_eq!(s.execute("edit.replace", serde_json::json!({"what": "999", "with": "1"})).unwrap()["replaced"], want.len());
        assert!(s.execute("edit.find", serde_json::json!({"what": "999"})).is_err());
    }
}
