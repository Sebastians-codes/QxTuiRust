use std::time::Duration;

use super::Split;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::{App, Id, Place, Styled, Ui, View, Widget, WidgetId};
use crate::terminal::{MouseEvent, MouseKind};
use crate::testing::TerminalScreen;
use crate::widgets::{Container, Label};
use crate::{Color, Rect};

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

    /// A motion with no button held, which shows a release was lost.
    fn moved(&mut self, x: i32, y: i32) {
        let lost = MouseEvent {
            x,
            y,
            button: 3,
            kind: MouseKind::Motion,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        self.ui.dispatch_mouse(&mut Mine, &lost);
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

/// Paints a coloured ground, as a panel or a dialog does.
struct Ground;

impl Styled for Ground {}

impl Widget<Mine> for Ground {
    type Event = ();

    fn paint(&mut self, _: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::palette(20));
    }
}

/// A split on a coloured ground, its panes holding `first` and `second`.
fn grounded<M, P: Place<Mine, M>>(
    split: crate::core::Node<Split>,
    [first, second]: [P; 2],
) -> (Desk, WidgetId) {
    let mut ui = Ui::new(21, 9);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Ground);
    let split = ui.add(root, split.grow(1.0));
    let (first, second) = Split::panes(&mut ui, split, first, second);
    let mut desk = Desk { ui, split, first: first.into(), second: second.into() };
    desk.frames();
    (desk, root.into())
}

fn cells(desk: &Desk) -> Vec<(char, Color)> {
    let screen = desk.ui.screen();
    (0..9)
        .flat_map(|y| (0..21).map(move |x| (x, y)))
        .map(|(x, y)| screen.get(x, y).map(|c| (c.ch(), c.bg)).unwrap())
        .collect()
}

fn assert_as_painted_afresh(desk: &mut Desk, when: &str) {
    let shown = cells(desk);
    desk.ui.invalidate_all();
    desk.frames();
    assert_eq!(shown, cells(desk), "{when}");
}

#[test]
fn the_place_the_line_left_gets_the_ground_back() {
    for stacked in [false, true] {
        {
            let split = if stacked { Split::stacked(0.5) } else { Split::new(0.5) };
            let empty = [Container::column(), Container::column()];
            let (mut desk, _) = grounded(split, empty);
            assert_as_painted_afresh(&mut desk, "before the first drag");
            let line = if stacked { desk.first().bottom() } else { desk.first().right() };
            let point = |at| if stacked { (10, at) } else { (at, 4) };
            let (x, y) = point(line);
            desk.mouse(MouseKind::Press, x, y);
            for to in [line - 2, line + 3, line - 1] {
                let (x, y) = point(to);
                desk.mouse(MouseKind::Motion, x, y);
                assert_as_painted_afresh(&mut desk, "dragging");
            }
            let (x, y) = point(line + 2);
            desk.mouse(MouseKind::Motion, x, y);
            desk.mouse(MouseKind::Release, x, y);
            assert_as_painted_afresh(&mut desk, "released");
        }
    }
}

#[test]
fn a_moved_line_leaves_nothing_behind_on_a_ground_that_paints_nothing() {
    for stacked in [false, true] {
        let mut ui = Ui::new(21, 9);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::column());
        let split = if stacked { Split::stacked(0.5) } else { Split::new(0.5) };
        let split = ui.add(root, split.grow(1.0));
        let (first, second) =
            Split::panes(&mut ui, split, Container::column(), Container::column());
        let mut desk = Desk { ui, split, first: first.into(), second: second.into() };
        desk.frames();
        for ratio in [0.8, 0.2, 0.6] {
            Split::set_ratio(&mut desk.ui, split, ratio);
            desk.frames();
            let line = cells(&desk).iter().filter(|(c, _)| matches!(c, '│' | '─')).count();
            assert_eq!(line, if stacked { 21 } else { 9 }, "stacked {stacked} at {ratio}");
        }
    }
}

#[test]
fn a_line_the_app_moves_is_painted_where_it_went() {
    for stacked in [false, true] {
        let split = if stacked { Split::stacked(0.5) } else { Split::new(0.5) };
        let (mut desk, _) = grounded(split, [Container::column(), Container::column()]);
        Split::set_ratio(&mut desk.ui, desk.split, 0.2);
        desk.frames();
        assert_as_painted_afresh(&mut desk, "moved by the app");
    }
}

#[test]
fn the_panes_stay_when_the_ground_around_is_painted_again() {
    let (mut desk, root) = grounded(Split::new(0.5), ["first", "second"].map(Label::new));
    let shown = cells(&desk);
    desk.ui.invalidate(root);
    desk.frames();
    assert_eq!(shown, cells(&desk));
}

#[test]
fn a_lost_release_is_no_click() {
    let mut desk = dragged();
    let at = desk.first().right();
    let ratio = desk.ui.get(desk.split).unwrap().ratio();
    desk.click(at, 3);
    desk.mouse(MouseKind::Press, at, 3);
    desk.moved(at, 3);
    assert_eq!(desk.ui.get(desk.split).unwrap().ratio(), ratio);
    // and the click before it is half of no double click
    desk.click(at, 3);
    assert_eq!(desk.ui.get(desk.split).unwrap().ratio(), ratio);
}

#[test]
fn no_line_is_drawn_where_the_first_pane_is_folded_away() {
    let mut desk = held(41);
    let first = desk.first;
    desk.ui.set_collapsed(first, true);
    desk.frames();
    assert!((0..41).all(|x| desk.ch(x, 3) != '│'));
    desk.ui.set_collapsed(first, false);
    desk.frames();
    let line = desk.first().right();
    assert_eq!(desk.ch(line, 3), '│');
}

#[test]
fn a_pane_shown_again_after_both_were_hidden_has_its_line_beside_it() {
    // what the terminal shows after these panes were folded or opened, a frame after each
    let shows = |steps: &[(bool, bool)]| {
        let mut desk = Desk::new(Split::new(0.5), 21, 4);
        let mut screen = TerminalScreen::new(21, 4);
        desk.ui.resize(21, 4);
        for step in std::iter::once(None).chain(steps.iter().map(Some)) {
            if let Some(&(first, collapsed)) = step {
                let pane = if first { desk.first } else { desk.second };
                desk.ui.set_collapsed(pane, collapsed);
            }
            for _ in 0..2 {
                let mut out = Vec::new();
                desk.ui.frame(&mut Mine, &mut out);
                screen.feed(&out);
            }
        }
        (0..21).map(|x| screen.get(x, 1).ch).collect::<String>()
    };
    let (hide_first, hide_second, show_first) = ((true, true), (false, true), (true, false));
    let never_hid_the_first = shows(&[hide_second]);
    assert_eq!(shows(&[hide_first, hide_second, show_first]), never_hid_the_first);
    assert_eq!(shows(&[hide_second, hide_first, show_first]), never_hid_the_first);
}

/// A desk whose second pane is held at `usual` cells.
fn held(width: i32) -> Desk {
    let mut desk = Desk::new(Split::new(0.5), width, 6);
    let split = desk.split;
    Split::hold_second(&mut desk.ui, split, 30, None);
    desk.frames();
    desk
}

fn resize(desk: &mut Desk, width: i32) {
    desk.ui.resize(width, 6);
    desk.frames();
}

#[test]
fn a_held_second_pane_keeps_its_cells_as_the_space_changes() {
    let mut desk = held(41);
    assert_eq!(desk.second().w, 20, "half of a small space");
    resize(&mut desk, 101);
    assert_eq!(desk.second().w, 30, "no more than usual in a large one");
    let line = desk.first().right();
    desk.drag(line, line - 10);
    assert_eq!(desk.second().w, 40);
    assert_eq!(desk.ui.get(desk.split).unwrap().held(), Some(40));
    resize(&mut desk, 141);
    assert_eq!(desk.second().w, 40);
    let line = desk.first().right();
    desk.click(line, 1);
    desk.click(line, 1);
    assert_eq!(desk.second().w, 30);
    assert_eq!(desk.ui.get(desk.split).unwrap().held(), None);
}

#[test]
fn the_first_pane_takes_all_where_the_held_one_is_collapsed_or_has_no_room() {
    let mut desk = held(41);
    let second = desk.second;
    desk.ui.set_collapsed(second, true);
    desk.frames();
    assert_eq!(desk.first().w, 41);
    desk.ui.set_collapsed(second, false);
    desk.frames();
    assert_eq!(desk.second().w, 20);
    resize(&mut desk, 8);
    assert_eq!((desk.first().w, desk.second().w), (8, 0));
    assert!((0..6).all(|y| desk.ch(7, y) != '│'), "no line without two panes");
    resize(&mut desk, 41);
    assert_eq!(desk.second().w, 20);
}

#[test]
fn a_held_pane_comes_and_goes_and_its_room_changes_in_one_frame() {
    let mut desk = held(41);
    let (first, second) = (desk.first, desk.second);
    // what is folded away, the width, and the panes' widths in the very next frame
    for (folded, width, panes) in [
        ([false, true], 41, [41, 0]),
        ([false, false], 41, [20, 20]),
        ([false, false], 101, [70, 30]),
        ([true, false], 101, [0, 101]),
        ([false, true], 61, [61, 0]),
        ([false, false], 81, [50, 30]),
        ([false, false], 8, [8, 0]),
    ] {
        desk.ui.set_collapsed(first, folded[0]);
        desk.ui.set_collapsed(second, folded[1]);
        desk.ui.resize(width, 6);
        desk.ui.frame(&mut Mine, &mut Vec::new());
        assert_eq!([desk.first().w, desk.second().w], panes, "{folded:?} in {width}");
        let line = (panes[0] > 0 && panes[1] > 0).then_some(panes[0]);
        assert_eq!((0..width).find(|&x| desk.ch(x, 3) == '│'), line, "{folded:?} in {width}");
    }
}

#[test]
fn splits_in_one_another_are_sized_in_the_first_frame() {
    let mut ui: Ui<Mine> = Ui::new(100, 6);
    let outer = ui.root(Split::new(0.5));
    let (inner, side) = Split::panes(&mut ui, outer, Split::new(0.5), Label::new("side"));
    let (left, right) = Split::panes(&mut ui, inner, Label::new("left"), Label::new("right"));
    Split::hold_second(&mut ui, outer, 19, None);
    Split::hold_second(&mut ui, inner, 30, None);
    ui.frame(&mut Mine, &mut Vec::new());
    let widths = |ui: &Ui<Mine>| [ui.rect(left).w, ui.rect(right).w, ui.rect(side).w];
    assert_eq!(widths(&ui), [49, 30, 19]);
    ui.set_collapsed(side, true);
    ui.frame(&mut Mine, &mut Vec::new());
    assert_eq!(widths(&ui), [69, 30, 0]);
}

/// A window this far from the screen's left and right edge.
struct Window(i32);

impl Widget<Mine> for Window {
    type Event = ();

    fn overlay_box(&self, _: &View<'_, Mine>, screen: Rect) -> Option<Rect> {
        Some(Rect::new(self.0, 1, screen.w - 2 * self.0, screen.h - 2))
    }

    fn body_rect(&self, view: &View<'_, Mine>, screen: Rect) -> Option<Rect> {
        self.overlay_box(view, screen)
    }

    fn paint(&mut self, _: &View<'_, Mine>, _: &mut Canvas<'_>) {}
}

#[test]
fn a_held_pane_in_a_window_is_sized_in_the_frame_its_room_changes() {
    let mut ui: Ui<Mine> = Ui::new(100, 8);
    ui.root(Label::new("page"));
    ui.frame(&mut Mine, &mut Vec::new());
    let window = ui.open(Window(5));
    let outer = ui.add(window, Split::new(0.5));
    let (inner, side) = Split::panes(&mut ui, outer, Split::new(0.5), Label::new("side"));
    let (left, right) = Split::panes(&mut ui, inner, Label::new("left"), Label::new("right"));
    Split::hold_second(&mut ui, outer, 19, None);
    Split::hold_second(&mut ui, inner, 20, None);
    let shown = |ui: &mut Ui<Mine>, widths: [i32; 3], what: &str| {
        // the next frame, and it stays so
        for _ in 0..2 {
            ui.frame(&mut Mine, &mut Vec::new());
            let of = [left, right, side].map(|pane| ui.rect(pane).w);
            assert_eq!(of, widths, "{what}");
        }
    };
    shown(&mut ui, [49, 20, 19], "opened");
    ui.resize(140, 8);
    shown(&mut ui, [89, 20, 19], "the screen wider");
    ui.set_collapsed(side, true);
    shown(&mut ui, [109, 20, 0], "one folded away");
    ui.set_collapsed(side, false);
    shown(&mut ui, [89, 20, 19], "shown again");
    // the window alone is another, the page is not laid out for it
    ui.get_mut(window).unwrap().0 = 15;
    shown(&mut ui, [69, 20, 19], "the window narrower");
}

#[test]
fn a_split_turns_and_each_way_keeps_what_it_is_told() {
    let mut desk = held(41);
    let split = desk.split;
    let widget = desk.ui.get_mut(split).unwrap();
    (widget.min_first, widget.min_second) = (1, 1);
    Split::set_stacked(&mut desk.ui, split, true);
    Split::hold_second(&mut desk.ui, split, 2, None);
    desk.frames();
    assert_eq!((desk.first().w, desk.second().w), (41, 41));
    assert_eq!(desk.second().h, 2);
    assert_eq!(desk.ch(5, desk.first().bottom()), '─');
    assert!((0..6).all(|y| desk.ch(20, y) != '│'), "the line beside is gone");
}
