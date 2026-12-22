// SPDX-License-Identifier: MIT OR Apache-2.0
//! The regular expressions of `VBScript.RegExp`: a backtracking matcher with the syntax that
//! object documents, back-references and lookahead included, which an automaton can't run.
//!
//! A pattern is parsed to a tree and compiled to a small program. Matching keeps its own stack, so
//! a long text can't overflow the thread's, and counts its steps, so a pattern that would
//! backtrack for ever stops with an error.

/// Deepest nesting of groups in a pattern.
const MAX_DEPTH: usize = 200;
/// Longest program a pattern may compile to (`(a{1000}){1000}` would be a million).
const MAX_PROGRAM: usize = 100_000;
/// Steps one search may take.
const MAX_STEPS: u64 = 100_000_000;
/// Most entries on the backtracking stack.
const MAX_STACK: usize = 8_000_000;
/// A capture that has not matched.
const UNSET: usize = usize::MAX;

/// Why a pattern can't be used: the error number VBScript gives and its message.
#[derive(Clone, Debug, PartialEq)]
pub struct PatternError(pub i32, pub &'static str);

const SYNTAX: PatternError = PatternError(5017, "Syntax error in regular expression");
const QUANTIFIER: PatternError = PatternError(5018, "Unexpected quantifier");
const BRACKET: PatternError = PatternError(5019, "Expected ']' in regular expression");
const PAREN: PatternError = PatternError(5020, "Expected ')' in regular expression");
const RANGE: PatternError = PatternError(5021, "Invalid range in character set");
const TOO_BIG: PatternError = PatternError(5017, "The regular expression is too large");
const TOO_LONG: PatternError = PatternError(5017, "The regular expression takes too long on this text");

type Result<T> = std::result::Result<T, PatternError>;

#[derive(Clone, Copy, Debug, Default)]
pub struct Flags {
    pub ignore_case: bool,
    pub multiline: bool,
}

/// One part of a character set.
#[derive(Clone, Copy, Debug)]
enum Item {
    Range(char, char),
    /// `\d`, `\w` or `\s`, or its opposite.
    Class(char, bool),
}

impl Item {
    fn has(self, c: char) -> bool {
        match self {
            Item::Range(a, b) => a <= c && c <= b,
            Item::Class(k, on) => {
                let is = match k {
                    'd' => c.is_ascii_digit(),
                    'w' => is_word(c),
                    _ => matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{a0}' | '\u{feff}'),
                };
                is == on
            }
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[derive(Debug)]
enum Node {
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Char(char),
    Any,
    Set(Vec<Item>, bool),
    Start,
    End,
    Word(bool),
    Back(usize),
    Group(Box<Node>, Option<usize>),
    Look(Box<Node>, bool),
    Repeat { node: Box<Node>, min: u32, max: Option<u32>, greedy: bool },
}

impl Node {
    /// Whether the node can match without using a character.
    fn can_be_empty(&self) -> bool {
        match self {
            Node::Char(_) | Node::Any | Node::Set(..) => false,
            Node::Cat(v) => v.iter().all(Node::can_be_empty),
            Node::Alt(v) => v.iter().any(Node::can_be_empty),
            Node::Group(n, _) => n.can_be_empty(),
            Node::Repeat { node, min, .. } => *min == 0 || node.can_be_empty(),
            Node::Start | Node::End | Node::Word(_) | Node::Back(_) | Node::Look(..) => true,
        }
    }
}

struct Parser {
    p: Vec<char>,
    i: usize,
    groups: usize,
    /// Groups the whole pattern has, to tell a back-reference from an octal escape.
    total: usize,
}

/// The capturing groups in a pattern: the `(` that open one.
fn count_groups(p: &[char]) -> usize {
    let (mut n, mut i, mut set) = (0, 0, false);
    while let Some(c) = p.get(i) {
        match c {
            '\\' => i += 1,
            '[' => set = true,
            ']' => set = false,
            '(' if !set && p.get(i + 1) != Some(&'?') => n += 1,
            _ => {}
        }
        i += 1;
    }
    n
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.p.get(self.i).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        let yes = self.peek() == Some(c);
        self.i += usize::from(yes);
        yes
    }

    fn alternatives(&mut self, depth: usize) -> Result<Node> {
        if depth > MAX_DEPTH {
            return Err(TOO_BIG);
        }
        let mut all = vec![self.sequence(depth)?];
        while self.eat('|') {
            all.push(self.sequence(depth)?);
        }
        Ok(if all.len() == 1 { all.pop().unwrap_or(Node::Cat(Vec::new())) } else { Node::Alt(all) })
    }

    fn sequence(&mut self, depth: usize) -> Result<Node> {
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            if matches!(c, '|' | ')') {
                break;
            }
            let node = self.atom(depth)?;
            out.push(self.quantified(node)?);
        }
        Ok(Node::Cat(out))
    }

    fn atom(&mut self, depth: usize) -> Result<Node> {
        let c = self.peek().ok_or(SYNTAX)?;
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '*' | '+' | '?' => return Err(QUANTIFIER),
            '[' => self.set()?,
            '(' => {
                let node = if self.eat('?') {
                    let kind = self.peek();
                    self.i += 1;
                    let inner = Box::new(match kind {
                        Some(':' | '=' | '!') => self.alternatives(depth + 1)?,
                        _ => return Err(SYNTAX),
                    });
                    match kind {
                        Some(':') => Node::Group(inner, None),
                        k => Node::Look(inner, k == Some('!')),
                    }
                } else {
                    self.groups += 1;
                    let n = self.groups;
                    Node::Group(Box::new(self.alternatives(depth + 1)?), Some(n))
                };
                if !self.eat(')') {
                    return Err(PAREN);
                }
                node
            }
            '\\' => self.escape()?,
            other => Node::Char(other),
        })
    }

    /// `*`, `+`, `?` or `{n,m}` after an atom, with the `?` that makes it lazy.
    fn quantified(&mut self, node: Node) -> Result<Node> {
        let (min, max) = match self.peek() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => match self.braces() {
                Some((min, max, next)) => {
                    if max.is_some_and(|m| m < min) {
                        return Err(SYNTAX);
                    }
                    self.i = next - 1;
                    (min, max)
                }
                // Not a count: the brace is a character like any other.
                None => return Ok(node),
            },
            _ => return Ok(node),
        };
        self.i += 1;
        let greedy = !self.eat('?');
        if matches!(self.peek(), Some('*' | '+' | '?')) || (self.peek() == Some('{') && self.braces().is_some()) {
            return Err(QUANTIFIER);
        }
        Ok(Node::Repeat { node: Box::new(node), min, max, greedy })
    }

    /// The count at `{`: its bounds and where the text goes on after `}`.
    fn braces(&self) -> Option<(u32, Option<u32>, usize)> {
        let close = self.p.iter().skip(self.i).position(|c| *c == '}')? + self.i;
        let body: String = self.p.get(self.i + 1..close)?.iter().collect();
        let number = |s: &str| (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().unwrap_or(u32::MAX));
        let (min, max) = match body.split_once(',') {
            None => (number(&body)?, Some(number(&body)?)),
            Some((a, "")) => (number(a)?, None),
            Some((a, b)) => (number(a)?, Some(number(b)?)),
        };
        Some((min, max, close + 1))
    }

    fn escape(&mut self) -> Result<Node> {
        let c = self.peek().ok_or(SYNTAX)?;
        match c {
            'b' | 'B' => {
                self.i += 1;
                Ok(Node::Word(c == 'b'))
            }
            '1'..='9' => {
                // As many digits as still name a group of the pattern.
                let (mut n, mut used) = (0usize, 0);
                while let Some(d) = self.p.get(self.i + used).and_then(|c| c.to_digit(10)) {
                    let next = n.saturating_mul(10).saturating_add(d as usize);
                    if next > self.total {
                        break;
                    }
                    (n, used) = (next, used + 1);
                }
                if used > 0 {
                    self.i += used;
                    return Ok(Node::Back(n));
                }
                Ok(item_node(self.escaped_item()?))
            }
            _ => Ok(item_node(self.escaped_item()?)),
        }
    }

    /// The character or class after a backslash.
    fn escaped_item(&mut self) -> Result<Item> {
        let c = self.peek().ok_or(SYNTAX)?;
        self.i += 1;
        let one = |c: char| Item::Range(c, c);
        Ok(match c {
            'd' | 'w' | 's' => Item::Class(c, true),
            'D' | 'W' | 'S' => Item::Class(c.to_ascii_lowercase(), false),
            'n' => one('\n'),
            'r' => one('\r'),
            't' => one('\t'),
            'v' => one('\u{b}'),
            'f' => one('\u{c}'),
            'c' => match self.peek().filter(char::is_ascii_alphabetic) {
                Some(l) => {
                    self.i += 1;
                    one(char::from(l as u8 & 31))
                }
                None => one('c'),
            },
            'x' => self.hex(2).map_or(one('x'), one),
            'u' => self.hex(4).map_or(one('u'), one),
            '0'..='7' => {
                let mut n = c.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    match self.peek().and_then(|c| c.to_digit(8)) {
                        Some(d) if n * 8 + d < 256 => n = n * 8 + d,
                        _ => break,
                    }
                    self.i += 1;
                }
                one(char::from_u32(n).unwrap_or('\0'))
            }
            other => one(other),
        })
    }

    fn hex(&mut self, digits: usize) -> Option<char> {
        let text: String = self.p.get(self.i..self.i + digits)?.iter().collect();
        if !text.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let c = u32::from_str_radix(&text, 16).ok().and_then(char::from_u32)?;
        self.i += digits;
        Some(c)
    }

    fn set(&mut self) -> Result<Node> {
        let negated = self.eat('^');
        let mut items = Vec::new();
        loop {
            let first = match self.peek().ok_or(BRACKET)? {
                ']' => {
                    self.i += 1;
                    return Ok(Node::Set(items, negated));
                }
                _ => self.set_item()?,
            };
            // `a-z`; a dash next to a class or to the end of the set is a dash.
            if self.peek() == Some('-') && self.p.get(self.i + 1).is_some_and(|c| *c != ']') {
                self.i += 1;
                let second = self.set_item()?;
                match (first, second) {
                    (Item::Range(a, _), Item::Range(b, _)) if a <= b => items.push(Item::Range(a, b)),
                    (Item::Range(..), Item::Range(..)) => return Err(RANGE),
                    _ => items.extend([first, Item::Range('-', '-'), second]),
                }
            } else {
                items.push(first);
            }
        }
    }

    fn set_item(&mut self) -> Result<Item> {
        let c = self.peek().ok_or(BRACKET)?;
        self.i += 1;
        if c != '\\' {
            return Ok(Item::Range(c, c));
        }
        // In a set `\b` is a backspace.
        if self.eat('b') {
            return Ok(Item::Range('\u{8}', '\u{8}'));
        }
        self.escaped_item().map_err(|_| BRACKET)
    }
}

fn item_node(i: Item) -> Node {
    match i {
        Item::Range(a, _) => Node::Char(a),
        class => Node::Set(vec![class], false),
    }
}

#[derive(Debug)]
enum Inst {
    Char(char),
    Any,
    Set(Vec<Item>, bool),
    Start,
    End,
    Word(bool),
    Back(usize),
    /// Stores the position in a slot: a capture's edge or where a loop's turn began.
    Save(usize),
    /// Goes on only when the loop's turn used some text, so an empty turn ends the loop.
    Progress(usize),
    /// Tries the first address, then the second.
    Split(usize, usize),
    Jump(usize),
    /// Runs what follows, up to its `Match`, without moving; goes on at the address.
    Look(bool, usize),
    Match,
}

/// A compiled pattern.
#[derive(Debug)]
pub struct Regex {
    code: Vec<Inst>,
    /// Slots the program saves to: two per group (the whole match is group 0), then the loops'.
    slots: usize,
    groups: usize,
    flags: Flags,
}

/// Where the groups of a match are, in characters; group 0 is the whole match.
pub type Groups = Vec<Option<(usize, usize)>>;

struct Compiler {
    code: Vec<Inst>,
    slots: usize,
}

impl Compiler {
    fn push(&mut self, i: Inst) -> Result<usize> {
        if self.code.len() >= MAX_PROGRAM {
            return Err(TOO_BIG);
        }
        self.code.push(i);
        Ok(self.code.len() - 1)
    }

    fn patch(&mut self, at: usize, i: Inst) {
        if let Some(slot) = self.code.get_mut(at) {
            *slot = i;
        }
    }

    /// The branch into a loop or an optional part: its body first when greedy.
    fn split(body: usize, out: usize, greedy: bool) -> Inst {
        if greedy { Inst::Split(body, out) } else { Inst::Split(out, body) }
    }

    fn node(&mut self, n: &Node) -> Result<()> {
        match n {
            Node::Cat(v) => return v.iter().try_for_each(|n| self.node(n)),
            Node::Alt(v) => {
                let mut ends = Vec::new();
                for (i, n) in v.iter().enumerate() {
                    if i + 1 == v.len() {
                        self.node(n)?;
                        break;
                    }
                    let split = self.push(Inst::Jump(0))?;
                    self.node(n)?;
                    ends.push(self.push(Inst::Jump(0))?);
                    let next = self.code.len();
                    self.patch(split, Inst::Split(split + 1, next));
                }
                let end = self.code.len();
                ends.into_iter().for_each(|e| self.patch(e, Inst::Jump(end)));
            }
            Node::Group(n, None) => self.node(n)?,
            Node::Group(n, Some(g)) => {
                self.push(Inst::Save(g * 2))?;
                self.node(n)?;
                self.push(Inst::Save(g * 2 + 1))?;
            }
            Node::Look(n, negative) => {
                let at = self.push(Inst::Match)?;
                self.node(n)?;
                self.push(Inst::Match)?;
                let next = self.code.len();
                self.patch(at, Inst::Look(*negative, next));
            }
            Node::Repeat { node, min, max, greedy } => {
                for _ in 0..*min {
                    let before = self.code.len();
                    self.node(node)?;
                    if self.code.len() == before {
                        break; // An empty body: once is as good as a billion times.
                    }
                }
                match max {
                    None => {
                        let split = self.push(Inst::Jump(0))?;
                        let guard = node.can_be_empty().then(|| {
                            self.slots += 1;
                            self.slots - 1
                        });
                        if let Some(slot) = guard {
                            self.push(Inst::Save(slot))?;
                        }
                        self.node(node)?;
                        if let Some(slot) = guard {
                            self.push(Inst::Progress(slot))?;
                        }
                        self.push(Inst::Jump(split))?;
                        let out = self.code.len();
                        self.patch(split, Self::split(split + 1, out, *greedy));
                    }
                    Some(max) => {
                        let mut splits = Vec::new();
                        for _ in *min..*max {
                            splits.push(self.push(Inst::Jump(0))?);
                            self.node(node)?;
                        }
                        let out = self.code.len();
                        splits.into_iter().for_each(|s| self.patch(s, Self::split(s + 1, out, *greedy)));
                    }
                }
            }
            Node::Char(c) => self.push(Inst::Char(*c)).map(|_| ())?,
            Node::Any => self.push(Inst::Any).map(|_| ())?,
            Node::Set(items, neg) => self.push(Inst::Set(items.clone(), *neg)).map(|_| ())?,
            Node::Start => self.push(Inst::Start).map(|_| ())?,
            Node::End => self.push(Inst::End).map(|_| ())?,
            Node::Word(on) => self.push(Inst::Word(*on)).map(|_| ())?,
            Node::Back(n) => self.push(Inst::Back(*n)).map(|_| ())?,
        }
        Ok(())
    }
}

/// What to go back to when a path fails.
enum Undo {
    Branch(usize, usize),
    Slot(usize, usize),
}

/// The one-character lower case of `c`, for comparing without case.
fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

fn unfold(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

impl Regex {
    pub fn new(pattern: &str, flags: Flags) -> Result<Regex> {
        let p: Vec<char> = pattern.chars().collect();
        let total = count_groups(&p);
        let mut parser = Parser { p, i: 0, groups: 0, total };
        let tree = parser.alternatives(0)?;
        if parser.peek().is_some() {
            return Err(SYNTAX); // A `)` nothing opened.
        }
        let mut c = Compiler { code: Vec::new(), slots: (parser.groups + 1) * 2 };
        c.node(&tree)?;
        c.push(Inst::Match)?;
        Ok(Regex { code: c.code, slots: c.slots, groups: parser.groups, flags })
    }

    /// The first match that starts at `from` or later.
    pub fn find(&self, text: &[char], from: usize) -> Result<Option<Groups>> {
        let mut steps = 0;
        let mut slots = vec![UNSET; self.slots];
        for start in from..=text.len() {
            slots.fill(UNSET);
            if let Some(end) = self.run(text, 0, start, &mut slots, &mut steps)? {
                let mut groups: Groups = vec![Some((start, end))];
                groups.extend(slots.chunks(2).skip(1).take(self.groups).map(|g| match g {
                    [a, b] if *a != UNSET && *b != UNSET && a <= b => Some((*a, *b)),
                    _ => None,
                }));
                return Ok(Some(groups));
            }
        }
        Ok(None)
    }

    fn same(&self, a: char, b: char) -> bool {
        a == b || (self.flags.ignore_case && fold(a) == fold(b))
    }

    fn in_set(&self, items: &[Item], c: char) -> bool {
        let has = |c| items.iter().any(|i| i.has(c));
        has(c) || (self.flags.ignore_case && (has(fold(c)) || has(unfold(c))))
    }

    /// Runs the program from `pc` with the text at `at`: where the match ends, or `None`.
    fn run(&self, text: &[char], mut pc: usize, mut at: usize, slots: &mut Vec<usize>, steps: &mut u64) -> Result<Option<usize>> {
        let mut undo: Vec<Undo> = Vec::new();
        let set = |slots: &mut Vec<usize>, undo: &mut Vec<Undo>, slot: usize, v: usize| {
            if let Some(s) = slots.get_mut(slot) {
                undo.push(Undo::Slot(slot, *s));
                *s = v;
            }
        };
        loop {
            *steps += 1;
            if *steps > MAX_STEPS || undo.len() > MAX_STACK {
                return Err(TOO_LONG);
            }
            let here = text.get(at).copied();
            let before = at.checked_sub(1).and_then(|i| text.get(i)).copied();
            let line = |c: Option<char>| self.flags.multiline && matches!(c, Some('\n' | '\r'));
            let ok = match self.code.get(pc) {
                None | Some(Inst::Match) => return Ok(Some(at)),
                Some(Inst::Char(c)) => {
                    let ok = here.is_some_and(|h| self.same(h, *c));
                    at += usize::from(ok);
                    ok
                }
                Some(Inst::Any) => {
                    let ok = here.is_some_and(|h| h != '\n');
                    at += usize::from(ok);
                    ok
                }
                Some(Inst::Set(items, negated)) => {
                    let ok = here.is_some_and(|h| self.in_set(items, h) != *negated);
                    at += usize::from(ok);
                    ok
                }
                Some(Inst::Start) => at == 0 || line(before),
                Some(Inst::End) => at == text.len() || line(here),
                Some(Inst::Word(on)) => (before.is_some_and(is_word) != here.is_some_and(is_word)) == *on,
                Some(Inst::Back(g)) => match (slots.get(g * 2), slots.get(g * 2 + 1)) {
                    (Some(&a), Some(&b)) if a != UNSET && b != UNSET && a <= b => {
                        let len = b - a;
                        let ok = match (text.get(a..b), text.get(at..at + len)) {
                            (Some(x), Some(y)) => x.iter().zip(y).all(|(x, y)| self.same(*x, *y)),
                            _ => false,
                        };
                        *steps += len as u64;
                        at += if ok { len } else { 0 };
                        ok
                    }
                    // A group that has not matched refers to nothing.
                    _ => true,
                },
                Some(Inst::Save(slot)) => {
                    set(slots, &mut undo, *slot, at);
                    true
                }
                Some(Inst::Progress(slot)) => slots.get(*slot) != Some(&at),
                Some(Inst::Split(a, b)) => {
                    undo.push(Undo::Branch(*b, at));
                    pc = *a;
                    continue;
                }
                Some(Inst::Jump(to)) => {
                    pc = *to;
                    continue;
                }
                Some(Inst::Look(negative, next)) => {
                    let mut inner = slots.clone();
                    let found = self.run(text, pc + 1, at, &mut inner, steps)?.is_some();
                    if found && !negative {
                        // What the lookahead captured stays, until this path is given up.
                        for (i, v) in inner.into_iter().enumerate() {
                            if slots.get(i) != Some(&v) {
                                set(slots, &mut undo, i, v);
                            }
                        }
                    }
                    if found != *negative {
                        pc = *next;
                        continue;
                    }
                    false
                }
            };
            if ok {
                pc += 1;
                continue;
            }
            loop {
                match undo.pop() {
                    None => return Ok(None),
                    Some(Undo::Slot(i, v)) => {
                        if let Some(s) = slots.get_mut(i) {
                            *s = v;
                        }
                    }
                    Some(Undo::Branch(to, pos)) => {
                        (pc, at) = (to, pos);
                        break;
                    }
                }
            }
        }
    }
}

/// `Replace`: the text with a match exchanged for `with`, where `$1` is a group, `$&` the match,
/// `` $` `` and `$'` what is before and after it, and `$$` a dollar.
pub fn expand(with: &str, text: &[char], groups: &Groups, out: &mut String) {
    let slice = |r: Option<(usize, usize)>| -> String { r.and_then(|(a, b)| text.get(a..b)).unwrap_or(&[]).iter().collect() };
    let (start, end) = groups.first().copied().flatten().unwrap_or((0, 0));
    let w: Vec<char> = with.chars().collect();
    let mut i = 0;
    while let Some(&c) = w.get(i) {
        i += 1;
        if c != '$' {
            out.push(c);
            continue;
        }
        match w.get(i) {
            Some('$') => out.push('$'),
            Some('&') => out.push_str(&slice(Some((start, end)))),
            Some('`') => out.push_str(&slice(Some((0, start)))),
            Some('\'') => out.push_str(&slice(Some((end, text.len())))),
            Some(d) if d.is_ascii_digit() => {
                let one = d.to_digit(10).unwrap_or(0) as usize;
                let two = w.get(i + 1).and_then(|c| c.to_digit(10)).map(|d| one * 10 + d as usize);
                // Two digits when the pattern has that many groups.
                let (n, used) = match two {
                    Some(n) if n > 0 && n < groups.len() => (n, 2),
                    _ => (one, 1),
                };
                if n > 0 && n < groups.len() {
                    out.push_str(&slice(groups.get(n).copied().flatten()));
                    i += used;
                } else {
                    out.push('$');
                }
                continue;
            }
            _ => {
                out.push('$');
                continue;
            }
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(p: &str, t: &str) -> Option<Vec<Option<String>>> {
        flagged(p, t, Flags::default())
    }

    fn flagged(p: &str, t: &str, flags: Flags) -> Option<Vec<Option<String>>> {
        let text: Vec<char> = t.chars().collect();
        let g = Regex::new(p, flags).unwrap().find(&text, 0).unwrap()?;
        Some(g.into_iter().map(|r| r.map(|(a, b)| text[a..b].iter().collect())).collect())
    }

    fn whole(p: &str, t: &str) -> Option<String> {
        find(p, t).and_then(|g| g[0].clone())
    }

    #[test]
    fn the_syntax_matches_as_documented() {
        for (p, t, want) in [
            (r"\d{4}-\d{2}", "el 2026-12-22", Some("2026-12")),
            ("a*", "baaa", Some("")),
            ("a+?", "aaa", Some("a")),
            ("<.+?>", "<b>x</b>", Some("<b>")),
            ("a|ab", "ab", Some("a")),
            (r"\bfoo\b", "a foo b", Some("foo")),
            (r"\bfoo\b", "afoo", None),
            ("[^a-c]+", "abcxyz", Some("xyz")),
            (r"[\w.-]+@[\w-]+\.\w+", "a: ana.p@x-y.es.", Some("ana.p@x-y.es")),
            ("x{2,3}", "xxxx", Some("xxx")),
            ("x{2,}", "axxxx", Some("xxxx")),
            ("a{,3}", "a{,3}", Some("a{,3}")),
            (r"\x41\u00f1\101", "AñA", Some("AñA")),
            ("^b", "a\nb", None),
            ("a$", "a\n", None),
            (".", "\n", None),
            ("(?:ab)+", "ababa", Some("abab")),
            (r"(\w)\1", "hello", Some("ll")),
            (r"\d+(?=€)", "10$ 20€", Some("20")),
            (r"q(?!u)", "quq", Some("q")),
            ("(a*)*b", "aab", Some("aab")),
            ("(a*)+", "b", Some("")),
            ("[]a]", "a", None),
            ("[a-]+", "-a", Some("-a")),
            ("(z)|b", "b", Some("b")),
        ] {
            assert_eq!(whole(p, t).as_deref(), want, "{p} on {t:?}");
        }
        assert_eq!(find("(a)|(b)", "b").unwrap()[1..], [None, Some("b".into())]);
        assert_eq!(find(r"(?=(\d+))\d", "123").unwrap()[1].as_deref(), Some("123"));
    }

    #[test]
    fn case_and_lines_follow_the_flags() {
        let i = Flags { ignore_case: true, multiline: false };
        let m = Flags { ignore_case: false, multiline: true };
        assert_eq!(flagged("ESPAÑA", "españa", i).unwrap()[0].as_deref(), Some("españa"));
        assert_eq!(flagged("[A-Z]+", "abc", i).unwrap()[0].as_deref(), Some("abc"));
        assert_eq!(flagged("^b$", "a\r\nb\r\n", m).unwrap()[0].as_deref(), Some("b"));
    }

    #[test]
    fn bad_patterns_say_what_is_wrong() {
        for (p, n) in [("*a", 5018), ("a**", 5018), ("[a", 5019), ("(a", 5020), ("a)", 5017), ("[z-a]", 5021), ("(?<n>a)", 5017), ("a\\", 5017)] {
            assert_eq!(Regex::new(p, Flags::default()).unwrap_err().0, n, "{p}");
        }
    }

    #[test]
    fn hostile_patterns_end_with_an_error() {
        assert!(Regex::new("((a{1000}){1000}){1000}", Flags::default()).is_err());
        assert!(Regex::new("(?:){4000000000}", Flags::default()).is_ok());
        assert!(Regex::new(&"(".repeat(100_000), Flags::default()).is_err());
        let r = Regex::new("(a+)+$", Flags::default()).unwrap();
        let text: Vec<char> = "a".repeat(60).chars().chain(['b']).collect();
        assert!(r.find(&text, 0).is_err());
        // A long text is no trouble for the stack.
        let long: Vec<char> = "ab".repeat(200_000).chars().collect();
        assert_eq!(Regex::new("(?:ab)*", Flags::default()).unwrap().find(&long, 0).unwrap().unwrap()[0], Some((0, 400_000)));
        // Every short pattern of awkward characters parses or fails; none panics.
        let odd: Vec<char> = "a()[]{}*?|\\^-,1:=".chars().collect();
        for x in 0..odd.len().pow(4) {
            let p: String = (0..4).map(|k| odd[x / odd.len().pow(k) % odd.len()]).collect();
            if let Ok(r) = Regex::new(&p, Flags::default()) {
                let _ = r.find(&['a', '1', '('], 0);
            }
        }
    }

    #[test]
    fn replacement_text_knows_the_groups() {
        let text: Vec<char> = "Ana Paz!".chars().collect();
        let g = Regex::new(r"(\w+) (\w+)", Flags::default()).unwrap().find(&text, 0).unwrap().unwrap();
        let mut out = String::new();
        expand("$2, $1 [$&] $$ $3 $' $", &text, &g, &mut out);
        assert_eq!(out, "Paz, Ana [Ana Paz] $ $3 ! $");
    }
}
