use std::time::Duration;

use super::{Clock, Eased, Easing, Repeat, Scheduler, SmoothedSampler, Step, Transition};

const CURVES: [Easing; 6] = [
    Easing::Linear,
    Easing::InQuad,
    Easing::OutQuad,
    Easing::InOutQuad,
    Easing::OutCubic,
    Easing::InOutCubic,
];

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 5e-6
}

#[test]
fn easing_endpoints_are_exact() {
    for e in CURVES {
        assert!(close(e.apply(0.0), 0.0) && close(e.apply(1.0), 1.0), "{e:?}");
    }
}

#[test]
fn linear_is_identity() {
    for i in 0..=10 {
        let t = i as f32 / 10.0;
        assert!(close(Easing::Linear.apply(t), t));
    }
}

#[test]
fn out_cubic_is_monotonic() {
    let mut previous = f32::MIN;
    for i in 0..=100 {
        let v = Easing::OutCubic.apply(i as f32 / 100.0);
        assert!(v >= previous - 1e-6);
        previous = v;
    }
}

#[test]
fn out_quad_midpoint() {
    assert!(close(Easing::OutQuad.apply(0.5), 0.75));
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn millis(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn scheduler() -> Scheduler<usize> {
    Scheduler::new(Clock::Virtual(Duration::ZERO))
}

fn linear(duration: f64, repeat: Repeat, delay: f64) -> Transition {
    Transition { duration: secs(duration), easing: Easing::Linear, repeat, delay: secs(delay) }
}

/// Ticks, and answers what was written for each tag.
fn tick(s: &mut Scheduler<usize>) -> Vec<(usize, Step)> {
    let mut seen = Vec::new();
    let n = s.tick(|_, tag, step| seen.push((tag, step)));
    assert_eq!(n, seen.len());
    seen
}

fn value(seen: &[(usize, Step)]) -> f32 {
    match seen.last() {
        Some((_, Step::Value(v))) => *v,
        other => panic!("no value: {other:?}"),
    }
}

#[test]
fn a_linear_transition_interpolates_and_lands_exactly() {
    let mut s = scheduler();
    s.animate(0.0, 1.0, linear(1.0, Repeat::None, 0.0), 0);
    s.clock.advance(secs(0.5));
    assert!(close(value(&tick(&mut s)), 0.5));
    s.clock.advance(secs(0.5));
    assert_eq!(value(&tick(&mut s)).to_bits(), 1.0_f32.to_bits());
    assert_eq!(s.active_count(), 0);
}

#[test]
fn an_eased_transition_applies_the_curve() {
    let mut s = scheduler();
    let transition =
        Transition { duration: secs(1.0), easing: Easing::OutQuad, ..Default::default() };
    s.animate(0.0, 1.0, transition, 0);
    s.clock.advance(secs(0.5));
    assert!(close(value(&tick(&mut s)), 0.75));
}

#[test]
fn a_delay_holds_until_it_has_passed() {
    let mut s = scheduler();
    s.animate(0.0, 1.0, linear(1.0, Repeat::None, 2.0), 0);
    s.clock.advance(secs(1.0));
    assert!(tick(&mut s).is_empty());
    s.clock.advance(secs(1.5));
    assert!(close(value(&tick(&mut s)), 0.5));
}

#[test]
fn a_loop_starts_again() {
    let mut s = scheduler();
    s.animate(0.0, 1.0, linear(1.0, Repeat::Loop, 0.0), 0);
    s.clock.advance(secs(2.25));
    assert!(close(value(&tick(&mut s)), 0.25));
    assert_eq!(s.active_count(), 1);
}

#[test]
fn a_reverse_goes_back_and_forth() {
    let mut s = scheduler();
    s.animate(0.0, 1.0, linear(1.0, Repeat::Reverse, 0.0), 0);
    s.clock.advance(secs(1.5));
    assert!(close(value(&tick(&mut s)), 0.5));
    s.clock.advance(secs(1.0));
    assert!(close(value(&tick(&mut s)), 0.5));
}

#[test]
fn only_transitions_count_as_continuous() {
    let mut s = scheduler();
    assert!(!s.has_continuous());
    s.every(millis(100), 0);
    assert!(!s.has_continuous());
    let run = s.animate(0.0, 1.0, linear(1.0, Repeat::None, 0.0), 1);
    assert!(s.has_continuous());
    s.cancel(run);
    s.clock.advance(secs(2.0));
    tick(&mut s);
    assert!(!s.has_continuous());
}

#[test]
fn the_next_deadline_is_the_earliest_tick() {
    let mut s = scheduler();
    assert_eq!(s.next_deadline(), None);
    s.every(millis(100), 0);
    s.every(millis(250), 1);
    assert_eq!(s.next_deadline(), Some(millis(100)));
    s.clock.advance(millis(100));
    tick(&mut s);
    assert_eq!(s.next_deadline(), Some(millis(200)));
}

#[test]
fn a_timer_fires_once_per_interval() {
    let mut s = scheduler();
    s.every(millis(100), 0);
    s.clock.advance(millis(50));
    assert!(tick(&mut s).is_empty());
    s.clock.advance(millis(60));
    assert_eq!(tick(&mut s), [(0, Step::Cycle(1))]);
    s.clock.advance(millis(250));
    assert_eq!(tick(&mut s), [(0, Step::Cycle(3))]);
}

#[test]
fn a_cancelled_timer_stops() {
    let mut s = scheduler();
    let run = s.every(millis(10), 0);
    s.clock.advance(millis(50));
    assert!(!tick(&mut s).is_empty());
    s.cancel(run);
    s.clock.advance(millis(50));
    assert!(tick(&mut s).is_empty());
}

#[test]
fn cancelling_stops_the_writes() {
    let mut s = scheduler();
    let run = s.animate(0.0, 1.0, linear(1.0, Repeat::None, 0.0), 0);
    s.clock.advance(secs(0.5));
    assert_eq!(tick(&mut s).len(), 1);
    s.cancel(run);
    assert!(s.is_completed(run));
    s.clock.advance(secs(0.5));
    assert!(tick(&mut s).is_empty());
    assert_eq!(s.active_count(), 0);
}

#[test]
fn one_tick_advances_every_animation() {
    let mut s = scheduler();
    s.animate(0.0, 1.0, linear(1.0, Repeat::None, 0.0), 0);
    s.animate(10.0, 20.0, linear(1.0, Repeat::None, 0.0), 1);
    s.clock.advance(secs(0.5));
    let seen = tick(&mut s);
    assert_eq!(seen, [(1, Step::Value(15.0)), (0, Step::Value(0.5))]);
}

#[test]
fn a_virtual_clock_moves_only_by_hand() {
    let mut clock = Clock::Virtual(Duration::ZERO);
    assert_eq!(clock.now(), Duration::ZERO);
    clock.advance(millis(16));
    assert_eq!(clock.now(), millis(16));
}

#[test]
fn a_size_glides_to_a_new_target() {
    let mut s = scheduler();
    let mut eased = Eased::default();
    assert_eq!(eased.follow(23, Some(&mut s), 0), 23);
    assert_eq!(eased.follow(4, Some(&mut s), 0), 23);
    s.clock.advance(millis(40));
    s.tick(|_, _, step| {
        let Step::Value(v) = step else { panic!("a value") };
        eased.write(v);
    });
    let mid = eased.follow(4, Some(&mut s), 0);
    assert!(mid > 4 && mid < 23, "{mid}");
    s.clock.advance(millis(400));
    s.tick(|_, _, step| {
        let Step::Value(v) = step else { panic!("a value") };
        eased.write(v);
    });
    assert_eq!(eased.follow(4, Some(&mut s), 0), 4);
}

#[test]
fn a_sampler_smooths_and_interpolates() {
    let mut s = SmoothedSampler::new(100.0, 0.5);
    assert!(s.update(0, || 10.0));
    assert!(!s.update(50, || panic!("too early")));
    assert!((s.phase() - 0.5).abs() < 1e-6);
    assert!(s.update(100, || 20.0));
    assert_eq!(s.current().to_bits(), 15.0_f64.to_bits());
    assert!(!s.update(150, || panic!("too early")));
    assert!((s.value() - 12.5).abs() < 1e-9);
}

#[test]
fn a_repeat_of_no_length_ends_at_its_target() {
    for repeat in [Repeat::Loop, Repeat::Reverse] {
        let mut s = scheduler();
        s.animate(2.0, 5.0, linear(0.0, repeat, 0.0), 0);
        s.clock.advance(millis(1));
        assert_eq!(tick(&mut s), [(0, Step::Value(5.0))]);
        assert_eq!(s.active_count(), 0);
    }
}

#[test]
fn a_timer_counts_exactly() {
    let mut s = scheduler();
    s.every(Duration::from_nanos(100), 0);
    s.clock.advance(Duration::from_nanos(100 * ((1 << 24) + 1)));
    assert_eq!(tick(&mut s), [(0, Step::Cycle((1 << 24) + 1))]);
}

#[test]
fn a_timer_without_an_interval_never_fires() {
    let mut s = scheduler();
    s.every(Duration::ZERO, 0);
    s.clock.advance(millis(1));
    assert!(tick(&mut s).is_empty());
    assert_eq!(s.next_deadline(), None);
}
