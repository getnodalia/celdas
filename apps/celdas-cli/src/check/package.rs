use nodalia_xml::{Doctype, Event, Options};
use nodalia_zip::{Archive as Zip, Limits};

use super::{BTreeMap, HashMap, HashSet};

/// Largest package part read while validating a written package.
const MAX_XML_PART: u64 = 64 * 1024 * 1024;

/// Most zip entries looked at while validating a written package.
const MAX_ENTRIES: usize = 200_000;

/// Decompressed bytes that comparing one package's relationship kinds may read in total: the
/// relationship parts themselves and the targets whose content is checked.
const RELATIONSHIP_BUDGET: u64 = 512 * 1024 * 1024;

/// Relationship kinds (lower case) whose absence after a save isn't a loss: the calculation chain is
/// a cache Excel rebuilds, and Celdas never writes it.
pub(super) const REBUILT_KINDS: [&str; 1] = ["calcchain"];

// ---------------------------------------------------------------- package validation

/// `(element local name, attributes)` for every start/empty element of an XML part.
type XmlElement = (String, Vec<(String, String)>);

fn xml_elements(xml: &[u8]) -> Result<Vec<XmlElement>, String> {
    let data = nodalia_xml::to_utf8(xml);
    let mut events = package_options().events(&data);
    let mut out = Vec::new();
    while let Some(event) = events.next().map_err(|e| format!("invalid XML: {e}"))? {
        if let Event::Start { name, attrs } = event {
            out.push((name, attrs));
        }
    }
    Ok(out)
}

fn package_options() -> Options<'static> {
    Options { doctype: Doctype::Reject, ..Options::local().strict() }
}

fn attr<'a>(attrs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

/// Lower-cased part name without a leading slash: OPC part names compare case-insensitively.
fn part_key(name: &str) -> String {
    name.trim_start_matches('/').to_ascii_lowercase()
}

/// `%XX` escapes in a relationship target.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while let Some(&c) = b.get(i) {
        let hex = |j: usize| b.get(j).and_then(|h| (*h as char).to_digit(16));
        match (c, hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolves a relationship target against the source part's directory.
fn resolve_target(source_dir: &str, target: &str) -> String {
    let target = percent_decode(target.split('#').next().unwrap_or(target));
    let joined = match target.strip_prefix('/') {
        Some(abs) => abs.to_string(),
        None if source_dir.is_empty() => target,
        None => format!("{source_dir}/{target}"),
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn open(bytes: &[u8], max_total_bytes: u64) -> Result<Zip<'_>, String> {
    let zip = Zip::open(bytes, Limits { max_entries: MAX_ENTRIES as u64, max_total_bytes }).map_err(|e| format!("not a zip package: {e}"))?;
    if zip.has_duplicate_names() {
        return Err("duplicate ZIP part names".into());
    }
    Ok(zip)
}

fn zip_names(zip: &Zip<'_>) -> Vec<String> {
    zip.names().filter(|name| !name.ends_with('/') && !name.ends_with('\\')).map(|name| name.into_owned()).collect()
}

fn read_zip_part(zip: &mut Zip<'_>, name: &str) -> Result<Vec<u8>, String> {
    zip.read(name, MAX_XML_PART).map_err(|e| format!("{name}: {e}"))?.ok_or_else(|| format!("{name}: missing ZIP entry"))
}

#[derive(Debug)]
enum PartError {
    /// Reading the part would spend more than the remaining budget.
    OverBudget,
    Unreadable,
}

/// A failed read can still have expanded bytes. Reserve its allowance as well
/// so malformed parts cannot trigger a fresh decompression budget on each read.
fn read_zip_part_within(zip: &mut Zip<'_>, name: &str) -> Result<Vec<u8>, PartError> {
    let size = zip.declared_size(name).ok_or(PartError::Unreadable)?;
    if size > zip.budget().remaining() {
        return Err(PartError::OverBudget);
    }
    if size > MAX_XML_PART {
        return Err(PartError::Unreadable);
    }
    match zip.read(name, MAX_XML_PART) {
        Ok(Some(data)) => Ok(data),
        _ => {
            zip.budget_mut().charge(size).map_err(|_| PartError::OverBudget)?;
            Err(PartError::Unreadable)
        }
    }
}

/// Whether the producer flagged its cached results as stale with `<calcPr fullCalcOnLoad="1">`:
/// libraries that don't calculate write it, and store 0 or nothing as every formula's value.
pub(super) fn full_calc_on_load(bytes: &[u8]) -> bool {
    let Ok(mut zip) = open(bytes, 2 * MAX_XML_PART) else { return false };
    let names = zip_names(&zip);
    let find = |key: &str| names.iter().find(|n| part_key(n) == key).cloned();
    let mut workbook = "xl/workbook.xml".to_string();
    if let Some(rels) = find("_rels/.rels")
        && let Ok(xml) = read_zip_part(&mut zip, &rels)
        && let Ok(els) = xml_elements(&xml)
        && let Some(target) = els
            .iter()
            .find(|(e, a)| e == "Relationship" && attr(a, "Type").is_some_and(|t| t.ends_with("/officeDocument")))
            .and_then(|(_, a)| attr(a, "Target"))
    {
        workbook = resolve_target("", target);
    }
    let Some(name) = find(&part_key(&workbook)) else { return false };
    let Ok(xml) = read_zip_part(&mut zip, &name) else { return false };
    xml_elements(&xml)
        .ok()
        .into_iter()
        .flatten()
        .any(|(e, a)| e == "calcPr" && attr(&a, "fullCalcOnLoad").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")))
}

/// Problems Excel would repair in a written package: parts without a content type, content-type
/// overrides for missing parts, relationship files for missing parts, duplicate relationship ids
/// and internal relationships pointing at missing parts. `Err` when the package can't be read.
pub fn validate_package(bytes: &[u8]) -> Result<Vec<String>, String> {
    let mut zip = open(bytes, RELATIONSHIP_BUDGET)?;
    let names = zip_names(&zip);
    let parts: HashSet<String> = names.iter().map(|n| part_key(n)).collect();
    let mut read_part = |name: &str| read_zip_part(&mut zip, name);
    let mut issues = Vec::new();
    let ct_name = names.iter().find(|n| part_key(n) == "[content_types].xml").cloned();
    let (mut defaults, mut overrides) = (HashSet::new(), HashSet::new());
    match ct_name {
        None => issues.push("no [Content_Types].xml".to_string()),
        Some(n) => {
            for (el, attrs) in xml_elements(&read_part(&n)?).map_err(|e| format!("[Content_Types].xml: {e}"))? {
                match el.as_str() {
                    "Default" => {
                        if let Some(x) = attr(&attrs, "Extension") {
                            defaults.insert(x.to_ascii_lowercase());
                        }
                    }
                    "Override" => {
                        if let Some(p) = attr(&attrs, "PartName") {
                            overrides.insert(part_key(p));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort();
    for n in &sorted {
        let key = part_key(n);
        if key == "[content_types].xml" {
            continue;
        }
        let ext = key.rsplit('/').next().and_then(|f| f.rsplit_once('.')).map(|(_, e)| e.to_string());
        if !overrides.contains(&key) && !ext.is_some_and(|e| defaults.contains(&e)) {
            issues.push(format!("part {n} has no content type"));
        }
    }
    let mut missing_overrides: Vec<&String> = overrides.iter().filter(|p| !parts.contains(*p)).collect();
    missing_overrides.sort();
    for p in missing_overrides {
        issues.push(format!("content type override for missing part /{p}"));
    }
    for n in sorted {
        let key = part_key(n);
        let Some(rels_file) = key.strip_suffix(".rels") else { continue };
        // `dir/_rels/name.rels` describes `dir/name`; `_rels/.rels` the package itself.
        let (dir, file) = match rels_file.rsplit_once('/') {
            Some((d, f)) => (d, f),
            None => continue,
        };
        let Some(src_dir) = dir.strip_suffix("_rels").map(|d| d.trim_end_matches('/')) else { continue };
        let source = if src_dir.is_empty() { file.to_string() } else { format!("{src_dir}/{file}") };
        if !source.is_empty() && !parts.contains(&source) {
            issues.push(format!("{n} describes missing part {source}"));
        }
        let mut ids = HashSet::new();
        for (el, attrs) in xml_elements(&read_part(n)?).map_err(|e| format!("{n}: {e}"))? {
            if el != "Relationship" {
                continue;
            }
            let id = attr(&attrs, "Id").unwrap_or("");
            if !ids.insert(id.to_string()) {
                issues.push(format!("{n}: duplicate relationship id {id}"));
            }
            if attr(&attrs, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External")) {
                continue;
            }
            let target = attr(&attrs, "Target").unwrap_or("");
            let resolved = resolve_target(src_dir, target);
            if !parts.contains(&resolved.to_ascii_lowercase()) {
                let kind = attr(&attrs, "Type").and_then(|t| t.rsplit('/').next()).unwrap_or("?");
                issues.push(format!("{n}: {id} ({kind}) targets missing part {resolved}"));
            }
        }
    }
    Ok(issues)
}

/// Every relationship kind (last segment of the type, the same in the transitional and strict
/// namespaces) in the package's relationship parts, keyed in lower case. Relationships that carry
/// nothing are left out, as a save may rightly drop them: a link to a place in the workbook
/// (`#Sheet1!A1`, written as a cell's `location`) and a target part with nothing in it.
pub(super) fn relationship_kinds(bytes: &[u8]) -> Result<BTreeMap<String, String>, String> {
    relationship_kinds_within(bytes, RELATIONSHIP_BUDGET)
}

/// [`relationship_kinds`] reading at most `budget` decompressed bytes. `Err` once the relationship
/// parts alone need more: their kinds can't be listed completely.
fn relationship_kinds_within(bytes: &[u8], budget: u64) -> Result<BTreeMap<String, String>, String> {
    let mut zip = open(bytes, budget)?;
    let names = zip_names(&zip);
    let by_key: HashMap<String, &String> = names.iter().map(|n| (part_key(n), n)).collect();
    // Several relationships name the same part; each fresh check decompressed it again, so
    // repeated references to one highly compressible part multiplied the work. The verdict is
    // remembered per (part, named content) and the decompression the package can cause is
    // budgeted as a whole, the relationship parts included: many large, unreferenced rels parts
    // would otherwise each spend a full per-part allowance.
    let mut verdicts: HashMap<(String, &'static str), bool> = HashMap::new();
    let mut kinds = BTreeMap::new();
    for n in names.iter().filter(|n| part_key(n).ends_with(".rels")) {
        let Some(src_dir) = rels_source_dir(&part_key(n)) else { continue };
        let xml = match read_zip_part_within(&mut zip, n) {
            Ok(xml) => xml,
            Err(PartError::OverBudget) => return Err(format!("{n}: relationship check stopped at its decompression limit")),
            Err(PartError::Unreadable) => continue,
        };
        let Ok(els) = xml_elements(&xml) else { continue };
        for (_, attrs) in els.iter().filter(|(el, _)| el == "Relationship") {
            let Some(kind) = attr(attrs, "Type").and_then(|t| t.rsplit('/').next()) else { continue };
            let target = attr(attrs, "Target").unwrap_or("");
            if kind.eq_ignore_ascii_case("hyperlink") && target.starts_with('#') {
                continue;
            }
            let external = attr(attrs, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"));
            if !external
                && let Some(part) = by_key.get(&resolve_target(&src_dir, target).to_ascii_lowercase())
                && !holds_something(&mut zip, part, kind, &mut verdicts)
            {
                continue;
            }
            kinds.entry(kind.to_ascii_lowercase()).or_insert_with(|| kind.to_string());
        }
    }
    Ok(kinds)
}

/// The directory of the part a rels part describes: `xl` for `xl/_rels/workbook.xml.rels`, the
/// empty string for the package's `_rels/.rels`.
fn rels_source_dir(key: &str) -> Option<String> {
    let (dir, _) = key.strip_suffix(".rels")?.rsplit_once('/')?;
    Some(dir.strip_suffix("_rels")?.trim_end_matches('/').to_string())
}

/// Whether a part has content: an element under its root, or for comments (whose authors list
/// comes first) a comment, for VML a shape. Read only as far as needed; an unreadable part counts.
/// Cache the answer per part and marker. An unreadable target or an exhausted
/// archive budget is treated conservatively as a nonempty part.
fn holds_something(zip: &mut Zip<'_>, name: &str, kind: &str, verdicts: &mut HashMap<(String, &'static str), bool>) -> bool {
    let marker = match kind.to_ascii_lowercase().as_str() {
        "comments" => "comment",
        "vmldrawing" => "shape",
        _ => "any",
    };
    if let Some(v) = verdicts.get(&(name.to_ascii_lowercase(), marker)) {
        return *v;
    }
    let v = holds_something_uncached(zip, name, marker);
    verdicts.insert((name.to_ascii_lowercase(), marker), v);
    v
}

fn holds_something_uncached(zip: &mut Zip<'_>, name: &str, marker: &'static str) -> bool {
    let Some(size) = zip.declared_size(name) else { return true };
    // Large VML and drawing parts normally contain the first object near the
    // start. A short prefix is conclusive only when that object has been seen.
    const HEAD: usize = 8192;
    if size > HEAD as u64 {
        if zip.budget().remaining() < HEAD as u64 {
            return true;
        }
        match zip.read_head(name, HEAD) {
            Ok(Some(data)) if matches!(has_marker(&data, marker), Ok(true)) => return true,
            Ok(Some(_)) => {}
            _ => {
                let _ = zip.budget_mut().charge(HEAD as u64);
                return true;
            }
        }
    }
    let Ok(data) = read_zip_part_within(zip, name) else { return true };
    has_marker(&data, marker).unwrap_or(true)
}

fn has_marker(bytes: &[u8], marker: &str) -> Result<bool, nodalia_xml::Error> {
    let data = nodalia_xml::to_utf8(bytes);
    let mut events = package_options().events(&data);
    let mut in_root = false;
    while let Some(event) = events.next()? {
        if let Event::Start { name, .. } = event {
            if (marker == "any" && in_root) || (marker != "any" && name == marker) {
                return Ok(true);
            }
            in_root = true;
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use super::*;

    #[test]
    fn prefixed_markers_and_package_attributes() {
        let xml = br#"<v:root xmlns:v="urn:v"><v:shape id="A&amp;B"/></v:root>"#;
        assert!(has_marker(xml, "shape").unwrap());
        assert!(has_marker(xml, "any").unwrap());
        assert!(!has_marker(xml, "comment").unwrap());
        assert!(!has_marker(b"<root/>", "any").unwrap());
        let entries = xml_elements(xml).unwrap();
        assert_eq!(entries[1].0, "shape");
        assert_eq!(attr(&entries[1].1, "id"), Some("A&B"));
        assert!(xml_elements(b"<!DOCTYPE x><x/>").is_err());
    }

    #[test]
    fn native_package_reads_obey_exact_budgets() {
        let bytes = many_rels(2, 8192);
        let mut zip = open(&bytes, 16384).unwrap();
        let names = zip_names(&zip);
        assert_eq!(names.len(), 2);
        for name in &names {
            assert_eq!(read_zip_part_within(&mut zip, name).unwrap().len(), 8192);
        }
        assert_eq!(zip.budget().remaining(), 0);
        assert!(matches!(read_zip_part_within(&mut zip, &names[0]), Err(PartError::OverBudget)));
    }

    #[test]
    fn failed_deflate_reads_charge_the_declared_allowance() {
        let mut bytes = many_rels(1, 8192);
        // Change the checksum in the directory. Inflating the part still consumes work.
        let header = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        bytes[header + 16] ^= 1;
        let mut zip = open(&bytes, 8192).unwrap();
        let name = zip_names(&zip).pop().unwrap();
        assert!(matches!(read_zip_part_within(&mut zip, &name), Err(PartError::Unreadable)));
        assert_eq!(zip.budget().remaining(), 0);
    }

    #[test]
    fn a_marker_after_the_prefix_still_counts() {
        let mut writer = nodalia_zip::Writer::new();
        let padding = " ".repeat(12000);
        for (name, child) in [("present", "<comment/>"), ("absent", "<authors/>")] {
            let xml = format!("<comments>{padding}{child}</comments>");
            writer.add(name, xml.as_bytes(), nodalia_zip::Compression::Deflated).unwrap();
        }
        let bytes = writer.finish().unwrap();
        let mut zip = open(&bytes, RELATIONSHIP_BUDGET).unwrap();
        assert!(holds_something_uncached(&mut zip, "present", "comment"));
        assert!(!holds_something_uncached(&mut zip, "absent", "comment"));
        let mut tiny = open(&bytes, 32).unwrap();
        assert!(holds_something_uncached(&mut tiny, "absent", "comment"));
    }

    /// A package with `count` relationship parts of `size` bytes each, none of them describing an
    /// existing part.
    fn many_rels(count: usize, size: usize) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let head = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom" Target="https://example.com" TargetMode="External"/>"#;
        let tail = "</Relationships>";
        let filler = " ".repeat(size.saturating_sub(head.len() + tail.len()));
        for i in 0..count {
            z.start_file(format!("xl/_rels/part{i}.xml.rels"), opts).unwrap();
            z.write_all(head.as_bytes()).unwrap();
            z.write_all(filler.as_bytes()).unwrap();
            z.write_all(tail.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn relationship_parts_count_against_the_decompression_budget() {
        // Each part fits the per-part allowance, but together they need more than the budget.
        let bytes = many_rels(8, 64 * 1024);
        assert!(relationship_kinds_within(&bytes, 256 * 1024).is_err());
        let kinds = relationship_kinds_within(&bytes, 1024 * 1024).unwrap();
        assert_eq!(kinds.get("custom").map(String::as_str), Some("custom"));
    }
}
