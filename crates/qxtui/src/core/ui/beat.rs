//! When a frame begins that follows another, where the terminal says when it shows them.

use crate::terminal::pictures::cells::Beat;

/// Between the end of a frame as long as the longest and the moment the terminal takes it, at
/// least: what it needs to hear of it, and what frames and refreshes differ by from one to the
/// next.
const MARGIN: u64 = 1_000_000;

/// What the margin grows by with a frame that wasn't shown when it was to be, though it was
/// short: something came late that can't be seen from here, as on a busy machine.
const MISSED: u64 = 1_000_000;

/// What it shrinks by with one that was: 500 of them take back what one missed has added, so
/// on a machine that stays busy one in 500 is missed to find out how much it takes.
const MET: u64 = MISSED / 500;

/// What a frame that was missed counts for against beginning late; one that wasn't takes 1 away.
const WEIGHT: u32 = 250;

/// From here on frames begin at the refreshes for a while: four were missed among a hundred, or
/// for long more than one in [`WEIGHT`]. Then no margin helps, or finding it costs too much.
const TOO_MANY: u32 = 900;

/// For how many frames they do so at least the first time and at most any time. It is twice as
/// many each time it was of no use, so that what a trial costs is soon next to nothing.
const REST: [u32; 2] = [1000, 8000];

/// How many frames before the last one the one may lie that the terminal says now it skipped, and
/// the long one that was to blame.
const TOLD: u32 = 4;

/// How many frames the longest is looked for in. It counts for as many after it at least and
/// for twice as many at most, and then no more.
const STRETCH: u32 = 32;

/// Begins frames as late as they can be and still be there when the terminal takes them: what
/// the user does while something moves is seen the sooner. All in nanoseconds of the clock that
/// doesn't jump.
pub(super) struct Timing {
    /// Of the frame that comes next, or runs.
    plan: Option<Plan>,
    /// How long the longest frame took in the stretch before this one and so far in this one,
    /// from when it was to begin until the terminal had it. A late sleep counts, and another
    /// app's frame that went first.
    longest: [u64; 2],
    /// The frames of this stretch.
    frames: u32,
    margin: u64,
    /// What speaks against beginning late: more with each frame that is missed.
    against: u32,
    /// Frames begin at the refreshes, until nothing speaks against beginning late any more.
    resting: bool,
    /// For how many frames the next time.
    rest: u32,
    /// How often the terminal had skipped a frame when the last one ended.
    skipped: u64,
    /// How many frames in a row now took less than half a refresh.
    short: u32,
}

struct Plan {
    begins: u64,
    /// When the terminal takes it.
    taken: u64,
    /// When it was to take the one before, if whether it did says something of the margin.
    before: Option<u64>,
}

impl Default for Timing {
    fn default() -> Self {
        // as after one that was missed: nothing is known of the machine yet
        Self {
            plan: None,
            longest: [0; 2],
            frames: 0,
            margin: MARGIN + MISSED,
            against: 0,
            resting: false,
            rest: REST[0],
            skipped: 0,
            short: 0,
        }
    }
}

impl Timing {
    /// No frame follows this one, or not at a time the terminal says.
    pub fn stop(&mut self) {
        (self.plan, self.short) = (None, 0);
    }

    /// When the frame is to begin that follows one from `began` until `now`.
    pub fn next(&mut self, beat: Beat, began: u64, now: u64) -> u64 {
        if beat.lead == 0 {
            self.stop();
            return beat.after(began);
        }
        let half = beat.refresh / 2;
        let plan = self.plan.take();
        let from = plan.as_ref().map_or(began, |plan| plan.begins.min(began));
        let took = now.saturating_sub(from);
        self.count(took);
        self.short = if took < half { self.short.saturating_add(1) } else { 0 };
        let skipped = std::mem::replace(&mut self.skipped, beat.skipped) != beat.skipped;
        let mut missed = false;
        if self.resting {
            // that it showed the last one it may be saying just now; that it skipped one is
            // certain. After a long one it always does, however early that began
            self.weigh(skipped && self.short > TOLD);
            self.against = self.against.min(REST[1]);
            self.resting = self.against > 0;
        } else if let Some(before) = plan.as_ref().and_then(|plan| plan.before) {
            // sooner the terminal may not have had the time to say so, and a frame that ends by
            // then has more room than it needs
            missed = beat.unseen > 1 && now > before.saturating_add(half / 2);
            self.margin = if missed { self.margin + MISSED } else { self.margin - MET };
            self.weigh(missed);
            if self.against >= TOO_MANY {
                // and then all the margin there is
                (self.resting, self.against, self.margin) = (true, self.rest, half);
                self.rest = (2 * self.rest).min(REST[1]);
            }
        }
        // half a refresh: what misses one even so doesn't do so for want of time
        self.margin = self.margin.min(half).max(MARGIN);
        if self.margin == MARGIN && MARGIN < half {
            self.rest = REST[0];
        }
        // a frame each time, also after one that came too late for its own
        let before = plan.as_ref().map_or(now, |plan| plan.taken);
        let taken = beat.taken_from(before.saturating_add(half).max(now));
        // one longer than a refresh misses the next whenever it begins
        let longest = self.longest[0].max(self.longest[1]).min(beat.refresh);
        let ahead = if self.resting { beat.ahead() } else { longest + self.margin };
        let begins = taken.saturating_sub(ahead).max(now);
        // this one began by the margin that turned out too small: it says nothing of the new one
        let before = plan.filter(|_| took < half && !missed).map(|plan| plan.taken);
        self.plan = Some(Plan { begins, taken, before });
        begins
    }

    fn weigh(&mut self, missed: bool) {
        self.against = if missed { self.against + WEIGHT } else { self.against.saturating_sub(1) };
    }

    fn count(&mut self, took: u64) {
        if self.frames == STRETCH {
            (self.longest, self.frames) = ([self.longest[1], 0], 0);
        }
        self.frames += 1;
        self.longest[1] = self.longest[1].max(took);
    }
}

#[cfg(test)]
mod tests;
