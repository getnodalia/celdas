// Benchmarks of `celdas_core` through its public API, with no dependencies:
// `cargo bench -p celdas-core --bench spec_core [-- filter]`.
// Baseline numbers: provenance/specs/celdas/core.md.
#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::hint::black_box;
use std::time::Instant;

use celdas_core::date::{DateSystem, datetime_from_serial, serial_from_ymd};
use celdas_core::parse::parse_input;
use celdas_core::{CellRef, RangeRef, Value, col_to_letters, compare, compare_text, number_to_text, quote_sheet};

const D00: DateSystem = DateSystem::D1900;

/// Median of 15 samples of at least 20 ms each, in nanoseconds per item.
fn bench(name: &str, items: usize, mut f: impl FnMut()) {
    if let Some(filter) = std::env::args().skip(1).find(|a| !a.starts_with('-'))
        && !name.contains(&filter)
    {
        return;
    }
    let mut iters = 1u64;
    loop {
        let start = Instant::now();
        (0..iters).for_each(|_| f());
        if start.elapsed().as_millis() >= 20 {
            break;
        }
        iters *= 2;
    }
    let mut samples: Vec<f64> = (0..15)
        .map(|_| {
            let start = Instant::now();
            (0..iters).for_each(|_| f());
            start.elapsed().as_nanos() as f64 / (iters as f64 * items as f64)
        })
        .collect();
    samples.sort_by(f64::total_cmp);
    println!("{name:<28} median {:>10.1} ns   min {:>10.1} ns", samples[7], samples[0]);
}

/// Runs `f` on every item of `inputs` per iteration.
fn each<T, R>(name: &str, inputs: &[T], f: impl Fn(&T) -> R) {
    bench(name, inputs.len(), || {
        for x in inputs {
            black_box(f(black_box(x)));
        }
    });
}

fn main() {
    let mut x = 0x9e37_79b9_7f4a_7c15_u64;
    let mut rand = move |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };

    let cells: Vec<CellRef> = (0..1024).map(|_| CellRef::new(rand(1_048_576) as u32, rand(16_384) as u32)).collect();
    let texts: Vec<String> = cells.iter().map(|c| c.a1()).collect();
    let ranges: Vec<String> = cells.windows(2).map(|w| RangeRef::new(w[0], w[1]).a1()).collect();
    let cols: Vec<u32> = cells.iter().map(|c| c.col).collect();
    each("addr/cell_parse", &texts, |s| CellRef::parse(s));
    each("addr/cell_print", &cells, |c| c.a1());
    each("addr/range_parse", &ranges, |s| RangeRef::parse(s));
    each("addr/col_to_letters", &cols, |c| col_to_letters(*c));
    each("addr/quote_sheet", &["Sheet1", "My Sheet", "A1", "Summary", "O'Brien", "2026"], |s| quote_sheet(s));

    let numbers: Vec<f64> = (0..1024).map(|i| if i % 3 == 0 { rand(100_000) as f64 } else { rand(10_000_000_000) as f64 / 997.0 }).collect();
    each("value/number_to_text", &numbers, |n| number_to_text(*n));
    let values: Vec<Value> = numbers.iter().map(|&n| Value::Number(n)).collect();
    bench("value/sort_1024_numbers", values.len(), || {
        let mut v = values.clone();
        v.sort_by(compare);
        black_box(v);
    });
    let ascii: Vec<String> = (0..1024).map(|_| format!("Product {}-{}", rand(50), rand(10_000))).collect();
    let accented: Vec<String> = (0..1024).map(|_| format!("Año número {}-{}", rand(50), rand(10_000))).collect();
    let arabic: Vec<String> = (0..1024).map(|_| format!("مُحَمَّد {}-{}", rand(50), rand(10_000))).collect();
    for (name, set) in [("text/sort_ascii", &ascii), ("text/sort_accented", &accented), ("text/sort_arabic", &arabic)] {
        bench(name, set.len(), || {
            let mut v: Vec<&str> = set.iter().map(String::as_str).collect();
            v.sort_by(|a, b| compare_text(a, b));
            black_box(v);
        });
    }

    let inputs = [
        ("parse/integer", "12345"),
        ("parse/decimal", "-12345.678"),
        ("parse/grouped", "$1,234,567.50"),
        ("parse/percent", "12.5%"),
        ("parse/date", "10/7/2026"),
        ("parse/date_words", "7 October 2026"),
        ("parse/time", "13:45:30"),
        ("parse/text", "Quarterly revenue by region"),
    ];
    for (name, s) in inputs {
        bench(name, 1, || {
            black_box(parse_input(black_box(s), D00));
        });
    }
    // A pasted or imported column: 100 000 fields of mixed kinds.
    let fields: Vec<String> = (0..100_000)
        .map(|i| match i % 5 {
            0 => rand(1_000_000).to_string(),
            1 => format!("{}.{:02}", rand(10_000), rand(100)),
            2 => format!("{}/{}/2026", rand(12) + 1, rand(28) + 1),
            3 => format!("Item {}", rand(1000)),
            _ => format!("{}%", rand(100)),
        })
        .collect();
    each("parse/100k_fields_mixed", &fields, |s| parse_input(s, D00));

    let serials: Vec<f64> = (0..1024).map(|_| rand(2_900_000) as f64 + rand(86_400) as f64 / 86_400.0).collect();
    each("date/from_serial", &serials, |s| datetime_from_serial(D00, *s));
    let parts: Vec<(i64, i64, i64)> = (0..1024).map(|_| (1900 + rand(8000) as i64, rand(30) as i64 - 6, rand(60) as i64 - 10)).collect();
    each("date/from_ymd", &parts, |p| serial_from_ymd(D00, p.0, p.1, p.2));
    println!("size_of Value = {} bytes, CellRef = {} bytes", std::mem::size_of::<Value>(), std::mem::size_of::<CellRef>());
}
