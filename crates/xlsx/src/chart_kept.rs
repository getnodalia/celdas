//! Charts written back as the file had them. The model holds what Celdas shows of a chart; its part
//! holds more (text and shape properties, theme colours, line widths, point fills…). A save compares
//! the part Celdas would write for the chart as read with the one it would write now, and applies
//! only that difference to the file's part. Cached values follow the cells.

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::xml;

const NS_CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const NS_MAIN: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
/// Largest chart part kept, and the limits of its tree.
const MAX_PART: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_NODES: usize = 200_000;
/// Elements replaced whole when they change: merging their insides would mix two stylings.
const WHOLE: [&str; 5] = ["spPr", "txPr", "marker", "dLbls", "numFmt"];
/// Elements that point at parts a save does not carry.
const DROPPED: [&str; 2] = ["externalData", "userShapes"];

/// An element with its names and values as written (prefixes and escapes included).
#[derive(Clone, Debug, PartialEq)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    kids: Vec<Node>,
    text: String,
}

impl Node {
    fn local(&self) -> &str {
        self.name.rsplit(':').next().unwrap_or(&self.name)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    fn child(&self, local: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.local() == local)
    }

    fn val_of(&self, local: &str) -> Option<&str> {
        self.child(local).and_then(|c| c.attr("val"))
    }
}

/// The part in the form a save can write back, or `None` when it can't be: another namespace
/// spelling, a reference to a part that would not be saved, or a part too large.
pub fn prepare(bytes: &[u8]) -> Option<String> {
    if bytes.len() > MAX_PART {
        return None;
    }
    let data = xml::to_utf8(bytes);
    let text = std::str::from_utf8(&data).ok()?;
    let mut root = parse(text)?;
    if root.name != "c:chartSpace" || root.attr("xmlns:c") != Some(NS_CHART) || root.attr("xmlns:a") != Some(NS_MAIN) {
        return None;
    }
    let before = root.kids.len();
    // Print settings are kept unless they name a header picture.
    root.kids.retain(|k| !DROPPED.contains(&k.local()) && !(k.local() == "printSettings" && refers(k)));
    if refers(&root) {
        return None;
    }
    Some(if root.kids.len() == before { text.to_string() } else { write(&root) })
}

fn refers(n: &Node) -> bool {
    n.attrs.iter().any(|(k, _)| k.starts_with("r:")) || n.kids.iter().any(refers)
}

/// `theirs`, changed the way `ours` differs from `base`. `None` when the two can't be lined up
/// (the chart changed type, or the file's series don't match the ones read), and `ours` is written
/// as it is.
pub fn apply(theirs: &str, base: &str, ours: &str) -> Option<String> {
    let (t, b, o) = (parse(theirs)?, parse(base)?, parse(ours)?);
    let mut out = if b == o {
        t.clone()
    } else {
        if !lines_up(&t, &b, &o) {
            return None;
        }
        merge(&t, &b, &o)
    };
    let mut caches = HashMap::new();
    collect_caches(&o, &mut caches);
    refresh(&mut out, &caches);
    Some(if out == t { theirs.to_string() } else { write(&out) })
}

fn plot(root: &Node) -> Option<&Node> {
    root.child("chart")?.child("plotArea")
}

/// The chart groups and axes of a plot, sorted.
fn structure(root: &Node) -> Vec<&str> {
    let mut names: Vec<&str> =
        plot(root).map(|p| p.kids.iter().map(Node::local).filter(|n| n.ends_with("Chart") || n.ends_with("Ax")).collect()).unwrap_or_default();
    names.sort_unstable();
    names
}

fn series_keys(root: &Node) -> Vec<String> {
    let groups = plot(root).map(|p| p.kids.iter()).into_iter().flatten();
    groups.flat_map(|g| g.kids.iter().filter(|k| k.local() == "ser")).map(series_key).collect()
}

fn lines_up(t: &Node, b: &Node, o: &Node) -> bool {
    let known = series_keys(b);
    structure(t) == structure(b) && structure(b) == structure(o) && series_keys(t).iter().all(|k| known.contains(k))
}

/// A reference without what two writers spell differently.
fn plain_ref(f: &str) -> String {
    f.replace("&apos;", "").chars().filter(|c| !matches!(c, '$' | '\'')).collect::<String>().to_uppercase()
}

fn formula_of(n: &Node) -> Option<String> {
    n.kids.iter().find_map(|k| k.child("f")).map(|f| plain_ref(&f.text))
}

/// What tells a series from the others: the cells of its values, else of its name.
fn series_key(ser: &Node) -> String {
    let values = ser.child("val").or_else(|| ser.child("yVal")).and_then(formula_of);
    let name = || ser.child("tx").map(|tx| formula_of(tx).or_else(|| tx.child("strRef").and_then(|r| r.child("f")).map(|f| plain_ref(&f.text))));
    values.or_else(|| name().flatten()).or_else(|| ser.child("tx").and_then(|tx| tx.child("v")).map(|v| v.text.clone())).unwrap_or_default()
}

/// What a child is, among its siblings: its name, what sets it apart, and how many came before.
fn keys(n: &Node) -> Vec<(String, String, usize)> {
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    n.kids
        .iter()
        .map(|k| {
            let apart = match k.local() {
                "ser" => series_key(k),
                "dPt" | "legendEntry" => k.val_of("idx").unwrap_or_default().to_string(),
                "valAx" => k.val_of("axPos").unwrap_or_default().to_string(),
                _ => String::new(),
            };
            let count = seen.entry((k.local().to_string(), apart.clone())).or_insert(0);
            let key = (k.local().to_string(), apart, *count);
            *count += 1;
            key
        })
        .collect()
}

type Key = (String, String, usize);

fn by_key(n: &Node) -> HashMap<Key, &Node> {
    keys(n).into_iter().zip(&n.kids).collect()
}

fn merge(t: &Node, b: &Node, o: &Node) -> Node {
    if b == o {
        return t.clone();
    }
    if WHOLE.contains(&o.local()) {
        return o.clone();
    }
    if o.local() == "rich" {
        return retext(t, o);
    }
    let mut out = Node { name: t.name.clone(), attrs: t.attrs.clone(), kids: Vec::new(), text: t.text.clone() };
    for (k, _) in o.attrs.iter().chain(&b.attrs) {
        if b.attr(k) != o.attr(k) {
            out.attrs.retain(|(n, _)| n != k);
            if let Some(v) = o.attr(k) {
                out.attrs.push((k.clone(), v.to_string()));
            }
        }
    }
    if b.text != o.text {
        out.text.clone_from(&o.text);
    }
    out.kids = merge_kids(t, b, o);
    out
}

fn merge_kids(t: &Node, b: &Node, o: &Node) -> Vec<Node> {
    let (bk, ok) = (by_key(b), by_key(o));
    let mut kept: Vec<(Key, Node)> = Vec::new();
    for (child, key) in t.kids.iter().zip(keys(t)) {
        let merged = match (bk.get(&key), ok.get(&key)) {
            (Some(bc), Some(oc)) => Some(merge(child, bc, oc)),
            (Some(_), None) => None,
            (None, Some(oc)) => Some((*oc).clone()),
            (None, None) => Some(child.clone()),
        };
        if let Some(m) = merged {
            kept.push((key, m));
        }
    }
    // What `ours` adds, or changes from a value the file left unsaid, goes after what precedes it
    // in `ours`.
    let place: HashMap<&Key, usize> = kept.iter().enumerate().map(|(i, (k, _))| (k, i + 1)).collect();
    let mut added: Vec<Vec<Node>> = vec![Vec::new(); kept.len() + 1];
    let mut at = 0;
    for (child, key) in o.kids.iter().zip(keys(o)) {
        if let Some(&next) = place.get(&key) {
            at = next;
        } else if bk.get(&key) != Some(&child)
            && let Some(slot) = added.get_mut(at)
        {
            slot.push(child.clone());
        }
    }
    let mut added = added.into_iter();
    let mut out: Vec<Node> = added.next().unwrap_or_default();
    for ((_, node), after) in kept.into_iter().zip(added) {
        out.push(node);
        out.extend(after);
    }
    out
}

/// New rich text with the old one's box and character properties.
fn retext(t: &Node, o: &Node) -> Node {
    let first = t.child("p");
    let paragraph = first.and_then(|p| p.child("pPr"));
    let run = first.and_then(|p| p.child("r")).and_then(|r| r.child("rPr"));
    let mut out = o.clone();
    for k in &mut out.kids {
        match k.local() {
            "bodyPr" | "lstStyle" => {
                if let Some(old) = t.child(k.local()) {
                    k.clone_from(old);
                }
            }
            "p" => {
                for part in &mut k.kids {
                    match part.local() {
                        "pPr" => {
                            if let Some(old) = paragraph {
                                part.clone_from(old);
                            }
                        }
                        "r" => {
                            if let Some(old) = run {
                                part.kids.retain(|c| c.local() != "rPr");
                                part.kids.insert(0, old.clone());
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn collect_caches<'a>(n: &'a Node, out: &mut HashMap<String, &'a Node>) {
    if n.local().ends_with("Ref")
        && let Some(f) = n.child("f")
    {
        out.entry(plain_ref(&f.text)).or_insert(n);
    }
    for k in &n.kids {
        collect_caches(k, out);
    }
}

/// The points of a reference's cache, numbers compared by value.
fn points(r: &Node) -> Vec<(String, String)> {
    let cache = r.kids.iter().find(|k| k.local().ends_with("Cache"));
    let pts = cache.into_iter().flat_map(|c| c.kids.iter().filter(|p| p.local() == "pt"));
    pts.map(|p| {
        let v = p.child("v").map(|v| v.text.trim()).unwrap_or_default();
        let v = v.parse::<f64>().map_or_else(|_| v.to_string(), |x| x.to_string());
        (p.attr("idx").unwrap_or_default().to_string(), v)
    })
    .collect()
}

/// Puts the current cell values in the caches that no longer hold them.
fn refresh(n: &mut Node, ours: &HashMap<String, &Node>) {
    if n.local().ends_with("Ref")
        && let Some(f) = n.child("f")
        && let Some(new) = ours.get(&plain_ref(&f.text))
    {
        let now = points(new);
        // A link into another workbook keeps its cache: there are no cells to read.
        if points(n) != now && !(now.is_empty() && f.text.contains('[')) {
            let format = n.kids.iter().find_map(|k| k.child("formatCode")).cloned();
            let written = f.clone();
            let mut new = (*new).clone();
            new.attrs.clone_from(&n.attrs);
            for k in &mut new.kids {
                if k.local() == "f" {
                    k.clone_from(&written);
                } else if let Some(format) = &format {
                    for c in k.kids.iter_mut().filter(|c| c.local() == "formatCode") {
                        c.clone_from(format);
                    }
                }
            }
            *n = new;
        }
        return;
    }
    for k in &mut n.kids {
        refresh(k, ours);
    }
}

fn start(e: &BytesStart<'_>) -> Option<Node> {
    let mut attrs = Vec::new();
    for a in e.attributes().with_checks(false) {
        let a = a.ok()?;
        let key = std::str::from_utf8(a.key.as_ref()).ok()?.to_string();
        let value = std::str::from_utf8(&a.value).ok()?.replace('"', "&quot;");
        attrs.push((key, value));
    }
    Some(Node { name: std::str::from_utf8(e.name().as_ref()).ok()?.to_string(), attrs, kids: Vec::new(), text: String::new() })
}

fn parse(text: &str) -> Option<Node> {
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Node> = Vec::new();
    let mut nodes = 0usize;
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                nodes += 1;
                if stack.len() >= MAX_DEPTH || nodes > MAX_NODES {
                    return None;
                }
                stack.push(start(&e)?);
            }
            Event::Empty(e) => {
                nodes += 1;
                if nodes > MAX_NODES {
                    return None;
                }
                stack.last_mut()?.kids.push(start(&e)?);
            }
            Event::End(_) => {
                let mut done = stack.pop()?;
                if !done.kids.is_empty() {
                    done.text.clear();
                }
                match stack.last_mut() {
                    Some(parent) => parent.kids.push(done),
                    None => return Some(done),
                }
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(std::str::from_utf8(&t).ok()?);
                }
            }
            Event::GeneralRef(r) => {
                let top = stack.last_mut()?;
                top.text.push('&');
                top.text.push_str(std::str::from_utf8(&r).ok()?);
                top.text.push(';');
            }
            Event::CData(c) => {
                let top = stack.last_mut()?;
                top.text.push_str("<![CDATA[");
                top.text.push_str(std::str::from_utf8(&c).ok()?);
                top.text.push_str("]]>");
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn write(root: &Node) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
    element(root, &mut out);
    out
}

fn element(n: &Node, out: &mut String) {
    out.push('<');
    out.push_str(&n.name);
    for (k, v) in &n.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(v);
        out.push('"');
    }
    if n.kids.is_empty() && n.text.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    out.push_str(&n.text);
    for k in &n.kids {
        element(k, out);
    }
    out.push_str("</");
    out.push_str(&n.name);
    out.push('>');
}
