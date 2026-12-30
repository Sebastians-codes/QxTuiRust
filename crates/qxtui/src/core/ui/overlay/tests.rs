use std::cell::{Cell as Kept, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::theme::{ShadowStyle, Theme};
use crate::core::{ContextMenu, Cx, Flags, MenuItem, Styled, View, Widget};
use crate::render::TextStyle;
use crate::terminal::{Key, KeyEvent, KeyParser, MouseEvent, MouseKind};
use crate::testing::TerminalScreen;
use crate::widgets::TextField;
use crate::widgets::{Backdrop, Container, Label, Modal, ModalEvent};
use crate::{Color, Point, Rect};

mod toast;

#[derive(Default)]
struct Shell {
    said: Vec<String>,
    /// Every place the keyboard was said to have gone, in order.
    keyboard: Vec<Option<WidgetId>>,
}

impl App for Shell {
    type Msg = String;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: String) {
        self.said.push(msg);
    }

    fn focus_changed(&mut self, _ui: &mut Ui<Self>, to: Option<WidgetId>) {
        self.keyboard.push(to);
    }

    fn on_key(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.said.push(format!("app key {}", key.ch));
    }
}

/// Fills itself with one character, and counts how often it was asked to.
struct Fill {
    ch: char,
    paints: Rc<Kept<u32>>,
    clicks: Rc<Kept<u32>>,
    doubles: Rc<Kept<u32>>,
}

impl Fill {
    fn new(ch: char) -> Self {
        Self { ch, paints: Rc::default(), clicks: Rc::default(), doubles: Rc::default() }
    }
}

impl Styled for Fill {}

impl Widget<Shell> for Fill {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        self.paints.set(self.paints.get() + 1);
        let cell = Cell::new(self.ch, Color::DEFAULT, Color::DEFAULT);
        let size = canvas.size();
        for y in 0..size.h {
            for x in 0..size.w {
                if let Some(at) = canvas.cell(x, y) {
                    *at = cell;
                }
            }
        }
    }

    fn click(&mut self, _cx: &mut Cx<'_, Shell, ()>, _at: Point) {
        self.clicks.set(self.clicks.get() + 1);
    }

    fn double_click(&mut self, _cx: &mut Cx<'_, Shell, ()>, _at: Point) {
        self.doubles.set(self.doubles.get() + 1);
    }
}

/// An overlay that paints the whole screen and says it covers only `area`.
struct Floater {
    area: Rect,
    taken: bool,
    presses: Rc<Kept<u32>>,
}

impl Styled for Floater {}

impl Widget<Shell> for Floater {
    type Event = ();

    fn overlay(&self) -> Overlay {
        let kind = match self.taken {
            true => OverlayKind::Suggestions,
            false => OverlayKind::Window,
        };
        Overlay { kind, ..Overlay::default() }
    }

    fn overlay_box(&self, _cx: &View<'_, Shell>, _screen: Rect) -> Option<Rect> {
        Some(self.area)
    }

    fn flags(&self) -> Flags {
        Flags { clickable: self.taken, ..Flags::default() }
    }

    fn hit_test(&self, _cx: &View<'_, Shell>, x: i32, y: i32) -> bool {
        self.taken && self.area.contains(x, y)
    }

    fn mouse(&mut self, _cx: &mut Cx<'_, Shell, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Press {
            self.presses.set(self.presses.get() + 1);
        }
        true
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        let size = canvas.size();
        for y in 0..size.h {
            for x in 0..size.w {
                if let Some(at) = canvas.cell(x, y) {
                    *at = Cell::new('o', Color::DEFAULT, Color::DEFAULT);
                }
            }
        }
    }
}

struct Rig {
    app: Shell,
    ui: Ui<Shell>,
    now: Duration,
    out: Vec<u8>,
    under: WidgetId,
    /// How far the clock goes before each frame.
    step: Duration,
}

impl Rig {
    /// A screen whose one widget fills it with `T`.
    fn new(width: i32, height: i32) -> (Self, Fill) {
        let mut ui = Ui::new(width, height);
        ui.set_theme(Theme::NIGHT);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_overlay_settings(OverlaySettings { animate: false, ..ui.overlay_settings() });
        let root = ui.root(Container::column());
        let base = Fill::new('T');
        let (paints, clicks, doubles) =
            (base.paints.clone(), base.clicks.clone(), base.doubles.clone());
        let seen = Fill { ch: 'T', paints, clicks, doubles };
        let id = ui.add(root, base);
        ui.style_mut(id).unwrap().grow = 1.0;
        let (app, now, out) = (Shell::default(), Duration::ZERO, Vec::new());
        let mut rig = Self { app, ui, now, out, under: id.into(), step: Duration::from_secs(1) };
        rig.frame();
        (rig, seen)
    }

    fn open(&mut self, modal: Modal<Shell>) -> Id<Modal<Shell>> {
        let name = modal.title.clone();
        let id = self.ui.open(modal);
        self.ui.on(id, move |event: ModalEvent| Some(format!("{name} {event:?}")));
        id
    }

    fn frame(&mut self) {
        // a second on, fades, rests and the settling repaint are long over
        self.now += self.step;
        self.ui.set_clock(Clock::Virtual(self.now));
        self.out.clear();
        self.ui.frame(&mut self.app, &mut self.out);
    }

    fn ch(&self, x: i32, y: i32) -> char {
        self.ui.screen().get(x, y).expect("on screen").ch()
    }

    fn fg(&self, x: i32, y: i32) -> Color {
        self.ui.screen().get(x, y).expect("on screen").fg
    }

    fn bg(&self, x: i32, y: i32) -> Color {
        self.ui.screen().get(x, y).expect("on screen").bg
    }

    fn row(&self, y: i32) -> String {
        (0..self.ui.size().w).map(|x| self.ch(x, y)).collect()
    }

    fn anywhere(&self, text: &str) -> bool {
        (0..self.ui.size().h).any(|y| self.row(y).contains(text))
    }

    fn top(&self) -> Option<WidgetId> {
        self.ui.overlay_count().checked_sub(1).and_then(|i| self.ui.overlay_at(i))
    }

    fn mouse(&mut self, kind: MouseKind, button: i32, x: i32, y: i32) {
        let event = MouseEvent {
            x,
            y,
            button,
            kind,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.frame();
    }

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, 0, x, y);
        self.mouse(MouseKind::Release, 0, x, y);
    }

    fn drag(&mut self, button: i32, from: (i32, i32), to: (i32, i32)) {
        self.mouse(MouseKind::Press, button, from.0, from.1);
        self.mouse(MouseKind::Motion, button, to.0, to.1);
        self.mouse(MouseKind::Release, button, to.0, to.1);
    }

    fn key(&mut self, key: &KeyEvent) {
        self.ui.dispatch_key(&mut self.app, key);
        self.frame();
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.app.said)
    }
}

fn esc() -> KeyEvent {
    KeyEvent::of(Key::Escape)
}

fn typed(ch: char) -> KeyEvent {
    KeyEvent::of_char(ch)
}

fn floating(title: &str, line: &str) -> Modal<Shell> {
    Modal::new(title).line(line).backdrop(Backdrop::None)
}

fn moved(title: &str, x: i32) -> Modal<Shell> {
    let mut modal = floating(title, "l");
    modal.offset.x = x;
    modal
}

// ---- modal ----------------------------------------------------------------------------

#[test]
fn a_dimming_modal_takes_every_key_until_it_is_closed() {
    let (mut rig, _) = Rig::new(30, 12);
    rig.open(Modal::new("t").line("line"));
    rig.key(&typed('x'));
    assert!(rig.said().is_empty());
    rig.key(&esc());
    assert_eq!(rig.ui.overlay_count(), 0);
    assert_eq!(rig.said(), ["t Dismissed"]);
    rig.key(&typed('x'));
    assert_eq!(rig.said(), ["app key x"]);
}

#[test]
fn a_dimming_modal_dims_the_screen_and_closing_gives_it_back() {
    let (mut rig, _) = Rig::new(30, 12);
    let modal = rig.open(Modal::new("title").line("hello modal"));
    rig.frame();
    // the screen stays, faint, and its own background stays the terminal's
    let dim = rig.ui.theme().dim;
    assert_eq!((rig.ch(0, 0), rig.fg(0, 0), rig.bg(0, 0)), ('T', dim, Color::DEFAULT));
    assert!(rig.anywhere("hello modal"));
    rig.ui.close(modal);
    rig.frame();
    assert_eq!((rig.ch(0, 0), rig.fg(0, 0)), ('T', Color::DEFAULT));
}

#[test]
fn closing_the_last_overlay_sends_what_the_writer_had_not_taken() {
    let (mut rig, _) = Rig::new(30, 8);
    let mut terminal = TerminalScreen::new(30, 8);
    terminal.feed(&rig.out);
    let modal = rig.open(moved("t", 0).backdrop(Backdrop::None));
    rig.frame();
    terminal.feed(&rig.out);
    let row = (0..8).rev().find(|&y| rig.row(y).starts_with("TTTT")).expect("a free row");
    // a frame put together that the writer never got
    rig.ui.base.write_text(0, row, "late", TextStyle::default());
    rig.ui.compose_layers();
    rig.ui.close(modal);
    rig.frame();
    terminal.feed(&rig.out);
    assert_eq!(terminal.mismatch(rig.ui.screen()), None);
}

#[test]
fn the_screen_under_a_backdrop_is_not_painted() {
    let (mut rig, base) = Rig::new(30, 12);
    let modal = rig.open(Modal::new("t").line("x").backdrop(Backdrop::Clear));
    rig.frame();
    let before = base.paints.get();
    let under = rig.under;
    rig.ui.invalidate(under);
    rig.frame();
    assert_eq!(base.paints.get(), before);
    rig.ui.close(modal);
    rig.frame();
    assert_eq!(base.paints.get(), before + 1);
}

#[test]
fn the_screen_behind_a_dimming_modal_goes_on_painting_and_stays_faint() {
    let (mut rig, base) = Rig::new(30, 12);
    rig.open(Modal::new("t").line("x"));
    let under = rig.under;
    let before = base.paints.get();
    for _ in 0..3 {
        rig.ui.invalidate(under);
        rig.frame();
    }
    assert_eq!(base.paints.get(), before + 3);
    let dim = rig.ui.theme().dim;
    assert_eq!((rig.ch(0, 0), rig.fg(0, 0)), ('T', dim));
}

/// A word with a line in a colour of its own under it.
struct Lined;

impl Styled for Lined {}

impl Widget<Shell> for Lined {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        for x in 0..3 {
            if let Some(at) = canvas.cell(x, 0) {
                *at = Cell::new('u', Color::DEFAULT, Color::DEFAULT).styled(CellStyle::UNDERLINE);
            }
        }
        canvas.underline(0, 0, 3, Color::rgb(200, 0, 0));
    }
}

#[test]
fn a_dimming_modal_fades_an_underlines_own_colour_once_and_gives_it_back() {
    let (mut rig, _) = Rig::new(30, 12);
    let under = rig.under;
    let word = rig.ui.add(under, Lined);
    let style = rig.ui.style_mut(word).unwrap();
    (style.width, style.height) = (Some(3), Some(1));
    let line = |rig: &Rig| [2, 3].map(|x| rig.ui.screen().underline(x, 0));
    let bright = Color::rgb(200, 0, 0);
    rig.frame();
    assert_eq!(line(&rig), [bright, Color::DEFAULT]);
    let modal = rig.open(Modal::new("t").line("x"));
    let faint = bright.faded(rig.ui.theme().fade_into(), 0.5);
    for _ in 0..3 {
        rig.frame();
        assert_eq!(line(&rig), [faint, Color::DEFAULT]);
        rig.ui.invalidate(word);
    }
    rig.ui.close(modal);
    rig.frame();
    assert_eq!(line(&rig), [bright, Color::DEFAULT]);
}

struct Linked;

impl Styled for Linked {}

impl Widget<Shell> for Linked {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        for y in 0..canvas.height() {
            canvas.link(0, y, canvas.width(), "https://under.example");
        }
    }
}

#[test]
fn a_pop_up_covers_the_links_under_it_and_gives_them_back() {
    let (mut rig, _) = Rig::new(30, 12);
    let under = rig.under;
    let word = rig.ui.add(under, Linked);
    let style = rig.ui.style_mut(word).unwrap();
    (style.width, style.height) = (Some(30), Some(12));
    let linked = |rig: &Rig| {
        let all = (0..12).flat_map(|y| (0..30).map(move |x| (x, y)));
        all.filter(|&(x, y)| rig.ui.screen().link(x, y).is_some()).count()
    };
    rig.frame();
    assert_eq!(linked(&rig), 360);
    rig.frame();
    assert!(rig.out.is_empty(), "{:?}", String::from_utf8_lossy(&rig.out));
    let modal = rig.open(Modal::new("t").line("x"));
    for _ in 0..3 {
        rig.frame();
        let covered = 360 - linked(&rig);
        assert!(covered > 0 && covered < 360, "{covered}");
        assert_eq!(rig.ui.screen().link(0, 0), Some("https://under.example"));
        rig.ui.invalidate(word);
    }
    rig.ui.close(modal);
    rig.frame();
    assert_eq!(linked(&rig), 360);
    rig.frame();
    assert!(rig.out.is_empty());
}

#[test]
fn the_screen_beside_a_floating_box_goes_on_painting_and_stays_under_it() {
    let (mut rig, base) = Rig::new(30, 12);
    rig.open(floating("t", "x"));
    let under = rig.under;
    let before = base.paints.get();
    for _ in 0..2 {
        rig.ui.invalidate(under);
        rig.frame();
    }
    assert_eq!(base.paints.get(), before + 2);
    assert_eq!(rig.ch(0, 0), 'T');
    let panel = rig.ui.theme().panel_bg;
    assert_eq!((rig.ch(15, 5), rig.bg(15, 5)), (' ', panel));
}

#[test]
fn a_floating_box_may_clear_or_dim_what_is_around_it() {
    for (backdrop, ch, fg) in [
        (Backdrop::None, 'T', Color::DEFAULT),
        (Backdrop::Clear, ' ', Color::DEFAULT),
        (Backdrop::Dim, 'T', Color::palette(244)),
    ] {
        let (mut rig, _) = Rig::new(40, 12);
        let modal = rig.open(floating("box", "hello").backdrop(backdrop));
        rig.frame();
        assert_eq!((rig.ch(0, 0), rig.bg(0, 0)), (ch, Color::DEFAULT), "{backdrop:?}");
        if ch != ' ' {
            assert_eq!(rig.fg(0, 0), fg, "{backdrop:?}");
        }
        rig.ui.close(modal);
        rig.frame();
        assert_eq!((rig.ch(0, 0), rig.bg(0, 0)), ('T', Color::DEFAULT), "{backdrop:?}");
    }
}

#[test]
fn a_backdrop_taken_away_brings_the_screen_back() {
    let (mut rig, _) = Rig::new(40, 12);
    let modal = rig.open(floating("box", "hello").backdrop(Backdrop::Clear));
    rig.frame();
    assert_eq!(rig.ch(0, 0), ' ');
    rig.ui.get_mut(modal).unwrap().backdrop = Backdrop::None;
    rig.frame();
    assert_eq!(rig.ch(0, 0), 'T');
}

#[test]
fn a_digit_or_a_click_presses_a_button_and_leaves_the_modal_open() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.open(floating("t", "x").chip("go"));
    rig.key(&typed('1'));
    assert_eq!(rig.said(), ["t Chip(0)"]);
    // no second button: taken all the same
    rig.key(&typed('2'));
    assert!(rig.said().is_empty());
    // the box is (8,2,24,7), the buttons' row is 6
    rig.click(13, 6);
    assert_eq!(rig.said(), ["t Chip(0)"]);
    assert_eq!(rig.ui.overlay_count(), 1);
    // pressed beside it and let go over it
    rig.mouse(MouseKind::Press, 0, 9, 4);
    rig.mouse(MouseKind::Release, 0, 13, 6);
    assert!(rig.said().is_empty());
}

#[test]
fn keys_go_to_the_top_one_and_closing_it_reveals_the_next() {
    let (mut rig, _) = Rig::new(30, 12);
    let first = rig.open(Modal::new("first").line("1"));
    let second = rig.open(Modal::new("second").line("2"));
    rig.frame();
    assert!(rig.anywhere("second"));
    assert!(!rig.anywhere(" first "));
    assert_eq!(rig.top(), Some(second.into()));
    rig.key(&typed('x'));
    rig.key(&esc());
    assert_eq!(rig.top(), Some(first.into()));
    rig.key(&typed('x'));
    assert_eq!(rig.said(), ["second Dismissed"]);
    rig.key(&esc());
    rig.key(&typed('x'));
    assert_eq!(rig.said(), ["first Dismissed", "app key x"]);
}

#[test]
fn a_floating_modal_leaves_typing_to_the_app_and_one_that_passes_keys_takes_none() {
    let (mut rig, _) = Rig::new(30, 12);
    let modal = rig.open(floating("t", "x"));
    rig.key(&typed('x'));
    assert_eq!(rig.said(), ["app key x"]);
    rig.ui.get_mut(modal).unwrap().pass_keys = true;
    rig.key(&esc());
    assert_eq!(rig.ui.overlay_count(), 1);
}

/// Takes what is typed, and Esc too while it has a use for it.
#[derive(Default)]
struct Typed {
    text: String,
    keeps_esc: bool,
}

impl Styled for Typed {}

impl Widget<Shell> for Typed {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, ..Flags::default() }
    }

    fn key(&mut self, _cx: &mut Cx<'_, Shell, ()>, key: &KeyEvent) -> bool {
        if key.key == Key::Char && !key.ctrl {
            self.text.push(key.ch);
            return true;
        }
        key.key == Key::Escape && std::mem::take(&mut self.keeps_esc)
    }

    fn selected_text<'a>(&'a self, _view: &View<'a, Shell>) -> Option<std::borrow::Cow<'a, str>> {
        Some(self.text.as_str().into())
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, _canvas: &mut Canvas<'_>) {}
}

fn with_field(rig: &mut Rig) -> Id<Typed> {
    let mut modal = Modal::new("t").chip("ok");
    modal.body_rows = 1;
    let modal = rig.open(modal);
    let field = rig.ui.add(modal, Typed::default());
    rig.ui.focus(field);
    rig.frame();
    field
}

#[test]
fn a_field_in_a_modal_is_typed_into() {
    let (mut rig, _) = Rig::new(30, 12);
    let field = with_field(&mut rig);
    rig.key(&typed('a'));
    rig.key(&typed('1'));
    assert_eq!(rig.ui.get(field).unwrap().text, "a1");
    // neither the chip nor anything behind the modal heard them
    assert!(rig.said().is_empty());
    rig.ui.get_mut(field).unwrap().keeps_esc = true;
    rig.key(&esc());
    assert_eq!(rig.ui.overlay_count(), 1);
    rig.key(&esc());
    assert_eq!(rig.ui.overlay_count(), 0);
    assert_eq!(rig.said(), ["t Dismissed"]);
}

#[test]
fn a_field_in_a_modal_is_copied_from() {
    let (mut rig, _) = Rig::new(30, 12);
    let field = with_field(&mut rig);
    let taken = Rc::new(RefCell::new(String::new()));
    let write = taken.clone();
    rig.ui.set_clipboard(move |text| *write.borrow_mut() = text.to_owned(), || None);
    rig.ui.get_mut(field).unwrap().text = "word".into();
    let copy = KeyEvent { ctrl: true, ..typed('c') };
    rig.key(&copy);
    assert_eq!(*taken.borrow(), "word");
}

#[test]
fn a_chip_is_pressed_by_what_the_focused_widget_leaves() {
    let (mut rig, _) = Rig::new(30, 12);
    let modal = rig.open(Modal::new("t").chip("ok"));
    rig.ui.focus(modal);
    rig.key(&typed('1'));
    rig.key(&typed('x'));
    assert_eq!(rig.said(), ["t Chip(0)"]);
}

#[test]
fn a_card_over_a_modal_does_not_keep_its_field_from_typing() {
    let (mut rig, _) = Rig::new(30, 12);
    let field = with_field(&mut rig);
    rig.open(floating("card", "c"));
    rig.ui.focus(field);
    rig.key(&typed('a'));
    assert_eq!(rig.ui.get(field).unwrap().text, "a");
    assert!(rig.said().is_empty());
}

#[test]
fn a_modal_in_front_keeps_a_field_behind_it_from_hearing() {
    let (mut rig, _) = Rig::new(30, 12);
    let field = with_field(&mut rig);
    rig.open(Modal::new("front"));
    rig.ui.focus(field);
    rig.key(&typed('a'));
    rig.key(&typed('1'));
    assert_eq!(rig.ui.get(field).unwrap().text, "");
    assert!(rig.said().is_empty());
}

#[test]
fn a_resized_screen_keeps_nothing_of_the_old_box() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.open(floating("t", "x"));
    let panel = rig.ui.theme().panel_bg;
    rig.ui.resize(70, 20);
    rig.frame();
    rig.frame();
    let new = Rect::new(23, 7, 24, 5);
    for y in 0..20 {
        for x in 0..70 {
            assert!(new.contains(x, y) || rig.bg(x, y) != panel, "{x},{y}");
        }
    }
}

#[test]
fn a_drag_by_the_title_moves_the_box_without_painting_the_screen_again() {
    let (mut rig, base) = Rig::new(30, 10);
    let modal = rig.open(floating("drag", "dd"));
    rig.frame();
    let before = base.paints.get();
    assert_eq!(rig.ch(4, 3), ' ');
    rig.drag(0, (5, 2), (15, 5));
    assert_ne!(rig.ui.get_mut(modal).unwrap().offset, Point::default());
    assert_eq!(rig.said(), ["drag Moved"]);
    assert_eq!(rig.ch(4, 3), 'T');
    assert_eq!(base.paints.get(), before);
}

#[test]
fn the_x_of_a_box_below_closes_that_one_and_never_raises_it() {
    let (mut rig, _) = Rig::new(80, 20);
    let lower = rig.open(moved("lower", -25));
    let top = rig.open(moved("top", 25));
    rig.frame();
    // its box: 24 wide, 5 high, 25 left of the middle
    let (x, y) = ((80 - 24) / 2 - 25 + 24 - 3, (20 - 5) / 2);
    rig.mouse(MouseKind::Press, 0, x, y);
    assert_eq!(rig.top(), Some(top.into()));
    rig.mouse(MouseKind::Release, 0, x, y);
    assert_eq!(rig.ui.overlay_count(), 1);
    assert_eq!(rig.top(), Some(top.into()));
    assert!(!rig.ui.is_open(lower));
    assert_eq!(rig.said(), ["lower Dismissed"]);
}

/// The rig, then each box and its body, the lower first.
type Pair = (Rig, Id<Modal<Shell>>, Id<Fill>, Id<Modal<Shell>>, Id<Fill>);

/// Two 24x8 boxes with bodies: the lower at (18,5), the upper at (32,9).
fn overlapping() -> Pair {
    let (mut rig, _) = Rig::new(80, 24);
    let add = |rig: &mut Rig, title: &str, x, y, ch| {
        let mut modal = Modal::new(title).backdrop(Backdrop::None);
        modal.body_rows = 6;
        modal.offset = Point::new(x, y);
        let modal = rig.open(modal);
        let body = rig.ui.add(modal, Fill::new(ch));
        (modal, body)
    };
    let (lower, l) = add(&mut rig, "lower", -10, -3, 'L');
    let (upper, u) = add(&mut rig, "upper", 4, 1, 'U');
    rig.frame();
    (rig, lower, l, upper, u)
}

#[test]
fn the_upper_of_two_boxes_stays_whole_whichever_repaints() {
    let (mut rig, lower, lower_body, upper, _) = overlapping();
    assert_eq!(rig.ui.rect(lower_body), Rect::new(20, 6, 20, 6));
    let see = |rig: &Rig| {
        assert_eq!((rig.ch(25, 7), rig.ch(36, 11)), ('L', 'U'));
        assert_eq!(rig.ch(2, 2), 'T');
    };
    see(&rig);
    for id in [lower.into(), upper.into(), WidgetId::from(lower_body)] {
        rig.ui.invalidate(id);
        rig.frame();
        see(&rig);
    }
    // what a drag by the title writes
    rig.ui.get_mut(lower).unwrap().offset = Point::new(4, 1);
    rig.frame();
    assert_eq!(rig.ch(36, 11), 'U');
}

#[test]
fn a_click_into_a_box_below_brings_it_to_the_front() {
    let (mut rig, lower, lower_body, upper, _) = overlapping();
    assert_eq!(rig.top(), Some(upper.into()));
    let at = rig.ui.rect(lower_body);
    rig.click(at.x + 1, at.y + 1);
    assert_eq!(rig.top(), Some(lower.into()));
    assert_eq!(rig.ch(36, 11), 'L');
}

#[test]
fn a_moved_box_takes_its_body_along_and_leaves_nothing() {
    let (mut rig, _) = Rig::new(60, 16);
    let mut modal = floating("p", "llll");
    modal.body_rows = 4;
    let modal = rig.open(modal);
    let body = rig.ui.add(modal, Fill::new('L'));
    rig.frame();
    let old = rig.ui.rect(body);
    assert!(old.w > 4 && old.h == 4, "{old:?}");
    rig.ui.get_mut(modal).unwrap().offset.x = 18;
    rig.frame();
    assert_eq!(rig.ui.rect(body).x, old.x + 18);
    for x in old.x..old.x + 4 {
        assert_eq!(rig.ch(x, old.y + 1), 'T');
    }
}

#[test]
fn a_right_drag_resizes_the_box_about_its_middle() {
    let (mut rig, _) = Rig::new(40, 12);
    let modal = rig.open(floating("box", "one line"));
    rig.ui.set_resizable(modal, Resizable::Both);
    rig.frame();
    rig.drag(2, (31, 5), (37, 5));
    // held one column inside the right edge of a box 24 wide: that column stays
    assert_eq!(rig.ui.get_mut(modal).unwrap().force_width, Some(36));
    rig.frame();
    assert_eq!(rig.ch(2, 3), '╭');
}

#[test]
fn a_resized_box_gives_its_body_the_room() {
    let (mut rig, _) = Rig::new(40, 20);
    let mut modal = floating("box", "one");
    modal.body_rows = 3;
    let modal = rig.open(modal);
    let body = rig.ui.add(modal, Fill::new('B'));
    rig.ui.set_resizable(modal, Resizable::Both);
    rig.frame();
    let before = rig.ui.rect(body).h;
    rig.drag(2, (19, 6), (19, 16));
    assert!(rig.ui.rect(body).h > before);
}

#[test]
fn a_box_that_fits_its_body_grows_from_its_top_left_corner() {
    let (mut rig, _) = Rig::new(60, 24);
    let rows = Rc::new(Kept::new(2));
    let wanted = rows.clone();
    let mut modal: Modal<Shell> = Modal::new("fit").backdrop(Backdrop::None);
    modal.fit_body = Some(Box::new(move |_| Size::new(30, wanted.get())));
    let modal = rig.open(modal);
    let body = rig.ui.add(modal, Fill::new('B'));
    rig.frame();
    let before = rig.ui.rect(body);
    assert_eq!((before.w, before.h), (30, 2));
    rows.set(6);
    rig.ui.invalidate(modal);
    rig.frame();
    assert_eq!(rig.ui.rect(body), Rect::new(before.x, before.y, 30, 6));
}

#[test]
fn a_press_beside_the_box_closes_one_that_asks_for_it_and_goes_no_further() {
    let (mut rig, base) = Rig::new(40, 12);
    let mut modal = Modal::new("m").line("x");
    modal.outside_closes = true;
    rig.open(modal);
    rig.frame();
    rig.mouse(MouseKind::Press, 0, 1, 1);
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.mouse(MouseKind::Release, 0, 1, 1);
    assert_eq!(base.clicks.get(), 0);
}

#[test]
fn a_press_or_drag_leaving_a_box_closes_nothing() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.open(floating("p", "x"));
    rig.drag(0, (12, 5), (2, 10));
    assert_eq!(rig.ui.overlay_count(), 1);
    // and by default a press beside a dimming one closes nothing
    rig.open(Modal::new("m").line("x"));
    rig.click(1, 1);
    assert_eq!(rig.ui.overlay_count(), 2);
}

#[test]
fn a_press_in_a_higher_box_dismisses_nothing_and_one_beside_them_all_does() {
    let (mut rig, _) = Rig::new(80, 20);
    let mut lower = moved("lower", -25);
    lower.outside_closes = true;
    let lower = rig.open(lower);
    let top = rig.open(moved("top", 25));
    rig.frame();
    rig.click(60, 9);
    assert!(rig.ui.is_open(lower));
    rig.click(40, 10);
    assert!(!rig.ui.is_open(lower));
    assert_eq!(rig.top(), Some(top.into()));
}

#[test]
fn an_idle_window_costs_no_byte_and_no_paint() {
    let (mut rig, base) = Rig::new(40, 12);
    rig.open(floating("p", "static lines"));
    rig.frame();
    rig.frame();
    let before = base.paints.get();
    for _ in 0..3 {
        rig.frame();
        assert!(rig.out.is_empty());
    }
    assert_eq!(base.paints.get(), before);
}

#[test]
fn closing_a_backdrop_under_another_leaves_the_screen_below_alone() {
    let (mut rig, base) = Rig::new(30, 10);
    let a = rig.open(Modal::new("a").line("x"));
    let b = rig.open(Modal::new("b").line("y"));
    rig.frame();
    let before = base.paints.get();
    rig.ui.close(a);
    rig.frame();
    assert_eq!(base.paints.get(), before);
    assert_eq!(rig.top(), Some(b.into()));
}

// ---- what an overlay covers -----------------------------------------------------------

#[test]
fn an_overlay_covers_only_its_box_and_the_mouse_goes_through() {
    let (mut rig, base) = Rig::new(10, 4);
    let area = Rect::new(6, 1, 3, 2);
    let floater = rig.ui.open(Floater { area, taken: false, presses: Rc::default() });
    rig.frame();
    let count = |rig: &Rig, ch| (0..4).map(|y| rig.row(y).matches(ch).count()).sum::<usize>();
    assert_eq!((count(&rig, 'o'), count(&rig, 'T')), (6, 34));
    rig.click(6, 1);
    assert_eq!(base.clicks.get(), 1);
    rig.ui.get_mut(floater).unwrap().area = Rect::default();
    rig.frame();
    assert_eq!(count(&rig, 'T'), 40);
}

#[test]
fn an_overlay_that_keeps_its_place_is_not_raised_by_a_press() {
    let (mut rig, _) = Rig::new(10, 4);
    let presses = Rc::new(Kept::new(0));
    let area = Rect::new(0, 0, 4, 1);
    let under = rig.ui.open(Floater { area, taken: true, presses: presses.clone() });
    let area = Rect::new(6, 2, 3, 2);
    let over = rig.ui.open(Floater { area, taken: false, presses: Rc::default() });
    rig.frame();
    rig.click(1, 0);
    assert_eq!(presses.get(), 1);
    assert_eq!(rig.top(), Some(over.into()));
    rig.ui.bring_to_front(under);
    assert_eq!(rig.top(), Some(under.into()));
}

#[test]
fn a_press_on_a_menu_does_not_raise_it_over_what_was_opened_after_it() {
    let (mut rig, _) = Rig::new(30, 8);
    rig.menu(menu(vec![item("one"), item("two")], 0, 0));
    let area = Rect::new(20, 2, 3, 2);
    let over = rig.ui.open(Floater { area, taken: false, presses: Rc::default() });
    rig.frame();

    rig.mouse(MouseKind::Press, 0, 2, 1);

    assert_eq!(rig.top(), Some(over.into()));
}

// ---- context menus --------------------------------------------------------------------

fn item(label: &str) -> MenuItem<String> {
    MenuItem::new(label, label.to_string())
}

fn menu(items: Vec<MenuItem<String>>, x: i32, y: i32) -> ContextMenu<Shell> {
    ContextMenu::new(items, Point::new(x, y))
}

impl Rig {
    fn menu(&mut self, menu: ContextMenu<Shell>) -> Id<ContextMenu<Shell>> {
        let id = self.ui.open(menu);
        self.frame();
        id
    }

    fn find(&self, text: &str) -> Option<(i32, i32)> {
        (0..self.ui.size().h).find_map(|y| {
            let row = self.row(y);
            row.find(text).map(|at| (row[..at].chars().count() as i32, y))
        })
    }
}

#[test]
fn a_right_click_opens_the_menu_and_a_picked_row_is_said_once_it_is_gone() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.ui.set_menu(rig.under, |_, at| vec![item(&format!("at {},{}", at.x, at.y)), item("two")]);
    rig.mouse(MouseKind::Press, 2, 5, 3);
    rig.mouse(MouseKind::Release, 2, 5, 3);
    assert_eq!(rig.ui.overlay_count(), 1);
    assert_eq!(rig.ch(5, 3), '╭');
    rig.key(&KeyEvent::of(Key::Down));
    rig.key(&KeyEvent::of(Key::Enter));
    assert_eq!(rig.said(), ["two"]);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn a_right_clicks_menu_goes_with_the_widget_it_is_for() {
    let (mut rig, _) = Rig::new(40, 12);
    let child = rig.ui.add(rig.under, Fill::new('c'));
    rig.ui.style_mut(child).unwrap().grow = 1.0;
    rig.ui.set_menu(child, |_, _| vec![item("one")]);
    rig.frame();
    rig.mouse(MouseKind::Press, 2, 5, 3);
    rig.mouse(MouseKind::Release, 2, 5, 3);
    assert_eq!(rig.ui.overlay_count(), 1);

    rig.ui.remove(child);
    rig.frame();

    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn a_new_size_closes_a_right_clicks_menu_and_keeps_one_the_app_opened() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.ui.set_menu(rig.under, |_, _| vec![item("one")]);
    rig.mouse(MouseKind::Press, 2, 5, 3);
    rig.mouse(MouseKind::Release, 2, 5, 3);
    // the same size told again is no new one
    rig.ui.resize(40, 12);
    rig.frame();
    assert_eq!(rig.ui.overlay_count(), 1);
    rig.ui.resize(30, 10);
    rig.frame();
    assert_eq!(rig.ui.overlay_count(), 0);

    let open = rig.menu(menu(vec![item("one")], 25, 8));
    rig.ui.resize(20, 9);
    rig.frame();
    assert!(rig.ui.is_open(open));
    assert!(rig.anywhere("one"));
}

#[test]
fn an_open_menu_takes_every_key_and_a_press_beside_it_closes_it() {
    let (mut rig, base) = Rig::new(40, 12);
    rig.menu(menu(vec![item("a")], 0, 0));
    rig.key(&typed('z'));
    assert!(rig.said().is_empty());
    rig.click(30, 8);
    assert_eq!(rig.ui.overlay_count(), 0);
    assert_eq!(base.clicks.get(), 0);
}

#[test]
fn a_typed_key_picks_its_row_unless_other_keys_are_wanted() {
    let (mut rig, _) = Rig::new(40, 12);
    let mut copy = item("copy");
    copy.key = Some('y');
    rig.menu(menu(vec![copy], 0, 0));
    rig.key(&typed('y'));
    assert_eq!(rig.said(), ["copy"]);

    let mut copy = item("copy");
    copy.key = Some('y');
    let mut wants = menu(vec![copy, item("b")], 0, 0);
    wants.other_keys = Some(Box::new(|app, _, key| app.said.push(format!("other {}", key.ch))));
    rig.menu(wants);
    rig.key(&typed('y'));
    assert_eq!(rig.said(), ["other y"]);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn with_other_keys_the_arrows_and_enter_still_work_the_menu() {
    let (mut rig, _) = Rig::new(40, 12);
    let mut wants = menu(vec![item("a"), item("b")], 0, 0);
    wants.other_keys = Some(Box::new(|app, _, _| app.said.push("other".into())));
    rig.menu(wants);
    rig.key(&KeyEvent::of(Key::Down));
    rig.key(&KeyEvent::of(Key::Enter));
    assert_eq!(rig.said(), ["b"]);
}

#[test]
fn a_centred_menu_is_as_wide_as_its_widest_row() {
    let (mut rig, _) = Rig::new(40, 12);
    let mut copy = item("copy");
    copy.hint = Some("yy".into());
    let mut paste = item("paste here");
    paste.hint = Some("pp · ctrl+v".into());
    let mut keys = menu(vec![copy, paste], 3, 1);
    keys.title = "keys".into();
    keys.centered = true;
    rig.menu(keys);
    let w = 10 + 3 + 11 + 4;
    let (x, y) = ((40 - w) / 2, (12 - 4) / 2);
    let corners = (rig.ch(x, y), rig.ch(x + w - 1, y), rig.ch(x, y + 3));
    assert_eq!(corners, ('╭', '╮', '╰'));
}

#[test]
fn the_bar_fills_the_whole_row_and_a_list_to_read_has_none() {
    let (mut rig, _) = Rig::new(40, 12);
    let mut a = item("a");
    a.hint = Some("longer-hint".into());
    rig.menu(menu(vec![a, item("b")], 0, 0));
    let accent = rig.ui.theme().accent;
    for x in 1..1 + 3 + 11 + 4 - 2 {
        assert_eq!(rig.bg(x, 1), accent, "{x}");
    }

    let (mut rig, _) = Rig::new(40, 12);
    let mut list = menu(vec![item("copy")], 0, 0);
    list.selectable = false;
    list.other_keys = Some(Box::new(|app, _, key| app.said.push(format!("{:?}", key.key))));
    rig.menu(list);
    rig.mouse(MouseKind::Motion, 3, 3, 1);
    assert_ne!(rig.bg(2, 1), rig.ui.theme().accent);
    rig.key(&KeyEvent::of(Key::Enter));
    assert_eq!(rig.said(), ["Enter"]);
}

#[test]
fn a_menu_opens_on_the_row_it_is_told_and_passes_a_disabled_one() {
    let (mut rig, _) = Rig::new(40, 12);
    let rows = || {
        let mut off = item("off");
        off.enabled = false;
        vec![item("go"), off, item("size")]
    };
    let mut again = menu(rows(), 0, 0);
    again.set_cursor(1);
    assert_eq!(again.cursor(), 2);
    rig.menu(again);
    rig.key(&KeyEvent::of(Key::Enter));
    assert_eq!(rig.said(), ["size"]);
}

#[test]
fn a_disabled_row_is_faint_and_can_be_read() {
    let (mut rig, _) = Rig::new(40, 12);
    let mut off = item("off");
    off.enabled = false;
    rig.menu(menu(vec![item("go"), off], 0, 0));
    let theme = rig.ui.theme().clone();
    assert_ne!(theme.faint_ink(), theme.faint);
    let seen = |rig: &Rig| (rig.ch(2, 2), rig.fg(2, 2));
    assert_eq!(seen(&rig), ('o', theme.faint_ink()));
    let settings = OverlaySettings { original_look: true, ..rig.ui.overlay_settings() };
    rig.ui.set_overlay_settings(settings);
    rig.ui.invalidate_all();
    rig.frame();
    assert_eq!(seen(&rig), ('o', theme.faint));
}

#[test]
fn a_long_menu_shows_its_most_rows_and_scrolls_with_the_highlight_and_the_wheel() {
    let (mut rig, _) = Rig::new(40, 24);
    let mut long = menu((0..30).map(|i| item(&format!("item {i:02}"))).collect(), 2, 1);
    long.max_rows = Some(5);
    rig.menu(long);
    assert!(rig.anywhere("item 04") && !rig.anywhere("item 05"));
    assert!(rig.row(7).contains('▾'));
    for _ in 0..7 {
        rig.key(&KeyEvent::of(Key::Down));
    }
    assert!(rig.anywhere("item 07") && !rig.anywhere("item 02"));
    assert!(rig.row(1).contains('▴'));
    for _ in 0..3 {
        rig.mouse(MouseKind::WheelDown, 0, 5, 3);
    }
    assert!(rig.anywhere("item 16"));
    let (x, y) = rig.find("item 15").unwrap();
    rig.click(x, y);
    assert_eq!(rig.said(), ["item 15"]);
}

fn nested(x: i32) -> ContextMenu<Shell> {
    let code = MenuItem::sub("Code", vec![item("Comment"), item("Format")]);
    menu(vec![item("Copy"), code, item("Paste")], x, 0)
}

#[test]
fn a_submenu_opens_and_closes_with_the_arrows_and_a_pick_closes_them_all() {
    let (mut rig, _) = Rig::new(60, 14);
    let outer = rig.menu(nested(0));
    assert!(rig.row(2).contains('›'));
    rig.key(&KeyEvent::of(Key::Down));
    rig.key(&KeyEvent::of(Key::Right));
    assert_eq!(rig.ui.overlay_count(), 2);
    rig.key(&KeyEvent::of(Key::Left));
    assert_eq!(rig.ui.overlay_count(), 1);
    assert_eq!(rig.ui.get_mut(outer).unwrap().submenu(), None);
    // opened again, with the rows it gave back
    rig.key(&KeyEvent::of(Key::Enter));
    rig.key(&KeyEvent::of(Key::Down));
    rig.key(&KeyEvent::of(Key::Enter));
    assert_eq!(rig.said(), ["Format"]);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn resting_the_pointer_on_a_row_opens_its_submenu_beside_the_menu() {
    let (mut rig, _) = Rig::new(60, 14);
    let outer = rig.menu(nested(0));
    rig.mouse(MouseKind::Motion, 3, 3, 2);
    rig.frame();
    let (cx, cy) = rig.find("Comment").unwrap();
    let (kx, ky) = rig.find("Code").unwrap();
    assert!(cy == ky && cx > kx + 4, "{cx},{cy} {kx},{ky}");
    // the two frames stand side by side
    assert!(rig.row(ky).contains("││"), "{}", rig.row(ky));
    rig.mouse(MouseKind::Motion, 3, 3, 1);
    assert_eq!(rig.ui.get_mut(outer).unwrap().submenu(), None);
    rig.mouse(MouseKind::Motion, 3, 3, 2);
    rig.click(cx + 1, cy);
    assert_eq!(rig.said(), ["Comment"]);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn without_room_on_the_right_a_submenu_opens_on_the_left() {
    let (mut rig, _) = Rig::new(30, 14);
    rig.menu(nested(18));
    rig.key(&KeyEvent::of(Key::Down));
    rig.key(&KeyEvent::of(Key::Right));
    rig.frame();
    assert!(rig.find("Comment").unwrap().0 < rig.find("Code").unwrap().0);
}

// ---- tooltips and resting -------------------------------------------------------------

/// Every row is an item with its own hint, but for the third.
struct Rows {
    log: Rc<std::cell::RefCell<Vec<String>>>,
    count: i32,
    scrolls: bool,
}

impl Styled for Rows {}

impl Widget<Shell> for Rows {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { rests: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, _canvas: &mut Canvas<'_>) {}

    fn hover_item(&self, _cx: &View<'_, Shell>, _x: i32, y: i32) -> Option<u64> {
        (y < self.count).then_some(y as u64)
    }

    fn scrollable(&self, _cx: &View<'_, Shell>) -> bool {
        self.scrolls
    }

    fn tooltip(&self, _cx: &View<'_, Shell>, item: u64) -> Option<String> {
        (item != 2).then(|| format!("row {item}"))
    }

    fn rested(&mut self, _cx: &mut Cx<'_, Shell, ()>, at: Point) {
        self.log.borrow_mut().push(format!("rested {},{}", at.x, at.y));
    }

    fn unrested(&mut self, _cx: &mut Cx<'_, Shell, ()>, _next: WidgetId) {
        self.log.borrow_mut().push("unrested".into());
    }
}

/// Rows on the left half, the screen's filler on the right.
fn resting() -> (Rig, Rc<std::cell::RefCell<Vec<String>>>) {
    resting_on(i32::MAX, false)
}

fn resting_on(count: i32, scrolls: bool) -> (Rig, Rc<std::cell::RefCell<Vec<String>>>) {
    let (mut rig, _) = Rig::new(40, 10);
    let log = Rc::<std::cell::RefCell<Vec<String>>>::default();
    let root = rig.ui.root(Container::row());
    let rows = rig.ui.add(root, Rows { log: log.clone(), count, scrolls });
    let other = rig.ui.add(root, Fill::new('F'));
    for id in [rows.into(), WidgetId::from(other)] {
        rig.ui.style_mut(id).unwrap().grow = 1.0;
    }
    rig.under = other.into();
    rig.ui.set_default_tooltip_delay(Duration::from_millis(300));
    rig.frame();
    rig.step = Duration::from_millis(1);
    (rig, log)
}

impl Rig {
    fn move_to(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Motion, 3, x, y);
    }

    fn rest(&mut self) {
        let step = std::mem::replace(&mut self.step, Duration::from_millis(400));
        self.frame();
        self.step = Duration::from_millis(1);
        self.frame();
        self.step = step;
    }
}

#[test]
fn the_longest_tooltip_delay_never_comes_due() {
    let (mut rig, log) = resting();
    rig.ui.set_default_tooltip_delay(Duration::MAX);
    rig.move_to(3, 2);
    rig.rest();
    assert_eq!(rig.ui.rest_deadline(), Some(Duration::MAX));
    assert!(log.borrow().is_empty());
}

#[test]
fn a_resting_pointer_is_told_once_for_each_item_and_when_it_moves_on() {
    let (mut rig, log) = resting();
    let told = || std::mem::take(&mut *log.borrow_mut());
    rig.move_to(3, 2);
    assert!(told().is_empty());
    rig.rest();
    assert_eq!(told(), ["rested 3,2"]);
    rig.rest();
    rig.move_to(6, 2);
    rig.rest();
    assert!(told().is_empty());
    rig.move_to(6, 3);
    assert_eq!(told(), ["unrested"]);
    rig.rest();
    assert_eq!(told(), ["rested 6,3"]);
    rig.move_to(30, 3);
    assert_eq!(told(), ["unrested"]);
}

#[test]
fn each_item_has_its_own_hint_and_a_widget_the_one_it_was_given() {
    let (mut rig, _) = resting();
    rig.move_to(3, 1);
    assert!(!rig.anywhere("row 1"));
    rig.rest();
    assert!(rig.anywhere("row 1"));
    rig.move_to(3, 2);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.ui.set_tooltip(rig.under, "given\nby the app");
    rig.move_to(30, 3);
    rig.rest();
    assert!(rig.anywhere("given") && rig.anywhere("by the app"));
    // a press takes it away
    rig.click(30, 3);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn a_hint_is_gone_after_a_reattach_and_another_program() {
    let (mut rig, _) = resting();
    rig.ui.set_tooltip(rig.under, "tip");
    rig.ui.set_runner(|_| Some(0));
    for (column, away) in [
        (30, (|ui: &mut Ui<Shell>| ui.reattach()) as fn(&mut Ui<Shell>)),
        (3, |ui| {
            ui.run_external(&mut std::process::Command::new("true"), false);
        }),
    ] {
        rig.move_to(column, 3);
        rig.rest();
        assert_eq!(rig.ui.overlay_count(), 1);
        away(&mut rig.ui);
        rig.frame();
        assert_eq!(rig.ui.overlay_count(), 0);
    }
}

#[test]
fn the_loop_wakes_when_a_resting_pointer_is_due_its_tooltip() {
    let (mut rig, _) = resting();
    rig.ui.set_tooltip(rig.under, "tip");
    rig.move_to(30, 3);
    rig.frame();
    let limit = rig.ui.sleep_limit().expect("the rest is due");
    assert!(limit > Duration::from_millis(200) && limit <= Duration::from_millis(300), "{limit:?}");
}

#[test]
fn a_reattach_that_takes_a_hint_away_gives_the_keyboard_back() {
    let (mut rig, _) = resting();
    rig.ui.set_tooltip(rig.under, "tip");
    rig.ui.focus(rig.under);
    rig.move_to(30, 3);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 1);
    rig.ui.blur();
    rig.frame();
    rig.app.keyboard.clear();

    rig.ui.reattach();

    assert_eq!(rig.ui.focused(), Some(rig.under));
    // the terminal is entered first and the app told after
    assert!(rig.app.keyboard.is_empty());
    rig.frame();
    assert_eq!(rig.app.keyboard, [Some(rig.under)]);
}

#[test]
fn a_tooltip_casts_no_shadow() {
    let (mut rig, _) = resting();
    let tint = Color::palette(52);
    rig.ui.set_overlay_settings(OverlaySettings { shadows: true, ..rig.ui.overlay_settings() });
    themed(&mut rig, |theme| theme.shadow = Some(tint));
    rig.ui.set_tooltip(rig.under, "tip");
    rig.move_to(30, 3);
    rig.rest();
    assert!(rig.anywhere("tip"));
    assert!((0..10).all(|y| (0..40).all(|x| rig.bg(x, y) != tint)));
}

#[test]
fn a_popup_closed_before_it_was_drawn_leaves_no_trace() {
    let (mut rig, _) = Rig::new(10, 4);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    // the next frame is at the instant of the close, with the fold still whole
    rig.step = Duration::ZERO;

    let open = rig.ui.open(menu(vec![item("one")], 2, 1));
    rig.ui.close(open);
    rig.frame();

    assert_eq!((rig.ch(0, 0), rig.ch(2, 1)), ('T', 'T'));
}

#[test]
fn a_modal_blocks_the_mouse_before_it_is_first_drawn() {
    let (mut rig, base) = Rig::new(40, 12);
    rig.ui.open(Modal::new("m").backdrop(Backdrop::Clear));
    rig.mouse(MouseKind::Press, 0, 1, 1);
    rig.mouse(MouseKind::Release, 0, 1, 1);
    assert_eq!(base.clicks.get(), 0);
}

#[test]
fn a_modal_that_closes_itself_folds_shut_with_its_backdrop() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    rig.ui.open(Modal::new("m").backdrop(Backdrop::Clear));
    rig.frame();
    assert_eq!(rig.ch(0, 0), ' ');

    rig.step = Duration::ZERO;
    let mut parser = KeyParser::new();
    parser.feed(b"\x1b[27u", 0);
    while let Some(key) = parser.read_key() {
        rig.ui.dispatch_key(&mut rig.app, &key);
    }
    rig.frame();

    assert_eq!(rig.ch(0, 0), ' ');
}

#[test]
fn past_the_last_row_there_is_no_hint() {
    let (mut rig, _) = resting_on(3, false);
    rig.move_to(5, 8);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.move_to(5, 1);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 1);
}

#[test]
fn a_hint_stays_along_its_row_and_one_a_key_took_stays_away() {
    let (mut rig, _) = resting();
    rig.move_to(3, 1);
    rig.rest();
    let hint = rig.top().expect("shown");
    rig.move_to(9, 1);
    assert_eq!(rig.top(), Some(hint));
    rig.key(&typed('x'));
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.move_to(12, 1);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.move_to(12, 3);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 1);
}

#[test]
fn the_wheel_takes_a_hint_away_only_where_there_is_something_to_scroll() {
    for (scrolls, left) in [(true, 0), (false, 1)] {
        let (mut rig, _) = resting_on(i32::MAX, scrolls);
        rig.move_to(3, 1);
        rig.rest();
        rig.mouse(MouseKind::WheelDown, 0, 3, 2);
        rig.rest();
        assert_eq!(rig.ui.overlay_count(), left, "scrolls: {scrolls}");
    }
}

#[test]
fn the_wheel_drops_a_hint_that_is_still_to_come() {
    let (mut rig, _) = resting_on(i32::MAX, true);
    rig.move_to(3, 1);
    rig.mouse(MouseKind::WheelUp, 0, 3, 2);
    rig.rest();
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn a_click_that_closes_a_box_comes_between_two_clicks_beside_it() {
    let (mut rig, seen) = Rig::new(30, 10);
    rig.step = Duration::from_millis(1);
    rig.click(1, 9);
    rig.open(floating("a", "line"));
    rig.frame();
    let (x, y) = rig.find(" x ").expect("a close button");
    rig.click(x + 1, y);
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.click(1, 9);
    assert_eq!((seen.clicks.get(), seen.doubles.get()), (2, 0));
    rig.click(1, 9);
    assert_eq!(seen.doubles.get(), 1);
}

// ---- entrances and shadows ------------------------------------------------------------

/// A 20x10 screen of `T` whose overlays open and close over time.
fn animated() -> Rig {
    let (mut rig, _) = Rig::new(20, 10);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    rig
}

impl Rig {
    fn count(&self, ch: char) -> usize {
        (0..self.ui.size().h).map(|y| self.row(y).matches(ch).count()).sum()
    }

    /// A frame `ms` later.
    fn later(&mut self, ms: u64) {
        self.step = Duration::from_millis(ms);
        self.frame();
    }
}

#[test]
fn an_overlay_is_whole_at_once_without_animations() {
    let (mut rig, _) = Rig::new(20, 10);
    rig.ui.open(Fill::new('#'));
    rig.later(0);
    assert_eq!(rig.count('#'), 200);
}

#[test]
fn an_overlay_grows_out_of_its_centre() {
    let mut rig = animated();
    rig.ui.open(Fill::new('#'));
    rig.later(0);
    let first = rig.count('#');
    assert!(first > 0 && first < 200, "{first}");
    assert_eq!((rig.ch(10, 4), rig.ch(0, 0)), ('#', 'T'));
    rig.later(60);
    assert!(rig.count('#') > first);
    rig.later(300);
    assert_eq!(rig.count('#'), 200);
}

#[test]
fn closing_folds_back_and_leaves_no_trace() {
    let mut rig = animated();
    let open = rig.ui.open(Fill::new('#'));
    rig.later(400);
    rig.ui.close(open);
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.later(70);
    let folding = rig.count('#');
    assert!(folding > 0 && folding < 200, "{folding}");
    rig.later(300);
    assert_eq!(rig.count('#'), 0);
}

#[test]
fn closing_while_opening_folds_from_where_it_was() {
    let mut rig = animated();
    let open = rig.ui.open(Fill::new('#'));
    rig.later(0);
    let shown = rig.count('#');
    rig.ui.close(open);
    rig.later(0);
    assert_eq!(rig.count('#'), shown);
    rig.later(400);
    assert_eq!(rig.count('#'), 0);
}

#[test]
fn an_overlay_hidden_while_opening_starts_over_when_shown() {
    let mut rig = animated();
    let open = rig.ui.open(Fill::new('#'));
    rig.later(0);
    let first = rig.count('#');
    rig.ui.hide(open);
    rig.later(30);
    assert!(rig.ui.show(open));
    rig.later(0);
    assert_eq!(rig.count('#'), first);
}

/// A card in the middle of a screen of one background, with shadows on.
fn card_over(bg: Color) -> Rig {
    let (mut rig, _) = Rig::new(20, 10);
    rig.ui.set_overlay_settings(OverlaySettings { shadows: true, ..rig.ui.overlay_settings() });
    let root = rig.ui.root(Container::column());
    let under = rig.ui.add(root, Tinted(bg));
    rig.ui.style_mut(under).unwrap().grow = 1.0;
    rig.ui.open(Floater { area: Rect::new(5, 3, 8, 4), taken: false, presses: Rc::default() });
    rig.frame();
    rig
}

struct Tinted(Color);

impl Styled for Tinted {}

impl Widget<Shell> for Tinted {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        canvas.fill(self.0);
    }
}

#[test]
fn a_card_darkens_what_is_below_and_right_of_it() {
    let scene = Color::rgb(100, 100, 100);
    let rig = card_over(scene);
    let dark = Color::rgb(50, 50, 50);
    assert_eq!([rig.bg(13, 4), rig.bg(14, 4), rig.bg(8, 7)], [dark; 3]);
    assert_eq!(rig.bg(13, 3), scene);
}

#[test]
fn a_shadow_leaves_the_terminals_own_background_alone() {
    let rig = card_over(Color::DEFAULT);
    assert_eq!([rig.bg(13, 4), rig.bg(8, 7)], [Color::DEFAULT; 2]);
}

#[test]
fn what_covers_the_whole_screen_casts_no_shadow() {
    let (mut rig, _) = Rig::new(20, 10);
    rig.ui.set_overlay_settings(OverlaySettings { shadows: true, ..rig.ui.overlay_settings() });
    rig.ui.open(Fill::new('#'));
    rig.frame();
    assert_eq!(rig.count('#'), 200);
    let ground = rig.ui.theme().overlay_ground();
    assert!((0..20).all(|x| rig.bg(x, 9) == ground));
}

#[test]
fn a_dimming_modal_opened_before_the_first_frame_leaves_nothing_to_send() {
    let mut ui: Ui<Shell> = Ui::new(20, 5);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::column());
    ui.add(root, Fill::new('T'));
    ui.open(Modal::new("title").line("body").chip("Ok"));
    let (mut app, mut out) = (Shell::default(), Vec::new());
    ui.frame(&mut app, &mut out);
    out.clear();
    ui.frame(&mut app, &mut out);
    assert!(out.is_empty() && !ui.animating());
}

#[test]
fn what_an_overlay_leaves_unpainted_does_not_show_the_one_before() {
    let (mut rig, _) = Rig::new(20, 10);
    let first = rig.ui.open(Fill::new('#'));
    rig.frame();
    rig.ui.close(first);
    rig.frame();
    // paints nothing
    rig.ui.open(Rows { log: Rc::default(), count: 0, scrolls: false });
    rig.frame();
    assert_eq!((rig.count('#'), rig.count('T')), (0, 0));
}

#[test]
fn what_shrinks_inside_an_overlay_leaves_nothing_of_itself() {
    let (mut rig, _) = Rig::new(20, 10);
    let open = rig.ui.open(Container::column());
    let child = rig.ui.add(open, Fill::new('#'));
    rig.ui.style_mut(child).unwrap().height = Some(4);
    rig.frame();
    assert_eq!(rig.count('#'), 80);
    rig.ui.style_mut(child).unwrap().height = Some(1);
    rig.frame();
    assert_eq!(rig.count('#'), 20);
}

// ---- shown again, and who opened what ---------------------------------------------------

/// Opens a menu, or a modal, over the screen when clicked, and keeps what it opened.
struct Opener {
    modal: bool,
    opened: Rc<Kept<Option<WidgetId>>>,
}

impl Styled for Opener {}

impl Widget<Shell> for Opener {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        canvas.text(0, 0, "open", Default::default());
    }

    fn click(&mut self, cx: &mut Cx<'_, Shell, ()>, at: Point) {
        let opened = if self.modal {
            cx.ui.open(floating("own", "l")).into()
        } else {
            cx.ui.open(menu(vec![item("one")], at.x, at.y)).into()
        };
        self.opened.set(Some(opened));
    }
}

fn opener(modal: bool) -> (Opener, Rc<Kept<Option<WidgetId>>>) {
    let opened = Rc::default();
    (Opener { modal, opened: Rc::clone(&opened) }, opened)
}

#[test]
fn a_pick_closes_a_menu_a_widget_opened_and_nothing_else() {
    let (mut rig, _) = Rig::new(30, 12);
    let mut host = floating("host", "l");
    host.body_rows = 3;
    let host = rig.open(host);
    let (widget, opened) = opener(false);
    let widget = rig.ui.add(host, widget);
    rig.ui.style_mut(widget).unwrap().height = Some(2);
    rig.frame();
    let at = rig.ui.rect(widget);
    rig.click(at.x, at.y);
    let menu = opened.get().expect("a menu");

    rig.key(&KeyEvent::of(Key::Enter));

    assert_eq!(rig.said(), ["one"]);
    assert!(!rig.ui.is_open(menu));
    assert!(rig.ui.is_open(host));
}

fn three_deep() -> ContextMenu<Shell> {
    let third = MenuItem::sub("third", vec![item("deep")]);
    menu(vec![MenuItem::sub("second", vec![third]), item("other")], 1, 1)
}

/// Opens the first row's submenu, and its first row's.
fn walk_in(rig: &mut Rig) {
    rig.key(&KeyEvent::of(Key::Right));
    rig.key(&KeyEvent::of(Key::Right));
}

#[test]
fn a_submenu_closed_with_one_open_beside_it_keeps_the_rows_of_both() {
    let (mut rig, _) = Rig::new(40, 12);
    let root = rig.ui.open(three_deep());
    rig.frame();
    walk_in(&mut rig);
    assert!(rig.anywhere("deep"));
    let second = rig.ui.get(root).unwrap().submenu().expect("open");

    rig.ui.close(second);
    rig.frame();
    assert_eq!(rig.ui.overlay_count(), 1);
    walk_in(&mut rig);

    assert!(rig.anywhere("deep"), "{:?}", rig.said());
    assert_eq!(rig.ui.overlay_count(), 3);
}

#[test]
fn a_submenu_hidden_and_shown_again_has_its_rows() {
    let (mut rig, _) = Rig::new(40, 12);
    let root = rig.ui.open(three_deep());
    rig.frame();
    walk_in(&mut rig);
    let second = rig.ui.get(root).unwrap().submenu().expect("open");

    rig.ui.hide(second);
    rig.frame();
    assert_eq!(rig.ui.overlay_count(), 1);
    assert!(rig.ui.show(second));
    rig.frame();

    assert!(rig.anywhere("third"));
    assert_eq!(rig.ui.get(root).unwrap().submenu(), Some(second));
    rig.key(&KeyEvent::of(Key::Right));
    assert!(rig.anywhere("deep"));
}

#[test]
fn a_menu_shown_again_and_closed_before_a_frame_leaves_no_trace() {
    let (mut rig, _) = Rig::new(30, 7);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    let open = rig.menu(menu(vec![item("one")], 2, 1));
    rig.ui.hide(open);
    rig.frame();
    rig.frame();
    rig.step = Duration::ZERO;

    rig.ui.show(open);
    rig.ui.close(open);
    rig.frame();

    for y in 0..7 {
        assert_eq!(rig.row(y), "T".repeat(30), "row {y}");
    }
}

#[test]
fn a_press_before_a_menu_was_on_screen_chooses_and_closes_nothing() {
    for (x, y) in [(35, 10), (4, 2)] {
        let (mut rig, base) = Rig::new(40, 12);
        let open = rig.menu(menu(vec![item("one")], 2, 1));
        rig.ui.hide(open);
        rig.frame();

        rig.ui.show(open);
        rig.click(x, y);

        assert!(rig.ui.is_open(open), "({x}, {y})");
        assert_eq!(base.clicks.get(), 0, "({x}, {y})");
        assert!(rig.app.said.is_empty(), "({x}, {y})");
        // once drawn it takes the next one
        rig.frame();
        rig.click(35, 10);
        assert!(!rig.ui.is_open(open));
    }
}

#[test]
fn a_press_before_a_modal_was_on_screen_does_not_close_it() {
    let (mut rig, base) = Rig::new(40, 12);
    let mut modal = Modal::new("m").backdrop(Backdrop::Clear);
    modal.outside_closes = true;
    let open = rig.ui.open(modal);

    rig.mouse(MouseKind::Press, 0, 1, 1);
    rig.mouse(MouseKind::Release, 0, 1, 1);

    assert!(rig.ui.is_open(open));
    assert_eq!(base.clicks.get(), 0);
    rig.frame();
    rig.click(1, 1);
    assert!(!rig.ui.is_open(open));
}

#[test]
fn what_a_widget_opened_stays_its_own_while_hidden() {
    let (mut rig, _) = Rig::new(40, 12);
    let top = rig.ui.parent(rig.under).unwrap();
    let (widget, opened) = opener(true);
    let widget = rig.ui.add(top, widget);
    rig.ui.style_mut(widget).unwrap().height = Some(2);
    rig.frame();
    let at = rig.ui.rect(widget);
    rig.click(at.x, at.y);
    let modal = opened.get().expect("a modal");

    // off the screen, it has nowhere to show what it opened
    rig.ui.hide(modal);
    rig.ui.detach(widget);
    rig.frame();
    assert!(!rig.ui.show(modal));
    rig.ui.attach(top, widget);
    assert!(rig.ui.show(modal));
    rig.frame();

    // and it goes with its opener, shown or hidden
    rig.ui.remove(widget);
    assert!(!rig.ui.is_open(modal));

    let (widget, opened) = opener(true);
    let widget = rig.ui.add(top, widget);
    rig.ui.style_mut(widget).unwrap().height = Some(2);
    rig.frame();
    let at = rig.ui.rect(widget);
    rig.click(at.x, at.y);
    let modal = opened.get().expect("a modal");
    rig.ui.hide(modal);
    rig.ui.remove(widget);
    assert!(!rig.ui.show(modal));
}

#[test]
fn what_closes_with_a_focused_widget_hands_the_keyboard_to_nobody() {
    let (mut rig, _) = Rig::new(40, 12);
    let top = rig.ui.parent(rig.under).unwrap();
    let (widget, opened) = opener(true);
    let widget = rig.ui.add(top, widget);
    rig.ui.style_mut(widget).unwrap().height = Some(2);
    rig.frame();
    rig.ui.focus(rig.under);
    let at = rig.ui.rect(widget);
    rig.click(at.x, at.y);
    let modal = opened.get().expect("a modal");
    rig.ui.focus(widget);

    rig.ui.detach(widget);
    assert!(!rig.ui.is_open(modal));
    assert_eq!(rig.ui.focused(), None);
}

#[test]
fn what_was_under_the_pointer_in_a_hidden_overlay_comes_back_unmarked() {
    let (mut rig, _) = Rig::new(30, 12);
    let modal = rig.open(floating("m", "l"));
    rig.frame();
    rig.mouse(MouseKind::Press, 0, 15, 6);
    rig.mouse(MouseKind::Motion, 0, 15, 6);
    let marks = |ui: &Ui<Shell>| (ui.store.hovered, ui.store.pressed);
    let (hovered, pressed) = marks(&rig.ui);
    assert!(hovered.is_some() && hovered != Some(rig.under));
    assert!(pressed.is_some() && pressed != Some(rig.under));

    rig.ui.hide(modal);
    rig.ui.show(modal);
    rig.frame();
    assert_eq!(marks(&rig.ui), (None, None));
}

#[test]
fn a_pick_in_a_submenu_gives_the_keyboard_to_who_had_it_when_the_submenu_opened() {
    let (mut rig, _) = Rig::new(40, 12);
    let top = rig.ui.parent(rig.under).unwrap();
    let later = rig.ui.add(top, opener(false).0);
    rig.frame();
    rig.ui.focus(rig.under);
    rig.ui.open(menu(vec![MenuItem::sub("more", vec![item("deep")])], 1, 1));
    rig.frame();
    rig.ui.focus(later);
    rig.key(&KeyEvent::of(Key::Enter));
    rig.ui.blur();

    rig.key(&KeyEvent::of(Key::Enter));

    assert_eq!(rig.said(), ["deep"]);
    assert_eq!(rig.ui.focused(), Some(later.into()));
}

#[test]
fn the_keyboard_comes_back_whatever_order_pop_ups_close_in() {
    let (mut rig, _) = Rig::new(40, 12);
    rig.ui.focus(rig.under);
    let first = rig.ui.open(crate::widgets::Prompt::new("one?", ""));
    rig.frame();
    let second = rig.ui.open(crate::widgets::Prompt::new("two?", ""));
    rig.frame();

    rig.ui.close(first);
    rig.frame();
    rig.ui.close(second);
    rig.frame();

    assert_eq!(rig.ui.focused(), Some(rig.under));
}

#[test]
fn an_overlay_closed_while_opening_animates_no_longer_than_its_fold() {
    let (mut rig, _) = Rig::new(20, 6);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    rig.step = Duration::ZERO;
    let id = rig.open(Modal::new("m").line("text"));
    rig.frame();
    rig.ui.close(id);
    assert!(rig.ui.animating());
    // past the fold, short of the entrance
    rig.step = rig.ui.overlay_settings().exit;
    rig.frame();
    assert!(!rig.ui.animating());
}

#[test]
fn a_resize_ends_the_fold_along_with_its_frame() {
    let (mut rig, _) = Rig::new(20, 6);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    let id = rig.open(Modal::new("m").line("text"));
    rig.frame();
    rig.ui.close(id);
    assert!(rig.ui.animating());
    rig.ui.resize(21, 6);
    rig.frame();
    assert!(!rig.ui.animating());
}

// ---- the look ---------------------------------------------------------------------------

/// The cells of `area` that still show the terminal's own background.
fn holes(rig: &Rig, area: Rect) -> Vec<Point> {
    let cells = (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
    cells.filter(|&(x, y)| rig.bg(x, y).is_default()).map(|(x, y)| Point::new(x, y)).collect()
}

/// The box whose top left and bottom right corners are on screen.
fn framed(rig: &Rig) -> Rect {
    let find = |ch: char| {
        let rows = (0..rig.ui.size().h).find_map(|y| {
            (0..rig.ui.size().w).find(|&x| rig.ch(x, y) == ch).map(|x| Point::new(x, y))
        });
        rows.expect("a corner")
    };
    let (from, to) = (find('╭'), find('╯'));
    Rect::new(from.x, from.y, to.x - from.x + 1, to.y - from.y + 1)
}

fn themed(rig: &mut Rig, change: impl FnOnce(&mut Theme)) {
    let mut theme = rig.ui.theme().clone();
    change(&mut theme);
    rig.ui.set_theme(theme);
    rig.frame();
}

#[test]
fn a_box_stands_on_one_solid_ground_whatever_the_panel() {
    for panel in [Color::palette(233), Color::DEFAULT] {
        let (mut rig, _) = Rig::new(40, 14);
        themed(&mut rig, |theme| theme.panel_bg = panel);
        rig.open(Modal::new("title").line("text").chip("one").chip("two"));
        rig.frame();
        assert_eq!(holes(&rig, framed(&rig)), [], "{panel:?}");
        // beside the box nothing is filled
        assert_eq!(rig.bg(0, 0), Color::DEFAULT);
    }
    let (mut rig, _) = Rig::new(40, 14);
    let rows = vec![MenuItem::new("a", String::new()), MenuItem::separator()];
    let mut menu = ContextMenu::new(rows, Point::new(3, 2));
    menu.title = "menu".into();
    themed(&mut rig, |theme| theme.panel_bg = Color::DEFAULT);
    rig.ui.open(menu);
    rig.frame();
    assert_eq!(holes(&rig, framed(&rig)), []);
}

#[test]
fn a_theme_may_leave_its_overlays_see_through() {
    let (mut rig, _) = Rig::new(40, 14);
    themed(&mut rig, |theme| {
        theme.panel_bg = Color::DEFAULT;
        theme.overlay = Some(Color::DEFAULT);
    });
    rig.open(Modal::new("title").line("text"));
    rig.frame();
    let boxed = framed(&rig);
    assert_eq!(rig.bg(boxed.x, boxed.y), Color::DEFAULT);
    assert_eq!(holes(&rig, boxed).len() as i32, boxed.w * boxed.h);
}

#[test]
fn coloured_grounds_fade_behind_a_dimming_modal() {
    let (mut rig, _) = Rig::new(30, 12);
    let root = rig.ui.root(Container::column());
    let under = rig.ui.add(root, Tinted(Color::rgb(200, 100, 0)));
    rig.ui.style_mut(under).unwrap().grow = 1.0;
    themed(&mut rig, |theme| theme.panel_bg = Color::rgb(0, 0, 0));
    rig.open(Modal::new("t").line("x"));
    rig.frame();
    let faded = Color::rgb(100, 50, 0);
    assert_eq!(rig.bg(29, 11), faded);
    // once, however often the screen is put together again
    rig.ui.invalidate(under);
    rig.frame();
    assert_eq!(rig.bg(29, 11), faded);
}

#[test]
fn no_shadow_spoils_a_character_on_the_terminals_own_background() {
    let (mut rig, _) = Rig::new(20, 10);
    rig.ui.set_overlay_settings(OverlaySettings { shadows: true, ..rig.ui.overlay_settings() });
    rig.ui.open(Floater { area: Rect::new(5, 3, 8, 4), taken: false, presses: Rc::default() });
    for style in [ShadowStyle::Block, ShadowStyle::Soft] {
        themed(&mut rig, |theme| (theme.shadow_style, theme.text) = (style, Color::rgb(9, 9, 9)));
        assert_eq!(
            (rig.ch(13, 4), rig.fg(13, 4), rig.bg(13, 4)),
            ('T', Color::DEFAULT, Color::DEFAULT)
        );
    }
    // one the theme names shows there
    let tint = Color::palette(52);
    themed(&mut rig, |theme| (theme.shadow_style, theme.shadow) = (ShadowStyle::Block, Some(tint)));
    assert_eq!(rig.bg(13, 4), tint);
}

#[test]
fn one_button_is_filled_and_the_x_waits_for_the_pointer() {
    let (mut rig, _) = Rig::new(40, 14);
    rig.open(Modal::new("t").line("x").chip("yes").chip("no"));
    rig.frame();
    let theme = rig.ui.theme().clone();
    let boxed = framed(&rig);
    let buttons = boxed.bottom() - 3;
    // a blank row above the buttons and one below
    assert!(
        [buttons - 1, buttons + 1]
            .iter()
            .all(|&y| { (boxed.x + 1..boxed.right() - 1).all(|x| rig.ch(x, y) == ' ') })
    );
    let at = |word: &str| {
        let byte = rig.row(buttons).find(word).expect("a button");
        rig.row(buttons)[..byte].chars().count() as i32
    };
    let (yes, no) = (at("yes"), at("no"));
    assert_eq!((rig.bg(yes, buttons), rig.bg(no, buttons)), (theme.accent, theme.faint));
    let cross = (boxed.right() - 3, boxed.y);
    assert_eq!((rig.ch(cross.0, cross.1), rig.fg(cross.0, cross.1)), ('x', theme.dim));
    rig.mouse(MouseKind::Motion, -1, cross.0, cross.1);
    assert_eq!(rig.bg(cross.0, cross.1), theme.danger);
    rig.mouse(MouseKind::Motion, -1, 0, 0);
    assert_eq!(rig.fg(cross.0, cross.1), theme.dim);
}

#[test]
fn a_body_has_a_blank_row_above_and_below() {
    let (mut rig, _) = Rig::new(40, 14);
    let mut modal = Modal::new("t").chip("ok");
    modal.body_rows = 1;
    let id = rig.open(modal);
    let body = rig.ui.add(id, Fill::new('#'));
    rig.ui.style_mut(body).unwrap().grow = 1.0;
    rig.frame();
    let boxed = framed(&rig);
    let rows: Vec<bool> =
        (boxed.y + 1..boxed.bottom() - 1).map(|y| rig.row(y).contains('#')).collect();
    assert_eq!(rows, [false, true, false, false, false]);
    assert!(rig.row(boxed.bottom() - 3).contains("ok"));
}

#[test]
fn a_shadow_leaves_what_is_on_a_coloured_ground_legible() {
    let rig = card_over(Color::palette(252));
    let dark = Color::palette(252).faded(Color::rgb(0, 0, 0), 0.5);
    assert_eq!(rig.bg(13, 4), dark);
    assert!(dark.to_rgb().luma() > 100);
}

#[test]
fn what_changes_under_a_modal_asks_for_one_frame_and_no_more() {
    for (backdrop, original_look) in
        [(Backdrop::Dim, false), (Backdrop::Dim, true), (Backdrop::Clear, false)]
    {
        let (mut rig, _) = Rig::new(30, 12);
        let settings = OverlaySettings { original_look, ..rig.ui.overlay_settings() };
        rig.ui.set_overlay_settings(settings);
        rig.open(Modal::new("t").backdrop(backdrop));
        rig.frame();
        rig.frame();
        rig.ui.invalidate(rig.under);
        rig.frame();
        assert!(!rig.ui.frames_follow(), "{backdrop:?} {original_look}");
    }
}

#[test]
fn left_and_right_move_the_main_button_and_enter_presses_it() {
    let (mut rig, _) = Rig::new(40, 14);
    let modal = rig.open(Modal::new("t").chip("yes").chip("no"));
    rig.ui.focus(modal);
    rig.frame();
    let filled = |rig: &Rig| {
        let accent = rig.ui.theme().accent;
        let of = |label: &str| {
            let (x, y) = rig.find(label).unwrap();
            rig.bg(x, y) == accent
        };
        (of("yes"), of("no"))
    };
    let arrow = |key| KeyEvent::of(key);
    assert_eq!(filled(&rig), (true, false));
    rig.key(&arrow(Key::Right));
    rig.key(&arrow(Key::Right));
    rig.frame();
    assert_eq!(filled(&rig), (false, true));
    rig.key(&arrow(Key::Enter));
    assert_eq!(rig.said(), ["t Chip(1)"]);
    rig.key(&arrow(Key::Left));
    rig.key(&arrow(Key::Enter));
    rig.key(&typed('2'));
    assert_eq!(rig.said(), ["t Chip(0)", "t Chip(1)"]);
}

#[test]
fn a_field_in_a_modal_keeps_its_arrows() {
    let (mut rig, _) = Rig::new(40, 14);
    let mut modal = Modal::new("t").chip("yes").chip("no");
    modal.body_rows = 1;
    let modal = rig.open(modal);
    let field = rig.ui.add(modal, TextField::new());
    rig.ui.focus(field);
    rig.frame();
    rig.key(&typed('a'));
    rig.key(&typed('b'));
    rig.key(&KeyEvent::of(Key::Left));
    rig.key(&typed('c'));
    rig.key(&KeyEvent::of(Key::Right));
    assert_eq!(rig.ui.get(field).unwrap().text(), "acb");
    assert_eq!(rig.ui.get(modal).unwrap().main, 0);
}

#[test]
fn the_x_of_a_modal_without_a_backdrop_is_quiet_once_the_pointer_has_left() {
    let (mut rig, _) = Rig::new(40, 14);
    rig.open(Modal::new("t").line("x").backdrop(Backdrop::None));
    rig.frame();
    let (x, y) = rig.find(" x ").unwrap();
    let quiet = rig.bg(x + 1, y);
    rig.mouse(MouseKind::Motion, 3, x + 1, y);
    rig.frame();
    assert_ne!(rig.bg(x + 1, y), quiet);
    rig.mouse(MouseKind::Motion, 3, x + 1, y - 1);
    rig.frame();
    assert_eq!(rig.bg(x + 1, y), quiet);
}

#[test]
fn a_button_of_a_modal_without_a_backdrop_is_quiet_once_the_pointer_has_left() {
    let (mut rig, _) = Rig::new(40, 14);
    rig.open(Modal::new("t").line("x").chip("1 no").chip("2 yes").backdrop(Backdrop::None));
    rig.frame();
    let (x, y) = rig.find("2 yes").unwrap();
    let quiet = rig.bg(x, y);
    rig.mouse(MouseKind::Motion, 3, x, y);
    rig.frame();
    assert_ne!(rig.bg(x, y), quiet);
    rig.mouse(MouseKind::Motion, 3, 0, 0);
    rig.frame();
    assert_eq!(rig.bg(x, y), quiet);
}

#[test]
fn a_field_in_an_overlay_stands_out_from_its_ground() {
    for panel in [Color::DEFAULT, Color::palette(235), Color::rgb(240, 240, 240)] {
        let (mut rig, _) = Rig::new(40, 14);
        let mut theme = rig.ui.theme().clone();
        theme.panel_bg = panel;
        theme.field = None;
        rig.ui.set_theme(theme);
        let mut modal = Modal::new("t").chip("ok");
        modal.body_rows = 1;
        let modal = rig.open(modal);
        let field = rig.ui.add(modal, TextField::new().placeholder("name"));
        rig.frame();
        let (x, y) = rig.find("name").unwrap();
        let (_, chip) = rig.find("ok").unwrap();
        assert_ne!(rig.bg(x, y), rig.bg(x, chip - 1), "{panel:?}");
        assert!(rig.ui.get(field).is_some());
    }
}

/// Rows of text on a mix of grounds, for the screen under the overlays.
struct Noise {
    rows: Vec<(char, Color, Color)>,
}

impl Styled for Noise {}

impl Widget<Shell> for Noise {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        let size = canvas.size();
        for y in 0..size.h {
            let (ch, fg, bg) = self.rows[y as usize % self.rows.len()];
            for x in 0..size.w {
                if let Some(at) = canvas.cell(x, y) {
                    *at = Cell::new(if x % 3 == 0 || ch == ' ' { ch } else { '.' }, fg, bg);
                }
            }
        }
    }
}

fn below(seed: &mut u64, n: i32) -> i32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % n as u64) as i32
}

#[test]
fn composing_the_written_rows_gives_the_cells_of_composing_the_whole_screen() {
    let light = Color::rgb(250, 250, 250);
    let colours =
        [Color::DEFAULT, Color::palette(1), Color::palette(236), Color::rgb(90, 60, 30), light];
    for scenario in 0..300 {
        let mut seed = 0x9e37_79b9_u64 + scenario * 7919;
        let seed = &mut seed;
        let (mut rig, _) = Rig::new(30, 12);
        let root = rig.ui.root(Container::column());
        let noise = rig.ui.add(root, Noise { rows: vec![('a', colours[1], colours[0]); 12] });
        rig.ui.style_mut(noise).unwrap().grow = 1.0;
        let animate = below(seed, 3) == 0;
        rig.ui.set_overlay_settings(OverlaySettings { animate, ..rig.ui.overlay_settings() });
        if animate {
            rig.step = Duration::from_millis(30);
        }
        let mut modals: Vec<Id<Modal<Shell>>> = Vec::new();
        let mut done = Vec::new();
        for _ in 0..30 {
            modals.retain(|&id| rig.ui.get(id).is_some());
            let which = below(seed, modals.len().max(1) as i32) as usize;
            let act = below(seed, 14);
            done.push(act);
            match act {
                0..=2 => {
                    let row = below(seed, 12) as usize;
                    let (fg, bg) = (below(seed, 5) as usize, below(seed, 5) as usize);
                    // blanks too: a shadow strip is drawn by what text it crosses
                    let ch =
                        [' ', char::from(b'a' + below(seed, 26) as u8)][below(seed, 2) as usize];
                    rig.ui.get_mut(noise).unwrap().rows[row] = (ch, colours[fg], colours[bg]);
                    rig.ui.invalidate(noise);
                }
                3 if modals.len() < 3 => {
                    let backdrop = [Backdrop::Dim, Backdrop::None][below(seed, 2) as usize];
                    let mut modal = Modal::new("m").line("one").chip("yes").chip("no");
                    modal.backdrop = backdrop;
                    modal.body_rows = below(seed, 2);
                    let body = modal.body_rows > 0;
                    let modal = rig.open(modal);
                    if body {
                        let field = rig.ui.add(modal, TextField::new());
                        rig.ui.focus(field);
                    }
                    modals.push(modal);
                }
                4 if !modals.is_empty() => rig.ui.close(modals.remove(which)),
                5 if !modals.is_empty() => {
                    let modal = modals[which];
                    let offset = Point::new(below(seed, 30) - 15, below(seed, 10) - 5);
                    rig.ui.get_mut(modal).unwrap().offset = offset;
                    rig.ui.invalidate(modal);
                }
                6 if !modals.is_empty() => {
                    let modal = modals[which];
                    let line = "x".repeat(below(seed, 12) as usize);
                    rig.ui.get_mut(modal).unwrap().lines = vec![line];
                    rig.ui.invalidate(modal);
                }
                7 => rig.key(&typed('q')),
                8 => rig.ui.resize(20 + below(seed, 20), 6 + below(seed, 8)),
                9 => rig.mouse(MouseKind::Motion, 3, below(seed, 30), below(seed, 12)),
                10 => {
                    let mut settings = rig.ui.overlay_settings();
                    settings.shadows = !settings.shadows;
                    rig.ui.set_overlay_settings(settings);
                }
                11 => {
                    let mut theme = rig.ui.theme().clone();
                    theme.shadow_style =
                        [ShadowStyle::Block, ShadowStyle::Soft][below(seed, 2) as usize];
                    theme.panel_bg = colours[below(seed, 5) as usize];
                    theme.shadow = [None, Some(Color::rgb(150, 150, 150))][below(seed, 2) as usize];
                    rig.ui.set_theme(theme);
                }
                12 => {
                    let at = Point::new(below(seed, 25), below(seed, 8));
                    let items = (0..3).map(|i| item(&format!("item {i}"))).collect();
                    rig.ui.open(menu(items, at.x, at.y));
                }
                _ => rig.key(&KeyEvent::of(Key::Escape)),
            }
            rig.frame();
            if rig.ui.overlays.shown().is_none() {
                continue;
            }
            let written = rig.ui.screen().cells().to_vec();
            rig.ui.overlays.live = false;
            rig.ui.compose_layers();
            let whole = rig.ui.screen().cells();
            let width = rig.ui.size().w as usize;
            if let Some(at) = written.iter().zip(whole).position(|(a, b)| a != b) {
                panic!(
                    "scenario {scenario}, cell {},{}: {:?} for {:?}, after {done:?}",
                    at % width,
                    at / width,
                    written[at],
                    whole[at]
                );
            }
        }
    }
}

#[test]
fn a_new_theme_shows_in_a_shadow_over_rows_nothing_paints() {
    let mut ui: Ui<Shell> = Ui::new(30, 12);
    ui.set_theme(Theme::NIGHT);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.set_overlay_settings(OverlaySettings {
        animate: false,
        shadows: true,
        ..ui.overlay_settings()
    });
    ui.root(Container::column());
    ui.open(Modal::new("t").line("x").backdrop(Backdrop::None));
    let (mut app, mut out) = (Shell::default(), Vec::new());
    let mut theme = ui.theme().clone();
    theme.shadow = Some(Color::palette(17));
    ui.set_theme(theme.clone());
    ui.frame(&mut app, &mut out);
    let shaded = |ui: &Ui<Shell>, color| ui.screen().cells().iter().any(|c| c.bg == color);
    assert!(shaded(&ui, Color::palette(17)));
    theme.shadow = Some(Color::palette(52));
    ui.set_theme(theme);
    ui.frame(&mut app, &mut out);
    assert!(!shaded(&ui, Color::palette(17)));
}

/// Numbered rows that say they moved.
struct Scrolled(i32);

impl Styled for Scrolled {}

impl Widget<Shell> for Scrolled {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        for y in 0..canvas.height() {
            let row = format!("row {}", y + self.0);
            canvas.text(0, y, &row, TextStyle::default());
        }
        canvas.scrolls(canvas.bounds(), self.0);
    }
}

#[test]
fn an_overlay_that_says_it_scrolled_does_not_scroll_the_terminal() {
    let (mut rig, _) = Rig::new(20, 10);
    rig.ui.set_hardware_scroll(true);
    let open = rig.ui.open(Scrolled(0));
    rig.frame();
    rig.ui.get_mut(open).unwrap().0 = 1;
    rig.frame();
    // a scroll of rows, up
    assert!(!rig.out.windows(3).any(|bytes| bytes == b"\x1b[r"));
    assert!(!rig.out.is_empty());
}

#[test]
fn a_soft_shadow_crossing_text_on_a_light_ground_is_tinted_whole() {
    let (paper, ink) = (Color::rgb(250, 250, 250), Color::rgb(30, 30, 30));
    let (tint, rect) = (Color::rgb(150, 150, 150), Rect::new(2, 1, 6, 3));
    let theme = Theme { shadow_style: ShadowStyle::Soft, shadow: Some(tint), ..Theme::NIGHT_RGB };
    let shaded = |ground: Color, original: bool| {
        let mut buffer = CellBuffer::new(12, 6);
        buffer.fill_rect(Rect::new(0, 0, 12, 6), Cell::new(' ', ink, ground));
        // under the bottom strip only
        *buffer.get_mut(4, rect.bottom()).expect("on screen") = Cell::new('x', ink, ground);
        let all = Rect::new(0, 0, 12, 6);
        shade(&mut buffer, all, rect, Shade { theme: &theme, original, strip: None });
        let seen = |x, y| buffer.get(x, y).map(|c| (c.ch(), c.bg)).expect("on screen");
        (seen(3, rect.bottom()), seen(rect.right(), rect.bottom()), seen(rect.right(), 2))
    };
    let dimmed = Color::mix(paper, tint, 0.3);
    let flat = (' ', dimmed);
    assert_eq!(shaded(paper, false), (flat, flat, ('▌', paper)));
    assert_eq!(shaded(paper, true), (('▀', paper), ('▘', paper), ('▌', paper)));
    let night = Color::rgb(20, 20, 20);
    assert_eq!(shaded(night, false), (('▀', night), ('▘', night), ('▌', night)));
}

#[test]
fn a_soft_shadow_leaves_the_gaps_between_words_alone() {
    let rect = Rect::new(2, 0, 17, 2);
    let theme = Theme { shadow_style: ShadowStyle::Soft, ..Theme::NIGHT_RGB };
    let under = |text: &str, original: bool| {
        let mut buffer = CellBuffer::new(24, 3);
        buffer.write_text(0, 2, text, TextStyle::default());
        let all = Rect::new(0, 0, 24, 3);
        shade(&mut buffer, all, rect, Shade { theme: &theme, original, strip: None });
        (0..24).map(|x| buffer.get(x, 2).map_or('?', |c| c.ch())).collect::<String>()
    };
    assert_eq!(under("ab cd   ef    gh ij kl m", false), "ab cd   ef▀▀▀▀gh ij kl m");
    assert_eq!(under("ab cd   ef    gh ij kl m", true), "ab cd▀▀▀ef▀▀▀▀gh▀ij▘kl m");
    // a gap is one only between two words
    assert_eq!(under("     cd", false), "   ▀▀cd▀▀▀▀▀▀▀▀▀▀▀▀▘    ");
    assert_eq!(under("", false), "   ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▘    ");
}

// ---- kinds ----------------------------------------------------------------------------

struct Note;

impl Styled for Note {}

impl Widget<Shell> for Note {
    type Event = ();

    fn overlay(&self) -> Overlay {
        Overlay { kind: OverlayKind::Hint, animates: false, ..Overlay::default() }
    }

    fn overlay_box(&self, _cx: &View<'_, Shell>, _screen: Rect) -> Option<Rect> {
        Some(Rect::new(0, 0, 4, 1))
    }

    fn hit_test(&self, _cx: &View<'_, Shell>, _x: i32, _y: i32) -> bool {
        false
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        for x in 0..4 {
            if let Some(at) = canvas.cell(x, 0) {
                *at = Cell::new('n', Color::DEFAULT, Color::DEFAULT);
            }
        }
    }
}

/// A row of text on a light ground.
struct Paper(&'static str);

impl Styled for Paper {}

impl Widget<Shell> for Paper {
    type Event = ();

    fn measure(&mut self, _cx: &View<'_, Shell>, room: Size) -> Size {
        Size::new(room.w, 1)
    }

    fn paint(&mut self, _cx: &View<'_, Shell>, canvas: &mut Canvas<'_>) {
        let (ink, paper) = (Color::rgb(30, 30, 30), Color::rgb(250, 250, 250));
        canvas.fill(paper);
        canvas.text(0, 0, self.0, TextStyle { fg: ink, bg: paper, bold: false });
    }
}

#[test]
fn one_row_changed_beside_a_soft_shadow_redoes_that_row_and_the_strip_only_when_it_turns() {
    let (mut rig, _) = Rig::new(30, 12);
    let mut theme = Theme::NIGHT_RGB;
    theme.shadow_style = ShadowStyle::Soft;
    theme.shadow = Some(Color::rgb(150, 150, 150));
    rig.ui.set_theme(theme);
    rig.ui.set_overlay_settings(OverlaySettings { shadows: true, ..rig.ui.overlay_settings() });
    let root = rig.ui.root(Container::column());
    let beside: Vec<_> = (0..12).map(|_| rig.ui.add(root, Paper(""))).collect();
    let mut modal = Modal::new("m").line("one");
    (modal.force_width, modal.body_rows) = (Some(10), 4);
    let modal = rig.open(modal);
    let body = rig.ui.add(modal, Container::column());
    let label = rig.ui.add(body, Label::new("x").height(1));
    rig.frame();
    let redone = |rig: &Rig| rig.ui.overlays.changed_rows.iter().filter(|&&row| row).count();
    let strip = rig.ui.overlays.laid[0].rect.expect("laid");
    let as_composed_whole = |rig: &mut Rig| {
        let written = rig.ui.screen().cells().to_vec();
        rig.ui.overlays.live = false;
        rig.ui.compose_layers();
        assert!(written == rig.ui.screen().cells());
    };

    rig.ui.get_mut(label).unwrap().set_text("y");
    rig.frame();
    assert_eq!(redone(&rig), 1);
    as_composed_whole(&mut rig);

    // text on the light ground under the strip turns it flat, and back
    let row = beside[strip.y as usize + 2];
    for text in [" ".repeat(strip.right() as usize) + "a", " ".into()] {
        let edge = if text.len() > 1 { ' ' } else { '▌' };
        let typed = if text.len() > 1 { "long" } else { "y" };
        rig.ui.get_mut(row).unwrap().0 = text.leak();
        rig.ui.invalidate(row);
        rig.frame();
        assert_eq!(redone(&rig) as i32, strip.h - 1);
        as_composed_whole(&mut rig);
        let seen = |rig: &Rig, y| rig.ui.screen().get(strip.right(), y).map(|c| c.ch());
        assert_eq!(seen(&rig, strip.y + 1), Some(edge));
        // a row redone afterwards takes the look the others have
        let next = beside[strip.y as usize + 3];
        rig.ui.invalidate(next);
        rig.ui.get_mut(label).unwrap().set_text(typed);
        rig.frame();
        as_composed_whole(&mut rig);
        assert_eq!(seen(&rig, strip.y + 3), Some(edge));
    }
}

#[test]
fn a_strip_that_turns_while_another_overlay_leaves_is_composed_from_the_whole_screen() {
    let (mut rig, _) = Rig::new(40, 16);
    let mut theme = Theme::NIGHT_RGB;
    theme.shadow_style = ShadowStyle::Soft;
    theme.shadow = Some(Color::rgb(150, 150, 150));
    rig.ui.set_theme(theme);
    let settings = OverlaySettings { shadows: true, animate: true, ..rig.ui.overlay_settings() };
    rig.ui.set_overlay_settings(settings);
    let root = rig.ui.root(Container::column());
    let beside: Vec<_> = (0..16).map(|_| rig.ui.add(root, Paper(""))).collect();
    let mut modal = Modal::new("m").line("one");
    (modal.force_width, modal.body_rows) = (Some(10), 4);
    rig.open(modal);
    // beside the one that stays, over the paper, and reaching below it
    let mut above = Modal::new("n").line("two");
    (above.force_width, above.body_rows) = (Some(10), 4);
    above.offset = Point::new(14, 2);
    let above = rig.open(above);
    rig.frame();
    rig.step = Duration::from_millis(1);
    rig.ui.close(above);
    let strip = rig.ui.overlays.laid[0].rect.expect("laid");
    let row = beside[strip.y as usize + 2];
    rig.ui.get_mut(row).unwrap().0 = (" ".repeat(strip.right() as usize) + "a").leak();
    rig.ui.invalidate(row);
    rig.frame();
    assert!(!rig.ui.overlays.ghosts.is_empty());
    let written = rig.ui.screen().cells().to_vec();
    rig.ui.overlays.live = false;
    rig.ui.compose_layers();
    assert!(written == rig.ui.screen().cells());
}

#[test]
fn what_lies_under_is_dimmed_alike_over_however_many_parts() {
    let (mut rig, _) = Rig::new(41, 23);
    let root = rig.ui.root(Container::column());
    for y in 0..23 {
        // a row of its own look each, so that one missed or taken twice shows
        rig.ui.add(root, Paper(format!("row {y} 漢字").leak()));
    }
    rig.open(Modal::new("m").line("one"));
    rig.frame();
    let mut dimmed = |parts| {
        rig.ui.overlays.dim.0.fixed = Some(parts);
        rig.ui.overlays.live = false;
        rig.ui.compose_layers();
        rig.ui.screen().cells().to_vec()
    };
    let one = dimmed(1);
    assert_ne!(one[0].bg, Color::rgb(250, 250, 250));
    for parts in [2, 3, 8, 64] {
        assert!(dimmed(parts) == one, "{parts} parts");
    }
}

#[test]
fn a_hint_stays_in_front_of_what_is_opened_and_raised_after_it() {
    let (mut rig, _) = Rig::new(20, 6);
    let note = rig.ui.open(Note);
    let area = Rect::new(0, 0, 8, 2);
    let below = rig.ui.open(Floater { area, taken: false, presses: Rc::default() });
    rig.frame();
    assert_eq!(rig.row(0), "nnnnooooTTTTTTTTTTTT");
    assert_eq!(rig.top(), Some(note.into()));
    rig.ui.bring_to_front(below);
    assert_eq!(rig.top(), Some(note.into()));
}

#[test]
fn a_press_beside_a_prompt_reaches_nothing() {
    let (mut rig, base) = Rig::new(60, 20);
    let prompt = rig.ui.open(crate::widgets::Prompt::new("sure?", ""));
    rig.frame();
    rig.click(1, 1);
    assert!(rig.ui.is_open(prompt));
    assert_eq!(base.clicks.get(), 0);
    assert_eq!(rig.ui.widget_at(&rig.app, 1, 1), None);
}

/// A modal with three fields, and one field behind it.
fn three_fields(rig: &mut Rig) -> (Id<Modal<Shell>>, Id<TextField>, [Id<TextField>; 3]) {
    let root = rig.ui.root(Container::column());
    let behind = rig.ui.add(root, TextField::new());
    let mut modal = Modal::new("Rename many").chip("ok");
    modal.body_rows = 3;
    let modal = rig.open(modal);
    let fields = [0; 3].map(|_| rig.ui.add(modal, TextField::new()));
    rig.frame();
    (modal, behind, fields)
}

#[test]
fn tab_goes_round_the_fields_of_a_modal_and_never_out() {
    let mut rig = Rig::new(60, 20).0;
    let (_, _, [a, b, c]) = three_fields(&mut rig);
    rig.ui.focus(a);
    for next in [b, c, a, b] {
        rig.key(&KeyEvent::of(Key::Tab));
        assert_eq!(rig.ui.focused(), Some(next.raw()));
    }
    for next in [a, c, b] {
        rig.key(&KeyEvent::of(Key::BackTab));
        assert_eq!(rig.ui.focused(), Some(next.raw()));
    }
}

#[test]
fn tab_takes_the_keyboard_from_the_modal_or_from_behind_it_into_its_fields() {
    let mut rig = Rig::new(60, 20).0;
    let (modal, behind, [a, _, c]) = three_fields(&mut rig);
    rig.ui.focus(modal);
    rig.key(&KeyEvent::of(Key::Tab));
    assert_eq!(rig.ui.focused(), Some(a.raw()));
    rig.ui.focus(modal);
    rig.key(&KeyEvent::of(Key::BackTab));
    assert_eq!(rig.ui.focused(), Some(c.raw()));
    rig.ui.focus(behind);
    rig.key(&KeyEvent::of(Key::Tab));
    assert_eq!(rig.ui.focused(), Some(a.raw()));
}

#[test]
fn a_modal_leaves_tab_alone_where_the_app_wants_it_or_under_the_original_look() {
    for original_look in [false, true] {
        let mut rig = Rig::new(60, 20).0;
        rig.ui.tab_cycles_focus(original_look);
        rig.ui.set_overlay_settings(OverlaySettings { original_look, ..rig.ui.overlay_settings() });
        let (_, _, [a, ..]) = three_fields(&mut rig);
        rig.ui.focus(a);
        rig.key(&KeyEvent::of(Key::Tab));
        assert_eq!(rig.ui.focused(), Some(a.raw()), "{original_look}");
    }
}

#[test]
fn tab_stays_with_a_window_in_front_of_the_modal_that_has_the_keyboard() {
    let mut rig = Rig::new(60, 20).0;
    three_fields(&mut rig);
    let mut front = floating("front", "line");
    front.body_rows = 1;
    let front = rig.open(front);
    let field = rig.ui.add(front, TextField::new());
    rig.frame();
    for held in [front.raw(), field.raw()] {
        for key in [Key::Tab, Key::BackTab] {
            rig.ui.focus(held);
            rig.key(&KeyEvent::of(key));
            assert_eq!(rig.ui.focused(), Some(held), "{key:?}");
        }
    }
}

/// One item on rows 3 to 5 that says where it lies.
struct Tile;

impl Styled for Tile {}

impl Widget<Shell> for Tile {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Shell>, _canvas: &mut Canvas<'_>) {}

    fn tooltip(&self, _cx: &View<'_, Shell>, _item: u64) -> Option<String> {
        Some("where".into())
    }

    fn hover_rect(&self, _cx: &View<'_, Shell>, _item: u64) -> Option<Rect> {
        Some(Rect::new(10, 3, 10, 3))
    }
}

#[test]
fn a_hint_of_a_thing_that_says_where_it_lies_covers_none_of_it() {
    // on a low screen there is no room below it
    for (high, first) in [(20, 6), (7, 0)] {
        let (mut rig, _) = Rig::new(40, high);
        let tile = rig.ui.root(Tile);
        rig.under = tile.into();
        rig.ui.set_default_tooltip_delay(Duration::from_millis(300));
        rig.frame();
        rig.step = Duration::from_millis(1);
        rig.move_to(11, 4);
        rig.rest();
        let shown: Vec<_> =
            (0..high).filter(|&y| rig.ui.screen().row_text(y).contains('╭')).collect();
        assert_eq!(shown, [first], "{high}");
    }
}
