//! Whether long work pays to be split over the shared threads, chosen while running from what
//! the same work took before: how fast a machine is, and how busy, no fixed size can know.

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
/// Split runs judged together: their parts may wait for a core, or not.
const JUDGED: u32 = 4;
/// Split runs before one is worked alone again, to know what that takes now.
const PROBE: u32 = 32;
/// The runs worked alone after splitting did not pay: the first time, and at most.
const REST: (u32, u32) = (16, 1024);

static CORES: LazyLock<usize> =
    LazyLock::new(|| std::thread::available_parallelism().map_or(1, |n| n.get()));

/// One kind of work, in units that each cost about the same.
#[derive(Clone, Debug)]
pub(crate) struct Split {
    /// What a unit takes one core, in picoseconds: the first guess until a run alone.
    cost: u64,
    measured: bool,
    split: bool,
    /// The split runs not yet judged, and the sum of what a unit of each took.
    runs: u32,
    spent: u64,
    /// Split runs left before one alone.
    probe: u32,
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
            measured: false,
            split: false,
            runs: 0,
            spent: 0,
            probe: 0,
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
        if let Some(wall) = self.timed(parts, work) {
            self.learn(units, parts, wall);
        }
    }

    /// [`Split::run`] for a choice several threads make: it is not held while they work.
    /// `cut` says afterwards that the work was left unfinished: how long it took then says
    /// nothing of what its units cost.
    pub(crate) fn run_shared(
        shared: &Mutex<Self>,
        units: usize,
        most: usize,
        work: &(dyn Fn(usize, usize) + Sync),
        cut: &dyn Fn() -> bool,
    ) {
        // nothing that can panic runs while it is held
        let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
        let (parts, chosen) = {
            let mut split = lock();
            (split.choose(units, most), split.clone())
        };
        if let Some(wall) = chosen.timed(parts, work)
            && !cut()
        {
            lock().learn(units, parts, wall);
        }
    }

    fn choose(&mut self, units: usize, most: usize) -> usize {
        #[cfg(test)]
        if let Some(parts) = self.fixed {
            return parts;
        }
        self.parts(units, most.min(*CORES))
    }

    /// Runs `parts` of them; how long the caller waited, when that says something.
    fn timed(&self, parts: usize, work: &(dyn Fn(usize, usize) + Sync)) -> Option<Duration> {
        #[cfg(test)]
        if self.fixed.is_some() {
            pool::run(parts, &|part| work(part, parts));
            return None;
        }
        let start = Instant::now();
        if parts == 1 {
            work(0, 1);
        } else if !pool::run(parts, &|part| work(part, parts)) {
            // with the threads taken it ran here, which says nothing about splitting it
            return None;
        }
        Some(start.elapsed())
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
        if self.probe == 0 {
            self.probe = PROBE;
            return 1;
        }
        self.probe -= 1;
        let parts = alone.as_nanos() / ENOUGH.as_nanos();
        usize::try_from(parts).unwrap_or(usize::MAX).clamp(2, most.min(MOST_PARTS))
    }

    /// Only what the caller waited counts: the parts' own times also hold the waits of a busy
    /// machine and two threads on one core, and say nothing of what one core would take.
    fn learn(&mut self, units: usize, parts: usize, wall: Duration) {
        // a run too short to say what a unit costs still says it costs no more than that
        let short = wall < SHORTEST;
        if units == 0 || (short && parts > 1) {
            return;
        }
        let sample = (wall.as_nanos() as u64).saturating_mul(1000) / units as u64;
        if parts == 1 {
            // One held up by another program counts as twice the cost at most, the first one
            // too: else it alone would start the threads, in the middle of a run of frames.
            let near = sample.min(self.cost.saturating_mul(2));
            // Without the short ones short work would learn from its held-up runs alone,
            // and nothing would bring its cost down again.
            if short && near >= self.cost {
                return;
            }
            self.cost = if self.measured { (self.cost * 3 + near) / 4 } else { near }.max(1);
            self.measured = true;
            return;
        }
        self.spent = self.spent.saturating_add(sample.min(self.cost.saturating_mul(4)));
        self.runs += 1;
        if self.runs < JUDGED {
            return;
        }
        // splitting has to win by an eighth: the other cores' time is not free
        if self.spent / u64::from(JUDGED) > self.cost - self.cost / 8 {
            self.rest = self.next_rest;
            self.next_rest = (self.next_rest * 2).min(REST.1);
        } else {
            self.next_rest = REST.0;
        }
        (self.runs, self.spent) = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// 1 ns a unit.
    const UNIT: u64 = 1000;

    fn learn(split: &mut Split, units: usize, parts: usize, wall: u64) {
        split.learn(units, parts, Duration::from_micros(wall));
    }

    #[test]
    fn splits_past_the_size_that_pays_and_stops_only_well_below_it() {
        let mut split = Split::new(UNIT);
        split.probe = u32::MAX;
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
    fn a_unit_costs_what_runs_alone_take_of_late() {
        let mut split = Split::new(UNIT);
        // the first one replaces the guess
        learn(&mut split, 100_000, 1, 50);
        assert_eq!(split.cost, UNIT / 2);
        learn(&mut split, 100_000, 1, 90);
        assert_eq!(split.cost, 600);
        // and one held up for long counts as twice the cost
        learn(&mut split, 100_000, 1, 100_000);
        assert_eq!(split.cost, 750);
        // a short one lowers the cost, which it is a ceiling of, and never raises it
        learn(&mut split, 1000, 1, 4);
        assert_eq!(split.cost, 750);
        learn(&mut split, 20_000, 1, 4);
        assert_eq!(split.cost, 612);
    }

    #[test]
    fn hold_ups_among_short_runs_never_split_them() {
        // the page under a modal: 1920 cells that take 3.8 µs
        let (mut split, short) = (Split::new(2 * UNIT), Duration::from_nanos(3800));
        for run in 1..=10_000 {
            assert_eq!(split.parts(1920, 8), 1, "run {run}");
            let held = run % 20 == 0;
            split.learn(1920, 1, if held { Duration::from_millis(1) } else { short });
        }
    }

    #[test]
    fn a_cost_pushed_too_high_comes_down_again() {
        let mut split = Split::new(200 * UNIT);
        for _ in 0..2000 {
            let parts = split.parts(1920, 8);
            split.learn(1920, parts, Duration::from_nanos(if parts > 1 { 30_000 } else { 3800 }));
        }
        assert_eq!(split.parts(1920, 8), 1);
        assert!(split.cost < 3 * UNIT, "{} ps a unit", split.cost);
    }

    #[test]
    fn a_first_run_held_up_does_not_split_short_work() {
        let mut split = Split::new(UNIT);
        // 20 µs of work that another program held up for a millisecond
        learn(&mut split, 20_000, 1, 1000);
        assert_eq!(split.cost, 2 * UNIT);
        // the second ask too: the first after a change to splitting is a run alone anyway
        assert_eq!([split.parts(20_000, 8), split.parts(20_000, 8)], [1, 1]);
    }

    #[test]
    fn what_splitting_pays_for_stays_split_with_a_run_alone_now_and_then() {
        let mut split = Split::new(UNIT);
        let units = 400_000;
        let mut alone = 0;
        for _ in 0..330 {
            let parts = split.parts(units, 8);
            alone += u32::from(parts == 1);
            learn(&mut split, units, parts, if parts == 1 { 400 } else { 100 });
        }
        assert_eq!(alone, 10);
        assert_eq!(split.rest, 0);
    }

    #[test]
    fn what_splitting_does_not_pay_for_is_worked_alone_for_longer_each_time() {
        let mut split = Split::new(UNIT);
        let units = 400_000;
        learn(&mut split, units, 1, 400);
        let judged = |split: &mut Split, wall| (0..4).for_each(|_| learn(split, units, 4, wall));
        let rested = |split: &mut Split| {
            split.probe = u32::MAX;
            (0..2000).take_while(|_| split.parts(units, 8) == 1).count()
        };
        // as long as alone, or a little less, is not worth the other cores
        judged(&mut split, 380);
        assert_eq!(rested(&mut split), 16);
        judged(&mut split, 900);
        assert_eq!(rested(&mut split), 32);
        // one that waited for a core among fast ones is made up for
        for wall in [100, 500, 100, 100] {
            learn(&mut split, units, 4, wall);
        }
        assert_eq!(rested(&mut split), 0);
        // and a later miss starts from the short rest again
        judged(&mut split, 900);
        assert_eq!(rested(&mut split), 16);
    }

    #[test]
    fn work_cut_short_teaches_nothing() {
        let split = Mutex::new(Split::new(UNIT));
        let work = |_, _| std::thread::sleep(Duration::from_micros(20));
        let run = |cut: bool| Split::run_shared(&split, 1_000_000, 1, &work, &|| cut);
        let learned = || {
            let split = split.lock().unwrap();
            (split.measured, split.cost)
        };
        run(true);
        assert_eq!(learned(), (false, UNIT));
        run(false);
        assert!(learned().0);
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
