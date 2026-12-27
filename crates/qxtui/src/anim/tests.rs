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
    assert_eq!(eased.follow(23, true, &mut s, 0), 23);
    assert_eq!(eased.follow(4, true, &mut s, 0), 23);
    s.clock.advance(millis(40));
    s.tick(|_, _, step| {
        let Step::Value(v) = step else { panic!("a value") };
        eased.write(v);
    });
    let mid = eased.follow(4, true, &mut s, 0);
    assert!(mid > 4 && mid < 23, "{mid}");
    s.clock.advance(millis(400));
    s.tick(|_, _, step| {
        let Step::Value(v) = step else { panic!("a value") };
        eased.write(v);
    });
    assert_eq!(eased.follow(4, true, &mut s, 0), 4);
}

#[test]
fn a_sampler_samples_at_its_interval_and_interpolates_between() {
    let mut s = SmoothedSampler::new(100.0, 1.0);
    assert!(s.update(0, || 0.0));
    assert_eq!(s.value().to_bits(), 0.0_f64.to_bits());
    assert!(!s.update(50, || panic!("too early")));
    assert_eq!(s.value().to_bits(), 0.0_f64.to_bits());
    assert!(s.update(100, || 10.0));
    assert_eq!(s.current().to_bits(), 10.0_f64.to_bits());
    assert!(!s.update(150, || panic!("too early")));
    assert!((s.value() - 5.0).abs() < 1e-3);
    assert!((s.phase() - 0.5).abs() < 1e-3);
}

#[test]
fn a_samplers_alpha_smooths_jitter() {
    let values = [100.0, 0.0, 100.0, 0.0];
    let mut s = SmoothedSampler::new(10.0, 0.5);
    s.update(0, || values[1]);
    for (call, t) in (1..).zip([10, 20, 30, 40]) {
        s.update(t, || values[usize::min(call, 3)]);
    }
    assert!(s.current() > 0.0 && s.current() < 100.0);
}

#[test]
fn a_reset_size_is_not_written_by_the_glide_it_left() {
    let mut s = scheduler();
    let mut eased = Eased::default();
    eased.follow(10, true, &mut s, 0);
    eased.follow(20, true, &mut s, 0);
    eased.reset(&mut s);
    s.clock.advance(millis(40));
    for (_, step) in tick(&mut s) {
        if let Step::Value(v) = step {
            eased.write(v);
        }
    }
    assert_eq!(eased.follow(50, true, &mut s, 0), 50);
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
    // a clock at its very end reaches even the wake of never
    s.clock.advance(Duration::MAX);
    assert!(tick(&mut s).is_empty());
}

#[test]
fn a_size_snapped_off_screen_stays() {
    let mut s = scheduler();
    let mut eased = Eased::default();
    eased.follow(23, true, &mut s, 0);
    eased.follow(4, true, &mut s, 0);
    eased.follow(10, false, &mut s, 0);
    s.clock.advance(millis(400));
    assert!(tick(&mut s).is_empty());
    assert_eq!(eased.follow(10, true, &mut s, 0), 10);
}

#[test]
fn a_sampler_without_an_interval_shows_the_last_sample() {
    let mut s = SmoothedSampler::new(0.0, 1.0);
    s.update(0, || 7.0);
    assert_eq!((s.value().to_bits(), s.phase().to_bits()), (7.0_f64.to_bits(), 1.0_f32.to_bits()));
}

/// Timers are passed over until they can be due, and a tick with nothing due returns at once:
/// neither may move when one fires.
#[test]
fn a_timer_fires_on_its_edge_however_the_ticks_fall() {
    let nanos = Duration::from_nanos;
    let mut rng = 1u64;
    let mut below = |n: u64| {
        rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (rng >> 33) % n
    };
    for _ in 0..2000 {
        let mut s: Scheduler<usize> = Scheduler::new(Clock::Virtual(Duration::ZERO));
        let intervals: Vec<u64> = (0..1 + below(4)).map(|_| 1 + below(1000)).collect();
        for (i, &steps) in intervals.iter().enumerate() {
            s.every(nanos(steps * 100), i);
        }
        let mut now = 0;
        let mut seen = vec![0i64; intervals.len()];
        for _ in 0..30 {
            // small steps and ones that land right on a deadline or just short of it
            let next = s.next_deadline().map_or(0, |d| d.as_nanos() as u64 / 100);
            let to = match below(3) {
                0 => now + below(300),
                1 => next.max(now),
                _ => next.saturating_sub(1).max(now),
            };
            s.clock.advance(nanos((to - now) * 100));
            now = to;
            let mut fired = Vec::new();
            s.tick(|_, i, step| fired.push((i, step)));
            for (i, &steps) in intervals.iter().enumerate() {
                let cycles = ((now as f64 / 1e7) / (steps as f64 / 1e7) + 1e-9).floor() as i64;
                let wanted = (cycles > seen[i]).then_some((i, Step::Cycle(cycles)));
                assert_eq!(fired.iter().find(|f| f.0 == i).copied(), wanted, "{intervals:?} {now}");
                seen[i] = seen[i].max(cycles);
            }
        }
    }
}

#[test]
fn a_finishing_animation_cancelled_by_its_own_last_write_is_counted_once() {
    let mut s: Scheduler<u8> = Scheduler::new(Clock::Virtual(Duration::ZERO));
    let id = s.animate(0.0, 1.0, linear(1.0, Repeat::None, 0.0), 0);
    s.clock.advance(secs(2.0));
    s.tick(|s, _, _| {
        assert!(!s.is_completed(id));
        s.cancel(id);
        s.cancel(id);
    });
    assert!(!s.has_continuous());
    s.animate(0.0, 1.0, linear(1.0, Repeat::None, 0.0), 0);
    assert!(s.has_continuous());
    s.clock.advance(secs(2.0));
    assert_eq!(s.tick(|_, _, _| ()), 1);
    assert!(!s.has_continuous());
}

#[test]
fn whole_is_floor_for_every_number_not_below_zero() {
    let edge = (1u64 << 52) as f64;
    let mut all = vec![0.0, 0.5, 1.0, 1.5, edge - 0.5, edge, edge + 1.0, 1e300, f64::INFINITY];
    let mut bits = 1u64;
    for _ in 0..100_000 {
        bits = bits.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        all.push(f64::from_bits(bits >> 1));
        all.push((bits % 10_000_000) as f64 / 997.0);
    }
    for t in all.into_iter().filter(|t| !t.is_nan()) {
        assert_eq!(super::whole(t).to_bits(), t.floor().to_bits(), "{t}");
    }
}

#[test]
fn a_tick_from_a_write_leaves_the_outer_tick_at_its_own_time() {
    // enough, and of two curves, to be eased before any is written
    let mut s = scheduler();
    for i in 0..3000 {
        let easing = if i % 2 == 0 { Easing::Linear } else { Easing::InQuad };
        let transition = Transition { duration: secs(10.0), easing, ..Transition::default() };
        s.animate(0.0, 100.0, transition, i);
    }
    s.clock.advance(secs(5.0));
    let mut seen = vec![0.0; 3000];
    let mut again = true;
    s.tick(|s, i, step| {
        if let Step::Value(v) = step {
            seen[i] = v;
        }
        if std::mem::take(&mut again) {
            s.clock.advance(secs(1.0));
            s.tick(|_, _, _| {});
        }
    });
    assert!((0..3000).all(|i| seen[i] == if i % 2 == 0 { 50.0 } else { 25.0 }));
}

#[test]
fn a_tick_from_a_write_that_takes_entries_out_ends_the_outer_one() {
    // a few, and enough to be eased before any is written; half of them end first
    for count in [10, 3000] {
        // the inner tick finds what the outer one is still to look at gone, and, when the
        // outer one is at the end of an animation, that very one too
        for first in [0.5, 2.0] {
            let mut s = scheduler();
            for i in 0..count {
                let duration = secs(if i % 2 == 1 { 1.0 } else { 9.0 });
                let easing = if i % 4 < 2 { Easing::Linear } else { Easing::InQuad };
                s.animate(0.0, 1.0, Transition { duration, easing, ..Transition::default() }, i);
            }
            s.clock.advance(secs(first));
            let mut again = true;
            let writes = s.tick(|s, _, _| {
                if std::mem::take(&mut again) {
                    s.clock.advance(secs(2.0));
                    s.tick(|_, _, _| {});
                }
            });
            assert_eq!(writes, 1);
            assert_eq!(s.active_count(), count / 2);
            assert!(s.has_continuous());
            // the ones that stay run on, and end in their time
            s.clock.advance(secs(10.0));
            assert_eq!(s.tick(|_, _, _| {}), count / 2);
            assert!(!s.has_continuous());
        }
    }
}
