//! A window over the screen: a title, lines of text, a body of its own and a row of buttons.

use std::cell::Cell as Kept;

use crate::core::canvas::{Canvas, Part, PartState, Sign, TITLE};
use crate::core::{App, Cx, Flags, Overlay, OverlayKind, View, Widget};
use crate::render::TextStyle;
use crate::render::text::ellipsize;
use crate::terminal::PointerShape;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::{card, extent};
use crate::{Color, Point, Rect, Size};

/// What a [`Modal`] shows around its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backdrop {
    /// The app as it is: a window floating over it.
    None,
    /// Nothing.
    Clear,
    /// A dark layer.
    #[default]
    Dim,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalEvent {
    /// A button was clicked, or its digit typed; counted from 0. The modal stays open.
    Chip(usize),
    /// Closed with Esc or its "x".
    Dismissed,
    /// Dragged by its title bar and let go.
    Moved,
}

type Fit<A> = Box<dyn Fn(&View<'_, A>) -> Size>;

/// A window opened with [`Ui::open`](crate::core::Ui::open). With a backdrop it is modal: it
/// takes every press, and every key the focused widget inside it leaves; Tab and Shift+Tab go
/// round the widgets inside it. Without one it floats, and only its own keys are its.
///
/// Its first child is its body, placed between the lines and the buttons once
/// [`Modal::body_rows`] or [`Modal::fit_body`] asks for room.
///
/// Enter presses [`Modal::main`], the first button unless set: a dialog that destroys
/// something sets it to the safe one.
pub struct Modal<A: App> {
    pub title: String,
    pub lines: Vec<String>,
    /// Buttons, each with the digit that presses it: 1 to 9.
    pub chips: Vec<String>,
    /// The button that is filled and Enter presses; Left and Right move it.
    pub main: usize,
    /// No key presses a button, and none is numbered or filled: for a window that asks for
    /// whatever key comes next.
    pub chips_by_pointer: bool,
    pub backdrop: Backdrop,
    /// The rows the body gets.
    pub body_rows: i32,
    /// The size the body wants: the box grows and shrinks with it, from its top left corner,
    /// until a resize sets its size.
    pub fit_body: Option<Fit<A>>,
    /// Draws the border in the accent colour while the keyboard is in the body.
    pub highlight_focus: bool,
    /// Where the box is from the middle of the screen.
    pub offset: Point,
    /// The box's size, instead of what its content asks for.
    pub force_width: Option<i32>,
    pub force_height: Option<i32>,
    /// The whole screen, until cleared.
    pub maximized: bool,
    /// A floating one that takes no key at all, not even Esc or a digit.
    pub pass_keys: bool,
    /// A press beside the box closes it.
    pub outside_closes: bool,
    /// The size of the first box that fitted its body: offsets are counted from where that
    /// one was centred, so the corner stays put as it grows.
    first_fit: (Kept<Option<i32>>, Kept<Option<i32>>),
    hover_chip: Option<usize>,
    hover_close: bool,
    pressed_chip: Option<usize>,
    /// The button that pressed it is down still.
    held: bool,
    pressed_close: bool,
    /// While dragged by the title: where in the box it is held.
    grab: Option<Point>,
}

impl<A: App> Modal<A> {
    /// A dimming modal with the title and nothing in it.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            lines: Vec::new(),
            chips: Vec::new(),
            main: 0,
            chips_by_pointer: false,
            backdrop: Backdrop::Dim,
            body_rows: 0,
            fit_body: None,
            highlight_focus: false,
            offset: Point::default(),
            force_width: None,
            force_height: None,
            maximized: false,
            pass_keys: false,
            outside_closes: false,
            first_fit: Default::default(),
            hover_chip: None,
            hover_close: false,
            pressed_chip: None,
            held: false,
            pressed_close: false,
            grab: None,
        }
    }

    pub fn line(mut self, line: impl Into<String>) -> Self {
        self.lines.push(line.into());
        self
    }

    pub fn chip(mut self, label: impl Into<String>) -> Self {
        self.chips.push(label.into());
        self
    }

    pub fn backdrop(mut self, backdrop: Backdrop) -> Self {
        self.backdrop = backdrop;
        self
    }

    fn blocks(&self) -> bool {
        self.backdrop != Backdrop::None
    }

    /// Each button's cells, from the last row of them up: its column in a box `inner` wide,
    /// its row counted from the bottom one, and its width.
    fn chip_places(&self, inner: i32) -> impl Iterator<Item = (i32, i32, i32)> {
        let (mut x, mut row) = (0_i32, 0);
        self.chips.iter().map(move |label| {
            let width = extent(label, true) + 2;
            let need = width + 3;
            if x + need > inner && x > 0 {
                row += 1;
                x = 0;
            }
            let at = x;
            x += need;
            (at + 2, row, width)
        })
    }

    fn chip_rows(&self, inner: i32) -> i32 {
        self.chip_places(inner).last().map_or(0, |(_, row, _)| row + 1)
    }

    /// The buttons stand a blank row above the bottom edge, where that is the look.
    fn chip_rect(boxed: Rect, (x, row, width): (i32, i32, i32), original: bool) -> Rect {
        let under = if original { 2 } else { 3 };
        Rect::new(boxed.x + 2 + x, boxed.bottom() - under - row, width, 1)
    }

    fn chip_at(&self, boxed: Rect, x: i32, y: i32, original: bool) -> Option<usize> {
        self.chip_places(boxed.w - 4)
            .position(|place| Self::chip_rect(boxed, place, original).contains(x, y))
    }

    fn on_close(boxed: Rect, x: i32, y: i32) -> bool {
        y == boxed.y && x >= boxed.right() - 4 && x < boxed.right() - 1
    }

    /// The rows of the box above the body and below it.
    fn around_body(&self, chip_rows: i32, original: bool) -> (i32, i32) {
        let lines = self.lines.len() as i32;
        let bare = if original { 1 } else { 2 };
        let top = if lines > 0 { 2 + lines + 1 } else { bare };
        let gap = if lines > 0 || chip_rows > 0 { 2 } else { bare };
        (top, gap + if chip_rows > 0 { chip_rows + 1 } else { 0 })
    }

    fn box_in(&self, cx: &View<'_, A>, screen: Rect) -> Rect {
        if self.maximized {
            return screen;
        }
        let at_top = cx.overlays_at_top();
        let cap = if at_top { screen.h } else { screen.h - 2 };
        let room = screen.w - 4;
        let lines = self.lines.len() as i32;
        let mut w = room.min((extent(&self.title, true) + 8).max(24));
        for line in &self.lines {
            w = room.min(w.max(extent(line, true) + 4));
        }
        let buttons: i32 = self.chips.iter().map(|label| extent(label, true) + 5).sum();
        w = room.min(w.max(buttons + 4));
        let fit = self.fit_body.as_ref().map(|fit| fit(cx));
        if let Some(fit) = fit
            && self.force_width.is_none()
        {
            w = w.max(fit.w.saturating_add(4));
        }
        w = room.min(self.force_width.unwrap_or(w));

        let chip_rows = if self.chips.is_empty() { 0 } else { self.chip_rows(w - 4) };
        let chips = if chip_rows > 0 { chip_rows + 1 } else { 0 };
        let chrome = match () {
            _ if lines > 0 => lines + 4,
            // a blank row above a body and below it
            _ if self.body_rows > 0 && !cx.original_look() => 4,
            _ if chip_rows > 0 => 3,
            _ => 2,
        };
        let body = match self.body_rows {
            rows if rows > 0 => rows.saturating_add(i32::from(lines > 0)),
            _ => 0,
        };
        let mut h = cap.min(chrome.saturating_add(chips).saturating_add(body));
        if let Some(fit) = fit
            && self.force_height.is_none()
        {
            let (top, bottom) = self.around_body(chip_rows, cx.original_look());
            h = fit.h.max(1).saturating_add(top + bottom);
        }
        h = cap.min(self.force_height.unwrap_or(h));

        let centred = |size: i32, forced: Option<i32>, first: &Kept<Option<i32>>| {
            if self.fit_body.is_none() || forced.is_some() {
                return size;
            }
            let kept = first.get().unwrap_or(size);
            first.set(Some(kept));
            kept
        };
        let pw = centred(w, self.force_width, &self.first_fit.0);
        let x = ((screen.w - pw) / 2).saturating_add(self.offset.x).clamp(0, (screen.w - w).max(0));
        let y = if at_top {
            self.offset.y
        } else {
            let ph = centred(h, self.force_height, &self.first_fit.1);
            ((screen.h - ph) / 2).saturating_add(self.offset.y)
        };
        Rect::new(x, y.clamp(0, (screen.h - h).max(0)), w, h)
    }

    fn body_in(&self, boxed: Rect, original: bool) -> Rect {
        let chip_rows = if self.chips.is_empty() { 0 } else { self.chip_rows(boxed.w - 4) };
        let (top, bottom) = self.around_body(chip_rows, original);
        let y = boxed.y + top;
        let h = (boxed.bottom() - bottom - y).max(0);
        if h > 0 { Rect::new(boxed.x + 2, y, boxed.w - 4, h) } else { Rect::default() }
    }

    /// The box as it is on screen now.
    fn boxed(&self, cx: &Cx<'_, A, ModalEvent>) -> Rect {
        let size = cx.ui.size();
        let screen = Rect::new(0, 0, size.w, size.h);
        cx.ui.view(cx.app, cx.ui.me(), |view| self.box_in(view, screen))
    }

    fn dismiss(cx: &mut Cx<'_, A, ModalEvent>) {
        let me = cx.ui.me();
        cx.ui.emit(ModalEvent::Dismissed);
        cx.ui.close(me);
    }
}

impl<A: App> Widget<A> for Modal<A> {
    type Event = ModalEvent;

    fn flags(&self) -> Flags {
        // a drag by the title goes on beyond the box
        Flags { clickable: true, captures_mouse: true, as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay {
            kind: match self.backdrop {
                Backdrop::None => OverlayKind::Window,
                _ => OverlayKind::Modal,
            },
            blocks_base: self.backdrop == Backdrop::Clear,
            dims: self.backdrop == Backdrop::Dim,
            outside_closes: self.outside_closes,
            ..Overlay::default()
        }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.box_in(cx, screen))
    }

    fn body_rect(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        if self.body_rows <= 0 && self.fit_body.is_none() {
            return Some(Rect::default());
        }
        Some(self.body_in(self.box_in(cx, screen), cx.original_look()))
    }

    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        self.blocks() || self.box_in(cx, cx.rect()).contains(x, y)
    }

    /// A press on the "x" closes it: raising it first would show it in front for a frame.
    fn raises_on_press(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        !Self::on_close(self.box_in(cx, cx.rect()), x, y)
    }

    fn resize_box(&self, cx: &View<'_, A>) -> Option<Rect> {
        Some(self.box_in(cx, cx.rect()))
    }

    fn set_box_size(&mut self, cx: &mut Cx<'_, A, ModalEvent>, size: Size) {
        if self.fit_body.is_some() && (self.force_width.is_none() || self.force_height.is_none()) {
            // it stops fitting: offsets count from the middle again, so say where it is now
            // in those
            let boxed = self.boxed(cx);
            let screen = cx.ui.size();
            self.offset = Point::new(
                boxed.x + boxed.w / 2 - screen.w / 2,
                boxed.y + boxed.h / 2 - screen.h / 2,
            );
        }
        self.force_width = Some(size.w);
        self.force_height = Some(size.h);
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, panel, title) = (theme.text, theme.panel_bg, theme.title);
        let (dim, accent, danger) = (theme.dim, theme.accent, theme.danger);
        let faint = theme.faint;
        let border =
            if self.highlight_focus && cx.has_focus_within() { accent } else { theme.border };
        let screen = cx.rect();
        match self.backdrop {
            // the screen below is faded as the overlays are laid over it
            Backdrop::Dim if cx.original_look() => canvas.fill(Color::palette(236)),
            Backdrop::Dim => {}
            Backdrop::Clear => canvas.fill_rect(screen, Color::DEFAULT),
            Backdrop::None => {}
        }
        let b = self.box_in(cx, screen);
        card(canvas, b, (&self.title, TITLE), border);
        let ink = canvas.ink_on(accent);
        let original = cx.original_look();
        let hover_chip = self.hover_chip.filter(|_| original || cx.hovered());
        // a backdrop of none hears nothing of a pointer that has left the box
        let lit = original || (self.hover_close && cx.hovered());
        let under = if lit { danger } else { Color::DEFAULT };
        let state = PartState { hover: lit, ..PartState::default() };
        let corner = Rect::new(b.right() - 4, b.y, 3, 1);
        canvas.part(Part::Row(under), corner, state);
        let close = if lit {
            TextStyle { fg: canvas.ink_on(danger), bg: danger, bold: true }
        } else {
            TextStyle { fg: dim, ..TextStyle::default() }
        };
        if canvas.has_icons() {
            let mark = Part::Mark { sign: Sign::Close, ink: close.fg, ground: close.bg };
            canvas.part(mark, corner, state);
        }
        canvas.text(corner.x, corner.y, " x ", close);
        let look = TextStyle { fg: text, bg: panel, bold: false };
        for (i, line) in self.lines.iter().enumerate() {
            let y = b.y + 2 + i as i32;
            if y >= b.bottom() - 1 {
                break;
            }
            canvas.text(b.x + 2, y, &ellipsize(line, b.w - 4), look);
        }
        let places = self.chip_places(b.w - 4);
        let main = self.main.min(self.chips.len().saturating_sub(1));
        for (i, (place, label)) in places.zip(&self.chips).enumerate() {
            let r = Self::chip_rect(b, place, original);
            // one button stands out, the others wait quietly
            let keyed = !self.chips_by_pointer;
            let filled = keyed && (original || i == main);
            let (fg, bg) = match () {
                _ if hover_chip == Some(i) => (canvas.ink_on(title), title),
                _ if filled => (ink, accent),
                _ => (text, faint),
            };
            let over = hover_chip == Some(i);
            let pressed = self.held && over && self.pressed_chip == Some(i);
            let state = PartState { hover: over, pressed, ..PartState::default() };
            canvas.part(Part::Button { ground: bg, main: keyed && i == main }, r, state);
            let fg = canvas.button_ink(keyed && i == main, fg);
            let mut digits = [0; 20];
            let digit = TextStyle { fg: dim, ..TextStyle::default() };
            if keyed {
                canvas.text(r.x - 2, r.y, number(i + 1, &mut digits), digit);
            }
            for x in r.x..r.right() {
                canvas.text(x, r.y, " ", TextStyle { fg, bg, bold: false });
            }
            canvas.text(r.x + 1, r.y, label, TextStyle { fg, bg, bold: filled });
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, ModalEvent>, key: &KeyEvent) -> bool {
        let modal = self.blocks();
        if self.pass_keys && !modal {
            return false;
        }
        if key.key == Key::Escape {
            Self::dismiss(cx);
            return true;
        }
        let keyed = !self.chips_by_pointer;
        if keyed && key.key == Key::Char && ('1'..='9').contains(&key.ch) {
            let chip = key.ch as usize - '1' as usize;
            if chip < self.chips.len() {
                cx.ui.emit(ModalEvent::Chip(chip));
            }
            return true;
        }
        // a floating one that has not the keyboard leaves these to what has it
        let ours = modal || cx.ui.focused() == Some(cx.ui.me());
        let plain = !key.ctrl && !key.alt && !key.shift;
        let original = cx.ui.overlay_settings().original_look;
        if modal && !original && matches!(key.key, Key::Tab | Key::BackTab) {
            let me = cx.ui.me();
            cx.ui.cycle_focus_within(me, key.key == Key::BackTab);
            return true;
        }
        if keyed && ours && plain && !original && !self.chips.is_empty() {
            let last = self.chips.len() - 1;
            match key.key {
                Key::Left | Key::Right => {
                    let main = self.main.min(last);
                    self.main = if key.key == Key::Left {
                        main.saturating_sub(1)
                    } else {
                        (main + 1).min(last)
                    };
                    cx.ui.repaint();
                    return true;
                }
                Key::Enter => {
                    cx.ui.emit(ModalEvent::Chip(self.main.min(last)));
                    return true;
                }
                _ => {}
            }
        }
        // a floating one takes only its own: typing goes on in what has the focus
        modal
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        let b = self.box_in(cx, Rect::new(0, 0, rect.w, rect.h));
        // the classic look, where the chips stand elsewhere, has no hand
        let on = self.chip_at(b, at.x, at.y, false).is_some() || Self::on_close(b, at.x, at.y);
        (on && !cx.original_look()).then_some(PointerShape::Hand)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, ModalEvent>, event: &MouseEvent) -> bool {
        let b = self.boxed(cx);
        let (x, y) = (event.x, event.y);
        let on_close = Self::on_close(b, x, y);
        let original = cx.ui.overlay_settings().original_look;
        if event.kind == MouseKind::Press {
            self.pressed_close = on_close;
            self.pressed_chip = self.chip_at(b, x, y, original);
            self.held = self.pressed_chip.is_some();
            if self.held {
                cx.ui.repaint();
            }
            if y == b.y && x >= b.x && x < b.right() && !on_close {
                self.grab = Some(Point::new(x - b.x, y - b.y));
                return true;
            }
        }
        if event.kind == MouseKind::Release && self.held {
            self.held = false;
            cx.ui.repaint();
        }
        if let Some(grab) = self.grab {
            match event.kind {
                MouseKind::Motion => {
                    let screen = cx.ui.size();
                    let nx = x.saturating_sub(grab.x).clamp(0, (screen.w - b.w).max(0));
                    let ny = y.saturating_sub(grab.y).clamp(0, (screen.h - b.h).max(0));
                    let fits = self.fit_body.is_some();
                    let pw = match self.first_fit.0.get() {
                        Some(first) if fits && self.force_width.is_none() => first,
                        _ => b.w,
                    };
                    let ph = match self.first_fit.1.get() {
                        Some(first) if fits && self.force_height.is_none() => first,
                        _ => b.h,
                    };
                    let to = Point::new(nx - (screen.w - pw) / 2, ny - (screen.h - ph) / 2);
                    if to != self.offset {
                        self.offset = to;
                        cx.ui.repaint();
                    }
                    return true;
                }
                MouseKind::Release => {
                    self.grab = None;
                    cx.ui.emit(ModalEvent::Moved);
                }
                _ => {}
            }
        }
        let hover = self.chip_at(b, x, y, original);
        let over_close = on_close && !original;
        if hover != self.hover_chip || over_close != self.hover_close {
            (self.hover_chip, self.hover_close) = (hover, over_close);
            cx.ui.repaint();
        }
        false
    }

    fn click(&mut self, cx: &mut Cx<'_, A, ModalEvent>, at: Point) {
        // its rect is the screen, so `at` is in the screen's cells
        let b = self.boxed(cx);
        let original = cx.ui.overlay_settings().original_look;
        if let Some(chip) = self.chip_at(b, at.x, at.y, original)
            && self.pressed_chip == Some(chip)
        {
            cx.ui.emit(ModalEvent::Chip(chip));
        } else if Self::on_close(b, at.x, at.y) && self.pressed_close {
            Self::dismiss(cx);
        }
    }
}

/// `n` in decimal, without allocating.
fn number(mut n: usize, digits: &mut [u8; 20]) -> &str {
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    std::str::from_utf8(&digits[at..]).expect("digits")
}
