//! Widgets as an app writes its own: they fill, frame and write text, and name no part. Where
//! shapes are drawn, the library recognises the buttons, choices, switches, fields, rows, lines, tick
//! boxes, scrollbars and cards here; the drawing at the bottom it leaves alone.

use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Cx, Flags, Id, Styled, Ui, View, Widget};
use qxtui::render::{Shape, TextStyle};
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use qxtui::widgets::Container;
use qxtui::{Color, Point, Rect, Size};

/// A page of them, in `parent`.
pub fn page<A: App>(ui: &mut Ui<A>, parent: Id<Container>) -> Id<Container> {
    let page = ui.add(parent, Container::column().gap(1).grow(1.0));
    let bar = ui.add(page, Container::row().height(1).gap(2));
    ui.add(bar, Press("Save").width(8));
    ui.add(bar, Press("Run ▾").width(9));
    ui.add(bar, Tools::default().grow(1.0));
    ui.add(page, Modes::default().height(1));
    ui.add(page, Entry::default().height(3));
    ui.add(page, Rule.height(1));
    let middle = ui.add(page, Container::row().grow(1.0));
    ui.add(middle, Rows::default().grow(1.0).styled(|s| s.min_width = Some(20)));
    ui.add(middle, Rail.width(1));
    ui.add(middle, Choices::default().width(24));
    ui.add(middle, Card.grow(1.0));
    ui.add(page, Drawing.height(3));
    page
}

fn plain(fg: Color) -> TextStyle {
    TextStyle { fg, ..TextStyle::default() }
}

/// The ground of something to press, and that with the pointer on it.
fn raised(canvas: &Canvas<'_>, hover: bool) -> Color {
    let theme = canvas.theme();
    if hover { theme.dim } else { theme.faint }
}

/// One button.
struct Press(&'static str);

impl Styled for Press {}

impl<A: App> Widget<A> for Press {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let bg = raised(canvas, cx.hovered());
        let fg = canvas.theme().title;
        canvas.fill(bg);
        let at = (canvas.size().w - self.0.chars().count() as i32) / 2;
        canvas.text(at, 0, self.0, TextStyle { fg, bg, bold: cx.focused() });
    }
}

const TOOLS: [&str; 3] = [" Build ", " Test ", " Lint "];

/// Several buttons in one widget.
#[derive(Default)]
struct Tools {
    last: Option<usize>,
}

impl Tools {
    fn at(x: i32) -> Option<usize> {
        let mut from = 0;
        TOOLS.iter().position(|name| {
            let own = from..from + name.len() as i32;
            from = own.end + 2;
            own.contains(&x)
        })
    }
}

impl Styled for Tools {}

impl<A: App> Widget<A> for Tools {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let (text, accent) = (canvas.theme().text, canvas.theme().accent);
        canvas.fill(Color::DEFAULT);
        let rect = cx.rect();
        let over = cx.pointer().filter(|_| cx.hovered()).and_then(|at| Self::at(at.x - rect.x));
        let mut x = 0;
        for (at, name) in TOOLS.iter().enumerate() {
            let bg = raised(canvas, over == Some(at));
            let fg = if self.last == Some(at) { accent } else { text };
            canvas.text(x, 0, name, TextStyle { fg, bg, bold: false });
            x += name.len() as i32 + 2;
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            cx.ui.repaint();
        }
        false
    }

    fn click(&mut self, cx: &mut Cx<'_, A, ()>, at: Point) {
        self.last = Self::at(at.x);
        cx.ui.repaint();
    }
}

/// Something to type into, with a block for its caret.
#[derive(Default)]
struct Entry {
    text: String,
}

impl Styled for Entry {}

impl<A: App> Widget<A> for Entry {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, dim, well, light) = (theme.text, theme.dim, theme.faint, theme.title);
        canvas.fill(Color::DEFAULT);
        canvas.text(1, 1, "Name", plain(dim));
        let (x, w) = (8, (canvas.size().w - 10).min(28));
        if w < 4 {
            return;
        }
        let on = |fg| TextStyle { fg, bg: well, bold: false };
        canvas.text(x, 1, &" ".repeat(w as usize), on(text));
        let shown = self.text.chars().count().min(w as usize - 3);
        let skipped = self.text.chars().count() - shown;
        let end: String = self.text.chars().skip(skipped).collect();
        if end.is_empty() && !cx.focused() {
            canvas.text(x + 1, 1, "click and type", on(dim));
        }
        canvas.text(x + 1, 1, &end, on(text));
        if cx.focused() {
            canvas.text(x + 1 + shown as i32, 1, " ", TextStyle { bg: light, ..on(text) });
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, ()>, key: &KeyEvent) -> bool {
        match key.key {
            Key::Char if !key.ch.is_control() => self.text.push(key.ch),
            Key::Space => self.text.push(' '),
            Key::Backspace => _ = self.text.pop(),
            _ => return false,
        }
        cx.ui.repaint();
        true
    }
}

/// From side to side.
struct Rule;

impl Styled for Rule {}

impl<A: App> Widget<A> for Rule {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let line = "─".repeat(canvas.size().w.max(0) as usize);
        canvas.text(0, 0, &line, plain(canvas.theme().border));
    }
}

/// One column between two panes.
struct Rail;

impl Styled for Rail {}

impl<A: App> Widget<A> for Rail {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let style = plain(canvas.theme().border);
        for y in 0..canvas.size().h {
            canvas.text(0, y, "│", style);
        }
    }
}

const FILES: [(&str, u32); 6] = [
    ("▾ src", 0),
    ("  main.rs", 2),
    ("  own.rs", 14),
    ("▸ docs", 0),
    ("▸ tests", 3),
    ("  notes", 0),
];

/// A list with a bar on its current row, and a count beside some.
#[derive(Default)]
struct Rows {
    current: i32,
}

impl Styled for Rows {}

impl<A: App> Widget<A> for Rows {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, title, accent, border) = (theme.text, theme.title, theme.accent, theme.border);
        let faint = theme.faint;
        canvas.fill(Color::DEFAULT);
        let (rect, w) = (cx.rect(), canvas.size().w);
        let over = cx.pointer().filter(|_| cx.hovered()).map(|at| at.y - rect.y);
        for (y, (name, count)) in (0..canvas.size().h).zip(FILES) {
            let current = y == self.current;
            let bg = if current || over == Some(y) { faint } else { Color::DEFAULT };
            let style = TextStyle { fg: if current { title } else { text }, bg, bold: false };
            canvas.text(0, y, &" ".repeat(w.max(0) as usize), style);
            if current {
                canvas.text(0, y, "▌", TextStyle { fg: accent, ..style });
            }
            let mut room = w - 3;
            if count > 0 {
                let count = format!(" {count} ");
                let at = w - 2 - count.len() as i32;
                canvas.text(at, y, &count, TextStyle { bg: border, ..style });
                room = at - 4;
            }
            let name: String = name.chars().take(room.max(0) as usize).collect();
            canvas.text(2, y, &name, style);
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            cx.ui.repaint();
        }
        false
    }

    fn click(&mut self, cx: &mut Cx<'_, A, ()>, at: Point) {
        if (0..FILES.len() as i32).contains(&at.y) {
            self.current = at.y;
        }
        cx.ui.repaint();
    }

    fn click_element(&self, _cx: &View<'_, A>, at: Point) -> u64 {
        at.y as u64
    }

    fn key(&mut self, cx: &mut Cx<'_, A, ()>, key: &KeyEvent) -> bool {
        let step = match key.key {
            Key::Up => -1,
            Key::Down => 1,
            _ => return false,
        };
        self.current = (self.current + step).clamp(0, FILES.len() as i32 - 1);
        cx.ui.repaint();
        true
    }
}

const CHOICES: [&str; 14] = [
    "Wrap long lines",
    "Show blanks",
    "Number the rows",
    "Save on leaving",
    "Check spelling",
    "Fold by indent",
    "Follow the file",
    "Mark changes",
    "Sort by name",
    "Hide ignored",
    "Trim line ends",
    "Blink the caret",
    "Ring the bell",
    "Ask on quitting",
];

/// Things to tick, under a scrollbar made of characters.
#[derive(Default)]
struct Choices {
    ticked: [bool; CHOICES.len()],
    /// The one clicked last, which has the mark.
    last: Option<usize>,
    top: i32,
}

impl Choices {
    /// How far down it goes in `h` rows.
    fn end(h: i32) -> i32 {
        (CHOICES.len() as i32 - h).max(0)
    }
}

impl Styled for Choices {}

impl<A: App> Widget<A> for Choices {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, dim, faint, accent) = (theme.text, theme.dim, theme.faint, theme.accent);
        let glide = theme.shapes.glide;
        let Size { w, h } = canvas.size();
        canvas.fill(Color::DEFAULT);
        self.top = self.top.clamp(0, Self::end(h));
        // all but the scrollbar
        canvas.scrolls(Rect::new(0, 0, w - 2, h), self.top);
        if let Some(last) = self.last {
            let y = last as i32 - self.top;
            canvas.shape(Shape {
                area: Rect::new(0, y, 1, 1),
                inset: [2, 2, 10, 2],
                radius: 2,
                fill: accent,
                // drawn instead of the cell's bar, where there are shapes
                blocks: Some(accent),
                // in this time it goes to its new place, where the terminal can
                fade: glide,
                glides: Some(1),
                ..Shape::default()
            });
            canvas.text(0, y, "▎", plain(accent));
        }
        let shown = CHOICES.iter().zip(self.ticked).skip(self.top as usize);
        for (y, (name, ticked)) in (0..h).zip(shown) {
            canvas.text(1, y, if ticked { "[x]" } else { "[ ]" }, plain(text));
            canvas.text(5, y, name, plain(text));
        }
        let end = Self::end(h);
        if end == 0 {
            return;
        }
        let thumb = (h * h / CHOICES.len() as i32).max(1);
        let from = (h - thumb) * self.top / end;
        for y in 0..h {
            let held = (from..from + thumb).contains(&y);
            let (cell, fg) = if held { ("█", dim) } else { ("│", faint) };
            canvas.text(w - 2, y, "  ", plain(text));
            canvas.text(w - 1, y, cell, plain(fg));
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, ()>, event: &MouseEvent) -> bool {
        match event.kind {
            MouseKind::WheelUp => self.top -= 1,
            MouseKind::WheelDown => self.top += 1,
            _ => return false,
        }
        cx.ui.repaint();
        true
    }

    fn click(&mut self, cx: &mut Cx<'_, A, ()>, at: Point) {
        let at = (self.top + at.y) as usize;
        if let Some(ticked) = self.ticked.get_mut(at) {
            *ticked = !*ticked;
            self.last = Some(at);
        }
        cx.ui.repaint();
    }

    fn click_element(&self, _cx: &View<'_, A>, at: Point) -> u64 {
        (self.top + at.y) as u64
    }
}

const MODES: [&str; 3] = [" List ", " Grid ", " Board "];
/// Where the switch beside them begins.
const SWITCH: i32 = 29;

/// One of a few modes on one ground, and a switch with rounded ends.
#[derive(Default)]
struct Modes {
    chosen: usize,
    wraps: bool,
}

impl Modes {
    /// The mode at column `x`.
    fn mode(x: i32) -> Option<usize> {
        let mut end = 0;
        MODES.iter().position(|label| {
            end += label.len() as i32;
            x < end
        })
    }
}

impl Styled for Modes {}

impl<A: App> Widget<A> for Modes {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, faint, accent) = (theme.text, theme.faint, theme.accent);
        let ink = canvas.ink_on(accent);
        let mut x = 0;
        for (i, label) in MODES.into_iter().enumerate() {
            let (fg, bg) = if i == self.chosen { (ink, accent) } else { (text, faint) };
            canvas.text(x, 0, label, TextStyle { fg, bg, ..TextStyle::default() });
            x += label.len() as i32;
        }
        canvas.text(SWITCH - 6, 0, "Wrap", plain(text));
        let (bg, knob) = if self.wraps { (accent, "  ●") } else { (faint, "●  ") };
        canvas.text(SWITCH, 0, "▐", plain(bg));
        canvas.text(SWITCH + 1, 0, knob, TextStyle { fg: text, bg, ..TextStyle::default() });
        canvas.text(SWITCH + 4, 0, "▌", plain(bg));
    }

    fn click(&mut self, cx: &mut Cx<'_, A, ()>, at: Point) {
        if let Some(mode) = Modes::mode(at.x) {
            self.chosen = mode;
        } else if (SWITCH - 6..SWITCH + 5).contains(&at.x) {
            self.wraps = !self.wraps;
        }
        cx.ui.repaint();
    }

    fn click_element(&self, _cx: &View<'_, A>, at: Point) -> u64 {
        Modes::mode(at.x).unwrap_or(MODES.len()) as u64
    }
}

/// A frame with a title, and a count in its lower edge.
struct Card;

impl Styled for Card {}

impl<A: App> Widget<A> for Card {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (border, title, text, dim) = (theme.border, theme.title, theme.text, theme.dim);
        let Size { w, h } = canvas.size();
        canvas.fill(Color::DEFAULT);
        if w < 12 || h < 3 {
            return;
        }
        let across = "─".repeat(w as usize - 2);
        canvas.text(0, 0, &format!("╭{across}╮"), plain(border));
        canvas.text(0, h - 1, &format!("╰{across}╯"), plain(border));
        for y in 1..h - 1 {
            canvas.text(0, y, "│", plain(border));
            canvas.text(w - 1, y, "│", plain(border));
        }
        canvas.text(2, 0, " Card ", plain(title));
        canvas.text(w - 7, h - 1, " 1/3 ", plain(dim));
        canvas.wrapped(2, 1, w - 4, "Written by hand, box characters and all.", plain(text), h - 2);
    }
}

/// Boxes, a graph and a marked word: these are text, and stay it.
struct Drawing;

impl Styled for Drawing {}

impl<A: App> Widget<A> for Drawing {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (dim, faint) = (theme.dim, theme.faint);
        let lines = [
            "┌────┐  ┌─────┐  ● main",
            "│ in ├─>│ out │  ├─╮     ▁▂▅▇▅▂",
            "└────┘  └─────┘  ● ● a  marked",
        ];
        for (y, line) in (0..).zip(lines) {
            canvas.text(1, y, line, plain(dim));
        }
        canvas.text(25, 2, "marked", TextStyle { fg: dim, bg: faint, bold: false });
    }
}
