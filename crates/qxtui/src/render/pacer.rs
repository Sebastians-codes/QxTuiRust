//! Holds the frame loop to its rate, and keeps the statistics of how long frames took.

use std::time::{Duration, Instant};

const HISTORY: usize = 240;
/// Budgets at or below this are paced by spinning alone: a sleep overshoots by more than such
/// a budget can bear.
const SPIN_ONLY_MS: f64 = 8.0;
/// How long before the deadline sleeping stops, at most.
const SPIN_MARGIN_MS: f64 = 2.0;
/// The sleep is taken in pieces this long, so that a resize is noticed within one.
const SLICE: Duration = Duration::from_millis(1);

/// The time the pacer lives by.
pub trait Time {
    /// Since any fixed point.
    fn now(&mut self) -> Duration;
    fn sleep(&mut self, time: Duration);
    /// One turn of a busy wait.
    fn spin(&mut self);
}

/// The machine's.
#[derive(Clone, Copy, Debug)]
pub struct SystemTime(Instant);

impl Default for SystemTime {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Time for SystemTime {
    fn now(&mut self) -> Duration {
        self.0.elapsed()
    }

    fn sleep(&mut self, time: Duration) {
        std::thread::sleep(time);
    }

    fn spin(&mut self) {
        std::hint::spin_loop();
    }
}

pub struct FramePacer<T: Time = SystemTime> {
    time: T,
    rate: f64,
    budget: Duration,
    last_frame: Duration,
    work_ms: [f64; HISTORY],
    frames: u64,
    fps: f64,
    window_start: Duration,
    window_frames: u32,
}

impl FramePacer {
    /// `None` for a rate that is not a positive number.
    pub fn new(rate: f64) -> Option<Self> {
        Self::with_time(rate, SystemTime::default())
    }
}

impl<T: Time> FramePacer<T> {
    pub fn with_time(rate: f64, time: T) -> Option<Self> {
        let mut pacer = Self {
            time,
            rate: 0.0,
            budget: Duration::ZERO,
            last_frame: Duration::ZERO,
            work_ms: [0.0; HISTORY],
            frames: 0,
            fps: 0.0,
            window_start: Duration::ZERO,
            window_frames: 0,
        };
        pacer.set_target(rate).then_some(pacer)
    }

    /// Changes the rate, in frames a second, and starts a clean budget. A rate that is not a
    /// positive finite number changes nothing and answers false.
    pub fn set_target(&mut self, rate: f64) -> bool {
        if !(rate > 0.0 && rate.is_finite()) {
            return false;
        }
        self.rate = rate;
        // a rate near zero has a budget beyond any duration
        self.budget = Duration::try_from_secs_f64(rate.recip()).unwrap_or(Duration::MAX);
        self.last_frame = self.time.now();
        true
    }

    /// The exact rate paced to; a screen's own refresh rate is rarely a whole number.
    pub fn target_rate(&self) -> f64 {
        self.rate
    }

    /// The rate rounded, at least 1.
    pub fn target_fps(&self) -> i32 {
        (self.rate.round_ties_even() as i32).max(1)
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Records how long a frame's work took and waits out the rest of its budget. A frame
    /// that overran is not made up for. `wake` ends the wait early: after a resize the
    /// repaint should not sit out the budget.
    pub fn pace(&mut self, work_ms: f64, mut wake: impl FnMut() -> bool) {
        self.record(work_ms);
        let now = self.time.now();
        let budget_ms = millis(self.budget);
        let remaining_ms = budget_ms - millis(now.saturating_sub(self.last_frame));
        // the margin grows with the budget: at 60 fps the full one would burn a tenth of a
        // core spinning
        let margin_ms = SPIN_MARGIN_MS.min(budget_ms * 0.15);
        if budget_ms > SPIN_ONLY_MS && remaining_ms > margin_ms + 1.0 {
            let sleep = Duration::try_from_secs_f64((remaining_ms - margin_ms) / 1000.0);
            let until = now.saturating_add(sleep.unwrap_or(Duration::MAX));
            while self.time.now() < until {
                if wake() {
                    self.last_frame = self.time.now();
                    return;
                }
                self.time.sleep(SLICE);
            }
        }
        let deadline = self.last_frame.saturating_add(self.budget);
        while self.time.now() < deadline && !wake() {
            self.time.spin();
        }
        self.last_frame = self.time.now();
    }

    /// [`pace`](Self::pace) for a frame whose time is known: waits for `time`, whatever the
    /// rate is, and never spins. That is for a screen's own beat: a frame begun a little after
    /// it still has nearly all of the refresh.
    pub fn rest(&mut self, work_ms: f64, time: Duration, mut wake: impl FnMut() -> bool) {
        self.record(work_ms);
        let mut now = self.time.now();
        let until = now.saturating_add(time);
        while now < until && !wake() {
            self.time.sleep(SLICE.min(until - now));
            now = self.time.now();
        }
        self.last_frame = now;
    }

    fn record(&mut self, work_ms: f64) {
        self.work_ms[(self.frames % HISTORY as u64) as usize] = work_ms;
        self.frames += 1;
    }

    /// Called as each frame starts, for [`fps`](Self::fps).
    pub fn mark_fps_sample(&mut self) {
        self.window_frames += 1;
        let span = self.time.now().saturating_sub(self.window_start).as_secs_f64();
        if span >= 0.5 {
            self.fps = f64::from(self.window_frames) / span;
            self.window_frames = 0;
            self.window_start = self.time.now();
        }
    }

    /// The rate measured over the last half second that ended.
    pub fn fps(&self) -> f64 {
        self.fps
    }

    /// The rate of the window still open.
    pub fn actual_fps(&mut self) -> f64 {
        let span = self.time.now().saturating_sub(self.window_start).as_secs_f64();
        f64::from(self.window_frames) / span.max(1e-9)
    }

    pub fn frame_time_p50_ms(&self) -> f64 {
        self.percentile(0.50)
    }

    pub fn frame_time_p99_ms(&self) -> f64 {
        self.percentile(0.99)
    }

    fn percentile(&self, p: f64) -> f64 {
        let count = self.frames.min(HISTORY as u64) as usize;
        if count == 0 {
            return 0.0;
        }
        let mut sorted = self.work_ms;
        let at = ((p * count as f64) as usize).min(count - 1);
        *sorted[..count].select_nth_unstable_by(at, f64::total_cmp).1
    }
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Time that only passes when the pacer waits, its sleeps late by `overshoot`.
    #[derive(Default)]
    struct Fake {
        now: Duration,
        overshoot: Duration,
        slept: Duration,
        spun: Duration,
    }

    impl Time for &mut Fake {
        fn now(&mut self) -> Duration {
            self.now
        }

        fn sleep(&mut self, time: Duration) {
            self.now += time + self.overshoot;
            self.slept += time;
        }

        fn spin(&mut self) {
            self.now += Duration::from_micros(1);
            self.spun += Duration::from_micros(1);
        }
    }

    fn run(rate: f64, frames: u32, work_ms: f64, fake: &mut Fake) -> f64 {
        let start = fake.now;
        let mut pacer = FramePacer::with_time(rate, fake).unwrap();
        for _ in 0..frames {
            pacer.pace(work_ms, || false);
        }
        millis(pacer.time.now - start)
    }

    #[test]
    fn high_target_holds_rate_within_tolerance() {
        let mut fake = Fake { overshoot: Duration::from_millis(3), ..Fake::default() };
        let elapsed = run(240.0, 240, 0.1, &mut fake);
        assert!((elapsed - 1000.0).abs() < 2.0, "{elapsed}");
        assert_eq!(fake.slept, Duration::ZERO, "a budget this small is spun");
    }

    #[test]
    fn low_target_sleeps_and_still_holds_rate() {
        let mut fake = Fake { overshoot: Duration::from_micros(100), ..Fake::default() };
        let elapsed = run(60.0, 60, 0.1, &mut fake);
        assert!((elapsed - 1000.0).abs() < 2.0, "{elapsed}");
        assert!(fake.slept > Duration::from_millis(600), "{:?}", fake.slept);
        assert!(fake.spun < Duration::from_millis(200), "{:?}", fake.spun);
    }

    #[test]
    fn a_time_that_is_known_is_waited_for_whatever_the_rate_and_without_spinning() {
        let overshoot = Duration::from_micros(80);
        let mut fake = Fake { overshoot, ..Fake::default() };
        let mut pacer = FramePacer::with_time(1.0, &mut fake).unwrap();
        for time in [4_166_667, 1, 0, 16_666_667].map(Duration::from_nanos) {
            let began = pacer.time.now;
            pacer.rest(0.1, time, || false);
            let late = pacer.time.now - began - time;
            assert!(late <= overshoot, "{time:?}: {late:?}");
        }
        assert_eq!((pacer.frames(), pacer.time.spun), (4, Duration::ZERO));
        // a resize ends it
        let began = pacer.time.now;
        let mut looks = 0;
        pacer.rest(0.1, Duration::from_secs(1), || {
            looks += 1;
            looks == 5
        });
        assert!(pacer.time.now - began < Duration::from_millis(5));
        // and the budget of the next at the app's own rate starts there
        let began = pacer.time.now;
        assert!(pacer.set_target(100.0));
        pacer.rest(0.1, Duration::from_millis(3), || false);
        pacer.pace(0.1, || false);
        let both = millis(pacer.time.now - began);
        assert!((both - 13.0).abs() < 0.5, "{both}");
    }

    #[test]
    fn overrun_frames_never_queue_and_the_next_starts_at_once() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(240.0, &mut fake).unwrap();
        for _ in 0..10 {
            // each frame takes longer than its budget
            pacer.time.now += Duration::from_millis(20);
            let before = pacer.time.now;
            pacer.pace(20.0, || false);
            assert_eq!(pacer.time.now, before);
        }
    }

    #[test]
    fn a_wake_ends_the_sleep_and_starts_a_new_budget() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(10.0, &mut fake).unwrap();
        let mut asked = 0;
        pacer.pace(0.1, || {
            asked += 1;
            asked > 5
        });
        assert_eq!(pacer.time.now, Duration::from_millis(5));
        pacer.pace(0.1, || false);
        assert!(pacer.time.now >= Duration::from_millis(105));
    }

    #[test]
    fn a_wake_ends_the_spin() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(240.0, &mut fake).unwrap();
        pacer.pace(0.1, || true);
        assert_eq!(pacer.time.now, Duration::ZERO);
    }

    #[test]
    fn stats_percentiles_track_recorded_work() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(1000.0, &mut fake).unwrap();
        for i in 0..100 {
            pacer.pace(if i < 99 { 1.0 } else { 50.0 }, || false);
        }
        assert_eq!(pacer.frame_time_p50_ms(), 1.0);
        assert_eq!(pacer.frame_time_p99_ms(), 50.0);
    }

    #[test]
    fn set_target_changes_pace_immediately() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(240.0, &mut fake).unwrap();
        assert_eq!(pacer.target_fps(), 240);
        assert!(pacer.set_target(60.0));
        assert_eq!(pacer.target_fps(), 60);
        for _ in 0..30 {
            pacer.pace(0.1, || false);
        }
        let elapsed = millis(pacer.time.now);
        assert!((elapsed - 500.0).abs() < 2.0, "{elapsed}");
    }

    #[test]
    fn set_target_rejects_non_positive() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(60.0, &mut fake).unwrap();
        for rate in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            assert!(!pacer.set_target(rate), "{rate}");
        }
        assert_eq!(pacer.target_fps(), 60);
        assert!(FramePacer::new(0.0).is_none());
    }

    #[test]
    fn fps_is_measured_over_half_seconds() {
        let mut fake = Fake::default();
        let mut pacer = FramePacer::with_time(100.0, &mut fake).unwrap();
        for _ in 0..60 {
            pacer.mark_fps_sample();
            pacer.pace(0.1, || false);
        }
        assert!((pacer.fps() - 100.0).abs() < 2.5, "{}", pacer.fps());
        assert!((pacer.actual_fps() - 100.0).abs() < 15.0, "{}", pacer.actual_fps());
    }
}
