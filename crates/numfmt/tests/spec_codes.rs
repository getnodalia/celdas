// Black-box specification tests for number format codes. Public API only.
// The format code language: ECMA-376 Part 1, 18.8.30 (`numFmt`, built-in ids) and 18.8.31
// (`numFmts`), and Microsoft's public "Number format codes" documentation.
// Spec: provenance/specs/celdas/numfmt.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::date::DateSystem;
use celdas_core::{Array, CellError, Value};
use celdas_numfmt::{FormatColor, Formatted, NumberFormat, format_value};

const D00: DateSystem = DateSystem::D1900;

fn show(code: &str, v: f64) -> Formatted {
    format_value(&Value::Number(v), &NumberFormat::parse(code), D00)
}

/// Checks `(code, value, text)` rows and reports every mismatch at once.
fn table(rows: &[(&str, f64, &str)]) {
    let failures: Vec<String> = rows
        .iter()
        .filter_map(|&(code, v, want)| {
            let got = show(code, v).text;
            (got != want).then(|| format!("{code:?} of {v}: got {got:?}, want {want:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Wed 7 October 2026, 18:05:09.
const WHEN: f64 = 46_302.0 + (18.0 * 3600.0 + 5.0 * 60.0 + 9.0) / 86_400.0;

#[test]
fn builtin_format_ids() {
    // ECMA-376 Part 1, 18.8.30: the codes behind built-in `numFmtId` values.
    table(&[
        ("General", 1234.5, "1234.5"),                  // 0
        ("0", 1234.5, "1235"),                          // 1
        ("0.00", 1234.5, "1234.50"),                    // 2
        ("#,##0", 1234.5, "1,235"),                     // 3
        ("#,##0.00", 1234.5, "1,234.50"),               // 4
        ("0%", 0.256, "26%"),                           // 9
        ("0.00%", 0.256, "25.60%"),                     // 10
        ("0.00E+00", 1234.5, "1.23E+03"),               // 11
        ("# ?/?", 1234.5, "1234 1/2"),                  // 12
        ("# ??/??", 1234.5, "1234  1/2 "),              // 13
        ("mm-dd-yy", WHEN, "10-07-26"),                 // 14
        ("d-mmm-yy", WHEN, "7-Oct-26"),                 // 15
        ("d-mmm", WHEN, "7-Oct"),                       // 16
        ("mmm-yy", WHEN, "Oct-26"),                     // 17
        ("h:mm AM/PM", WHEN, "6:05 PM"),                // 18
        ("h:mm:ss AM/PM", WHEN, "6:05:09 PM"),          // 19
        ("h:mm", WHEN, "18:05"),                        // 20
        ("h:mm:ss", WHEN, "18:05:09"),                  // 21
        ("m/d/yy h:mm", WHEN, "10/7/26 18:05"),         // 22
        ("#,##0 ;(#,##0)", -1234.5, "(1,235)"),         // 37
        ("#,##0 ;(#,##0)", 1234.5, "1,235 "),           // 37
        ("#,##0.00;(#,##0.00)", -1234.5, "(1,234.50)"), // 39
        ("mm:ss", WHEN, "05:09"),                       // 45
        ("[h]:mm:ss", 1.5, "36:00:00"),                 // 46
        ("mmss.0", WHEN, "0509.0"),                     // 47
        ("##0.0E+0", 1234.5, "1.2E+3"),                 // 48
        ("@", 1234.5, "1234.5"),                        // 49
    ]);
    assert_eq!(show("#,##0 ;[Red](#,##0)", -5.0).color, Some(FormatColor::Red));
    assert_eq!(show("#,##0.00;[Red](#,##0.00)", -5.0).text, "(5.00)");
}

#[test]
fn digit_placeholders() {
    table(&[
        ("0", 0.0, "0"),
        ("000", 7.0, "007"),
        ("#", 7.0, "7"),
        ("#", 0.0, ""),
        ("###", 1234.0, "1234"),
        ("?", 0.0, " "),
        ("??0", 7.0, "  7"),
        ("0.0", 1.25, "1.3"),
        ("0.00", 1.0, "1.00"),
        ("0.##", 1.0, "1."),
        ("0.##", 1.5, "1.5"),
        ("0.##", 1.567, "1.57"),
        ("#.##", 0.5, ".5"),
        ("0.0?", 1.5, "1.5 "),
        ("??0.0", 1.5, "  1.5"),
        ("?.??", 0.0, " .  "),
        (".00", 1.5, "1.50"),
        ("0.", 1.0, "1."),
        ("#,##0.###", 1234.5, "1,234.5"),
        // Literals between placeholders: digits fill from the right.
        ("000-00-0000", 123_456_789.0, "123-45-6789"),
        ("(###) ###-####", 5_551_234_567.0, "(555) 123-4567"),
        ("0 0 0", 1234.0, "12 3 4"),
        ("0..0", 1.5, "1..5"),
    ]);
}

#[test]
fn thousands_separator_and_scaling() {
    table(&[
        ("#,##0", 0.0, "0"),
        ("#,##0", 999.0, "999"),
        ("#,##0", 1000.0, "1,000"),
        ("#,##0", 1_234_567.0, "1,234,567"),
        ("#,###", 1_234_567.0, "1,234,567"),
        ("#,##0", -1_234_567.0, "-1,234,567"),
        ("0,0", 1_234_567.0, "1,234,567"),
        ("0,000,000", 1234.0, "0,001,234"),
        ("?,??0", 5.0, "    5"),
        ("#,##0,", 1_234_567.0, "1,235"),
        ("#,##0,,", 1_234_567.0, "1"),
        ("0.0,,\"M\"", 1_234_567.0, "1.2M"),
        ("#,##0,\"K\"", 999_500.0, "1,000K"),
        ("0,.0,", 1_234_567.0, "1.2"),
        ("#,", 500.0, "1"),
        (",0", 5.0, ",5"),
    ]);
}

#[test]
fn percent_signs() {
    table(&[
        ("0%", 1.0, "100%"),
        ("0%", -0.055, "-6%"),
        ("0.0%", 0.12345, "12.3%"),
        ("%0", 0.5, "%50"),
        ("0%%", 0.5, "5000%%"),
        ("0 \"%\"", 0.5, "1 %"),
        ("0\\%", 0.5, "1%"),
        ("0E+0%", 0.5, "5E-1%"),
    ]);
}

#[test]
fn rounding_is_decimal_and_half_away_from_zero() {
    table(&[
        ("0", 0.5, "1"),
        ("0", 1.5, "2"),
        ("0", 2.5, "3"),
        ("0", -2.5, "-3"),
        ("0.00", 1.005, "1.01"),
        ("0.00", 2.675, "2.68"),
        ("0.00", -1.005, "-1.01"),
        ("0.0", 0.05, "0.1"),
        ("0", 0.499_999_999_999_999_94, "1"),
        ("0", 0.499_999, "0"),
        // 15 significant digits are all a number has.
        ("0", 100_000_000_000_001.5, "100000000000001"),
        ("#,##0", 999_999_999_999_999.5, "999,999,999,999,999"),
        ("0", 1_234_567_890_123_455.0, "1234567890123450"),
        ("0", 123_456_789_012_345_678.0, "123456789012346000"),
        ("0.00000000000000000000", 1.0 / 3.0, "0.33333333333333300000"),
    ]);
    // Every digit of the largest numbers is written out.
    let max = show("0", f64::MAX).text;
    assert_eq!(max.len(), 309);
    assert!(max.starts_with("179769313486232") && max[15..].bytes().all(|b| b == b'0'));
}

#[test]
fn scientific_notation() {
    table(&[
        ("0.00E+00", 0.0, "0.00E+00"),
        ("0.00E+00", 12_345.0, "1.23E+04"),
        ("0.00E+00", -0.000_123_45, "-1.23E-04"),
        ("0.00E-00", 12_345.0, "1.23E04"),
        ("0.00E-00", 0.0012, "1.20E-03"),
        ("0.00e+00", 12_345.0, "1.23e+04"),
        ("0E+0", 9.5, "1E+1"),
        ("##0.0E+0", 12_345.0, "12.3E+3"),
        ("##0.0E+0", 0.000_012_3, "12.3E-6"),
        ("##0.0E+0", 123_456.789, "123.5E+3"),
        ("000.0E+0", 12_345.0, "012.3E+3"),
        ("#0.0E+0", 1234.0, "12.3E+2"),
    ]);
}

#[test]
fn fractions() {
    table(&[
        ("# ?/?", 1.5, "1 1/2"),
        ("# ?/?", 0.25, " 1/4"),
        ("# ?/?", 2.0, "2    "),
        ("# ?/?", 0.0, "0    "),
        ("# ?/?", -1.5, "-1 1/2"),
        ("# ?/?", -0.01, "-0    "),
        ("# ??/??", std::f64::consts::PI, "3 14/99"),
        ("# ??/??", 1.0 / 3.0, "  1/3 "),
        ("# ???/???", 0.5, "   1/2  "),
        ("?/?", 1.5, "3/2"),
        ("??/??", 1.25, " 5/4 "),
        ("#/#", 0.0, "0/1"),
        ("0 0/0", 2.5, "2 1/2"),
        // A fixed denominator.
        ("?/8", 0.5, "4/8"),
        ("# ?/2", 1.3, "1 1/2"),
        ("# ??/16", 0.2, "  3/16"),
        ("# ??/16", -3.999, "-4      "),
        ("# ?/100", 0.07, " 7/100"),
    ]);
}

#[test]
fn literals_percents_and_commas_in_scientific_sections() {
    // `%` is a plain character there, and commas neither group nor scale.
    table(&[
        ("<#,e+0>", 123_456.789, "<1e+5>"),
        ("<#,e+0>", -0.000_123_45, "-<1e-4>"),
        ("0.0E+0,", 123_456.789, "1.2E+5"),
        ("#.0,E+0", 123_456.789, "1.2E+5"),
        ("0E+#,0", 123_456.789, "1E+5"),
        ("#E-#%", 123_456.789, "1E5%"),
        ("#%E+0", 123_456.789, "1%E+5"),
        ("0.00E+00%", 123_456.789, "1.23E+05%"),
        ("#\"x\"E+0\"y\"", -0.000_123_45, "-1xE-4y"),
        ("0E+0;(0E+0)", -0.000_123_45, "(1E-4)"),
        ("?.?E+0?", 0.0, "0. E+00"),
    ]);
}

#[test]
fn fractions_of_huge_and_tiny_numbers() {
    table(&[("?/?", 1e18, "1000000000000000000/1"), ("# ?/?", 1e-300, "0    "), ("# ?/?", 1e18, "1000000000000000000    ")]);
    let huge = show("# ??/??", 1e300).text;
    assert!(huge.starts_with('1') && huge.len() > 300, "{huge}");
}

#[test]
fn literals_escapes_spaces_and_fill() {
    table(&[
        ("\"Total: \"0", 5.0, "Total: 5"),
        ("0 \"kg\"", -5.0, "-5 kg"),
        ("\\#0", 5.0, "#5"),
        ("0\\;", 5.0, "5;"),
        ("\"a;b\"0", 5.0, "a;b5"),
        ("$-+/():!^&'~{}<>= 0", 5.0, "$-+/():!^&'~{}<>= 5"),
        ("0_)", 5.0, "5 "),
        ("0_);(0)", -5.0, "(5)"),
        ("€0", 5.0, "€5"),
        ("0 €", 5.0, "5 €"),
        // Unfinished constructs are taken as far as they go.
        ("0 \"a", 1.0, "1 a"),
        ("0[", 1.0, "1["),
        ("0\\", 1.0, "1"),
        ("0_", 1.0, "1"),
        ("0*", 1.0, "1"),
    ]);
    // `*x` repeats x to fill the column: the text comes without it, `fill` says what and where.
    for (code, v, text, fill) in [
        ("*-0", 5.0, "5", Some(('-', 0))),
        ("0*-", 5.0, "5", Some(('-', 1))),
        ("\"$\"* 0", 5.0, "$5", Some((' ', 1))),
        ("€* 0", 5.0, "€5", Some((' ', 3))),
        ("0", 5.0, "5", None),
    ] {
        let got = show(code, v);
        assert_eq!((got.text.as_str(), got.fill), (text, fill), "{code}");
    }
}

#[test]
fn accounting_formats() {
    let usd = r#"_("$"* #,##0.00_);_("$"* \(#,##0.00\);_("$"* "-"??_);_(@_)"#; // built-in 44
    let plain = r#"_(* #,##0.00_);_(* \(#,##0.00\);_(* "-"??_);_(@_)"#; // built-in 43
    for (code, v, text) in
        [(usd, 1234.5, " $1,234.50 "), (usd, -1234.5, " $(1,234.50)"), (usd, 0.0, " $-   "), (plain, 1234.5, " 1,234.50 "), (plain, 0.0, " -   ")]
    {
        let got = show(code, v);
        assert_eq!(got.text, text, "{v}");
        assert_eq!(got.fill, Some((' ', if code == usd { 2 } else { 1 })), "{v}");
    }
    let text = format_value(&Value::text("abc"), &NumberFormat::parse(usd), D00);
    assert_eq!((text.text.as_str(), text.fill, text.numeric), (" abc ", None, false));
}

#[test]
fn sections_by_sign() {
    let code = "0.0;(0.0);\"zero\";\"<\"@\">\"";
    table(&[
        (code, 1.0, "1.0"),
        (code, -1.0, "(1.0)"),
        (code, 0.0, "zero"),
        ("0;-0;;@", 0.0, ""),
        ("0.00;;", 0.0, ""),
        (";;;", 5.0, ""),
        (";;;", -5.0, ""),
    ]);
    assert_eq!(format_value(&Value::text("hi"), &NumberFormat::parse(code), D00).text, "<hi>");
    assert_eq!(format_value(&Value::text("hi"), &NumberFormat::parse(";;;"), D00).text, "");
    table(&[
        // With two sections the second takes negatives, without the sign; zero goes to the first.
        ("0;0", -5.0, "5"),
        ("0;\"y\"", -3.0, "y"),
        ("0;(0)", 0.0, "0"),
        ("0;(0)", -0.4, "(0)"),
        ("0.00;-0.00", -0.001, "-0.00"),
        // With one section a negative gets a minus, unless it rounds to nothing but zeros.
        ("0.00", -0.04, "-0.04"),
        ("0.0", -0.04, "0.0"),
        ("0", -0.4, "0"),
        ("\"x\";\"y\";\"z\"", 0.0, "z"),
        // Sections past the fourth are ignored.
        ("0;0;0;@;0", 1.0, "1"),
    ]);
}

#[test]
fn conditions() {
    let c = "[<=100]\"low\" 0;[>1000]\"high\" 0;\"mid\" 0";
    table(&[
        (c, 5.0, "low 5"),
        (c, 100.0, "low 100"),
        (c, 500.0, "mid 500"),
        (c, 2000.0, "high 2000"),
        (c, -5.0, "low 5"),
        ("[=1]\"one\";[=2]\"two\";General", 1.0, "one"),
        ("[=1]\"one\";[=2]\"two\";General", 2.0, "two"),
        ("[=1]\"one\";[=2]\"two\";General", 3.0, "3"),
        ("[<>0]0.0;\"nil\"", 2.0, "2.0"),
        ("[<>0]0.0;\"nil\"", 0.0, "nil"),
        ("[<0]\"neg\";\"pos\"", -5.0, "neg"),
        ("[<0]\"neg\";\"pos\"", 5.0, "pos"),
        ("[>=100]0;0.00", 100.0, "100"),
        ("[>=100]0;0.00", 5.0, "5.00"),
        ("[<=9999999]###-####;(###) ###-####", 5_551_234.0, "555-1234"),
        ("[<=9999999]###-####;(###) ###-####", 5_551_234_567.0, "(555) 123-4567"),
    ]);
    let colored = "[Green][>=90]0;[Red][<50]0;0";
    assert_eq!(show(colored, 95.0).color, Some(FormatColor::Green));
    assert_eq!(show(colored, 10.0).color, Some(FormatColor::Red));
    assert_eq!(show(colored, 70.0).color, None);
}

#[test]
fn colors() {
    use FormatColor::{Black, Blue, Cyan, Green, Indexed, Magenta, Red, White, Yellow};
    for (name, color, rgb) in [
        ("Black", Black, [0, 0, 0]),
        ("Blue", Blue, [0, 0, 255]),
        ("Cyan", Cyan, [0, 255, 255]),
        ("Green", Green, [0, 255, 0]),
        ("Magenta", Magenta, [255, 0, 255]),
        ("Red", Red, [255, 0, 0]),
        ("White", White, [255, 255, 255]),
        ("Yellow", Yellow, [255, 255, 0]),
    ] {
        for spelled in [name.to_string(), name.to_uppercase(), name.to_lowercase()] {
            assert_eq!(show(&format!("[{spelled}]0"), 1.0).color, Some(color), "{spelled}");
        }
        assert_eq!(color.rgb(), Some(rgb), "{name}");
    }
    for spelled in ["[Color10]0", "[Color 10]0", "[color10]0"] {
        assert_eq!(show(spelled, 1.0).color, Some(Indexed(10)), "{spelled}");
    }
    assert_eq!(Indexed(10).rgb(), Some([0, 128, 0]));
    assert_eq!(Indexed(56).rgb(), Some([51, 51, 51]));
    assert_eq!(Indexed(0).rgb(), None);
    assert_eq!(Indexed(57).rgb(), None);
    for unknown in ["[Color0]0", "[Color57]0", "[DBNum1]0", "[natural]0"] {
        let got = show(unknown, 1.0);
        assert_eq!((got.color, got.text.as_str()), (None, "1"), "{unknown}");
    }
    assert_eq!(show("[Red]", 5.0).text, "");
    assert_eq!(show("[Red]", 5.0).color, Some(Red));
    assert_eq!(show("[Red][Blue]0", 1.0).color, Some(Blue));
    // The colour of the text section applies to text.
    let t = format_value(&Value::text("x"), &NumberFormat::parse("0;0;0;[Blue]@"), D00);
    assert_eq!(t.color, Some(Blue));
}

#[test]
fn currency_tags() {
    table(&[
        ("[$$-409]#,##0.00", -1234.5, "-$1,234.50"),
        ("[$€-407]#,##0.00", 1234.5, "€1,234.50"),
        ("#,##0 [$kr-41D]", 1234.0, "1,234 kr"),
        ("[$CHF] 0", 5.0, "CHF 5"),
        ("[$-409]0", 5.0, "5"),
        ("$#,##0.00", -1234.5, "-$1,234.50"),
    ]);
}

#[test]
fn dates_and_times() {
    table(&[
        ("yyyy-mm-dd", WHEN, "2026-10-07"),
        ("yy", WHEN, "26"),
        ("yyy", WHEN, "2026"),
        ("e", WHEN, "2026"),
        ("m d yyyy", WHEN, "10 7 2026"),
        ("mm/dd/yyyy", WHEN, "10/07/2026"),
        ("mmm", WHEN, "Oct"),
        ("mmmm", WHEN, "October"),
        ("mmmmm", WHEN, "O"),
        ("mmmmmm", WHEN, "October"),
        ("ddd", WHEN, "Wed"),
        ("dddd", WHEN, "Wednesday"),
        ("ddddd", WHEN, "Wednesday"),
        ("dddd, mmmm d, yyyy", WHEN, "Wednesday, October 7, 2026"),
        ("DD-MM-YYYY", WHEN, "07-10-2026"),
        ("h", WHEN, "18"),
        ("hh:mm:ss", WHEN, "18:05:09"),
        ("h:m:s", WHEN, "18:5:9"),
        // `m` is minutes after an hour or next to seconds, otherwise the month.
        ("m", WHEN, "10"),
        ("h m", WHEN, "18 5"),
        ("h \"h\" m", WHEN, "18 h 5"),
        ("m:ss", WHEN, "5:09"),
        ("dd-mm mm:ss", 0.5, "00-01 00:00"),
        ("yyyy-mm-dd hh:mm", WHEN, "2026-10-07 18:05"),
        // Twelve-hour clock.
        ("h AM/PM", 0.0, "12 AM"),
        ("h AM/PM", 0.5, "12 PM"),
        ("hh AM/PM", WHEN, "06 PM"),
        ("h A/P", WHEN, "6 P"),
        ("h a/p", 0.25, "6 a"),
        ("am/pm h", WHEN, "PM 6"),
        // Fractions of a second.
        ("mm:ss.0", 61.25 / 86_400.0, "01:01.3"),
        ("mm:ss.00", 61.25 / 86_400.0, "01:01.25"),
        ("h:mm:ss.000", 0.999_999_999_999, "0:00:00.000"),
        // The value is rounded to the smallest unit shown before it is split.
        ("h:mm:ss", 0.5 + 59.6 / 86_400.0, "12:01:00"),
        ("h:mm", 0.5 + 40.0 / 86_400.0, "12:00"),
        ("h m s", 0.999_999_999, "0 0 0"),
        // The 1900 date system.
        ("m/d/yyyy", 0.0, "1/0/1900"),
        ("m/d/yyyy", 60.0, "2/29/1900"),
        ("m/d/yyyy", 61.0, "3/1/1900"),
        ("yyyy-mm-dd", 2_958_465.0, "9999-12-31"),
        ("yyyy-mm-dd", 2_958_466.0, "########"),
        ("yyyy-mm-dd", -1.0, "########"),
        ("yyyy;@", -1.0, "########"),
        ("h:mm", -0.5, "########"),
    ]);
    let d04 = |code: &str, v: f64| format_value(&Value::Number(v), &NumberFormat::parse(code), DateSystem::D1904).text;
    assert_eq!(d04("m/d/yyyy", 0.0), "1/1/1904");
    assert_eq!(d04("m/d/yyyy", 46_302.0 - 1462.0), "10/7/2026");
    assert_eq!(d04("m/d/yyyy", 2_957_004.0), "########");
}

#[test]
fn elapsed_time() {
    table(&[
        ("[h]:mm", 1.5, "36:00"),
        ("[h]", 2.0, "48"),
        ("[hh]:mm", 0.125, "03:00"),
        ("[m]", 1.0 / 24.0, "60"),
        ("[mm]:ss", 1.0 / 24.0, "60:00"),
        ("[s]", 1.0 / 1440.0, "60"),
        ("[ss].00", 1.5 / 86_400.0, "01.50"),
        ("[h]:mm:ss", 100.0 / 24.0, "100:00:00"),
        ("[h]:mm", -1.5, "-36:00"),
        ("[h]:m:s.000", -0.085_462_963, "-2:3:4.000"),
        ("[h]", 1e10, "########"),
    ]);
}

#[test]
fn text_bool_error_empty_and_arrays() {
    let fmt = NumberFormat::parse("0.00;0;0;\"<\"@\">\"");
    let v = |x: &Value| format_value(x, &fmt, D00);
    let text = v(&Value::text("abc"));
    assert_eq!((text.text.as_str(), text.numeric), ("<abc>", false));
    // Booleans and errors ignore the format.
    assert_eq!((v(&Value::Bool(true)).text.as_str(), v(&Value::Bool(true)).numeric), ("TRUE", false));
    assert_eq!(v(&Value::Bool(false)).text, "FALSE");
    assert_eq!((v(&Value::Error(CellError::Div0)).text.as_str(), v(&Value::Error(CellError::Div0)).numeric), ("#DIV/0!", false));
    assert_eq!(v(&Value::Empty), Formatted::default());
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let f = v(&Value::Number(bad));
        assert_eq!((f.text.as_str(), f.numeric), ("#NUM!", false));
    }
    assert!(v(&Value::Number(1.0)).numeric);
    let array = Value::from(Array::new(1, 2, vec![Value::Number(2.0), Value::Number(3.0)]).unwrap());
    assert_eq!(v(&array).text, "2.00");
    // Text is shown as is under a format without a text section.
    for code in ["0.00", "General", "yyyy", "0;0;0"] {
        let f = format_value(&Value::text("x y"), &NumberFormat::parse(code), D00);
        assert_eq!((f.text.as_str(), f.numeric), ("x y", false), "{code}");
    }
    // `@` shows a number as General text.
    table(&[("@", 12.5, "12.5"), ("@\"x\"", -3.0, "-3"), ("@", 1.0 / 3.0, "0.333333333")]);
    let at = format_value(&Value::text("x"), &NumberFormat::parse("\"(\"@\")\" @"), D00);
    assert_eq!(at.text, "(x) x");
}

#[test]
fn general_inside_a_code() {
    table(&[
        ("General\" kg\"", -2.5, "-2.5 kg"),
        ("\"v\"General", 3.0, "v3"),
        ("General;General", -2.5, "2.5"),
        ("General;(General)", -2.5, "(2.5)"),
        ("GENERAL", 1e11, "1E+11"),
        (" general ", 1.5, "1.5"),
    ]);
}
