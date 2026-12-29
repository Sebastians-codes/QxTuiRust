//! What a widget says scrolls, and the marks that change their place, where the terminal lets
//! both glide: the cells are the same in every terminal, only what is said beside them differs.

use super::*;
use crate::core::canvas::{Part, PartState, Sign};
use crate::core::theme::{ShapeLook, Theme};
use crate::core::{ContextMenu, MenuItem};
use crate::render::{CellBuffer, Kind, Scrolled, Shape};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::{
    Container, Setting, SettingsSection, SettingsView, TabStrip, TreeItem, TreeView,
};

struct Quiet;

impl App for Quiet {
    type Msg = u32;

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: u32) {}
}

/// A line that stays, rows from `top` on under it, and a scrollbar.
struct Long {
    top: i32,
    says: bool,
}

impl Styled for Long {}

impl Widget<Quiet> for Long {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let Size { w, h } = canvas.size();
        if self.says {
            canvas.scrolls(Rect::new(0, 1, w - 1, h - 1), self.top);
        }
        canvas.fill(Color::DEFAULT);
        canvas.text(0, 0, "a line that stays", TextStyle::default());
        for y in 1..h {
            canvas.text(0, y, &format!("row {}", self.top + y - 1), TextStyle::default());
            canvas.text(w - 1, y, "│", TextStyle::default());
        }
    }
}

struct Desk {
    ui: Ui<Quiet>,
    out: Vec<u8>,
}

impl Desk {
    fn new(glides: bool) -> Self {
        let mut ui = Ui::new(30, 8);
        (ui.shapes.assumed, ui.shapes.assumed_glides) = (true, glides);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        Self { ui, out: Vec::new() }
    }

    fn turn(&mut self) {
        self.out.clear();
        self.ui.frame(&mut Quiet, &mut self.out);
    }

    /// Until what opens is open and what closes is gone.
    fn rest(&mut self) {
        self.turn();
        self.ui.clock_mut().advance(Duration::from_secs(2));
        self.turn();
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let (shift, ctrl, alt) = (false, false, false);
        let button = if kind == MouseKind::Motion { 3 } else { 0 };
        let event = MouseEvent { x, y, button, kind, px: -1, py: -1, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut Quiet, &event);
        self.turn();
    }

    fn scroll(&mut self, long: Id<Long>, top: i32) {
        self.ui.get_mut(long).unwrap().top = top;
        self.ui.invalidate(long);
        self.turn();
    }

    fn scrolled(&self) -> &[Scrolled] {
        self.ui.screen().scrolled()
    }

    /// The shapes that glide.
    fn marks(&self) -> Vec<Shape> {
        self.ui.screen().shapes().iter().filter(|s| s.glides.is_some()).copied().collect()
    }
}

fn same_cells(a: &CellBuffer, b: &CellBuffer) -> bool {
    (a.width(), a.height()) == (b.width(), b.height())
        && (0..a.height()).all(|y| (0..a.width()).all(|x| a.get(x, y) == b.get(x, y)))
}

fn long(desk: &mut Desk) -> Id<Long> {
    let long = desk.ui.root(Long { top: 0, says: true });
    desk.turn();
    long
}

#[test]
fn what_scrolls_is_said_beside_the_same_cells() {
    let (mut glides, mut plain) = (Desk::new(true), Desk::new(false));
    let (in_glides, in_plain) = (long(&mut glides), long(&mut plain));
    let time = glides.ui.theme().shapes.glide;
    let area = Rect::new(0, 1, 29, 7);
    for top in [0, 1, 3, 3, 200, -2] {
        glides.scroll(in_glides, top);
        plain.scroll(in_plain, top);
        let said = Scrolled { area, key: 1, offset: top, time, at_once: false };
        assert_eq!(glides.scrolled(), [said]);
        assert_eq!(plain.scrolled(), []);
        assert!(same_cells(glides.ui.screen(), plain.ui.screen()));
        assert_eq!(glides.ui.screen().shapes(), plain.ui.screen().shapes());
        assert_eq!(glides.out, plain.out, "escape codes, from row {top}");
    }
    // one that says nothing any more is gone, and new when it comes back only to the terminal
    glides.ui.get_mut(in_glides).unwrap().says = false;
    glides.scroll(in_glides, 5);
    assert_eq!(glides.scrolled(), []);
}

#[test]
fn rows_follow_the_hand_that_drags_a_scrollbar() {
    let mut desk = Desk::new(true);
    let long = long(&mut desk);
    // on the scrollbar, on the line that stays, and on the rows
    for ((x, y), at_once) in [((29, 3), true), ((3, 0), true), ((3, 3), false)] {
        desk.mouse(MouseKind::Press, x, y);
        desk.scroll(long, 1);
        assert_eq!(desk.scrolled()[0].at_once, at_once, "held at {x}, {y}");
        desk.mouse(MouseKind::Release, x, y);
        desk.scroll(long, 2);
        assert!(!desk.scrolled()[0].at_once);
    }
    // the release was lost: the pointer moves with no button down
    desk.mouse(MouseKind::Press, 29, 3);
    desk.mouse(MouseKind::Motion, 28, 3);
    desk.scroll(long, 4);
    assert!(!desk.scrolled()[0].at_once);
}

#[test]
fn nothing_glides_below_what_lies_over_it() {
    let mut desk = Desk::new(true);
    desk.ui.resize(80, 12);
    let root = desk.ui.root(Container::row());
    let first = desk.ui.add(root, Long { top: 0, says: true }.width(20));
    let second = desk.ui.add(root, Long { top: 7, says: true }.grow(1.0));
    desk.turn();
    let offsets = |desk: &Desk| desk.scrolled().iter().map(|s| s.offset).collect::<Vec<_>>();
    assert_eq!(offsets(&desk), [0, 7]);
    let page = desk.scrolled().to_vec();
    let settings = desk.ui.overlay_settings();
    let mut seen = Vec::new();
    for original_look in [false, true] {
        for at in 10..40 {
            let settings = OverlaySettings { original_look, animate: true, ..settings };
            desk.ui.set_overlay_settings(settings);
            let items = vec![MenuItem::new("one", 1), MenuItem::new("two", 2)];
            let menu = desk.ui.open(ContextMenu::new(items, Point::new(at, 1)));
            desk.rest();
            let shapes = desk.ui.screen().shapes();
            let reach = shapes.iter().find(|s| s.kind == Kind::Shadow).map(Shape::spread);
            assert_eq!(reach.is_none(), original_look, "{shapes:?}");
            let free = |list: &Scrolled| reach.is_some_and(|r| r.intersect(list.area).is_empty());
            let left: Vec<_> = page.iter().filter(|list| free(list)).copied().collect();
            seen.push(left.len());
            let (own, others): (Vec<Scrolled>, Vec<Scrolled>) = desk
                .scrolled()
                .iter()
                .copied()
                .partition(|s| !page.iter().any(|list| list.key == s.key));
            assert_eq!(others, left, "a menu from {at}, {reach:?}");
            // the menu's rows glide themselves
            assert!(own.iter().all(|s| reach.is_some_and(|r| r.intersect(s.area) == s.area)));
            assert_eq!(own.len(), usize::from(!original_look));
            desk.ui.close(menu);
            desk.rest();
            assert_eq!(offsets(&desk), [0, 7]);
        }
    }
    assert!([0, 1].iter().all(|n| seen[..30].contains(n)), "{seen:?}");
    desk.scroll(first, 3);
    desk.scroll(second, 8);
    assert_eq!(offsets(&desk), [3, 8]);
    let keys: Vec<u16> = desk.scrolled().iter().map(|s| s.key).collect();
    assert_eq!(keys, [1, 2], "a menu that came and went changes no key");
}

#[test]
fn of_a_list_in_a_list_the_outer_one_glides() {
    let mut desk = Desk::new(true);
    let outer = long(&mut desk);
    let inner = desk.ui.add(outer, Long { top: 5, says: true }.height(4));
    desk.turn();
    assert_eq!(desk.scrolled().iter().map(|s| s.offset).collect::<Vec<_>>(), [0]);
    desk.ui.get_mut(outer).unwrap().says = false;
    desk.ui.invalidate(outer);
    desk.turn();
    assert_eq!(desk.scrolled().iter().map(|s| s.offset).collect::<Vec<_>>(), [5]);
    desk.ui.remove(inner);
    desk.turn();
    assert_eq!(desk.scrolled(), []);
}

#[test]
fn rows_glide_only_while_no_other_widget_lies_over_them() {
    let mut desk = Desk::new(true);
    let root = desk.ui.root(Container::column());
    let rows = desk.ui.add(root, Long { top: 4, says: true }.height(5));
    let after = desk.ui.add(root, Label::new("maybe over the rows").height(1));
    // a gap below zero lays the next one over the last rows
    for (gap, free) in [(-1, false), (0, true), (-3, false), (1, true)] {
        desk.ui.style_mut(root).unwrap().gap = gap;
        desk.turn();
        let (list, label) = (desk.ui.rect(rows), desk.ui.rect(after));
        assert_eq!(list.intersect(label).is_empty(), free, "{list:?} {label:?}");
        assert_eq!(desk.scrolled().len(), usize::from(free), "{list:?} {label:?}");
    }
}

#[test]
fn an_area_that_is_cut_at_the_top_says_the_row_that_is_seen_first() {
    let whole =
        Scrolled { area: Rect::new(2, 1, 10, 8), key: 3, offset: 40, ..Scrolled::default() };
    let cut = whole.clipped(Rect::new(0, 4, 8, 20)).unwrap();
    assert_eq!((cut.area, cut.offset, cut.key), (Rect::new(2, 4, 6, 5), 43, 3));
    assert_eq!(whole.clipped(Rect::new(0, 9, 20, 5)), None);
}

/// A tree of ten rows with the keyboard, in a desk of eight.
fn tree(desk: &mut Desk) -> Id<TreeView<u32>> {
    let rows = (1..11).map(|n| TreeItem::new(n, format!("row {n}")));
    let tree = TreeView::new(rows.fold(TreeItem::new(0, "root"), TreeItem::child)).without_root();
    let tree = desk.ui.root(tree);
    desk.ui.focus(tree);
    desk.turn();
    tree
}

#[test]
fn the_mark_of_the_current_row_is_one_that_goes_from_row_to_row() {
    let (mut glides, mut plain) = (Desk::new(true), Desk::new(false));
    for desk in [&mut glides, &mut plain] {
        tree(desk);
    }
    let before = glides.marks();
    assert!(!before.is_empty(), "{:?}", glides.ui.screen().shapes());
    let time = glides.ui.theme().shapes.glide;
    assert!(before.iter().all(|s| s.area.y == before[0].area.y && s.fade == time));
    for row in 1..13 {
        for desk in [&mut glides, &mut plain] {
            desk.ui.dispatch_key(&mut Quiet, &KeyEvent::of(Key::Down));
            desk.turn();
        }
        let now = glides.marks();
        let known = |s: &Shape| (s.kind, s.key, s.glides);
        let (now_known, was) = (now.iter().map(known), before.iter().map(known));
        assert!(now_known.eq(was), "row {row}: {now:?}, before {before:?}");
        assert!(same_cells(glides.ui.screen(), plain.ui.screen()), "row {row}");
        assert_eq!(plain.marks(), [], "row {row}");
        assert_eq!(plain.scrolled(), []);
        // no two of a kind have one key, as the terminal knows them by it
        let shapes = glides.ui.screen().shapes();
        let twice = shapes.iter().enumerate().find(|(at, s)| {
            s.key != 0 && shapes[..*at].iter().any(|o| (o.kind, o.key) == (s.kind, s.key))
        });
        assert_eq!(twice, None, "row {row}");
    }
}

#[test]
fn a_terminal_that_starts_to_glide_or_stops_gets_the_list_it_would_have_had() {
    let mut desk = Desk::new(false);
    tree(&mut desk);
    let words = |desk: &Desk| {
        let list = desk.ui.screen().shapes().iter().map(|s| Shape { key: 0, ..*s });
        (list.collect::<Vec<_>>(), desk.scrolled().to_vec())
    };
    let plain = words(&desk);
    desk.ui.shapes.assumed_glides = true;
    desk.ui.follow_shapes();
    desk.turn();
    assert!(!desk.marks().is_empty() && !desk.scrolled().is_empty());
    // with animation off, all is where it is at once
    let theme = desk.ui.theme().clone();
    let still = Theme { shapes: ShapeLook { glide: 0, ..theme.shapes }, ..theme };
    let theme = desk.ui.theme().clone();
    desk.ui.set_theme(still);
    desk.ui.follow_shapes();
    desk.turn();
    assert_eq!(words(&desk), plain);
    desk.ui.set_theme(theme);
    desk.ui.follow_shapes();
    desk.turn();
    assert!(!desk.marks().is_empty());
    desk.ui.shapes.assumed_glides = false;
    desk.ui.follow_shapes();
    desk.turn();
    assert_eq!(words(&desk), plain);
}

#[test]
fn the_front_tab_and_a_switchs_knob_glide() {
    let mut desk = Desk::new(true);
    let root = desk.ui.root(Container::column());
    let tabs = desk.ui.add(root, TabStrip::new(["one", "two", "three"]));
    let switch = desk.ui.add(root, Switch { on: false }.height(1));
    desk.turn();
    let on_row = |desk: &Desk, y: i32| -> Vec<Shape> {
        desk.marks().into_iter().filter(|s| s.area.y == y).collect()
    };
    let (tab, knob) = (on_row(&desk, desk.ui.rect(tabs).y), on_row(&desk, desk.ui.rect(switch).y));
    assert!(!tab.is_empty());
    assert_eq!(knob.len(), 1, "{knob:?}");
    desk.ui.get_mut(tabs).unwrap().set_selected(2);
    desk.ui.invalidate(tabs);
    desk.ui.get_mut(switch).unwrap().on = true;
    desk.ui.invalidate(switch);
    desk.turn();
    let tab_now = on_row(&desk, desk.ui.rect(tabs).y);
    let knob_now = on_row(&desk, desk.ui.rect(switch).y);
    let keys = |list: &[Shape]| list.iter().map(|s| (s.kind, s.key)).collect::<Vec<_>>();
    assert_eq!((keys(&tab), keys(&knob)), (keys(&tab_now), keys(&knob_now)));
    assert!(tab_now[0].area.x > tab[0].area.x);
    let place = |s: &Shape| s.area.x * 16 + i32::from(s.inset[0]);
    assert!(place(&knob_now[0]) > place(&knob[0]), "{knob:?} {knob_now:?}");
}

struct Switch {
    on: bool,
}

impl Styled for Switch {}

impl Widget<Quiet> for Switch {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let ground = if self.on { cx.theme().accent } else { cx.theme().faint };
        let sign = Sign::Switch(self.on);
        let part = Part::Mark { sign, ink: cx.theme().text, ground };
        canvas.part(part, Rect::new(1, 0, 5, 1), PartState::default());
        canvas.text(1, 0, if self.on { "▐  ●▌" } else { "▐●  ▌" }, TextStyle::default());
    }
}

/// Switches three rows apart, as far as a notch of the wheel goes, by turns on and off.
struct Switches {
    top: i32,
    /// Names the part, or only paints what looks like one.
    named: bool,
}

impl Styled for Switches {}

impl Widget<Quiet> for Switches {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let (text, accent, faint) = (cx.theme().text, cx.theme().accent, cx.theme().faint);
        let Size { w, h } = canvas.size();
        canvas.scrolls(Rect::new(0, 1, w, h - 1), self.top);
        canvas.fill(Color::DEFAULT);
        let rows = (1..h).filter_map(|y| {
            let row = self.top + y - 1;
            (row % 3 == 0).then_some((y, row % 2 == 0))
        });
        // one that stays, over the rows
        for (y, on) in rows.chain([(0, true)]) {
            let ground = if on { accent } else { faint };
            if self.named {
                let part = Part::Mark { sign: Sign::Switch(on), ink: text, ground };
                canvas.part(part, Rect::new(20, y, 5, 1), PartState::default());
            }
            let style = TextStyle { fg: text, bg: ground, bold: false };
            canvas.text(20, y, if on { "   ● " } else { " ●   " }, style);
            canvas.text(1, y, "a switch", TextStyle { bg: Color::DEFAULT, ..style });
        }
    }
}

/// Strips of two tabs three rows apart, by turns the first and the second one in front.
struct Strips(i32);

impl Styled for Strips {}

impl Widget<Quiet> for Strips {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let (text, ground) = (cx.theme().text, cx.theme().panel_bg);
        let Size { w, h } = canvas.size();
        canvas.scrolls(Rect::new(0, 0, w, h), self.0);
        canvas.fill(Color::DEFAULT);
        for y in 0..h {
            let row = self.0 + y;
            for tab in (0..2).filter(|_| row % 3 == 0) {
                let state = PartState { current: row % 2 == tab, ..PartState::default() };
                canvas.part(Part::Tab(ground), Rect::new(1 + tab * 8, y, 7, 1), state);
                canvas.text(2 + tab * 8, y, "a tab", TextStyle { fg: text, ..Default::default() });
            }
        }
    }
}

#[test]
fn a_front_tab_that_scrolls_to_where_another_was_keeps_its_own_mark() {
    let mut desk = Desk::new(true);
    let page = desk.ui.root(Strips(0));
    desk.turn();
    let known = |desk: &Desk| -> Vec<(i32, Kind, u16)> {
        let top = desk.scrolled()[0].offset;
        desk.marks().iter().map(|s| (s.area.y + top, s.kind, s.key)).collect()
    };
    let (mut was, mut stayed) = (known(&desk), 0);
    for step in 0..8 {
        desk.ui.get_mut(page).unwrap().0 += if step < 4 { 3 } else { -3 };
        desk.ui.invalidate(page);
        desk.turn();
        let now = known(&desk);
        for &(row, kind, key) in &now {
            let before = was.iter().find(|(_, of, old)| (*of, *old) == (kind, key));
            assert!(before.is_none_or(|b| b.0 == row), "step {step}: {was:?}, now {now:?}");
            let there = was.iter().any(|b| (b.0, b.1) == (row, kind));
            assert_eq!(before.is_some(), there, "step {step}: {was:?}, now {now:?}");
            stayed += usize::from(there);
        }
        was = now;
    }
    assert!(stayed > 8, "{stayed}");
}

/// Moves the rows of a page with `scroll` and sees that the knob of each switch there has a key
/// that no other had the frame before, and keeps it while it is in view.
fn knobs_stay_with_their_rows(desk: &mut Desk, mut scroll: impl FnMut(&mut Desk, usize)) {
    let known = |desk: &Desk| -> Vec<(i32, u16)> {
        let [area] = desk.scrolled() else { panic!("{:?}", desk.scrolled()) };
        let inside =
            |s: &Shape| s.area.intersect(area.area) == s.area && (2..5).contains(&s.area.w);
        let knobs = desk.marks().into_iter().filter(inside);
        knobs.map(|s| (s.area.y - area.area.y + area.offset, s.key)).collect()
    };
    let (mut was, mut stayed, mut came) = (known(desk), 0, 0);
    assert!(was.len() > 1, "{was:?}");
    for step in 0..8 {
        let top = desk.scrolled()[0].offset;
        scroll(desk, step);
        assert_ne!(desk.scrolled()[0].offset, top, "step {step}");
        let now = known(desk);
        for &(row, key) in &now {
            let before = was.iter().find(|(_, old)| *old == key).map(|(row, _)| *row);
            match before {
                Some(before) => assert_eq!(before, row, "step {step}: {was:?}, now {now:?}"),
                None => assert!(was.iter().all(|(old, _)| *old != row), "{was:?}, now {now:?}"),
            }
            stayed += usize::from(before.is_some());
            came += usize::from(before.is_none());
        }
        was = now;
    }
    assert!(stayed > 4 && came > 4, "{stayed} stayed, {came} came");
}

#[test]
fn a_switch_that_scrolls_to_where_another_was_keeps_its_own_knob() {
    for named in [true, false] {
        let mut desk = Desk::new(true);
        let page = desk.ui.root(Switches { top: 0, named });
        desk.turn();
        let header = |desk: &Desk| desk.marks().iter().find(|s| s.area.y == 0).map(|s| s.key);
        let first = header(&desk);
        assert!(first.is_some());
        knobs_stay_with_their_rows(&mut desk, |desk, step| {
            desk.ui.get_mut(page).unwrap().top += if step < 4 { 3 } else { -3 };
            desk.ui.invalidate(page);
            desk.turn();
            assert_eq!(header(desk), first, "step {step}");
        });
    }
}

#[test]
fn the_switches_of_a_settings_page_keep_their_knobs_as_it_scrolls() {
    let mut desk = Desk::new(true);
    desk.ui.resize(80, 20);
    let toggles = (0..30).map(|i| {
        let toggle = Setting::toggle(format!("Option {i}"), move |_: &Quiet| i % 2 == 0, |_| 0);
        toggle.description("What it does.")
    });
    let section = SettingsSection::new("All", toggles.collect());
    desk.ui.root(SettingsView::new("Settings", vec![section]));
    desk.turn();
    let at = desk.scrolled()[0].area;
    knobs_stay_with_their_rows(&mut desk, |desk, step| {
        let kind = if step < 4 { MouseKind::WheelDown } else { MouseKind::WheelUp };
        desk.mouse(kind, at.x + 4, at.y + 4);
    });
}

/// A list of an app's own with a mark that glides, laid as a shape and written as a character.
struct Own {
    top: i32,
    current: i32,
}

impl Styled for Own {}

impl Widget<Quiet> for Own {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let ink = cx.theme().accent;
        canvas.scrolls(canvas.bounds(), self.top);
        canvas.fill(Color::DEFAULT);
        let area = Rect::new(0, self.current - self.top, 1, 1);
        let glides = Some(1);
        canvas.shape(Shape {
            area,
            fill: ink,
            blocks: Some(ink),
            fade: 90,
            glides,
            ..Shape::default()
        });
        for y in 0..canvas.height() {
            canvas.text(2, y, &format!("row {}", self.top + y), TextStyle::default());
        }
        canvas.text(0, area.y, "▎", TextStyle { fg: ink, ..TextStyle::default() });
    }
}

#[test]
fn a_widget_of_an_app_has_marks_that_glide_too() {
    let (mut glides, mut plain) = (Desk::new(true), Desk::new(false));
    let own = [&mut glides, &mut plain].map(|desk| {
        let own = desk.ui.root(Own { top: 0, current: 1 });
        desk.turn();
        own
    });
    let [was] = glides.marks()[..] else { panic!("{:?}", glides.marks()) };
    for (desk, own) in [&mut glides, &mut plain].into_iter().zip(own) {
        *desk.ui.get_mut(own).unwrap() = Own { top: 3, current: 6 };
        desk.ui.invalidate(own);
        desk.turn();
    }
    let [is] = glides.marks()[..] else { panic!("{:?}", glides.marks()) };
    assert_eq!((is.key, is.area), (was.key, Rect::new(0, 3, 1, 1)));
    assert_eq!((plain.marks(), plain.scrolled()), (vec![], &[][..]));
    assert_eq!(glides.scrolled()[0].offset, 3);
    assert!(same_cells(glides.ui.screen(), plain.ui.screen()));
    assert_eq!(glides.ui.screen().shapes().len(), plain.ui.screen().shapes().len());
}

/// A list that names no part: it fills its current row and writes a bar at its start.
struct Painted(i32);

impl Styled for Painted {}

impl Widget<Quiet> for Painted {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let (text, accent, faint) = (cx.theme().text, cx.theme().accent, cx.theme().faint);
        canvas.fill(Color::DEFAULT);
        for y in 0..canvas.height() {
            let bg = if y == self.0 { faint } else { Color::DEFAULT };
            let style = TextStyle { fg: text, bg, bold: false };
            canvas.text(0, y, &" ".repeat(canvas.width() as usize), style);
            if y == self.0 {
                canvas.text(0, y, "▌", TextStyle { fg: accent, ..style });
            }
            canvas.text(2, y, &format!("file {y}"), style);
        }
    }
}

#[test]
fn the_current_row_of_a_list_painted_by_hand_glides_as_the_librarys_own_does() {
    let mut desk = Desk::new(true);
    let list = desk.ui.root(Painted(1));
    desk.turn();
    let known = |desk: &Desk| -> Vec<_> {
        desk.marks().iter().map(|s| (s.kind, s.key, s.area.y)).collect()
    };
    let was = known(&desk);
    assert!(!was.is_empty(), "{:?}", desk.ui.screen().shapes());
    for row in [2, 6, 0] {
        desk.ui.get_mut(list).unwrap().0 = row;
        desk.ui.invalidate(list);
        desk.turn();
        let now = known(&desk);
        assert!(now.iter().all(|(.., y)| *y == row), "row {row}: {now:?}");
        assert!(now.iter().map(|m| (m.0, m.1)).eq(was.iter().map(|m| (m.0, m.1))), "row {row}");
    }
}
