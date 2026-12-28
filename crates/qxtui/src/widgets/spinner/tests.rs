use std::time::Duration;

use super::{FRAMES, Spinner};
use crate::anim::Clock;
use crate::core::{App, Id, Styled, Ui};
use crate::widgets::{Backdrop, Container, Label, Modal};

struct Mine;

impl App for Mine {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Rig {
    ui: Ui<Mine>,
    spinner: Id<Spinner>,
    above: Id<Label>,
}

impl Rig {
    /// A spinner under one line of text, in ten rows.
    fn new() -> Rig {
        let mut ui = Ui::new(10, 10);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::column());
        let above = ui.add(root, Label::new("work").styled(|s| s.height = Some(1)));
        let spinner = ui.add(root, Spinner::new(12));
        let mut rig = Rig { ui, spinner, above };
        rig.frame();
        rig
    }

    fn frame(&mut self) {
        self.ui.frame(&mut Mine, &mut Vec::new());
    }

    fn advance(&mut self, millis: u64) {
        self.ui.clock_mut().advance(Duration::from_millis(millis));
        self.frame();
    }

    fn glyph(&mut self, y: i32) -> char {
        self.ui.screen().get(0, y).unwrap().ch()
    }

    /// What it goes on showing once it is seen again, and that it goes on turning.
    fn turns(&mut self, y: i32) {
        let before = self.glyph(y);
        assert!(FRAMES.iter().any(|f| f.starts_with(before)), "{before:?}");
        self.advance(100);
        assert_ne!(self.glyph(y), before);
        assert!(self.ui.next_deadline().is_some());
    }
}

#[test]
fn it_advances_with_the_clock() {
    let mut rig = Rig::new();
    let first = rig.glyph(1);
    assert_ne!(first, ' ');
    rig.advance(200);
    assert_ne!(rig.glyph(1), first);
}

#[test]
fn a_detached_or_removed_one_has_no_timer() {
    let mut rig = Rig::new();
    let parent = rig.ui.parent(rig.spinner).unwrap();
    rig.ui.detach(rig.spinner);
    rig.frame();
    assert_eq!(rig.ui.next_deadline(), None);
    rig.ui.attach(parent, rig.spinner);
    rig.frame();
    rig.turns(1);
    rig.ui.remove(rig.spinner);
    rig.frame();
    assert_eq!(rig.ui.next_deadline(), None);
}

#[test]
fn one_pushed_off_the_screen_has_no_timer_until_it_is_back() {
    let mut rig = Rig::new();
    let shown = rig.glyph(1);
    rig.ui.style_mut(rig.above).unwrap().height = Some(10);
    rig.frame();
    assert_eq!(rig.ui.next_deadline(), None);
    rig.advance(500);
    rig.ui.style_mut(rig.above).unwrap().height = Some(1);
    rig.frame();
    // where it was: nothing turned it meanwhile
    assert_eq!(rig.glyph(1), shown);
    rig.turns(1);
}

#[test]
fn one_on_a_screen_too_small_has_no_timer_until_it_grows() {
    let mut rig = Rig::new();
    rig.ui.resize(10, 1);
    rig.frame();
    // past the frame a resize owes once it has settled
    rig.advance(500);
    assert_eq!(rig.ui.next_deadline(), None);
    rig.ui.resize(10, 10);
    rig.frame();
    rig.turns(1);
}

#[test]
fn a_collapsed_one_has_no_timer() {
    let mut rig = Rig::new();
    rig.ui.set_collapsed(rig.spinner, true);
    rig.frame();
    assert_eq!(rig.ui.next_deadline(), None);
    rig.ui.set_collapsed(rig.spinner, false);
    rig.frame();
    rig.turns(1);
}

#[test]
fn one_under_an_overlay_that_hides_it_stops_at_the_second_step() {
    let mut rig = Rig::new();
    let mut over = Modal::new("Over");
    over.backdrop = Backdrop::Clear;
    rig.ui.open(over);
    rig.frame();
    rig.advance(1000);
    rig.advance(100);
    rig.advance(100);
    assert_eq!(rig.ui.next_deadline(), None);
}
