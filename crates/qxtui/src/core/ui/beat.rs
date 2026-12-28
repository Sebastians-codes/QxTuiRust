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
        Self { plan: None, longest: [0; 2], frames: 0, margin: MARGIN + MISSED }
    }
}

impl Timing {
    /// No frame follows this one, or not at a time the terminal says.
    pub fn stop(&mut self) {
        self.plan = None;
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
        let mut missed = false;
        if let Some(before) = plan.as_ref().and_then(|plan| plan.before) {
            // sooner the terminal may not have had the time to say so, and a frame that ends by
            // then has more room than it needs
            missed = beat.unseen > 1 && now > before.saturating_add(half / 2);
            self.margin = if missed { self.margin + MISSED } else { self.margin - MET };
        }
        // half a refresh: what misses one even so doesn't do so for want of time
        self.margin = self.margin.min(half).max(MARGIN);
        // a frame each time, also after one that came too late for its own
        let before = plan.as_ref().map_or(now, |plan| plan.taken);
        let taken = beat.taken_from(before.saturating_add(half).max(now));
        // one longer than a refresh misses the next whenever it begins
        let longest = self.longest[0].max(self.longest[1]).min(beat.refresh);
        let begins = taken.saturating_sub(longest + self.margin).max(now);
        // this one began by the margin that turned out too small: it says nothing of the new one
        let before = plan.filter(|_| took < half && !missed).map(|plan| plan.taken);
        self.plan = Some(Plan { begins, taken, before });
        begins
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
