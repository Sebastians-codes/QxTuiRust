//! Timers, transitions, messages from outside and jobs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::anim::Transition;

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
