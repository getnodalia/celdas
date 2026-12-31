// Black-box specification tests for `celdas_core` dates, serial numbers and palette colors.
// Public API only. Spec: provenance/specs/celdas/core.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::color::{INDEXED, indexed_color};
use celdas_core::date::{
    DateSystem, DateTime, MONTHS, WEEKDAYS, civil_from_days, datetime_from_serial, days_from_civil, days_in_month, days_in_month_in, is_leap,
    local_serial_from_unix_ms, max_serial, serial_from_unix_ms, serial_from_ymd, serial_in_system, time_fraction, unix_now_ms,
};

const D00: DateSystem = DateSystem::D1900;
const D04: DateSystem = DateSystem::D1904;

fn parts(sys: DateSystem, serial: f64) -> (i32, u32, u32, u32, u32, u32, u32) {
    let d: DateTime = datetime_from_serial(sys, serial).unwrap_or_else(|| panic!("{serial}"));
    (d.year, d.month, d.day, d.hour, d.minute, d.second, d.milli)
}

#[test]
fn civil_calendar() {
    assert_eq!(days_from_civil(1970, 1, 1), 0);
    assert_eq!(days_from_civil(1969, 12, 31), -1);
    assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    assert_eq!(days_from_civil(2001, 2, 29), 0, "not a date");
    assert_eq!(days_from_civil(2001, 13, 1), 0);
    for z in (-1_000_000..1_000_000).step_by(97) {
        let (y, m, d) = civil_from_days(z);
        assert_eq!(days_from_civil(y, m, d), z);
    }
    // No input panics.
    civil_from_days(i64::MAX);
    civil_from_days(i64::MIN);
    days_from_civil(i32::MAX, 12, 31);
    days_from_civil(2000, u32::MAX, u32::MAX);
    for (y, leap) in [(1900, false), (2000, true), (2024, true), (2025, false), (2100, false), (-4, true)] {
        assert_eq!(is_leap(y), leap, "{y}");
    }
    assert_eq!((1..=12).map(|m| days_in_month(2025, m)).collect::<Vec<_>>(), [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]);
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2024, 0), 0);
    assert_eq!(days_in_month(2024, 13), 0);
    assert_eq!(days_in_month_in(D00, 1900, 2), 29);
    assert_eq!(days_in_month_in(D04, 1900, 2), 28);
    assert_eq!(days_in_month_in(D00, 1901, 2), 28);
    assert_eq!(MONTHS.len(), 12);
    assert_eq!((MONTHS[0], MONTHS[11]), ("January", "December"));
    assert_eq!((WEEKDAYS[0], WEEKDAYS[6], WEEKDAYS.len()), ("Sunday", "Saturday", 7));
}

#[test]
fn serial_from_parts() {
    let s = |sys, y, m, d| serial_from_ymd(sys, y, m, d);
    assert_eq!(s(D00, 1900, 1, 1), Some(1.0));
    assert_eq!(s(D00, 1900, 1, 0), Some(0.0));
    assert_eq!(s(D00, 1900, 2, 28), Some(59.0));
    assert_eq!(s(D00, 1900, 2, 29), Some(60.0), "the fictitious leap day");
    assert_eq!(s(D00, 1900, 3, 0), Some(60.0));
    assert_eq!(s(D00, 1900, 3, 1), Some(61.0));
    assert_eq!(s(D00, 2008, 1, 1), Some(39_448.0));
    assert_eq!(s(D00, 2026, 10, 7), Some(46_302.0));
    assert_eq!(s(D00, 9999, 12, 31), Some(2_958_465.0));
    assert_eq!(s(D04, 1904, 1, 1), Some(0.0));
    assert_eq!(s(D04, 2026, 10, 7), Some(46_302.0 - 1462.0));
    assert_eq!(s(D04, 9999, 12, 31), Some(2_957_003.0));
    assert_eq!((max_serial(D00), max_serial(D04)), (2_958_465, 2_957_003));
    // Years below 1900 count from 1900.
    assert_eq!(s(D00, 0, 1, 1), Some(1.0));
    assert_eq!(s(D00, 108, 1, 2), s(D00, 2008, 1, 2));
    // Months and days roll over.
    assert_eq!(s(D00, 2008, 14, 2), s(D00, 2009, 2, 2));
    assert_eq!(s(D00, 2008, -3, 2), s(D00, 2007, 9, 2));
    assert_eq!(s(D00, 2008, 1, 35), s(D00, 2008, 2, 4));
    assert_eq!(s(D00, 2008, 1, -15), s(D00, 2007, 12, 16));
    assert_eq!(s(D00, 2000, 1, 100_000), Some(136_525.0));
    assert_eq!(s(D00, 10_000, -11, 1), s(D00, 9999, 1, 1));
    for (sys, y, m, d) in [
        (D00, -1, 1, 1),
        (D00, 10_000, 1, 1),
        (D00, 9999, 12, 32),
        (D00, 1900, 0, 1),
        (D00, 1900, 1, -1),
        (D04, 1903, 12, 31),
        (D00, i64::MAX, 1, 1),
        (D00, i64::MIN, 1, 1),
        (D00, 2000, i64::MAX, 1),
        (D00, 2000, i64::MIN, 1),
        (D00, 2000, 1, i64::MAX),
        (D00, 2000, 1, i64::MIN),
    ] {
        assert_eq!(serial_from_ymd(sys, y, m, d), None, "{y}-{m}-{d}");
    }
}

#[test]
fn parts_from_serial() {
    assert_eq!(parts(D00, 0.0), (1900, 1, 0, 0, 0, 0, 0));
    assert_eq!(parts(D00, 1.0), (1900, 1, 1, 0, 0, 0, 0));
    assert_eq!(parts(D00, 60.0), (1900, 2, 29, 0, 0, 0, 0));
    assert_eq!(parts(D00, 61.0), (1900, 3, 1, 0, 0, 0, 0));
    assert_eq!(parts(D00, 39_448.75), (2008, 1, 1, 18, 0, 0, 0));
    assert_eq!(parts(D00, 1.0 + 1.5 / 86_400.0), (1900, 1, 1, 0, 0, 1, 500));
    assert_eq!(parts(D00, 1.999_999_999_999), (1900, 1, 2, 0, 0, 0, 0), "rounds to the millisecond");
    assert_eq!(parts(D04, 0.0), (1904, 1, 1, 0, 0, 0, 0));
    assert_eq!(parts(D00, 2_958_465.5), (9999, 12, 31, 12, 0, 0, 0));
    for bad in [-1e-12, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, 2_958_466.0, 2_958_465.999_999_999_9] {
        assert!(datetime_from_serial(D00, bad).is_none(), "{bad}");
    }
    // Weekday: 0 is Sunday. In the 1900 system serial 1 is a Sunday, as Excel shows it.
    let wd = |s| datetime_from_serial(D00, s).unwrap().weekday;
    assert_eq!(wd(1.0), 0);
    assert_eq!(wd(61.0), 4, "1 March 1900 was a Thursday");
    assert_eq!(wd(serial_from_ymd(D00, 2026, 12, 24).unwrap()), 4);
    let d04 = datetime_from_serial(D04, 0.0).unwrap();
    assert_eq!(d04.weekday, 5, "1 January 1904 was a Friday");
    assert_eq!(DateTime::default().year, 0);
}

#[test]
fn every_day_round_trips() {
    for sys in [D00, D04] {
        let mut serial = 0u32;
        let mut previous = None;
        while i64::from(serial) <= max_serial(sys) {
            let d = datetime_from_serial(sys, f64::from(serial)).unwrap();
            let back = serial_from_ymd(sys, i64::from(d.year), i64::from(d.month), i64::from(d.day));
            // Years below 1900 are read as offsets, which only day 0 (1900-01-00) could hit.
            assert_eq!(back, Some(f64::from(serial)), "{sys:?} {serial}");
            if let Some(w) = previous {
                assert_eq!(d.weekday, (w + 1) % 7);
            }
            previous = Some(d.weekday);
            serial += 1;
        }
    }
}

#[test]
fn time_of_day_and_clock() {
    assert_eq!(time_fraction(0.0, 0.0, 0.0), 0.0);
    assert_eq!(time_fraction(12.0, 0.0, 0.0), 0.5);
    assert_eq!(time_fraction(6.0, 30.0, 0.0), 6.5 / 24.0);
    assert_eq!(time_fraction(36.0, 0.0, 0.0), 1.5);
    assert!(time_fraction(f64::NAN, 0.0, 0.0).is_nan());

    assert_eq!(serial_from_unix_ms(0.0), 25_569.0);
    assert_eq!(serial_from_unix_ms(86_400_000.0), 25_570.0);
    assert_eq!(serial_from_unix_ms(1_791_633_600_000.0), 46_305.5);
    assert_eq!(serial_in_system(D00, 46_000.0), 46_000.0);
    assert_eq!(serial_in_system(D04, 46_000.0), 44_538.0);

    let now = unix_now_ms().expect("native targets have a clock");
    assert!(now > 1.7e12);
    // The local serial differs from UTC by the zone offset, at most 14 hours.
    let local = local_serial_from_unix_ms(now);
    assert!((local - serial_from_unix_ms(now)).abs() <= 14.0 / 24.0 + 1e-9);
}

/// ECMA-376 Part 1, 18.8.27 `indexedColors`: the legacy palette.
#[test]
fn legacy_palette() {
    #[rustfmt::skip]
    let standard: [u32; 64] = [
        0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF,
        0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF,
        0x800000, 0x008000, 0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080,
        0x9999FF, 0x993366, 0xFFFFCC, 0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF,
        0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF, 0x800080, 0x800000, 0x008080, 0x0000FF,
        0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF, 0xFF99CC, 0xCC99FF, 0xFFCC99,
        0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600, 0x666699, 0x969696,
        0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399, 0x333333,
    ];
    assert_eq!(INDEXED, standard);
    // `[Color n]` in a format code, n from 1 to 56, is palette entry n + 7.
    assert_eq!(indexed_color(0), None);
    assert_eq!(indexed_color(1), Some([0, 0, 0]));
    assert_eq!(indexed_color(3), Some([255, 0, 0]));
    assert_eq!(indexed_color(10), Some([0, 128, 0]));
    assert_eq!(indexed_color(56), Some([51, 51, 51]));
    assert_eq!(indexed_color(57), None);
    assert_eq!(indexed_color(u8::MAX), None);
}
