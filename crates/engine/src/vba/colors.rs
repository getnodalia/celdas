// SPDX-License-Identifier: MIT OR Apache-2.0
//! Colours as a macro names them: `Color`, `ColorIndex` (the 56-colour palette), `ThemeColor` and
//! `TintAndShade`, for fonts, fills and lines.

use celdas_core::color::indexed_color;
use celdas_model::{Color, Fill, PatternType, Style, Theme, style::apply_tint};
use celdas_vba::{Value, VbError};

use super::host::{ExcelHost, engine_err};
use super::objects::{Styled, X, XObj};

type Result<T> = std::result::Result<T, VbError>;

const AUTOMATIC: i32 = -4105;
const NONE: i32 = -4142;
const WHITE: i32 = 0xFF_FFFF;

/// A colour as VBA holds it (`RGB(r, g, b)`: blue in the high byte).
pub(super) fn color_of(v: i64) -> Color {
    Color::rgb((v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8)
}

fn long_of([r, g, b]: [u8; 3]) -> i32 {
    i32::from(r) | i32::from(g) << 8 | i32::from(b) << 16
}

/// The number `.Color` reads; `auto` for an automatic colour.
pub(super) fn vba_color(c: Color, theme: &Theme, auto: i32) -> Value {
    Value::Long(c.resolve(theme).map_or(auto, long_of))
}

/// The place in the 56-colour palette closest to a colour, as `ColorIndex` reads it.
fn nearest_index(rgb: [u8; 3]) -> i32 {
    let far = |i: u8| {
        let p = indexed_color(i).unwrap_or_default();
        p.iter().zip(rgb).map(|(a, b)| (i32::from(*a) - i32::from(b)).pow(2)).sum::<i32>()
    };
    i32::from((1..=56u8).min_by_key(|i| far(*i)).unwrap_or(1))
}

/// What one of the colour properties was set to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Paint {
    Fixed(Color),
    Tint(i16),
}

impl Paint {
    /// Reads an assignment to property `name` (`color`, `colorindex`, `themecolor`, `tintandshade`).
    pub(super) fn read(name: &str, v: &Value) -> Result<Paint> {
        let bad = || VbError::app(format!("Unable to set the {name} property: the value isn't one of its colours"));
        Ok(match name {
            "colorindex" => match v.to_i32()? {
                AUTOMATIC | NONE | 0 => Paint::Fixed(Color::Auto),
                n => {
                    let [r, g, b] = u8::try_from(n).ok().and_then(indexed_color).ok_or_else(bad)?;
                    Paint::Fixed(Color::rgb(r, g, b))
                }
            },
            "themecolor" => {
                let slot = u8::try_from(v.to_i32()?).ok().filter(|n| (1..=12).contains(n)).ok_or_else(bad)?;
                Paint::Fixed(Color::Theme(slot - 1, 0))
            }
            "tintandshade" => {
                let t = v.to_f64()?;
                if !(-1.0..=1.0).contains(&t) {
                    return Err(bad());
                }
                Paint::Tint((t * 1000.0).round() as i16)
            }
            _ => Paint::Fixed(color_of(v.to_i64()?)),
        })
    }

    /// `old` with the assignment made; `auto` is what an automatic colour is a shade of.
    pub(super) fn apply(self, old: Color, auto: Option<u8>) -> Color {
        match (self, old) {
            (Paint::Fixed(c), _) => c,
            (Paint::Tint(t), Color::Theme(i, _)) => Color::Theme(i, t),
            (Paint::Tint(0), old) => old,
            (Paint::Tint(t), Color::Rgb(v)) => {
                let [r, g, b] = apply_tint([(v >> 16) as u8, (v >> 8) as u8, v as u8], f64::from(t) / 1000.0);
                Color::rgb(r, g, b)
            }
            (Paint::Tint(t), Color::Auto) => auto.map_or(Color::Auto, |i| Color::Theme(i, t)),
        }
    }
}

/// Reads colour property `name` of `c`. `auto` is what `Color` and `ColorIndex` say of an automatic one.
pub(super) fn read_color(name: &str, c: Color, theme: &Theme, auto: (i32, i32)) -> Value {
    match name {
        "colorindex" => Value::Long(c.resolve(theme).map_or(auto.1, nearest_index)),
        "themecolor" => match c {
            Color::Theme(i, _) => Value::Long(i32::from(i) + 1),
            _ => Value::Null,
        },
        "tintandshade" => match c {
            Color::Theme(_, t) => Value::Double(f64::from(t) / 1000.0),
            _ => Value::Double(0.0),
        },
        _ => vba_color(c, theme, auto.0),
    }
}

pub(super) fn is_color(name: &str) -> bool {
    matches!(name, "color" | "colorindex" | "themecolor" | "tintandshade")
}

/// `XlPattern`.
const PATTERNS: [(i32, PatternType); 19] = [
    (NONE, PatternType::None),
    (1, PatternType::Solid),
    (-4125, PatternType::Gray50),
    (-4126, PatternType::Gray75),
    (-4124, PatternType::Gray25),
    (17, PatternType::Gray125),
    (18, PatternType::Gray0625),
    (-4128, PatternType::DarkHorizontal),
    (-4166, PatternType::DarkVertical),
    (-4121, PatternType::DarkDown),
    (-4162, PatternType::DarkUp),
    (9, PatternType::DarkGrid),
    (10, PatternType::DarkTrellis),
    (11, PatternType::LightHorizontal),
    (12, PatternType::LightVertical),
    (13, PatternType::LightDown),
    (14, PatternType::LightUp),
    (15, PatternType::LightGrid),
    (16, PatternType::LightTrellis),
];

fn plain(p: PatternType) -> bool {
    matches!(p, PatternType::None | PatternType::Solid)
}

/// The colour of the cell (`face`) or of the lines over it. A solid fill keeps the first in `fg`;
/// a pattern draws its lines in `fg` over `bg`.
fn part(f: &mut Fill, face: bool) -> &mut Color {
    if plain(f.pattern) == face { &mut f.fg } else { &mut f.bg }
}

fn set_pattern(f: &mut Fill, p: PatternType) {
    if p == PatternType::None {
        *f = Fill::default();
        return;
    }
    if plain(f.pattern) != plain(p) {
        std::mem::swap(&mut f.fg, &mut f.bg);
    }
    f.pattern = p;
}

fn paint_face(f: &mut Fill, p: Paint) {
    match p {
        Paint::Fixed(Color::Auto) => *f = Fill::default(),
        // A shade of no fill is still no fill.
        Paint::Tint(_) if f.pattern == PatternType::None => {}
        _ => {
            if f.pattern == PatternType::None {
                f.pattern = PatternType::Solid;
            }
            let c = part(f, true);
            *c = p.apply(*c, None);
        }
    }
}

impl ExcelHost<'_> {
    pub(super) fn theme(&mut self, book: usize) -> Result<Theme> {
        Ok(self.session(book)?.doc().map_err(engine_err)?.wb.theme.clone())
    }

    /// `Font.Color` and the other ways to say it.
    pub(super) fn font_color(&mut self, of: &Styled, name: &str, assign: Option<Value>) -> Result<Value> {
        let Some(v) = assign else {
            let c = self.style_of(of)?.font.color;
            let theme = self.theme(of.book())?;
            // Automatic text is Text 1 of the theme.
            return Ok(match (name, c) {
                ("themecolor", Color::Auto) => Value::Long(2),
                _ => read_color(name, c, &theme, (0, AUTOMATIC)),
            });
        };
        let p = Paint::read(name, &v)?;
        self.restyle_any(of, move |st| st.font.color = p.apply(st.font.color, Some(1))).map(|()| Value::Empty)
    }

    pub(super) fn interior_member(&mut self, of: &Styled, name: &str, assign: Option<Value>) -> Result<Value> {
        if let Some(r) = of.several() {
            return self.each_area(r, assign, |h, one, v| h.interior_member(&Styled::Cells(one.clone()), name, v));
        }
        // The colour of the pattern goes by the same names with `Pattern` in front.
        let (face, what) = match name.strip_prefix("pattern") {
            Some(rest) if is_color(rest) => (false, rest),
            _ => (true, name),
        };
        if !is_color(what) && what != "pattern" {
            return Err(VbError::no_member(name));
        }
        let Some(v) = assign else {
            let mut f = self.style_of(of)?.fill;
            if what == "pattern" {
                return Ok(Value::Long(PATTERNS.iter().find(|(_, p)| *p == f.pattern).map_or(NONE, |(n, _)| *n)));
            }
            let theme = self.theme(of.book())?;
            let auto = match (face, f.pattern) {
                (true, PatternType::None) => (WHITE, NONE),
                (true, _) => (WHITE, AUTOMATIC),
                (false, PatternType::None) => (0, NONE),
                (false, _) => (0, AUTOMATIC),
            };
            return Ok(read_color(what, *part(&mut f, face), &theme, auto));
        };
        if what == "pattern" {
            let n = v.to_i32()?;
            // xlPatternAutomatic leaves the choice to Excel, which is no pattern over the colour.
            let p = if n == AUTOMATIC { Some(PatternType::Solid) } else { PATTERNS.iter().find(|(i, _)| *i == n).map(|(_, p)| *p) };
            let p = p.ok_or_else(|| VbError::app("Unable to set the Pattern property of the Interior class"))?;
            return self.restyle_any(of, move |st: &mut Style| set_pattern(&mut st.fill, p)).map(|()| Value::Empty);
        }
        let p = Paint::read(what, &v)?;
        self.restyle_any(of, move |st: &mut Style| {
            if face {
                paint_face(&mut st.fill, p);
            } else if st.fill.pattern != PatternType::None {
                let c = part(&mut st.fill, false);
                *c = p.apply(*c, None);
            }
        })
        .map(|()| Value::Empty)
    }

    /// The style of the first cell, or the one a rule gives.
    pub(super) fn style_of(&mut self, of: &Styled) -> Result<Style> {
        match of {
            Styled::Cells(r) => self.first_style(r),
            Styled::Rule(k) => self.rule_style(k),
        }
    }

    pub(super) fn restyle_any(&mut self, of: &Styled, f: impl Fn(&mut Style)) -> Result<()> {
        match of {
            Styled::Cells(r) => self.restyle(r, f),
            Styled::Rule(k) => self.edit_rule_style(k, f),
        }
    }

    /// The object for the font, fill or borders of `of`.
    pub(super) fn look(&self, of: Styled, name: &str) -> Value {
        X::value(match name {
            "font" => XObj::Font(of),
            "interior" => XObj::Interior(of),
            _ => XObj::Borders(of, None),
        })
    }
}
