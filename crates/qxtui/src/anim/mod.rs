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
    // `seconds(duration)`, or the least there is where that is nothing
    total: f64,
    cancelled: bool,
    // no write is due before this: see `not_before`, and the earliest time for a transition
    wake: i64,
}

impl<T> Running<T> {
    /// A time before which a timer cannot fire, so that the exact sum need not be done until
    /// then: a little early, more than the sum in floating point can be off by.
    fn not_before(&self) -> i64 {
        let Kind::Timer { last_cycle } = self.kind else { return i64::MIN };
        if self.duration <= 0 {
            return i64::MAX;
        }
        let due = last_cycle.saturating_add(1).saturating_mul(self.duration);
        let slack = due / 1_000_000 + self.duration / 1_000_000 + 2;
        self.start.saturating_add(self.delay).saturating_add(due - slack)
    }
}

/// Everything that is animating. `T` says what a value is for; [`Scheduler::tick`] hands it
/// back with each step.
#[derive(Debug)]
pub struct Scheduler<T> {
    pub clock: Clock,
    running: Vec<Running<T>>,
    started: u64,
    // the step being written is its transition's last
    ending: bool,
    // what lets a frame with nothing to do cost nothing, however many timers wait: the
    // transitions not cancelled, the entries to take out, and no timer due before `quiet`
    transitions: usize,
    cancelled: usize,
    quiet: i64,
    // the next deadline, until a timer starts, fires or is cancelled
    deadline: std::cell::Cell<Option<Option<i64>>>,
    ticks: u64,
    // the tick that last took an entry out: an older one, back from its `write`, sees by it
    // that its places have moved
    removed_in: u64,
}

impl<T: Copy> Scheduler<T> {
    pub fn new(clock: Clock) -> Self {
        Self {
            clock,
            running: Vec::with_capacity(16),
            started: 0,
            ending: false,
            transitions: 0,
            cancelled: 0,
            quiet: i64::MAX,
            deadline: std::cell::Cell::new(None),
            ticks: 0,
            removed_in: 0,
        }
    }

    /// Those running, the cancelled ones included until the next tick.
    pub fn active_count(&self) -> usize {
        self.running.len()
    }

    /// True while a transition runs: it needs a tick every frame. Without one the app can sleep
    /// until the next timer.
    pub fn has_continuous(&self) -> bool {
        self.transitions > 0
    }

    /// The earliest moment a timer fires next.
    pub fn next_deadline(&self) -> Option<Duration> {
        let next = self.deadline.get().unwrap_or_else(|| {
            let next = self.earliest();
            self.deadline.set(Some(next));
            next
        });
        next.map(duration)
    }

    /// When the first of the transitions that end does so.
    pub fn next_end(&self) -> Option<Duration> {
        let ends = self.running.iter().filter(|r| !r.cancelled).filter_map(|r| {
            let Kind::Transition { repeat, .. } = r.kind else { return None };
            let ends = repeat == Repeat::None || r.duration <= 0;
            ends.then(|| r.start.saturating_add(r.delay).saturating_add(r.duration))
        });
        ends.min().map(duration)
    }

    fn earliest(&self) -> Option<i64> {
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
        let total = if duration > 0 { seconds(duration) } else { f64::from_bits(1) };
        let mut running = Running {
            id,
            tag,
            kind,
            start,
            delay,
            duration,
            total,
            cancelled: false,
            wake: i64::MIN,
        };
        if matches!(running.kind, Kind::Transition { .. }) {
            self.transitions += 1;
        } else {
            running.wake = running.not_before();
            self.quiet = self.quiet.min(running.wake);
            self.deadline.set(None);
        }
        self.running.push(running);
        id
    }

    pub fn cancel(&mut self, id: AnimId) {
        if let Some(r) = self.running.iter_mut().find(|r| r.id == id && !r.cancelled) {
            r.cancelled = true;
            self.cancelled += 1;
            if matches!(r.kind, Kind::Transition { .. }) {
                self.transitions -= 1;
            } else {
                self.deadline.set(None);
            }
        }
    }

    /// [`Scheduler::cancel`] for all whose tag `gone` says so of, in one pass.
    pub fn cancel_if(&mut self, mut gone: impl FnMut(T) -> bool) {
        for r in self.running.iter_mut().filter(|r| !r.cancelled) {
            if gone(r.tag) {
                r.cancelled = true;
                self.cancelled += 1;
                if matches!(r.kind, Kind::Transition { .. }) {
                    self.transitions -= 1;
                } else {
                    self.deadline.set(None);
                }
            }
        }
    }

    /// While [`Scheduler::tick`] writes a step: whether it is the last of its transition.
    pub fn ending(&self) -> bool {
        self.ending
    }

    /// True once it has finished or was cancelled.
    pub fn is_completed(&self, id: AnimId) -> bool {
        !self.running.iter().any(|r| r.id == id && !r.cancelled)
    }

    /// Advances everything to the clock's time, handing each new value to `write`, which may
    /// start and cancel animations. Answers how many were written. Allocates nothing.
    ///
    /// A `write` may tick too. Where that takes anything out, it has brought all the rest up to
    /// a later time as well, and the outer tick ends there.
    pub fn tick(&mut self, mut write: impl FnMut(&mut Self, T, Step)) -> usize {
        let now = steps(self.clock.now());
        if self.transitions == 0 && self.cancelled == 0 && now < self.quiet {
            return 0;
        }
        // gathered anew from what stays, and from what `write` starts
        self.quiet = i64::MAX;
        self.ticks += 1;
        let tick = self.ticks;
        let mut writes = 0;
        // downwards, so that what `write` starts waits for the next tick and removing by
        // swapping with the last never passes one over
        for i in (0..self.running.len()).rev() {
            let r = &mut self.running[i];
            if r.cancelled {
                self.cancelled -= 1;
                self.running.swap_remove(i);
                self.removed_in = tick;
                continue;
            }
            // one that may be due holds `quiet` back, so the next tick looks again
            if r.wake != i64::MIN {
                self.quiet = self.quiet.min(r.wake);
                if now < r.wake {
                    continue;
                }
            }
            let elapsed = now.saturating_sub(r.start);
            if elapsed < r.delay {
                continue;
            }
            let elapsed = seconds(elapsed - r.delay);
            // a timer without an interval is never due
            if r.duration <= 0 && matches!(r.kind, Kind::Timer { .. }) {
                continue;
            }
            let total = r.total;
            let tag = r.tag;
            match r.kind {
                Kind::Timer { ref mut last_cycle } => {
                    // the added bit: 0.1/0.1 can come out 0.99999…, losing the tick on the edge
                    let cycles = (elapsed / total + 1e-9).floor() as i64;
                    let fired = cycles > *last_cycle;
                    if fired {
                        *last_cycle = cycles;
                    }
                    // before `write`, which may cancel it or start others
                    r.wake = r.not_before();
                    if fired {
                        self.deadline.set(None);
                        write(self, tag, Step::Cycle(cycles));
                        writes += 1;
                        if self.moved_under(tick) {
                            break;
                        }
                    }
                }
                Kind::Transition { from, to, easing, repeat } => {
                    let mut t = elapsed / total;
                    if t >= 1.0 {
                        // a repeat of no length has nothing to repeat: it ends like any other
                        let repeat = if t.is_infinite() { Repeat::None } else { repeat };
                        match repeat {
                            Repeat::None => {
                                self.ending = true;
                                write(self, tag, Step::Value(to));
                                self.ending = false;
                                writes += 1;
                                if self.moved_under(tick) {
                                    break;
                                }
                                self.finished(i, tick);
                                continue;
                            }
                            Repeat::Loop => t -= whole(t),
                            Repeat::Reverse => {
                                let cycle = whole(t);
                                let part = t - cycle;
                                t = if cycle as i64 % 2 == 0 { part } else { 1.0 - part };
                            }
                        }
                    }
                    let value = from + (to - from) * easing.apply(t as f32);
                    write(self, tag, Step::Value(value));
                    writes += 1;
                    if self.moved_under(tick) {
                        break;
                    }
                }
            }
        }
        writes
    }

    /// Whether a tick started from a `write` of tick number `tick` took an entry out: what
    /// that tick has not come to yet is no longer where it was.
    #[inline]
    fn moved_under(&self, tick: u64) -> bool {
        self.ticks != tick && self.removed_in > tick
    }

    /// Takes out the transition at `i`, whose last value is written.
    fn finished(&mut self, i: usize, tick: u64) {
        self.removed_in = tick;
        // `write` may have cancelled it, which counted it already
        if self.running.swap_remove(i).cancelled {
            self.cancelled -= 1;
        } else {
            self.transitions -= 1;
        }
    }
}

/// `floor` for a number not below zero, inline: without SSE4.1 it is a call, and every
/// repeating animation makes it on every frame.
fn whole(t: f64) -> f64 {
    // from 2^52 on every number is whole
    if t < (1u64 << 52) as f64 { t as i64 as f64 } else { t }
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
