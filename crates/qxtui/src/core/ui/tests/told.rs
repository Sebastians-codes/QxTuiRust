//! What the terminal says of itself: pixel mouse reports and the shortcuts its name is
//! trusted with.

use std::time::Duration;

use super::*;
use crate::anim::Clock;
use crate::geom::Size;
use crate::terminal::{HeadlessHandle, HeadlessTerminal, MouseEvent, MouseKind};
use crate::widgets::{TreeItem, TreeView};

const ASK: &str = "\x1b[?1016$p";
const PIXELS: &str = "\x1b[?1016h";
const CELLS: &str = "\x1b[?1016l";
/// 1600 by 800 pixels over 80 by 40 cells: cells of 20 by 20.
const WINDOW: &str = "\x1b[4;800;1600t";

#[derive(Default)]
struct Seen {
    mouse: Vec<MouseEvent>,
    /// Keeps the events from the widgets.
    keep: bool,
}

impl App for Seen {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

    fn mouse_preview(&mut self, _ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        self.mouse.push(*event);
        self.keep
    }
}

struct Rig {
    ui: Ui<Seen>,
    app: Seen,
    term: HeadlessHandle,
    out: Vec<u8>,
}

impl Rig {
    fn new(ui: Ui<Seen>) -> Self {
        let mut ui = ui;
        let terminal = HeadlessTerminal::new(ui.size()).unwrap();
        let term = terminal.handle();
        ui.connect(terminal).unwrap();
        let mut rig =
            Self { ui, app: Seen { keep: false, ..Seen::default() }, term, out: Vec::new() };
        rig.turn();
        rig
    }

    fn plain() -> Self {
        let mut ui = Ui::new(80, 40);
        ui.root(Container::column());
        Self::new(ui)
    }

    fn turn(&mut self) {
        self.ui.turn(&mut self.app);
        self.ui.host.as_mut().unwrap().presenter.drain(Duration::from_secs(5));
        self.out.extend(self.term.take_output());
    }

    fn feed(&mut self, input: &str) {
        self.term.input(input.as_bytes());
        self.turn();
    }

    /// How often `what` was written since the last [`Rig::forget`].
    fn wrote(&mut self, what: &str) -> usize {
        self.turn();
        String::from_utf8_lossy(&self.out).matches(what).count()
    }

    fn forget(&mut self) {
        self.turn();
        self.out.clear();
    }

    /// A left press reported at 1-based `x`, `y`, in whatever unit the terminal uses:
    /// `(x, y, px, py)` of the event, `None` where the report was dropped.
    fn press(&mut self, x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
        self.app.mouse.clear();
        self.feed(&format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m"));
        let press = self.app.mouse.iter().find(|e| e.kind == MouseKind::Press);
        press.map(|e| (e.x, e.y, e.px, e.py))
    }

    /// A rig whose terminal has confirmed pixels, with cells of 20 by 20.
    fn in_pixels() -> Self {
        let mut rig = Self::plain();
        rig.feed(WINDOW);
        rig.feed("\x1b[?1016;2$y");
        rig.feed("\x1b[?1016;1$y");
        assert_eq!(rig.press(206, 106), Some((10, 5, 205, 105)));
        rig.forget();
        rig
    }
}

#[test]
fn a_size_reply_does_not_switch_to_pixels_it_asks_first() {
    for reply in [WINDOW, "\x1b[6;20;10t"] {
        let mut rig = Rig::plain();
        rig.feed(reply);
        assert_eq!(rig.wrote(ASK), 1);
        assert_eq!(rig.wrote(PIXELS), 0);
        // neither divided by the cell size nor with a pixel position
        assert_eq!(rig.press(54, 37), Some((53, 36, -1, -1)));
    }
}

#[test]
fn a_terminal_that_confirms_is_switched_and_read_in_pixels_once_it_says_so() {
    for status in [1, 2, 3] {
        let mut rig = Rig::plain();
        rig.feed(WINDOW);
        rig.feed(&format!("\x1b[?1016;{status}$y"));
        assert_eq!(rig.wrote(PIXELS), 1, "{status}");
        if status == 2 {
            // sent before or after the switch took hold: nobody can tell
            assert_eq!(rig.press(206, 106), None);
            rig.feed("\x1b[?1016;1$y");
        }
        assert_eq!(rig.press(206, 106), Some((10, 5, 205, 105)), "{status}");
        assert_eq!(rig.wrote(PIXELS), 1, "once");
    }
}

#[test]
fn the_switch_begins_where_the_reply_stands_in_the_input() {
    let mut rig = Rig::plain();
    rig.feed(WINDOW);
    rig.feed("\x1b[?1016;2$y");
    rig.app.mouse.clear();
    rig.feed("\x1b[<0;3;2M\x1b[?1016;1$y\x1b[<0;206;106m");
    let read: Vec<_> = rig.app.mouse.iter().map(|e| (e.kind, e.x, e.y)).collect();
    assert_eq!(read, [(MouseKind::Release, 10, 5)]);
}

#[test]
fn a_terminal_that_says_no_or_nothing_stays_in_cells() {
    for reply in ["\x1b[?1016;0$y", "\x1b[?1016;4$y", ""] {
        let mut rig = Rig::plain();
        rig.feed(WINDOW);
        rig.feed(reply);
        for _ in 0..5 {
            rig.turn();
        }
        assert_eq!(rig.wrote(PIXELS), 0, "{reply:?}");
        assert_eq!(rig.wrote(ASK), 1, "asked once");
        assert_eq!(rig.press(54, 37), Some((53, 36, -1, -1)));
    }
}

#[test]
fn a_reply_before_any_size_is_known_changes_nothing() {
    let mut rig = Rig::plain();
    rig.feed("\x1b[?1016;2$y");
    assert_eq!(rig.wrote(ASK) + rig.wrote(PIXELS), 0);
    assert_eq!(rig.press(11, 6), Some((10, 5, -1, -1)));
}

#[test]
fn a_window_reply_gives_the_cell_size_where_the_cell_query_is_not_answered() {
    let mut rig = Rig::plain();
    rig.feed(WINDOW);
    assert_eq!(rig.ui.cell_pixels(), Size::new(20, 20));
}

#[test]
fn a_resize_asks_for_the_cell_size_again_and_holds_reports_until_it_is_told() {
    let mut rig = Rig::in_pixels();
    rig.feed("\x1b[6;20;10t");
    rig.forget();
    rig.term.resize(Size::new(64, 32));
    rig.turn();
    assert_eq!(rig.wrote("\x1b[16t"), 1);
    assert_eq!(rig.wrote(ASK), 1);
    assert_eq!(rig.press(121, 101), None, "the cell size may have changed");
    rig.feed("\x1b[6;25;12t\x1b[?1016;1$y");
    assert_eq!(rig.ui.cell_pixels(), Size::new(12, 25));
    assert_eq!(rig.press(121, 101), Some((10, 4, 120, 100)));
}

#[test]
fn the_ground_is_asked_for_once_shapes_are_drawn_and_again_after_a_resize() {
    const GROUND: &str = "\x1b]11;?";
    let mut rig = Rig::plain();
    rig.feed(WINDOW);
    assert_eq!(rig.wrote(GROUND), 0, "cells alone have no use for it");
    rig.ui.store.shaped = true;
    assert_eq!(rig.wrote(GROUND), 1);
    rig.turn();
    assert_eq!(rig.wrote(GROUND), 1, "once");
    // the window that came may have other colours than the server answered with before it
    rig.term.resize(Size::new(64, 32));
    rig.turn();
    assert_eq!(rig.wrote(GROUND), 2);
}

#[test]
fn a_resize_in_cells_holds_nothing_back() {
    let mut rig = Rig::plain();
    rig.term.resize(Size::new(64, 32));
    rig.turn();
    assert_eq!(rig.wrote("\x1b[16t"), 1, "at entering: no size was told that could change");
    assert_eq!(rig.wrote(ASK), 0);
    assert_eq!(rig.press(11, 6), Some((10, 5, -1, -1)));
}

#[test]
fn a_window_reply_after_a_resize_gives_the_new_cell_size() {
    let mut rig = Rig::plain();
    rig.feed(WINDOW);
    rig.term.resize(Size::new(64, 32));
    rig.turn();
    rig.feed(WINDOW);
    assert_eq!(rig.ui.cell_pixels(), Size::new(25, 25));
}

#[test]
fn a_terminal_entered_again_is_switched_again_and_nothing_is_read_in_between() {
    let mut rig = Rig::in_pixels();
    rig.ui.run_external(&mut std::process::Command::new("true"), false);
    assert_eq!(rig.wrote(PIXELS), 1);
    // typed while the program ran, in cells
    assert_eq!(rig.press(11, 6), None);
    rig.feed("\x1b[?1016;1$y");
    assert_eq!(rig.press(206, 106), Some((10, 5, 205, 105)));
}

#[test]
fn another_terminal_is_told_to_stop_and_asked_afresh() {
    let mut rig = Rig::in_pixels();
    rig.ui.reattach();
    assert_eq!(rig.wrote(CELLS), 1);
    assert_eq!(rig.press(206, 106), None, "it may not have stopped yet");
    rig.feed("\x1b[?1016;2$y");
    // it knows the question, so it is offered pixels again
    rig.feed(WINDOW);
    assert_eq!(rig.wrote(PIXELS), 1);
    rig.feed("\x1b[?1016;1$y");
    assert_eq!(rig.press(206, 106), Some((10, 5, 205, 105)));
}

#[test]
fn another_terminal_that_does_not_know_the_question_reports_cells_again() {
    let mut rig = Rig::in_pixels();
    rig.ui.reattach();
    rig.forget();
    rig.feed("\x1b[>41;0;0c");
    assert_eq!(rig.press(11, 6), Some((10, 5, -1, -1)));
    assert_eq!(rig.wrote(PIXELS), 0);
}

fn pass(rig: &mut Rig, ms: u64) {
    match rig.ui.clock_mut() {
        Clock::Virtual(now) => *now += Duration::from_millis(ms),
        _ => panic!("the rig's clock is virtual"),
    }
}

/// A rig on a virtual clock, with cells of 20 by 20.
fn waiting() -> Rig {
    let mut ui = Ui::new(80, 40);
    ui.root(Container::column());
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let mut rig = Rig::new(ui);
    rig.feed(WINDOW);
    rig
}

/// No answer, `ms` later: the wait is over only at its end, and nothing is left of it.
fn gives_up_after(rig: &mut Rig, ms: u64) {
    rig.forget();
    pass(rig, ms - 1);
    assert_eq!(rig.press(11, 6), None);
    assert_eq!(rig.wrote(CELLS), 0);
    // the time is up without anything to read
    pass(rig, 1);
    assert_eq!(rig.wrote(CELLS), 1);
    assert_eq!(rig.press(11, 6), Some((10, 5, -1, -1)));
    assert_eq!(rig.ui.host.as_ref().unwrap().told.wait, None);
}

#[test]
fn a_terminal_that_never_answers_the_switch_is_put_back_into_cells() {
    let mut rig = waiting();
    rig.feed("\x1b[?1016;2$y");
    gives_up_after(&mut rig, 2000);
}

#[test]
fn a_terminal_that_never_answers_after_a_resize_is_put_back_into_cells() {
    let mut rig = waiting();
    rig.feed("\x1b[?1016;1$y");
    rig.term.resize(Size::new(64, 32));
    rig.turn();
    rig.feed("\x1b[6;20;20t");
    gives_up_after(&mut rig, 2000);
}

#[test]
fn a_terminal_that_never_answers_on_being_entered_again_is_put_back_into_cells() {
    let mut rig = waiting();
    rig.feed("\x1b[?1016;1$y");
    rig.ui.run_external(&mut std::process::Command::new("true"), false);
    gives_up_after(&mut rig, 2000);
}

#[test]
fn another_terminal_that_answers_nothing_reports_cells_after_a_while() {
    let mut rig = waiting();
    rig.feed("\x1b[?1016;1$y");
    rig.ui.reattach();
    rig.forget();
    pass(&mut rig, 1999);
    assert_eq!(rig.press(11, 6), None);
    pass(&mut rig, 1);
    rig.turn();
    assert_eq!(rig.press(11, 6), Some((10, 5, -1, -1)));
    assert_eq!(rig.ui.host.as_ref().unwrap().told.wait, None);
}

#[test]
fn an_answer_that_comes_late_switches_again_and_is_waited_for_longer() {
    let mut rig = waiting();
    rig.feed("\x1b[?1016;2$y");
    gives_up_after(&mut rig, 2000);
    rig.forget();
    rig.feed("\x1b[?1016;1$y");
    assert_eq!(rig.wrote(PIXELS), 1);
    gives_up_after(&mut rig, 4000);
    rig.forget();
    rig.feed("\x1b[?1016;1$y");
    rig.feed("\x1b[?1016;1$y");
    assert_eq!(rig.press(206, 106), Some((10, 5, 205, 105)));
    assert_eq!(rig.ui.host.as_ref().unwrap().told.wait, None);
}

#[test]
fn another_terminal_s_cells_are_not_the_old_one_s() {
    let mut rig = Rig::plain();
    rig.feed("\x1b[6;20;10t");
    rig.feed("\x1b[?1016;1$y");
    rig.ui.reattach();
    rig.forget();
    assert_eq!(rig.ui.cell_pixels(), Size::new(0, 0));
    // nothing of pixels before it has told a size
    rig.feed("\x1b[?1016;2$y");
    assert_eq!(rig.wrote(ASK) + rig.wrote(PIXELS), 0);
    // cells of 20 by 40, told by the window's size alone
    rig.feed("\x1b[4;1600;1600t");
    assert_eq!(rig.ui.cell_pixels(), Size::new(20, 40));
    rig.feed("\x1b[?1016;1$y");
    assert_eq!(rig.press(206, 106), Some((10, 2, 205, 105)));
}

#[test]
fn a_thumb_follows_the_pointer_by_the_pixel() {
    let mut ui = Ui::new(30, 10);
    let rows = (0..1000u32).map(|n| TreeItem::new(n + 1, "row"));
    let tree = ui.root(TreeView::new(rows.fold(TreeItem::new(0, "r"), TreeItem::child)));
    let mut rig = Rig::new(ui);
    // cells of 10 by 20
    rig.feed("\x1b[6;20;10t");
    rig.feed("\x1b[?1016;1$y");
    let offset = |rig: &mut Rig| rig.ui.get_mut(tree).unwrap().offset();
    rig.feed("\x1b[<0;296;6M");
    assert_eq!(offset(&mut rig), 0);
    rig.feed("\x1b[<32;296;7M");
    let fine = offset(&mut rig);
    assert!(fine > 0 && fine <= 20, "one pixel is a fine step, got {fine}");
    rig.feed("\x1b[<32;296;26M");
    assert!(offset(&mut rig) >= 80);
    rig.feed("\x1b[<0;296;26m");
}

fn shortcuts(rig: &Rig) -> (bool, bool, bool) {
    let renderer = &rig.ui.renderer;
    (renderer.use_rep, renderer.erase_with_background, renderer.hardware_scroll)
}

fn name(name: &str) -> String {
    format!("\x1bP>|{name}\x1b\\")
}

#[test]
fn a_terminal_is_trusted_with_what_its_name_is_listed_for() {
    for (said, expected) in [
        ("hyq 0.1.0 (hyqx-compatible)", (true, true, true)),
        ("XTerm(388)", (true, true, true)),
        ("alacritty 0.13", (false, true, true)),
        ("foot(1.16.2)", (true, true, false)),
        ("tmux 3.4", (false, false, false)),
    ] {
        let mut rig = Rig::plain();
        assert_eq!(shortcuts(&rig), (false, false, false));
        rig.feed(&name(said));
        assert_eq!(shortcuts(&rig), expected, "{said}");
    }
}

#[test]
fn hardware_scroll_the_app_set_is_left_as_it_set_it() {
    let mut rig = Rig::plain();
    rig.ui.set_hardware_scroll(false);
    rig.feed(&name("kitty"));
    assert_eq!(shortcuts(&rig), (true, true, false));

    let mut rig = Rig::plain();
    rig.ui.set_hardware_scroll(true);
    rig.feed(&name("tmux"));
    assert_eq!(shortcuts(&rig), (false, false, true));
    rig.ui.reattach();
    assert_eq!(shortcuts(&rig), (false, false, true));
}

#[test]
fn another_terminal_is_judged_by_its_own_name() {
    let mut rig = Rig::plain();
    rig.feed(&name("kitty"));
    rig.ui.reattach();
    assert_eq!(shortcuts(&rig), (false, false, false));
    rig.feed(&name("foot"));
    assert_eq!(shortcuts(&rig), (true, true, false));
}
