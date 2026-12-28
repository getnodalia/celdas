//! Byte spans for retained worksheet, chart and drawing XML. Input may be a
//! subtree whose namespace bindings live on an enclosing element.

use nodalia_xml::{Doctype, Event, Events, Limits, Options, UnknownEntity};

pub(crate) fn events(text: &str, depth: usize) -> Events<'static, '_> {
    Options {
        strict_end_tags: true,
        unknown_entity: UnknownEntity::Error,
        doctype: Doctype::Reject,
        limits: Limits { max_depth: depth, ..Limits::default() },
        ..Options::default()
    }
    .events(text.as_bytes())
}

pub(crate) fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// End of a subtree whose start was just read. Self-closing tags have a
/// synthetic end event at the same byte span as their start.
pub(crate) fn skip(reader: &mut Events<'_, '_>) -> Option<usize> {
    let mut nested = 0usize;
    while let Some(event) = reader.next().ok()? {
        match event {
            Event::Start { .. } => nested += 1,
            Event::End { .. } if nested == 0 => return Some(reader.span().end),
            Event::End { .. } => nested -= 1,
            _ => {}
        }
    }
    None
}

pub(crate) fn namespaces(attrs: &[(String, String)]) -> Vec<(String, String)> {
    attrs.iter().filter_map(|(name, value)| Some((name.strip_prefix("xmlns:")?.to_owned(), nodalia_xml::esc_attr(value)))).collect()
}

/// Leave untouched spans byte-for-byte intact. The visitor returns true only
/// for start tags needing serialization, or None to abandon the entire edit.
pub(crate) fn edit(text: &str, depth: usize, mut visit: impl FnMut(usize, &str, &mut [(String, String)]) -> Option<bool>) -> Option<String> {
    let mut reader = events(text, depth);
    let mut result = String::with_capacity(text.len());
    let mut copied = 0;
    let mut level = 0usize;
    while let Some(event) = reader.next().ok()? {
        match event {
            Event::Start { name, mut attrs } => {
                let changed = visit(level, local(&name), &mut attrs)?;
                level += 1;
                if changed {
                    let span = reader.span();
                    result.push_str(text.get(copied..span.start)?);
                    result.push('<');
                    result.push_str(&name);
                    for (key, value) in attrs {
                        result.push(' ');
                        result.push_str(&key);
                        result.push_str("=\"");
                        nodalia_xml::push_esc_attr(&mut result, &value);
                        result.push('"');
                    }
                    if text.get(span.clone())?.ends_with("/>") {
                        result.push('/');
                    }
                    result.push('>');
                    copied = span.end;
                }
            }
            Event::End { .. } => level = level.checked_sub(1)?,
            _ => {}
        }
    }
    result.push_str(text.get(copied..)?);
    Some(result)
}
