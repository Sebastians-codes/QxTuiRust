//! Timers, transitions, messages from outside and jobs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::anim::Transition;
use crate::geom::Point;
use crate::terminal::MouseKind;

const MS: Duration = Duration::from_millis(1);

impl Bench {
    /// Moves the clock on and runs a frame.
    fn pass(&mut self, time: Duration) -> Vec<String> {
        self.ui.clock_mut().advance(time);
        self.frame();
        self.log()
    }

    /// `f` as the widget `id` would run it, and the frame that follows.
    fn inside<R>(&mut self, id: Id<Probe>, f: impl FnOnce(&mut Cx<'_, Mine, String>) -> R) -> R {
        let answer = self.ui.with(&mut self.app, id, |_, cx| f(cx)).unwrap();
        self.frame();
        self.log();
        answer
    }
}

/// A screen with probes of these names one under another, after its first frame.
fn probes<const N: usize>(names: [char; N]) -> (Bench, [Id<Probe>; N]) {
    let mut b = Bench::new(10, 2);
    let root = b.ui.root(Container::column());
    let ids = names.map(|name| {
        let probe = b.probe(name);
        b.ui.add(root, probe)
    });
    b.frame();
    b.log();
    (b, ids)
}

/// `log` without the lines painting leaves.
fn heard(log: Vec<String>) -> Vec<String> {
    log.into_iter().filter(|line| !line.starts_with("paint")).collect()
}

#[test]
fn a_widgets_timer_ticks_it_and_paints_it_again_until_it_is_cancelled() {
    let (mut b, [a]) = probes(['a']);
    let timer = b.inside(a, |cx| cx.ui.every(3, 100 * MS));
    assert_eq!(b.ui.next_deadline(), Some(100 * MS));
    assert_eq!(b.pass(99 * MS), Vec::<String>::new());
    assert_eq!(b.pass(MS), ["tick 3 1 at a", "paint a"]);
    // the cycles of a time that was slept through are not made up one by one
    assert_eq!(heard(b.pass(350 * MS)), ["tick 3 4 at a"]);
    b.ui.cancel(timer);
    assert_eq!(b.ui.next_deadline(), None);
    assert_eq!(b.pass(500 * MS), Vec::<String>::new());
}

#[test]
fn a_one_shot_fires_once() {
    let (mut b, [a]) = probes(['a']);
    b.inside(a, |cx| cx.ui.after(5, 100 * MS));
    b.ui.after(100 * MS, || "late".to_string());
    // the newest is stepped first
    assert_eq!(heard(b.pass(100 * MS)), ["update late", "tick 5 1 at a"]);
    assert_eq!(b.ui.next_deadline(), None);
    assert_eq!(b.pass(300 * MS), Vec::<String>::new());
}

#[test]
fn a_removed_widgets_timers_end_and_a_detached_ones_run_on() {
    let (mut b, [a]) = probes(['a']);
    b.inside(a, |cx| {
        cx.ui.every(1, 100 * MS);
        cx.ui.animate(2, 0.0, 1.0, Transition { duration: 400 * MS, ..Transition::default() });
    });
    b.ui.detach(a);
    b.frame();
    b.log();
    assert_eq!(heard(b.pass(100 * MS)), ["value 2 0.25 of a", "tick 1 1 at a"]);
    b.ui.remove(a);
    b.frame();
    assert_eq!(b.ui.next_deadline(), None);
    assert!(!b.ui.animating());
}

/// Starts a timer as it is mounted.
struct Busy;

impl Styled for Busy {}

impl Widget<Mine> for Busy {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Mine>, _canvas: &mut Canvas<'_>) {}

    fn mounted(&mut self, cx: &mut Cx<'_, Mine, ()>) {
        cx.ui.every(1, 100 * MS);
    }
}

#[test]
fn one_removed_before_its_first_frame_leaves_no_timer_behind() {
    let mut b = Bench::new(10, 2);
    let root = b.ui.root(Container::column());
    let busy = b.ui.add(root, Busy);
    b.ui.remove(busy);
    b.frame();
    assert_eq!(b.ui.next_deadline(), None);
}

#[test]
fn a_tick_that_removes_its_widget_is_its_last() {
    let (mut b, [a]) = probes(['a']);
    b.inside(a, |cx| {
        cx.ui.every(1, 100 * MS);
        cx.ui.every(9, 100 * MS);
    });
    assert_eq!(heard(b.pass(100 * MS)), ["tick 9 1 at a", "detached a"]);
    assert_eq!(b.ui.next_deadline(), None);
}

#[test]
fn a_transition_hands_the_widget_each_step_and_ends() {
    let (mut b, [a]) = probes(['a']);
    b.inside(a, |cx| {
        cx.ui.animate(7, 0.0, 8.0, Transition { duration: 200 * MS, ..Transition::default() });
    });
    assert!(b.ui.animating());
    assert_eq!(b.pass(50 * MS), ["value 7 2 of a", "paint a"]);
    assert_eq!(heard(b.pass(200 * MS)), ["value 7 8 of a"]);
    assert!(!b.ui.animating());
}

#[test]
fn the_apps_timer_hands_update_a_message_each_time_until_cancelled() {
    let (mut b, []) = probes([]);
    let mut n = 0;
    let timer = b.ui.every(100 * MS, move || {
        n += 1;
        format!("time {n}")
    });
    assert_eq!(b.pass(100 * MS), ["update time 1"]);
    assert_eq!(b.pass(100 * MS), ["update time 2"]);
    b.ui.cancel(timer);
    assert_eq!(b.pass(100 * MS), Vec::<String>::new());
}

#[test]
fn what_is_posted_from_another_thread_arrives_in_the_next_frame_in_order() {
    let (mut b, [a]) = probes(['a']);
    let sender = b.ui.sender();
    let other = sender.clone();
    std::thread::spawn(move || {
        other.post("one".into());
        other.to(a, "two");
        other.run(|_, app| app.log.borrow_mut().push("three".into()));
        other.post("four".into());
    })
    .join()
    .unwrap();
    assert_eq!(b.log(), Vec::<String>::new());
    assert_eq!(b.pass(MS), ["update one", "two received by a", "three", "update four", "paint a"]);
    b.ui.remove(a);
    b.frame();
    b.log();
    sender.to(a, "lost");
    assert_eq!(b.pass(MS), Vec::<String>::new());
}

#[test]
fn a_jobs_answer_arrives_in_update_and_a_panic_in_fault() {
    let mut b = Bench::new(10, 2);
    b.ui.hold_jobs();
    b.ui.spawn(|_| "done".to_string());
    b.ui.spawn(|_| panic!("boom"));
    let given_up = b.ui.spawn(|_| "unwanted".to_string());
    given_up.cancel();
    assert_eq!(b.pass(MS), Vec::<String>::new());
    b.ui.run_held_jobs();
    assert_eq!(b.pass(MS), ["update done", "fault boom"]);
}

#[test]
fn a_widgets_job_answers_it_and_is_given_up_with_it() {
    let (mut b, [a, c]) = probes(['a', 'c']);
    b.ui.hold_jobs();
    let ran = Arc::new(AtomicU32::new(0));
    for id in [a, c] {
        let ran = ran.clone();
        b.inside(id, |cx| {
            cx.ui.spawn(move |_| {
                ran.fetch_add(1, Ordering::Relaxed);
                Box::new("found")
            });
        });
    }
    b.ui.remove(c);
    b.ui.run_held_jobs();
    assert_eq!(heard(b.pass(MS))[1..], ["found received by a"]);
    assert_eq!(ran.load(Ordering::Relaxed), 1);
}

#[test]
fn the_apps_transition_hands_update_its_values_and_frees_its_place_when_done() {
    let (mut b, _) = probes(['a']);
    let transition = Transition { duration: 100 * MS, ..Transition::default() };
    b.ui.animate(0.0, 10.0, transition, |value| format!("at {value}"));
    assert!(b.ui.animating());
    assert_eq!(heard(b.pass(50 * MS)), ["update at 5"]);
    assert_eq!(heard(b.pass(50 * MS)), ["update at 10"]);
    assert!(!b.ui.animating());
    assert_eq!(b.pass(50 * MS), Vec::<String>::new());

    let second = b.ui.animate(0.0, 1.0, transition, |value| format!("then {value}"));
    b.ui.cancel(second);
    assert_eq!(b.pass(100 * MS), Vec::<String>::new());
}

/// Paints `P` while it looks pushed down.
struct Pushed {
    gone_on_click: bool,
}

impl Styled for Pushed {}

impl Widget<Mine> for Pushed {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        let ch = if cx.pressed() { 'P' } else { '-' };
        if let Some(cell) = canvas.cell(0, 0) {
            *cell = Cell::new(ch, crate::Color::DEFAULT, crate::Color::DEFAULT);
        }
    }

    fn click(&mut self, cx: &mut Cx<'_, Mine, ()>, _at: Point) {
        if self.gone_on_click {
            let me = cx.ui.me();
            cx.ui.remove(me);
        }
    }
}

fn pushed(gone_on_click: bool) -> (Bench, Id<Pushed>) {
    let mut b = Bench::new(4, 1);
    let root = b.ui.root(Container::column());
    let id = b.ui.add(root, Pushed { gone_on_click });
    b.ui.style_mut(id).unwrap().grow = 1.0;
    b.frame();
    (b, id)
}

/// A press and its release before any frame.
fn quick_click(b: &mut Bench) {
    for kind in [MouseKind::Press, MouseKind::Release] {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x: 1, y: 0, button: 0, kind, px, py, shift, ctrl, alt };
        b.ui.dispatch_mouse(&mut b.app, &event);
    }
}

#[test]
fn a_click_too_quick_to_be_seen_holds_the_pressed_look_and_then_lets_it_go() {
    let (mut b, _) = pushed(false);
    quick_click(&mut b);
    b.frame();
    assert_eq!(b.row(0), "-   ".replace('-', "P"));
    assert!(b.ui.animating());
    b.pass(119 * MS);
    assert_eq!(b.row(0), "P   ");
    b.pass(81 * MS);
    assert_eq!(b.row(0), "-   ");
    assert!(!b.ui.animating() && b.ui.next_deadline().is_none());
}

#[test]
fn a_second_flash_lasts_from_itself_and_a_key_can_ask_for_one() {
    let (mut b, id) = pushed(false);
    b.ui.flash_pressed(id);
    b.pass(100 * MS);
    b.ui.flash_pressed(id);
    // the first one's end is not the second's
    b.pass(100 * MS);
    assert_eq!(b.row(0), "P   ");
    b.pass(20 * MS);
    assert_eq!(b.row(0), "-   ");
    assert!(!b.ui.animating());
}

#[test]
fn a_flash_ends_though_its_last_frame_falls_between_the_schedulers_steps() {
    let (mut b, id) = pushed(false);
    b.ui.clock_mut().advance(Duration::from_nanos(150));
    b.ui.flash_pressed(id);
    b.pass(Duration::from_nanos(119_999_950));
    assert!(!b.ui.animating());
    b.pass(MS);
    assert_eq!(b.row(0), "-   ");
}

#[test]
fn a_click_that_takes_its_widget_away_starts_no_flash() {
    let (mut b, _) = pushed(true);
    quick_click(&mut b);
    b.frame();
    assert!(!b.ui.animating() && b.ui.next_deadline().is_none());
}

#[test]
fn a_widget_removed_while_it_flashes_takes_its_flash_along() {
    let (mut b, id) = pushed(false);
    quick_click(&mut b);
    b.frame();
    b.ui.remove(id);
    b.frame();
    assert!(!b.ui.animating());
}
