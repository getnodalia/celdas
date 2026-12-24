//! The text body of a shape Celdas writes itself: paragraphs, runs and insets.

use std::fmt::Write as _;

use celdas_model::{ShapeFormat, TextRun, Theme};

use super::color_xml;
use crate::xml::{esc, esc_attr};

/// The `a:bodyPr` attributes of the space around a shape's text.
pub fn insets(f: &ShapeFormat) -> String {
    let Some(ins) = f.insets else { return String::new() };
    let e = |v: f32| if v.is_finite() { (f64::from(v.clamp(0.0, 1000.0)) * 12700.0).round() as u32 } else { 0 };
    format!(" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"{}\"", e(ins[0]), e(ins[1]), e(ins[2]), e(ins[3]))
}

/// The paragraphs of `text`, one per line, each with `ppr` as its properties and its runs' own
/// formatting while the runs still cover the text.
pub fn paragraphs(s: &mut String, text: &str, f: &ShapeFormat, ppr: &str, theme: &Theme) {
    let whole = TextRun { chars: text.chars().count(), bold: f.bold, italic: f.italic, size: f.font_size, color: f.text_color, ..Default::default() };
    let covered = f.runs.iter().fold(0usize, |n, r| n.saturating_add(r.chars)) == whole.chars;
    let own: Vec<TextRun> = if covered {
        f.runs.iter().map(|r| TextRun { size: r.size.or(whole.size), color: r.color.or(whole.color), ..r.clone() }).collect()
    } else {
        vec![]
    };
    let mut runs = if own.is_empty() { std::slice::from_ref(&whole) } else { &own[..] }.iter();
    let mut run = runs.next().unwrap_or(&whole);
    let mut left = run.chars;
    // Takes `n` characters off the runs' lengths, handing out each stretch with its run.
    let mut take = |mut n: usize, out: &mut dyn FnMut(usize, &TextRun)| {
        while n > 0 {
            while left == 0 {
                let Some(next) = runs.next() else { return out(n, run) };
                run = next;
                left = run.chars;
            }
            let k = n.min(left);
            out(k, run);
            left -= k;
            n -= k;
        }
    };
    let props = |run: &TextRun, tag: &str| {
        let (attrs, body) = run_props(f, run, theme);
        if body.is_empty() { format!("<a:{tag} lang=\"en-US\"{attrs}/>") } else { format!("<a:{tag} lang=\"en-US\"{attrs}>{body}</a:{tag}>") }
    };
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            // The line break belongs to the run before it.
            take(1, &mut |_, _| {});
        }
        let _ = write!(s, "<a:p>{ppr}");
        if line.is_empty() {
            s.push_str(&props(&whole, "endParaRPr"));
        }
        let mut chars = line.chars();
        take(line.chars().count(), &mut |n, run| {
            let part: String = chars.by_ref().take(n).collect();
            let _ = write!(s, "<a:r>{}<a:t>{}</a:t></a:r>", props(run, "rPr"), esc(&part));
        });
        s.push_str("</a:p>");
    }
}

/// A text run's `a:rPr` attributes (size, bold, italic, underline, strikethrough) and children in schema order (outline,
/// fill, typeface).
fn run_props(f: &ShapeFormat, run: &TextRun, theme: &Theme) -> (String, String) {
    let mut attrs = String::new();
    if let Some(sz) = run.size.filter(|v| v.is_finite()) {
        let _ = write!(attrs, " sz=\"{}\"", (sz.clamp(1.0, 4000.0) * 100.0).round() as u32);
    }
    if run.bold {
        attrs.push_str(" b=\"1\"");
    }
    if run.italic {
        attrs.push_str(" i=\"1\"");
    }
    if run.underline {
        attrs.push_str(" u=\"sng\"");
    }
    if run.strike {
        attrs.push_str(" strike=\"sngStrike\"");
    }
    let mut body = String::new();
    if let Some((c, w)) = &f.text_outline
        && let Some(c) = color_xml(c, theme)
    {
        let emu = (w.clamp(0.0, 100.0) * 12700.0).round() as u32;
        let _ = write!(body, "<a:ln w=\"{emu}\"><a:solidFill>{c}</a:solidFill></a:ln>");
    }
    if let Some(c) = run.color.as_ref().and_then(|c| color_xml(c, theme)) {
        let _ = write!(body, "<a:solidFill>{c}</a:solidFill>");
    }
    if let Some(c) = f.text_shadow.as_ref().and_then(|c| color_xml(c, theme)) {
        let _ = write!(
            body,
            "<a:effectLst><a:outerShdw blurRad=\"38100\" dist=\"38100\" dir=\"2700000\" algn=\"tl\" rotWithShape=\"0\">{c}</a:outerShdw></a:effectLst>"
        );
    }
    if let Some(font) = &f.font {
        let _ = write!(body, "<a:latin typeface=\"{}\"/>", esc_attr(font));
    }
    (attrs, body)
}
