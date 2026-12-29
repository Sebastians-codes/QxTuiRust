//! Widgets an app wrote itself, which name no part, through the whole of a [`Ui`]: what is
//! recognised in them follows the pointer, the keyboard and the page around them as a named
//! part does, and changes nothing else.

use std::cell::Cell;

use super::orders::Rng;
use super::*;
use crate::core::canvas::{Part, PartState};
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{Flags, Id, Overlay};
use crate::render::frame::BoxStyle;
use crate::render::{GROUND, Kind, Shape, TextStyle};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::{Label, TextField, TreeItem, TreeView};
use crate::{Color, Point, Size};

const RAISED: Color = Color::rgb(60, 60, 70);
const MARKED: Color = Color::rgb(44, 52, 70);

struct Quiet;

impl App for Quiet {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    ByHand,
    /// The same cells, with the part named.
    Named,
    /// By hand, and it wants its cells as they are.
    AsPainted,
}

/// A button that counts.
struct Press {
    way: Way,
    /// The named one's word that it is switched off, which by hand nothing says.
    off: bool,
    count: i32,
}

impl Press {
    fn new(way: Way) -> Self {
        Self { way, off: false, count: 0 }
    }
}

impl Styled for Press {}

impl Widget<Quiet> for Press {
    type Event = ();

    fn flags(&self) -> Flags {
        let as_painted = self.way != Way::ByHand;
        Flags { focusable: true, clickable: true, as_painted, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        if self.way == Way::Named {
            let state = PartState {
                hover: cx.hovered(),
                focus: cx.focused(),
                pressed: cx.pressed(),
                disabled: self.off,
                ..PartState::default()
            };
            let Size { w, h } = canvas.size();
            canvas.part(Part::Button { ground: RAISED, main: false }, Rect::new(0, 0, w, h), state);
        }
        canvas.fill(RAISED);
        let style = TextStyle { bg: RAISED, ..TextStyle::default() };
        canvas.text(2, 0, &format!("go {}", self.count % 10), style);
    }

    fn click(&mut self, cx: &mut Cx<'_, Quiet, ()>, _at: Point) {
        self.count += 1;
        cx.ui.repaint();
    }
}

/// Rows that light up under the pointer, some with a count. That a click means a row, it does
/// not say.
struct Rows;

impl Styled for Rows {}

impl Widget<Quiet> for Rows {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        let over = cx.pointer().filter(|_| cx.hovered()).map(|at| at.y - cx.rect().y);
        for y in 0..canvas.size().h {
            let bg = if over == Some(y) { MARKED } else { Color::DEFAULT };
            canvas.text(
                0,
                y,
                &" ".repeat(canvas.size().w as usize),
                TextStyle { bg, ..TextStyle::default() },
            );
            canvas.text(2, y, "entry", TextStyle { bg, ..TextStyle::default() });
            if y % 2 == 1 {
                let at = canvas.size().w - 5;
                canvas.text(at, y, " 3 ", TextStyle { bg: RAISED, ..TextStyle::default() });
            }
        }
    }

    fn mouse(&mut self, cx: &mut Cx<'_, Quiet, ()>, event: &MouseEvent) -> bool {
        if event.kind == MouseKind::Motion {
            cx.ui.repaint();
        }
        false
    }
}

/// A label and what is typed beside it, with a block for its caret.
#[derive(Default)]
struct Entry(String);

impl Styled for Entry {}

impl Widget<Quiet> for Entry {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        canvas.text(0, 0, "name", TextStyle::default());
        let well = TextStyle { bg: RAISED, ..TextStyle::default() };
        canvas.text(6, 0, &" ".repeat(12), well);
        let end = 7 + canvas.text(7, 0, &self.0, well);
        if cx.focused() {
            canvas.text(end, 0, " ", TextStyle { bg: Color::rgb(230, 230, 230), ..well });
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, Quiet, ()>, key: &KeyEvent) -> bool {
        let takes = key.key == Key::Char && self.0.chars().count() < 8;
        if takes {
            self.0.push(key.ch);
            cx.ui.repaint();
        }
        takes
    }
}

/// A frame with a title around a rule: a card, or open over the page a pop-up.
struct Framed;

impl Framed {
    const BOX: Rect = Rect::new(20, 2, 16, 5);
}

impl Styled for Framed {}

impl Widget<Quiet> for Framed {
    type Event = ();

    fn overlay(&self) -> Overlay {
        Overlay { animates: false, ..Overlay::default() }
    }

    fn overlay_box(&self, _cx: &View<'_, Quiet>, _screen: Rect) -> Option<Rect> {
        Some(Self::BOX)
    }

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let open = cx.rect().w > Self::BOX.w;
        let Size { w, h } = canvas.size();
        let area = if open { Self::BOX } else { Rect::new(0, 0, w, h) };
        // characters only, as an app with its own helper for frames writes them
        let across = |ends: [&str; 2]| format!("{}{}{}", ends[0], "─".repeat(14), ends[1]);
        let (single, style) = (BoxStyle::SINGLE, TextStyle::default());
        for y in 0..area.h {
            let row = match y {
                0 => across([&single.top_left.to_string(), &single.top_right.to_string()]),
                2 => across(["├", "┤"]),
                _ if y == area.h - 1 => {
                    across([&single.bottom_left.to_string(), &single.bottom_right.to_string()])
                }
                _ => format!("│{}│", " ".repeat(14)),
            };
            canvas.text(area.x, area.y + y, &row, style);
        }
        canvas.text(area.x + 2, area.y, " by hand ", style);
    }
}

struct Page {
    ui: Ui<Quiet>,
    out: Vec<u8>,
}

impl Page {
    fn new(shaped: bool) -> Self {
        let mut ui = Ui::<Quiet>::new(40, 12);
        ui.shapes.assumed = shaped;
        Self { ui, out: Vec::new() }
    }

    fn turn(&mut self) {
        self.ui.turn(&mut Quiet);
        self.out.clear();
        self.ui.frame(&mut Quiet, &mut self.out);
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let button = if kind == MouseKind::Motion { 3 } else { 0 };
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut Quiet, &event);
        self.turn();
    }

    /// The shapes over `area`, without the grounds and the keys.
    fn within(&self, area: Rect) -> Vec<Shape> {
        let shapes = self.ui.screen().shapes().iter();
        let own = shapes.filter(|s| s.kind != Kind::Ground && s.area.intersect(area) == s.area);
        own.map(|s| Shape { key: 0, ..*s }).collect()
    }

    /// What stands for the cells of `ground` over `area`.
    fn stands(&self, ground: Color, area: Rect) -> Option<Rect> {
        let shapes = self.within(area);
        shapes.iter().find(|s| s.stands == Some(ground)).map(|s| s.area)
    }
}

/// The page with a button on it, at its place.
fn one_button(way: Way) -> (Page, Id<Press>) {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let row = page.ui.add(root, Container::row().height(1));
    let press = page.ui.add(row, Press::new(way).width(8));
    page.turn();
    (page, press)
}

const BUTTON: Rect = Rect::new(0, 0, 8, 1);

#[test]
fn a_button_by_hand_looks_as_a_named_one_whatever_is_done_to_it() {
    let (mut by_hand, id) = one_button(Way::ByHand);
    let (mut named, twin) = one_button(Way::Named);
    let mut looks: Vec<Vec<Shape>> = Vec::new();
    let mut same = |by_hand: &Page, named: &Page, what: &str| {
        let look = by_hand.within(BUTTON);
        assert!(look.iter().any(|s| s.stands == Some(RAISED)), "{what}: {look:?}");
        assert_eq!(look, named.within(BUTTON), "{what}");
        looks.push(look);
    };
    same(&by_hand, &named, "at rest");
    for page in [&mut by_hand, &mut named] {
        page.mouse(MouseKind::Motion, 3, 0);
    }
    same(&by_hand, &named, "under the pointer");
    for page in [&mut by_hand, &mut named] {
        page.mouse(MouseKind::Press, 3, 0);
    }
    same(&by_hand, &named, "held");
    for page in [&mut by_hand, &mut named] {
        // let go beside it: a click would flash
        page.mouse(MouseKind::Release, 30, 8);
        page.mouse(MouseKind::Motion, 30, 8);
    }
    same(&by_hand, &named, "left again, with the keyboard");
    for (on, what) in [(false, "switched off"), (true, "switched on")] {
        by_hand.ui.set_enabled(id, on);
        named.ui.set_enabled(twin, on);
        named.ui.get_mut(twin).unwrap().off = !on;
        by_hand.turn();
        named.turn();
        same(&by_hand, &named, what);
    }
    // and each of these looks is one of its own
    for (at, look) in looks.iter().enumerate().take(5) {
        assert!(looks[..at].iter().all(|other| other != look), "look {at}");
    }
}

#[test]
fn a_widget_that_wants_its_cells_as_painted_keeps_them() {
    let (page, _) = one_button(Way::AsPainted);
    assert_eq!(page.within(Rect::new(0, 0, 40, 12)), []);
}

#[test]
fn it_is_found_again_when_the_page_is_painted_anew_and_on_any_ground() {
    let (mut page, id) = one_button(Way::ByHand);
    let first = page.within(BUTTON);
    page.ui.invalidate_all();
    page.turn();
    assert_eq!(page.within(BUTTON), first, "all of it");
    for _ in 0..3 {
        page.ui.invalidate(id);
        page.turn();
        assert_eq!(page.within(BUTTON), first, "itself only");
    }
    let mut theme = Theme::very_vague();
    theme.panel_bg = Color::rgb(30, 40, 50);
    page.ui.set_theme(theme);
    page.ui.set_ground(Some(ThemeRole::PanelBg));
    page.turn();
    assert_eq!(page.stands(RAISED, BUTTON), Some(BUTTON), "on the theme's ground");
    // a ground of the button's own colour hides it
    let mut theme = Theme::very_vague();
    theme.panel_bg = RAISED;
    page.ui.set_theme(theme);
    page.turn();
    assert_eq!(page.stands(RAISED, BUTTON), None, "on its own colour");
}

/// A bar with a ground of its own, which only a named one has a shape for.
struct Bar {
    named: bool,
}

impl Styled for Bar {}

impl Widget<Quiet> for Bar {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        if self.named {
            canvas.part(Part::Popup(MARKED), canvas.bounds(), PartState::default());
        }
        canvas.fill(MARKED);
    }
}

#[test]
fn a_button_on_a_ground_that_only_cells_have_casts_nothing() {
    for named in [false, true] {
        let mut page = Page::new(true);
        let root = page.ui.root(Container::column());
        let bar = page.ui.add(root, Bar { named }.width(20).height(3));
        page.ui.add(bar, Container::row().height(1));
        let row = page.ui.add(bar, Container::row().height(1));
        page.ui.add(row, Container::row().width(1));
        page.ui.add(row, Press::new(Way::ByHand).width(8));
        page.turn();
        let button = page.within(Rect::new(1, 1, 8, 1));
        assert!(button.iter().any(|s| s.kind == Kind::Box), "{button:?}");
        let casts = |s: &Shape| s.kind == Kind::Shadow && s.strength > 0;
        assert_eq!(button.iter().any(casts), named, "{button:?}");
    }
}

#[test]
fn a_buttons_shadow_shows_all_round_it_on_the_ground_the_theme_gives_the_page() {
    let light = Color::rgb(252, 252, 252);
    for (way, ground) in [
        (Way::ByHand, Some(ThemeRole::PanelBg)),
        (Way::Named, Some(ThemeRole::PanelBg)),
        (Way::ByHand, None),
    ] {
        let mut page = Page::new(true);
        page.ui.set_ground(ground);
        page.ui.set_theme(Theme { panel_bg: light, ..Theme::very_vague() });
        let root = page.ui.root(Container::column());
        page.ui.add(root, Label::new("a line over it").height(1));
        let row = page.ui.add(root, Container::row().height(1));
        page.ui.add(row, Label::new("left").width(4));
        page.ui.add(row, Press::new(way).width(8));
        let shows = |page: &Page| {
            let screen = page.ui.screen();
            let shown = |x: i32, y: i32| {
                let see_through = screen.get(x, y).is_some_and(|cell| cell.bg.is_default());
                see_through || screen.mark(x, y) & GROUND != 0
            };
            let round = |x: i32, y: i32| y != 1 || !(4..12).contains(&x);
            let cells = (0..3).flat_map(|y| (2..14).map(move |x| (x, y)));
            cells.filter(|&(x, y)| round(x, y)).all(|(x, y)| shown(x, y))
        };
        page.turn();
        assert!(shows(&page), "at rest");
        page.mouse(MouseKind::Motion, 5, 1);
        assert!(shows(&page), "under the pointer");
        let screen = page.ui.screen();
        let (whole, first) = (Rect::new(0, 0, 40, 12), screen.shapes()[0]);
        assert_eq!(first.page(whole), ground.map(|_| light));
        let laid = screen.shapes().iter().filter(|s| s.kind == Kind::Ground).count();
        assert_eq!(laid, usize::from(ground.is_some()), "once is enough");
        page.ui.resize(50, 9);
        page.turn();
        let first = page.ui.screen().shapes()[0];
        assert_eq!(first.page(Rect::new(0, 0, 50, 9)), ground.map(|_| light), "as large");
    }
}

/// Two buttons and a lone count in one widget, in the greys of the theme.
struct Greys;

impl Styled for Greys {}

impl Widget<Quiet> for Greys {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let (fg, bg) = (canvas.theme().text, canvas.theme().faint);
        canvas.fill(Color::DEFAULT);
        let style = TextStyle { fg, bg, ..TextStyle::default() };
        canvas.text(0, 0, " one ", style);
        canvas.text(8, 0, " two ", style);
        canvas.text(1, 2, "a name", TextStyle { fg, ..TextStyle::default() });
        canvas.text(16, 2, " 3 ", style);
    }
}

#[test]
fn after_a_change_of_theme_nothing_is_left_of_the_last_one() {
    let themed = |panel: Color, text: u8, faint: u8| {
        let mut theme = Theme::very_vague();
        (theme.panel_bg, theme.text) = (panel, Color::rgb(text, text, text));
        theme.faint = Color::rgb(faint, faint, faint);
        theme
    };
    let dark = themed(Color::DEFAULT, 220, 60);
    let light = themed(Color::rgb(252, 252, 252), 40, 214);
    let page = |themes: &[&Theme]| {
        let mut page = Page::new(true);
        page.ui.set_ground(Some(ThemeRole::PanelBg));
        let root = page.ui.root(Container::column());
        let row = page.ui.add(root, Container::row().height(1));
        page.ui.add(row, Press::new(Way::ByHand).width(8));
        page.ui.add(root, Greys.width(20).height(3));
        for theme in themes {
            page.ui.set_theme((*theme).clone());
            page.turn();
        }
        let shapes = page.ui.screen().shapes().iter();
        shapes.map(|s| Shape { key: 0, ..*s }).collect::<Vec<Shape>>()
    };
    assert_eq!(page(&[&dark, &light]), page(&[&light]), "light after dark");
    assert_eq!(page(&[&light, &dark]), page(&[&dark]), "dark after light");
}

#[test]
fn rows_are_rows_once_their_ground_went_with_the_pointer() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    page.ui.add(root, Rows.height(6));
    page.turn();
    let row = |y| Rect::new(0, y, 40, 1);
    page.mouse(MouseKind::Motion, 5, 1);
    assert_eq!(page.stands(MARKED, row(1)), None, "it may be anything yet");
    page.mouse(MouseKind::Motion, 5, 2);
    assert_eq!(page.stands(MARKED, row(2)), Some(row(2)));
    page.mouse(MouseKind::Motion, 5, 4);
    assert_eq!(page.stands(MARKED, row(4)), Some(row(4)));
}

#[test]
fn a_field_is_one_from_its_first_caret_on() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let entry = page.ui.add(root, Entry::default().height(1));
    let press = page.ui.add(root, Press::new(Way::ByHand).height(1));
    let well = Rect::new(6, 0, 12, 1);
    page.ui.focus(press);
    page.turn();
    assert_eq!(page.stands(RAISED, well), None, "no caret was in it");
    page.ui.focus(entry);
    page.turn();
    let glows = |page: &Page| {
        let shapes = page.within(Rect::new(0, 0, 40, 1));
        shapes.iter().filter(|s| s.kind == Kind::Shadow && s.strength > 0).count()
    };
    assert_eq!(page.stands(RAISED, well), Some(well), "with the caret");
    let focused = glows(&page);
    let mut key = KeyEvent::of(Key::Char);
    key.ch = 'a';
    page.ui.dispatch_key(&mut Quiet, &key);
    page.turn();
    assert_eq!((page.stands(RAISED, well), glows(&page)), (Some(well), focused), "typed into");
    page.ui.focus(press);
    page.turn();
    assert_eq!(page.stands(RAISED, well), Some(well), "after the caret");
    assert!(glows(&page) < focused, "the keyboard is elsewhere");
}

#[test]
fn a_field_by_hand_looks_as_the_librarys() {
    for (panel, text) in [(Color::DEFAULT, 220), (Color::rgb(252, 252, 252), 40)] {
        let mut page = Page::new(true);
        let mut theme = Theme::very_vague();
        (theme.panel_bg, theme.text) = (panel, Color::rgb(text, text, text));
        page.ui.set_theme(theme);
        page.ui.set_ground(Some(ThemeRole::PanelBg));
        let root = page.ui.root(Container::column());
        let row = page.ui.add(root, Container::row().height(1));
        let own = page.ui.add(row, Typed.width(12));
        let library = page.ui.add(root, TextField::new().height(1));
        let press = page.ui.add(root, Press::new(Way::ByHand).height(1));
        let looks = |page: &Page, y: i32| -> Vec<(Color, Color, u8, u8)> {
            let shapes = page.ui.screen().shapes().iter();
            let own = shapes.filter(|s| s.area.y == y && s.kind != Kind::Ground);
            own.map(|s| (s.fill, s.line, s.strength, s.radius)).collect()
        };
        for id in [own.raw(), press.raw(), library.raw(), press.raw()] {
            page.ui.focus(id);
            page.turn();
            if id == press.raw() {
                assert_eq!(looks(&page, 0), looks(&page, 1), "at rest on {panel:?}");
            }
        }
        page.ui.focus(own);
        page.turn();
        let focused = looks(&page, 0);
        page.ui.focus(library);
        page.turn();
        assert_eq!(focused, looks(&page, 1), "with the keyboard on {panel:?}");
    }
}

/// A grey with a caret at its left while it has the keyboard.
struct Typed;

impl Styled for Typed {}

impl Widget<Quiet> for Typed {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let light = canvas.theme().text.to_rgb().luma() > 128;
        let bg = if light { RAISED } else { Color::rgb(214, 214, 214) };
        canvas.fill(bg);
        if cx.focused() {
            let bg = canvas.theme().text;
            canvas.text(1, 0, " ", TextStyle { bg, ..TextStyle::default() });
        }
    }
}

/// What an [`Entry`] looks like without its caret, but nothing one types into.
struct Tagged;

impl Styled for Tagged {}

impl Widget<Quiet> for Tagged {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        canvas.text(0, 0, "name", TextStyle::default());
        canvas.text(6, 0, " a          ", TextStyle { bg: RAISED, ..TextStyle::default() });
    }
}

#[test]
fn a_widget_in_the_place_of_a_removed_one_is_looked_at_anew() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let entry = page.ui.add(root, Entry::default().height(1));
    page.ui.focus(entry);
    page.turn();
    let well = Rect::new(6, 0, 12, 1);
    assert_eq!(page.stands(RAISED, well), Some(well));
    page.ui.remove(entry);
    page.ui.add(root, Tagged.height(1));
    page.turn();
    assert_eq!(page.stands(RAISED, well), None);
}

#[test]
fn a_pop_up_with_a_frame_of_its_own_has_one_box_and_a_title_bar() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let row = page.ui.add(root, Container::row().height(5));
    page.ui.add(row, Framed.width(16));
    page.turn();
    // on the page it is a card with a title bar, and a line inside
    let card = page.within(Rect::new(0, 0, 16, 5));
    let boxes = |shapes: &[Shape]| shapes.iter().filter(|s| s.kind == Kind::Box).count();
    let lines = |shapes: &[Shape]| shapes.iter().filter(|s| s.kind == Kind::Line).count();
    assert_eq!((boxes(&card), lines(&card)), (2, 1), "{card:?}");
    page.ui.open(Framed);
    page.turn();
    let shown = page.ui.overlays.shown().expect("composed");
    let own = |s: &&Shape| s.area.intersect(Framed::BOX) == s.area && s.kind != Kind::Ground;
    let popup: Vec<Shape> = shown.shapes().iter().filter(own).copied().collect();
    // the pop-up's own box, and the band of its title on it
    assert_eq!((boxes(&popup), lines(&popup)), (2, 1), "{popup:?}");
}

#[test]
fn a_script_on_them_shows_and_does_the_same_with_shapes_and_without() {
    let build = |shaped| {
        let mut page = Page::new(shaped);
        let root = page.ui.root(Container::column());
        let bar = page.ui.add(root, Container::row().height(1).gap(2));
        page.ui.add(bar, Press::new(Way::ByHand).width(8));
        page.ui.add(bar, Press::new(Way::ByHand).width(8));
        page.ui.add(bar, Modes::default().width(20));
        page.ui.add(root, Entry::default().height(1));
        let middle = page.ui.add(root, Container::row().grow(1.0));
        page.ui.add(middle, Rows.grow(1.0));
        page.ui.add(middle, Framed.width(16));
        page.turn();
        page
    };
    let cells = |page: &Page| {
        let screen = page.ui.screen();
        let at = |x, y| screen.get(x, y).map(|c| (c.ch(), c.fg, c.bg, c.style(), c.is_pad()));
        (0..screen.height())
            .flat_map(|y| (0..screen.width()).map(move |x| at(x, y)))
            .collect::<Vec<_>>()
    };
    let (laid, compared) = (Cell::new(0), Cell::new(0));
    for seed in 0..60 {
        let mut rng = Rng(seed);
        let (mut plain, mut shaped) = (build(false), build(true));
        for at in 0..60 {
            let (x, y) = (rng.below(42) as i32 - 1, rng.below(14) as i32 - 1);
            let what = rng.below(12);
            for page in [&mut plain, &mut shaped] {
                match what {
                    0..=4 => page.mouse(MouseKind::Motion, x, y),
                    5..=6 => page.mouse(MouseKind::Press, x, y),
                    7..=8 => page.mouse(MouseKind::Release, x, y),
                    9 => page.ui.resize(x.max(1), y.max(1)),
                    10 => page.ui.dispatch_key(&mut Quiet, &KeyEvent::of(Key::Tab)),
                    _ => {
                        let mut key = KeyEvent::of(Key::Char);
                        key.ch = ['a', '界'][(x & 1) as usize];
                        page.ui.dispatch_key(&mut Quiet, &key);
                    }
                }
                page.turn();
            }
            let here = format!("seed {seed}, step {at}: {what} at {x}, {y}");
            assert!(cells(&plain) == cells(&shaped), "{here}");
            assert!(plain.ui.screen().shapes().is_empty(), "{here}");
            // painted again with nothing new, it is taken for the same
            let whole = Rect::new(0, 0, 60, 60);
            let (was, kept) = (cells(&shaped), shaped.within(whole));
            shaped.ui.invalidate_all();
            shaped.turn();
            plain.ui.invalidate_all();
            plain.turn();
            if was == cells(&shaped) {
                assert_eq!(kept, shaped.within(whole), "{here}");
                compared.set(compared.get() + 1);
            }
            laid.set(laid.get() + kept.len());
        }
    }
    let (laid, compared) = (laid.get(), compared.get());
    assert!(laid > 10_000 && compared > 2000, "{laid} laid, {compared} compared");
}

/// A view full of code, as an editor paints it: the most there is to look through for nothing.
struct Code {
    as_painted: bool,
    typed: usize,
}

impl Styled for Code {}

impl Widget<Quiet> for Code {
    type Event = ();

    fn flags(&self) -> Flags {
        let as_painted = self.as_painted;
        Flags { focusable: true, clickable: true, as_painted, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        let ink = |r, g, b| TextStyle { fg: Color::rgb(r, g, b), ..TextStyle::default() };
        for y in 0..canvas.size().h {
            let mut x = canvas.text(0, y, " 120 │ ", ink(90, 90, 100));
            while x < canvas.size().w {
                x += canvas.text(x, y, "let ", ink(200, 120, 200)).max(1);
                x += canvas.text(x, y, "value = ", ink(210, 210, 220));
                x += canvas.text(x, y, "\"text\"", ink(150, 200, 120));
                x += canvas.text(x, y, "; // ─ said ", ink(110, 110, 120));
            }
        }
        canvas.text(9 + self.typed as i32 % 9, 30, "x", ink(255, 255, 255));
    }
}

#[test]
#[ignore = "a coarse bench, run by name with --release"]
fn a_view_full_of_code_is_looked_through_in_little_time() {
    let median = |shaped: bool, as_painted: bool| {
        let mut page = Page::new(shaped);
        page.ui.resize(200, 60);
        let root = page.ui.root(Container::column());
        let code = page.ui.add(root, Code { as_painted, typed: 0 }.grow(1.0));
        page.turn();
        let mut took: Vec<Duration> = (0..4000)
            .map(|typed| {
                page.ui.get_mut(code).unwrap().typed = typed;
                page.ui.invalidate(code);
                let start = std::time::Instant::now();
                page.turn();
                start.elapsed()
            })
            .collect();
        took.sort();
        took[took.len() / 2]
    };
    for round in 0..3 {
        let [text, named, looked] = [(false, true), (true, true), (true, false)]
            .map(|(shaped, as_painted)| median(shaped, as_painted));
        println!("round {round}: text look {text:?}, shapes {named:?}, looked through {looked:?}");
    }
}

/// Things to tick, longer than what shows of them.
struct Ticks;

impl Styled for Ticks {}

impl Widget<Quiet> for Ticks {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn click_element(&self, _cx: &View<'_, Quiet>, at: Point) -> u64 {
        at.y as u64
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        let faint = TextStyle { fg: canvas.color(ThemeRole::Faint), ..TextStyle::default() };
        for (y, text) in (0..).zip(["[x] one", "[ ] two", "☑ three", "☐ four"]) {
            canvas.text(1, y, text, TextStyle::default());
            canvas.text(19, y, if y == 1 { "⣿" } else { "│" }, faint);
        }
    }
}

#[test]
fn the_characters_of_a_tick_box_and_a_scrollbar_are_not_sent_where_shapes_stand_for_them() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let row = page.ui.add(root, Container::row().height(4));
    page.ui.add(row, Ticks.width(20));
    page.turn();
    let screen = page.ui.screen();
    let drawn = |x, y| screen.mark(x, y) & crate::render::CHARACTER != 0;
    for (y, w) in (0..).zip([3, 3, 1, 1]) {
        let row: Vec<i32> = (0..20).filter(|&x| drawn(x, y)).collect();
        let expected: Vec<i32> = (1..=w).chain([19]).collect();
        assert_eq!(row, expected, "row {y}");
    }
}

/// Moves the pointer from row to row, and looks each time at the row it left.
fn leaves_rows_that_fade(mut page: Page) {
    let row = |page: &Page, y: i32| {
        let shapes = page.ui.screen().shapes().iter();
        let mut own = shapes.filter(|s| s.kind == Kind::Box && s.area.y == y && s.area.w > 8);
        own.next().copied()
    };
    for y in [1, 2] {
        page.mouse(MouseKind::Motion, 4, y);
    }
    let mut last = 2;
    // on and on, back, over the one before, and beside all of them
    for y in [3, 4, 3, 1, 4, 2, 3, 11, 2, 1] {
        let lit = row(&page, last);
        page.mouse(MouseKind::Motion, 4, y);
        if last < 11 {
            let (lit, left) = (lit.unwrap(), row(&page, last).unwrap());
            assert_eq!((left.key, left.area), (lit.key, lit.area), "from {last} to {y}");
            assert!(left.fade > 0 && left.fill_alpha == 0, "from {last} to {y}: {left:?}");
            assert!(lit.fill_alpha > 0, "from {last} to {y}: {lit:?}");
        }
        let mut keys: Vec<u16> = page.ui.screen().shapes().iter().map(|s| s.key).collect();
        keys.sort_unstable();
        assert!(keys.windows(2).all(|two| two[0] != two[1]), "from {last} to {y}: {keys:?}");
        last = y;
    }
}

#[test]
fn the_row_the_pointer_leaves_fades_in_a_list_by_hand() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    page.ui.add(root, Rows.height(6));
    page.turn();
    leaves_rows_that_fade(page);
}

#[test]
fn the_row_the_pointer_leaves_fades_in_a_tree() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let leaves = ["a", "b", "c", "d", "e"].map(|name| TreeItem::new(name, name));
    let tree = leaves.into_iter().fold(TreeItem::new("r", "r"), TreeItem::child);
    page.ui.add(root, TreeView::new(tree).height(6));
    page.turn();
    leaves_rows_that_fade(page);
}

/// One of three on one ground, and a switch with rounded ends.
#[derive(Default)]
struct Modes {
    chosen: usize,
    on: bool,
}

impl Styled for Modes {}

impl Widget<Quiet> for Modes {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let accent = canvas.theme().accent;
        canvas.fill(Color::DEFAULT);
        for (i, x) in (0..).zip([0, 4, 8]) {
            let bg = if self.chosen == i { accent } else { RAISED };
            canvas.text(
                x,
                0,
                [" a  ", " b  ", " c  "][i],
                TextStyle { bg, ..TextStyle::default() },
            );
        }
        let (bg, knob) = if self.on { (accent, "  ●") } else { (RAISED, "●  ") };
        canvas.text(14, 0, "▐", TextStyle { fg: bg, ..TextStyle::default() });
        canvas.text(15, 0, knob, TextStyle { bg, ..TextStyle::default() });
        canvas.text(18, 0, "▌", TextStyle { fg: bg, ..TextStyle::default() });
    }

    fn click(&mut self, cx: &mut Cx<'_, Quiet, ()>, at: Point) {
        match at.x {
            x @ 0..12 => self.chosen = (x / 4) as usize,
            14..19 => self.on = !self.on,
            _ => {}
        }
        cx.ui.repaint();
    }

    fn click_element(&self, _cx: &View<'_, Quiet>, at: Point) -> u64 {
        (at.x / 4).clamp(0, 3) as u64
    }
}

#[test]
fn the_part_the_pointer_is_on_is_lit_though_the_widget_does_not_follow_it() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    let modes = page.ui.add(root, Modes::default().width(20).height(1));
    page.turn();
    let lit = |page: &Page, x: i32| {
        let shapes = page.ui.screen().shapes().iter();
        let mut own = shapes.filter(|s| s.kind == Kind::Box && s.area.x == x && s.area.w == 4);
        own.next().unwrap().fill_alpha > 0
    };
    for (x, lights) in
        [(5, [true, false]), (9, [false, true]), (13, [false; 2]), (6, [true, false])]
    {
        page.mouse(MouseKind::Motion, x, 0);
        assert_eq!([lit(&page, 4), lit(&page, 8)], lights, "at {x}");
    }
    // where nothing is found and within one part, it costs no paint
    page.mouse(MouseKind::Motion, 16, 0);
    let painted = page.ui.paint_count(modes);
    page.mouse(MouseKind::Motion, 17, 0);
    assert_eq!(page.ui.paint_count(modes), painted);
}

#[test]
fn a_switch_and_a_choice_by_hand_go_from_one_state_to_the_other_in_place() {
    let mut page = Page::new(true);
    let root = page.ui.root(Container::column());
    page.ui.add(root, Modes::default().width(20).height(1));
    page.turn();
    let all = |page: &Page| -> Vec<Shape> {
        let shapes = page.ui.screen().shapes().iter();
        shapes.filter(|s| s.kind != Kind::Ground).copied().collect()
    };
    let mut was = all(&page);
    // a track with three pieces, and one with a knob at either end
    assert_eq!(was.len(), 7, "{was:?}");
    for x in [5, 9, 16, 1, 17, 5] {
        for kind in [MouseKind::Motion, MouseKind::Press, MouseKind::Release] {
            page.mouse(kind, x, 0);
        }
        let now = all(&page);
        assert_eq!(was.len(), now.len(), "at {x}: {now:?}");
        let mut turned = 0;
        for (old, new) in was.iter().zip(&now) {
            assert_eq!((old.key, old.kind, old.area), (new.key, new.kind, new.area), "at {x}");
            if (old.fill, old.fill_alpha) != (new.fill, new.fill_alpha) {
                assert!(new.fade > 0, "at {x}: {new:?}");
                turned += 1;
            }
        }
        assert!(turned >= 2, "at {x}: {now:?}");
        was = now;
    }
}
