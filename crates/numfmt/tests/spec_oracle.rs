// Differential check: `tests/data/spec_oracle.tsv` records what format codes showed before the
// rewrite, through the public API. It was recorded once and is not re-recorded: a row changes only
// with a deliberate, listed change of behaviour. Spec: provenance/specs/celdas/numfmt.md.
//
// Columns: region, date system, code, value (`'` starts a text value), text, colour, fill
// (character and byte position), numeric. `\\`, `\t` and `\n` are escaped.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use celdas_core::date::DateSystem;
use celdas_core::{Value, region};
use celdas_numfmt::{NumberFormat, format_value};

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next().expect("escape") {
                't' => '\t',
                'n' => '\n',
                other => other,
            },
            other => other,
        });
    }
    out
}

#[test]
fn recorded_renderings() {
    let data = include_str!("data/spec_oracle.tsv");
    let mut failures = Vec::new();
    let mut rows = 0;
    for line in data.lines() {
        rows += 1;
        let cols: Vec<&str> = line.split('\t').collect();
        let [tag, system, code, value, text, color, fill, numeric] = cols[..] else { panic!("row {rows}: {line}") };
        let code = unescape(code);
        let value = match value.strip_prefix('\'') {
            Some(t) => Value::text(t),
            None => Value::Number(value.parse().unwrap()),
        };
        let system = if system == "1904" { DateSystem::D1904 } else { DateSystem::D1900 };
        let got = region::with(region::lookup(tag), || format_value(&value, &NumberFormat::parse(&code), system));
        let got_color = got.color.map(|c| format!("{c:?}")).unwrap_or_default();
        let got_fill = got.fill.map(|(c, at)| format!("{c}{at}")).unwrap_or_default();
        let same = got.text == unescape(text) && got_color == color && got_fill == fill && u8::from(got.numeric).to_string() == numeric;
        if !same {
            failures.push(format!("{tag} {code:?} {value:?}: got {:?} {got_color:?} {got_fill:?}, want {text:?} {color:?} {fill:?}", got.text));
        }
    }
    assert_eq!(rows, 7876, "rows were added or removed");
    assert!(failures.is_empty(), "{} of {rows} rows differ, first ones: {:#?}", failures.len(), &failures[..failures.len().min(40)]);
}
