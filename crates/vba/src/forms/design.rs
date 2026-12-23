// SPDX-License-Identifier: MIT OR Apache-2.0
//! The design of a UserForm as a VBA project stores it: a storage with the form's name holding
//! `\x03VBFrame` (text: caption and size), `f` (the form and the place of each control) and `o`
//! (what each control is), after the published [MS-OFORMS] layout. A frame or a page keeps its own
//! controls in a storage inside.
//!
//! Everything read here comes from a file: lengths are checked, and a control that can't be read
//! is left with its name and place.

use nodalia_cfb::CompoundFile;

/// Most bytes a stream of a form may have.
const MAX_STREAM: u64 = 16 << 20;
/// Most controls a form may have, and how deep its frames may go.
const MAX_CONTROLS: usize = 4_000;
const MAX_DEPTH: usize = 12;

/// What a control is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlKind {
    /// The form itself.
    Form,
    Label,
    TextBox,
    ComboBox,
    ListBox,
    CheckBox,
    OptionButton,
    ToggleButton,
    CommandButton,
    Frame,
    MultiPage,
    Page,
    TabStrip,
    ScrollBar,
    SpinButton,
    Image,
    /// A control of another program.
    #[default]
    Other,
}

impl ControlKind {
    pub const ALL: [ControlKind; 17] = [
        ControlKind::Form,
        ControlKind::Label,
        ControlKind::TextBox,
        ControlKind::ComboBox,
        ControlKind::ListBox,
        ControlKind::CheckBox,
        ControlKind::OptionButton,
        ControlKind::ToggleButton,
        ControlKind::CommandButton,
        ControlKind::Frame,
        ControlKind::MultiPage,
        ControlKind::Page,
        ControlKind::TabStrip,
        ControlKind::ScrollBar,
        ControlKind::SpinButton,
        ControlKind::Image,
        ControlKind::Other,
    ];

    /// The name `TypeName` gives it.
    pub fn class(self) -> &'static str {
        match self {
            ControlKind::Form => "UserForm",
            ControlKind::Label => "Label",
            ControlKind::TextBox => "TextBox",
            ControlKind::ComboBox => "ComboBox",
            ControlKind::ListBox => "ListBox",
            ControlKind::CheckBox => "CheckBox",
            ControlKind::OptionButton => "OptionButton",
            ControlKind::ToggleButton => "ToggleButton",
            ControlKind::CommandButton => "CommandButton",
            ControlKind::Frame => "Frame",
            ControlKind::MultiPage => "MultiPage",
            ControlKind::Page => "Page",
            ControlKind::TabStrip => "TabStrip",
            ControlKind::ScrollBar => "ScrollBar",
            ControlKind::SpinButton => "SpinButton",
            ControlKind::Image => "Image",
            ControlKind::Other => "Control",
        }
    }

    /// The kind an index of the format's own class table stands for.
    fn from_index(i: u16) -> ControlKind {
        match i {
            7 => ControlKind::Page,
            12 => ControlKind::Image,
            14 => ControlKind::Frame,
            // 15 is the shared body of the six after it; which one shows in its display style.
            15 | 23 => ControlKind::TextBox,
            16 => ControlKind::SpinButton,
            17 => ControlKind::CommandButton,
            18 => ControlKind::TabStrip,
            21 => ControlKind::Label,
            24 => ControlKind::ListBox,
            25 => ControlKind::ComboBox,
            26 => ControlKind::CheckBox,
            27 => ControlKind::OptionButton,
            28 => ControlKind::ToggleButton,
            47 => ControlKind::ScrollBar,
            57 => ControlKind::MultiPage,
            _ => ControlKind::Other,
        }
    }

    pub fn is_container(self) -> bool {
        matches!(self, ControlKind::Form | ControlKind::Frame | ControlKind::MultiPage | ControlKind::Page)
    }
}

/// A control as designed. Distances are in points.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub kind: ControlKind,
    pub name: String,
    pub tag: String,
    /// Its container's place in [`Design::controls`]; `None` in the form itself.
    pub parent: Option<usize>,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub caption: String,
    pub value: String,
    pub group: String,
    pub tip: String,
    /// The cell or range that gives and takes its value, and the one with its items.
    pub control_source: String,
    pub row_source: String,
    pub tab_index: i32,
    pub tab_stop: bool,
    pub visible: bool,
    pub enabled: bool,
    pub locked: bool,
    /// Enter presses it; Escape presses it.
    pub default: bool,
    pub cancel: bool,
    pub multi_line: bool,
    pub word_wrap: bool,
    pub password: Option<char>,
    pub accelerator: Option<char>,
    pub max_length: i32,
    /// `fmStyleDropDownList`: only what is in the list.
    pub drop_list: bool,
    pub column_count: i32,
    pub bound_column: i32,
    pub text_column: i32,
    pub multi_select: i32,
    pub min: i32,
    pub max: i32,
    pub small_change: i32,
    pub large_change: i32,
    /// `OLE_COLOR`s: `0x00BBGGRR`, or a system colour with the high bit set.
    pub back_color: Option<u32>,
    pub fore_color: Option<u32>,
    pub font: Font,
    /// 1 left, 2 centre, 3 right.
    pub align: i32,
    /// The titles of the pages of a TabStrip or MultiPage.
    pub tabs: Vec<String>,
    /// The bytes of its picture file (BMP, GIF, JPEG, WMF or ICO).
    pub picture: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub name: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

impl Default for Font {
    fn default() -> Font {
        Font { name: "Tahoma".into(), size: 8.25, bold: false, italic: false, underline: false, strike: false }
    }
}

impl Control {
    pub fn new(kind: ControlKind, name: &str) -> Control {
        let (width, height) = match kind {
            ControlKind::ListBox => (72.0, 72.0),
            ControlKind::CommandButton | ControlKind::ToggleButton => (72.0, 24.0),
            ControlKind::Frame | ControlKind::MultiPage | ControlKind::TabStrip => (144.0, 108.0),
            ControlKind::ScrollBar | ControlKind::SpinButton => (12.75, 63.8),
            _ => (72.0, 18.0),
        };
        Control {
            kind,
            name: name.into(),
            tag: String::new(),
            parent: None,
            left: 0.0,
            top: 0.0,
            width,
            height,
            caption: String::new(),
            value: String::new(),
            group: String::new(),
            tip: String::new(),
            control_source: String::new(),
            row_source: String::new(),
            tab_index: 0,
            tab_stop: true,
            visible: true,
            enabled: true,
            locked: false,
            default: false,
            cancel: false,
            multi_line: false,
            word_wrap: true,
            password: None,
            accelerator: None,
            max_length: 0,
            drop_list: false,
            column_count: 1,
            bound_column: 1,
            text_column: -1,
            multi_select: 0,
            min: 0,
            max: if kind == ControlKind::ScrollBar { 32_767 } else { 100 },
            small_change: 1,
            large_change: 1,
            back_color: None,
            fore_color: None,
            font: Font::default(),
            align: 1,
            tabs: Vec::new(),
            picture: Vec::new(),
        }
    }
}

/// A UserForm: the form itself first, then its controls, each after its container.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    pub controls: Vec<Control>,
}

impl Design {
    /// A form of `width` × `height` points with nothing in it.
    pub fn new(name: &str, caption: &str, width: f64, height: f64) -> Design {
        let mut form = Control::new(ControlKind::Form, name);
        (form.caption, form.width, form.height) = (caption.into(), width, height);
        Design { controls: vec![form] }
    }

    pub fn name(&self) -> &str {
        self.controls.first().map_or("", |c| &c.name)
    }
}

/// The forms among `modules` in a `vbaProject.bin`.
pub(crate) fn read_forms<'a>(cf: &CompoundFile, code_page: u16, modules: impl Iterator<Item = &'a str>) -> Vec<Design> {
    modules.filter_map(|name| read_form(cf, code_page, name)).collect()
}

fn read_form(cf: &CompoundFile, code_page: u16, name: &str) -> Option<Design> {
    let frame = cf.read_path_capped(&format!("{name}/\u{3}VBFrame"), MAX_STREAM).ok()?;
    let frame = super::super::project::decode_text(code_page, &frame);
    let mut design = Design::new(name, "", 240.0, 180.0);
    let mut out = Vec::new();
    let form = read_storage(cf, name, None, 1, &mut out);
    if let Some(root) = design.controls.first_mut() {
        if let Some(f) = form {
            (root.back_color, root.fore_color, root.font) = (f.back_color, f.fore_color, f.font);
            (root.width, root.height, root.enabled) = (f.width, f.height, f.enabled);
        }
        for line in frame.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            // Twentieths of a point; a comment may follow.
            let twips = || value.split('\'').next().unwrap_or("").trim().parse::<f64>().ok().filter(|v| (0.0..1e6).contains(v)).map(|v| v / 20.0);
            match key.trim().to_ascii_lowercase().as_str() {
                "caption" => root.caption = quoted(value),
                "tag" => root.tag = quoted(value),
                "clientwidth" => root.width = twips().unwrap_or(root.width),
                "clientheight" => root.height = twips().unwrap_or(root.height),
                _ => {}
            }
        }
    }
    design.controls.extend(out);
    Some(design)
}

/// The text of `"…"`, with `""` for a quote.
fn quoted(v: &str) -> String {
    let v = v.trim();
    v.strip_prefix('"').and_then(|v| v.rsplit_once('"')).map_or(v, |(t, _)| t).replace("\"\"", "\"")
}

/// Reads the form or frame in storage `path` and puts its controls in `out`; the ones directly in
/// it have the container `parent`. `base` is the place of `out[0]` in the design.
fn read_storage(cf: &CompoundFile, path: &str, parent: Option<usize>, base: usize, out: &mut Vec<Control>) -> Option<Control> {
    if path.matches('/').count() >= MAX_DEPTH {
        return None;
    }
    let f = cf.read_path_capped(&format!("{path}/f"), MAX_STREAM).ok()?;
    let o = cf.read_path_capped(&format!("{path}/o"), MAX_STREAM).unwrap_or_default();
    let (form, sites) = form_stream(&f)?;
    let mut at = 0usize;
    let first = out.len();
    let mut tabs = Vec::new();
    for site in sites {
        if out.len() >= MAX_CONTROLS {
            break;
        }
        let bytes = o.get(at..at.saturating_add(site.size)).unwrap_or(&[]);
        at = at.saturating_add(site.size);
        let Site { mut control, id, streamed, .. } = site;
        control.parent = Some(parent.unwrap_or(0));
        if streamed && !control.kind.is_container() {
            read_control(&mut control, bytes);
        }
        let inside = control.kind.is_container();
        let is_strip = parent.is_some() && control.kind == ControlKind::TabStrip;
        if is_strip {
            tabs.clone_from(&control.tabs);
        }
        let me = base + out.len();
        out.push(control);
        if inside && let Some(own) = read_storage(cf, &format!("{path}/i{id:02}"), Some(me), base, out) {
            let Some(c) = out.get_mut(me - base) else { continue };
            (c.caption, c.back_color, c.fore_color, c.font, c.enabled) = (own.caption, own.back_color, own.fore_color, own.font, own.enabled);
            (c.width, c.height, c.tabs) = (own.width, own.height, own.tabs);
        }
    }
    let mut form = form;
    // A MultiPage keeps the titles of its pages in a TabStrip of its own.
    let pages: Vec<usize> = (first..out.len()).filter(|i| out.get(*i).is_some_and(|c| c.kind == ControlKind::Page && c.parent == parent)).collect();
    if !pages.is_empty() {
        for (i, title) in pages.iter().zip(&tabs) {
            if let Some(c) = out.get_mut(*i) {
                c.caption.clone_from(title);
            }
        }
        form.tabs = tabs;
    }
    Some(form)
}

/// A reader of the format's records, whose fields are aligned to their own size.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    fn align(&mut self, n: usize) {
        self.at = self.at.next_multiple_of(n);
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1)?.first().copied()
    }
    fn u16(&mut self) -> Option<u16> {
        self.align(2);
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }
    fn u32(&mut self) -> Option<u32> {
        self.align(4);
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Option<i32> {
        self.u32().map(u32::cast_signed)
    }
    /// Text whose size and packing `count` says, as it follows a block of fields.
    fn text(&mut self, count: u32) -> Option<String> {
        if count == 0 {
            return Some(String::new());
        }
        self.align(4);
        let bytes = self.take((count & 0x7FFF_FFFF) as usize)?;
        let t = if count >> 31 == 1 { bytes.iter().map(|b| char::from(*b)).collect() } else { crate::project::utf16(bytes) };
        self.align(4);
        Some(t)
    }
    /// A size in hundredths of a millimetre, as points.
    fn size(&mut self) -> Option<(f64, f64)> {
        self.align(4);
        Some((points(self.i32()?), points(self.i32()?)))
    }
    /// A record's body and what follows it: a version, the size of the body and the body.
    fn record(&mut self, major: u8) -> Option<Reader<'a>> {
        let v = self.take(2)?;
        if v != [0, major] {
            return None;
        }
        let len = self.take(2)?.try_into().ok().map(u16::from_le_bytes)?;
        // The alignment counts from the record's start, four bytes back: the same.
        Some(Reader { b: self.take(usize::from(len))?, at: 0 })
    }
    /// The bytes of a picture (`GuidAndPicture`).
    fn picture(&mut self) -> Option<Vec<u8>> {
        self.take(16)?;
        if self.take(4)? != [0x6C, 0x74, 0, 0] {
            return None;
        }
        let len = self.take(4)?.try_into().ok().map(u32::from_le_bytes)?;
        self.take(len as usize).map(<[u8]>::to_vec)
    }
}

fn points(v: i32) -> f64 {
    // Two decimals: the format has no more precision than that.
    (f64::from(v) * 72.0 / 25.4).round() / 100.0
}

/// Which fields a record has, by bit.
struct Mask(u64);

impl Mask {
    fn has(&self, bit: u32) -> bool {
        self.0 >> bit & 1 == 1
    }
    fn u8(&self, r: &mut Reader, bit: u32) -> Option<Option<u8>> {
        if self.has(bit) { r.u8().map(Some) } else { Some(None) }
    }
    fn u16(&self, r: &mut Reader, bit: u32) -> Option<Option<u16>> {
        if self.has(bit) { r.u16().map(Some) } else { Some(None) }
    }
    fn u32(&self, r: &mut Reader, bit: u32) -> Option<Option<u32>> {
        if self.has(bit) { r.u32().map(Some) } else { Some(None) }
    }
    fn i32(&self, r: &mut Reader, bit: u32) -> Option<Option<i32>> {
        if self.has(bit) { r.i32().map(Some) } else { Some(None) }
    }
    /// A text's size, 0 when there is none.
    fn len(&self, r: &mut Reader, bit: u32) -> Option<u32> {
        Some(self.u32(r, bit)?.unwrap_or(0))
    }
}

struct Site {
    control: Control,
    id: u32,
    size: usize,
    /// Its body is in `o`.
    streamed: bool,
}

/// The `f` stream: the form's own properties, and where each control is.
fn form_stream(f: &[u8]) -> Option<(Control, Vec<Site>)> {
    let mut all = Reader { b: f, at: 0 };
    let mut r = all.record(4)?;
    let mut form = Control::new(ControlKind::Form, "");
    let m = Mask(u64::from(r.u32()?));
    form.back_color = m.u32(&mut r, 1)?;
    form.fore_color = m.u32(&mut r, 2)?;
    m.u32(&mut r, 3)?;
    let flags = m.u32(&mut r, 6)?.unwrap_or(4);
    form.enabled = flags & 4 != 0;
    for bit in [7, 8, 9] {
        m.u8(&mut r, bit)?;
    }
    m.u32(&mut r, 13)?;
    m.u16(&mut r, 15)?;
    m.u8(&mut r, 16)?;
    m.u8(&mut r, 17)?;
    m.u32(&mut r, 18)?;
    let caption = m.len(&mut r, 19)?;
    m.u16(&mut r, 20)?;
    m.u16(&mut r, 21)?;
    m.u32(&mut r, 22)?;
    m.u8(&mut r, 23)?;
    m.u8(&mut r, 25)?;
    m.u32(&mut r, 26)?;
    m.u32(&mut r, 27)?;
    if m.has(10) {
        (form.width, form.height) = r.size()?;
    }
    for bit in [11, 12] {
        if m.has(bit) {
            r.size()?;
        }
    }
    form.caption = r.text(caption)?;
    if m.has(15) {
        all.picture()?;
    }
    if m.has(20) {
        form.font = std_font(&mut all)?;
    }
    if m.has(21) {
        form.picture = all.picture()?;
    }
    // The classes of other programs' controls, unless the form says it doesn't list them.
    if flags & 0x8000 == 0 {
        for _ in 0..u16::from_le_bytes(all.take(2)?.try_into().ok()?) {
            all.take(2)?;
            let n = u16::from_le_bytes(all.take(2)?.try_into().ok()?);
            all.take(usize::from(n))?;
        }
    }
    let sites = sites(&mut all).unwrap_or_default();
    Some((form, sites))
}

fn sites(all: &mut Reader) -> Option<Vec<Site>> {
    let count = u32::from_le_bytes(all.take(4)?.try_into().ok()?) as usize;
    let bytes = u32::from_le_bytes(all.take(4)?.try_into().ok()?) as usize;
    let mut r = Reader { b: all.take(bytes)?, at: 0 };
    // How deep each one is, in runs; the storages say the same.
    let mut left = count;
    while left > 0 {
        r.u8()?;
        let kind = r.u8()?;
        let n = if kind & 0x80 != 0 {
            r.u8()?;
            usize::from(kind & 0x7F)
        } else {
            1
        };
        left = left.saturating_sub(n.max(1));
    }
    r.align(4);
    let mut out = Vec::new();
    for _ in 0..count.min(MAX_CONTROLS) {
        let Some(s) = site(&mut r) else { break };
        out.push(s);
    }
    Some(out)
}

fn site(all: &mut Reader) -> Option<Site> {
    let mut r = all.record(0)?;
    let m = Mask(u64::from(r.u32()?));
    let name = m.len(&mut r, 0)?;
    let tag = m.len(&mut r, 1)?;
    let id = m.u32(&mut r, 2)?.unwrap_or(0);
    m.u32(&mut r, 3)?;
    let flags = m.u32(&mut r, 4)?.unwrap_or(0x33);
    let size = m.u32(&mut r, 5)?.unwrap_or(0) as usize;
    let tab = m.u16(&mut r, 6)?;
    let class = m.u16(&mut r, 7)?.unwrap_or(0x7FFF);
    m.u16(&mut r, 9)?;
    let tip = m.len(&mut r, 11)?;
    let licence = m.len(&mut r, 12)?;
    let source = m.len(&mut r, 13)?;
    let rows = m.len(&mut r, 14)?;
    let mut c = Control::new(ControlKind::from_index(class), &r.text(name)?);
    c.tag = r.text(tag)?;
    if m.has(8) {
        (c.left, c.top) = r.size()?;
    }
    c.tip = r.text(tip)?;
    r.text(licence)?;
    c.control_source = r.text(source)?;
    c.row_source = r.text(rows)?;
    c.tab_index = tab.map_or(-1, |t| i32::from(t.cast_signed()));
    (c.tab_stop, c.visible, c.default, c.cancel) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0, flags & 8 != 0);
    Some(Site { control: c, id, size, streamed: flags & 0x10 != 0 })
}

/// A font as `StdFont` or `TextProps`, after its class.
fn std_font(r: &mut Reader) -> Option<Font> {
    let class = r.take(16)?;
    // StdFont's class begins 0BE35203.
    if class.get(..4) != Some(&[0x03, 0x52, 0xE3, 0x0B]) {
        return text_props(r).map(|(f, _)| f);
    }
    let head = r.take(11)?;
    let flags = *head.get(3)?;
    let weight = u16::from_le_bytes([*head.get(4)?, *head.get(5)?]);
    let height = u32::from_le_bytes(head.get(6..10)?.try_into().ok()?);
    let name = r.take(usize::from(*head.get(10)?))?.iter().map(|b| char::from(*b)).collect();
    Some(Font {
        name,
        size: font_size(f64::from(height) / 10_000.0),
        bold: weight >= 600,
        italic: flags & 2 != 0,
        underline: flags & 4 != 0,
        strike: flags & 8 != 0,
    })
}

fn font_size(v: f64) -> f64 {
    if (1.0..=400.0).contains(&v) { (v * 100.0).round() / 100.0 } else { 8.25 }
}

/// `TextProps`: the font, and how the text is aligned.
fn text_props(all: &mut Reader) -> Option<(Font, i32)> {
    let mut r = all.record(2)?;
    let m = Mask(u64::from(r.u32()?));
    let name = m.len(&mut r, 0)?;
    let effects = m.u32(&mut r, 1)?.unwrap_or(0);
    let height = m.u32(&mut r, 2)?.unwrap_or(165);
    m.u8(&mut r, 4)?;
    m.u8(&mut r, 5)?;
    let align = m.u8(&mut r, 6)?.unwrap_or(1);
    let weight = m.u16(&mut r, 7)?.unwrap_or(400);
    let name = r.text(name)?;
    let mut font = Font { size: font_size(f64::from(height) / 20.0), ..Font::default() };
    if !name.is_empty() {
        font.name = name;
    }
    font.bold = effects & 1 != 0 || weight >= 600;
    (font.italic, font.underline, font.strike) = (effects & 2 != 0, effects & 4 != 0, effects & 8 != 0);
    // The file counts left, right, centre; the object model, left, centre, right.
    let align = match align {
        2 => 3,
        3 => 2,
        _ => 1,
    };
    Some((font, align))
}

/// What `o` says of a control. What it doesn't say, or can't be read, stays as it is by default.
fn read_control(c: &mut Control, bytes: &[u8]) {
    let mut r = Reader { b: bytes, at: 0 };
    let done = match c.kind {
        ControlKind::Label => label(c, &mut r),
        ControlKind::CommandButton => button(c, &mut r),
        ControlKind::Image => image(c, &mut r),
        ControlKind::SpinButton => slider(c, &mut r, false),
        ControlKind::ScrollBar => slider(c, &mut r, true),
        ControlKind::TabStrip => tab_strip(c, &mut r),
        ControlKind::TextBox
        | ControlKind::ComboBox
        | ControlKind::ListBox
        | ControlKind::CheckBox
        | ControlKind::OptionButton
        | ControlKind::ToggleButton => morph(c, &mut r),
        ControlKind::Form | ControlKind::Frame | ControlKind::MultiPage | ControlKind::Page | ControlKind::Other => None,
    };
    if done.is_some()
        && !matches!(c.kind, ControlKind::Image | ControlKind::SpinButton | ControlKind::ScrollBar)
        && let Some((font, align)) = text_props(&mut r)
    {
        (c.font, c.align) = (font, align);
    }
}

/// The bits nearly every control has.
fn various(c: &mut Control, bits: Option<u32>) {
    let Some(b) = bits else { return };
    (c.enabled, c.locked, c.word_wrap, c.multi_line) = (b >> 1 & 1 == 1, b >> 2 & 1 == 1, b >> 23 & 1 == 1, b >> 31 == 1);
}

fn letter(v: Option<u16>) -> Option<char> {
    v.and_then(|v| char::from_u32(u32::from(v))).filter(|c| *c != '\0')
}

fn label(c: &mut Control, all: &mut Reader) -> Option<()> {
    let mut r = all.record(2)?;
    let m = Mask(u64::from(r.u32()?));
    c.fore_color = m.u32(&mut r, 0)?;
    c.back_color = m.u32(&mut r, 1)?;
    various(c, m.u32(&mut r, 2)?);
    let caption = m.len(&mut r, 3)?;
    m.u32(&mut r, 4)?;
    m.u8(&mut r, 6)?;
    m.u32(&mut r, 7)?;
    m.u16(&mut r, 8)?;
    m.u16(&mut r, 9)?;
    m.u16(&mut r, 10)?;
    c.accelerator = letter(m.u16(&mut r, 11)?);
    m.u16(&mut r, 12)?;
    c.caption = r.text(caption)?;
    if m.has(5) {
        (c.width, c.height) = r.size()?;
    }
    pictures(c, all, m.has(10), m.has(12))
}

fn pictures(c: &mut Control, all: &mut Reader, picture: bool, mouse: bool) -> Option<()> {
    if picture {
        c.picture = all.picture()?;
    }
    if mouse {
        all.picture()?;
    }
    Some(())
}

fn button(c: &mut Control, all: &mut Reader) -> Option<()> {
    let mut r = all.record(2)?;
    let m = Mask(u64::from(r.u32()?));
    c.fore_color = m.u32(&mut r, 0)?;
    c.back_color = m.u32(&mut r, 1)?;
    various(c, m.u32(&mut r, 2)?);
    let caption = m.len(&mut r, 3)?;
    m.u32(&mut r, 4)?;
    m.u8(&mut r, 6)?;
    m.u16(&mut r, 7)?;
    c.accelerator = letter(m.u16(&mut r, 8)?);
    m.u16(&mut r, 10)?;
    c.caption = r.text(caption)?;
    if m.has(5) {
        (c.width, c.height) = r.size()?;
    }
    pictures(c, all, m.has(7), m.has(10))
}

fn image(c: &mut Control, all: &mut Reader) -> Option<()> {
    let mut r = all.record(2)?;
    let m = Mask(u64::from(r.u32()?));
    m.u32(&mut r, 3)?;
    c.back_color = m.u32(&mut r, 4)?;
    for bit in [5, 6, 7, 8] {
        m.u8(&mut r, bit)?;
    }
    m.u16(&mut r, 10)?;
    m.u8(&mut r, 11)?;
    various(c, m.u32(&mut r, 13)?);
    m.u16(&mut r, 14)?;
    if m.has(9) {
        (c.width, c.height) = r.size()?;
    }
    pictures(c, all, m.has(10), m.has(14))
}

/// A SpinButton or, with `bar`, a ScrollBar.
fn slider(c: &mut Control, all: &mut Reader, bar: bool) -> Option<()> {
    let mut r = all.record(2)?;
    let m = Mask(u64::from(r.u32()?));
    c.fore_color = m.u32(&mut r, 0)?;
    c.back_color = m.u32(&mut r, 1)?;
    various(c, m.u32(&mut r, 2)?);
    if bar {
        m.u8(&mut r, 4)?;
    }
    c.min = m.i32(&mut r, 5)?.unwrap_or(c.min);
    c.max = m.i32(&mut r, 6)?.unwrap_or(c.max);
    c.value = m.i32(&mut r, 7)?.unwrap_or(0).to_string();
    let next = if bar { 9 } else { 8 };
    m.u32(&mut r, next)?;
    m.u32(&mut r, next + 1)?;
    c.small_change = m.i32(&mut r, next + 2)?.unwrap_or(1);
    if bar {
        c.large_change = m.i32(&mut r, 12)?.unwrap_or(1);
        m.u32(&mut r, 13)?;
        m.u16(&mut r, 14)?;
        m.u32(&mut r, 15)?;
        m.u16(&mut r, 16)?;
    } else {
        m.u32(&mut r, 11)?;
        m.u32(&mut r, 12)?;
        m.u16(&mut r, 13)?;
        m.u8(&mut r, 14)?;
    }
    if m.has(3) {
        (c.width, c.height) = r.size()?;
    }
    Some(())
}

fn tab_strip(c: &mut Control, all: &mut Reader) -> Option<()> {
    let mut r = all.record(2)?;
    let m = Mask(u64::from(r.u32()?));
    c.value = m.i32(&mut r, 0)?.unwrap_or(0).to_string();
    c.back_color = m.u32(&mut r, 1)?;
    c.fore_color = m.u32(&mut r, 2)?;
    let items = m.u32(&mut r, 5)?.unwrap_or(0) as usize;
    m.u8(&mut r, 6)?;
    for bit in [8, 9, 11, 12] {
        m.u32(&mut r, bit)?;
    }
    let tips = m.u32(&mut r, 15)?;
    let names = m.u32(&mut r, 17)?;
    various(c, m.u32(&mut r, 18)?);
    for bit in [20, 21, 22, 23] {
        m.u32(&mut r, bit)?;
    }
    let _ = (tips, names);
    m.u16(&mut r, 24)?;
    if m.has(4) {
        (c.width, c.height) = r.size()?;
    }
    r.align(4);
    let end = r.at.saturating_add(items);
    while r.at < end {
        let n = r.u32()?;
        c.tabs.push(r.text(n)?);
    }
    pictures(c, all, false, m.has(24))
}

/// The controls that share one body: text box, lists, check box, option and toggle buttons.
fn morph(c: &mut Control, all: &mut Reader) -> Option<()> {
    let mut r = all.record(2)?;
    let (low, high) = (r.u32()?, r.u32()?);
    let m = Mask(u64::from(low) | u64::from(high) << 32);
    various(c, m.u32(&mut r, 0)?);
    c.back_color = m.u32(&mut r, 1)?;
    c.fore_color = m.u32(&mut r, 2)?;
    c.max_length = m.i32(&mut r, 3)?.unwrap_or(0);
    m.u8(&mut r, 4)?;
    m.u8(&mut r, 5)?;
    match m.u8(&mut r, 6)? {
        Some(2) => c.kind = ControlKind::ListBox,
        Some(3) => c.kind = ControlKind::ComboBox,
        Some(4) => c.kind = ControlKind::CheckBox,
        Some(5) => c.kind = ControlKind::OptionButton,
        Some(6) => c.kind = ControlKind::ToggleButton,
        Some(7) => (c.kind, c.drop_list) = (ControlKind::ComboBox, true),
        _ => {}
    }
    m.u8(&mut r, 7)?;
    c.password = letter(m.u16(&mut r, 9)?);
    m.u32(&mut r, 10)?;
    let whole = |v: Option<u16>, d: i32| v.map_or(d, |v| i32::from(v.cast_signed()));
    c.bound_column = whole(m.u16(&mut r, 11)?, 1);
    c.text_column = whole(m.u16(&mut r, 12)?, -1);
    c.column_count = whole(m.u16(&mut r, 13)?, 1);
    m.u16(&mut r, 14)?;
    m.u16(&mut r, 15)?;
    for bit in [16, 17, 18, 20] {
        m.u8(&mut r, bit)?;
    }
    c.multi_select = m.u8(&mut r, 21)?.map_or(0, i32::from);
    let value = m.len(&mut r, 22)?;
    let caption = m.len(&mut r, 23)?;
    for bit in [24, 25, 26] {
        m.u32(&mut r, bit)?;
    }
    m.u16(&mut r, 27)?;
    m.u16(&mut r, 28)?;
    c.accelerator = letter(m.u16(&mut r, 29)?);
    let group = m.len(&mut r, 32)?;
    if m.has(8) {
        (c.width, c.height) = r.size()?;
    }
    c.value = r.text(value)?;
    c.caption = r.text(caption)?;
    c.group = r.text(group)?;
    // This one keeps the mouse icon before the picture.
    if m.has(27) {
        all.picture()?;
    }
    pictures(c, all, m.has(28), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the format's records, whose fields are aligned to their own size.
    #[derive(Default)]
    struct W(Vec<u8>);

    impl W {
        fn n(mut self, v: u32, size: usize) -> W {
            while !self.0.len().is_multiple_of(size) {
                self.0.push(0);
            }
            self.0.extend(v.to_le_bytes().iter().take(size));
            self
        }
        fn raw(mut self, b: &[u8]) -> W {
            self.0.extend(b);
            self
        }
        fn text(mut self, t: &str) -> W {
            self.0.extend(t.bytes());
            while !self.0.len().is_multiple_of(4) {
                self.0.push(0);
            }
            self
        }
        fn record(self, major: u8) -> Vec<u8> {
            let mut out = vec![0, major];
            out.extend(u16::try_from(self.0.len()).unwrap().to_le_bytes());
            out.extend(self.0);
            out
        }
    }

    const PACKED: u32 = 1 << 31;

    fn site(name: &str, id: u32, class: u32, size: usize, flags: u32) -> Vec<u8> {
        let mask = 1 | 1 << 2 | 1 << 4 | 1 << 5 | 1 << 6 | 1 << 7 | 1 << 8;
        W::default()
            .n(mask, 4)
            .n(PACKED | u32::try_from(name.len()).unwrap(), 4)
            .n(id, 4)
            .n(flags, 4)
            .n(u32::try_from(size).unwrap(), 4)
            .n(id, 2)
            .n(class, 2)
            .text(name)
            .n(2540, 4)
            .n(1270, 4)
            .record(0)
    }

    fn storage(sites: &[Vec<u8>]) -> Vec<u8> {
        // A caption and a size; BooleanProperties says there is no class table.
        let mut f = W::default().n(1 << 6 | 1 << 10 | 1 << 19, 4).n(0x8004, 4).n(PACKED | 5, 4).n(5080, 4).n(2540, 4).text("Title").record(4);
        let count = u32::try_from(sites.len()).unwrap();
        let body = W::default().raw(&[0, 0x80 | u8::try_from(count).unwrap(), 1]).n(0, 1).raw(&sites.concat()).0;
        f.extend(count.to_le_bytes());
        f.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
        f.extend(body);
        f
    }

    fn bin() -> Vec<u8> {
        let button = [
            W::default().n(1 << 3 | 1 << 5, 4).n(PACKED | 2, 4).text("Go").n(1270, 4).n(635, 4).record(2),
            W::default().n(1 << 1 | 1 << 2 | 1 << 6, 4).n(1, 4).n(200, 4).n(3, 1).record(2),
        ]
        .concat();
        let mask: u64 = 1 << 6 | 1 << 8 | 1 << 22;
        let list = W::default().n(u32::try_from(mask).unwrap(), 4).n(0, 4).n(7, 1).n(PACKED | 3, 4).n(1270, 4).n(635, 4).text("abc").record(2);
        let outer = storage(&[site("cmdGo", 1, 17, button.len(), 0x37), site("Box", 2, 14, 0, 0x23), site("pick", 3, 15, list.len(), 0x33)]);
        let inner = storage(&[site("inside", 1, 21, 0, 0x33)]);
        let o = [button, list].concat();
        let frame = b"VERSION 5.00\r\nBegin {C62A69F0-16DC-11CE-9E98-00AA00574A4F} F \r\n   Caption         =   \"Say \"\"hi\"\"\"\r\n   ClientHeight    =   1800\r\n   ClientWidth     =   3000\r\nEnd\r\n";
        let streams: [(&str, &[u8]); 5] = [("F/\u{3}VBFrame", frame), ("F/f", &outer), ("F/o", &o), ("F/i02/f", &inner), ("F/i02/o", b"")];
        nodalia_cfb::write_streams(nodalia_cfb::Version::V3, &streams).unwrap()
    }

    fn read(bin: &[u8]) -> Vec<Design> {
        CompoundFile::open(bin).map(|cf| read_forms(&cf, 1252, ["F", "Module1"].into_iter())).unwrap_or_default()
    }

    #[test]
    fn a_form_is_read_with_what_is_in_its_frames() {
        let forms = read(&bin());
        let [d] = forms.as_slice() else { panic!("{forms:?}") };
        let names: Vec<(&str, ControlKind, Option<usize>)> = d.controls.iter().map(|c| (c.name.as_str(), c.kind, c.parent)).collect();
        assert_eq!(
            names,
            [
                ("F", ControlKind::Form, None),
                ("cmdGo", ControlKind::CommandButton, Some(0)),
                ("Box", ControlKind::Frame, Some(0)),
                ("inside", ControlKind::Label, Some(2)),
                ("pick", ControlKind::ComboBox, Some(0)),
            ]
        );
        let [form, go, frame, _, pick] = d.controls.as_slice() else { panic!() };
        assert_eq!((form.caption.as_str(), form.width, form.height), ("Say \"hi\"", 150.0, 90.0));
        assert_eq!((go.caption.as_str(), go.left, go.top, go.width, go.height, go.default), ("Go", 72.0, 36.0, 36.0, 18.0, true));
        assert_eq!((go.font.size, go.font.bold, go.align), (10.0, true, 2));
        assert_eq!((frame.caption.as_str(), frame.width), ("Title", 144.0));
        assert_eq!((pick.value.as_str(), pick.drop_list), ("abc", true));
    }

    #[test]
    fn a_damaged_form_never_stops_the_reading() {
        let good = bin();
        for at in 512..good.len() {
            for v in [0u8, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[at] = v;
                let _ = read(&bad);
            }
        }
        let _ = read(&good[..good.len() / 2]);
    }
}
