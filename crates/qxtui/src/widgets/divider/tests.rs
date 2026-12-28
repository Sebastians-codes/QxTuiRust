use std::time::Duration;

use super::{Divider, DividerEvent};
use crate::anim::Clock;
use crate::core::Styled;
use crate::core::{App, Id, Ui};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::{Container, Label};

#[derive(Default)]
struct Mine(Vec<i32>);

impl App for Mine {
    type Msg = i32;

    fn update(&mut self, _ui: &mut Ui<Self>, size: i32) {
        self.0.push(size);
    }
}

struct Desk {
    ui: Ui<Mine>,
    app: Mine,
}

impl Desk {
    fn frame(&mut self) {
        for _ in 0..2 {
            self.ui.frame(&mut self.app, &mut Vec::new());
        }
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.frame();
    }

    fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.mouse(MouseKind::Press, from.0, from.1);
        self.mouse(MouseKind::Motion, to.0, to.1);
        self.mouse(MouseKind::Release, to.0, to.1);
    }

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, x, y);
        self.mouse(MouseKind::Release, x, y);
    }
}

struct Three {
    desk: Desk,
    left: Id<Label>,
    near: Id<Divider>,
    far: Id<Divider>,
    right: Id<Label>,
}

/// left | editor | right, a divider on each side.
fn three() -> Three {
    let mut ui = Ui::new(60, 5);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::row());
    let left = ui.add(root, Label::new("L"));
    let mut near = Divider::new(10);
    (near.widget.min, near.widget.max) = (5, 20);
    let near = ui.add(root, near);
    ui.add(root, Label::new("editor").styled(|s| s.grow = 1.0));
    let mut far = Divider::after(Divider::new(8));
    far.widget.min = 5;
    let far = ui.add(root, far);
    let right = ui.add(root, Label::new("R"));
    ui.on(near, |DividerEvent::Resized(size)| Some(size));
    let mut desk = Desk { ui, app: Mine::default() };
    desk.frame();
    Three { desk, left, near, far, right }
}

#[test]
fn a_drag_sizes_the_pane_on_either_side_within_its_limits() {
    let mut t = three();
    let width = |t: &Three, id| t.desk.ui.rect(id).w;
    assert_eq!((width(&t, t.left), t.desk.ui.rect(t.near).x), (10, 10));
    t.desk.drag((10, 2), (14, 2));
    assert_eq!((t.desk.ui.get(t.near).unwrap().size(), width(&t, t.left)), (14, 14));
    assert_eq!(t.desk.app.0, [14]);

    t.desk.drag((14, 2), (40, 2));
    assert_eq!(width(&t, t.left), 20);

    let x = t.desk.ui.rect(t.far).x;
    t.desk.drag((x, 2), (x - 6, 2));
    assert_eq!(width(&t, t.right), 14);
    let x = t.desk.ui.rect(t.far).x;
    t.desk.drag((x, 2), (59, 2));
    assert_eq!(width(&t, t.right), 5);

    let x = t.desk.ui.rect(t.far).x;
    t.desk.click(x, 2);
    t.desk.click(x, 2);
    assert_eq!(width(&t, t.right), 8);
}

#[test]
fn two_drags_in_quick_succession_are_no_double_click() {
    let mut t = three();
    t.desk.drag((10, 2), (14, 2));
    t.desk.drag((14, 2), (16, 2));
    assert_eq!(t.desk.ui.rect(t.left).w, 16);
    // nor is a click after one
    t.desk.click(16, 2);
    assert_eq!(t.desk.ui.rect(t.left).w, 16);
}

#[test]
fn a_stacked_one_sizes_heights() {
    let mut ui = Ui::new(30, 20);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::column());
    ui.add(root, Label::new("editor").styled(|s| s.grow = 1.0));
    let line = ui.add(root, Divider::after(Divider::stacked(4)));
    let panel = ui.add(root, Label::new("panel"));
    let mut desk = Desk { ui, app: Mine::default() };
    desk.frame();
    assert_eq!((desk.ui.rect(panel).h, desk.ui.rect(line).y), (4, 15));
    let row: String = (0..30).map(|x| desk.ui.screen().get(x, 15).unwrap().ch()).collect();
    assert_eq!(row, "─".repeat(30));
    desk.drag((3, 15), (3, 10));
    assert_eq!(desk.ui.rect(panel).h, 9);
}

#[test]
fn the_arrows_move_a_focused_one_and_home_puts_it_back() {
    let mut t = three();
    t.desk.ui.get_mut(t.near).unwrap().focusable = true;
    t.desk.ui.focus(t.near);
    let press = |t: &mut Three, key| {
        // an unused key is left to the app's shortcuts, of which there are none here
        let before = t.desk.ui.rect(t.left).w;
        t.desk.ui.dispatch_key(&mut t.desk.app, &KeyEvent::of(key));
        t.desk.frame();
        let used = t.desk.ui.rect(t.left).w != before;
        (used, t.desk.ui.rect(t.left).w)
    };
    assert_eq!(press(&mut t, Key::Right), (true, 11));
    assert_eq!(press(&mut t, Key::Left), (true, 10));
    assert_eq!(press(&mut t, Key::Up), (false, 10));
    press(&mut t, Key::Right);
    assert_eq!(press(&mut t, Key::Home), (true, 10));
}

#[test]
fn a_size_set_on_the_pane_by_another_hand_stays_until_the_line_has_a_new_one() {
    let mut t = three();
    t.desk.ui.style_mut(t.left).unwrap().width = Some(12);
    t.desk.ui.request_layout();
    t.desk.frame();
    assert_eq!(t.desk.ui.rect(t.left).w, 12);
    Divider::set_size(&mut t.desk.ui, t.near, 99);
    t.desk.frame();
    assert_eq!(t.desk.ui.rect(t.left).w, 20);
}

#[test]
fn a_drag_past_a_limit_leaves_a_pane_sized_by_another_hand() {
    let mut t = three();
    t.desk.drag((10, 2), (30, 2));
    assert_eq!(t.desk.ui.rect(t.left).w, 20);
    t.desk.ui.style_mut(t.left).unwrap().width = Some(12);
    t.desk.ui.request_layout();
    t.desk.frame();
    let x = t.desk.ui.rect(t.near).x;
    t.desk.drag((x, 2), (x + 1, 2));
    assert_eq!(t.desk.ui.rect(t.left).w, 12);
}

#[test]
fn a_first_size_outside_the_limits_stays_until_another_is_asked_for() {
    let mut ui = Ui::new(30, 3);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::row());
    let pane = ui.add(root, Label::new("L"));
    let line = ui.add(root, Divider::new(2));
    let mut desk = Desk { ui, app: Mine::default() };
    desk.frame();
    assert_eq!((desk.ui.rect(pane).w, desk.ui.get(line).unwrap().size()), (2, 2));
    Divider::set_size(&mut desk.ui, line, 3);
    desk.frame();
    assert_eq!((desk.ui.rect(pane).w, desk.ui.get(line).unwrap().size()), (4, 4));
}

#[test]
fn a_width_set_on_the_pane_right_after_a_size_is_the_one_shown() {
    let mut t = three();
    Divider::set_size(&mut t.desk.ui, t.near, 15);
    t.desk.ui.style_mut(t.left).unwrap().width = Some(30);
    t.desk.ui.request_layout();
    t.desk.frame();
    assert_eq!(t.desk.ui.rect(t.left).w, 30);
}
