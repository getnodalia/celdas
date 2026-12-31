// SPDX-License-Identifier: MIT OR Apache-2.0
//! The format code language of ECMA-376 Part 1, 18.8.31: splitting a code into sections and
//! tokens, and working out what each placeholder of a section stands for.

use celdas_core::region::{self, Region};

use crate::FormatColor;

/// A digit placeholder: `0`, `#` or `?`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pad {
    Zero,
    Hash,
    Question,
}

impl Pad {
    /// What a position without a digit shows.
    pub(crate) fn blank(self) -> Option<char> {
        match self {
            Pad::Zero => Some('0'),
            Pad::Hash => None,
            Pad::Question => Some(' '),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Hours,
    Minutes,
    Seconds,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Item {
    Char(char),
    Str(Box<str>),
    Fill(char),
    Digit(Pad),
    Point,
    Comma,
    Percent,
    Slash,
    Exponent {
        letter: char,
        plus: bool,
    },
    At,
    General,
    /// True for four digits.
    Year(bool),
    Month(usize),
    Day(usize),
    Hour(usize),
    Minute(usize),
    Second(usize),
    Fraction(usize),
    /// `AM/PM`, or `A/P` with the two letters as typed.
    AmPm(Option<(char, char)>),
    Elapsed(Unit, usize),
    TimeSep,
}

/// What an item of a number section does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Shown as it is.
    Plain,
    /// Consumed: a comma that groups or scales, or a denominator.
    Silent,
    /// An integer placeholder, counted from the right.
    Int(usize),
    /// A decimal placeholder, counted from 1 after the point.
    Dec(usize),
    Point,
    /// An exponent placeholder, counted from the right.
    Exp(usize),
    /// A numerator placeholder, counted from the right.
    Num(usize),
    Slash,
    /// Between the whole part and the numerator of a fraction.
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Denominator {
    Fixed(u64),
    /// The largest denominator a free fraction may use.
    UpTo(u64),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Fraction {
    pub denominator: Denominator,
    /// Characters the denominator fills, and the placeholder that pads it.
    pub width: usize,
    pub pad: Pad,
    pub numerators: usize,
    /// The numerator has a `0`, so a zero fraction is still shown.
    pub shows_zero: bool,
    /// The numerator has a `?`, so hidden parts leave spaces.
    pub aligned: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Layout {
    pub roles: Vec<Role>,
    pub integers: usize,
    pub decimals: usize,
    pub exponents: usize,
    pub group: bool,
    pub scale: i32,
    pub percent: i32,
    pub scientific: bool,
    pub fraction: Option<Fraction>,
    /// Some item shows the number.
    pub digits: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Op {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Condition {
    pub op: Op,
    pub value: f64,
}

impl Condition {
    pub(crate) fn holds(&self, n: f64) -> bool {
        match self.op {
            Op::Less => n < self.value,
            Op::LessOrEqual => n <= self.value,
            Op::Greater => n > self.value,
            Op::GreaterOrEqual => n >= self.value,
            Op::Equal => n == self.value,
            Op::NotEqual => n != self.value,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum System {
    LongDate,
    LongTime,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Section {
    pub color: Option<FormatColor>,
    pub condition: Option<Condition>,
    /// The region a `[$..]` tag names.
    pub names: Option<&'static Region>,
    pub system: Option<System>,
    pub hijri: bool,
    pub items: Vec<Item>,
    /// The section as written.
    pub source: Box<str>,
    /// A `[$..]` tag with a symbol, or a currency sign among the literals.
    pub currency: bool,
    pub calendar_parts: bool,
    pub time_parts: bool,
    pub elapsed: bool,
    pub general: bool,
    pub at: bool,
    pub layout: Layout,
}

impl Section {
    pub(crate) fn is_date(&self) -> bool {
        self.calendar_parts || self.time_parts
    }

    pub(crate) fn has_percent(&self) -> bool {
        self.items.contains(&Item::Percent)
    }

    pub(crate) fn has_fill(&self) -> bool {
        self.items.iter().any(|i| matches!(i, Item::Fill(_)))
    }
}

/// A code that cannot be shown as written.
pub(crate) struct Invalid;

const CURRENCY_SIGNS: [char; 11] = ['$', '€', '£', '¥', '₹', '₩', '₽', '¢', '₪', '₫', '฿'];

const COLORS: [(&str, FormatColor); 8] = [
    ("black", FormatColor::Black),
    ("blue", FormatColor::Blue),
    ("cyan", FormatColor::Cyan),
    ("green", FormatColor::Green),
    ("magenta", FormatColor::Magenta),
    ("red", FormatColor::Red),
    ("white", FormatColor::White),
    ("yellow", FormatColor::Yellow),
];

fn starts_ignoring_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn condition(item: &str) -> Option<Condition> {
    let ops = [("<=", Op::LessOrEqual), (">=", Op::GreaterOrEqual), ("<>", Op::NotEqual), ("<", Op::Less), (">", Op::Greater), ("=", Op::Equal)];
    let (op, rest) = ops.iter().find_map(|&(text, op)| Some((op, item.strip_prefix(text)?)))?;
    let value: f64 = rest.trim().parse().ok()?;
    value.is_finite().then_some(Condition { op, value })
}

/// `$SYM-id`, without the `$`.
fn locale_tag(section: &mut Section, tag: &str) {
    let (symbol, id) = tag.split_once('-').unwrap_or((tag, ""));
    if !symbol.is_empty() {
        section.currency = true;
        section.items.push(Item::Str(symbol.into()));
    }
    if id.eq_ignore_ascii_case("F800") || id.eq_ignore_ascii_case("x-sysdate") {
        section.system = Some(System::LongDate);
    } else if id.eq_ignore_ascii_case("F400") || id.eq_ignore_ascii_case("x-systime") {
        section.system = Some(System::LongTime);
    } else if !id.is_empty() {
        section.names = match u32::from_str_radix(id, 16) {
            Ok(n) => region::all().find(|r| u32::from(r.lcid) == n & 0xFFFF),
            Err(_) => region::find(id),
        };
    }
}

fn bracket(section: &mut Section, item: &str) {
    if let Some(tag) = item.strip_prefix('$') {
        locale_tag(section, tag);
        return;
    }
    if let Some(&(_, color)) = COLORS.iter().find(|(name, _)| item.eq_ignore_ascii_case(name)) {
        section.color = Some(color);
    } else if starts_ignoring_case(item, "color") {
        let n = item.get(5..).and_then(|n| n.trim().parse::<u8>().ok());
        if let Some(n @ 1..=56) = n {
            section.color = Some(FormatColor::Indexed(n));
        }
    } else if let Some(c) = condition(item) {
        section.condition = Some(c);
    } else if let Some(first) = item.bytes().next() {
        let unit = match first.to_ascii_lowercase() {
            b'h' => Unit::Hours,
            b'm' => Unit::Minutes,
            b's' => Unit::Seconds,
            _ => return,
        };
        if item.bytes().all(|b| b.eq_ignore_ascii_case(&first)) {
            section.items.push(Item::Elapsed(unit, item.len()));
        }
    }
}

/// Reads one section, up to a `;` or the end; returns it and what follows the `;`.
fn section(code: &str) -> Result<(Section, Option<&str>), Invalid> {
    let mut s = Section::default();
    let mut rest = code;
    let mut calendar = None;
    let mut tagged = false;
    let mut digits = false;
    let next = loop {
        let mut chars = rest.chars();
        let Some(c) = chars.next() else { break None };
        let after = chars.as_str();
        let lower = c.to_ascii_lowercase();
        // How many characters of `after` this token also takes.
        let run = after.bytes().take_while(|b| b.eq_ignore_ascii_case(&(lower as u8))).count();
        let mut used = c.len_utf8();
        match c {
            ';' => break Some(after),
            '"' => {
                let (text, closed) = after.split_once('"').map_or((after, 0), |(text, _)| (text, 1));
                s.currency |= text.contains(CURRENCY_SIGNS);
                s.items.push(Item::Str(text.into()));
                used += text.len() + closed;
            }
            '\\' | '_' | '*' => {
                if let Some(x) = chars.next() {
                    used += x.len_utf8();
                    match c {
                        '_' => s.items.push(Item::Char(' ')),
                        '*' => s.items.push(Item::Fill(x)),
                        _ => {
                            if matches!(x, 'B' | 'b') && chars.as_str().starts_with(|d: char| d.is_ascii_digit()) {
                                return Err(Invalid);
                            }
                            s.currency |= CURRENCY_SIGNS.contains(&x);
                            s.items.push(Item::Char(x));
                        }
                    }
                }
            }
            '[' => match after.split_once(']') {
                Some((item, _)) => {
                    tagged |= item.starts_with('$');
                    bracket(&mut s, item);
                    used += item.len() + 1;
                }
                None => s.items.push(Item::Char('[')),
            },
            'B' | 'b' if after.starts_with(|d: char| d.is_ascii_digit()) => {
                let digit = chars.next();
                let followed_by_digit = chars.as_str().starts_with(|d: char| d.is_ascii_digit() || matches!(d, '#' | '?'));
                let hijri = match digit {
                    Some('1') => false,
                    Some('2') => true,
                    _ => return Err(Invalid),
                };
                if !s.items.is_empty() || followed_by_digit || calendar.is_some_and(|c| c != hijri) {
                    return Err(Invalid);
                }
                calendar = Some(hijri);
                used += 1;
            }
            '0' | '#' | '?' => {
                digits = true;
                s.items.push(Item::Digit(match c {
                    '0' => Pad::Zero,
                    '#' => Pad::Hash,
                    _ => Pad::Question,
                }));
            }
            '.' => s.items.push(Item::Point),
            ',' => s.items.push(Item::Comma),
            '%' => s.items.push(Item::Percent),
            '/' => s.items.push(Item::Slash),
            ':' => s.items.push(Item::TimeSep),
            '@' => s.items.push(Item::At),
            'g' | 'G' if starts_ignoring_case(rest, "general") => {
                s.items.push(Item::General);
                used = "general".len();
            }
            'a' | 'A' if starts_ignoring_case(rest, "am/pm") => {
                s.items.push(Item::AmPm(None));
                used = "am/pm".len();
            }
            'a' | 'A' if starts_ignoring_case(rest, "a/p") => {
                let p = rest.chars().nth(2).unwrap_or('P');
                s.items.push(Item::AmPm(Some((c, p))));
                used = "a/p".len();
            }
            'e' | 'E' if digits && after.starts_with(['+', '-']) => {
                s.items.push(Item::Exponent { letter: c, plus: after.starts_with('+') });
                used += 1;
            }
            'e' | 'E' => {
                s.items.push(Item::Year(true));
                used += run;
            }
            'y' | 'Y' => {
                s.items.push(Item::Year(run >= 2));
                used += run;
            }
            'm' | 'M' => {
                s.items.push(Item::Month(run + 1));
                used += run;
            }
            'd' | 'D' => {
                s.items.push(Item::Day(run + 1));
                used += run;
            }
            'h' | 'H' => {
                s.items.push(Item::Hour(run + 1));
                used += run;
            }
            's' | 'S' => {
                s.items.push(Item::Second(run + 1));
                used += run;
            }
            _ => {
                s.currency |= CURRENCY_SIGNS.contains(&c);
                s.items.push(Item::Char(c));
            }
        }
        rest = rest.get(used..).unwrap_or_default();
    };
    s.hijri = calendar == Some(true) && !tagged;
    let read = code.len() - next.map_or(0, |n| n.len() + 1);
    s.source = code.get(..read).unwrap_or_default().into();
    classify(&mut s);
    Ok((s, next))
}

fn classify(s: &mut Section) {
    for item in &s.items {
        match item {
            Item::Year(_) | Item::Day(_) => s.calendar_parts = true,
            Item::Month(_) => {}
            Item::Hour(_) | Item::Second(_) | Item::AmPm(_) => s.time_parts = true,
            Item::Elapsed(..) => (s.time_parts, s.elapsed) = (true, true),
            Item::General => s.general = true,
            Item::At => s.at = true,
            _ => {}
        }
    }
    minutes(&mut s.items);
    for item in &s.items {
        match item {
            Item::Month(_) => s.calendar_parts = true,
            Item::Minute(_) => s.time_parts = true,
            _ => {}
        }
    }
    if s.system.is_some() {
        match s.system {
            Some(System::LongDate) => s.calendar_parts = true,
            _ => s.time_parts = true,
        }
    }
    if s.is_date() {
        subseconds(&mut s.items);
    } else if !s.general {
        s.layout = layout(&s.items);
    }
}

fn is_time_or_date(item: &Item) -> bool {
    matches!(item, Item::Year(_) | Item::Month(_) | Item::Day(_) | Item::Hour(_) | Item::Second(_) | Item::Elapsed(..) | Item::Minute(_))
}

/// `m` and `mm` are minutes after an hour and next to seconds.
fn minutes(items: &mut [Item]) {
    for i in 0..items.len() {
        let Some(&Item::Month(n @ (1 | 2))) = items.get(i) else { continue };
        let second = |x: &Item| matches!(x, Item::Second(_) | Item::Elapsed(Unit::Seconds, _));
        let after_hour_or_second = items
            .get(..i)
            .and_then(|before| before.iter().rev().find(|x| is_time_or_date(x)))
            .is_some_and(|x| second(x) || matches!(x, Item::Hour(_) | Item::Elapsed(Unit::Hours, _)));
        let before_second = items.get(i + 1..).and_then(|after| after.iter().find(|x| is_time_or_date(x))).is_some_and(second);
        if (after_hour_or_second || before_second)
            && let Some(item) = items.get_mut(i)
        {
            *item = Item::Minute(n);
        }
    }
}

/// `.0`, `.00`, `.000` after seconds.
fn subseconds(items: &mut Vec<Item>) {
    let mut seconds = false;
    let mut i = 0;
    while i < items.len() {
        match items.get(i) {
            Some(Item::Second(_) | Item::Elapsed(Unit::Seconds, _)) => seconds = true,
            Some(Item::Point) if seconds => {
                let zeros = items.iter().skip(i + 1).take_while(|x| **x == Item::Digit(Pad::Zero)).count();
                if zeros > 0 {
                    items.splice(i..=i + zeros, [Item::Fraction(zeros)]);
                }
            }
            _ => {}
        }
        i += 1;
    }
}

fn digit_of(item: &Item) -> Option<char> {
    match item {
        Item::Char(c) if c.is_ascii_digit() => Some(*c),
        Item::Digit(_) => Some('0'),
        _ => None,
    }
}

fn set(roles: &mut [Role], i: usize, role: Role) {
    if let Some(slot) = roles.get_mut(i) {
        *slot = role;
    }
}

/// Numbers the placeholders among `range` from the right; returns how many there are.
fn count_from_right(items: &[Item], roles: &mut [Role], range: std::ops::Range<usize>, role: fn(usize) -> Role) -> usize {
    let mut n = 0;
    for i in range.rev() {
        if matches!(items.get(i), Some(Item::Digit(_))) {
            set(roles, i, role(n));
            n += 1;
        }
    }
    n
}

/// Commas among the integer placeholders group; those right after the last one, or after the
/// last placeholder of all, scale by a thousand each.
fn commas(items: &[Item], layout: &mut Layout, end: usize) {
    let is_digit = |i: &Item| matches!(i, Item::Digit(_));
    let head = items.get(..end).unwrap_or_default();
    let (Some(first), Some(last)) = (head.iter().position(is_digit), head.iter().rposition(is_digit)) else { return };
    for i in first..last {
        if items.get(i) == Some(&Item::Comma) {
            layout.group = true;
            set(&mut layout.roles, i, Role::Silent);
        }
    }
    let last_of_all = items.iter().rposition(is_digit).unwrap_or(last);
    for after in [last, last_of_all] {
        let mut i = after + 1;
        while items.get(i) == Some(&Item::Comma) {
            if layout.roles.get(i) == Some(&Role::Plain) {
                layout.scale += 1;
                set(&mut layout.roles, i, Role::Silent);
            }
            i += 1;
        }
    }
}

/// The fraction whose `/` is at `slash`, if that is what it is.
fn fraction(items: &[Item], layout: &mut Layout, slash: usize) -> Option<()> {
    let before = items.get(..slash)?;
    if !matches!(before.last(), Some(Item::Digit(_))) || before.iter().any(|i| matches!(i, Item::Point | Item::Exponent { .. })) {
        return None;
    }
    let after = items.get(slash + 1..)?;
    let width = after.iter().take_while(|i| digit_of(i).is_some()).count();
    if width == 0 {
        return None;
    }
    let under = after.get(..width)?;
    let mut fixed = 0u64;
    let mut any = false;
    for c in under.iter().filter_map(|i| if let Item::Char(c) = i { c.to_digit(10) } else { digit_of(i).and_then(|c| c.to_digit(10)) }) {
        fixed = fixed.saturating_mul(10).saturating_add(u64::from(c));
        any |= c != 0;
    }
    let denominator = if any { Denominator::Fixed(fixed.clamp(1, 1_000_000_000)) } else { Denominator::UpTo(10u64.pow(width.min(7) as u32) - 1) };
    let pad = match under.last() {
        Some(Item::Digit(p)) => *p,
        _ => Pad::Hash,
    };
    let start = before.iter().rposition(|i| !matches!(i, Item::Digit(_))).map_or(0, |i| i + 1);
    let numerator = before.get(start..)?;
    let shows_zero = numerator.contains(&Item::Digit(Pad::Zero));
    let aligned = numerator.contains(&Item::Digit(Pad::Question));
    let numerators = count_from_right(items, &mut layout.roles, start..slash, Role::Num);
    set(&mut layout.roles, slash, Role::Slash);
    for i in slash + 1..slash + 1 + width {
        set(&mut layout.roles, i, Role::Silent);
    }
    let whole_end = before.get(..start)?.iter().rposition(|i| matches!(i, Item::Digit(_))).map(|i| i + 1);
    if let Some(end) = whole_end {
        layout.integers = count_from_right(items, &mut layout.roles, 0..end, Role::Int);
        for i in end..start {
            set(&mut layout.roles, i, Role::Separator);
        }
        commas(items, layout, end);
    }
    layout.fraction = Some(Fraction { denominator, width, pad, numerators, shows_zero, aligned });
    Some(())
}

fn layout(items: &[Item]) -> Layout {
    let mut l = Layout { roles: vec![Role::Plain; items.len()], ..Layout::default() };
    let exponent = items.iter().position(|i| matches!(i, Item::Exponent { .. }));
    l.scientific = exponent.is_some();
    if !l.scientific {
        l.percent = items.iter().filter(|i| **i == Item::Percent).count() as i32;
        let is_fraction = items.iter().enumerate().filter(|(_, i)| **i == Item::Slash).any(|(at, _)| fraction(items, &mut l, at).is_some());
        if is_fraction {
            l.digits = true;
            return l;
        }
    }
    let end = exponent.unwrap_or(items.len());
    let mantissa = items.get(..end).unwrap_or_default();
    let point = mantissa.iter().position(|i| *i == Item::Point);
    let whole_end = point.unwrap_or(end);
    l.integers = count_from_right(items, &mut l.roles, 0..whole_end, Role::Int);
    if let Some(p) = point {
        set(&mut l.roles, p, Role::Point);
        for (i, item) in mantissa.iter().enumerate().skip(p + 1) {
            if matches!(item, Item::Digit(_)) {
                l.decimals += 1;
                set(&mut l.roles, i, Role::Dec(l.decimals));
            }
        }
    }
    if l.scientific {
        l.exponents = count_from_right(items, &mut l.roles, end..items.len(), Role::Exp);
        commas(items, &mut l, whole_end);
        // Commas do not scale here, and only a leading one is text.
        l.scale = 0;
        let first = mantissa.iter().position(|i| matches!(i, Item::Digit(_))).unwrap_or(end);
        for (i, item) in items.iter().enumerate().skip(first) {
            if *item == Item::Comma {
                set(&mut l.roles, i, Role::Silent);
            }
        }
    } else {
        commas(items, &mut l, whole_end);
    }
    l.digits = l.scientific || point.is_some() || l.integers > 0;
    l
}

/// The sections of a code; no more than four count.
pub(crate) fn sections(code: &str) -> Result<Vec<Section>, Invalid> {
    let mut out = Vec::with_capacity(2);
    let mut rest = Some(code);
    while let Some(text) = rest
        && out.len() < 4
    {
        let (s, next) = section(text)?;
        out.push(s);
        rest = next;
    }
    Ok(out)
}
