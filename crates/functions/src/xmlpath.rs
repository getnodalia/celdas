//! FILTERXML: a small, bounded XPath subset over a parsed XML text. Everything is local; nothing
//! is fetched. Supported: `/a/b`, `//b`, `*`, `.`/`..`-free steps, `@attr`, `text()`, and the
//! predicates `[n]`, `[last()]`, `[@a]`, `[@a='v']` and `[name='v']`.

use celdas_core::CellError;
use quick_xml::XmlVersion;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 256;

struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<usize>,
    text: String,
}

fn parse(xml: &str) -> Result<Vec<Node>, CellError> {
    let mut reader = Reader::from_str(xml);
    let mut nodes = vec![Node { name: String::new(), attrs: vec![], children: vec![], text: String::new() }];
    let mut stack = vec![0usize];
    let new_node = |nodes: &mut Vec<Node>, stack: &[usize], e: &quick_xml::events::BytesStart| -> Result<usize, CellError> {
        if nodes.len() >= MAX_NODES {
            return Err(CellError::Value);
        }
        let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
        let mut attrs = Vec::new();
        for a in e.attributes().with_checks(false).flatten() {
            let key = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
            let value = a.normalized_value(XmlVersion::Explicit1_0).map_err(|_| CellError::Value)?.into_owned();
            attrs.push((key, value));
        }
        let id = nodes.len();
        nodes.push(Node { name, attrs, children: vec![], text: String::new() });
        let parent = *stack.last().ok_or(CellError::Value)?;
        nodes[parent].children.push(id);
        Ok(id)
    };
    loop {
        match reader.read_event().map_err(|_| CellError::Value)? {
            Event::Start(e) => {
                let id = new_node(&mut nodes, &stack, &e)?;
                if stack.len() >= MAX_DEPTH {
                    return Err(CellError::Value);
                }
                stack.push(id);
            }
            Event::Empty(e) => {
                new_node(&mut nodes, &stack, &e)?;
            }
            Event::End(_) => {
                if stack.len() <= 1 {
                    return Err(CellError::Value);
                }
                stack.pop();
            }
            Event::Text(t) => {
                let s = t.xml_content(XmlVersion::Explicit1_0).map_err(|_| CellError::Value)?;
                append(&mut nodes, &stack, &s);
            }
            Event::CData(t) => {
                let s = t.decode().map_err(|_| CellError::Value)?;
                append(&mut nodes, &stack, &s);
            }
            Event::GeneralRef(r) => {
                let ch = match r.resolve_char_ref().map_err(|_| CellError::Value)? {
                    Some(c) => c,
                    None => match &*r {
                        b"amp" => '&',
                        b"lt" => '<',
                        b"gt" => '>',
                        b"apos" => '\'',
                        b"quot" => '"',
                        _ => return Err(CellError::Value),
                    },
                };
                append(&mut nodes, &stack, ch.encode_utf8(&mut [0; 4]));
            }
            Event::DocType(_) => return Err(CellError::Value),
            Event::Eof => break,
            _ => {}
        }
    }
    if stack.len() != 1 || nodes[0].children.is_empty() {
        return Err(CellError::Value);
    }
    Ok(nodes)
}

fn append(nodes: &mut [Node], stack: &[usize], s: &str) {
    if let Some(&top) = stack.last() {
        nodes[top].text.push_str(s);
    }
}

/// The string value of an element: its own text plus its descendants', in document order.
fn string_value(nodes: &[Node], id: usize, out: &mut String, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    out.push_str(&nodes[id].text);
    for &c in &nodes[id].children {
        string_value(nodes, c, out, depth + 1);
    }
}

#[derive(Debug)]
enum Pred {
    Index(usize),
    Last,
    HasAttr(String),
    AttrEq(String, String),
    ChildEq(String, String),
}

#[derive(Debug)]
struct Step {
    descend: bool,
    name: String,
    preds: Vec<Pred>,
}

fn parse_path(path: &str) -> Result<(Vec<Step>, Option<String>, bool), CellError> {
    let p = path.trim();
    if !p.starts_with('/') {
        return Err(CellError::Value);
    }
    let mut steps = Vec::new();
    let mut attr = None;
    let mut text_fn = false;
    let chars: Vec<char> = p.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let mut descend = false;
        if chars.get(i) != Some(&'/') {
            return Err(CellError::Value);
        }
        i += 1;
        if chars.get(i) == Some(&'/') {
            descend = true;
            i += 1;
        }
        let start = i;
        let mut depth = 0;
        let mut quote: Option<char> = None;
        while let Some(&c) = chars.get(i) {
            match (quote, c) {
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, '\'' | '"') => quote = Some(c),
                (None, '[') => depth += 1,
                (None, ']') => depth -= 1,
                (None, '/') if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let seg: String = chars[start..i].iter().collect();
        if seg.is_empty() {
            return Err(CellError::Value);
        }
        if i < chars.len() && (seg.starts_with('@') || seg == "text()") {
            return Err(CellError::Value);
        }
        if let Some(a) = seg.strip_prefix('@') {
            attr = Some(a.to_string());
            break;
        }
        if seg == "text()" {
            text_fn = true;
            break;
        }
        let (name, rest) = match seg.find('[') {
            Some(k) => (seg[..k].to_string(), &seg[k..]),
            None => (seg.clone(), ""),
        };
        if name.is_empty() {
            return Err(CellError::Value);
        }
        steps.push(Step { descend, name, preds: parse_preds(rest)? });
    }
    if steps.is_empty() {
        return Err(CellError::Value);
    }
    Ok((steps, attr, text_fn))
}

fn parse_preds(mut s: &str) -> Result<Vec<Pred>, CellError> {
    let mut out = Vec::new();
    while !s.is_empty() {
        let body = s.strip_prefix('[').ok_or(CellError::Value)?;
        let end = body.find(']').ok_or(CellError::Value)?;
        let inner = body[..end].trim();
        s = &body[end + 1..];
        out.push(if inner == "last()" {
            Pred::Last
        } else if let Ok(n) = inner.parse::<usize>() {
            Pred::Index(n)
        } else if let Some((l, r)) = inner.split_once('=') {
            let v = r.trim();
            let v = v
                .strip_prefix('\'')
                .and_then(|x| x.strip_suffix('\''))
                .or_else(|| v.strip_prefix('"').and_then(|x| x.strip_suffix('"')))
                .ok_or(CellError::Value)?;
            match l.trim().strip_prefix('@') {
                Some(a) => Pred::AttrEq(a.to_string(), v.to_string()),
                None => Pred::ChildEq(l.trim().to_string(), v.to_string()),
            }
        } else if let Some(a) = inner.strip_prefix('@') {
            Pred::HasAttr(a.to_string())
        } else {
            return Err(CellError::Value);
        });
    }
    Ok(out)
}

fn name_matches(step: &str, node: &str) -> bool {
    step == "*" || step == node
}

fn collect_descendants(nodes: &[Node], id: usize, out: &mut Vec<usize>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for &c in &nodes[id].children {
        out.push(c);
        collect_descendants(nodes, c, out, depth + 1);
    }
}

fn keep(nodes: &[Node], cands: Vec<usize>, preds: &[Pred]) -> Vec<usize> {
    let mut cur = cands;
    for p in preds {
        cur = match p {
            Pred::Index(n) => n.checked_sub(1).and_then(|k| cur.get(k)).copied().into_iter().collect(),
            Pred::Last => cur.last().copied().into_iter().collect(),
            Pred::HasAttr(a) => cur.into_iter().filter(|&c| nodes[c].attrs.iter().any(|(k, _)| k == a)).collect(),
            Pred::AttrEq(a, v) => cur.into_iter().filter(|&c| nodes[c].attrs.iter().any(|(k, x)| k == a && x == v)).collect(),
            Pred::ChildEq(n, v) => cur
                .into_iter()
                .filter(|&c| {
                    nodes[c].children.iter().any(|&k| {
                        nodes[k].name == *n && {
                            let mut s = String::new();
                            string_value(nodes, k, &mut s, 0);
                            s == *v
                        }
                    })
                })
                .collect(),
        };
    }
    cur
}

/// Evaluates `path` over `xml` and returns the matching values in document order, or `#VALUE!`
/// for malformed XML, an unsupported path or no match (as Excel does).
pub(crate) fn filter_xml(xml: &str, path: &str) -> Result<Vec<String>, CellError> {
    let nodes = parse(xml)?;
    let (steps, attr, text_fn) = parse_path(path)?;
    let mut current = vec![0usize];
    for step in &steps {
        let mut next = Vec::new();
        for &ctx in &current {
            let mut pool = Vec::new();
            if step.descend {
                collect_descendants(&nodes, ctx, &mut pool, 0);
            } else {
                pool.extend(nodes[ctx].children.iter().copied());
            }
            let cands: Vec<usize> = pool.into_iter().filter(|&c| name_matches(&step.name, &nodes[c].name)).collect();
            next.extend(keep(&nodes, cands, &step.preds));
        }
        current = next;
    }
    let mut out = Vec::new();
    for id in current {
        if let Some(a) = &attr {
            if let Some((_, v)) = nodes[id].attrs.iter().find(|(k, _)| k == a) {
                out.push(v.clone());
            }
        } else if text_fn {
            out.push(nodes[id].text.clone());
        } else {
            let mut s = String::new();
            string_value(&nodes, id, &mut s, 0);
            out.push(s);
        }
    }
    if out.is_empty() { Err(CellError::Value) } else { Ok(out) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const X: &str = "<r><i id='1'><n>a</n></i><i id='2'><n>b&amp;c</n></i><k v='z'/></r>";

    #[test]
    fn selects_by_path_index_and_attribute() {
        assert_eq!(filter_xml(X, "//n").unwrap(), ["a", "b&c"]);
        assert_eq!(filter_xml(X, "/r/i[2]/n").unwrap(), ["b&c"]);
        assert_eq!(filter_xml(X, "/r/i[last()]/@id").unwrap(), ["2"]);
        assert_eq!(filter_xml(X, "/r/i[@id='1']/n").unwrap(), ["a"]);
        assert_eq!(filter_xml(X, "/r/i[n='b&c']/@id").unwrap(), ["2"]);
        assert_eq!(filter_xml(X, "//k/@v").unwrap(), ["z"]);
        assert_eq!(filter_xml(X, "/r/i[1]/n/text()").unwrap(), ["a"]);
    }

    #[test]
    fn bad_input_is_a_value_error() {
        for (x, p) in [("<a>", "//a"), ("", "//a"), (X, "//zzz"), (X, "r"), (X, "//"), (X, "/r/i[0]"), (X, "/r/i[x"), ("<!DOCTYPE a><a/>", "/a")] {
            assert_eq!(filter_xml(x, p), Err(CellError::Value), "{x} {p}");
        }
    }

    #[test]
    fn deep_and_huge_documents_are_refused() {
        let deep = "<a>".repeat(MAX_DEPTH + 10) + &"</a>".repeat(MAX_DEPTH + 10);
        assert_eq!(filter_xml(&deep, "//a"), Err(CellError::Value));
    }
}
