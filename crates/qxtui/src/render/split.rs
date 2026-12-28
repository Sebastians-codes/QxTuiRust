//! Whether long work pays to be split over the shared threads, chosen while running from what
//! the same work took before: how fast a machine is, and how busy, no fixed size can know.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::pool;

/// Work for one core this long is worth waking threads for: waking and joining them takes some
/// tens of microseconds. Once split it stays so down to [`ENOUGH`], so that it doesn't go back
/// and forth about one size.
const WORTH: Duration = Duration::from_micros(200);
/// Below this it is one core's again; and no part is made to be smaller.
const ENOUGH: Duration = Duration::from_micros(100);
pub(crate) const MOST_PARTS: usize = 8;
/// A shorter run says more about the cost of a call than of a unit.
const SHORTEST: Duration = Duration::from_micros(5);
/// The runs worked alone after splitting did not pay: the first time, and at most.
const REST: (u32, u32) = (16, 1024);

static CORES: LazyLock<usize> =
    LazyLock::new(|| std::thread::available_parallelism().map_or(1, |n| n.get()));

/// A run: the parts' times added up, and what the caller waited.
struct Took {
    parts: usize,
    busy: Duration,
    wall: Duration,
}

/// One kind of work, in units that each cost about the same.
#[derive(Clone, Debug)]
pub(crate) struct Split {
    /// What a unit takes one core, in picoseconds.
    cost: u64,
    split: bool,
    /// The last split run took longer than one core would have.
    missed: bool,
    /// Runs left to work alone.
    rest: u32,
    next_rest: u32,
    /// The parts, whatever the work and the machine: for tests.
    #[cfg(test)]
    pub(crate) fixed: Option<usize>,
}

impl Split {
    /// `cost` is the first guess of a unit's, in picoseconds.
    pub(crate) const fn new(cost: u64) -> Self {
        Self {
            cost,
            split: false,
            missed: false,
            rest: 0,
            next_rest: REST.0,
            #[cfg(test)]
            fixed: None,
        }
    }

    /// Calls `work` with each part and the number of parts, at most `most` of them, on as
    /// many cores as pay for `units`.
    pub(crate) fn run(&mut self, units: usize, most: usize, work: &(dyn Fn(usize, usize) + Sync)) {
        let parts = self.choose(units, most);
        if let Some(took) = self.timed(parts, work) {
            self.learn(units, took);
        }
    }

    /// [`Split::run`] for a choice several threads make: it is not held while they work.
    pub(crate) fn run_shared(
        shared: &Mutex<Self>,
        units: usize,
        most: usize,
        work: &(dyn Fn(usize, usize) + Sync),
    ) {
        // nothing that can panic runs while it is held
        let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
        let (parts, chosen) = {
            let mut split = lock();
            (split.choose(units, most), split.clone())
        };
        if let Some(took) = chosen.timed(parts, work) {
            lock().learn(units, took);
        }
    }

    fn choose(&mut self, units: usize, most: usize) -> usize {
        #[cfg(test)]
        if let Some(parts) = self.fixed {
            return parts;
        }
        self.parts(units, most.min(*CORES))
    }

    /// Runs `parts` of them; how long it took, when that says something.
    fn timed(&self, parts: usize, work: &(dyn Fn(usize, usize) + Sync)) -> Option<Took> {
        #[cfg(test)]
        if self.fixed.is_some() {
            pool::run(parts, &|part| work(part, parts));
            return None;
        }
        let start = Instant::now();
        if parts == 1 {
            work(0, 1);
            let wall = start.elapsed();
            return Some(Took { parts, busy: wall, wall });
        }
        let busy = AtomicU64::new(0);
        let got = pool::run(parts, &|part| {
            let start = Instant::now();
            work(part, parts);
            busy.fetch_add(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
        });
        // with the threads taken it ran here, which says nothing about splitting it
        got.then(|| Took {
            parts,
            busy: Duration::from_nanos(busy.into_inner()),
            wall: start.elapsed(),
        })
    }

    /// What one core would take.
    fn alone(&self, units: usize) -> Duration {
        Duration::from_nanos((units as u64).saturating_mul(self.cost) / 1000)
    }

    fn parts(&mut self, units: usize, most: usize) -> usize {
        let alone = self.alone(units);
        if alone > WORTH {
            self.split = true;
        } else if alone < ENOUGH {
            self.split = false;
        }
        if !self.split || most < 2 {
            return 1;
        }
        if self.rest > 0 {
            self.rest -= 1;
            return 1;
        }
        let parts = alone.as_nanos() / ENOUGH.as_nanos();
        usize::try_from(parts).unwrap_or(usize::MAX).clamp(2, most.min(MOST_PARTS))
    }

    fn learn(&mut self, units: usize, Took { parts, busy, wall }: Took) {
        if units == 0 || busy < SHORTEST {
            return;
        }
        // two misses on end: one can be a thread's start, or another program's turn
        if parts > 1 {
            let missed = wall > self.alone(units);
            if missed && self.missed {
                self.rest = self.next_rest;
                self.next_rest = (self.next_rest * 2).min(REST.1);
            } else if !missed {
                self.next_rest = REST.0;
            }
            self.missed = missed;
        }
        let sample = (busy.as_nanos() as u64).saturating_mul(1000) / units as u64;
        // a busy machine and two threads on one core only ever add time: believe a low sample
        // at once, a high one by little
        self.cost = if sample < self.cost {
            self.cost.midpoint(sample)
        } else {
            self.cost + (sample - self.cost).min(self.cost / 16)
        }
        .max(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 ns a unit.
    const UNIT: u64 = 1000;

    fn micros(n: u64) -> Duration {
        Duration::from_micros(n)
    }

    fn learn(split: &mut Split, units: usize, parts: usize, busy: u64, wall: u64) {
        split.learn(units, Took { parts, busy: micros(busy), wall: micros(wall) });
    }

    #[test]
    fn splits_past_the_size_that_pays_and_stops_only_well_below_it() {
        let mut split = Split::new(UNIT);
        let mut parts = |units| split.parts(units, 8);
        assert_eq!(parts(150_000), 1);
        assert_eq!(parts(250_000), 2);
        // about one size it stays as it is
        assert_eq!(parts(150_000), 2);
        assert_eq!(parts(99_000), 1);
        assert_eq!(parts(150_000), 1);
        assert_eq!(parts(450_000), 4);
        assert_eq!(parts(5_000_000), 8);
        assert_eq!(split.parts(5_000_000, 3), 3);
        assert_eq!(split.parts(5_000_000, 1), 1);
    }

    #[test]
    fn a_slow_sample_counts_for_little_and_a_fast_one_at_once() {
        let mut split = Split::new(UNIT);
        learn(&mut split, 100_000, 1, 1000, 1000);
        assert_eq!(split.cost, UNIT + UNIT / 16);
        learn(&mut split, 100_000, 1, 10, 10);
        assert_eq!(split.cost, (UNIT + UNIT / 16 + 100) / 2);
        let before = split.cost;
        learn(&mut split, 100_000, 1, 4, 4);
        assert_eq!(split.cost, before);
    }

    #[test]
    fn what_splitting_does_not_pay_for_is_worked_alone_for_longer_each_time() {
        let mut split = Split::new(UNIT);
        let units = 400_000;
        // each part's core is shared: the parts add up to the work, but take turns
        let miss = |split: &mut Split| learn(split, units, 4, 400, 500);
        miss(&mut split);
        assert_eq!(split.parts(units, 8), 4);
        miss(&mut split);
        for _ in 0..16 {
            assert_eq!(split.parts(units, 8), 1);
        }
        assert_eq!(split.parts(units, 8), 4);
        miss(&mut split);
        assert_eq!((0..100).filter(|_| split.parts(units, 8) == 1).count(), 32);
        // once it pays again, a later miss starts from the short rest
        learn(&mut split, units, 4, 400, 120);
        miss(&mut split);
        miss(&mut split);
        assert_eq!((0..100).filter(|_| split.parts(units, 8) == 1).count(), 16);
    }

    #[test]
    fn parts_add_up_to_no_more_than_the_work_leave_the_choice_where_it_is() {
        let mut split = Split::new(UNIT);
        // two threads on each core: every part takes 1.6 times as long
        for _ in 0..200 {
            let parts = split.parts(400_000, 8);
            assert!(parts > 1);
            learn(&mut split, 400_000, parts, 640, 100);
        }
    }

    #[test]
    fn every_part_is_run_once() {
        let mut split = Split::new(UNIT);
        split.fixed = Some(5);
        let ran = AtomicU64::new(0);
        split.run(10, 8, &|part, parts| {
            assert_eq!(parts, 5);
            ran.fetch_add(1 << part, Ordering::Relaxed);
        });
        assert_eq!(ran.into_inner(), 0b11111);
    }
}
