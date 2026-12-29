use std::collections::VecDeque;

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
    /// The frames sent, and when the terminal has those it hasn't shown.
    sent: u64,
    there: VecDeque<(u64, u64)>,
    /// The frame it shows, and when it looks next what there is.
    seen: u64,
    looks: u64,
}

impl Run {
    fn new(refresh: u64, lead: u64) -> Self {
        let beat = Beat { at: 5_000 * MS, refresh, lead, unseen: 0 };
        let (timing, there, begins) = (Timing::default(), VecDeque::new(), 6_000 * MS);
        let looks = beat.taken_from(begins);
        Self { timing, beat, begins, ended: 0, way: 0, sent: 0, there, seen: 0, looks }
    }

    /// One whose app has shown so many frames in time that its margin is the least.
    fn settled(refresh: u64, lead: u64) -> Self {
        let mut run = Self::new(refresh, lead);
        for _ in 0..510 {
            run.frame(0, MS);
        }
        assert_eq!((run.timing.margin, run.timing.against), (MARGIN, 0));
        run
    }

    /// One whose frames begin at the refreshes, as its margin was no use lately.
    fn resting(refresh: u64) -> Self {
        let mut run = Self::settled(refresh, LEAD);
        run.way = refresh - 2 * MS;
        assert!((0..100).any(|_| run.rests_after(MS)));
        run
    }

    /// One frame that begins `late` and takes `takes`. How long before the terminal next takes
    /// one it is there.
    fn frame(&mut self, late: u64, takes: u64) -> u64 {
        let began = self.begins + late;
        self.ended = began + takes;
        self.sent += 1;
        self.there.push_back((self.sent, self.ended + self.way));
        while self.looks < self.ended {
            let mut newest = None;
            while let Some((frame, _)) = self.there.pop_front_if(|&mut (_, at)| at <= self.looks) {
                newest = Some(frame);
            }
            if let Some(frame) = newest {
                self.seen = frame;
            }
            self.looks += self.beat.refresh;
        }
        self.beat.unseen = self.sent - self.seen;
        self.begins = self.timing.next(self.beat, began, self.ended);
        assert!(self.begins >= self.ended);
        self.beat.taken_from(self.ended) - self.ended
    }

    /// One that something else asks for `after` the last, unless the next is due by then. How
    /// long after it the next begins.
    fn asked_for(&mut self, after: u64) -> u64 {
        self.begins = self.begins.min(self.ended + after);
        self.frame(0, MS / 5);
        self.begins - self.ended
    }

    /// One frame, and whether the next begins at a refresh whatever it takes.
    fn rests_after(&mut self, takes: u64) -> bool {
        self.frame(0, takes);
        self.timing.resting > 0
    }

    /// When the terminal takes the last frame.
    fn taken(&self) -> u64 {
        self.beat.taken_from(self.ended + self.way)
    }

    /// How many refreshes no new frame came for, over `count` of those that are asked for.
    fn missed(&mut self, count: usize, takes: impl Fn(usize) -> u64) -> usize {
        self.frame(0, takes(0));
        let mut before = self.taken();
        let mut missed = 0;
        for n in 1..count {
            self.frame(0, takes(n));
            let taken = self.taken();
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
    }
}

#[test]
fn where_no_margin_helps_frames_begin_at_the_refreshes() {
    for refresh in [HZ60, HZ144] {
        let mut run = Run::settled(refresh, LEAD);
        // too long for a frame begun late, and not for one that has a refresh to be there
        run.missed(2, |_| MS);
        let before = run.taken();
        run.way = refresh - 2 * MS;
        run.missed(10, |_| MS);
        assert!(run.timing.resting > 0);
        // the first comes a refresh late, and the others after it
        assert!(run.taken() - before <= 12 * refresh);
        for n in 0..REST[0] - 20 {
            let began = run.begins;
            run.frame(0, MS);
            assert_eq!((run.begins - run.beat.at) % refresh, 0, "{n}");
            assert_eq!(run.begins, run.beat.after(began), "{n}");
        }
        // it tries again and again, less and less often, and then no less than that
        run.missed(20_000, |_| MS);
        let lost = run.missed(80_000, |_| MS);
        let tries = 80_000 / (REST[1] + WEIGHT) as usize;
        assert!((tries..=4 * (tries + 1)).contains(&lost), "{lost}");
        assert_eq!(run.timing.rest, REST[1]);
    }
}

#[test]
fn after_a_rest_it_is_tried_with_all_the_margin_there_is() {
    for refresh in [HZ60, HZ144] {
        let mut run = Run::resting(refresh);
        run.way = 0;
        assert_eq!((1..20_000).find(|_| !run.rests_after(MS)), Some(REST[0]));
        assert_eq!(run.timing.margin, refresh / 2);
        // what was missed before counts no more: one alone doesn't end it
        run.way = refresh;
        run.frame(0, MS);
        run.way = 0;
        assert!((0..10_000).all(|_| !run.rests_after(MS)));
        assert_eq!((run.timing.margin, run.timing.rest), (MARGIN, REST[0]));
    }
}

#[test]
fn what_is_missed_at_the_refreshes_does_not_prolong_a_rest() {
    for refresh in [HZ60, HZ144] {
        for every in [1, 20, 200] {
            let mut run = Run::resting(refresh);
            let rested = (1..20_000).find(|n| {
                run.way = if n % every == 0 { refresh } else { 0 };
                !run.rests_after(MS)
            });
            assert_eq!(rested, Some(REST[0]), "{every}");
        }
    }
}

#[test]
fn a_rest_is_the_shorter_the_longer_frames_began_late_before_it() {
    let mut run = Run::resting(HZ144);
    run.missed(20_000, |_| MS);
    let mut rests = |late: u32| {
        run.way = 0;
        assert!((0..20_000).any(|_| !run.rests_after(MS)));
        assert!((0..late).all(|_| !run.rests_after(MS)));
        run.way = HZ144;
        assert!((0..20_000).any(|_| run.rests_after(MS)));
        run.timing.resting
    };
    // those that were missed until then began late too
    let rested = rests(3000);
    assert!((REST[1] - 3020..=REST[1] - 3000).contains(&rested), "{rested}");
    assert_eq!(rests(20_000), REST[0]);
}

#[test]
fn long_frames_do_not_send_the_others_to_the_refreshes() {
    for refresh in [HZ60, HZ144] {
        for long in [refresh * 11 / 10, 2 * refresh, 3 * refresh] {
            let mut run = Run::settled(refresh, LEAD);
            let takes = |n: u32| if n % 20 == 10 { long } else { MS };
            assert!((0..20_000).all(|n| !run.rests_after(takes(n))), "{long}");
        }
    }
}

#[test]
fn a_few_that_are_missed_leave_the_others_late() {
    // one among so many, and whether that is too often in the long run
    for (every, too_often) in [(50, true), (90, true), (150, false), (1000, false)] {
        for refresh in [HZ60, HZ144] {
            let mut run = Run::settled(refresh, LEAD);
            let rests = (0..20_000).any(|n| {
                run.way = if n % every == 0 { refresh } else { 0 };
                run.rests_after(MS)
            });
            assert_eq!(rests, too_often, "{every}");
        }
    }
    // and at once
    for (count, too_many) in [(3, false), (4, true)] {
        let mut run = Run::settled(HZ144, LEAD);
        let rests = (0..200).any(|n| {
            run.way = if n % 16 == 0 && n / 16 < count { HZ144 } else { 0 };
            run.rests_after(MS)
        });
        assert_eq!(rests, too_many, "{count}");
    }
}

#[test]
fn a_rest_counts_frames_and_not_the_time() {
    let mut run = Run::resting(HZ144);
    run.way = 0;
    let rests = run.timing.resting;
    for pause in 1..50 {
        run.timing.stop();
        run.begins += 100 * MS;
        for _ in 0..3 {
            assert!(run.rests_after(MS));
        }
        assert_eq!(run.timing.resting, rests - 3 * pause);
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
fn frames_before_their_time_do_not_put_off_the_next() {
    for refresh in [HZ60, HZ144] {
        for (every, count) in [(MS, 10), (MS, 1000), (4 * MS, 1000), (refresh / 2, 1000)] {
            for mut run in [Run::settled(refresh, LEAD), Run::resting(refresh)] {
                let rests = run.timing.resting > 0;
                run.way = 0;
                for n in 0..count.min(REST[0] as usize - 20) {
                    let next = run.asked_for(every);
                    assert!(next <= refresh * 3 / 2, "{refresh} {every} {rests} {n}: {next}");
                    // nor is there one more for each of them
                    let least = if rests { refresh / 2 - MS / 5 } else { refresh / 2 - 2 * MS };
                    assert!(next >= least, "{refresh} {every} {rests} {n}: {next}");
                }
            }
        }
    }
}

#[test]
fn frames_before_their_time_are_not_taken_for_missed_refreshes() {
    for refresh in [HZ60, HZ144] {
        for count in [1, 2, 5] {
            let mut run = Run::settled(refresh, LEAD);
            for n in 0..5000 {
                if n % 4 == 0 {
                    (0..count).for_each(|_| _ = run.asked_for(MS / 2));
                }
                run.frame(0, MS);
                assert_eq!((run.timing.margin, run.timing.against), (MARGIN, 0), "{count} {n}");
            }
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
