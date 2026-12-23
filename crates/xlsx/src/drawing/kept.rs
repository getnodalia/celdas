//! Shapes written back as the file had them. The model holds what Celdas shows of a shape; its XML
//! holds more (each paragraph's alignment, gradients, effects, locks). While nobody edits the shape,
//! a save writes that XML again, with a new number and without its link to a cell.
//!
//! A shape is kept only when its XML stands on its own: transitional namespaces with a prefix, no
//! relationship (a picture fill, a hyperlink) and a bounded size. Any other is written from the
//! model.

use std::borrow::Cow;
use std::collections::HashMap;

use celdas_model::Shape;
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::QName;
use quick_xml::{Reader, Writer};

use super::Obj;
use crate::IoError;
use crate::passthrough::{map_rel_ids, with_decls};
use crate::read::Ctx;
use crate::xml::{self, El};

const NS_DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
/// Largest XML kept for one shape, and for the shapes of one drawing.
const MAX_SHAPE: usize = 1024 * 1024;
const MAX_DRAWING: usize = 32 * 1024 * 1024;

pub fn is_shape(e: &El) -> bool {
    e.name == "sp" || e.name == "cxnSp"
}

/// The XML of the shapes of a drawing, by anchor and by place in the anchor. Empty when the text
/// and the parsed drawing `x` don't line up.
pub fn sources(cx: &mut Ctx<'_>, part: &str, x: &El) -> Result<Vec<Vec<Option<String>>>, IoError> {
    let Some(bytes) = cx.pkg.read(part)? else { return Ok(Vec::new()) };
    let found = scan(&bytes).unwrap_or_default();
    let lines_up = found.len() == x.children.len() && found.iter().zip(&x.children).all(|(f, a)| f.len() == a.children.len());
    Ok(if lines_up { found } else { Vec::new() })
}

fn scan(bytes: &[u8]) -> Option<Vec<Vec<Option<String>>>> {
    let data = xml::to_utf8(bytes);
    let text = std::str::from_utf8(&data).ok()?;
    let mut reader = Reader::from_str(text);
    let mut decls: Vec<(String, String)> = Vec::new();
    let mut anchors: Vec<Vec<Option<String>>> = Vec::new();
    let mut depth = 0usize;
    let mut total = 0usize;
    loop {
        let start = usize::try_from(reader.buffer_position()).ok()?;
        match reader.read_event().ok()? {
            Event::Eof => return Some(anchors),
            Event::Start(e) => match depth {
                0 => {
                    decls = declared(&e)?;
                    depth = 1;
                }
                1 => {
                    anchors.push(Vec::new());
                    depth = 2;
                }
                _ => {
                    let shape = matches!(e.local_name().as_ref(), b"sp" | b"cxnSp");
                    reader.read_to_end(e.name()).ok()?;
                    let end = usize::try_from(reader.buffer_position()).ok()?;
                    let frag = text.get(start..end).filter(|f| shape && f.len() <= MAX_SHAPE && total.saturating_add(f.len()) <= MAX_DRAWING);
                    let kept = frag.and_then(|f| standalone(f, &decls));
                    total = total.saturating_add(kept.as_ref().map_or(0, String::len));
                    anchors.last_mut()?.push(kept);
                }
            },
            Event::Empty(_) => match depth {
                0 => return None,
                1 => anchors.push(Vec::new()),
                _ => anchors.last_mut()?.push(None),
            },
            Event::End(_) => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
}

/// The prefixes the root declares; `None` for a default namespace, which a fragment can't carry
/// into our drawing.
fn declared(root: &BytesStart<'_>) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    for a in root.attributes().with_checks(false) {
        let a = a.ok()?;
        let key = a.key.as_ref();
        if key == b"xmlns" {
            return None;
        }
        if let Some(p) = key.strip_prefix(b"xmlns:") {
            let v = std::str::from_utf8(&a.value).ok().filter(|v| !v.contains('"'))?;
            out.push((std::str::from_utf8(p).ok()?.to_string(), v.to_string()));
        }
    }
    Some(out)
}

/// The fragment with the root's namespaces, when nothing in it points outside.
fn standalone(frag: &str, decls: &[(String, String)]) -> Option<String> {
    let prefix = frag.strip_prefix('<')?.split_once(':').map(|(p, _)| p)?;
    if !decls.iter().any(|(p, v)| p == prefix && v == NS_DRAWING) {
        return None;
    }
    let whole = with_decls(frag, decls);
    map_rel_ids(&whole, &mut |_| None)?;
    Some(whole)
}

/// The number each kept shape had in its file, and the one it gets now. A number two shapes shared
/// is left out: nothing can tell which one was meant.
pub fn new_ids(objs: &[Obj<'_>]) -> HashMap<String, Option<usize>> {
    let mut ids: HashMap<String, Option<usize>> = HashMap::new();
    for (i, o) in objs.iter().enumerate() {
        let Obj::Shape(sh) = o else { continue };
        let Some(old) = sh.unedited_source().and_then(own_id) else { continue };
        ids.entry(old).and_modify(|v| *v = None).or_insert(Some(i + 2));
    }
    ids
}

fn own_id(source: &str) -> Option<String> {
    let mut reader = Reader::from_str(source);
    loop {
        match reader.read_event().ok()? {
            Event::Eof => return None,
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"cNvPr" => {
                let a = e.attributes().with_checks(false).flatten().find(|a| a.key.as_ref() == b"id")?;
                return String::from_utf8(a.value.into_owned()).ok();
            }
            _ => {}
        }
    }
}

/// An unedited shape's XML numbered `id`. `None` when there is none, or when a connector is tied to
/// a shape whose number is not known.
pub fn write(sh: &Shape, id: usize, ids: &HashMap<String, Option<usize>>) -> Option<String> {
    let source = sh.unedited_source()?;
    let mut reader = Reader::from_str(source);
    let mut writer = Writer::new(Vec::with_capacity(source.len()));
    let mut numbered = false;
    loop {
        let (e, empty) = match reader.read_event().ok()? {
            Event::Eof => break,
            Event::Start(e) => (e, false),
            Event::Empty(e) => (e, true),
            ev => {
                writer.write_event(ev).ok()?;
                continue;
            }
        };
        let change = match e.local_name().as_ref() {
            b"cNvPr" if !numbered => {
                numbered = true;
                Some((&b"id"[..], id.to_string()))
            }
            b"stCxn" | b"endCxn" => {
                let old = e.attributes().with_checks(false).flatten().find(|a| a.key.as_ref() == b"id")?;
                let new = (*ids.get(std::str::from_utf8(&old.value).ok()?)?)?;
                Some((&b"id"[..], new.to_string()))
            }
            // The link to a cell would go stale when the cell moves: Celdas doesn't follow it.
            b"sp" => Some((&b"textlink"[..], String::new())),
            _ => None,
        };
        let e = match change {
            Some((key, value)) => with_attr(&e, key, &value)?,
            None => e.into_owned(),
        };
        writer.write_event(if empty { Event::Empty(e) } else { Event::Start(e) }).ok()?;
    }
    String::from_utf8(writer.into_inner()).ok().filter(|_| numbered)
}

/// `e` with its attribute `key`, if it has one, set to `value` (plain text without markup).
fn with_attr(e: &BytesStart<'_>, key: &[u8], value: &str) -> Option<BytesStart<'static>> {
    let mut out = BytesStart::new(String::from_utf8(e.name().as_ref().to_vec()).ok()?);
    for a in e.attributes().with_checks(false) {
        let a = a.ok()?;
        let value = if a.key.as_ref() == key { Cow::Borrowed(value.as_bytes()) } else { a.value.clone() };
        out.push_attribute(Attribute { key: QName(a.key.as_ref()), value });
    }
    Some(out)
}
