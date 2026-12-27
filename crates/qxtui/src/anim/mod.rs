//! The one clock that changes values: transitions and periodic timers, all advanced by
//! [`Scheduler::tick`]. There are no timers of their own anywhere else.

mod eased;
mod sampler;
#[cfg(test)]
mod tests;

pub use eased::Eased;
pub use sampler::SmoothedSampler;

use std::time::{Duration, Instant};

/// Times are counted in steps of 100 ns, so a moment comes out the same wherever it is computed.
const STEP_NANOS: u128 = 100;
const STEPS_PER_SECOND: f64 = 1e7;

/// Where the time comes from. Tests move a virtual one by hand instead of sleeping.
#[derive(Clone, Copy, Debug)]
pub enum Clock {
    Real(Instant),
    Virtual(Duration),
}

impl Default for Clock {
    fn default() -> Self {
        Self::Real(Instant::now())
    }
}

impl Clock {
    pub fn now(&self) -> Duration {
        match *self {
            Self::Real(start) => start.elapsed(),
            Self::Virtual(now) => now,
        }
    }

    /// Moves a virtual clock on; a real one moves by itself.
    pub fn advance(&mut self, by: Duration) {
        if let Self::Virtual(now) = self {
            *now = now.saturating_add(by);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Easing {
    #[default]
    Linear,
    InQuad,
    OutQuad,
    InOutQuad,
    OutCubic,
    InOutCubic,
    OutBack,
}

impl Easing {
    /// `t` in 0..=1 to the eased value, which `OutBack` lets overshoot.
    pub fn apply(self, t: f32) -> f32 {
        let u = t - 1.0;
        match self {
            Self::Linear => t,
            Self::InQuad => t * t,
            Self::OutQuad => t * (2.0 - t),
            Self::InOutQuad if t < 0.5 => 2.0 * t * t,
            Self::InOutQuad => -1.0 + (4.0 - 2.0 * t) * t,
            Self::OutCubic => 1.0 + u * u * u,
            Self::InOutCubic if t < 0.5 => 4.0 * t * t * t,
            Self::InOutCubic => {
                let v = 2.0 - 2.0 * t;
                1.0 - v * v * v / 2.0
            }
            Self::OutBack => 1.0 + 2.70158 * u * u * u + 1.70158 * u * u,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    None,
    /// Again from the beginning.
    Loop,
    /// Back and forth.
    Reverse,
}

/// How a value goes from one end to the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transition {
    pub duration: Duration,
    pub easing: Easing,
    pub repeat: Repeat,
    pub delay: Duration,
}

/// Names a running animation or timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AnimId(u64);

/// What a tick brings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// A transition's value now.
    Value(f32),
    /// How many intervals of a timer have passed.
    Cycle(i64),
}

#[derive(Debug)]
enum Kind {
    Transition { from: f32, to: f32, easing: Easing, repeat: Repeat },
    Timer { last_cycle: i64 },
}

#[derive(Debug)]
struct Running<T> {
    id: AnimId,
    tag: T,
    kind: Kind,
    start: i64,
    delay: i64,
    duration: i64,
    cancelled: bool,
}

/// Everything that is animating. `T` says what a value is for; [`Scheduler::tick`] hands it
/// back with each step.
#[derive(Debug)]
pub struct Scheduler<T> {
    pub clock: Clock,
    running: Vec<Running<T>>,
    started: u64,
}

impl<T: Copy> Scheduler<T> {
    pub fn new(clock: Clock) -> Self {
        Self { clock, running: Vec::with_capacity(16), started: 0 }
    }

    /// Those running, the cancelled ones included until the next tick.
    pub fn active_count(&self) -> usize {
        self.running.len()
    }

    /// True while a transition runs: it needs a tick every frame. Without one the app can sleep
    /// until the next timer.
    pub fn has_continuous(&self) -> bool {
        self.running.iter().any(|r| !r.cancelled && matches!(r.kind, Kind::Transition { .. }))
    }

    /// The earliest moment a timer fires next.
    pub fn next_deadline(&self) -> Option<Duration> {
        self.running
            .iter()
            .filter_map(|r| {
                let Kind::Timer { last_cycle } = r.kind else { return None };
                let total = seconds(r.duration);
                if r.cancelled || total <= 0.0 {
                    return None;
                }
                let cycles = last_cycle.saturating_add(1) as f64 * total;
                Some(
                    r.start
                        .saturating_add(r.delay)
                        .saturating_add((cycles * STEPS_PER_SECOND) as i64),
                )
            })
            .min()
            .map(duration)
    }

    /// Takes a value from `from` to `to`. The last step is exactly `to`.
    pub fn animate(&mut self, from: f32, to: f32, transition: Transition, tag: T) -> AnimId {
        let Transition { duration, easing, repeat, delay } = transition;
        let kind = Kind::Transition { from, to, easing, repeat };
        self.start(tag, kind, steps(delay), steps(duration))
    }

    /// Ticks once per `interval` with the number of intervals passed.
    pub fn every(&mut self, interval: Duration, tag: T) -> AnimId {
        self.start(tag, Kind::Timer { last_cycle: 0 }, 0, steps(interval))
    }

    fn start(&mut self, tag: T, kind: Kind, delay: i64, duration: i64) -> AnimId {
        self.started += 1;
        let id = AnimId(self.started);
        let start = steps(self.clock.now());
        self.running.push(Running { id, tag, kind, start, delay, duration, cancelled: false });
        id
    }

    pub fn cancel(&mut self, id: AnimId) {
        if let Some(r) = self.running.iter_mut().find(|r| r.id == id) {
            r.cancelled = true;
        }
    }

    /// True once it has finished or was cancelled.
    pub fn is_completed(&self, id: AnimId) -> bool {
        !self.running.iter().any(|r| r.id == id && !r.cancelled)
    }

    /// Advances everything to the clock's time, handing each new value to `write`, which may
    /// start and cancel animations. Answers how many were written. Allocates nothing.
    pub fn tick(&mut self, mut write: impl FnMut(&mut Self, T, Step)) -> usize {
        let now = steps(self.clock.now());
        let mut writes = 0;
        // downwards, so that what `write` starts waits for the next tick and removing by
        // swapping with the last never passes one over
        for i in (0..self.running.len()).rev() {
            let r = &mut self.running[i];
            if r.cancelled {
                self.running.swap_remove(i);
                continue;
            }
            let elapsed = now.saturating_sub(r.start);
            if elapsed < r.delay {
                continue;
            }
            let elapsed = seconds(elapsed - r.delay);
            let mut total = seconds(r.duration);
            if total <= 0.0 {
                // a timer without an interval is never due
                if matches!(r.kind, Kind::Timer { .. }) {
                    continue;
                }
                // so small that any time passed at all is past the end
                total = f64::from_bits(1);
            }
            let tag = r.tag;
            match r.kind {
                Kind::Timer { ref mut last_cycle } => {
                    // the added bit: 0.1/0.1 can come out 0.99999…, losing the tick on the edge
                    let cycles = (elapsed / total + 1e-9).floor() as i64;
                    if cycles > *last_cycle {
                        *last_cycle = cycles;
                        write(self, tag, Step::Cycle(cycles));
                        writes += 1;
                    }
                }
                Kind::Transition { from, to, easing, repeat } => {
                    let mut t = elapsed / total;
                    if t >= 1.0 {
                        // a repeat of no length has nothing to repeat: it ends like any other
                        let repeat = if t.is_infinite() { Repeat::None } else { repeat };
                        match repeat {
                            Repeat::None => {
                                write(self, tag, Step::Value(to));
                                writes += 1;
                                self.running.swap_remove(i);
                                continue;
                            }
                            Repeat::Loop => t -= t.floor(),
                            Repeat::Reverse => {
                                let cycle = t.floor();
                                let part = t - cycle;
                                t = if cycle as i64 % 2 == 0 { part } else { 1.0 - part };
                            }
                        }
                    }
                    let value = from + (to - from) * easing.apply(t as f32);
                    write(self, tag, Step::Value(value));
                    writes += 1;
                }
            }
        }
        writes
    }
}

/// Saturating: a time past the end of the counter is the end.
fn steps(d: Duration) -> i64 {
    i64::try_from(d.as_nanos() / STEP_NANOS).unwrap_or(i64::MAX)
}

fn duration(steps: i64) -> Duration {
    let steps = u64::try_from(steps).unwrap_or(0);
    let per_second = 10_000_000;
    Duration::new(steps / per_second, (steps % per_second) as u32 * 100)
}

fn seconds(steps: i64) -> f64 {
    steps as f64 / STEPS_PER_SECOND
}
