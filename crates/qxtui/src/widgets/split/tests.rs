use std::time::Duration;

use super::Split;
use crate::Rect;
use crate::anim::Clock;
use crate::core::{App, Id, Ui, WidgetId};
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::Label;

struct Mine;

impl App for Mine {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Desk {
    ui: Ui<Mine>,
    split: Id<Split>,
    first: WidgetId,
    second: WidgetId,
}

impl Desk {
    fn new(split: crate::core::Node<Split>, width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let split = ui.root(split);
        let (first, second) =
            Split::panes(&mut ui, split, Label::new("first"), Label::new("second"));
        let mut desk = Self { ui, split, first: first.into(), second: second.into() };
        // sized in the first frame, laid out so in the second
        desk.frames();
        desk
    }

    fn frames(&mut self) {
        for _ in 0..2 {
            self.ui.frame(&mut Mine, &mut Vec::new());
        }
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let event = MouseEvent {
            x,
            y,
            button: 0,
            kind,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        self.ui.dispatch_mouse(&mut Mine, &event);
        self.frames();
    }

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, x, y);
        self.mouse(MouseKind::Release, x, y);
    }

    fn drag(&mut self, from: i32, to: i32) {
        self.mouse(MouseKind::Press, from, 3);
        self.mouse(MouseKind::Motion, to, 3);
        self.mouse(MouseKind::Release, to, 3);
    }

    fn wait(&mut self, ms: u64) {
        self.ui.clock_mut().advance(Duration::from_millis(ms));
        self.frames();
    }

    fn first(&self) -> Rect {
        self.ui.rect(self.first)
    }

    fn second(&self) -> Rect {
        self.ui.rect(self.second)
    }

    fn ch(&self, x: i32, y: i32) -> char {
        self.ui.screen().get(x, y).unwrap().ch()
    }
}

#[test]
fn gives_the_first_pane_its_share_and_a_drag_moves_the_line() {
    let mut desk = Desk::new(Split::new(0.5), 41, 6);
    assert_eq!((desk.first().w, desk.second().x, desk.second().w), (20, 21, 20));
    assert_eq!(desk.ch(20, 3), '│');

    desk.mouse(MouseKind::Press, 20, 3);
    desk.mouse(MouseKind::Motion, 10, 3);
    desk.mouse(MouseKind::Release, 10, 3);
    assert_eq!((desk.first().w, desk.second().x), (10, 11));
    assert_eq!(desk.ch(10, 0), '│');
    assert_ne!(desk.ch(20, 3), '│');
}

#[test]
fn keeps_both_panes_their_minimum_and_a_double_click_resets() {
    let mut split = Split::new(0.5);
    (split.widget.min_first, split.widget.min_second) = (8, 12);
    let mut desk = Desk::new(split, 41, 6);
    Split::set_ratio(&mut desk.ui, desk.split, 0.0);
    desk.frames();
    assert_eq!(desk.first().w, 8);
    Split::set_ratio(&mut desk.ui, desk.split, 1.0);
    desk.frames();
    assert_eq!(desk.second().w, 12);

    // on the line, where it now is
    let line = desk.first().w;
    desk.click(line, 3);
    desk.click(line, 3);
    assert_eq!(desk.first().w, 20);
}

#[test]
fn a_stacked_split_puts_one_pane_above_the_other() {
    let mut split = Split::stacked(0.25);
    (split.widget.min_first, split.widget.min_second) = (1, 1);
    let desk = Desk::new(split, 20, 13);
    assert_eq!((desk.first().h, desk.second().y, desk.first().w), (3, 4, 20));
    assert_eq!(desk.ch(5, 3), '─');
}

/// A split of 41 columns with its line dragged to the tenth.
fn dragged() -> Desk {
    let mut desk = Desk::new(Split::new(0.5), 41, 6);
    desk.drag(20, 10);
    desk.wait(1000);
    desk
}

#[test]
fn only_two_clicks_close_together_reset() {
    let mut desk = dragged();
    desk.click(10, 3);
    assert_eq!(desk.first().w, 10, "one click");
    desk.wait(600);
    desk.click(10, 3);
    assert_eq!(desk.first().w, 10, "too far apart");
    desk.wait(100);
    desk.click(10, 3);
    assert_eq!(desk.first().w, 20);
}

#[test]
fn a_drag_and_a_click_after_it_do_not_reset() {
    let mut desk = dragged();
    desk.click(10, 3);
    desk.drag(10, 12);
    assert_eq!(desk.first().w, 12, "a drag after a click");
    desk.click(12, 3);
    assert_eq!(desk.first().w, 12, "a click after a drag");
}

#[test]
fn a_drag_that_comes_back_is_not_a_click() {
    let mut desk = dragged();
    desk.click(10, 3);
    desk.mouse(MouseKind::Press, 10, 3);
    desk.mouse(MouseKind::Motion, 14, 3);
    desk.mouse(MouseKind::Motion, 10, 3);
    desk.mouse(MouseKind::Release, 10, 3);
    assert_eq!(desk.first().w, 10);
}

#[test]
fn a_release_off_the_cell_taken_is_not_a_click() {
    let mut desk = dragged();
    desk.click(10, 3);
    desk.mouse(MouseKind::Press, 10, 3);
    desk.mouse(MouseKind::Release, 10, 4);
    assert_eq!(desk.first().w, 10);
}
