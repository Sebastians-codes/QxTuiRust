use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::{Cx, Styled, View, Widget};
use crate::widgets::Container;

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Default)]
struct Pointing {
    log: Log,
    keeps: bool,
    zooms: bool,
}

impl App for Pointing {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

    fn mouse_preview(&mut self, _ui: &mut Ui<Self>, _event: &MouseEvent) -> bool {
        self.keeps
    }

    fn on_ctrl_wheel(&mut self, _ui: &mut Ui<Self>, turn: i32) -> bool {
        self.log.borrow_mut().push(format!("zoom {turn}"));
        self.zooms
    }
}

/// Writes down what the mouse does to it under its name.
struct Pad {
    name: char,
    log: Log,
    flags: Flags,
    takes: bool,
}

impl Styled for Pad {}

impl Widget<Pointing> for Pad {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Pointing>, _canvas: &mut Canvas<'_>) {}

    fn flags(&self) -> Flags {
        self.flags
    }

    fn mouse(&mut self, _cx: &mut Cx<'_, Pointing, ()>, event: &MouseEvent) -> bool {
        let line = format!("{:?}{} {}", event.kind, event.button, self.name);
        self.log.borrow_mut().push(line);
        self.takes
    }

    fn click(&mut self, _cx: &mut Cx<'_, Pointing, ()>, at: Point) {
        self.log.borrow_mut().push(format!("click {} {},{}", self.name, at.x, at.y));
    }

    fn double_click(&mut self, _cx: &mut Cx<'_, Pointing, ()>, _at: Point) {
        self.log.borrow_mut().push(format!("double {}", self.name));
    }

    /// Each row is a thing of its own.
    fn click_element(&self, _cx: &View<'_, Pointing>, at: Point) -> u64 {
        at.y as u64
    }

    /// Nothing is there in the last column of `h`.
    fn hit_test(&self, cx: &View<'_, Pointing>, x: i32, _y: i32) -> bool {
        self.name != 'h' || x != cx.rect().right() - 1
    }

    fn pointer_left(&mut self, _cx: &mut Cx<'_, Pointing, ()>, _to: WidgetId) {
        self.log.borrow_mut().push(format!("left {}", self.name));
    }
}

const GRAB: Flags = Flags {
    focusable: false,
    clickable: true,
    captures_mouse: true,
    takes_right_button: false,
    rests: false,
    keeps_size: false,
    paints_by_children: false,
    fits_children: false,
    as_painted: false,
};

struct Rig {
    app: Pointing,
    ui: Ui<Pointing>,
    now: Duration,
}

impl Rig {
    /// `a` on the left ten columns, `b` on the right ten, four rows.
    fn two(flags: Flags) -> (Self, Id<Pad>, Id<Pad>) {
        let app = Pointing::default();
        let mut ui = Ui::new(20, 4);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::row());
        let pad = |ui: &mut Ui<Pointing>, name| {
            let pad = Pad { name, log: app.log.clone(), flags, takes: false };
            let id = ui.add(root, pad);
            ui.style_mut(id).unwrap().grow = 1.0;
            id
        };
        let (a, b) = (pad(&mut ui, 'a'), pad(&mut ui, 'b'));
        let mut rig = Self { app, ui, now: Duration::ZERO };
        rig.frame();
        (rig, a, b)
    }

    fn frame(&mut self) {
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    fn send(&mut self, kind: MouseKind, button: i32, x: i32, y: i32, ctrl: bool) -> Vec<String> {
        let event =
            MouseEvent { x, y, button, kind, px: -1, py: -1, shift: false, ctrl, alt: false };
        self.ui.dispatch_mouse(&mut self.app, &event);
        std::mem::take(&mut self.app.log.borrow_mut())
    }

    fn press(&mut self, button: i32, x: i32, y: i32) -> Vec<String> {
        self.send(MouseKind::Press, button, x, y, false)
    }

    fn release(&mut self, button: i32, x: i32, y: i32) -> Vec<String> {
        self.send(MouseKind::Release, button, x, y, false)
    }

    fn motion(&mut self, button: i32, x: i32, y: i32) -> Vec<String> {
        self.send(MouseKind::Motion, button, x, y, false)
    }

    fn wait(&mut self, ms: u64) {
        self.now += Duration::from_millis(ms);
        self.ui.set_clock(Clock::Virtual(self.now));
    }

    fn pressed(&self) -> Option<WidgetId> {
        self.ui.store.pressed
    }
}

#[test]
fn a_release_on_the_pressed_widget_is_a_click_at_its_own_cells() {
    let (mut rig, _, b) = Rig::two(GRAB);
    assert_eq!(rig.press(0, 13, 2), ["Press0 b"]);
    assert_eq!(rig.pressed(), Some(b.into()));
    assert_eq!(rig.release(0, 13, 2), ["Release0 b", "click b 3,2"]);
    assert_eq!(rig.pressed(), None);
}

#[test]
fn a_widget_that_is_not_clickable_hears_the_events_and_no_click() {
    let (mut rig, _, _) = Rig::two(Flags::default());
    assert_eq!(rig.press(0, 1, 1), ["Press0 a"]);
    assert_eq!(rig.release(0, 1, 1), ["Release0 a"]);
}

#[test]
fn the_holder_of_the_mouse_gets_the_drag_and_the_release_wherever_they_are() {
    let (mut rig, a, _) = Rig::two(GRAB);
    rig.press(0, 2, 1);
    assert_eq!(rig.motion(0, 14, 1), ["Motion0 a"]);
    assert_eq!(rig.pressed(), Some(a.into()));
    assert_eq!(rig.release(0, 14, 1), ["Release0 a", "click a 14,1"]);
}

#[test]
fn a_press_after_a_lost_release_goes_under_the_pointer() {
    let (mut rig, _, _) = Rig::two(GRAB);
    rig.press(0, 2, 1);
    // the old holder is told the button is up, with the button it was pressed with
    assert_eq!(rig.press(0, 14, 1), ["Release0 a", "Press0 b"]);
    assert_eq!(rig.release(0, 14, 1), ["Release0 b", "click b 4,1"]);
}

#[test]
fn a_motion_with_no_button_drops_the_hold() {
    let (mut rig, _, _) = Rig::two(GRAB);
    rig.press(0, 2, 1);
    assert_eq!(rig.motion(3, 14, 1), ["Release0 a", "Motion3 b"]);
    assert_eq!(rig.pressed(), None);
}

#[test]
fn a_side_button_reaches_the_widget_and_leaves_a_held_press_alone() {
    let (mut rig, a, _) = Rig::two(GRAB);
    assert_eq!(rig.press(8, 14, 1), ["Press8 b"]);
    assert_eq!(rig.pressed(), None);
    assert_eq!(rig.release(8, 14, 1), ["Release8 b"]);
    rig.press(0, 2, 1);
    rig.press(9, 2, 1);
    rig.release(9, 2, 1);
    assert_eq!(rig.pressed(), Some(a.into()));
    assert_eq!(rig.release(0, 2, 1), ["Release0 a", "click a 2,1"]);
}

#[test]
fn a_widget_that_takes_the_right_button_gets_the_whole_gesture() {
    let flags = Flags { takes_right_button: true, ..GRAB };
    let (mut rig, _, _) = Rig::two(flags);
    assert_eq!(rig.press(2, 4, 2), ["Press2 a"]);
    assert_eq!(rig.motion(2, 39, 29), ["Motion2 a"]);
    assert_eq!(rig.release(2, 39, 29), ["Release2 a"]);
}

#[test]
fn the_right_button_is_otherwise_no_event_of_the_widgets() {
    let (mut rig, _, _) = Rig::two(GRAB);
    assert!(rig.press(2, 4, 2).is_empty());
    assert!(rig.motion(2, 5, 2).is_empty());
    assert!(rig.release(2, 4, 2).is_empty());
    assert_eq!(rig.pressed(), None);
}

#[test]
fn two_clicks_on_one_thing_soon_enough_are_a_double_click() {
    let (mut rig, _, _) = Rig::two(GRAB);
    let click = |rig: &mut Rig, x, y| {
        rig.press(0, x, y);
        rig.release(0, x, y).iter().any(|line| line.starts_with("double"))
    };
    assert!(!click(&mut rig, 1, 1));
    rig.wait(450);
    assert!(click(&mut rig, 2, 1));
    // a third starts a new pair
    assert!(!click(&mut rig, 2, 1));
    rig.wait(451);
    assert!(!click(&mut rig, 2, 1));
    // another row, then another widget
    assert!(!click(&mut rig, 2, 2));
    assert!(!click(&mut rig, 12, 2));
    rig.ui.set_double_click_window(Duration::from_millis(10));
    rig.wait(11);
    assert!(!click(&mut rig, 12, 2));
}

#[test]
fn the_pointer_hovers_one_widget_and_tells_the_one_it_left() {
    let (mut rig, a, b) = Rig::two(Flags::default());
    assert_eq!(rig.motion(3, 1, 1), ["Motion3 a"]);
    assert_eq!(rig.ui.store.hovered, Some(a.into()));
    rig.frame();
    let painted = [a, b].map(|id| rig.ui.paint_count(id));
    assert_eq!(rig.motion(3, 2, 1), ["Motion3 a"]);
    rig.frame();
    assert_eq!([a, b].map(|id| rig.ui.paint_count(id)), painted);
    assert_eq!(rig.motion(3, 12, 1), ["left a", "Motion3 b"]);
    rig.frame();
    assert_eq!([a, b].map(|id| rig.ui.paint_count(id)), painted.map(|n| n + 1));
    assert_eq!(rig.ui.pointer(), Some(Point::new(12, 1)));
}

#[test]
fn a_press_focuses_and_a_disabled_widget_swallows_it() {
    let flags = Flags { focusable: true, ..GRAB };
    let (mut rig, a, b) = Rig::two(flags);
    rig.press(0, 1, 1);
    rig.release(0, 1, 1);
    assert_eq!(rig.ui.focused(), Some(a.into()));
    rig.ui.set_enabled(b, false);
    assert!(rig.press(0, 12, 1).is_empty());
    assert!(rig.release(0, 12, 1).is_empty());
}

#[test]
fn a_wheel_nobody_under_the_pointer_wants_goes_around_it() {
    let (mut rig, a, _) = Rig::two(Flags::default());
    let log = rig.app.log.clone();
    let inner = Pad { name: 'i', log, flags: Flags::default(), takes: false };
    let inner = rig.ui.add(a, inner);
    rig.ui.style_mut(inner).unwrap().grow = 1.0;
    rig.frame();
    let wheel = |rig: &mut Rig| rig.send(MouseKind::WheelDown, 0, 1, 1, false);
    assert_eq!(wheel(&mut rig), ["WheelDown0 i", "WheelDown0 a"]);
    rig.ui.get_mut(inner).unwrap().takes = true;
    assert_eq!(wheel(&mut rig), ["WheelDown0 i"]);
    // any other event is the topmost widget's only
    rig.ui.get_mut(inner).unwrap().takes = false;
    assert_eq!(rig.press(0, 1, 1), ["Press0 i"]);
}

#[test]
fn a_cell_the_widget_does_not_claim_is_the_one_below_it() {
    let (mut rig, a, _) = Rig::two(Flags::default());
    let log = rig.app.log.clone();
    let inner = Pad { name: 'h', log, flags: Flags::default(), takes: false };
    let inner = rig.ui.add(a, inner);
    rig.ui.style_mut(inner).unwrap().grow = 1.0;
    rig.frame();
    let right = rig.ui.rect(inner).right() - 1;
    assert_eq!(rig.press(0, right, 1), ["Press0 a"]);
    assert_eq!(rig.press(0, right - 1, 1), ["Press0 h"]);
}

#[test]
fn ctrl_and_the_wheel_is_the_apps_and_stays_so_through_the_flick() {
    let (mut rig, _, _) = Rig::two(Flags::default());
    let up = |rig: &mut Rig, ctrl| rig.send(MouseKind::WheelUp, 0, 1, 1, ctrl);
    // an app with no use for it leaves it to scroll
    assert_eq!(up(&mut rig, true), ["zoom 1", "WheelUp0 a"]);
    assert_eq!(up(&mut rig, false), ["WheelUp0 a"]);
    rig.app.zooms = true;
    assert_eq!(up(&mut rig, true), ["zoom 1"]);
    rig.wait(399);
    assert_eq!(up(&mut rig, false), ["zoom 1"]);
    rig.wait(400);
    assert_eq!(up(&mut rig, false), ["WheelUp0 a"]);
}

#[test]
fn the_app_may_keep_an_event_and_a_widget_that_left_holds_nothing() {
    let (mut rig, a, _) = Rig::two(GRAB);
    rig.app.keeps = true;
    assert!(rig.press(0, 1, 1).is_empty());
    rig.app.keeps = false;
    rig.press(0, 1, 1);
    rig.ui.remove(a);
    assert_eq!((rig.pressed(), rig.ui.store.hovered), (None, None));
}

/// Sends one right drag from the first cell to the second.
fn drag(rig: &mut Rig, from: (i32, i32), to: (i32, i32)) {
    rig.press(2, from.0, from.1);
    rig.motion(2, to.0, to.1);
    rig.release(2, to.0, to.1);
    rig.frame();
}

#[test]
fn a_right_drag_moves_the_edge_nearest_the_grab() {
    let (mut rig, a, b) = Rig::two(Flags::default());
    rig.ui.set_resizable(a, Resizable::Both);
    // nothing until it may
    drag(&mut rig, (14, 1), (12, 1));
    assert_eq!(rig.ui.rect(b).w, 10);
    // right of the middle: to the left is narrower, and the growing neighbour takes the rest
    drag(&mut rig, (8, 1), (4, 1));
    assert_eq!((rig.ui.rect(a).w, rig.ui.rect(b).x, rig.ui.rect(b).w), (6, 6, 14));
    // left of the middle: to the left is wider
    drag(&mut rig, (1, 1), (0, 1));
    assert_eq!(rig.ui.rect(a).w, 7);
}

#[test]
fn an_axis_that_may_not_be_resized_keeps_stretching() {
    let (mut rig, a, _) = Rig::two(Flags::default());
    rig.ui.set_resizable(a, Resizable::Width);
    drag(&mut rig, (8, 3), (6, 0));
    assert_eq!((rig.ui.rect(a).w, rig.ui.rect(a).h), (8, 4));
    assert_eq!(rig.ui.style(a).unwrap().height, None);
}

#[test]
fn what_may_be_resized_is_read_as_it_is_at_the_release() {
    let (mut rig, a, _) = Rig::two(Flags::default());
    rig.ui.set_resizable(a, Resizable::Both);
    rig.press(2, 8, 1);
    rig.motion(2, 6, 1);
    rig.frame();
    assert_eq!(rig.ui.rect(a).w, 8);
    rig.ui.set_resizable(a, Resizable::Height);
    rig.release(2, 6, 1);
    rig.frame();
    assert_eq!(rig.ui.style(a).unwrap().width, None);
}

#[test]
fn the_resize_is_the_nearest_resizable_widgets_and_a_fixed_neighbour_gives_way() {
    let (mut rig, a, b) = Rig::two(Flags::default());
    let style = rig.ui.style_mut(b).unwrap();
    (style.grow, style.width) = (0.0, Some(10));
    let log = rig.app.log.clone();
    let inner = Pad { name: 'i', log, flags: Flags::default(), takes: false };
    let inner = rig.ui.add(a, inner);
    rig.ui.style_mut(inner).unwrap().grow = 1.0;
    rig.ui.style_mut(a).unwrap().grow = 0.0;
    rig.ui.style_mut(a).unwrap().width = Some(10);
    rig.frame();
    rig.ui.set_resizable(a, Resizable::Width);
    drag(&mut rig, (8, 1), (11, 1));
    assert_eq!((rig.ui.rect(a).w, rig.ui.rect(b).w), (13, 7));
}

#[test]
fn a_resize_depends_on_where_the_pointer_is_not_on_how_it_got_there() {
    let sizes = |path: &[i32], frames: bool| {
        let (mut rig, a, b) = Rig::two(Flags::default());
        for (id, width) in [(a, 10), (b, 10)] {
            let style = rig.ui.style_mut(id).unwrap();
            (style.grow, style.width) = (0.0, Some(width));
        }
        rig.frame();
        rig.ui.set_resizable(a, Resizable::Width);
        rig.press(2, 8, 1);
        for &x in path {
            rig.motion(2, x, 1);
            if frames {
                rig.frame();
            }
        }
        rig.release(2, path[path.len() - 1], 1);
        rig.frame();
        (rig.ui.rect(a).w, rig.ui.rect(b).w)
    };
    let steps = [9, 10, 11, 12, 13];
    assert_eq!(sizes(&[13], false), (15, 5));
    assert_eq!(sizes(&steps, false), (15, 5));
    assert_eq!(sizes(&steps, true), (15, 5));
    // the neighbour crushed to a column gets its size again on the way back
    assert_eq!(sizes(&[19, 25, 8], false), (10, 10));
    assert_eq!(sizes(&[19, 25, 11], true), (13, 7));
}

#[test]
fn a_resize_cut_off_by_a_lost_release_ends_where_it_stands() {
    let (mut rig, a, _) = Rig::two(Flags::default());
    rig.ui.set_resizable(a, Resizable::Width);
    rig.press(2, 8, 1);
    rig.motion(2, 6, 1);
    // a motion with no button: the release is lost
    rig.motion(3, 2, 1);
    rig.frame();
    assert_eq!(rig.ui.rect(a).w, 8);
}

#[test]
fn a_widget_taken_out_under_the_pointer_comes_back_neither_hovered_nor_pressed() {
    let (mut rig, a, _) = Rig::two(GRAB);
    rig.press(0, 2, 1);
    rig.motion(0, 3, 1);
    assert_eq!((rig.ui.store.hovered, rig.pressed()), (Some(a.raw()), Some(a.raw())));

    let root = rig.ui.parent(a).unwrap();
    rig.ui.detach(a);
    rig.ui.attach(root, a);
    rig.frame();

    assert_eq!((rig.ui.store.hovered, rig.pressed()), (None, None));
}

/// Lets its child show in its first five columns only.
struct Window;

impl Styled for Window {}

impl Widget<Pointing> for Window {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Pointing>, _canvas: &mut Canvas<'_>) {}

    fn child_clip(&self, rect: Rect) -> Option<Rect> {
        Some(Rect::new(rect.x, rect.y, 5, rect.h))
    }
}

#[test]
fn what_an_ancestor_clips_away_cannot_be_hit() {
    let app = Pointing::default();
    let mut ui = Ui::new(20, 4);
    let root = ui.root(Window);
    // a grandchild: the clip is not its parent's
    let middle = ui.add(root, Container::row());
    ui.style_mut(middle).unwrap().grow = 1.0;
    let pad = Pad { name: 'a', log: app.log.clone(), flags: GRAB, takes: false };
    let a = ui.add(middle, pad);
    ui.style_mut(a).unwrap().grow = 1.0;
    let mut rig = Rig { app, ui, now: Duration::ZERO };
    rig.frame();
    assert_eq!(rig.ui.widget_at(&rig.app, 4, 1), Some(a.into()));
    assert_ne!(rig.ui.widget_at(&rig.app, 5, 1), Some(a.into()));
    assert!(rig.press(0, 5, 1).is_empty());
    assert_eq!(rig.press(0, 4, 1), ["Press0 a"]);
}

#[test]
fn widget_at_answers_what_is_on_screen_whoever_holds_the_mouse() {
    let (mut rig, a, b) = Rig::two(GRAB);
    rig.press(0, 2, 1);
    assert_eq!(rig.ui.widget_at(&rig.app, 14, 1), Some(b.into()));
    assert_eq!(rig.motion(0, 14, 1), ["Motion0 a"]);
    assert_eq!(rig.pressed(), Some(a.into()));
}
