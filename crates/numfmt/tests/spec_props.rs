// Property and hostile-input tests for `celdas_numfmt`. Public API only.
// Spec: provenance/specs/celdas/numfmt.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::date::{DateSystem, datetime_from_serial};
use celdas_core::{Value, region};
use celdas_numfmt::{NumberFormat, code_from_local, format_general_fit, format_value, text_function};

const D00: DateSystem = DateSystem::D1900;

/// A small deterministic generator (xorshift64), so a failure can be replayed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[(self.next() % items.len() as u64) as usize]
    }

    fn number(&mut self) -> f64 {
        match self.next() % 6 {
            0 => f64::from_bits(self.next()),
            1 => (self.next() % 3_000_000) as f64 + (self.next() % 86_400) as f64 / 86_400.0,
            2 => (self.next() % 2_000_001) as f64 / 1000.0 - 1000.0,
            3 => (self.next() % 41) as f64 / 8.0 - 2.5,
            4 => *self.pick(&[
                0.0,
                -0.0,
                1.0,
                -1.0,
                60.0,
                2_958_465.999_999_999,
                1e15,
                1e-9,
                f64::MAX,
                -f64::MAX,
                f64::MIN_POSITIVE,
                5e-324,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ]),
            _ => ((self.next() % 1_000_000) as f64 - 500_000.0) * 10f64.powi((self.next() % 60) as i32 - 30),
        }
    }

    fn code(&mut self) -> String {
        const TOKENS: [&str; 75] = [
            "0",
            "#",
            "?",
            ".",
            ",",
            "%",
            "E+",
            "E-",
            "e",
            "/",
            "8",
            "16",
            ";",
            ";",
            "@",
            "\"",
            "\\",
            "_",
            "*",
            " ",
            "-",
            "(",
            ")",
            "$",
            "€",
            "y",
            "yy",
            "yyyy",
            "m",
            "mm",
            "mmm",
            "mmmmm",
            "d",
            "dd",
            "dddd",
            "h",
            "hh",
            "s",
            "ss",
            "AM/PM",
            "A/P",
            "[h]",
            "[mm]",
            "[s]",
            "[Red]",
            "[Color 7]",
            "[Color99]",
            "[>0]",
            "[<=-5]",
            "[=0]",
            "[<>1]",
            "[$€-407]",
            "[$-409]",
            "[$-F800]",
            "[$-F400]",
            "[$-411]",
            "[DBNum1]",
            "[",
            "]",
            "General",
            "B1",
            "B2",
            "a",
            "p",
            "é",
            "年",
            "😀",
            ":",
            ".00",
            "[$",
            "-]",
            "\u{a0}",
            "100",
            "9999999999",
            "g",
        ];
        let len = self.next() % 24;
        (0..len).map(|_| *self.pick(&TOKENS)).collect()
    }
}

#[test]
fn no_code_and_no_value_panics() {
    let mut rng = Rng(0x5851_f42d_4c95_7f2d);
    let regions = ["en-US", "es-ES", "de-CH", "ja-JP", "en-IN", "pl-PL"].map(region::lookup);
    let mut longest = 0;
    for i in 0..40_000 {
        let code = rng.code();
        let r = regions[i % regions.len()];
        region::with(r, || {
            let f = NumberFormat::parse(&code);
            assert_eq!(f.code(), code);
            let _ = (f.kind(), f.is_date(), f.is_percent(), f.is_text(), f.is_general());
            for _ in 0..4 {
                let n = rng.number();
                let sys = if rng.next().is_multiple_of(2) { D00 } else { DateSystem::D1904 };
                let got = format_value(&Value::Number(n), &f, sys);
                assert_eq!(got, format_value(&Value::Number(n), &f, sys), "{code:?} {n:e}");
                if let Some((_, at)) = got.fill {
                    assert!(got.text.is_char_boundary(at), "{code:?} {n:e}");
                }
                longest = longest.max(got.text.len());
                assert_eq!(got.numeric, n.is_finite(), "{code:?} {n:e}");
                // TEXT agrees with the cell, except that it refuses what a cell shows as ########.
                if let Ok(s) = text_function(&Value::Number(n), &code, sys)
                    && !code.is_empty()
                {
                    assert_eq!(s, got.text, "{code:?} {n:e}");
                }
                let _ = f.date_shape(n);
                let shown = f.round_as_displayed(n);
                assert!(shown.is_finite() || !n.is_finite(), "{code:?} {n:e} -> {shown}");
            }
            let t = format_value(&Value::text("Text é"), &f, D00);
            assert!(!t.numeric);
            let _ = text_function(&Value::text(code.as_str()), &code, D00);
            let _ = code_from_local(&code, r);
        });
    }
    // 255 characters of code cannot make an unbounded text.
    assert!(longest < 20_000, "{longest}");
}

#[test]
fn worst_case_codes_stay_small_and_fast() {
    for unit in [
        "0", "#", "?", ",", ".", "%", "/", "\"", "[", "[>0]", ";", "e+", "General", "mmmm", "dddd", "[$-409]", "?/?", "@", "*a", "\\", "_", "h",
        "[h]",
    ] {
        for len in [255usize, 256, 100_000] {
            let code: String = unit.chars().cycle().take(len).collect();
            let f = NumberFormat::parse(&code);
            for n in [0.0, -1.5, 46_302.75, 1e308, 1e-308] {
                let got = format_value(&Value::Number(n), &f, D00);
                assert!(got.text.len() < 100_000, "{unit:?} x {len}: {}", got.text.len());
                let _ = f.round_as_displayed(n);
                let _ = text_function(&Value::Number(n), &code, D00);
            }
            let _ = text_function(&Value::text("x".repeat(40_000)), &code, D00);
            let _ = code_from_local(&code, region::lookup("de-DE"));
        }
    }
    let million = "0;".repeat(500_000);
    for _ in 0..200 {
        let f = NumberFormat::parse(&million);
        assert_eq!(format_value(&Value::Number(2.0), &f, D00).text, "2");
    }
}

#[test]
fn what_is_shown_is_what_rounding_keeps() {
    let codes = ["0", "0.00", "#,##0.000", "0.00%", "0.00E+00", "0.0,", "$#,##0.00", "0.00;(0.00)", "# ?/8"];
    let mut rng = Rng(7);
    for _ in 0..20_000 {
        let n = ((rng.next() % 2_000_000_000) as f64 - 1e9) / 10f64.powi((rng.next() % 8) as i32);
        for code in codes {
            let f = NumberFormat::parse(code);
            let kept = f.round_as_displayed(n);
            assert_eq!(f.round_as_displayed(kept), kept, "{code} {n}");
            let (a, b) = (format_value(&Value::Number(n), &f, D00).text, format_value(&Value::Number(kept), &f, D00).text);
            // A negative that rounds to zero may lose its minus sign once rounded.
            if kept != 0.0 {
                assert_eq!(a, b, "{code} {n} -> {kept}");
            }
        }
    }
}

#[test]
fn date_codes_agree_with_the_calendar() {
    let f = NumberFormat::parse("yyyy-mm-dd hh:mm:ss");
    let mut rng = Rng(99);
    for _ in 0..30_000 {
        let day = rng.next() % 2_958_465;
        let second = rng.next() % 86_400;
        let serial = day as f64 + second as f64 / 86_400.0;
        for sys in [D00, DateSystem::D1904] {
            let Some(d) = datetime_from_serial(sys, serial) else { continue };
            let want = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", d.year, d.month, d.day, second / 3600, second / 60 % 60, second % 60);
            assert_eq!(format_value(&Value::Number(serial), &f, sys).text, want, "{serial}");
        }
    }
}

#[test]
fn general_reads_back() {
    let mut rng = Rng(1234);
    for _ in 0..40_000 {
        let n = rng.number();
        if !n.is_finite() || n.abs() > 1e300 || (n != 0.0 && n.abs() < 1e-300) {
            continue;
        }
        let shown = format_value(&Value::Number(n), &NumberFormat::general(), D00).text;
        let back: f64 = shown.parse().unwrap_or_else(|_| panic!("{n:e} -> {shown}"));
        assert!((back - n).abs() <= n.abs() * 1e-4, "{n:e} -> {shown}");
        assert!(shown.len() <= 12, "{n:e} -> {shown}");
        assert_eq!(format_general_fit(n, celdas_numfmt::general_width(n)).as_deref(), Some(shown.as_str()), "{n:e}");
    }
}

#[test]
fn threads_share_formats() {
    let shared = NumberFormat::parse("#,##0.00;[Red]-#,##0.00");
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for i in 0..2_000 {
                    let v = Value::Number(-f64::from(i));
                    assert_eq!(format_value(&v, &shared, D00), format_value(&v, &NumberFormat::parse_cached(shared.code()), D00));
                }
            });
        }
    });
}

/// `?/?` shows the closest fraction whose denominator has that many digits, the smallest one.
#[test]
fn fractions_are_the_best_approximation() {
    let mut rng = Rng(77);
    for (code, max) in [("?/?", 9u64), ("??/??", 99), ("???/???", 999)] {
        let f = NumberFormat::parse(code);
        for i in 0..5_000 {
            let v = if i % 4 == 0 { (rng.next() % 1_000) as f64 / 1_000.0 } else { (rng.next() % 1_000_000_007) as f64 / 1_000_000_007.0 };
            let shown = format_value(&Value::Number(v), &f, D00).text;
            let (num, den) = shown.split_once('/').unwrap();
            let (num, den): (u64, u64) = (num.trim().parse().unwrap(), den.trim().parse().unwrap());
            let mut best = (f64::MAX, 0);
            for d in 1..=max {
                let error = (v - (v * d as f64).round() / d as f64).abs();
                if error < best.0 - 1e-15 {
                    best = (error, d);
                }
            }
            assert!((v - num as f64 / den as f64).abs() <= best.0 + 1e-12, "{code} {v} -> {shown}");
            assert_eq!(den, best.1, "{code} {v} -> {shown}");
        }
    }
}
