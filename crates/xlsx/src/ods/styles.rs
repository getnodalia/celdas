//! ODS table-cell styles. Automatic names are scoped to content.xml. A parent
//! always names a common style from styles.xml, even if a cell style shadows it.

use std::collections::HashMap;

use celdas_model::{Color, Fill, HAlign, NumFmt, Style, StyleId, StyleTable, VAlign};
use nodalia_sheet::ods_style::{Align, Background, Catalog, Definition, Properties};
use nodalia_xml::{Event, Events};

use super::{NAMES, attr, xml_error};
use crate::IoError;

// Cache each number format separately. A named style can be used by a string,
// a calendar date and a duration on the same sheet.
#[derive(Default)]
pub(super) struct Styles {
    catalog: Catalog,
    ids: HashMap<String, Vec<(Option<&'static str>, StyleId)>>,
}

impl Styles {
    pub(super) fn common(bytes: &[u8]) -> Result<Self, IoError> {
        let data = crate::xml::to_utf8(bytes);
        let mut reader = crate::xml::qualified(&NAMES).events(&data);
        let mut depth = 0usize;
        let mut styles = Self::default();
        while let Some(event) = reader.next().map_err(xml_error)? {
            match event {
                Event::Start { name, .. } if depth == 1 && name == "office:styles" => styles.collection(&mut reader, false)?,
                Event::Start { name, .. } => {
                    if depth == 0 && name != "office:document-styles" {
                        return Err(xml_error("unexpected styles root"));
                    }
                    depth += 1;
                }
                Event::End { .. } => depth = depth.checked_sub(1).ok_or_else(|| xml_error("unexpected styles end"))?,
                _ => {}
            }
        }
        Ok(styles)
    }

    /// The reader has consumed the collection start. Read only direct definitions
    /// and their immediate property groups, never styles buried inside extensions.
    pub(super) fn collection(&mut self, reader: &mut Events<'_, '_>, automatic: bool) -> Result<(), IoError> {
        let mut depth = 0usize;
        let mut active = None;
        while let Some(event) = reader.next().map_err(xml_error)? {
            match event {
                Event::Start { name, attrs } => {
                    if depth == 0 {
                        active = definition(&name, &attrs, automatic)?;
                    } else if depth == 1
                        && let Some((_, style)) = &mut active
                    {
                        for (key, value) in attrs {
                            style.properties.apply(&name, &key, &value);
                        }
                    }
                    depth += 1;
                }
                Event::End { .. } if depth == 0 => return Ok(()),
                Event::End { .. } => {
                    depth -= 1;
                    if depth == 0
                        && let Some((name, style)) = active.take()
                    {
                        if let Some(key) = name {
                            self.catalog.insert(key, automatic, style).map_err(|_| IoError::TooLarge("ODS style collection exceeds limit".into()))?;
                        } else {
                            self.catalog.defaults = style.properties;
                        }
                    }
                }
                _ => {}
            }
        }
        Err(xml_error("incomplete ODS styles"))
    }

    pub(super) fn id(&mut self, table: &mut StyleTable, name: Option<&str>, code: Option<&'static str>) -> StyleId {
        let key = name.unwrap_or("");
        if let Some((_, id)) = self.ids.get(key).and_then(|v| v.iter().find(|(fmt, _)| *fmt == code)) {
            return *id;
        }
        let properties = self.catalog.resolve(name);
        let id = table.derive(StyleId::DEFAULT, |style| {
            apply(style, properties);
            if let Some(fmt) = code {
                style.num_fmt = NumFmt::new(fmt);
            }
        });
        // Untrusted references may name arbitrary missing styles.
        if key.len() <= 512 && self.ids.len() < 32768 {
            self.ids.entry(key.to_owned()).or_default().push((code, id));
        }
        id
    }
}

type NamedStyle = (Option<String>, Definition);

fn definition(name: &str, attrs: &[(String, String)], automatic: bool) -> Result<Option<NamedStyle>, IoError> {
    if attr(attrs, "style:family")?.as_deref() != Some("table-cell") {
        return Ok(None);
    }
    match name {
        "style:default-style" if !automatic => Ok(Some((None, Definition::default()))),
        "style:style" => {
            let Some(name) = attr(attrs, "style:name")? else { return Ok(None) };
            let parent = attr(attrs, "style:parent-style-name")?;
            Ok(Some((Some(name), Definition { parent, ..Definition::default() })))
        }
        _ => Ok(None),
    }
}

fn apply(style: &mut Style, p: Properties) {
    if let Some(b) = p.bold {
        style.font.bold = b;
    }
    if let Some(i) = p.italic {
        style.font.italic = i;
    }
    if let Some(rgb) = p.color {
        style.font.color = Color::Rgb(rgb);
    }
    if let Some(fill) = p.background {
        style.fill = match fill {
            Background::Transparent => Fill::default(),
            Background::Rgb(rgb) => Fill::solid(Color::Rgb(rgb)),
        };
    }
    if let Some(w) = p.wrap {
        style.align.wrap = w;
    }
    if let Some(h) = p.horizontal {
        style.align.h = match h {
            Align::Left | Align::Start => HAlign::Left,
            Align::Right | Align::End => HAlign::Right,
            Align::Center => HAlign::Center,
            Align::Justify => HAlign::Justify,
        };
    }
    if let Some(v) = p.vertical {
        use nodalia_sheet::VAlign as Vertical;
        style.align.v = match v {
            Vertical::Top => VAlign::Top,
            Vertical::Center => VAlign::Center,
            Vertical::Bottom => VAlign::Bottom,
            Vertical::Justify => VAlign::Justify,
            Vertical::Distributed => VAlign::Distributed,
        };
    }
}
