use std::time::Duration;

use super::{TabDrag, TabStrip, TabsEvent};
use crate::anim::Clock;
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{
    App, Cx, Drag, DragData, DropEffect, Id, Styled, Ui, View, Widget, canvas::Canvas,
};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::Container;
use crate::{Point, Size};

/// Keeps its own titles, as an app does, and writes down what the strip said.
#[derive(Default)]
struct Mine {
    strip: Option<Id<TabStrip>>,
    titles: Vec<String>,
    said: Vec<TabsEvent>,
    got: Option<TabDrag>,
}

impl App for Mine {
    type Msg = TabsEvent;

    fn update(&mut self, ui: &mut Ui<Self>, event: TabsEvent) {
        self.said.push(event);
        match event {
            TabsEvent::Closed(at) => _ = self.titles.remove(at),
            TabsEvent::Moved { from, to } => {
                let title = self.titles.remove(from);
                self.titles.insert(to, title);
            }
            TabsEvent::Selected(_) | TabsEvent::Added => return,
        }
        if let Some(strip) = self.strip.and_then(|id| ui.get_mut(id)) {
            strip.set_titles(&self.titles);
        }
    }
}

/// Takes any tab dropped on it.
struct Target;

impl Styled for Target {}

impl Widget<Mine> for Target {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Mine>, _canvas: &mut Canvas<'_>) {}

    fn measure(&mut self, _cx: &View<'_, Mine>, room: Size) -> Size {
        room
    }

    fn drag_over(&mut self, _cx: &mut Cx<'_, Mine, ()>, drag: &mut Drag, _at: Point) -> DropEffect {
        match drag.payload().downcast_ref::<TabDrag>() {
            Some(_) => DropEffect::Move,
            None => DropEffect::None,
        }
    }

    fn dropped(&mut self, cx: &mut Cx<'_, Mine, ()>, drag: &Drag, _at: Point, _effect: DropEffect) {
        cx.app.got = drag.payload().downcast_ref::<TabDrag>().copied();
    }
}

struct Desk {
    app: Mine,
    ui: Ui<Mine>,
    strip: Id<TabStrip>,
}

impl Desk {
    fn new(titles: &[&str], width: i32, set: impl FnOnce(&mut TabStrip)) -> Self {
        let mut ui = Ui::new(width, 4);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let mut strip = TabStrip::new(titles.iter().copied());
        set(&mut strip);
        let root = ui.root(Container::column());
        let strip = ui.add(root, strip.height(1));
        ui.on(strip, Some);
        let app = Mine {
            strip: Some(strip),
            titles: titles.iter().map(|&t| t.to_owned()).collect(),
            ..Mine::default()
        };
        let mut desk = Self { app, ui, strip };
        desk.frames();
        desk
    }

    fn frames(&mut self) {
        for _ in 0..2 {
            self.ui.frame(&mut self.app, &mut Vec::new());
        }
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
        self.frames();
    }

    fn click(&mut self, x: i32) {
        self.mouse(MouseKind::Press, 0, x, 0);
        self.mouse(MouseKind::Release, 0, x, 0);
    }

    fn drag(&mut self, from: i32, to: i32, row: i32) {
        self.mouse(MouseKind::Press, 0, from, 0);
        self.mouse(MouseKind::Motion, 0, to, row);
        self.mouse(MouseKind::Release, 0, to, row);
    }

    fn key(&mut self, key: Key) {
        self.ui.dispatch_key(&mut self.app, &KeyEvent::of(key));
        self.frames();
    }

    fn row(&self) -> String {
        let screen = self.ui.screen();
        (0..screen.width()).map(|x| screen.get(x, 0).unwrap().ch()).collect()
    }

    fn selected(&self) -> usize {
        self.ui.get(self.strip).unwrap().selected()
    }
}

#[test]
fn a_click_selects_the_close_mark_closes_the_plus_adds() {
    let mut desk = Desk::new(&["one", "two", "three"], 40, |s| {
        (s.closable, s.addable) = (true, true);
    });
    assert!(desk.row().starts_with(" one ×  two ×  three ×"));

    desk.click(9);
    assert_eq!(desk.selected(), 1);
    desk.click(5);
    assert_eq!(desk.app.titles, ["two", "three"]);
    desk.click(38);
    let said = [TabsEvent::Selected(1), TabsEvent::Closed(0), TabsEvent::Added];
    assert_eq!(desk.app.said, said);
}

#[test]
fn an_overflowing_strip_keeps_the_selected_tab_in_sight() {
    let titles: Vec<String> = (0..12).map(|i| format!("tab{i}")).collect();
    let titles: Vec<&str> = titles.iter().map(String::as_str).collect();
    let mut desk = Desk::new(&titles, 30, |_| {});
    assert!(desk.row().contains("tab0") && desk.row().contains('›'));
    assert!(!desk.row().contains("tab9"));

    desk.ui.get_mut(desk.strip).unwrap().set_selected(9);
    desk.frames();
    assert!(desk.row().contains("tab9"), "{}", desk.row());
    assert!(!desk.row().contains("tab0"));
}

#[test]
fn a_focused_strip_walks_with_the_arrow_keys() {
    let mut desk = Desk::new(&["a", "b", "c"], 30, |s| s.focusable = true);
    desk.ui.focus(desk.strip);
    for _ in 0..3 {
        desk.key(Key::Right);
    }
    assert_eq!(desk.selected(), 2);
    desk.key(Key::Left);
    assert_eq!(desk.selected(), 1);
    desk.key(Key::End);
    desk.key(Key::Home);
    assert_eq!(desk.selected(), 0);
}

#[test]
fn delete_asks_for_the_selected_tab_to_go() {
    let mut desk = Desk::new(&["a", "b"], 30, |s| (s.focusable, s.closable) = (true, true));
    desk.ui.focus(desk.strip);
    desk.key(Key::Delete);
    assert_eq!(desk.app.titles, ["b"]);
}

#[test]
fn the_strip_stops_scrolling_when_its_last_tab_is_in_sight() {
    let mut desk = Desk::new(&["alpha", "beta", "gamma", "delta", "epsilon"], 24, |_| {});
    for _ in 0..12 {
        desk.mouse(MouseKind::WheelDown, 65, 8, 0);
    }
    assert!(desk.row().contains("epsilon") && desk.row().contains("delta"), "{}", desk.row());
}

#[test]
fn a_tab_dragged_to_another_place_moves_there() {
    let mut desk = Desk::new(&["one", "two", "three"], 40, |s| s.movable = true);
    // "one" columns 0-4, "two" 5-9, "three" 10-16: "one" past "three"'s middle
    desk.drag(2, 15, 0);
    assert_eq!(desk.app.titles, ["two", "three", "one"]);
    desk.drag(14, 0, 0);
    assert_eq!(desk.app.titles[0], "one");
}

#[test]
fn a_click_still_selects_without_moving_anything() {
    let mut desk = Desk::new(&["one", "two", "three"], 40, |s| s.movable = true);
    desk.click(7);
    assert_eq!(desk.selected(), 1);
    assert_eq!(desk.app.titles, ["one", "two", "three"]);
}

#[test]
fn a_tab_carries_its_strip_and_index_to_other_widgets() {
    let mut desk = Desk::new(&["one", "two", "three"], 40, |s| s.drag_out = true);
    let root = desk.ui.parent(desk.strip).unwrap();
    desk.ui.add(root, Target.grow(1.0));
    desk.frames();
    desk.drag(7, 10, 3);
    assert_eq!(desk.app.got, Some(TabDrag { strip: desk.strip.raw(), index: 1 }));
    assert_eq!(desk.selected(), 1);
}

#[test]
fn tabs_have_their_own_tooltips_and_the_middle_button_closes() {
    let mut desk = Desk::new(&["one", "two", "three"], 40, |s| {
        s.closable = true;
        s.tooltips = vec!["first tab".to_owned(), "second tab".to_owned()];
    });
    // "one" with its close mark is columns 0-6, "two" 7-13
    let strip = desk.ui.get(desk.strip).unwrap();
    assert_eq!((strip.tab_at(1), strip.tab_at(8), strip.tab_at(39)), (Some(0), Some(1), None));

    desk.mouse(MouseKind::Motion, 3, 8, 0);
    desk.ui.clock_mut().advance(Duration::from_secs(2));
    desk.frames();
    let screen = desk.ui.screen();
    let all: String = (0..screen.height())
        .flat_map(|y| (0..screen.width()).map(move |x| screen.get(x, y).unwrap().ch()))
        .collect();
    assert!(all.contains("second tab"), "{all}");

    desk.mouse(MouseKind::Press, 1, 8, 0);
    desk.mouse(MouseKind::Release, 1, 8, 0);
    assert_eq!(desk.app.titles, ["one", "three"]);
}

#[test]
fn the_wheel_over_a_strip_with_no_tabs_leaves_the_selection() {
    let mut desk = Desk::new(&[], 20, |_| {});
    desk.mouse(MouseKind::WheelDown, 0, 3, 0);
    assert_eq!(desk.selected(), 0);
    assert!(desk.app.said.is_empty(), "{:?}", desk.app.said);
}

#[test]
fn the_strip_is_the_theme_s_bar_and_idle_close_signs_are_unseen_on_it_or_can_be_read() {
    let mut desk = Desk::new(&["one", "two"], 20, |s| s.closable = true);
    for theme in [Theme::NIGHT, Theme::very_vague()] {
        desk.ui.set_theme(theme.clone());
        desk.frames();
        let cell = |x| desk.ui.screen().get(x, 0).unwrap();
        let strip = theme.get(ThemeRole::Bar);
        assert_eq!([1, 8, 18].map(|x| cell(x).bg), [theme.panel_bg, strip, strip]);
        let close = cell(12);
        assert_eq!((close.ch(), close.bg), ('×', strip));
        let seen = close.fg != strip;
        assert_eq!(seen, strip != theme.faint);
        assert!(!seen || close.fg.contrast(strip) > 2.0, "{:?}", close.fg);
    }
}

#[test]
fn a_tooltip_on_a_low_screen_keeps_the_frame_that_fits() {
    let mut desk = Desk::new(&["one"], 20, |s| s.tooltips = vec!["tip".to_owned()]);
    desk.ui.resize(20, 2);
    desk.frames();
    desk.mouse(MouseKind::Motion, 3, 1, 0);
    desk.ui.clock_mut().advance(Duration::from_secs(2));
    desk.frames();
    let screen = desk.ui.screen();
    let row: String = (0..20).map(|x| screen.get(x, 0).unwrap().ch()).collect();
    assert!(row.contains('╭') && row.contains('╮'), "{row}");
}

/// A strip that takes files onto its tabs, with a drag of one begun and the pointer on the
/// second tab.
fn carried_onto_a_tab() -> Desk {
    let mut desk = Desk::new(&["one", "two"], 40, |_| {});
    let strip = std::mem::replace(desk.ui.get_mut(desk.strip).unwrap(), TabStrip::new([""; 0]));
    *desk.ui.get_mut(desk.strip).unwrap() = strip.takes_on_tabs(
        |_: &Mine, _, tab| if tab == 1 { DropEffect::Copy } else { DropEffect::None },
        |app: &mut Mine, _, tab, _| app.titles.push(format!("took {tab}")),
    );
    desk.frames();
    let data =
        DragData { payload: Box::new("a file"), label: "a file".to_owned(), ..DragData::default() };
    desk.ui.begin_drag(desk.strip, data, Point::new(30, 2));
    desk.mouse(MouseKind::Motion, 0, 7, 0);
    desk
}

#[test]
fn a_drag_is_let_go_on_a_tab() {
    let mut desk = carried_onto_a_tab();
    desk.mouse(MouseKind::Release, 0, 7, 0);
    assert_eq!(desk.app.titles.last().unwrap(), "took 1");
}

#[test]
fn a_drag_resting_on_a_tab_shows_it() {
    let mut desk = carried_onto_a_tab();
    desk.ui.clock_mut().advance(Duration::from_millis(500));
    desk.frames();
    assert_eq!(desk.selected(), 0);
    desk.ui.clock_mut().advance(Duration::from_millis(200));
    desk.frames();
    assert_eq!(desk.selected(), 1);
    assert_eq!(desk.app.said, [TabsEvent::Selected(1)]);
}

#[test]
fn a_drag_that_leaves_a_tab_before_long_shows_nothing() {
    let mut desk = carried_onto_a_tab();
    desk.mouse(MouseKind::Motion, 0, 7, 2);
    desk.ui.clock_mut().advance(Duration::from_secs(2));
    desk.frames();
    assert_eq!(desk.selected(), 0);
}
