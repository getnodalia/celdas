//! The Nodalia look of the components of Nodui's own core, for the screens that have moved to it.

use egui::Color32;
use egui::style::WidgetVisuals;
use nodui_kit_core::event::Cursor;
use nodui_kit_core::field::{FieldColors, TextField};
use nodui_kit_core::geometry::{Point, Rect, Size};
use nodui_kit_core::overlay::{OverlayKind, Placement};
use nodui_kit_core::reactive::{Memo, Signal};
use nodui_kit_core::scene::TextStyle as KitStyle;
use nodui_kit_core::scene::{Align as Aligned, Color, Direction, Painter, Paragraph, Stroke, TextStyle};
use nodui_kit_core::view::{
    Align, FrameStyle, PressState, View, button, canvas, column_with, empty, frame, menu_item, number_field, popup, radio, row_with, sized, stack,
    styled_text, toggle, toggle_button, with_cursor,
};

use crate::theme::Tokens;
use celdas_engine::model::PageOrder;

/// The height of a line of a form: a choice, or a box with its label.
pub(crate) const ROW: f32 = 24.0;

/// The width of a box for a short number.
const NUMBER_WIDTH: f32 = 56.0;

/// The height of a box of several lines, and the lines it holds.
pub(crate) const AREA: f32 = 70.0;
const AREA_ROWS: usize = 4;

/// The size of a box for a number that is dragged or written.
pub(crate) const VALUE: Size = Size::new(40.0, 22.0);

/// Between a name and the box beside it.
pub(crate) const BESIDE: f32 = 6.0;

/// The height of the name of a group of choices.
pub(crate) const HEADING: f32 = 21.0;

/// The height of a box of text.
pub(crate) const BOX: f32 = 21.0;

/// The height of a box as high as a widget of the theme's.
pub(crate) const ROW_BOX: f32 = 22.0;

/// The radius of the mark of a choice.
const MARK: f32 = 7.0;

/// Between a mark and its name.
const MARK_GAP: f32 = 4.0;

/// The radius of the dot in the chosen one.
const DOT: f32 = 2.7;

/// The height of a list that drops down, and of each of its entries.
pub(crate) const PICKER: f32 = 22.0;

/// A page of the picture of the page order, the space between two, and the size of all four.
const PAGE: Point = Point::new(22.0, 28.0);
const PAGE_GAP: f32 = 8.0;
pub(crate) const PAGES: Point = Point::new(2.0 * PAGE.x + PAGE_GAP, 2.0 * PAGE.y + PAGE_GAP);

/// The colours and marks of a list that drops down, as the theme draws egui's.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ListLook {
    /// At rest, under the pointer, held down and open.
    button: [WidgetVisuals; 4],
    ground: Color32,
    edge: egui::Stroke,
    corner: f32,
    shadow: egui::Shadow,
    margin: f32,
    between: f32,
    padding: f32,
    picked: Color32,
}

impl ListLook {
    pub fn of(ui: &egui::Ui) -> Self {
        let visuals = ui.visuals();
        let w = &visuals.widgets;
        let spacing = ui.spacing();
        Self {
            button: [w.inactive, w.hovered, w.active, w.open],
            ground: visuals.window_fill,
            edge: visuals.window_stroke,
            corner: f32::from(visuals.menu_corner_radius.nw),
            shadow: visuals.popup_shadow,
            margin: f32::from(spacing.menu_margin.left),
            between: spacing.item_spacing.y,
            padding: spacing.button_padding.x,
            picked: visuals.selection.bg_fill,
        }
    }
}

/// The colours and text size of a form, taken from the theme in force.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub tokens: Tokens,
    pub size: f32,
    /// The colour of the name of a group.
    strong: Color32,
    /// The marks at rest, under the pointer and held down: the same as the theme's, so that a form
    /// looks as it did before it moved.
    marks: [WidgetVisuals; 3],
    /// The ground and the corners of a box of text.
    field: Color32,
    corner: f32,
    /// What chosen text is written in, and over what.
    chosen: Color32,
    picked: Color32,
    /// What a box to search in says it is for.
    weak: Color32,
    /// The text cursor of a box.
    caret: Color32,
}

fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(r, g, b, a)
}

impl Look {
    /// The look in force where `ui` draws.
    pub fn of(ui: &egui::Ui) -> Self {
        let visuals = ui.visuals();
        let w = &visuals.widgets;
        Self {
            tokens: Tokens::get(ui.ctx()),
            size: egui::TextStyle::Body.resolve(ui.style()).size,
            strong: visuals.strong_text_color(),
            marks: [w.inactive, w.hovered, w.active],
            field: visuals.text_edit_bg_color(),
            corner: f32::from(w.inactive.corner_radius.nw),
            chosen: visuals.selection.stroke.color,
            picked: visuals.selection.bg_fill,
            weak: visuals.weak_text_color(),
            caret: visuals.text_cursor.stroke.color,
        }
    }

    fn style(self) -> TextStyle {
        TextStyle::new(self.size).one_line()
    }

    /// A line of text, level with the choices and boxes beside it.
    pub fn text(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.tokens.text));
        sized(None, Some(ROW), row_with(0.0, Align::Center, [sized(Some(0.0), Some(ROW), empty()), words]))
    }

    /// The bold name of a group of choices.
    pub fn heading(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.strong));
        sized(None, Some(HEADING), row_with(0.0, Align::Center, [sized(Some(0.0), Some(HEADING), empty()), words]))
    }

    /// The look of a mark for how the pointer is on it.
    fn mark(self, hovered: bool, pressed: bool) -> WidgetVisuals {
        let [rest, hover, active] = self.marks;
        if pressed {
            active
        } else if hovered {
            hover
        } else {
            rest
        }
    }

    /// One of several choices that exclude each other, with its mark and its name.
    pub fn choice(self, label: &str, value: usize, chosen: Signal<usize>) -> View {
        radio(label, value, chosen, |state, on| {
            let held = state.clone();
            let mark = canvas("", Size::new(2.0 * MARK, ROW), move |painter, size| self.disc(painter, size.height, &held, on.get()));
            self.marked(mark, label, state.focused.clone())
        })
    }

    /// The round mark of a choice, filled in the middle while it is the chosen one.
    fn disc(self, painter: &mut Painter, height: f32, state: &PressState, on: bool) {
        let middle = height / 2.0;
        let visuals = self.mark(state.hovered.get(), state.pressed.get());
        let disc = |painter: &mut Painter, radius: f32, fill: Color32| {
            let area = Rect::new(MARK - radius, middle - radius, MARK + radius, middle + radius);
            painter.fill(area, radius, color(fill));
        };
        let radius = MARK + visuals.expansion;
        let edge = visuals.bg_stroke;
        if edge.width > 0.0 {
            disc(painter, radius + edge.width / 2.0, edge.color);
        }
        disc(painter, radius - edge.width / 2.0, visuals.bg_fill);
        if on {
            disc(painter, DOT, visuals.fg_stroke.color);
        }
    }

    /// A [`choice`](Self::choice) laid out as [`entry`](Self::entry) is: `wide` across and `tall` high.
    pub fn option(self, label: &str, chosen: Signal<usize>, wide: f32, tall: f32) -> View {
        let name: std::rc::Rc<str> = label.into();
        radio(label, 1, chosen, move |state, on| {
            let held = state.clone();
            let mark = canvas("", Size::new(2.0 * MARK, tall), move |painter, size| self.disc(painter, size.height, &held, on.get()));
            let text = styled_text(name.to_string(), TextStyle::new(self.size), color(self.tokens.text));
            let text = sized(Some(wide - 2.0 * MARK - MARK_GAP), None, text);
            let words = row_with(0.0, Align::Center, [sized(Some(0.0), Some(tall), empty()), text]);
            sized(Some(wide), Some(tall), row_with(MARK_GAP, Align::Start, [mark, words]))
        })
    }

    /// A [`button`](Self::button) filled with `fill`, its name in `ink`: the one a dialog is for.
    pub fn accented(mut self, label: &str, size: Size, fill: Color32, ink: Color32, on_press: impl Fn() + 'static) -> View {
        self.picked = fill;
        self.chosen = ink;
        self.button(label, size, None, Signal::new(true), on_press)
    }

    /// A button that shows the chosen one of `options` and drops a list of them all.
    pub fn picker(self, list: ListLook, label: &str, options: Vec<String>, chosen: Signal<usize>, wide: f32) -> View {
        let open = Signal::new(false);
        let options: std::rc::Rc<[String]> = options.into();
        let name = {
            let (label, options, chosen) = (label.to_owned(), options.clone(), chosen.clone());
            move || -> std::rc::Rc<str> { options.get(chosen.get()).map_or_else(|| label.clone(), |o| format!("{label}: {o}")).into() }
        };
        let (show, shown, dropped, at) = (open.clone(), options.clone(), open.clone(), chosen.clone());
        let anchor = button(
            name,
            move || show.set(!show.get()),
            move |state| {
                let face = canvas("", Size::new(wide, PICKER), move |painter, size| {
                    let [rest, hover, active, opened] = list.button;
                    let visuals = if dropped.get() {
                        opened
                    } else if state.pressed.get() {
                        active
                    } else if state.hovered.get() || state.marked.get() {
                        hover
                    } else {
                        rest
                    };
                    let area = Rect::new(0.0, 0.0, size.width, size.height).expand(visuals.expansion);
                    let radius = f32::from(visuals.corner_radius.nw);
                    painter.fill(area, radius, color(visuals.weak_bg_fill));
                    if visuals.bg_stroke.width > 0.0 {
                        painter.border(area, radius, Stroke { width: visuals.bg_stroke.width, color: color(visuals.bg_stroke.color) });
                    }
                    let ink = color(visuals.fg_stroke.color);
                    if let Some(option) = shown.get(at.get()) {
                        self.words(painter, option, list.padding, size.height, ink);
                    }
                    // The triangle egui draws: seven tenths of its square wide, under half as tall.
                    let (middle, centre) = (size.height / 2.0, size.width - list.padding - 7.0);
                    painter.polygon(
                        vec![Point::new(centre - 4.9, middle - 3.15), Point::new(centre + 4.9, middle - 3.15), Point::new(centre, middle + 3.15)],
                        ink,
                    );
                });
                sized(Some(wide), Some(PICKER), face)
            },
        );
        let title = label.to_owned();
        popup(&title, open.clone(), OverlayKind::Menu, Placement::Below, anchor, move || {
            let count = options.len();
            let inner = wide - 2.0 * list.margin;
            let tall = count as f32 * PICKER + count.saturating_sub(1) as f32 * list.between + 2.0 * list.margin;
            let ground = canvas("", Size::new(wide, tall), move |painter, size| {
                let area = Rect::new(0.0, 0.0, size.width, size.height);
                let cast = list.shadow;
                let offset = Point::new(f32::from(cast.offset[0]), f32::from(cast.offset[1]));
                painter.shadow(area, list.corner, offset, f32::from(cast.blur), f32::from(cast.spread), color(cast.color));
                painter.fill(area, list.corner, color(list.ground));
                painter.border(area, list.corner, Stroke { width: list.edge.width, color: color(list.edge.color) });
            });
            let entries = options.iter().enumerate().map(|(place, option)| {
                let (chosen, close, text) = (chosen.clone(), open.clone(), option.clone());
                let now = chosen.clone();
                menu_item(
                    option.as_str(),
                    move || {
                        chosen.set(place);
                        close.set(false);
                    },
                    move |state| {
                        let entry = canvas("", Size::new(inner, PICKER), move |painter, size| {
                            let [rest, hover, ..] = list.button;
                            let taken = now.get() == place;
                            let lit = state.hovered.get() || state.marked.get();
                            let visuals = if lit { hover } else { rest };
                            let area = Rect::new(0.0, 0.0, size.width, size.height);
                            if taken || lit {
                                let fill = if taken { list.picked } else { visuals.weak_bg_fill };
                                painter.fill(area, f32::from(visuals.corner_radius.nw), color(fill));
                            }
                            let ink = if taken { self.chosen } else { visuals.fg_stroke.color };
                            self.words(painter, &text, list.padding, size.height, color(ink));
                        });
                        sized(Some(inner), Some(PICKER), entry)
                    },
                )
            });
            let rows = column_with(list.between, Align::Start, entries);
            // Sized, or the stack takes the whole window and the list drops from its corner.
            let listed = frame(Point::new(list.margin, list.margin), FrameStyle::default(), rows);
            sized(Some(wide), Some(tall), stack(Align::Start, [ground, listed]))
        })
    }

    /// Four pages numbered in the order they print, with the path between them: Page Setup's picture
    /// beside its choices of order.
    pub fn page_order(self, orders: Vec<PageOrder>, chosen: Signal<usize>) -> View {
        let size = Size::new(PAGES.x, PAGES.y);
        canvas("", size, move |painter, _| {
            let t = self.tokens;
            let order = orders.get(chosen.get()).copied().unwrap_or_default();
            let mut path = [Point::default(); 4];
            for (row, col) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (left, top) = (col as f32 * (PAGE.x + PAGE_GAP), row as f32 * (PAGE.y + PAGE_GAP));
                let page = Rect::new(left, top, left + PAGE.x, top + PAGE.y);
                painter.fill(page, 1.0, color(t.paper));
                painter.border(page, 1.0, Stroke { width: 1.0, color: color(t.text_dim) });
                let n = order.index(row, col, 2, 2);
                let number = painter.lay(&Paragraph {
                    text: &(n + 1).to_string(),
                    size: 9.0,
                    face: crate::ink::face(&crate::theme::ui_font(9.0)),
                    wrap_width: f32::INFINITY,
                    align: Aligned::Start,
                    direction: Direction::Auto,
                });
                painter.laid(Point::new(left + 4.0, top + 2.0), 0.0, number, color(t.text));
                if let Some(at) = path.get_mut(n) {
                    *at = Point::new(left + PAGE.x / 2.0 + 2.0, top + PAGE.y / 2.0 + 3.0);
                }
            }
            painter.line(path.to_vec(), Stroke { width: 1.5, color: color(t.accent) });
            // An arrowhead on the last page.
            let [_, _, from, to] = path;
            let (dx, dy) = (to.x - from.x, to.y - from.y);
            let length = dx.hypot(dy);
            if length > 0.0 {
                let (dx, dy) = (dx / length, dy / length);
                let back = Point::new(to.x - dx * 6.0, to.y - dy * 6.0);
                let side = |turn: f32| Point::new(back.x - dy * 3.5 * turn, back.y + dx * 3.5 * turn);
                painter.polygon(vec![to, side(1.0), side(-1.0)], color(t.accent));
            }
        })
    }

    /// A line of text in a canvas, `left` in and halfway down.
    fn words(self, painter: &mut Painter, text: &str, left: f32, height: f32, ink: Color) {
        let words = painter.lay(&Paragraph {
            text,
            size: self.size,
            face: crate::ink::face(&egui::FontId::proportional(self.size)),
            wrap_width: f32::INFINITY,
            align: Aligned::Start,
            direction: Direction::Auto,
        });
        let tall = words.bounds().height();
        painter.laid(Point::new(left, (height - tall) / 2.0), 0.0, words, ink);
    }

    /// A line with a mark before its name, and a ring around it while it has the keyboard.
    fn marked(self, mark: View, label: &str, focused: Signal<bool>) -> View {
        let accent = self.tokens.accent;
        let line = row_with(MARK_GAP, Align::Start, [mark, self.text(label)]);
        let ring = Memo::new(move || FrameStyle {
            stroke: if focused.get() { Stroke { width: 1.0, color: color(accent) } } else { Stroke::default() },
            radius: 4.0,
            ..FrameStyle::default()
        });
        frame(Point::default(), ring, line)
    }

    /// An option that is on or off, with its box and its name.
    pub fn check(self, label: &str, checked: Signal<bool>) -> View {
        toggle(label, checked, |state, on| {
            let (ticked, on) = (state.clone(), on.clone());
            let mark = canvas("", Size::new(2.0 * MARK, ROW), move |painter, size| self.tick(painter, size.height, &ticked, &on));
            self.marked(mark, label, state.focused.clone())
        })
    }

    /// A button, as egui draws it: `size` over, its name in the middle. A `flat` one is bare until
    /// the pointer or the keyboard is on it, and names itself from its left edge; `on` paints it as
    /// the chosen one.
    pub fn button(self, label: &str, size: Size, flat: Option<f32>, on: Signal<bool>, on_press: impl Fn() + 'static) -> View {
        self.pressable(label, size, flat.is_some(), flat, on, move |face| button(label, on_press, face))
    }

    /// A filled button over `fill` with its name from `left`: one that opens a list under it.
    pub fn opener(mut self, label: &str, size: Size, left: f32, fill: Color32, on_press: impl Fn() + 'static) -> View {
        for mark in &mut self.marks {
            mark.weak_bg_fill = fill;
        }
        self.pressable(label, size, false, Some(left), Signal::new(false), move |face| button(label, on_press, face))
    }

    /// How [`button`](Self::button) looks, on whatever `wrap` makes of it.
    fn pressable(
        self,
        label: &str,
        size: Size,
        bare: bool,
        left: Option<f32>,
        on: Signal<bool>,
        wrap: impl FnOnce(Box<dyn FnOnce(PressState) -> View>) -> View,
    ) -> View {
        let name: std::rc::Rc<str> = label.into();
        wrap(Box::new(move |state: PressState| {
            canvas("", size, move |painter, size| {
                let (hovered, held) = (state.hovered.get(), state.pressed.get() || state.marked.get());
                let on = on.get();
                let visuals = self.mark(hovered, held);
                let grow = visuals.expansion;
                let area = |inset: f32| Rect::new(inset - grow, inset - grow, size.width - inset + grow, size.height - inset + grow);
                let round = f32::from(visuals.corner_radius.nw);
                if !bare || hovered || held || on {
                    let edge = visuals.bg_stroke;
                    if edge.width > 0.0 {
                        painter.fill(area(-edge.width / 2.0), round, color(edge.color));
                    }
                    let fill = if on { self.picked } else { visuals.weak_bg_fill };
                    painter.fill(area(edge.width / 2.0), round, color(fill));
                }
                let words = painter.lay(&Paragraph {
                    text: &name,
                    size: self.size,
                    face: crate::ink::face(&egui::FontId::proportional(self.size)),
                    wrap_width: f32::INFINITY,
                    align: Aligned::Start,
                    direction: Direction::Auto,
                });
                let bounds = words.bounds();
                let left = left.unwrap_or((size.width - bounds.width()) / 2.0);
                let at = Point::new(left, (size.height - bounds.height()) / 2.0);
                let ink = if on { self.chosen } else { visuals.fg_stroke.color };
                painter.laid(at, 0.0, words, color(ink));
            })
        }))
    }

    /// A flat [`button`](Self::button) that is one of a row of choices: it says whether it is `on`.
    pub fn choice_of(self, label: &str, size: Size, padding: f32, on: Signal<bool>, on_press: impl Fn() + 'static) -> View {
        self.pressable(label, size, true, Some(padding), on.clone(), move |face| toggle_button(label, on, on_press, face))
    }

    /// A link, as egui draws it: its name in the strong ink, underlined in `line` while the
    /// pointer or the keyboard is on it.
    pub fn link(self, label: &str, size: Size, line: Color32, on_press: impl Fn() + 'static) -> View {
        let name: std::rc::Rc<str> = label.into();
        let width = self.marks[1].fg_stroke.width;
        let link = button(label, on_press, move |state| {
            canvas("", size, move |painter, size| {
                let words = painter.lay(&Paragraph {
                    text: &name,
                    size: self.size,
                    face: crate::ink::face(&egui::FontId::proportional(self.size)),
                    wrap_width: f32::INFINITY,
                    align: Aligned::Start,
                    direction: Direction::Auto,
                });
                let bounds = words.bounds();
                let top = (size.height - bounds.height()) / 2.0;
                if state.hovered.get() || state.marked.get() {
                    let under = top + bounds.height() - width / 2.0;
                    painter.fill(Rect::new(0.0, under - width / 2.0, bounds.width(), under + width / 2.0), 0.0, color(line));
                }
                painter.laid(Point::new(0.0, top), 0.0, words, color(self.strong));
            })
        });
        with_cursor(Cursor::Hand, link)
    }

    /// A tick box of a list, as egui draws it: `wide` across and `tall` high, its name on as many
    /// lines as it takes, with a dash while `mixed`.
    pub fn entry(self, label: &str, checked: Signal<bool>, mixed: Signal<bool>, wide: f32, tall: f32) -> View {
        let name: std::rc::Rc<str> = label.into();
        toggle(label, checked, move |state, on| {
            let mixed = mixed.clone();
            let mark = canvas("", Size::new(2.0 * MARK, tall), move |painter, size| {
                self.tick(painter, size.height, &state, &on);
                if mixed.get() && !on.get() {
                    let middle = size.height / 2.0;
                    let pen = self.mark(state.hovered.get(), state.pressed.get()).fg_stroke;
                    let dash = [Point::new(3.0, middle), Point::new(11.0, middle)];
                    painter.line(dash.to_vec(), Stroke { width: pen.width, color: color(pen.color) });
                }
            });
            let text = styled_text(name.to_string(), TextStyle::new(self.size), color(self.tokens.text));
            let text = sized(Some(wide - 2.0 * MARK - MARK_GAP), None, text);
            let words = row_with(0.0, Align::Center, [sized(Some(0.0), Some(tall), empty()), text]);
            sized(Some(wide), Some(tall), row_with(MARK_GAP, Align::Start, [mark, words]))
        })
    }

    /// The triangle of a year or a month, pointing down while what it holds is listed.
    pub fn triangle(self, open: bool, wide: f32, tall: f32, state: PressState) -> View {
        canvas("", Size::new(wide, tall), move |painter, size| {
            let visuals = self.mark(state.hovered.get(), state.pressed.get());
            let sign = if open { "⏷" } else { "⏵" };
            let words = painter.lay(&Paragraph {
                text: sign,
                size: self.size,
                face: crate::ink::face(&egui::FontId::proportional(self.size)),
                wrap_width: f32::INFINITY,
                align: Aligned::Start,
                direction: Direction::Auto,
            });
            let area = words.bounds();
            let at = Point::new((size.width - area.width()) / 2.0, (size.height - area.height()) / 2.0);
            painter.laid(at, 0.0, words, color(visuals.fg_stroke.color));
        })
    }

    /// The box of an option, halfway down `height`, ticked while `on`.
    fn tick(self, painter: &mut Painter, height: f32, state: &PressState, on: &Signal<bool>) {
        let top = height / 2.0 - MARK;
        let visuals = self.mark(state.hovered.get(), state.pressed.get());
        let grow = visuals.expansion;
        let area = |inset: f32| Rect::new(inset - grow, top + inset - grow, 2.0 * MARK - inset + grow, top + 2.0 * MARK - inset + grow);
        let edge = visuals.bg_stroke;
        if edge.width > 0.0 {
            painter.fill(area(-edge.width / 2.0), 4.0, color(edge.color));
        }
        painter.fill(area(edge.width / 2.0), 4.0, color(visuals.bg_fill));
        if on.get() {
            let tick = [Point::new(3.0, top + 7.0), Point::new(7.0, top + 11.0), Point::new(11.0, top + 3.0)];
            painter.line(tick.to_vec(), Stroke { width: visuals.fg_stroke.width, color: color(visuals.fg_stroke.color) });
        }
    }

    /// A one-line box of text `wide` across, shaped and coloured as the theme's own.
    pub fn line(self, label: &str, text: Signal<String>, wide: f32, first: bool) -> View {
        self.boxed(label, text, wide, first, None, 0, "")
    }

    /// A box to search in, `size` over, that says what it is for while it is empty.
    pub fn search(self, hint: &str, text: Signal<String>, size: Size) -> View {
        sized(Some(size.width), Some(size.height), self.boxed(hint, text, size.width, true, None, 0, hint))
    }

    /// A box like [`search`](Self::search) that waits to be clicked.
    pub fn reply(self, hint: &str, text: Signal<String>, size: Size) -> View {
        sized(Some(size.width), Some(size.height), self.boxed(hint, text, size.width, false, None, 0, hint))
    }

    /// A box for a text of several lines, [`AREA`] high.
    pub fn area(self, label: &str, text: Signal<String>, wide: f32, first: bool) -> View {
        self.boxed(label, text, wide, first, None, AREA_ROWS, "")
    }

    /// A box for a password: dots, until `shown` is ticked.
    pub fn password(self, label: &str, text: Signal<String>, wide: f32, shown: Signal<bool>) -> View {
        self.boxed(label, text, wide, false, Some(shown), 0, "")
    }

    #[allow(clippy::too_many_arguments)]
    fn boxed(self, label: &str, text: Signal<String>, wide: f32, first: bool, shown: Option<Signal<bool>>, rows: usize, hint: &str) -> View {
        self.field_of(label, text, wide, first, shown, rows, hint, !hint.is_empty())
    }

    /// A box of a pane, holding its text where egui does: [`ROW_BOX`] high.
    pub fn pane_box(self, label: &str, text: Signal<String>, wide: f32) -> View {
        self.field_of(label, text, wide, false, None, 0, "", true)
    }

    /// A [`pane_box`](Self::pane_box) that has the keyboard when it appears, if `first`.
    pub fn dialog_box(self, label: &str, text: Signal<String>, wide: f32, first: bool) -> View {
        self.field_of(label, text, wide, first, None, 0, "", true)
    }

    /// What the boxes are made of. A `roomy` one is higher and holds its text further in.
    #[allow(clippy::too_many_arguments)]
    fn field_of(
        self,
        label: &str,
        text: Signal<String>,
        wide: f32,
        first: bool,
        shown: Option<Signal<bool>>,
        rows: usize,
        hint: &str,
        roomy: bool,
    ) -> View {
        let t = self.tokens;
        let field = TextField::new(text)
            .label(label)
            .hint(hint.to_string())
            .style(self.style())
            .colors(FieldColors {
                text: color(t.text),
                hint: color(if hint.is_empty() { t.text_dim } else { self.weak }),
                selection: color(t.accent_soft),
                selected_text: Some(color(self.chosen)),
                caret: color(self.caret),
            })
            .padding(Point::new(if roomy { 5.5 } else { 4.0 }, 2.0));
        let field = if first { field.autofocus() } else { field };
        let field = if rows > 0 { field.many_lines(rows) } else { field };
        let field = match shown {
            Some(shown) => field.masked(Memo::new(move || !shown.get())),
            None => field,
        };
        let field = field.view_with(move |state| {
            let style = Memo::new(move || FrameStyle {
                fill: color(self.field),
                stroke: if state.marked.get() { Stroke { width: 1.0, color: color(t.accent) } } else { Stroke::default() },
                radius: self.corner,
            });
            frame(Point::default(), style, empty())
        });
        sized(
            Some(wide),
            Some(if rows > 0 {
                AREA
            } else if roomy {
                ROW_BOX
            } else {
                BOX
            }),
            field,
        )
    }

    /// A name with a number beside it, that is dragged, stepped or written.
    pub fn value(self, name: &str, value: Signal<f64>, first: bool, separator: char, wide: f32) -> View {
        let t = self.tokens;
        let field =
            number_field(value).label(name).speed(0.5).decimal_separator(separator).style(self.style()).size(Size::new(wide, VALUE.height)).colors(
                FieldColors {
                    text: color(t.text),
                    hint: color(t.text_dim),
                    selection: color(t.accent_soft),
                    selected_text: Some(color(self.chosen)),
                    caret: color(t.text),
                },
            );
        let field = if first { field.autofocus() } else { field };
        let field = field.view_with(move |state| {
            let style = Memo::new(move || {
                let visuals = self.mark(state.hovered.get(), state.pressed.get());
                let written = state.marked.get();
                FrameStyle {
                    fill: color(if written { self.field } else { visuals.weak_bg_fill }),
                    stroke: if written {
                        Stroke { width: 1.0, color: color(t.accent) }
                    } else {
                        Stroke { width: visuals.bg_stroke.width, color: color(visuals.bg_stroke.color) }
                    },
                    radius: self.corner,
                }
            });
            frame(Point::default(), style, empty())
        });
        let words = styled_text(name, self.style(), color(t.text));
        let words = row_with(0.0, Align::Center, [sized(Some(0.0), Some(VALUE.height), empty()), words]);
        row_with(BESIDE, Align::Start, [words, field])
    }

    /// A remark in small letters.
    pub fn note(self, text: &str, small: f32) -> View {
        let words = styled_text(text, KitStyle { size: small, ..self.style() }, color(self.tokens.text));
        sized(None, Some(ROW), row_with(0.0, Align::Center, [sized(Some(0.0), Some(ROW), empty()), words]))
    }

    /// The name over a box.
    pub fn caption(self, text: &str) -> View {
        let words = styled_text(text, self.style(), color(self.tokens.text));
        sized(None, Some(HEADING), row_with(0.0, Align::Center, [sized(Some(0.0), Some(HEADING), empty()), words]))
    }

    /// A box for a whole number of up to `digits` figures.
    pub fn number(self, label: &str, text: Signal<String>, digits: usize) -> View {
        let t = self.tokens;
        let field = TextField::new(text)
            .label(label)
            .style(self.style())
            .colors(FieldColors {
                text: color(t.text),
                hint: color(t.text_dim),
                selection: color(t.accent_soft),
                selected_text: Some(color(self.chosen)),
                caret: color(t.text),
            })
            .padding(Point::new(6.0, 3.0))
            .limit(digits)
            .view_with(|state| {
                let style = Memo::new(move || FrameStyle {
                    fill: color(t.input_bg),
                    stroke: Stroke { width: 1.0, color: color(if state.marked.get() { t.accent } else { t.input_border }) },
                    radius: 6.0,
                });
                frame(Point::default(), style, empty())
            });
        sized(Some(NUMBER_WIDTH), Some(ROW), field)
    }
}

/// The height of an entry of a menu, the space between entries, and of the line between groups.
const ENTRY: f32 = 22.0;
const MENU_GAP: f32 = 4.0;
const SEPARATOR: f32 = 6.0;

/// The space at each side of an entry's name.
const ENTRY_PADDING: f32 = 6.0;

/// How a menu is drawn: kept while it is open, and built again when what it shows changes.
pub(crate) struct OwnMenu {
    host: nodui_kit_egui::Host,
    /// The name of the menu, its entries, how wide they are at least, and whether they light up.
    built: (&'static str, Vec<Option<String>>, [f32; 2], bool),
    look: [WidgetVisuals; 3],
    line: egui::Stroke,
    size: egui::Vec2,
    picked: Signal<usize>,
    shown: (egui::ViewportId, u64),
}

/// Nothing was chosen.
const NONE: usize = usize::MAX;

/// A menu of entries, drawn and worked by Nodui's own components inside the popup `ui` draws.
/// `None` is a line between groups. `widths` are the narrowest the menu and an entry may be, and
/// with `lights` an entry is highlighted under the pointer. Returns the place of the entry chosen.
pub(crate) fn menu(
    slot: &mut Option<OwnMenu>,
    ui: &mut egui::Ui,
    name: &'static str,
    entries: &[Option<String>],
    widths: [f32; 2],
    lights: bool,
) -> Option<usize> {
    let widgets = &ui.visuals().widgets;
    let look = [widgets.inactive, widgets.hovered, widgets.active];
    let line = widgets.noninteractive.bg_stroke;
    let built = (name, entries.to_vec(), widths, lights);
    let fresh = slot.as_ref().is_some_and(|m| m.built == built && m.look == look && m.line == line && still_shown(ui, m.shown));
    if !fresh {
        *slot = Some(OwnMenu::new(ui, built, look, line));
    }
    let kept = slot.as_mut()?;
    kept.shown = this_pass(ui);
    kept.host.show(ui, kept.size);
    let picked = kept.picked.get();
    (picked != NONE).then(|| {
        kept.picked.set(NONE);
        picked
    })
}

impl OwnMenu {
    fn new(ui: &egui::Ui, built: (&'static str, Vec<Option<String>>, [f32; 2], bool), look: [WidgetVisuals; 3], line: egui::Stroke) -> Self {
        let (_, entries, [narrowest, entry_narrowest], lights) = &built;
        let (narrowest, entry_narrowest, lights) = (*narrowest, *entry_narrowest, *lights);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let widths: Vec<f32> = entries
            .iter()
            .map(|entry| {
                entry.as_ref().map_or(0.0, |text| {
                    let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.clone(), font.clone(), Color32::WHITE));
                    entry_narrowest.max(galley.size().x + 2.0 * ENTRY_PADDING)
                })
            })
            .collect();
        let wide = widths.iter().copied().fold(narrowest, f32::max);
        let picked = Signal::new(NONE);
        let mut height = 0.0;
        let rows: Vec<View> = entries
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(at, (entry, &width))| {
                height += if entry.is_some() { ENTRY } else { SEPARATOR } + if at == 0 { 0.0 } else { MENU_GAP };
                match entry {
                    Some(text) => {
                        let (chosen, shown) = (picked.clone(), text.clone());
                        let font = font.clone();
                        menu_item(
                            text.as_str(),
                            move || chosen.set(at),
                            move |state| {
                                let entry = canvas("", Size::new(width, ENTRY), move |painter, size| {
                                    let [rest, hover, active] = look;
                                    let visuals = if state.pressed.get() {
                                        active
                                    } else if state.hovered.get() {
                                        hover
                                    } else {
                                        rest
                                    };
                                    if lights && (state.pressed.get() || state.hovered.get()) {
                                        let area = Rect::new(0.0, 0.0, size.width, size.height);
                                        let radius = f32::from(visuals.corner_radius.nw);
                                        painter.fill(area, radius, color(visuals.weak_bg_fill));
                                        let edge = visuals.bg_stroke;
                                        if edge.width > 0.0 {
                                            painter.border(area, radius, Stroke { width: edge.width, color: color(edge.color) });
                                        }
                                    }
                                    let words = painter.lay(&Paragraph {
                                        text: &shown,
                                        size: font.size,
                                        face: crate::ink::face(&font),
                                        wrap_width: f32::INFINITY,
                                        align: Aligned::Start,
                                        direction: Direction::Auto,
                                    });
                                    let tall = words.bounds().height();
                                    let at = Point::new(ENTRY_PADDING, (size.height - tall) / 2.0);
                                    painter.laid(at, 0.0, words, color(visuals.fg_stroke.color));
                                });
                                sized(Some(width), Some(ENTRY), entry)
                            },
                        )
                    }
                    None => {
                        let rule = canvas("", Size::new(wide, SEPARATOR), move |painter, size| {
                            let y = size.height / 2.0;
                            let pen = Stroke { width: line.width, color: color(line.color) };
                            painter.line(vec![Point::new(0.0, y), Point::new(size.width, y)], pen);
                        });
                        sized(Some(wide), Some(SEPARATOR), rule)
                    }
                }
            })
            .collect();
        let host = nodui_kit_egui::Host::new(column_with(MENU_GAP, Align::Start, rows));
        Self { host, built, look, line, size: egui::vec2(wide, height), picked, shown: (egui::ViewportId::ROOT, 0) }
    }
}

/// Whether a view built for this look and language in that pass can be shown again, or the dialog
/// has been closed and opened since.
pub(crate) fn still_shown(ui: &egui::Ui, shown: (egui::ViewportId, u64)) -> bool {
    shown.0 == ui.ctx().viewport_id() && ui.ctx().cumulative_pass_nr().saturating_sub(shown.1) <= 1
}

/// The window and pass in force, to hand to [`still_shown`] later.
pub(crate) fn this_pass(ui: &egui::Ui) -> (egui::ViewportId, u64) {
    (ui.ctx().viewport_id(), ui.ctx().cumulative_pass_nr())
}
