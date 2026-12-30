use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::core::Styled;
use crate::core::theme::RowMark;
use crate::signal::Signal;
use crate::testing::TerminalScreen;
use crate::widgets::{Container, Label, LiveLabel};

/// What the widgets and the app of a test did, in order.
type Log = Rc<RefCell<Vec<String>>>;

struct Mine {
    log: Log,
    title: String,
    count: Signal<i32>,
}

impl App for Mine {
    type Msg = String;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: String) {
        self.log.borrow_mut().push(format!("update {msg}"));
    }

    const CATCHES_WIDGET_ERRORS: bool = true;

    fn widget_error(&mut self, _ui: &mut Ui<Self>, _id: WidgetId, what: &str) {
        self.log.borrow_mut().push(format!("widget error {what}"));
    }

    fn fault(&mut self, _ui: &mut Ui<Self>, what: String) {
        self.log.borrow_mut().push(format!("fault {what}"));
    }
}

/// Fills its rect with a letter and writes down what happens to it.
struct Probe {
    name: char,
    log: Log,
    seen_intact: Vec<bool>,
    takes: bool,
}

impl Probe {
    fn new(name: char, app: &Mine) -> Self {
        Self { name, log: app.log.clone(), seen_intact: Vec::new(), takes: false }
    }

    fn note(&self, what: &str) {
        self.log.borrow_mut().push(format!("{what} {}", self.name));
    }
}

impl Styled for Probe {}

impl Widget<Mine> for Probe {
    type Event = String;

    fn paint(&mut self, cx: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        // a probe named 'x' cannot paint
        assert!(self.name != 'x', "broken");
        self.note("paint");
        self.seen_intact.push(cx.intact());
        let cell = Cell::new(self.name, crate::Color::palette(7), crate::Color::DEFAULT);
        let size = canvas.size();
        for y in 0..size.h {
            for x in 0..size.w {
                if let Some(at) = canvas.cell(x, y) {
                    *at = cell;
                }
            }
        }
    }

    fn child(&mut self, _cx: &mut Cx<'_, Mine, String>, _from: WidgetId, event: &dyn Any) -> bool {
        let said = event.downcast_ref::<String>().map_or("?", String::as_str);
        self.note(&format!("{said} heard by"));
        self.takes
    }

    fn asked(&mut self, cx: &mut Cx<'_, Mine, String>, question: &mut dyn Any) -> bool {
        let Some(what) = question.downcast_mut::<&str>() else { return false };
        match *what {
            "say" => cx.ui.emit(format!("from {}", self.name)),
            "leave" => {
                let me = cx.ui.me();
                cx.ui.remove(me);
                cx.ui.emit(format!("bye from {}", self.name));
            }
            _ => return false,
        }
        true
    }

    fn tick(&mut self, cx: &mut Cx<'_, Mine, String>, key: u32, cycle: i64) {
        self.note(&format!("tick {key} {cycle} at"));
        // key 9 takes its widget away
        if key == 9 {
            let me = cx.ui.me();
            cx.ui.remove(me);
        }
    }

    fn animate(&mut self, _cx: &mut Cx<'_, Mine, String>, key: u32, value: f32) {
        self.note(&format!("value {key} {value} of"));
    }

    fn received(&mut self, _cx: &mut Cx<'_, Mine, String>, what: Box<dyn Any + Send>) {
        let what = what.downcast::<&str>().map_or("?", |s| *s);
        self.note(&format!("{what} received by"));
    }

    fn mounted(&mut self, cx: &mut Cx<'_, Mine, String>) {
        self.note("mounted");
        if self.name == 'm' {
            cx.ui.emit("here".into());
        }
    }

    fn resized(&mut self, _cx: &mut Cx<'_, Mine, String>, _from: Rect, to: Rect) {
        if self.name == 'z' {
            self.note(&format!("{}x{}", to.w, to.h));
        }
    }

    fn detached(&mut self, cx: &mut Cx<'_, Mine, String>) {
        self.note("detached");
        cx.ui.emit(format!("gone {}", self.name));
    }
}

struct Bench {
    app: Mine,
    ui: Ui<Mine>,
    screen: TerminalScreen,
}

impl Bench {
    fn new(width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        Self {
            app: Mine { log: Log::default(), title: String::new(), count: Signal::new(0) },
            ui,
            screen: TerminalScreen::new(width, height),
        }
    }

    /// The bytes the frame sent.
    fn frame(&mut self) -> usize {
        let mut out = Vec::new();
        self.ui.frame(&mut self.app, &mut out);
        self.screen.feed(&out);
        out.len()
    }

    fn row(&self, y: i32) -> String {
        (0..self.screen.width()).map(|x| self.screen.get(x, y).ch).collect()
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.app.log.borrow_mut())
    }

    fn probe(&self, name: char) -> Probe {
        Probe::new(name, &self.app)
    }
}

#[test]
fn a_subtree_is_mounted_and_painted_parents_first() {
    let mut b = Bench::new(20, 10);
    let root = b.ui.root(b.probe('r'));
    let child = b.ui.add(root, b.probe('c').height(3));
    b.ui.add(child, b.probe('g').height(1));
    b.frame();
    assert_eq!(b.log(), ["mounted r", "mounted c", "mounted g", "paint r", "paint c", "paint g"]);
    assert_eq!(b.ui.rect(root), Rect::new(0, 0, 20, 10));
    assert_eq!(b.ui.rect(child), Rect::new(0, 0, 20, 3));
    assert_eq!(b.row(0), "g".repeat(20));
    assert_eq!(b.row(1), "c".repeat(20));
    assert_eq!(b.row(3), "r".repeat(20));

    // one added later hears of it before the next frame
    let late = b.ui.add(root, b.probe('l').height(1));
    b.frame();
    assert_eq!(b.log()[0], "mounted l");
    assert_eq!(b.ui.rect(late), Rect::new(0, 3, 20, 1));
}

#[test]
fn a_removed_subtree_is_told_children_first_and_its_cells_are_blanked() {
    let mut b = Bench::new(6, 3);
    let root = b.ui.root(Container::column());
    let child = b.ui.add(root, b.probe('c').height(2));
    let grand = b.ui.add(child, b.probe('g').height(1));
    b.frame();
    b.log();

    b.ui.remove(child);
    b.frame();
    assert_eq!(
        b.log(),
        ["detached g", "detached c", "gone g heard by c"],
        "c is on its way out and hears g all the same"
    );
    assert_eq!([b.row(0), b.row(1)], ["      ", "      "]);
    assert!(b.ui.get(child).is_none() && b.ui.get(grand).is_none());
    assert_eq!(b.ui.rect(child), Rect::default());
    assert_eq!(b.ui.children(root).count(), 0);
}

#[test]
fn a_stale_id_does_nothing_and_an_id_of_another_ui_is_stale() {
    let mut b = Bench::new(4, 2);
    let root = b.ui.root(Container::column());
    let old = b.ui.add(root, b.probe('a'));
    b.ui.remove(old);
    let new = b.ui.add(root, b.probe('b'));
    assert!(old.raw() != new.raw());
    assert!(b.ui.get(old).is_none());
    assert!(b.ui.get_mut(old).is_none());
    assert!(!b.ui.ask(&mut b.app, old, &mut "say"));
    b.ui.remove(old);
    let orphan = b.ui.add(old, b.probe('o'));
    assert!(b.ui.get(orphan).is_none());
    assert!(b.ui.get(new).is_some());
    // another type under the same id reads as nothing
    assert!(b.ui.get(new.raw().cast::<Label>()).is_none());

    let mut other: Ui<Mine> = Ui::new(4, 2);
    other.root(Container::column());
    assert!(other.get(root.raw().cast::<Container>()).is_none());
}

#[test]
fn what_a_widget_says_climbs_to_its_parents_before_the_connection() {
    let mut b = Bench::new(4, 2);
    let root = b.ui.root(b.probe('r'));
    let middle = b.ui.add(root, b.probe('m'));
    let leaf = b.ui.add(middle, b.probe('l'));
    b.ui.on(leaf, Some);
    b.frame();
    b.log();

    assert!(b.ui.ask(&mut b.app, leaf, &mut "say"));
    assert_eq!(b.log(), ["from l heard by m", "from l heard by r", "update from l"]);

    b.ui.get_mut(middle).unwrap().takes = true;
    b.ui.ask(&mut b.app, leaf, &mut "say");
    assert_eq!(b.log(), ["from l heard by m"]);
}

#[test]
fn quietly_drops_what_is_said_inside_it() {
    let mut b = Bench::new(4, 2);
    let root = b.ui.root(Container::column());
    let leaf = b.ui.add(root, b.probe('l'));
    b.ui.on(leaf, Some);
    b.frame();
    b.log();

    let app = &mut b.app;
    b.ui.quietly(|ui| ui.ask(app, leaf, &mut "say"));
    assert_eq!(b.log(), Vec::<String>::new());
    b.ui.quietly(|ui| ui.remove(leaf));
    b.frame();
    assert_eq!(b.log(), ["detached l"]);
}

#[test]
fn a_widget_that_removes_itself_is_still_heard() {
    let mut b = Bench::new(4, 2);
    let root = b.ui.root(b.probe('r'));
    let leaf = b.ui.add(root, b.probe('l'));
    b.ui.on(leaf, Some);
    b.frame();
    b.log();

    b.ui.ask(&mut b.app, leaf, &mut "leave");
    assert_eq!(
        b.log(),
        [
            "detached l",
            "bye from l heard by r",
            "update bye from l",
            "gone l heard by r",
            "update gone l"
        ]
    );
    assert!(b.ui.get(leaf).is_none());
}

#[test]
fn a_detached_widget_keeps_itself_and_comes_back() {
    let mut b = Bench::new(4, 2);
    let root = b.ui.root(Container::column());
    let page = b.ui.add(root, b.probe('p').grow(1.0));
    b.ui.get_mut(page).unwrap().name = 'q';
    b.frame();
    b.ui.detach(page);
    b.frame();
    assert_eq!(b.row(0), "    ");
    assert!(b.ui.get(page).is_some());
    b.log();

    b.ui.attach(root, page);
    b.frame();
    assert_eq!(b.log(), ["mounted q", "paint q"]);
    assert_eq!(b.row(0), "qqqq");
}

#[test]
fn a_widget_cannot_be_put_under_itself() {
    let mut b = Bench::new(4, 2);
    let root = b.ui.root(Container::column());
    let a = b.ui.add(root, Container::column());
    let under = b.ui.add(a, Container::column());
    b.ui.attach(under, a);
    b.ui.reparent(a, under);
    b.ui.attach(a, a);
    assert_eq!(b.ui.parent(a), Some(root.raw()));
    assert_eq!(b.ui.parent(under), Some(a.raw()));
}

#[test]
fn a_reparented_widget_hears_nothing_and_moves() {
    let mut b = Bench::new(8, 2);
    let root = b.ui.root(Container::row());
    let left = b.ui.add(root, Container::column().width(4));
    let right = b.ui.add(root, Container::column().width(4));
    let page = b.ui.add(left, b.probe('p').grow(1.0));
    b.frame();
    b.log();

    b.ui.reparent(page, right);
    b.frame();
    assert_eq!(b.log(), ["paint p"]);
    assert_eq!(b.row(0), "    pppp");
}

#[test]
fn a_widget_that_cannot_paint_shows_why_is_reported_once_and_the_rest_goes_on() {
    let mut b = Bench::new(20, 2);
    let root = b.ui.root(Container::column());
    let broken = b.ui.add(root, b.probe('x').height(1));
    b.ui.add(root, Label::new("still here").inset(0));
    b.frame();
    assert_eq!(b.row(0).trim_end(), "! Probe: broken");
    assert_eq!(b.row(1).trim_end(), "still here");
    assert_eq!(b.log(), ["mounted x", "widget error broken"]);

    b.ui.invalidate(broken);
    b.frame();
    assert_eq!(b.log(), Vec::<String>::new());
    b.ui.get_mut(broken).expect("live").name = 'y';
    b.frame();
    assert_eq!(b.log(), ["paint y"]);
    assert_eq!(b.row(0).trim_end(), "y".repeat(20));
}

#[test]
fn a_frame_with_nothing_new_sends_nothing_and_paints_nothing() {
    let mut b = Bench::new(10, 2);
    let root = b.ui.root(Container::column());
    let probe = b.ui.add(root, b.probe('a').height(1));
    b.ui.add(root, Label::new("hi"));
    b.ui.add(root, LiveLabel::new(|app: &Mine, out| out.push_str(&app.title)));
    assert!(b.frame() > 0);
    for _ in 0..3 {
        assert_eq!(b.frame(), 0);
    }
    assert_eq!(b.ui.paint_count(probe), 1);
}

#[test]
fn a_value_read_from_the_app_repaints_in_the_frame_it_changed_and_not_otherwise() {
    let mut b = Bench::new(10, 1);
    let label = b.ui.root(LiveLabel::new(|app: &Mine, out| out.push_str(&app.title)));
    b.app.title.push_str("one");
    b.frame();
    b.frame();
    assert_eq!(b.ui.paint_count(label), 1);
    b.app.title = "42".into();
    b.frame();
    assert_eq!(b.ui.paint_count(label), 2);
    assert_eq!(b.row(0), " 42       ");
    // a new string that reads the same is no change
    b.app.title = String::from("42");
    b.frame();
    assert_eq!(b.ui.paint_count(label), 2);

    b.ui.remove(label);
    b.app.title = "7".into();
    b.frame();
    assert_eq!(b.row(0), "          ");
}

#[test]
fn a_signal_is_shown_as_it_changes() {
    let mut b = Bench::new(6, 1);
    let label = b.ui.root(LiveLabel::new(|app: &Mine, out| {
        out.push_str(&app.count.get().to_string());
    }));
    b.frame();
    b.app.count.set(3);
    b.frame();
    assert_eq!(b.row(0), " 3    ");
    b.app.count.set(3);
    b.frame();
    assert_eq!(b.ui.paint_count(label), 2);
}

#[test]
fn a_container_holds_children_and_paints_nothing() {
    let mut b = Bench::new(20, 6);
    let root = b.ui.root(Container::column());
    b.ui.add(root, Label::new("hi").height(1));
    b.frame();
    assert_eq!(b.screen.get(1, 0).ch, 'h');
    assert_eq!(b.row(1).trim(), "");
}

#[test]
fn a_column_of_unsized_widgets_gives_each_the_rows_it_asks_for() {
    let mut b = Bench::new(20, 8);
    let root = b.ui.root(Container::column());
    let title = b.ui.add(root, Label::new("title").inset(0));
    let row = b.ui.add(root, Container::row().gap(1));
    let button = b.ui.add(row, Tall);
    let below = b.ui.add(root, Label::new("below").inset(0));
    b.frame();
    assert_eq!(b.ui.rect(title).h, 1);
    assert_eq!(b.ui.rect(row), Rect::new(0, 1, 20, 3), "as tall as its tallest child");
    assert_eq!(b.ui.rect(button), Rect::new(0, 1, 8, 3));
    assert_eq!(b.ui.rect(below).y, 4);
}

/// Says it is 8 × 3.
struct Tall;

impl Styled for Tall {}

impl Widget<Mine> for Tall {
    type Event = ();

    fn measure(&mut self, _cx: &View<'_, Mine>, _room: Size) -> Size {
        Size::new(8, 3)
    }

    fn paint(&mut self, _cx: &View<'_, Mine>, _canvas: &mut Canvas<'_>) {}
}

#[test]
fn a_size_asked_for_and_grow_win_over_the_natural_one() {
    let mut b = Bench::new(40, 10);
    let root = b.ui.root(Container::column());
    let sized = b.ui.add(root, Label::new("sized").height(4));
    let row = b.ui.add(root, Container::row().grow(1.0));
    let a = b.ui.add(row, Label::new("a").grow(1.0));
    let z = b.ui.add(row, Label::new("a much longer label").grow(1.0));
    b.frame();
    assert_eq!(b.ui.rect(sized).h, 4);
    assert_eq!(b.ui.rect(row).h, 6);
    assert_eq!((b.ui.rect(a).w, b.ui.rect(z).w), (20, 20));
}

/// As wide as its theme's row mark says.
struct Themed;

impl Styled for Themed {}

impl Widget<Mine> for Themed {
    type Event = ();

    fn measure(&mut self, cx: &View<'_, Mine>, _room: Size) -> Size {
        Size::new(if cx.theme().current_row == RowMark::Bar { 3 } else { 6 }, 1)
    }

    fn paint(&mut self, _cx: &View<'_, Mine>, _canvas: &mut Canvas<'_>) {}
}

#[test]
fn a_new_theme_has_every_widget_measured_again() {
    let mut b = Bench::new(20, 4);
    let marked = |current_row| Theme { current_row, ..Theme::MONO };
    b.ui.set_theme(marked(RowMark::Bar));
    let root = b.ui.root(Container::column());
    let row = b.ui.add(root, Container::row());
    let themed = b.ui.add(row, Themed);
    let other = b.ui.add(root, Label::new("other"));
    b.frame();
    // every widget was told its first size: one layout more and none is left to measure
    b.ui.style_mut(other);
    b.frame();
    assert_eq!(b.ui.rect(themed).w, 3);
    b.ui.set_theme(marked(RowMark::Fill));
    // the next layout, whatever asks for it
    b.ui.style_mut(other);
    b.frame();
    assert_eq!(b.ui.rect(themed).w, 6);
}

fn paint_again(b: &mut Bench, id: Id<Probe>) -> bool {
    b.ui.invalidate(id);
    b.frame();
    *b.ui.get(id).unwrap().seen_intact.last().unwrap()
}

#[test]
fn a_second_paint_finds_its_cells_and_a_theme_change_loses_them() {
    let mut b = Bench::new(10, 2);
    let k = b.ui.root(b.probe('a'));
    b.frame();
    assert_eq!(b.ui.get(k).unwrap().seen_intact, [false]);
    assert!(paint_again(&mut b, k));
    b.ui.set_theme(Theme::MONO);
    b.frame();
    assert_eq!(b.ui.get(k).unwrap().seen_intact.last(), Some(&false));
    assert!(paint_again(&mut b, k));
}

#[test]
fn a_ground_fills_what_is_left_to_the_terminal_and_a_theme_takes_its_place() {
    let mut b = Bench::new(10, 3);
    let root = b.ui.root(Container::column());
    b.ui.add(root, b.probe('a').height(1));
    let theme = |panel| {
        let mut theme = Theme::MONO;
        theme.panel_bg = panel;
        theme
    };
    let grounds = |b: &mut Bench| {
        b.frame();
        // a cell the widget paints, and one nothing paints
        [(0, 0), (0, 2)].map(|(x, y)| b.ui.screen().get(x, y).expect("there").bg)
    };
    let (paper, ink) = (crate::Color::palette(255), crate::Color::palette(233));
    b.ui.set_theme(theme(paper));
    assert_eq!(grounds(&mut b), [crate::Color::DEFAULT; 2], "off unless asked for");
    b.ui.set_ground(Some(ThemeRole::PanelBg));
    assert_eq!(grounds(&mut b), [paper; 2]);
    b.ui.set_theme(theme(ink));
    assert_eq!(grounds(&mut b), [ink; 2]);
    b.ui.set_theme(theme(crate::Color::DEFAULT));
    assert_eq!(grounds(&mut b), [crate::Color::DEFAULT; 2], "a see-through panel");
}

#[test]
fn a_parents_repaint_loses_the_childs_cells_unless_it_survives_it() {
    let mut b = Bench::new(10, 3);
    let parent = b.ui.root(b.probe('p'));
    let child = b.ui.add(parent, b.probe('c').width(4).height(1));
    b.frame();
    assert!(paint_again(&mut b, child));
    b.ui.invalidate(parent);
    b.frame();
    assert_eq!(b.ui.get(child).unwrap().seen_intact.last(), Some(&false));
    assert_eq!(&b.row(0)[..5], "ccccp");

    b.ui.set_survives_repaint(child, true);
    let painted = b.ui.paint_count(child);
    b.ui.invalidate(parent);
    b.frame();
    assert_eq!(b.ui.paint_count(child), painted);
}

#[test]
fn a_widget_that_moved_starts_again() {
    let mut b = Bench::new(10, 4);
    let root = b.ui.root(Container::column());
    let a = b.ui.add(root, b.probe('a').height(1));
    let z = b.ui.add(root, b.probe('b').height(1));
    b.frame();
    assert!(paint_again(&mut b, z));
    b.ui.style_mut(a).unwrap().height = Some(2);
    b.frame();
    assert_eq!(b.ui.get(z).unwrap().seen_intact.last(), Some(&false));
    assert!(paint_again(&mut b, z));
    assert_eq!(b.row(2), "b".repeat(10));
}

#[test]
fn room_no_widget_covers_is_blanked() {
    let mut b = Bench::new(6, 3);
    let root = b.ui.root(b.probe('a').height(3));
    b.frame();
    b.ui.style_mut(root).unwrap().height = Some(1);
    b.frame();
    assert_eq!([b.row(0), b.row(2)], ["aaaaaa", "      "]);
}

#[test]
fn a_disabled_widget_and_those_under_it_are_dim() {
    let mut b = Bench::new(6, 2);
    let root = b.ui.root(Container::column());
    let group = b.ui.add(root, Container::column().grow(1.0));
    let inner = b.ui.add(group, b.probe('a').grow(1.0));
    b.frame();
    b.ui.set_enabled(group, false);
    assert!(!b.ui.enabled(inner));
    b.frame();
    assert_eq!(b.screen.get(0, 0).fg, b.ui.theme().get(ThemeRole::Dim));
    b.ui.set_enabled(group, true);
    b.frame();
    assert_eq!(b.screen.get(0, 0).fg, crate::Color::palette(7));
}

#[test]
fn a_resize_repaints_and_sends_the_screen_once_more_when_it_holds_still() {
    let mut b = Bench::new(6, 2);
    let root = b.ui.root(b.probe('a'));
    b.frame();
    b.ui.resize(8, 3);
    b.screen = TerminalScreen::new(8, 3);
    assert!(b.frame() > 0);
    assert_eq!(b.ui.rect(root), Rect::new(0, 0, 8, 3));
    assert_eq!(b.row(2), "a".repeat(8));

    b.ui.clock_mut().advance(Duration::from_millis(119));
    assert_eq!(b.frame(), 0);
    b.ui.clock_mut().advance(Duration::from_millis(1));
    b.screen = TerminalScreen::new(8, 3);
    assert!(b.frame() > 0);
    assert_eq!(b.row(2), "a".repeat(8));
    assert_eq!(b.frame(), 0);
}

/// Asks to be painted again while it prepares, and has another do so once.
struct Restless {
    other: Option<Id<Probe>>,
}

impl Widget<Mine> for Restless {
    type Event = ();

    fn prepare(&mut self, cx: &mut Cx<'_, Mine, ()>) {
        cx.ui.repaint();
        if let Some(other) = self.other.take() {
            cx.ui.invalidate(other);
        }
    }

    fn paint(&mut self, _cx: &View<'_, Mine>, _canvas: &mut Canvas<'_>) {}
}

#[test]
fn asking_for_a_repaint_of_itself_while_preparing_still_goes_idle() {
    let mut b = Bench::new(6, 3);
    let root = b.ui.root(Container::column());
    let before = b.ui.add(root, b.probe('a').height(1));
    let restless = b.ui.add(root, Restless { other: None });
    let after = b.ui.add(root, b.probe('z').height(1));
    b.frame();
    b.frame();
    assert_eq!(b.ui.paint_count(restless), 1);

    // one later in the order is painted in this frame, an earlier one in the next
    for (other, now) in [(after, 2), (before, 1)] {
        b.ui.get_mut(restless).unwrap().other = Some(other);
        b.frame();
        assert_eq!(b.ui.paint_count(other), now);
        b.frame();
        assert_eq!(b.ui.paint_count(other), 2);
        assert_eq!(b.frame(), 0);
    }
}

#[test]
fn a_resize_and_back_before_a_frame_still_sends_the_screen() {
    let mut b = Bench::new(6, 2);
    b.ui.root(b.probe('a'));
    b.frame();
    b.ui.resize(3, 1);
    b.ui.resize(6, 2);
    assert!(b.frame() > 0);
    b.ui.resize(6, 2);
    assert!(b.frame() > 0);
    assert_eq!(b.row(1), "aaaaaa");
}

#[test]
fn quietly_drops_what_a_widget_says_on_mounting() {
    let mut b = Bench::new(6, 2);
    let root = b.ui.root(Container::column());
    let probe = b.probe('m');
    b.ui.quietly(|ui| {
        let probe = ui.add(root, probe);
        ui.on(probe, Some);
    });
    b.frame();
    assert!(!b.log().iter().any(|line| line == "update here"));
}

#[test]
fn a_widget_collapsed_from_the_start_hears_of_the_place_it_gets() {
    let mut b = Bench::new(6, 3);
    let root = b.ui.root(Container::column());
    // at the origin, where a collapsed rect and one never laid out look the same
    let z = b.ui.add(root, b.probe('z').height(1));
    b.ui.set_collapsed(z, true);
    b.frame();
    let heard = |b: &Bench| b.log().into_iter().filter(|l| l.contains('x')).collect::<Vec<_>>();
    assert_eq!(heard(&b), Vec::<String>::new(), "the first place is not news");
    b.ui.set_collapsed(z, false);
    b.frame();
    assert_eq!(heard(&b), ["6x1 z"]);
    b.ui.set_collapsed(z, true);
    b.frame();
    assert_eq!(heard(&b), ["0x0 z"]);
}

#[test]
fn a_screen_of_no_cells_is_one_cell() {
    let mut b = Bench::new(6, 2);
    b.ui = Ui::new(0, -3);
    b.ui.root(b.probe('a'));
    b.screen = TerminalScreen::new(1, 1);
    b.frame();
    assert_eq!(b.row(0), "a");
}

#[test]
fn a_new_widget_is_not_told_of_its_first_place() {
    let mut b = Bench::new(10, 4);
    let root = b.ui.root(b.probe('r'));
    b.frame();
    b.log();
    let first = b.ui.add(root, b.probe('z').height(1));
    b.frame();
    assert_eq!(b.log(), ["mounted z", "paint z"]);
    b.ui.style_mut(first).unwrap().height = Some(2);
    b.frame();
    assert!(b.log().contains(&"10x2 z".to_string()));
}

#[test]
fn what_lies_outside_a_removed_widget_is_blanked_too() {
    let mut b = Bench::new(6, 3);
    let root = b.ui.root(Container::column());
    let stays = b.ui.add(root, Container::column().height(1));
    let goes = b.ui.add(root, Container::column().height(1));
    let child = b.ui.add(stays, b.probe('c').height(1));
    b.frame();
    assert_eq!(b.row(0), "cccccc");
    // it moves under `goes` and keeps its old place until the next layout
    b.ui.reparent(child, goes);
    b.ui.remove(goes);
    b.frame();
    assert_eq!(b.row(0), "      ");
}

#[test]
fn what_is_added_off_screen_asks_for_no_layout() {
    let mut app = Mine { log: Log::default(), title: String::new(), count: Signal::new(0) };
    let mut ui: Ui<Mine> = Ui::new(20, 2);
    let root = ui.root(Container::row());
    let label = ui.add(root, Label::new("a").inset(0));
    let away = ui.add(root, Container::column());
    ui.frame(&mut app, &mut Vec::new());
    ui.detach(away);
    ui.frame(&mut app, &mut Vec::new());
    ui.get_mut(label).expect("live").set_text("abc");
    ui.add(away, Container::column());
    ui.frame(&mut app, &mut Vec::new());
    assert_eq!(ui.rect(label).w, 1);
}

#[cfg(test)]
mod both_looks;
#[cfg(test)]
mod by_hand;
#[cfg(test)]
mod centred;
mod clipboard;
#[cfg(test)]
mod drawings;
#[cfg(test)]
mod gliding;
mod held;
mod host;
#[cfg(test)]
mod loop_edges;
mod loop_work;
mod moves;
#[cfg(test)]
mod orders;
#[cfg(test)]
mod raised;
mod remove_all;
#[cfg(test)]
mod shared;
mod signs;
mod told;

#[test]
fn what_surrounds_a_widget_with_no_cells_is_painted_again_as_it_goes() {
    let mut b = Bench::new(6, 4);
    let root = b.ui.root(Container::column());
    let around = b.ui.add(root, b.probe('a').height(3));
    b.ui.add(around, b.probe('b').height(1));
    let none = b.ui.add(around, b.probe('n').height(0));
    b.frame();
    b.log();

    b.ui.remove(none);
    b.frame();
    assert!(b.log().contains(&"paint a".to_owned()));
}
