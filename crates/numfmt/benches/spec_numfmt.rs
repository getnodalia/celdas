// Benchmarks of `celdas_numfmt` through its public API, with no dependencies:
// `cargo bench -p celdas-numfmt --bench spec_numfmt [-- filter]`.
// Baseline numbers: provenance/specs/celdas/numfmt.md.
#![allow(clippy::unwrap_used, clippy::disallowed_methods)]

use std::hint::black_box;
use std::time::Instant;

use celdas_core::date::DateSystem;
use celdas_core::{Value, region};
use celdas_numfmt::{NumberFormat, code_from_local, format_general_fit, format_value, text_function};

const D00: DateSystem = DateSystem::D1900;
const ACCOUNTING: &str = r#"_("$"* #,##0.00_);_("$"* \(#,##0.00\);_("$"* "-"??_);_(@_)"#;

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

fn values() -> Vec<Value> {
    let mut x = 0x2545_f491_4f6c_dd1d_u64;
    (0..1024)
        .map(|i| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let n = (x % 10_000_000) as f64 / 100.0 - 20_000.0;
            Value::Number(match i % 4 {
                0 => n.round(),
                1 => n / 7.0,
                _ => n,
            })
        })
        .collect()
}

fn format_all(name: &str, code: &str, values: &[Value]) {
    let f = NumberFormat::parse(code);
    bench(name, values.len(), || {
        for v in values {
            black_box(format_value(black_box(v), &f, D00));
        }
    });
}

fn main() {
    let codes = [
        "General",
        "0.00",
        "#,##0.00",
        ACCOUNTING,
        "0.00%",
        "0.00E+00",
        "# ??/??",
        "yyyy-mm-dd h:mm",
        "[$-F800]dddd, mmmm dd, yyyy",
        "[h]:mm:ss",
        "#,##0;[Red](#,##0);\"-\";@",
        "[<1000]0;[<1000000]0.0,\"K\";0.0,,\"M\"",
    ];
    bench("parse/12_codes", codes.len(), || {
        for c in codes {
            black_box(NumberFormat::parse(black_box(c)));
        }
    });
    bench("parse_cached/12_codes", codes.len(), || {
        for c in codes {
            black_box(NumberFormat::parse_cached(black_box(c)));
        }
    });

    let numbers = values();
    let dates: Vec<Value> = (0..1024).map(|i| Value::Number(40_000.0 + f64::from(i) * 7.3)).collect();
    format_all("format/general", "General", &numbers);
    format_all("format/fixed", "0.00", &numbers);
    format_all("format/grouped", "#,##0.00", &numbers);
    format_all("format/accounting", ACCOUNTING, &numbers);
    format_all("format/percent", "0.00%", &numbers);
    format_all("format/scientific", "0.00E+00", &numbers);
    format_all("format/fraction", "# ??/??", &numbers);
    format_all("format/sections_color", "#,##0;[Red](#,##0);\"-\";@", &numbers);
    format_all("format/date", "yyyy-mm-dd h:mm", &dates);
    format_all("format/long_date", "dddd, mmmm d, yyyy", &dates);
    format_all("format/elapsed", "[h]:mm:ss", &dates);
    let texts: Vec<Value> = (0..1024).map(|i| Value::text(format!("item {i}"))).collect();
    format_all("format/text_section", "0;0;0;\"<\"@\">\"", &texts);
    let es = region::lookup("es-ES");
    region::with(es, || format_all("format/grouped_es-ES", "#,##0.00", &numbers));

    bench("general_fit/width_8", numbers.len(), || {
        for v in &numbers {
            black_box(format_general_fit(black_box(v.as_f64().unwrap()), 8));
        }
    });
    bench("text_function/grouped", numbers.len(), || {
        for v in &numbers {
            black_box(text_function(black_box(v), "#,##0.00", D00)).ok();
        }
    });
    let rounding = NumberFormat::parse("#,##0.00");
    bench("round_as_displayed/fixed", numbers.len(), || {
        for v in &numbers {
            black_box(rounding.round_as_displayed(black_box(v.as_f64().unwrap())));
        }
    });
    bench("code_from_local/es-ES", 4, || {
        for c in ["#.##0,00", "dd/mm/aaaa", "0%", "General"] {
            black_box(code_from_local(black_box(c), es));
        }
    });
    // A screenful to a column of cells the way the engine reads them: parsed once, many formats.
    let formats: Vec<NumberFormat> = codes.iter().map(|c| NumberFormat::parse(c)).collect();
    let many: Vec<Value> = (0..100_000).map(|i| numbers[i % numbers.len()].clone()).collect();
    bench("sheet/100k_cells_mixed", many.len(), || {
        for (i, v) in many.iter().enumerate() {
            black_box(format_value(v, &formats[i % formats.len()], D00));
        }
    });
}
