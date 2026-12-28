//! `styles.xml`: reading cell formats and differential formats into model styles, and writing
//! the workbook's style table.

mod codec;

use std::collections::HashMap;
use std::fmt::Write as _;

use celdas_model::style::{DxfStated, Protection};
use celdas_model::{
    Alignment, BorderLine, BorderStyle, Borders, Color, Fill, Font, HAlign, NumFmt, PatternType, ReadingOrder, Style, Underline, VAlign, VertAlign,
    Workbook,
};

use crate::tables::{INDEXED, builtin_format, builtin_id};
use crate::xml::{El, esc_attr, num};
pub(crate) use codec::StyleValue;

// ---------------------------------------------------------------- reading

/// Longest font name kept, in characters (Excel's own limit is 31).
pub const MAX_FONT_NAME_CHARS: usize = 255;

/// Styles read from a file.
#[derive(Debug, Default)]
pub struct StylesIn {
    /// Cell formats (`cellXfs`) in file order.
    pub xfs: Vec<Style>,
    /// Differential formats (`dxfs`) in file order.
    pub dxfs: Vec<Style>,
    pub palette: Vec<u32>,
    /// Named cell styles (`cellStyles` with their `cellStyleXfs`).
    pub named: Vec<(String, Style)>,
    /// Custom number formats (`numFmts`) by id.
    pub num_fmts: HashMap<u32, String>,
}

pub fn read_color(e: &El, palette: &[u32]) -> Color {
    if e.flag("auto", false) {
        return Color::Auto;
    }
    if let Some(rgb) = e.attr("rgb") {
        return nodalia_sheet::styles::argb(rgb).map_or(Color::Auto, |value| Color::Rgb(value & 0x00ff_ffff));
    }
    if let Some(t) = e.attr_u32("theme") {
        if t > 11 {
            return Color::Auto;
        }
        let tint = e.attr_f64("tint").map(|v| (v * 1000.0).round().clamp(-1000.0, 1000.0) as i16).unwrap_or(0);
        return Color::Theme(t as u8, tint);
    }
    if let Some(i) = e.attr_u32("indexed") {
        return palette.get(i as usize).map(|&c| Color::Rgb(c)).unwrap_or(Color::Auto);
    }
    Color::Auto
}

fn opt_color(e: Option<&El>, palette: &[u32]) -> Color {
    e.map(|e| read_color(e, palette)).unwrap_or(Color::Auto)
}

/// `<b/>`-style boolean property elements: present means true unless `val` says otherwise.
fn bool_prop(e: &El, name: &str) -> bool {
    e.child(name).is_some_and(|c| c.flag("val", true))
}

const DEFAULT_FONT_FAMILY: u8 = 2;
const MAX_FONT_FAMILY: u8 = 14;

pub fn read_font(e: &El, palette: &[u32]) -> Font {
    let mut f = Font::default();
    if let Some(n) = e.child("name").or_else(|| e.child("rFont")).and_then(|n| n.attr("val")) {
        // Every cell format that uses the font copies its name: keep it short.
        f.name = match n.char_indices().nth(MAX_FONT_NAME_CHARS) {
            Some((at, _)) => n.get(..at).unwrap_or_default().to_string(),
            None => n.to_string(),
        };
    }
    if let Some(sz) = e.child("sz").and_then(|s| s.attr_f64("val")) {
        f.size = sz.clamp(1.0, 409.0) as f32;
    }
    f.bold = bool_prop(e, "b");
    f.italic = bool_prop(e, "i");
    f.strike = bool_prop(e, "strike");
    if let Some(u) = e.child("u") {
        f.underline = u.attr("val").and_then(Underline::from_xml).unwrap_or(Underline::Single);
    }
    f.vert = e.child_val("vertAlign").and_then(VertAlign::from_xml).unwrap_or_default();
    f.charset = e.child("charset").and_then(|c| c.attr_u32("val")).and_then(|v| u8::try_from(v).ok());
    f.family = e
        .child("family")
        .and_then(|c| c.attr_u32("val"))
        .and_then(|v| u8::try_from(v).ok())
        .filter(|v| *v <= MAX_FONT_FAMILY && *v != DEFAULT_FONT_FAMILY);
    f.minor = e.child_val("scheme") == Some("minor");
    f.color = opt_color(e.child("color"), palette);
    // Text 1 (dk1) is what "automatic" font colour means in practice.
    if f.color == Color::Theme(1, 0) {
        f.color = Color::Auto;
    }
    f
}

/// A `<fill>`. In differential formats a solid fill's colour is the *background* colour and the
/// pattern type may be omitted.
pub fn read_fill(e: &El, palette: &[u32], dxf: bool) -> Fill {
    if let Some(p) = e.child("patternFill") {
        let fg = opt_color(p.child("fgColor"), palette);
        let bg = opt_color(p.child("bgColor"), palette);
        let pt = p.attr("patternType");
        if dxf && (pt.is_none() || pt == Some("solid")) {
            let c = if bg != Color::Auto { bg } else { fg };
            if c == Color::Auto && pt.is_none() {
                return Fill::default();
            }
            return Fill::solid(c);
        }
        let pattern = pt.and_then(PatternType::from_xml).unwrap_or_default();
        if pattern == PatternType::None {
            return Fill::default();
        }
        return Fill { pattern, fg, bg };
    }
    if let Some(g) = e.child("gradientFill") {
        // Approximated by the first stop's colour.
        if let Some(c) = g.kids("stop").next().and_then(|s| s.child("color")) {
            return Fill::solid(read_color(c, palette));
        }
    }
    Fill::default()
}

fn read_line(e: Option<&El>, palette: &[u32]) -> BorderLine {
    let Some(e) = e else { return BorderLine::default() };
    let style = e.attr("style").and_then(BorderStyle::from_xml).unwrap_or_default();
    if style == BorderStyle::None {
        return BorderLine::default();
    }
    BorderLine { style, color: opt_color(e.child("color"), palette) }
}

pub fn read_border(e: &El, palette: &[u32]) -> Borders {
    let diag = read_line(e.child("diagonal"), palette);
    Borders {
        left: read_line(e.child("left").or_else(|| e.child("start")), palette),
        right: read_line(e.child("right").or_else(|| e.child("end")), palette),
        top: read_line(e.child("top"), palette),
        bottom: read_line(e.child("bottom"), palette),
        diag_down: if e.flag("diagonalDown", false) { diag } else { BorderLine::default() },
        diag_up: if e.flag("diagonalUp", false) { diag } else { BorderLine::default() },
    }
}

fn read_alignment(a: &El) -> Alignment {
    let angle = a.attr_u32("textRotation").and_then(|n| u8::try_from(n).ok()).unwrap_or_default();
    Alignment {
        h: a.attr("horizontal").and_then(HAlign::from_xml).unwrap_or_default(),
        v: a.attr("vertical").and_then(VAlign::from_xml).unwrap_or_default(),
        wrap: a.flag("wrapText", false),
        shrink: a.flag("shrinkToFit", false),
        indent: a.attr_u32("indent").unwrap_or(0).min(250) as u8,
        rotation: nodalia_sheet::styles::rotation(angle),
        reading_order: match a.attr_u32("readingOrder") {
            Some(0) => Some(ReadingOrder::Context),
            Some(1) => Some(ReadingOrder::LeftToRight),
            Some(2) => Some(ReadingOrder::RightToLeft),
            _ => None,
        },
    }
}

fn read_protection(p: &El) -> Protection {
    Protection { locked: p.flag("locked", true), hidden: p.flag("hidden", false) }
}

/// Per-workbook lookup. Only materialize codes when referenced, including
/// built-ins. An unrecognized id must not add another cache entry.
struct Formats<'a> {
    codes: &'a HashMap<u32, String>,
    cache: HashMap<u32, NumFmt>,
}

impl Formats<'_> {
    fn get(&mut self, id: u32) -> NumFmt {
        if let Some(fmt) = self.cache.get(&id) {
            return fmt.clone();
        }
        let Some(code) = self.codes.get(&id).map(String::as_str).or_else(|| builtin_format(id)) else {
            return NumFmt::default();
        };
        let fmt = NumFmt::new(code);
        self.cache.insert(id, fmt.clone());
        fmt
    }
}

struct Components {
    fonts: Vec<Font>,
    fills: Vec<Fill>,
    borders: Vec<Borders>,
}

impl Components {
    /// Resolve named formats first. A cell can then inherit a whole group,
    /// replace it, or reset it with index zero. There is no recursive lookup.
    fn resolve(&self, xf: &El, parent: Option<&Style>, formats: &mut Formats<'_>, checkboxes: &[bool]) -> Style {
        let local = |flag| parent.is_none() || xf.flag(flag, true);
        let id = |flag, key| if local(flag) { xf.attr_u32(key) } else { None };
        let font = id("applyFont", "fontId")
            .and_then(|n| self.fonts.get(n as usize))
            .or_else(|| parent.map(|p| &p.font))
            .or_else(|| self.fonts.first())
            .cloned()
            .unwrap_or_default();
        let fill_id = id("applyFill", "fillId");
        let fill = fill_id.and_then(|n| self.fills.get(n as usize)).copied().or_else(|| parent.map(|p| p.fill)).unwrap_or_default();
        let borders = id("applyBorder", "borderId")
            .and_then(|n| self.borders.get(n as usize))
            .copied()
            .or_else(|| parent.map(|p| p.borders))
            .unwrap_or_default();
        let num_fmt = if crate::feature_bags::xf_is_checkbox(xf, checkboxes) {
            NumFmt::new("checkbox")
        } else if let Some(n) = id("applyNumberFormat", "numFmtId") {
            formats.get(n)
        } else if let Some(base) = parent {
            base.num_fmt.clone()
        } else {
            formats.get(0)
        };
        let alignment = xf.child("alignment").filter(|_| local("applyAlignment"));
        let align = alignment.map(read_alignment).or_else(|| parent.map(|p| p.align)).unwrap_or_default();
        let protection = xf
            .child("protection")
            .filter(|_| local("applyProtection"))
            .map(read_protection)
            .or_else(|| parent.map(|p| p.protection))
            .unwrap_or_default();
        Style { font, fill, borders, num_fmt, align, protection, ..Style::default() }
    }
}

/// `checkboxes`: for each `xfComplement` index, whether it is a checkbox (see
/// [`crate::feature_bags::checkbox_complements`]); empty when the file has no feature property bags.
/// `minor_font`: the theme's body font, which fonts with `<scheme val="minor"/>` follow.
pub fn read_styles(root: &El, checkboxes: &[bool], minor_font: &str) -> StylesIn {
    let mut palette: Vec<u32> = INDEXED.to_vec();
    if let Some(ix) = root.path(&["colors", "indexedColors"]) {
        let custom: Vec<u32> = ix
            .kids("rgbColor")
            .map(|c| match read_color(c, &INDEXED) {
                Color::Rgb(v) => v,
                _ => 0,
            })
            .collect();
        if !custom.is_empty() {
            palette = custom;
        }
    }
    let mut fmts = HashMap::new();
    if let Some(n) = root.child("numFmts") {
        for f in n.kids("numFmt") {
            if let (Some(id), Some(code)) = (f.attr_u32("numFmtId"), f.attr("formatCode")) {
                fmts.insert(id, code.to_string());
            }
        }
    }
    let mut formats = Formats { codes: &fmts, cache: HashMap::new() };
    // The scheme link only means something on a font in the body face; elsewhere it stays as a new font has it.
    let body_font = |e: &El| {
        let mut f = read_font(e, &palette);
        f.minor |= f.name != minor_font;
        f
    };
    let fonts: Vec<Font> = root.child("fonts").map(|f| f.kids("font").map(body_font).collect()).unwrap_or_default();
    let fills: Vec<Fill> = root.child("fills").map(|f| f.kids("fill").map(|e| read_fill(e, &palette, false)).collect()).unwrap_or_default();
    let borders: Vec<Borders> = root.child("borders").map(|f| f.kids("border").map(|e| read_border(e, &palette)).collect()).unwrap_or_default();
    let components = Components { fonts, fills, borders };
    let mut style_xfs = Vec::new();
    if let Some(list) = root.child("cellStyleXfs") {
        for xf in list.kids("xf") {
            style_xfs.push(components.resolve(xf, None, &mut formats, &[]));
        }
    }
    let mut xfs = Vec::new();
    if let Some(list) = root.child("cellXfs") {
        for xf in list.kids("xf") {
            let parent = xf.attr_u32("xfId").and_then(|i| style_xfs.get(i as usize));
            xfs.push(components.resolve(xf, parent, &mut formats, checkboxes));
        }
    }
    let mut named = Vec::new();
    if let Some(cs) = root.child("cellStyles") {
        for c in cs.kids("cellStyle") {
            if let (Some(name), Some(s)) = (c.attr("name"), c.attr_u32("xfId").and_then(|i| style_xfs.get(i as usize)))
                && name != "Normal"
            {
                named.push((name.to_string(), s.clone()));
            }
        }
    }
    // Inline dxf format codes are interned: a code repeated by many dxfs is one allocation.
    let mut inline_fmts = HashMap::new();
    let mut dxfs = Vec::new();
    if let Some(list) = root.child("dxfs") {
        for dxf in list.kids("dxf") {
            dxfs.push(read_dxf(dxf, &palette, &mut formats, &mut inline_fmts));
        }
    }
    StylesIn { xfs, dxfs, palette, named, num_fmts: fmts }
}

/// One differential format (`dxf`): the style it sets over a cell's own.
fn read_dxf<'a>(x: &'a El, palette: &[u32], formats: &mut Formats<'_>, inline_fmts: &mut HashMap<&'a str, NumFmt>) -> Style {
    let mut s = Style::default();
    if let Some(e) = x.child("font") {
        let f = read_font(e, palette);
        // Differential fonts rarely name a face; unless stated, keep the default face and size.
        let has_size = e.child("sz").and_then(|n| n.attr_f64("val")).is_some();
        let has_name = e.child("name").and_then(|n| n.attr("val")).is_some();
        let name = if has_name { f.name.clone() } else { s.font.name.clone() };
        let size = if has_size { f.size } else { s.font.size };
        let def = Font::default();
        let st = &mut s.dxf_stated;
        st.bold = e.child("b").is_some() && !f.bold;
        st.italic = e.child("i").is_some() && !f.italic;
        st.strike = e.child("strike").is_some() && !f.strike;
        st.underline = e.child("u").is_some() && f.underline == Underline::None;
        st.size = has_size && size == def.size;
        st.name = has_name && name == def.name;
        st.scheme = e.child_val("scheme").map(str::to_string);
        // A differential font's scheme is in `dxf_stated`.
        s.font = Font { name, size, minor: s.font.minor, ..f };
    }
    if let Some(n) = x.child("numFmt") {
        if let Some(code) = n.attr("formatCode") {
            s.num_fmt = inline_fmts.entry(code).or_insert_with(|| NumFmt::new(code)).clone();
        } else if let Some(id) = n.attr_u32("numFmtId") {
            s.num_fmt = formats.get(id);
        }
    }
    if let Some(f) = x.child("fill") {
        s.fill = read_fill(f, palette, true);
    }
    if let Some(b) = x.child("border") {
        s.borders = read_border(b, palette);
    }
    if let Some(a) = x.child("alignment") {
        s.align = read_alignment(a);
    }
    if let Some(p) = x.child("protection") {
        s.protection = read_protection(p);
        s.dxf_stated.protection = s.protection == Protection::default();
    }
    s
}

// ---------------------------------------------------------------- writing

pub fn color_attrs(c: &Color) -> String {
    match *c {
        Color::Auto => "auto=\"1\"".into(),
        Color::Rgb(v) => format!("rgb=\"FF{:06X}\"", v & 0xFFFFFF),
        Color::Theme(i, t) => {
            if t == 0 {
                format!("theme=\"{i}\"")
            } else {
                format!("theme=\"{i}\" tint=\"{}\"", num(t as f64 / 1000.0))
            }
        }
    }
}

/// `minor`: the font follows the theme's body font (`<scheme val="minor"/>`). `dxf`: a
/// differential format's font, which writes only what it states.
fn font_xml(f: &Font, dxf: Option<&DxfStated>, minor: bool) -> String {
    let stated = dxf.cloned().unwrap_or_default();
    let mut s = String::from("<font>");
    for (on, said, tag) in [(f.bold, stated.bold, "b"), (f.italic, stated.italic, "i"), (f.strike, stated.strike, "strike")] {
        if on {
            let _ = write!(s, "<{tag}/>");
        } else if said {
            let _ = write!(s, "<{tag} val=\"0\"/>");
        }
    }
    if f.underline == Underline::Single {
        s.push_str("<u/>");
    } else if stated.underline || f.underline != Underline::None {
        let _ = write!(s, "<u val=\"{}\"/>", f.underline.xml_name());
    }
    if f.vert != VertAlign::Baseline {
        let _ = write!(s, "<vertAlign val=\"{}\"/>", f.vert.xml_name());
    }
    let def = Font::default();
    if dxf.is_none() || stated.size || f.size != def.size {
        let _ = write!(s, "<sz val=\"{}\"/>", num(f.size as f64));
    }
    if f.color != Color::Auto {
        let _ = write!(s, "<color {}/>", color_attrs(&f.color));
    } else if dxf.is_none() {
        s.push_str("<color theme=\"1\"/>");
    }
    if dxf.is_none() {
        let family = f.family.filter(|v| *v <= MAX_FONT_FAMILY).unwrap_or(DEFAULT_FONT_FAMILY);
        let _ = write!(s, "<name val=\"{}\"/><family val=\"{family}\"/>", esc_attr(&f.name));
        if let Some(charset) = f.charset {
            let _ = write!(s, "<charset val=\"{charset}\"/>");
        }
        if minor {
            s.push_str("<scheme val=\"minor\"/>");
        }
    } else {
        if stated.name || f.name != def.name {
            let _ = write!(s, "<name val=\"{}\"/>", esc_attr(&f.name));
        }
        if let Some(sc) = &stated.scheme {
            let _ = write!(s, "<scheme val=\"{}\"/>", esc_attr(sc));
        }
    }
    s.push_str("</font>");
    s
}

fn fill_xml(f: &Fill, dxf: bool) -> String {
    if f.pattern == PatternType::None {
        return "<fill><patternFill patternType=\"none\"/></fill>".into();
    }
    if dxf && f.pattern == PatternType::Solid {
        let c = color_attrs(&f.fg);
        return format!("<fill><patternFill patternType=\"solid\"><fgColor {c}/><bgColor {c}/></patternFill></fill>");
    }
    let mut s = format!("<fill><patternFill patternType=\"{}\">", f.pattern.xml_name());
    if f.fg != Color::Auto {
        let _ = write!(s, "<fgColor {}/>", color_attrs(&f.fg));
    } else if f.pattern != PatternType::Gray125 {
        s.push_str("<fgColor indexed=\"64\"/>");
    }
    if f.bg != Color::Auto {
        let _ = write!(s, "<bgColor {}/>", color_attrs(&f.bg));
    } else {
        s.push_str("<bgColor indexed=\"64\"/>");
    }
    s.push_str("</patternFill></fill>");
    s
}

fn line_xml(tag: &str, l: &BorderLine) -> String {
    if l.is_none() {
        return format!("<{tag}/>");
    }
    let color = if l.color == Color::Auto { "<color indexed=\"64\"/>".to_string() } else { format!("<color {}/>", color_attrs(&l.color)) };
    format!("<{tag} style=\"{}\">{color}</{tag}>", l.style.xml_name())
}

fn border_xml(b: &Borders) -> String {
    let mut s = String::from("<border");
    if !b.diag_up.is_none() {
        s.push_str(" diagonalUp=\"1\"");
    }
    if !b.diag_down.is_none() {
        s.push_str(" diagonalDown=\"1\"");
    }
    s.push('>');
    s.push_str(&line_xml("left", &b.left));
    s.push_str(&line_xml("right", &b.right));
    s.push_str(&line_xml("top", &b.top));
    s.push_str(&line_xml("bottom", &b.bottom));
    let diag = if !b.diag_down.is_none() { b.diag_down } else { b.diag_up };
    s.push_str(&line_xml("diagonal", &diag));
    s.push_str("</border>");
    s
}

fn alignment_xml(a: &Alignment) -> Option<String> {
    if *a == Alignment::default() {
        return None;
    }
    let mut s = String::from("<alignment");
    if a.h != HAlign::General {
        let _ = write!(s, " horizontal=\"{}\"", a.h.xml_name());
    }
    if a.v != VAlign::Bottom {
        let _ = write!(s, " vertical=\"{}\"", a.v.xml_name());
    }
    let rot = match a.rotation {
        255 => 255,
        r if (0..=90).contains(&r) => r,
        r if (-90..0).contains(&r) => 90 - r,
        _ => 0,
    };
    if rot != 0 {
        let _ = write!(s, " textRotation=\"{rot}\"");
    }
    if a.wrap {
        s.push_str(" wrapText=\"1\"");
    }
    if a.indent > 0 {
        let _ = write!(s, " indent=\"{}\"", a.indent);
    }
    if a.shrink {
        s.push_str(" shrinkToFit=\"1\"");
    }
    match a.reading_order {
        None => {}
        Some(ReadingOrder::Context) => s.push_str(" readingOrder=\"0\""),
        Some(ReadingOrder::LeftToRight) => s.push_str(" readingOrder=\"1\""),
        Some(ReadingOrder::RightToLeft) => s.push_str(" readingOrder=\"2\""),
    }
    s.push_str("/>");
    Some(s)
}

fn protection_xml(p: &Protection) -> Option<String> {
    if *p == Protection::default() {
        return None;
    }
    Some(format!("<protection locked=\"{}\" hidden=\"{}\"/>", p.locked as u8, p.hidden as u8))
}

/// Interns `items` into a deduplicated list, returning the index.
fn intern<T: Clone + Eq + std::hash::Hash>(list: &mut Vec<T>, map: &mut HashMap<T, u32>, item: &T) -> u32 {
    if let Some(&i) = map.get(item) {
        return i;
    }
    let i = list.len() as u32;
    list.push(item.clone());
    map.insert(item.clone(), i);
    i
}

/// Number format ids assigned while writing.
struct NumFmts {
    custom: Vec<(u32, String)>,
    map: HashMap<String, u32>,
}

impl NumFmts {
    fn id(&mut self, code: &str) -> u32 {
        if let Some(id) = builtin_id(code) {
            return id;
        }
        if let Some(&id) = self.map.get(code) {
            return id;
        }
        let id = 164 + self.custom.len() as u32;
        self.custom.push((id, code.to_string()));
        self.map.insert(code.to_string(), id);
        id
    }
}

/// `styles.xml` for the workbook: one cell format per model style, in `StyleId` order (so a
/// cell's `s` attribute is its style id), plus the given differential formats.
/// `extra_fmts` are number formats used outside cell styles (PivotTable value fields); the
/// returned map gives the id of every custom format written.
pub fn write_styles(wb: &Workbook, dxfs: &[Style], extra_fmts: &[String]) -> (String, HashMap<String, u32>) {
    let mut nf = NumFmts { custom: vec![], map: HashMap::new() };
    let mut fonts: Vec<Font> = vec![];
    let mut font_map = HashMap::new();
    let mut fills: Vec<Fill> = vec![Fill::default(), Fill { pattern: PatternType::Gray125, fg: Color::Auto, bg: Color::Auto }];
    let mut fill_map: HashMap<Fill, u32> = fills.iter().enumerate().map(|(i, f)| (*f, i as u32)).collect();
    let mut borders: Vec<Borders> = vec![Borders::default()];
    let mut border_map: HashMap<Borders, u32> = HashMap::from([(Borders::default(), 0)]);
    // The default style's font is font 0.
    intern(&mut fonts, &mut font_map, &wb.styles.get(celdas_model::StyleId::DEFAULT).font);

    let mut xfs = String::new();
    let mut count = 0;
    for (_, st) in wb.styles.iter() {
        let font = intern(&mut fonts, &mut font_map, &st.font);
        let fill = intern(&mut fills, &mut fill_map, &st.fill);
        let border = intern(&mut borders, &mut border_map, &st.borders);
        // A checkbox is General plus the feature-property-bag complement (see `feature_bags`).
        let checkbox = st.num_fmt.as_str() == "checkbox";
        let fmt = if checkbox { 0 } else { nf.id(st.num_fmt.as_str()) };
        let _ = write!(xfs, "<xf numFmtId=\"{fmt}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\" xfId=\"0\"");
        if fmt != 0 {
            xfs.push_str(" applyNumberFormat=\"1\"");
        }
        if font != 0 {
            xfs.push_str(" applyFont=\"1\"");
        }
        if fill != 0 {
            xfs.push_str(" applyFill=\"1\"");
        }
        if border != 0 {
            xfs.push_str(" applyBorder=\"1\"");
        }
        let al = alignment_xml(&st.align);
        let pr = protection_xml(&st.protection);
        if al.is_some() {
            xfs.push_str(" applyAlignment=\"1\"");
        }
        if pr.is_some() {
            xfs.push_str(" applyProtection=\"1\"");
        }
        if al.is_none() && pr.is_none() && !checkbox {
            xfs.push_str("/>");
        } else {
            xfs.push('>');
            xfs.push_str(&al.unwrap_or_default());
            xfs.push_str(&pr.unwrap_or_default());
            if checkbox {
                xfs.push_str(&crate::feature_bags::checkbox_xf_ext());
            }
            xfs.push_str("</xf>");
        }
        count += 1;
    }

    // Named cell styles.
    let mut style_xfs = String::from("<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>");
    let mut cell_styles = String::from("<cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/>");
    let mut named = 1;
    for (name, st) in &wb.cell_styles {
        if name.is_empty() || name == "Normal" {
            continue;
        }
        let font = intern(&mut fonts, &mut font_map, &st.font);
        let fill = intern(&mut fills, &mut fill_map, &st.fill);
        let border = intern(&mut borders, &mut border_map, &st.borders);
        let fmt = nf.id(st.num_fmt.as_str());
        let _ = write!(style_xfs, "<xf numFmtId=\"{fmt}\" fontId=\"{font}\" fillId=\"{fill}\" borderId=\"{border}\"");
        let al = alignment_xml(&st.align);
        let pr = protection_xml(&st.protection);
        if al.is_none() && pr.is_none() {
            style_xfs.push_str("/>");
        } else {
            let _ = write!(style_xfs, ">{}{}</xf>", al.unwrap_or_default(), pr.unwrap_or_default());
        }
        let _ = write!(cell_styles, "<cellStyle name=\"{}\" xfId=\"{named}\" customBuiltin=\"1\"/>", esc_attr(name));
        named += 1;
    }

    let mut dx = String::new();
    for d in dxfs {
        dx.push_str("<dxf>");
        let def = Style::default();
        let st = &d.dxf_stated;
        if d.font.bold
            || d.font.italic
            || d.font.strike
            || d.font.underline != Underline::None
            || d.font.color != Color::Auto
            || d.font.vert != VertAlign::Baseline
            || d.font.size != def.font.size
            || d.font.name != def.font.name
            || st.bold
            || st.italic
            || st.strike
            || st.underline
            || st.size
            || st.name
            || st.scheme.is_some()
        {
            dx.push_str(&font_xml(&d.font, Some(st), false));
        }
        if d.num_fmt != def.num_fmt {
            let id = nf.id(d.num_fmt.as_str());
            let _ = write!(dx, "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc_attr(d.num_fmt.as_str()));
        }
        if d.fill != def.fill {
            dx.push_str(&fill_xml(&d.fill, true));
        }
        if let Some(a) = alignment_xml(&d.align) {
            dx.push_str(&a);
        }
        if d.borders != def.borders {
            dx.push_str(&border_xml(&d.borders));
        }
        if st.protection || d.protection != def.protection {
            let _ = write!(dx, "<protection locked=\"{}\" hidden=\"{}\"/>", d.protection.locked as u8, d.protection.hidden as u8);
        }
        dx.push_str("</dxf>");
    }
    for f in extra_fmts {
        nf.id(f);
    }

    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    );
    if !nf.custom.is_empty() {
        let _ = write!(s, "<numFmts count=\"{}\">", nf.custom.len());
        for (id, code) in &nf.custom {
            let _ = write!(s, "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>", esc_attr(code));
        }
        s.push_str("</numFmts>");
    }
    let _ = write!(s, "<fonts count=\"{}\">", fonts.len());
    for (i, f) in fonts.iter().enumerate() {
        // A Normal font in the theme's body face follows the theme, as Excel writes it (#805); so
        // does every other body-face font that kept the scheme link (#2517).
        s.push_str(&font_xml(f, None, (i == 0 || f.minor) && f.name == wb.theme.minor_font));
    }
    let _ = write!(s, "</fonts><fills count=\"{}\">", fills.len());
    for f in &fills {
        s.push_str(&fill_xml(f, false));
    }
    let _ = write!(s, "</fills><borders count=\"{}\">", borders.len());
    for b in &borders {
        s.push_str(&border_xml(b));
    }
    let _ = write!(s, "</borders><cellStyleXfs count=\"{named}\">{style_xfs}</cellStyleXfs>");
    let _ = write!(s, "<cellXfs count=\"{count}\">{xfs}</cellXfs>");
    let _ = write!(s, "<cellStyles count=\"{named}\">{cell_styles}</cellStyles>");
    let _ = write!(s, "<dxfs count=\"{}\">{dx}</dxfs>", dxfs.len());
    s.push_str("<tableStyles count=\"0\" defaultTableStyle=\"TableStyleMedium2\" defaultPivotStyle=\"PivotStyleLight16\"/></styleSheet>");
    (s, nf.map)
}

/// Index of a differential format, adding it when new.
pub fn dxf_id(dxfs: &mut Vec<Style>, s: &Style) -> u32 {
    if let Some(i) = dxfs.iter().position(|d| d == s) {
        return i as u32;
    }
    dxfs.push(s.clone());
    (dxfs.len() - 1) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_or_invalid_reading_order_is_unspecified() {
        for attribute in ["", " readingOrder=\"3\"", " readingOrder=\"-1\"", " readingOrder=\"rtl\"", " readingOrder=\"4294967296\""] {
            let xml = format!("<alignment{attribute}/>");
            let align = read_alignment(&crate::xml::parse(xml.as_bytes()).unwrap());
            assert_eq!(align, Alignment::default(), "{attribute}");
            assert_eq!(alignment_xml(&align), None);
        }
    }

    #[test]
    fn reading_order_survives_cell_named_and_differential_style_roundtrips() {
        for order in [0, 1, 2] {
            let xml = format!(
                r#"<styleSheet><cellXfs><xf/><xf><alignment readingOrder="{order}"/></xf></cellXfs>
                <cellStyleXfs><xf><alignment readingOrder="{order}"/></xf></cellStyleXfs>
                <cellStyles><cellStyle name="Directional" xfId="0"/></cellStyles>
                <dxfs><dxf><alignment readingOrder="{order}"/></dxf></dxfs></styleSheet>"#
            );
            let styles = read_styles(&crate::xml::parse(xml.as_bytes()).unwrap(), &[], "Calibri");
            let mut wb = Workbook::new();
            wb.styles.intern(styles.xfs[1].clone());
            wb.cell_styles = styles.named.clone();
            let (xml, _) = write_styles(&wb, &styles.dxfs, &[]);
            let root = crate::xml::parse(xml.as_bytes()).unwrap();
            for section in ["dxfs", "cellXfs", "cellStyleXfs"] {
                let orders: Vec<_> = root
                    .child(section)
                    .unwrap()
                    .children
                    .iter()
                    .filter_map(|style| style.child("alignment").and_then(|a| a.attr_u32("readingOrder")))
                    .collect();
                assert_eq!(orders, [order], "{section}");
            }
            let reopened = read_styles(&root, &[], "Calibri");
            assert_eq!(reopened.xfs[1].align, styles.xfs[1].align);
            assert_eq!(reopened.named, styles.named);
            assert_eq!(reopened.dxfs, styles.dxfs);
        }
    }

    fn load_styles(xml: &str) -> StylesIn {
        read_styles(&crate::xml::parse(xml.as_bytes()).unwrap(), &[], "Calibri")
    }

    #[test]
    fn named_groups_can_be_inherited_overridden_and_reset_on_save() {
        let styles = load_styles(
            r#"<styleSheet>
              <fonts><font/><font><name val="Example"/><b/><u val="doubleAccounting"/><vertAlign val="superscript"/></font></fonts>
              <fills><fill/><fill><patternFill patternType="darkGrid"><fgColor rgb="FFAABBCC"/></patternFill></fill></fills>
              <borders><border/><border><left style="slantDashDot"/></border></borders>
              <cellXfs>
                <xf xfId="0" fontId="0" applyFont="0" numFmtId="0" applyNumberFormat="false" fillId="0" applyFill="0"/>
                <xf xfId="0" fontId="0" numFmtId="0" fillId="0" applyBorder="0" borderId="0" applyProtection="0">
                  <alignment horizontal="right"/><protection locked="1"/>
                </xf>
                <xf xfId="999" numFmtId="10"/>
              </cellXfs>
              <cellStyleXfs>
                <xf fontId="1" borderId="1" fillId="1" numFmtId="14">
                  <alignment horizontal="centerContinuous" vertical="distributed" textRotation="135"/>
                  <protection locked="0" hidden="1"/>
                </xf>
              </cellStyleXfs>
            </styleSheet>"#,
        );
        let inherited = &styles.xfs[0];
        assert_eq!(inherited.font.underline, Underline::DoubleAccounting);
        assert_eq!(inherited.font.vert, VertAlign::Superscript);
        assert!(inherited.font.bold);
        assert_eq!(inherited.num_fmt.as_str(), "m/d/yyyy");
        assert_eq!(inherited.fill.pattern, PatternType::DarkGrid);
        assert_eq!(inherited.fill.fg, Color::Rgb(0xaabbcc));
        assert_eq!(inherited.borders.left.style, BorderStyle::SlantDashDot);
        assert_eq!(inherited.align.h, HAlign::CenterAcross);
        assert_eq!(inherited.align.v, VAlign::Distributed);
        assert_eq!(inherited.align.rotation, -45);
        assert!(!inherited.protection.locked && inherited.protection.hidden);
        let reset = &styles.xfs[1];
        assert!(!reset.font.bold);
        assert_eq!(reset.fill, Fill::default());
        assert_eq!(reset.num_fmt.as_str(), "General");
        assert_eq!(reset.borders, inherited.borders);
        assert_eq!(reset.align.h, HAlign::Right);
        assert_eq!(reset.protection, inherited.protection);
        assert_eq!(styles.xfs[2].num_fmt.as_str(), "0.00%");
        let mut wb = Workbook::new();
        wb.styles.intern(inherited.clone());
        let (xml, _) = write_styles(&wb, &[], &[]);
        let reopened = load_styles(&xml);
        assert_eq!(&reopened.xfs[1], inherited);
    }

    #[test]
    fn builtin_and_custom_codes_share_storage_across_groups() {
        let styles = load_styles(
            r#"<styleSheet><numFmts><numFmt numFmtId="173" formatCode="0.00000"/></numFmts>
            <cellXfs><xf numFmtId="14"/><xf numFmtId="14"/><xf numFmtId="173"/><xf numFmtId="4294967295"/></cellXfs>
            <dxfs><dxf><numFmt numFmtId="173"/></dxf></dxfs></styleSheet>"#,
        );
        let cells = styles.xfs;
        assert!(std::sync::Arc::ptr_eq(&cells[0].num_fmt.0, &cells[1].num_fmt.0));
        assert!(std::sync::Arc::ptr_eq(&cells[2].num_fmt.0, &styles.dxfs[0].num_fmt.0));
        assert_eq!(cells[2].num_fmt.as_str(), "0.00000");
        assert_eq!(cells[3].num_fmt.as_str(), "General");
    }

    #[test]
    fn invalid_argb_and_out_of_range_rotation_do_not_wrap() {
        let styles = load_styles(
            r#"<styleSheet><fonts><font><color rgb="GG112233"/></font></fonts>
            <cellXfs><xf><alignment textRotation="346"/></xf><xf><alignment textRotation="255"/></xf></cellXfs></styleSheet>"#,
        );
        assert_eq!(styles.xfs[0].font.color, Color::Auto);
        assert_eq!(styles.xfs[0].align.rotation, 0);
        assert_eq!(styles.xfs[1].align.rotation, 255);
    }
}
