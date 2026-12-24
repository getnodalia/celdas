//! DrawingML spreadsheet drawings (`xl/drawings/drawingN.xml`): anchors, pictures, shapes,
//! equations and chart frames.
//!
//! An equation is written as `mc:AlternateContent`: the `a14` choice is a text box holding the
//! equation as Office Math (`a14:m`), the fallback the same text box holding the LaTeX as plain
//! text. Both carry the source in `descr="celdas:latex:…"`, which wins on reading; without it,
//! Office Math in the subset `omml` reads is converted back to LaTeX.

use std::fmt::Write as _;

use celdas_core::{CellRef, MAX_COLS, MAX_ROWS};
use celdas_model::{
    Anchor, AnchorMode, Chart, ChartPart, Color, Image, Shape, ShapeFormat, ShapeKind, ShapeTextAlign, ShapeTextAnchor, Sheet, Theme,
};

use crate::IoError;
use crate::read::Ctx;
use crate::tables::EMU_PER_PX;
use crate::xml::{El, esc, esc_attr};

mod ink;
mod kept;
mod text;

// ---------------------------------------------------------------- reading

fn emu_px(v: Option<i64>) -> f32 {
    v.map(|e| (e as f64 / EMU_PER_PX).clamp(-1e7, 1e7) as f32).unwrap_or(0.0)
}

pub(crate) fn marker(e: &El) -> (CellRef, f32, f32) {
    let num = |n: &str| e.child(n).and_then(|c| c.text.trim().parse::<i64>().ok());
    let col = num("col").unwrap_or(0).clamp(0, MAX_COLS as i64 - 1) as u32;
    let row = num("row").unwrap_or(0).clamp(0, MAX_ROWS as i64 - 1) as u32;
    (CellRef::new(row, col), emu_px(num("colOff")).max(0.0), emu_px(num("rowOff")).max(0.0))
}

fn ext_px(e: Option<&El>) -> (f32, f32) {
    match e {
        Some(x) => (emu_px(x.attr_i64("cx")).max(0.0), emu_px(x.attr_i64("cy")).max(0.0)),
        None => (0.0, 0.0),
    }
}

fn read_anchor(a: &El, sheet: &Sheet) -> Option<Anchor> {
    match a.name.as_str() {
        "twoCellAnchor" => {
            let (cell, dx, dy) = marker(a.child("from")?);
            let (to, tdx, tdy) = a.child("to").map(marker).unwrap_or((cell, dx, dy));
            let x1 = sheet.col_left(cell.col) + dx as f64;
            let y1 = sheet.row_top(cell.row) + dy as f64;
            let x2 = sheet.col_left(to.col) + tdx as f64;
            let y2 = sheet.row_top(to.row) + tdy as f64;
            // Excel stores "Move and size with cells" as a plain twoCellAnchor, "Move but don't
            // size" as editAs="oneCell", and "Don't move or size" as editAs="absolute".
            let mode = match a.attr("editAs") {
                Some("absolute") => AnchorMode::Absolute,
                Some("oneCell") => AnchorMode::MoveOnly,
                _ => AnchorMode::MoveAndSize,
            };
            Some(Anchor { cell, dx, dy, width: (x2 - x1).max(0.0) as f32, height: (y2 - y1).max(0.0) as f32, mode })
        }
        "oneCellAnchor" => {
            let (cell, dx, dy) = marker(a.child("from")?);
            let (width, height) = ext_px(a.child("ext"));
            Some(Anchor { cell, dx, dy, width, height, mode: AnchorMode::MoveOnly })
        }
        "absoluteAnchor" => {
            let pos = a.child("pos");
            let x = emu_px(pos.and_then(|p| p.attr_i64("x"))).max(0.0) as f64;
            let y = emu_px(pos.and_then(|p| p.attr_i64("y"))).max(0.0) as f64;
            let col = sheet.col_at(x);
            let row = sheet.row_at(y);
            let (width, height) = ext_px(a.child("ext"));
            Some(Anchor {
                cell: CellRef::new(row, col),
                dx: (x - sheet.col_left(col)).max(0.0) as f32,
                dy: (y - sheet.row_top(row)).max(0.0) as f32,
                width,
                height,
                mode: AnchorMode::Absolute,
            })
        }
        _ => None,
    }
}

/// Colour of a DrawingML colour choice inside `e` (e.g. a `solidFill`), with its transforms:
/// `lumMod`/`lumOff` (Excel's "lighter 40%", "darker 25%"), `tint` and `shade`. A theme colour
/// keeps its slot with the transform as a tint; an RGB colour has it applied.
pub fn dml_color(e: &El) -> Option<Color> {
    let (node, base) = if let Some(c) = e.child("srgbClr") {
        (c, Color::from_hex(c.attr("val")?)?)
    } else if let Some(c) = e.child("sysClr") {
        (c, Color::from_hex(c.attr("lastClr")?)?)
    } else {
        let c = e.child("schemeClr")?;
        let i = match c.attr("val")? {
            "bg1" | "lt1" => 0,
            "tx1" | "dk1" => 1,
            "bg2" | "lt2" => 2,
            "tx2" | "dk2" => 3,
            "accent1" => 4,
            "accent2" => 5,
            "accent3" => 6,
            "accent4" => 7,
            "accent5" => 8,
            "accent6" => 9,
            "hlink" => 10,
            "folHlink" => 11,
            _ => return None,
        };
        (c, Color::Theme(i, 0))
    };
    let tint = color_tint(node);
    if tint == 0.0 {
        return Some(base);
    }
    Some(match base {
        Color::Theme(i, _) => Color::Theme(i, (tint * 1000.0).round().clamp(-1000.0, 1000.0) as i16),
        Color::Rgb(v) => {
            let [r, g, b] = celdas_model::style::apply_tint([(v >> 16) as u8, (v >> 8) as u8, v as u8], tint);
            Color::rgb(r, g, b)
        }
        other => other,
    })
}

/// The transforms of a colour node as one tint in ECMA-376's sense (-1 darkest .. 1 lightest):
/// `lumMod` m and `lumOff` o give L·m + o, which is a tint when m + o = 1 (lighter) or o = 0
/// (darker); `shade` and `tint` give how much of the colour is kept.
fn color_tint(node: &El) -> f64 {
    let val = |name: &str| node.child(name).and_then(|c| c.attr_f64("val")).filter(|v| v.is_finite()).map(|v| v / 100_000.0);
    let (m, o) = (val("lumMod"), val("lumOff"));
    if m.is_some() || o.is_some() {
        let (m, o) = (m.unwrap_or(1.0), o.unwrap_or(0.0));
        return if o > 0.0 { o.clamp(0.0, 1.0) } else { (m - 1.0).clamp(-1.0, 0.0) };
    }
    if let Some(s) = val("shade") {
        return -(1.0 - s).clamp(0.0, 1.0);
    }
    if let Some(t) = val("tint") {
        return (1.0 - t).clamp(0.0, 1.0);
    }
    0.0
}

fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// Remembers the part a chart was read from, with its style and colour parts.
fn keep_chart(cx: &mut Ctx<'_>, part: &str, ch: &mut Chart) -> Result<(), IoError> {
    let Some(xml) = cx.pkg.read(part)?.and_then(|b| crate::chart_kept::prepare(&b)) else { return Ok(()) };
    let mut parts = Vec::new();
    for rel in cx.pkg.rels(part)?.into_iter().filter(|r| !r.external) {
        let (rel_type, content_type) = match rel.kind.as_str() {
            "chartStyle" => (crate::chartex::REL_STYLE, crate::chartex::CT_STYLE),
            "chartColorStyle" => (crate::chartex::REL_COLORS, crate::chartex::CT_COLORS),
            _ => continue,
        };
        if parts.len() < 2
            && let Some(data) = cx.pkg.read(&rel.target)?.filter(|d| d.len() <= 1024 * 1024)
        {
            parts.push(ChartPart { rel_type: rel_type.to_string(), content_type: content_type.to_string(), data });
        }
    }
    ch.keep_source(xml, parts);
    Ok(())
}

pub fn read_drawing(cx: &mut Ctx<'_>, part: &str, sheet: &mut Sheet) -> Result<(), IoError> {
    let Some(x) = cx.optional_xml(part)? else { return Ok(()) };
    let rels = cx.pkg.rels(part)?;
    let mut sources = if x.children.iter().any(|a| a.children.iter().any(kept::is_shape)) { kept::sources(cx, part, &x)? } else { Vec::new() };
    for (n, a) in x.children.iter().enumerate() {
        let Some(anchor) = read_anchor(a, sheet) else { continue };
        let mut own = sources.get_mut(n).map(std::mem::take).unwrap_or_default();
        let n = n + 1;
        // Objects in markup-compatibility blocks: the first choice (chartex frames, or Office Math
        // that converts to LaTeX), else the fallback.
        let objs: Vec<&El> = a
            .children
            .iter()
            .flat_map(|o| match o.name.as_str() {
                "AlternateContent" => o
                    .child("Choice")
                    .filter(|c| {
                        // Office Math is taken only when the box holds one equation that
                        // converts: otherwise the fallback (a picture or text from the writer)
                        // keeps everything visible.
                        c.child("graphicFrame").is_some()
                            || c.child("sp").and_then(|sp| sp.child("txBody")).and_then(crate::omml::equation_source).is_some()
                    })
                    .or_else(|| o.child("Fallback"))
                    .map(|c| c.children.iter().collect())
                    .unwrap_or_default(),
                _ => vec![o],
            })
            .collect();
        for obj in objs {
            match obj.name.as_str() {
                "pic" => {
                    let Some(rid) = obj.path(&["blipFill", "blip"]).and_then(|b| b.attr("embed")) else { continue };
                    let Some(rel) = rels.iter().find(|r| r.id == rid && !r.external) else {
                        cx.warn("a linked (not embedded) picture was skipped");
                        continue;
                    };
                    let target = rel.target.clone();
                    let Some(data) = cx.pkg.read(&target)? else {
                        cx.warn(format!("missing picture {target}"));
                        continue;
                    };
                    let alt = obj.path(&["nvPicPr", "cNvPr"]).and_then(|c| c.attr("descr")).unwrap_or("").to_string();
                    let id = cx.next_object_id();
                    let side = |k: &str| {
                        obj.path(&["blipFill", "srcRect"])
                            .and_then(|r| r.attr_f64(k))
                            .filter(|v| v.is_finite())
                            .map_or(0.0, |v| (v / 100_000.0).clamp(0.0, 1.0) as f32)
                    };
                    let crop = [side("l"), side("t"), side("r"), side("b")];
                    sheet.images.push(Image { id, anchor, data: data.into(), mime: mime_for(&target).to_string(), alt, crop });
                }
                "graphicFrame" => {
                    let Some(gd) = obj.path(&["graphic", "graphicData"]) else { continue };
                    let uri = gd.attr("uri").unwrap_or("");
                    if let Some(rid) = gd.child("chart").and_then(|c| c.attr("id")) {
                        let Some(rel) = rels.iter().find(|r| r.id == rid) else {
                            cx.warn(format!("a chart without its chart part was skipped ({part}, object {n})"));
                            continue;
                        };
                        let target = rel.target.clone();
                        if let Some(cx_xml) = cx.optional_xml(&target)? {
                            let chartex = uri.contains("chartex");
                            match if chartex { crate::chartex::read_chartex(&cx_xml) } else { crate::chart::read_chart(&cx_xml) } {
                                Some(mut ch) => {
                                    ch.id = cx.next_object_id();
                                    ch.anchor = anchor;
                                    ch.name = obj.path(&["nvGraphicFramePr", "cNvPr"]).and_then(|c| c.attr("name")).unwrap_or("").to_string();
                                    if !chartex {
                                        keep_chart(cx, &target, &mut ch)?;
                                    }
                                    sheet.charts.push(ch);
                                }
                                None => cx.warn(format!("chart {target} has no supported plot and was skipped")),
                            }
                        } else {
                            cx.warn(format!("chart {target} is missing from the package and was skipped ({part}, object {n})"));
                        }
                    } else if uri.contains("chartex") || uri.contains("chartEx") {
                        cx.warn(format!("a histogram, waterfall, treemap… chart without its chart part was skipped ({part}, object {n})"));
                    } else if uri.contains("slicer") || uri.contains("timeline") {
                        cx.warn(format!(
                            "a slicer or timeline was skipped and will not be saved; its table or PivotTable keeps its filters ({part}, object {n})"
                        ));
                    } else {
                        cx.warn(format!("an embedded object (SmartArt, OLE…) was skipped ({part}, object {n})"));
                    }
                }
                "sp" | "cxnSp" => {
                    if let Some(mut s) = read_shape(obj, anchor) {
                        s.id = cx.next_object_id();
                        // The XML of a shape that sits in the anchor itself (not in a compatibility
                        // block, whose other choice would be lost).
                        if !matches!(s.kind, ShapeKind::Equation | ShapeKind::Ink)
                            && let Some(at) = a.children.iter().position(|c| std::ptr::eq(c, obj))
                            && let Some(xml) = own.get_mut(at).and_then(Option::take)
                        {
                            s.keep_source(xml);
                        }
                        sheet.shapes.push(s);
                    }
                }
                "grpSp" => cx.warn(format!("grouped shapes are not supported and were skipped ({part}, object {n})")),
                _ => {}
            }
        }
    }
    Ok(())
}

/// The procedure a shape's `macro` attribute names: Excel writes `[0]!Proc`, `'Book.xlsm'!Proc`
/// or `Module.Proc`, and an empty string for a shape that runs nothing.
fn macro_target(attr: &str) -> String {
    let t = attr.trim();
    let t = t.rsplit_once('!').map_or(t, |(_, name)| name);
    t.trim_matches('\'').to_string()
}

fn read_shape(obj: &El, anchor: Anchor) -> Option<Shape> {
    let sp = obj.child("spPr")?;
    if let Some(shape) = ink::read(obj, anchor) {
        return Some(shape);
    }
    let prst = sp.child("prstGeom").and_then(|g| g.attr("prst")).unwrap_or("rect");
    let tx_box = obj.path(&["nvSpPr", "cNvSpPr"]).is_some_and(|c| c.flag("txBox", false));
    let ln = sp.child("ln");
    let arrow = ln.is_some_and(|l| l.child("tailEnd").or_else(|| l.child("headEnd")).is_some_and(|t| t.attr("type").is_some_and(|v| v != "none")));
    // WordArt: our marker, a text body with the non-warping text warp `textNoShape`, on a rectangle
    // that is a text box (as the writer saves it) or has no fill and no outline of its own (as
    // WordArt usually comes). `textNoShape` is the standard "no warp" value, so on an ordinary
    // shape (an ellipse, a filled rectangle) it, like any other warp, leaves the shape what its
    // geometry says.
    let word_art = prst == "rect"
        && (tx_box || (sp.child("noFill").is_some() && !ln.is_some_and(|l| l.child("solidFill").is_some())))
        && obj.path(&["txBody", "bodyPr", "prstTxWarp"]).is_some_and(|w| w.attr("prst") == Some("textNoShape"));
    let kind = match prst {
        _ if word_art => ShapeKind::WordArt,
        _ if tx_box => ShapeKind::TextBox,
        "roundRect" => ShapeKind::RoundedRectangle,
        "ellipse" => ShapeKind::Ellipse,
        "triangle" => ShapeKind::Triangle,
        "line" | "straightConnector1" if arrow => ShapeKind::Arrow,
        "line" | "straightConnector1" => ShapeKind::Line,
        "rightArrow" => ShapeKind::Arrow,
        _ => ShapeKind::Rectangle,
    };
    // An equation: Celdas's own source while the marker in the description still matches the
    // body (another application that edits the Office Math, or the text of a box without Office
    // Math, leaves the description alone, as Excel does), else the Office Math converted back to
    // LaTeX. A box without Office Math whose text was edited is a text box with the edited text,
    // not the stale source, which the next save would write over the edit; as the marker joins
    // run text across paragraphs, such a box must also hold the paragraphs the writer wrote.
    let descr = obj.path(&["nvSpPr", "cNvPr"]).and_then(|c| c.attr("descr")).unwrap_or("");
    let tb = obj.child("txBody");
    let has_math = tb.is_some_and(|tb| crate::omml::find_math(tb, 0).is_some());
    let source = match (has_math, described_source(descr)) {
        (_, Some((marker, src))) if tb.is_some_and(|tb| crate::omml::body_marker(tb) == marker && (has_math || holds_written_text(tb, src))) => {
            Some(src.to_string())
        }
        (true, _) => tb.and_then(crate::omml::equation_source),
        (false, _) => None,
    };
    if let Some(text) = source {
        let ink = obj.child("txBody").and_then(|tb| first_run_color(tb, 0)).unwrap_or_default();
        return Some(Shape {
            id: 0,
            kind: ShapeKind::Equation,
            anchor,
            fill: Color::Auto,
            line: ink,
            text,
            format: Default::default(),
            math: Default::default(),
            source: Default::default(),
            name: String::new(),
            macro_name: String::new(),
        });
    }
    // What the shape says itself wins; what it leaves out comes from its style (`xdr:style`: the
    // theme's fill, line and font for the shape), as Excel resolves it.
    let style = obj.child("style");
    let style_ref = |n: &str| style.and_then(|s| s.child(n));
    let style_idx = |n: &str| style_ref(n).and_then(|r| r.attr("idx")).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let fill = if sp.child("noFill").is_some() {
        Color::Auto
    } else if let Some(c) = sp.child("solidFill").and_then(dml_color) {
        c
    } else if let Some(c) = sp.child("gradFill").and_then(|g| g.child("gsLst")).and_then(|l| l.kids("gs").next()).and_then(dml_color) {
        c
    } else if style_idx("fillRef") > 0 {
        style_ref("fillRef").and_then(dml_color).unwrap_or_default()
    } else {
        Color::Auto
    };
    let ln_fill = ln.and_then(|l| l.child("solidFill")).and_then(dml_color);
    let ln_none = ln.is_some_and(|l| l.child("noFill").is_some());
    let ln_idx = style_idx("lnRef");
    let line = match ln_fill {
        Some(c) => c,
        None if !ln_none && ln_idx > 0 => style_ref("lnRef").and_then(dml_color).unwrap_or_default(),
        None => Color::Auto,
    };
    let text = obj.child("txBody").map(body_text).unwrap_or_default();
    let mut format = read_text_format(obj.child("txBody"));
    // No outline of its own and none from the style: Excel draws none.
    format.no_line = ln_none || (ln_fill.is_none() && ln_idx == 0 && ln.is_none_or(|l| l.child("gradFill").is_none()));
    // Outline width: the shape's own, else the one its style names (the theme's 0.5, 1 and 1.5 pt).
    format.line_width = ln
        .and_then(|l| l.attr_f64("w"))
        .filter(|w| w.is_finite())
        .map(|w| (w / 12700.0).clamp(0.0, 100.0) as f32)
        // 0.75 pt (9525 EMU) is the line Celdas draws by default: the model leaves it unset.
        .filter(|w| (w - 0.75).abs() > 0.001)
        .or(match ln_idx {
            1 => Some(0.5),
            2 => Some(1.0),
            3 => Some(1.5),
            _ => None,
        });
    if format.text_color.is_none() {
        format.text_color = style_ref("fontRef").and_then(dml_color);
    }
    format.bevel = sp
        .child("sp3d")
        .and_then(|s| s.child("bevelT"))
        .map(|b| b.attr_f64("w").filter(|w| w.is_finite()).unwrap_or(76200.0))
        .map(|w| (w / 12700.0).clamp(0.0, 100.0) as f32);
    if let Some(bp) = obj.path(&["txBody", "bodyPr"]) {
        let ins = |k: &str, d: f32| bp.attr_f64(k).filter(|v| v.is_finite()).map_or(d, |v| (v / 12700.0).clamp(0.0, 1000.0) as f32);
        if ["lIns", "tIns", "rIns", "bIns"].iter().any(|k| bp.attr(k).is_some()) {
            format.insets = Some([ins("lIns", 7.2), ins("tIns", 3.6), ins("rIns", 7.2), ins("bIns", 3.6)]);
        }
    }
    format.runs = obj.child("txBody").map(read_runs).unwrap_or_default();
    let name = obj.path(&["nvSpPr", "cNvPr"]).or_else(|| obj.path(&["nvCxnSpPr", "cNvPr"])).and_then(|c| c.attr("name")).unwrap_or("").to_string();
    let macro_name = macro_target(obj.attr("macro").unwrap_or(""));
    Some(Shape { id: 0, kind, anchor, fill, line, text, format, math: Default::default(), source: Default::default(), name, macro_name })
}

/// The formatting of each run of a text body, when the runs differ (see `ShapeFormat::runs`).
fn read_runs(tb: &El) -> Vec<celdas_model::TextRun> {
    use celdas_model::TextRun;
    let mut runs: Vec<TextRun> = Vec::new();
    for (i, p) in tb.kids("p").enumerate() {
        if i > 0 {
            // The newline between paragraphs belongs to the run before it.
            match runs.last_mut() {
                Some(last) => last.chars += 1,
                None => runs.push(TextRun { chars: 1, ..Default::default() }),
            }
        }
        for r in p.kids("r") {
            let Some(t) = r.child("t") else { continue };
            let rpr = r.child("rPr");
            runs.push(TextRun {
                chars: t.text.chars().count(),
                bold: rpr.is_some_and(|r| r.flag("b", false)),
                italic: rpr.is_some_and(|r| r.flag("i", false)),
                underline: rpr.and_then(|r| r.attr("u")).is_some_and(|u| u != "none"),
                strike: rpr.and_then(|r| r.attr("strike")).is_some_and(|u| u != "noStrike"),
                size: rpr.and_then(|r| r.attr_f64("sz")).filter(|v| v.is_finite()).map(|v| (v / 100.0).clamp(1.0, 4000.0) as f32),
                color: rpr.and_then(|r| r.child("solidFill")).and_then(dml_color),
            });
        }
    }
    // One formatting throughout is what the shape's own format says.
    let same = |a: &TextRun, b: &TextRun| TextRun { chars: 0, ..a.clone() } == TextRun { chars: 0, ..b.clone() };
    if runs.first().is_none_or(|f| runs.iter().all(|r| same(r, f))) { Vec::new() } else { runs }
}

/// A shape's text formatting: vertical anchor (`a:bodyPr anchor`), the first paragraph's
/// alignment and direction (`a:pPr algn`, `rtl`) and the first run's properties (`a:rPr`: size,
/// bold, italic, fill, outline, `a:latin` typeface).
fn read_text_format(body: Option<&El>) -> ShapeFormat {
    let mut f = ShapeFormat::default();
    let Some(body) = body else { return f };
    f.anchor = body.child("bodyPr").and_then(|b| b.attr("anchor")).map(|a| match a {
        "ctr" => ShapeTextAnchor::Middle,
        "b" => ShapeTextAnchor::Bottom,
        _ => ShapeTextAnchor::Top,
    });
    let ppr = body.kids("p").next().and_then(|p| p.child("pPr"));
    f.align = ppr.and_then(|p| p.attr("algn")).map(|a| match a {
        "ctr" => ShapeTextAlign::Center,
        "r" => ShapeTextAlign::Right,
        _ => ShapeTextAlign::Left,
    });
    f.rtl = ppr.is_some_and(|p| p.flag("rtl", false));
    let rpr = body.kids("p").flat_map(|p| p.kids("r")).find_map(|r| r.child("rPr"));
    if let Some(r) = rpr {
        // `sz` is in hundredths of a point (100..=400000 in the schema).
        f.font_size = r.attr_f64("sz").filter(|v| v.is_finite()).map(|v| (v / 100.0).clamp(1.0, 4000.0) as f32);
        f.bold = r.flag("b", false);
        f.italic = r.flag("i", false);
        f.font = r.child("latin").and_then(|l| l.attr("typeface")).filter(|t| !t.is_empty() && !t.starts_with('+')).map(str::to_string);
        f.text_color = r.child("solidFill").and_then(dml_color);
        f.text_shadow = r.child("effectLst").and_then(|e| e.child("outerShdw")).and_then(dml_color);
        f.text_outline = r.child("ln").and_then(|l| {
            let c = l.child("solidFill").and_then(dml_color)?;
            // Width in EMU (12700 per point); Excel's default hairline is 0.75 pt.
            let w = l.attr_f64("w").filter(|w| w.is_finite()).map_or(0.75, |w| (w / 12700.0).clamp(0.0, 100.0)) as f32;
            Some((c, w))
        });
    }
    f
}

/// The name a chart's frame is written with: its own, or `Chart N` for one nobody named.
fn chart_name(ch: &celdas_model::Chart, id: usize) -> String {
    if ch.name.is_empty() { format!("Chart {}", id.saturating_sub(1)) } else { esc_attr(&ch.name).to_string() }
}

/// The `descr` prefix that carries an equation's LaTeX source, as
/// `celdas:latex:<marker>:<source>`: the marker is [`crate::omml::body_marker`] of the text
/// body written beside it, 16 hex digits.
const LATEX_DESCR: &str = "celdas:latex:";

/// The marker and source of a `celdas:latex:<marker>:<source>` description; `None` for any
/// other description, a malformed marker or a blank source.
fn described_source(descr: &str) -> Option<(&str, &str)> {
    let rest = descr.strip_prefix(LATEX_DESCR)?;
    let (marker, src) = (rest.get(..16)?, rest.get(17..)?);
    (rest.as_bytes().get(16) == Some(&b':') && marker.bytes().all(|b| b.is_ascii_hexdigit()) && !src.trim().is_empty()).then_some((marker, src))
}

/// The colour of the first run (DrawingML `rPr` with a fill) under `e`.
fn first_run_color(e: &El, depth: usize) -> Option<Color> {
    if depth > 12 {
        return None;
    }
    if e.name == "rPr"
        && let Some(c) = e.child("solidFill").and_then(dml_color)
    {
        return Some(c);
    }
    e.children.iter().find_map(|c| first_run_color(c, depth + 1))
}

// ---------------------------------------------------------------- writing

/// The size, in points, of the plain-text box that stands in for an equation.
const PLAIN_TEXT_PT: f32 = 11.0;

/// An equation shape (inside the anchor): Office Math with a plain-text fallback when the source
/// is in the subset OMML covers, else the plain-text box alone. Both carry the source.
fn write_equation(s: &mut String, sh: &Shape, id: usize, theme: &Theme) {
    // The font size the equation is drawn at (it scales with its frame), in points.
    let size_pt = sh
        .math
        .get(&sh.text)
        .and_then(Result::ok)
        .map(|l| {
            let (w, h) = (l.width.max(0.01), l.total_height().max(0.01));
            ((sh.anchor.width - 8.0) / w).min((sh.anchor.height - 8.0) / h) * 72.0 / 96.0
        })
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(11.0)
        .min(409.0);
    let fill = color_xml(&sh.line, theme).map(|c| format!("<a:solidFill>{c}</a:solidFill>")).unwrap_or_default();
    let sz = (size_pt * 100.0).round() as u32;
    // Each box carries the marker of its own body beside the source in its description, the
    // Office Math box and the plain-text fallback alike; the reader takes the source only while
    // the body it reads still matches its marker.
    let tx = |body: &str| {
        format!(
            "<xdr:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"ctr\" anchorCtr=\"1\"/><a:lstStyle/>{body}</xdr:txBody>"
        )
    };
    let marker = |tx: &str| crate::xml::parse(tx.as_bytes()).map(|e| crate::omml::body_marker(&e)).unwrap_or_else(|_| "0".repeat(16));
    let sp = |tx: &str, marker: &str| {
        format!(
            "<xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"{id}\" name=\"Equation {}\" descr=\"{}\"/><xdr:cNvSpPr txBox=\"1\"/></xdr:nvSpPr><xdr:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr>{tx}</xdr:sp>",
            id - 1,
            esc_attr(&format!("{LATEX_DESCR}{marker}:{}", sh.text)),
            xfrm(&sh.anchor, "a:xfrm")
        )
    };
    // The plain text is the LaTeX source, much wider than the typeset equation: at the equation's
    // size it would overflow the frame in Excel, so it uses a normal text size (11 pt, Excel's
    // default for a text box), smaller only when the frame itself is.
    let plain_sz = (size_pt.min(PLAIN_TEXT_PT) * 100.0).round() as u32;
    let plain = plain_paragraphs(&sh.text, &format!("<a:rPr lang=\"en-US\" sz=\"{plain_sz}\">{fill}</a:rPr>"));
    match celdas_math::to_omml(&sh.text, size_pt, sh.line.resolve(theme)) {
        Ok(omml) => {
            let math = format!(
                "<a:p><a:pPr algn=\"ctr\"/><a14:m><m:oMathPara xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"><m:oMathParaPr><m:jc m:val=\"centerGroup\"/></m:oMathParaPr>{omml}</m:oMathPara></a14:m><a:endParaRPr lang=\"en-US\" sz=\"{sz}\"/></a:p>"
            );
            let _ = write!(
                s,
                "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" Requires=\"a14\">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>",
                sp(&tx(&math), &marker(&tx(&math))),
                sp(&tx(&plain), &marker(&tx(&plain)))
            );
        }
        Err(_) => s.push_str(&sp(&tx(&plain), &marker(&tx(&plain)))),
    }
}

/// The paragraphs of an equation's plain text, one per line of `text`, each a run with `rpr` as
/// its properties: the fallback body, and the body of an equation outside the Office Math subset.
fn plain_paragraphs(text: &str, rpr: &str) -> String {
    text.split('\n').map(|line| format!("<a:p><a:pPr algn=\"ctr\"/><a:r>{rpr}<a:t>{}</a:t></a:r></a:p>", esc(line))).collect()
}

/// The text of a text body: the runs of each paragraph, paragraphs joined with newlines.
fn body_text(tb: &El) -> String {
    tb.kids("p").map(|p| p.kids("r").filter_map(|r| r.child("t")).map(|t| t.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// Whether a body without Office Math still holds the text the writer wrote for `src`: the same
/// paragraphs, read back through the same parser. The marker joins run text across paragraphs,
/// so a paragraph split that changes no character passes it; the text does not.
fn holds_written_text(tb: &El, src: &str) -> bool {
    let written = format!("<xdr:txBody xmlns:xdr=\"x\" xmlns:a=\"a\">{}</xdr:txBody>", plain_paragraphs(src, ""));
    crate::xml::parse(written.as_bytes()).is_ok_and(|w| body_text(&w) == body_text(tb))
}

/// The opening `<xdr:twoCellAnchor>` for a model anchor, carrying Excel's `editAs` when the mode
/// is not the default: omitted for "Move and size with cells", `editAs="oneCell"` for "Move but
/// don't size", `editAs="absolute"` for "Don't move or size". (Excel writes pictures this way;
/// the standalone `oneCellAnchor`/`absoluteAnchor` elements are read on import but not written.)
/// Returns the opening tag and the matching closing tag.
fn anchor_open(sheet: &Sheet, a: &Anchor) -> (String, &'static str) {
    let px = |v: f64| ((v.max(0.0)) * EMU_PER_PX).round() as i64;
    let x1 = sheet.col_left(a.cell.col) + a.dx as f64;
    let y1 = sheet.row_top(a.cell.row) + a.dy as f64;
    let x2 = x1 + a.width.max(0.0) as f64;
    let y2 = y1 + a.height.max(0.0) as f64;
    let tc = sheet.col_at(x2);
    let tr = sheet.row_at(y2);
    let tdx = x2 - sheet.col_left(tc);
    let tdy = y2 - sheet.row_top(tr);
    let edit = match a.mode {
        AnchorMode::MoveAndSize => "",
        AnchorMode::MoveOnly => " editAs=\"oneCell\"",
        AnchorMode::Absolute => " editAs=\"absolute\"",
    };
    let open = format!(
        "<xdr:twoCellAnchor{edit}><xdr:from><xdr:col>{}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:from><xdr:to><xdr:col>{tc}</xdr:col><xdr:colOff>{}</xdr:colOff><xdr:row>{tr}</xdr:row><xdr:rowOff>{}</xdr:rowOff></xdr:to>",
        a.cell.col,
        px(a.dx as f64),
        a.cell.row,
        px(a.dy as f64),
        px(tdx),
        px(tdy)
    );
    (open, "</xdr:twoCellAnchor>")
}

fn xfrm(a: &Anchor, tag: &str) -> String {
    let e = |v: f32| ((v.max(0.0) as f64) * EMU_PER_PX).round() as i64;
    format!("<{tag}><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></{tag}>", e(a.width), e(a.height))
}

/// A colour as DrawingML: a theme colour as its slot, so it still follows the theme, with the tint as
/// Excel's "lighter" and "darker" transforms ([`dml_color`] reads them back); any other as RGB.
pub fn color_xml(c: &Color, theme: &Theme) -> Option<String> {
    const SLOTS: [&str; 12] = ["bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"];
    if let Color::Theme(i, tint) = c
        && let Some(slot) = SLOTS.get(usize::from(*i))
    {
        let t = i32::from(*tint).clamp(-1000, 1000) * 100;
        return Some(match t {
            0 => format!("<a:schemeClr val=\"{slot}\"/>"),
            1.. => format!("<a:schemeClr val=\"{slot}\"><a:lumMod val=\"{}\"/><a:lumOff val=\"{t}\"/></a:schemeClr>", 100_000 - t),
            _ => format!("<a:schemeClr val=\"{slot}\"><a:lumMod val=\"{}\"/></a:schemeClr>", 100_000 + t),
        });
    }
    let [r, g, b] = c.resolve(theme)?;
    Some(format!("<a:srgbClr val=\"{r:02X}{g:02X}{b:02X}\"/>"))
}

/// One drawing object to write.
pub enum Obj<'a> {
    Image(&'a Image, String),
    Chart(&'a celdas_model::Chart, String),
    Shape(&'a Shape),
}

/// The drawing part for a sheet's objects (relationship ids already assigned).
pub fn write_drawing(sheet: &Sheet, theme: &Theme, objs: &[Obj<'_>]) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<xdr:wsDr xmlns:xdr=\"http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing\" xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">",
    );
    let ids = kept::new_ids(objs);
    for (i, o) in objs.iter().enumerate() {
        let id = i + 2;
        let close_tag;
        match o {
            Obj::Image(img, rid) => {
                let (open, close) = anchor_open(sheet, &img.anchor);
                close_tag = close;
                s.push_str(&open);
                let _ = write!(
                    s,
                    "<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{id}\" name=\"Picture {}\" descr=\"{}\"/><xdr:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></xdr:cNvPicPr></xdr:nvPicPr><xdr:blipFill><a:blip r:embed=\"{rid}\"/>{}<a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>",
                    id - 1,
                    esc_attr(&img.alt),
                    if img.crop.iter().any(|v| *v > 0.0) {
                        let e = |v: f32| (v.clamp(0.0, 1.0) * 100_000.0).round() as u32;
                        format!("<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>", e(img.crop[0]), e(img.crop[1]), e(img.crop[2]), e(img.crop[3]))
                    } else {
                        String::new()
                    },
                    xfrm(&img.anchor, "a:xfrm")
                );
            }
            Obj::Chart(ch, rid) if crate::chartex::is_chartex(ch.kind) => {
                // Chartex frames come with a fallback for readers that don't know them.
                let (open, close) = anchor_open(sheet, &ch.anchor);
                close_tag = close;
                s.push_str(&open);
                let (prefix, ns) = crate::chartex::requires(ch.kind);
                let _ = write!(
                    s,
                    "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:{prefix}=\"{ns}\" Requires=\"{prefix}\"><xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"{}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.microsoft.com/office/drawing/2014/chartex\"><cx:chart xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\" r:id=\"{rid}\"/></a:graphicData></a:graphic></xdr:graphicFrame></mc:Choice><mc:Fallback><xdr:sp macro=\"\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"0\" name=\"\"/><xdr:cNvSpPr><a:spLocks noTextEdit=\"1\"/></xdr:cNvSpPr></xdr:nvSpPr><xdr:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr><xdr:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>This chart type can't be shown by this application.</a:t></a:r></a:p></xdr:txBody></xdr:sp></mc:Fallback></mc:AlternateContent>",
                    chart_name(ch, id),
                    xfrm(&ch.anchor, "xdr:xfrm"),
                    xfrm(&ch.anchor, "a:xfrm")
                );
            }
            Obj::Chart(ch, rid) => {
                let (open, close) = anchor_open(sheet, &ch.anchor);
                close_tag = close;
                s.push_str(&open);
                let _ = write!(
                    s,
                    "<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"{}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr>{}<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\"><c:chart r:id=\"{rid}\"/></a:graphicData></a:graphic></xdr:graphicFrame>",
                    chart_name(ch, id),
                    xfrm(&ch.anchor, "xdr:xfrm")
                );
            }
            Obj::Shape(sh) if sh.kind == ShapeKind::Equation => {
                let (open, close) = anchor_open(sheet, &sh.anchor);
                close_tag = close;
                s.push_str(&open);
                write_equation(&mut s, sh, id, theme);
            }
            Obj::Shape(sh) => {
                let (open, close) = anchor_open(sheet, &sh.anchor);
                close_tag = close;
                s.push_str(&open);
                if let Some(xml) = kept::write(sh, id, &ids).or_else(|| ink::write(sh, theme, id)) {
                    s.push_str(&xml);
                    s.push_str("<xdr:clientData/>");
                    s.push_str(close_tag);
                    continue;
                }
                let (prst, tx) = match sh.kind {
                    ShapeKind::Rectangle => ("rect", false),
                    ShapeKind::RoundedRectangle => ("roundRect", false),
                    ShapeKind::Ellipse => ("ellipse", false),
                    ShapeKind::Triangle => ("triangle", false),
                    ShapeKind::Line | ShapeKind::Arrow => ("line", false),
                    // Equations are written by `write_equation`; this arm keeps the match whole.
                    ShapeKind::TextBox | ShapeKind::WordArt | ShapeKind::Equation => ("rect", true),
                    ShapeKind::Icon | ShapeKind::Ink => ("rect", false),
                };
                let _ = write!(
                    s,
                    "<xdr:sp macro=\"{}\" textlink=\"\"><xdr:nvSpPr><xdr:cNvPr id=\"{id}\" name=\"{}\"/><xdr:cNvSpPr{}/></xdr:nvSpPr><xdr:spPr>{}<a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom>",
                    if sh.macro_name.is_empty() { String::new() } else { format!("[0]!{}", esc_attr(&sh.macro_name)) },
                    if sh.name.is_empty() { format!("Shape {}", id - 1) } else { esc_attr(&sh.name) },
                    if tx { " txBox=\"1\"" } else { "" },
                    xfrm(&sh.anchor, "a:xfrm")
                );
                if let Some(c) = color_xml(&sh.fill, theme) {
                    let _ = write!(s, "<a:solidFill>{c}</a:solidFill>");
                }
                let line_c = color_xml(&sh.line, theme);
                if sh.format.no_line {
                    s.push_str("<a:ln><a:noFill/></a:ln>");
                } else {
                    // The outline Celdas draws when none is set (dark grey), written out: a shape
                    // with no `a:ln` has no outline in Excel.
                    let emu = sh.format.line_width.filter(|w| w.is_finite()).map_or(9525, |w| (w.clamp(0.0, 100.0) * 12700.0).round() as u32);
                    let _ = write!(s, "<a:ln w=\"{emu}\">");
                    match line_c {
                        Some(c) => {
                            let _ = write!(s, "<a:solidFill>{c}</a:solidFill>");
                        }
                        None if sh.kind == ShapeKind::Arrow => s.push_str("<a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill>"),
                        None => s.push_str("<a:solidFill><a:srgbClr val=\"505050\"/></a:solidFill>"),
                    }
                    if sh.kind == ShapeKind::Arrow {
                        s.push_str("<a:tailEnd type=\"triangle\"/>");
                    }
                    s.push_str("</a:ln>");
                }
                s.push_str("</xdr:spPr>");
                // A WordArt with no text still writes its body, which carries the WordArt marker.
                if !sh.text.is_empty() || sh.kind == ShapeKind::WordArt {
                    let f = &sh.format;
                    let anchor = match f.anchor {
                        Some(ShapeTextAnchor::Top) => " anchor=\"t\"",
                        Some(ShapeTextAnchor::Middle) => " anchor=\"ctr\"",
                        Some(ShapeTextAnchor::Bottom) => " anchor=\"b\"",
                        None if sh.kind == ShapeKind::TextBox => " anchor=\"t\"",
                        None => "",
                    };
                    let insets = text::insets(f);
                    if sh.kind == ShapeKind::WordArt {
                        // Our WordArt marker: a (non-warping) text warp, which the reader maps back to WordArt.
                        let _ = write!(
                            s,
                            "<xdr:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"{anchor}{insets}><a:prstTxWarp prst=\"textNoShape\"><a:avLst/></a:prstTxWarp></a:bodyPr><a:lstStyle/>"
                        );
                    } else {
                        let _ = write!(s, "<xdr:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"{anchor}{insets}/><a:lstStyle/>");
                    }
                    let algn = match f.align {
                        None => "",
                        Some(ShapeTextAlign::Left) => " algn=\"l\"",
                        Some(ShapeTextAlign::Center) => " algn=\"ctr\"",
                        Some(ShapeTextAlign::Right) => " algn=\"r\"",
                    };
                    let rtl = if f.rtl { " rtl=\"1\"" } else { "" };
                    let ppr = if algn.is_empty() && rtl.is_empty() { String::new() } else { format!("<a:pPr{algn}{rtl}/>") };
                    text::paragraphs(&mut s, &sh.text, f, &ppr, theme);
                    s.push_str("</xdr:txBody>");
                }
                s.push_str("</xdr:sp>");
            }
        }
        s.push_str("<xdr:clientData/>");
        s.push_str(close_tag);
    }
    s.push_str("</xdr:wsDr>");
    s
}

/// File extension for an image MIME type.
pub fn image_ext(mime: &str, data: &[u8]) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/svg+xml" => "svg",
        "image/x-emf" => "emf",
        "image/x-wmf" => "wmf",
        "image/webp" => "webp",
        _ => {
            if data.starts_with(b"\x89PNG") {
                "png"
            } else if data.starts_with(&[0xFF, 0xD8]) {
                "jpeg"
            } else if data.starts_with(b"GIF8") {
                "gif"
            } else {
                "png"
            }
        }
    }
}

pub fn image_content_type(ext: &str) -> &'static str {
    match ext {
        "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tiff" => "image/tiff",
        "svg" => "image/svg+xml",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        "webp" => "image/webp",
        _ => "image/png",
    }
}
