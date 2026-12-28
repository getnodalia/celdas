//! Strict package index for XLSB. Sniffing stops after resolving the workbook.
//! Import opens only parts with the expected internal relationship and MIME type.
use std::collections::BTreeMap;

use nodalia_opc::{dir_of, rels_path};
use nodalia_xml::{Doctype, Event, Options};

use super::invalid;
use crate::IoError;
use crate::package::{Package, normalize, resolve};

const MAX_META: u64 = 1024 * 1024;
const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

type Attributes = [(String, String)];

fn attr<'a>(attrs: &'a Attributes, key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

fn required<'a>(attrs: &'a Attributes, key: &str) -> Result<&'a str, IoError> {
    attr(attrs, key).filter(|v| !v.is_empty()).ok_or_else(|| invalid(format!("missing {key} in package metadata")))
}

fn declaration(name: &str) -> Option<&str> {
    match name {
        "xmlns" => Some(""),
        _ => name.strip_prefix("xmlns:"),
    }
}

// Only a root or a direct child can contribute. A child may shadow a binding,
// including the default namespace. Leave attribute names as written so an
// undeclared prefixed attribute can never masquerade as an unqualified Id.
fn metadata(bytes: &[u8], ns: &str, root: &str, mut visit: impl FnMut(&str, &Attributes) -> Result<(), IoError>) -> Result<(), IoError> {
    let source = crate::xml::to_utf8(bytes);
    let options = Options { doctype: Doctype::Reject, ..Default::default() }.strict();
    let mut xml = options.events(&source);
    let mut bindings = BTreeMap::new();
    let mut depth = 0usize;
    let mut seen = false;
    while let Some(event) = xml.next()? {
        match event {
            Event::Start { name, attrs } => {
                if depth == 0 {
                    for (key, uri) in &attrs {
                        if let Some(prefix) = declaration(key) {
                            bindings.insert(prefix.to_owned(), uri == ns);
                        }
                    }
                }
                if depth <= 1 {
                    let (prefix, local) = name.split_once(':').unwrap_or(("", &name));
                    let here = attrs.iter().find(|(key, _)| declaration(key) == Some(prefix));
                    let bound = here.map_or_else(|| bindings.get(prefix) == Some(&true), |(_, uri)| uri == ns);
                    if depth == 0 {
                        if seen || !bound || local != root {
                            return Err(invalid("unexpected package metadata root"));
                        }
                        seen = true;
                    } else if bound {
                        visit(local, &attrs)?;
                    }
                }
                depth += 1;
            }
            Event::End { .. } => depth = depth.checked_sub(1).ok_or_else(|| invalid("unmatched metadata end"))?,
            _ => {}
        }
    }
    if !seen || depth != 0 {
        return Err(invalid("incomplete package metadata"));
    }
    Ok(())
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Book,
    Strings,
    Worksheet,
    Skip,
    Other,
}

impl Kind {
    fn relationship(uri: &str) -> Self {
        let Some((base, name)) = uri.rsplit_once('/') else { return Self::Other };
        match base {
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            | "http://purl.oclc.org/ooxml/officeDocument/relationships"
            | "http://schemas.microsoft.com/office/2006/relationships" => {}
            _ => return Self::Other,
        }
        match name {
            "officeDocument" => Self::Book,
            "sharedStrings" => Self::Strings,
            "worksheet" => Self::Worksheet,
            "chartsheet" | "dialogsheet" | "xlMacrosheet" | "xlIntlMacrosheet" => Self::Skip,
            _ => Self::Other,
        }
    }

    fn accepts(self, mime: &str) -> bool {
        match self {
            Self::Book => matches!(mime, "application/vnd.ms-excel.main" | "application/vnd.ms-excel.sheet.binary.macroEnabled.main"),
            Self::Worksheet => mime == "application/vnd.ms-excel.worksheet",
            Self::Strings => mime == "application/vnd.ms-excel.sharedStrings",
            _ => false,
        }
    }
}

struct Link {
    kind: Kind,
    internal: Option<String>,
}

impl Link {
    fn path(&self) -> Result<&str, IoError> {
        self.internal.as_deref().ok_or_else(|| invalid("external relationship for a workbook part"))
    }
}

pub(super) struct Links(BTreeMap<String, Link>);

impl Links {
    fn unique(&self, kind: Kind) -> Result<Option<&str>, IoError> {
        let mut candidates = self.0.values().filter(|link| link.kind == kind);
        let first = candidates.next();
        if candidates.next().is_some() {
            return Err(invalid("ambiguous workbook or shared-string relationship"));
        }
        first.map(Link::path).transpose()
    }
}

#[derive(Default)]
struct Types {
    overrides: BTreeMap<String, String>,
    defaults: BTreeMap<String, String>,
}

impl Types {
    fn parse(data: &[u8]) -> Result<Self, IoError> {
        let mut index = Self::default();
        metadata(data, CT_NS, "Types", |element, attrs| {
            let (table, key) = match element {
                "Override" => (&mut index.overrides, normalize(required(attrs, "PartName")?)),
                "Default" => (&mut index.defaults, required(attrs, "Extension")?.to_ascii_lowercase()),
                _ => return Ok(()),
            };
            let mime = required(attrs, "ContentType")?;
            if table.insert(key, mime.to_owned()).is_some_and(|prior| prior != mime) {
                return Err(invalid("conflicting package content types"));
            }
            Ok(())
        })?;
        Ok(index)
    }

    fn check(&self, path: &str, kind: Kind) -> Result<(), IoError> {
        let mime = self.overrides.get(&normalize(path)).or_else(|| {
            let (_, extension) = path.rsplit_once('.')?;
            self.defaults.get(&extension.to_ascii_lowercase())
        });
        if !mime.is_some_and(|value| kind.accepts(value)) {
            return Err(invalid(format!("wrong or missing content type for {path}")));
        }
        Ok(())
    }
}

fn small(zip: &mut Package<'_>, path: &str) -> Result<Vec<u8>, IoError> {
    zip.read_limited(path, MAX_META)?.ok_or_else(|| invalid(format!("missing metadata part {path}")))
}

pub(super) struct Parts<'a> {
    zip: Package<'a>,
    types: Types,
}

impl<'a> Parts<'a> {
    pub(super) fn open(bytes: &'a [u8]) -> Result<(Self, String), IoError> {
        let mut zip = Package::open(bytes)?;
        let types = Types::parse(&small(&mut zip, "[Content_Types].xml")?)?;
        let mut parts = Self { zip, types };
        let roots = parts.links("")?;
        let book = roots.unique(Kind::Book)?.ok_or_else(|| invalid("missing workbook relationship"))?;
        parts.types.check(book, Kind::Book)?;
        if !parts.zip.has(book) {
            return Err(invalid(format!("missing workbook part {book}")));
        }
        Ok((parts, book.to_owned()))
    }

    pub(super) fn links(&mut self, source: &str) -> Result<Links, IoError> {
        let data = small(&mut self.zip, &rels_path(source))?;
        let mut entries = BTreeMap::new();
        metadata(&data, REL_NS, "Relationships", |element, attrs| {
            if element != "Relationship" {
                return Ok(());
            }
            let id = required(attrs, "Id")?;
            let kind = Kind::relationship(required(attrs, "Type")?);
            let target = required(attrs, "Target")?;
            let internal = match attr(attrs, "TargetMode") {
                None | Some("Internal") => Some(resolve(dir_of(source), target)),
                Some("External") => None,
                Some(_) => return Err(invalid("unknown relationship target mode")),
            };
            if entries.insert(id.to_owned(), Link { kind, internal }).is_some() {
                return Err(invalid("duplicate relationship ID"));
            }
            Ok(())
        })?;
        Ok(Links(entries))
    }

    pub(super) fn table<'b>(&self, links: &'b Links) -> Result<Option<&'b str>, IoError> {
        let path = links.unique(Kind::Strings)?;
        if let Some(name) = path {
            self.types.check(name, Kind::Strings)?;
        }
        Ok(path)
    }

    pub(super) fn sheet<'b>(&self, links: &'b Links, id: &str) -> Result<Option<&'b str>, IoError> {
        let link = links.0.get(id).ok_or_else(|| invalid("worksheet relationship is missing"))?;
        let path = link.path()?;
        match link.kind {
            Kind::Skip => Ok(None),
            Kind::Worksheet => {
                self.types.check(path, link.kind)?;
                Ok(Some(path))
            }
            _ => Err(invalid("unknown sheet relationship type")),
        }
    }

    pub(super) fn read(&mut self, path: &str) -> Result<Vec<u8>, IoError> {
        self.zip.read(path)?.ok_or_else(|| invalid(format!("missing part {path}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_direct_relationships_and_unqualified_attributes_count() {
        let data = format!(
            r#"<p:Relationships xmlns:p="{REL_NS}" xmlns:q="other">
            <q:Relationship Id="bad"/>
            <p:Relationship xmlns:p="other" Id="shadowed"/>
            <p:Relationship q:Id="wrong" Id="r&#49;"/>
            <wrapper><p:Relationship Id="nested"/></wrapper>
        </p:Relationships>"#
        );
        let mut ids = Vec::new();
        metadata(data.as_bytes(), REL_NS, "Relationships", |name, attrs| {
            assert_eq!(name, "Relationship");
            ids.push(required(attrs, "Id")?.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(ids, ["r1"]);
        let broken = data.trim_end_matches("</p:Relationships>");
        assert!(metadata(broken.as_bytes(), REL_NS, "Relationships", |_, _| Ok(())).is_err());
    }
}
