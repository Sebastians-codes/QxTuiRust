use super::*;

const MS: u64 = 1_000_000;
const HZ60: u64 = 16_666_667;
const HZ144: u64 = 6_944_444;
const LEAD: u64 = 600_000;

/// An app that draws on, and the terminal it does so for.
struct Run {
    timing: Timing,
    beat: Beat,
    /// When the next frame begins, and when the last one ended.
    begins: u64,
    ended: u64,
    /// How long a frame is on its way to the terminal, which can't be seen from here.
    way: u64,
    /// When the terminal has each of the last two frames.
    there: [u64; 2],
}

impl Run {
    fn new(refresh: u64, lead: u64) -> Self {
        let beat = Beat { at: 5_000 * MS, refresh, lead, unseen: 0 };
        let timing = Timing::default();
        Self { timing, beat, begins: 6_000 * MS, ended: 0, way: 0, there: [0; 2] }
    }

    /// One whose app has shown so many frames in time that its margin is the least.
    fn settled(refresh: u64, lead: u64) -> Self {
        let mut run = Self::new(refresh, lead);
        for _ in 0..510 {
            run.frame(0, MS);
        }
        assert_eq!(run.timing.margin, MARGIN);
        run
    }

    /// One frame that begins `late` and takes `takes`. How long before the terminal next takes
    /// one it is there.
    fn frame(&mut self, late: u64, takes: u64) -> u64 {
        let began = self.begins + late;
        self.ended = began + takes;
        self.there = [self.there[1], self.ended + self.way];
        // the one before was there when the terminal last took any, or it was not
        let shown = self.beat.taken_from(self.there[0]) < self.ended;
        self.beat.unseen = if shown { 1 } else { 2 };
        self.begins = self.timing.next(self.beat, began, self.ended);
        assert!(self.begins >= self.ended);
        self.beat.taken_from(self.ended) - self.ended
    }

    /// How many refreshes no new frame came for, over `count` of those that are asked for.
    fn missed(&mut self, count: usize, takes: impl Fn(usize) -> u64) -> usize {
        self.frame(0, takes(0));
        let mut before = self.beat.taken_from(self.there[1]);
        let mut missed = 0;
        for n in 1..count {
            self.frame(0, takes(n));
            let taken = self.beat.taken_from(self.there[1]);
            missed += ((taken - before) / self.beat.refresh).saturating_sub(1) as usize;
            before = taken;
        }
        missed
    }
}

#[test]
fn a_terminal_that_does_not_say_when_it_takes_frames_gets_them_begun_at_its_refreshes() {
    for refresh in [HZ60, HZ144] {
        let mut run = Run::new(refresh, 0);
        for n in 0..100 {
            let began = run.begins;
            run.frame(0, n % 7 * MS / 2);
            assert_eq!(run.begins, run.beat.after(began));
            assert_eq!((run.begins - run.beat.at) % refresh, 0);
        }
    }
}

#[test]
fn a_frame_is_there_a_margin_before_the_terminal_takes_it() {
    for refresh in [HZ60, HZ144] {
        let mut run = Run::settled(refresh, LEAD);
        for _ in 0..100 {
            let begins = run.begins;
            assert_eq!(run.frame(0, MS), MARGIN);
            assert_eq!(run.begins - begins, refresh);
        }
        // what a late sleep takes away is given to the next one
        assert_eq!(run.frame(MS / 2, MS), MARGIN - MS / 2);
        assert_eq!(run.frame(MS / 2, MS), MARGIN);
    }
}

#[test]
fn the_longest_frame_of_late_counts_whole_and_then_no_more() {
    // wherever in a stretch it falls
    for before in 0..STRETCH {
        let mut run = Run::settled(HZ60, LEAD);
        for _ in 0..before {
            run.frame(0, MS);
        }
        assert_eq!(run.frame(0, 8 * MS), HZ60 + MARGIN - 7 * MS); // too late for its own
        let room: Vec<u64> = (0..100).map(|_| run.frame(0, MS)).collect();
        let whole = room.iter().take_while(|&&room| room >= MARGIN + 7 * MS).count();
        assert!((STRETCH as usize..=2 * STRETCH as usize).contains(&whole), "{room:?}");
        assert!(room[whole..].iter().all(|&room| room <= MARGIN + MISSED), "{room:?}");
    }
}

#[test]
fn only_a_frame_longer_than_those_before_misses_a_refresh() {
    for refresh in [HZ60, HZ144] {
        for long in [3 * MS, 5 * MS, refresh, 2 * refresh, 40 * refresh] {
            let mut run = Run::settled(refresh, LEAD);
            let lost = run.missed(200, |n| if n == 100 { long } else { MS });
            // those it lasts over, and none for how much earlier the others begin after it
            let least = long / refresh;
            assert!((least..=least + 1).contains(&(lost as u64)), "{long}: {lost}");
        }
        // those that come again and again are begun early enough each time
        for every in [2, 20, STRETCH as usize] {
            let mut run = Run::settled(refresh, LEAD);
            let lost = run.missed(1000, |n| if n % every == 1 { refresh / 2 } else { MS });
            assert!(lost <= 1, "{every}: {lost}");
        }
    }
}

#[test]
fn what_cannot_be_seen_from_here_is_learnt_by_the_refreshes_missed() {
    for refresh in [HZ60, HZ144] {
        for way in [MS / 2, 3 * MS / 2, 5 * MS / 2] {
            let mut run = Run::settled(refresh, LEAD);
            run.way = way;
            run.missed(20, |_| MS);
            // no more than what is told off for each that is met
            let lost = run.missed(5000, |_| MS);
            assert!(lost <= 11, "{refresh} {way}: {lost}");
            assert!(run.timing.margin <= way.max(MARGIN) + MISSED, "{}", run.timing.margin);
            // and forgotten when it is over
            run.way = 0;
            run.missed(1500, |_| MS);
            assert_eq!(run.timing.margin, MARGIN);
        }
        // where no margin helps it stays within half a refresh
        let mut run = Run::settled(refresh, LEAD);
        run.way = refresh;
        run.missed(100, |_| MS);
        assert!(run.timing.margin <= refresh / 2);
        assert!(run.timing.margin > refresh / 2 - MISSED / 10, "{}", run.timing.margin);
    }
}

#[test]
fn what_is_missed_beside_a_long_frame_is_learnt_too() {
    let mut run = Run::settled(HZ144, LEAD);
    run.frame(0, 3 * MS);
    // the short ones begin early for its sake and end before the middle of the refresh
    run.way = 4 * MS;
    run.missed(20, |_| MS / 4);
    assert!(run.timing.margin > MARGIN + MISSED / 2, "{}", run.timing.margin);
    assert!(run.timing.margin <= MARGIN + MISSED);
}

#[test]
fn a_margin_wider_than_need_be_shrinks_also_beside_long_frames() {
    let mut run = Run::new(HZ144, LEAD);
    run.timing.margin = HZ144 / 2;
    assert_eq!(run.missed(1500, |n| if n % 20 == 1 { 3 * MS } else { MS / 4 }), 0);
    assert_eq!(run.timing.margin, MARGIN);
}

#[test]
fn a_long_frame_that_misses_its_refresh_does_not_widen_the_margin() {
    for refresh in [HZ60, HZ144] {
        for long in [refresh / 2, refresh, 3 * refresh] {
            let mut run = Run::settled(refresh, LEAD);
            run.missed(10, |n| if n == 5 { long } else { MS });
            assert_eq!(run.timing.margin, MARGIN, "{long}");
        }
    }
}

#[test]
fn an_app_too_slow_for_the_screen_does_not_wait() {
    let mut run = Run::new(HZ60, LEAD);
    for n in 0..50 {
        run.frame(0, HZ60 + 3 * MS);
        assert!(n == 0 || run.begins == run.ended, "{n}");
    }
}

#[test]
fn a_frame_nobody_planned_is_followed_by_one_at_least_half_a_refresh_later() {
    for refresh in [HZ60, HZ144] {
        for n in 0..100 {
            let mut run = Run::settled(refresh, LEAD);
            run.timing.stop();
            run.begins += 1000 * MS + n * refresh / 100;
            run.frame(0, MS);
            let after = run.begins - run.ended + MARGIN + MS;
            assert!((refresh / 2..refresh * 3 / 2).contains(&after), "{n}: {after}");
        }
    }
}

#[test]
fn whatever_a_terminal_says_no_frame_begins_before_the_last_one_ended() {
    let odd = [0, 1, 999_999, 1_000_000, u64::from(u32::MAX), u64::MAX];
    for (at, lead) in odd.iter().flat_map(|&at| odd.map(|lead| (at, lead))) {
        for refresh in [1_000_000, 1_000_000_000] {
            let beat = Beat { at, refresh, lead, unseen: 2 };
            let mut timing = Timing::default();
            for now in odd {
                assert!(timing.next(beat, now.saturating_sub(5), now) >= now);
            }
        }
    }
}
