//! Shapes written back as the file had them. The model holds what Celdas shows of a shape; its XML
//! holds more (each paragraph's alignment, gradients, effects, locks). While nobody edits the shape,
//! a save writes that XML again, with a new number and without its link to a cell.
//!
//! A shape is kept only when its XML stands on its own: transitional namespaces with a prefix, no
//! relationship (a picture fill, a hyperlink) and a bounded size. Any other is written from the
//! model.

use std::collections::HashMap;

use celdas_model::Shape;
use nodalia_xml::Event;

use super::Obj;
use crate::IoError;
use crate::passthrough::{map_rel_ids, with_decls};
use crate::read::Ctx;
use crate::xml::fragments;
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
    let mut reader = fragments::events(text, xml::MAX_DEPTH);
    let mut decls = Vec::new();
    let mut anchors: Vec<Vec<Option<String>>> = Vec::new();
    let mut depth = 0usize;
    let mut total = 0usize;
    while let Some(event) = reader.next().ok()? {
        match event {
            Event::Start { attrs, .. } if depth == 0 => {
                if attrs.iter().any(|(key, _)| key == "xmlns") {
                    return None;
                }
                decls = fragments::namespaces(&attrs);
                depth = 1;
            }
            Event::Start { .. } if depth == 1 => {
                anchors.push(Vec::new());
                depth = 2;
            }
            Event::Start { name, .. } => {
                let start = reader.span().start;
                let end = fragments::skip(&mut reader)?;
                let shape = matches!(fragments::local(&name), "sp" | "cxnSp");
                let kept = text
                    .get(start..end)
                    .filter(|f| shape && f.len() <= MAX_SHAPE && total.saturating_add(f.len()) <= MAX_DRAWING)
                    .and_then(|f| standalone(f, &decls))
                    .filter(|f| f.len() <= MAX_SHAPE && total.saturating_add(f.len()) <= MAX_DRAWING);
                total = total.saturating_add(kept.as_ref().map_or(0, String::len));
                anchors.last_mut()?.push(kept);
            }
            Event::End { .. } => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    Some(anchors)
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
    let mut events = fragments::events(source, xml::MAX_DEPTH);
    while let Some(event) = events.next().ok()? {
        if let Event::Start { name, attrs } = event
            && fragments::local(&name) == "cNvPr"
        {
            return attrs.into_iter().find(|(k, _)| k == "id").map(|(_, v)| v);
        }
    }
    None
}

/// Renumber a preserved shape and its connectors. A stale cell link is cleared.
/// If a connector has no known destination, let the model write the shape.
pub fn write(sh: &Shape, id: usize, ids: &HashMap<String, Option<usize>>) -> Option<String> {
    let mut numbered = false;
    let xml = fragments::edit(sh.unedited_source()?, xml::MAX_DEPTH, |_, name, attrs| {
        let key = match name {
            "sp" => "textlink",
            "cNvPr" if !numbered => "id",
            "stCxn" | "endCxn" => "id",
            _ => return Some(false),
        };
        let Some((_, value)) = attrs.iter_mut().find(|(k, _)| k == key) else {
            return (name == "sp").then_some(false);
        };
        match name {
            "sp" => value.clear(),
            "cNvPr" => {
                numbered = true;
                *value = id.to_string();
            }
            _ => *value = ids.get(value.as_str()).copied().flatten()?.to_string(),
        }
        Some(true)
    })?;
    numbered.then_some(xml)
}

#[cfg(test)]
mod native_tests {
    use super::*;

    #[test]
    fn anchors_keep_positions_and_do_not_retain_linked_shapes() {
        let xml = format!(
            r#"<d:wsDr xmlns:d="{NS_DRAWING}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
        <d:oneCellAnchor><d:from/><d:sp><d:cNvPr id='4' name='A&amp;B'/></d:sp><d:clientData/></d:oneCellAnchor>
        <d:twoCellAnchor><d:sp><d:link r:id='r1'/></d:sp></d:twoCellAnchor></d:wsDr>"#
        );
        let anchors = scan(xml.as_bytes()).unwrap();
        assert_eq!(anchors.len(), 2);
        assert_eq!(anchors[0].len(), 3);
        assert_eq!(anchors[0][1].as_deref().and_then(own_id).as_deref(), Some("4"));
        assert!(anchors[0][1].as_ref().is_some_and(|x| x.contains("name='A&amp;B'")));
        assert_eq!(anchors[1], [None]);
    }
}
