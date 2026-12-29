//! Frames that follow one another keep to the refreshes of the screen the terminal is on, as far
//! as a terminal says when they are, and to what it says of being seen.

use super::*;
use crate::core::{ContextMenu, Id, MenuItem, OverlaySettings};
use crate::geom::Point;
use crate::terminal::pictures::tests::far::{Cards, Far, Fault, Manner, Zemes};
use crate::terminal::pictures::{Pictures, Step, monotonic};
use crate::testing::TerminalScreen;

const SIZE: Size = Size { w: 20, h: 4 };
const HZ60: u32 = 16_666_667;
const HZ144: u32 = 6_944_444;
const HZ240: u32 = 4_166_667;
/// From frame to frame where nobody says anything.
const OWN: u32 = 16_666_666;
/// When the screen's first refresh was, whatever its rate.
const FIRST: u64 = 1_234_567;
/// Longer than a machine with much else to do takes for an answer.
const LONG: Duration = Duration::from_secs(20);

/// Says how far something is.
struct Moving {
    label: Option<Id<Label>>,
    /// Each step, and when it came.
    steps: Vec<(Duration, f32)>,
    /// When it heard keys.
    keys: Vec<Duration>,
}

impl App for Moving {
    type Msg = f32;

    fn on_key(&mut self, ui: &mut Ui<Self>, _key: &KeyEvent) {
        self.keys.push(ui.clock_mut().now());
    }

    fn update(&mut self, ui: &mut Ui<Self>, at: f32) {
        self.steps.push((ui.clock_mut().now(), at));
        ui.get_mut(self.label.unwrap()).unwrap().set_text(&format!("{at:.6}"));
    }
}

/// An app, and the terminal it is in.
struct Pane {
    id: ViewId,
    handle: HeadlessHandle,
    far: Far,
    /// From one refresh of its screen to the next; it says nothing of them for `None`.
    refresh: Option<u32>,
    /// How long before each it takes what is shown then; 0: it doesn't say.
    lead: u32,
    /// How many frames before the last one it shows then.
    behind: u64,
    frames: usize,
    /// When frames came over shared memory.
    came: Vec<Duration>,
}

struct Stage {
    host: AppHost<Moving>,
    panes: Vec<Pane>,
}

impl Pane {
    /// The terminal takes what was sent. Whether that was anything.
    fn take(&mut self, ui: &mut Ui<Moving>) -> bool {
        ui.drain();
        let out = self.handle.take_output();
        let answers = self.far.take(&out);
        if !answers.is_empty() {
            self.handle.input(answers.as_bytes());
        }
        assert_eq!(self.far.broken(), [""; 0]);
        let counts = self.far.counts();
        let frames = counts.whole + counts.parts;
        if std::mem::replace(&mut self.frames, frames) != frames {
            self.came.push(ui.clock_mut().now());
            // the buffer before goes back at once
            self.hears(ui, |link| link.step() != Step::Full);
            self.tell(ui);
            return true;
        }
        !out.is_empty() || !answers.is_empty()
    }

    /// Says when it last showed a frame.
    fn tell(&self, ui: &mut Ui<Moving>) {
        if let Some(refresh) = self.refresh {
            let now = nanos_of(ui.clock_mut().now());
            let since =
                (now + u64::from(refresh) - FIRST % u64::from(refresh)) % u64::from(refresh);
            self.say(ui, ui.host.as_ref().unwrap().zero + now - since, refresh);
        }
    }

    fn say(&self, ui: &Ui<Moving>, at: u64, refresh: u32) {
        self.far.shows(self.far.counts().last - self.behind, at, refresh, self.lead);
        self.hears(ui, |link| {
            let (beat, hidden) = link.heard();
            !hidden && beat.is_some_and(|beat| beat.at == at)
        });
    }

    /// Waits until `what` is so and whoever that wakes has been woken: the connection's thread
    /// wakes the app only after others can see what it heard, but before it looks again.
    fn hears(&self, ui: &Ui<Moving>, what: impl Fn(&Pictures) -> bool) {
        let link = ui.gallery.link();
        wait(|| what(link));
        let looks = link.looks();
        self.far.nudges();
        wait(|| link.looks() != looks);
    }

    /// Waits until the connection's thread has taken in all that was sent so far, whatever comes
    /// of it. Three times: the look it is at may have missed that, and the next may only tell it
    /// of the connection where the rest is.
    fn catches_up(&self, ui: &Ui<Moving>) {
        self.far.looked();
        let link = ui.gallery.link();
        for _ in 0..3 {
            let looks = link.looks();
            self.far.nudges();
            wait(|| link.looks() != looks);
        }
    }

    fn hide(&self, ui: &Ui<Moving>) {
        self.far.hides(false);
        self.hears(ui, |link| link.heard().1);
    }

    /// The text of row `y` in front of the user.
    fn row(&self, y: i32) -> String {
        let screen = self.far.visible();
        let row: String = (0..screen.width()).map(|x| screen.get(x, y).ch).collect();
        row.trim().to_owned()
    }

    fn shown(&self) -> String {
        self.row(0)
    }
}

fn wait(done: impl Fn() -> bool) {
    let end = Instant::now() + LONG;
    while !done() {
        assert!(Instant::now() < end, "it did not happen");
        thread::sleep(Duration::from_micros(50));
    }
}

fn nanos_of(time: Duration) -> u64 {
    time.as_nanos() as u64
}

fn terminal(zemes: Zemes) -> Far {
    let (cards, cells) = (Cards::No, true);
    let (kitty, files, silent, only_whole) = (false, false, false, false);
    let mut far = Far::new(Manner { kitty, files, zemes, cards, silent, only_whole, cells });
    far.own = Some(TerminalScreen::new(SIZE.w, SIZE.h));
    far
}

impl Stage {
    fn new(zemes: Zemes, refresh: Option<u32>) -> Self {
        let mut host = AppHost::new().unwrap();
        host.set_clock(Clock::Virtual(Duration::ZERO));
        let mut stage = Self { host, panes: Vec::new() };
        stage.add(zemes, refresh);
        stage
    }

    /// One more app, at rest before it is looked at.
    fn add(&mut self, zemes: Zemes, refresh: Option<u32>) {
        let mut ui = Ui::new(SIZE.w, SIZE.h);
        ui.set_clock(Clock::Virtual(self.host.clock_mut().now()));
        let root = ui.root(crate::widgets::Container::column());
        let label = ui.add(root, Label::new("at rest"));
        let terminal_of_app = HeadlessTerminal::new(SIZE).unwrap();
        let handle = terminal_of_app.handle();
        handle.input(b"\x1bP>|foot(1.2)\x1b\\");
        let app = Moving { label: Some(label), steps: Vec::new(), keys: Vec::new() };
        let id = self.host.add(ui, app, terminal_of_app).unwrap();
        let far = terminal(zemes);
        self.panes.push(Pane {
            id,
            handle,
            far,
            refresh,
            lead: 0,
            behind: 0,
            frames: 0,
            came: Vec::new(),
        });
        self.shares();
    }

    /// Goes on until every terminal that can shows cells from shared memory.
    fn shares(&mut self) {
        let end = Instant::now() + LONG;
        loop {
            self.on(Duration::from_millis(20));
            let shares = |pane: &Pane| pane.refresh.is_none() || pane.far.shows_cells();
            if self.panes.iter().all(shares) && self.next().is_none() {
                return;
            }
            assert!(Instant::now() < end, "no cells came");
            thread::sleep(MS);
        }
    }

    fn view(&mut self, at: usize) -> (&mut Ui<Moving>, &mut Moving) {
        self.host.view_mut(self.panes[at].id).unwrap()
    }

    fn ui(&mut self, at: usize) -> &mut Ui<Moving> {
        self.view(at).0
    }

    fn now(&mut self) -> Duration {
        self.host.clock_mut().now()
    }

    /// When the host has something to do by time alone.
    fn next(&self) -> Option<Duration> {
        self.host.views.iter().filter_map(|view| view.due).chain(self.host.next_due()).min()
    }

    /// Everything there is to do at this moment.
    fn settle(&mut self) {
        for _ in 0..1000 {
            let mut more = self.host.run_once();
            for (pane, view) in self.panes.iter_mut().zip(&mut self.host.views) {
                more |= pane.take(&mut view.ui);
            }
            if !more {
                return;
            }
        }
        panic!("it runs in circles");
    }

    /// Lets time go by, with all that happens in it.
    fn on(&mut self, time: Duration) {
        self.settle();
        let end = self.now() + time;
        loop {
            let next = self.next().filter(|&next| next < end);
            let by = next.unwrap_or(end) - self.now();
            self.host.clock_mut().advance(by);
            for view in &mut self.host.views {
                view.ui.clock_mut().advance(by);
            }
            self.settle();
            if next.is_none() {
                return;
            }
        }
    }

    fn animate(&mut self, at: usize, duration: Duration) {
        let transition = Transition { duration, ..Transition::default() };
        self.ui(at).animate(0.0, 1.0, transition, |at| at);
    }

    fn forever(&mut self, at: usize) {
        let duration = Duration::from_secs(1000);
        let repeat = crate::anim::Repeat::Loop;
        let transition = Transition { duration, repeat, ..Transition::default() };
        self.ui(at).animate(0.0, 1.0, transition, |at| at);
    }

    fn steps(&self, at: usize) -> &[(Duration, f32)] {
        &self.host.views[at].app.steps
    }

    /// From each step to the next, those before `from` left out.
    fn spaces(&self, at: usize, from: usize) -> Vec<u64> {
        let steps = &self.steps(at)[from..];
        assert!(steps.len() > 3, "{steps:?}");
        steps.windows(2).map(|two| nanos_of(two[1].0 - two[0].0)).collect()
    }

    /// The app at `at` makes a frame each `space`, and at the refreshes where that is one.
    fn keeps(&mut self, at: usize, space: u32, on_beat: bool) {
        // until a change from before counts
        self.on(Duration::from_millis(100));
        let from = self.steps(at).len();
        self.on(Duration::from_millis(300));
        let spaces = self.spaces(at, from);
        assert!(spaces.iter().all(|&s| s == u64::from(space)), "{space}: {spaces:?}");
        let on = |(time, _): &(Duration, f32)| {
            nanos_of(*time) % u64::from(space) == FIRST % u64::from(space)
        };
        assert_eq!(self.steps(at)[from..].iter().all(on), on_beat, "{space}");
    }
}

#[test]
fn the_screens_rate_goes_before_the_apps_own_unless_the_app_says_no() {
    const HZ30: u32 = 33_333_333;
    // whether it follows, its own rate, what the terminal says, and what comes of it
    let cases = [
        (true, None, Some(HZ240), HZ240),
        (true, Some(30.0), Some(HZ240), HZ240),
        (true, None, None, OWN),
        (true, Some(30.0), None, HZ30),
        (false, None, Some(HZ240), OWN),
        (false, Some(30.0), Some(HZ240), HZ30),
        (false, None, None, OWN),
        (false, Some(30.0), None, HZ30),
        // what is no rate is none
        (false, Some(0.0), Some(HZ240), OWN),
        (true, Some(f64::NAN), None, OWN),
    ];
    for (follows, own, says, space) in cases {
        let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ240));
        if says.is_none() {
            stage = Stage::new(Zemes::No, None);
        }
        stage.ui(0).follow_screen(follows);
        stage.ui(0).set_frame_rate(own);
        stage.forever(0);
        stage.keeps(0, space, space == HZ240);
    }
}

#[test]
fn frames_begin_just_before_the_terminal_takes_them_where_it_says_when() {
    const LEAD: u32 = 700_000;
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ60));
    stage.forever(0);
    stage.keeps(0, HZ60, true);
    stage.panes[0].lead = LEAD;
    // by this clock a frame takes no time, so what lies between is the margin
    let margin = |stage: &mut Stage, refresh: u32| {
        stage.panes[0].refresh = Some(refresh);
        stage.on(Duration::from_millis(100));
        let (last, _) = *stage.steps(0).last().unwrap();
        let refresh = u64::from(refresh);
        refresh - (nanos_of(last) + refresh - FIRST % refresh) % refresh - u64::from(LEAD)
    };
    let first = margin(&mut stage, HZ144);
    assert!((1_900_000..2_000_000).contains(&first), "{first}");
    stage.on(Duration::from_secs(4));
    for refresh in [HZ60, HZ144] {
        assert_eq!(margin(&mut stage, refresh), 1_000_000);
        stage.keeps(0, refresh, false);
    }
    // a frame that it doesn't show when it was to be makes those after it begin earlier
    stage.panes[0].behind = 1;
    stage.on(Duration::from_nanos(HZ144.into()));
    stage.panes[0].behind = 0;
    let missed = margin(&mut stage, HZ144);
    assert!((1_900_000..=2_000_000).contains(&missed), "{missed}");
    // the app's own rate has nothing to do with it
    stage.ui(0).follow_screen(false);
    stage.keeps(0, OWN, false);
    stage.ui(0).follow_screen(true);
    // a terminal that says no more of it, as another window may
    stage.panes[0].lead = 0;
    stage.keeps(0, HZ144, true);
}

#[test]
fn frames_begin_at_the_refreshes_again_where_beginning_late_is_no_use() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ144));
    stage.panes[0].lead = 700_000;
    stage.forever(0);
    let frames = |count: u64| Duration::from_nanos(u64::from(HZ144) * count);
    // the margin changes no more by then
    stage.on(frames(600));
    stage.keeps(0, HZ144, false);
    for _ in 0..4 {
        stage.panes[0].behind = 1;
        stage.on(frames(1));
        stage.panes[0].behind = 0;
        stage.on(frames(9));
    }
    stage.keeps(0, HZ144, true);
    stage.on(frames(800));
    stage.keeps(0, HZ144, true);
    stage.on(frames(1600));
    stage.keeps(0, HZ144, false);
}

#[test]
fn work_between_the_frames_puts_off_neither_them_nor_the_keys() {
    for (refresh, lead) in [HZ60, HZ144].into_iter().flat_map(|hz| [(hz, 700_000), (hz, 0)]) {
        let mut stage = Stage::new(Zemes::Elsewhere, Some(refresh));
        stage.panes[0].lead = lead;
        stage.forever(0);
        stage.on(100 * MS);
        for _ in 0..100 {
            stage.host.sender().post(|_| ());
            stage.on(MS);
        }
        let (typed, before) = (stage.now(), stage.steps(0).len());
        stage.panes[0].handle.input(b"x");
        stage.on(100 * MS);
        let most = Duration::from_nanos(u64::from(refresh) * 3 / 2);
        let heard = stage.view(0).1.keys[0] - typed;
        assert!(heard <= most, "{refresh} {lead}: {heard:?}");
        let spaces = stage.spaces(0, before);
        // but for what the margin shrinks by
        let even = |&space: &u64| space.abs_diff(refresh.into()) <= 2_000;
        assert!(spaces.iter().all(even), "{lead}: {spaces:?}");
    }
}

#[test]
fn both_settings_can_change_while_something_moves() {
    let mut stage = Stage::new(Zemes::Here, Some(HZ144));
    stage.forever(0);
    stage.keeps(0, HZ144, true);
    stage.ui(0).follow_screen(false);
    stage.keeps(0, OWN, false);
    let paced_to = |stage: &mut Stage| {
        stage.ui(0).host.as_ref().unwrap().pacer.as_ref().unwrap().target_rate()
    };
    stage.ui(0).set_frame_rate(Some(100.0));
    assert_eq!(paced_to(&mut stage), 100.0);
    stage.keeps(0, 10_000_000, false);
    stage.ui(0).follow_screen(true);
    stage.keeps(0, HZ144, true);
    stage.ui(0).set_frame_rate(None);
    stage.keeps(0, HZ144, true);
    stage.ui(0).follow_screen(false);
    stage.keeps(0, OWN, false);
    assert_eq!(paced_to(&mut stage), 60.0);
}

#[test]
fn an_animation_goes_on_as_it_was_when_the_window_moves_to_another_screen() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ60));
    let begun = stage.now();
    stage.panes[0].came.clear();
    stage.animate(0, Duration::from_secs(1));
    stage.on(Duration::from_millis(300));
    stage.panes[0].refresh = Some(HZ240);
    stage.on(Duration::from_millis(400));
    stage.panes[0].refresh = Some(HZ60);
    stage.on(Duration::from_millis(600));

    let steps = stage.steps(0).to_vec();
    for &(time, at) in &steps {
        let gone = (time - begun).as_secs_f32().min(1.0);
        assert!((gone - at).abs() < 1e-4, "{at} after {gone}");
    }
    let (ended, last) = *steps.last().unwrap();
    assert!(last == 1.0 && steps.iter().filter(|step| step.1 == 1.0).count() == 1);
    let late = ended - begun - Duration::from_secs(1);
    assert!(late < Duration::from_nanos(HZ60.into()), "{late:?}");

    // the word of the new screen comes with a frame that is on its way already: from the one
    // after that on it holds
    let spaces = stage.spaces(0, 1);
    let mut runs: Vec<(u64, usize)> = Vec::new();
    for space in spaces {
        match runs.last_mut() {
            Some((of, count)) if *of == space => *count += 1,
            _ => runs.push((space, 1)),
        }
    }
    let long: Vec<_> = runs.iter().filter(|run| run.1 > 1).map(|run| run.0).collect();
    assert_eq!(long, [HZ60.into(), HZ240.into(), HZ60.into()], "{runs:?}");
    // from one to the other at the new one's first refresh that leaves time enough
    let odd: Vec<_> = runs.iter().filter(|run| run.1 == 1).map(|run| run.0).collect();
    assert!(odd.len() <= 2, "{runs:?}");
    assert!(odd.iter().all(|&space| space * 2 >= HZ240.into()), "{runs:?}");
    assert!(odd.iter().all(|&space| space * 2 <= 3 * u64::from(HZ60)), "{runs:?}");
    // one frame each, and nothing after the last
    let times: Vec<_> = steps.iter().map(|step| step.0).collect();
    assert_eq!(stage.panes[0].came, times);
    assert_eq!(stage.next(), None);
    assert_eq!(stage.panes[0].shown(), "1.000000");
}

#[test]
fn an_app_at_rest_while_its_window_moves_draws_its_next_frame_at_once() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ60));
    stage.panes[0].refresh = Some(HZ240);
    stage.panes[0].tell(&mut stage.host.views[0].ui);
    // the word wakes nobody and draws nothing
    let turns = stage.panes[0].came.len();
    assert!(!stage.host.run_once());
    stage.on(Duration::from_millis(77));
    assert_eq!(stage.panes[0].came.len(), turns);

    let now = stage.now();
    stage.forever(0);
    stage.on(Duration::from_millis(50));
    let came = &stage.panes[0].came[turns..];
    assert_eq!(came[0], now);
    let second = nanos_of(came[1] - now);
    let refresh = u64::from(HZ240);
    assert!(second * 2 >= refresh && second * 2 < 3 * refresh, "{second}");
    assert_eq!(nanos_of(came[1]) % refresh, FIRST % refresh);
}

#[test]
fn a_refresh_that_is_not_known_ends_the_one_before() {
    let mut stage = Stage::new(Zemes::Here, None);
    stage.shared_without_a_word();
    let says = |stage: &Stage, at: u64, refresh: u32| {
        stage.panes[0].far.shows(0, at, refresh, 0);
        stage.panes[0].catches_up(&stage.host.views[0].ui);
    };
    stage.forever(0);
    says(&stage, 5, 0);
    stage.keeps(0, OWN, false);
    let zero = stage.ui(0).host.as_ref().unwrap().zero;
    says(&stage, zero + FIRST, HZ144);
    stage.keeps(0, HZ144, true);
    says(&stage, zero + FIRST, 0);
    stage.keeps(0, OWN, false);
    says(&stage, zero + FIRST, HZ144);
    // one word is enough: the beat goes on without another
    stage.on(Duration::from_secs(2));
    stage.keeps(0, HZ144, true);
    // when is not known: the word itself tells
    says(&stage, 0, HZ240);
    stage.keeps(0, HZ240, false);
    // and nonsense makes nobody run in circles, or stand still
    says(&stage, zero + FIRST, 1);
    stage.keeps(0, 1_000_000, true);
    says(&stage, u64::MAX, u32::MAX);
    stage.on(Duration::from_secs(1));
    let from = stage.steps(0).len();
    stage.on(Duration::from_secs(5));
    assert!(stage.spaces(0, from).iter().all(|&space| space == 1_000_000_000));
}

impl Stage {
    /// The screen is one of `refresh` from now on. Goes on until the app has heard so.
    fn turns_to(&mut self, refresh: u32) {
        self.panes[0].refresh = Some(refresh);
        let end = Instant::now() + LONG;
        let heard = |stage: &Self| stage.host.views[0].ui.gallery.link().heard().0;
        while heard(self).is_none_or(|beat| beat.refresh != refresh.into()) {
            assert!(Instant::now() < end, "no word of the screen came");
            self.on(Duration::from_millis(20));
            thread::sleep(MS);
        }
    }

    /// Goes on until the terminal shows cells of which it says nothing.
    fn shared_without_a_word(&mut self) {
        let end = Instant::now() + LONG;
        while !self.panes[0].far.shows_cells() {
            assert!(Instant::now() < end, "no cells came");
            self.on(Duration::from_millis(20));
            thread::sleep(MS);
        }
        assert_eq!(self.host.views[0].ui.gallery.link().heard(), (None, false));
    }
}

#[test]
fn a_beat_ends_with_what_it_was_of_and_outlasts_a_move() {
    for zemes in [Zemes::Here, Zemes::Elsewhere] {
        let mut stage = Stage::new(zemes, Some(HZ144));
        stage.forever(0);
        stage.keeps(0, HZ144, true);
        // the buffers are taken back, and of the next ones nothing is said yet
        stage.panes[0].refresh = None;
        stage.panes[0].far.fail(Fault::TakeBack);
        wait(|| stage.host.views[0].ui.gallery.link().heard().0.is_none());
        stage.keeps(0, OWN, false);
        stage.turns_to(HZ240);
        stage.keeps(0, HZ240, true);
        stage.panes[0].refresh = None;
        if zemes == Zemes::Elsewhere {
            stage.panes[0].far.fail(Fault::Move);
            stage.panes[0].catches_up(&stage.host.views[0].ui);
            stage.keeps(0, HZ240, true);
        }
        stage.ui(0).allow_shared_cells(false);
        stage.keeps(0, OWN, false);
        stage.panes[0].far.looked();
        stage.ui(0).allow_shared_cells(true);
        stage.shared_without_a_word();
        stage.keeps(0, OWN, false);
        stage.turns_to(HZ144);
        stage.keeps(0, HZ144, true);
        stage.panes[0].far.fail(Fault::HangUp);
        stage.panes[0].far.looked();
        wait(|| stage.host.views[0].ui.gallery.link().heard().0.is_none());
        stage.keeps(0, OWN, false);
    }
}

#[test]
fn each_app_of_a_host_keeps_to_its_own_screen() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ60));
    stage.add(Zemes::Here, Some(HZ240));
    stage.add(Zemes::No, None);
    (0..3).for_each(|at| stage.forever(at));
    for (at, space) in [HZ60, HZ240, OWN].into_iter().enumerate() {
        stage.keeps(at, space, space != OWN);
    }
}

#[test]
fn without_a_word_of_the_screen_frames_come_as_they_always_did() {
    let mut stage = Stage::new(Zemes::No, None);
    stage.on(Duration::from_micros(12_345));
    let begun = stage.now();
    stage.animate(0, Duration::from_secs(1));
    stage.on(Duration::from_secs(2));
    let times: Vec<_> = stage.steps(0).iter().map(|step| step.0 - begun).collect();
    let as_ever: Vec<_> = (0..=61).map(|n| Duration::from_nanos(u64::from(OWN) * n)).collect();
    assert_eq!(times, as_ever);
}

#[test]
fn an_app_that_runs_alone_keeps_to_the_screen_too() {
    let mut ui = Ui::new(SIZE.w, SIZE.h);
    let label = ui.root(Label::new("at rest"));
    let own = HeadlessTerminal::new(SIZE).unwrap();
    let handle = own.handle();
    handle.input(b"\x1bP>|foot(1.2)\x1b\\");
    let mut app = Quits(label);
    ui.connect(own).unwrap();
    let mut far = terminal(Zemes::Here);
    let end = Instant::now() + LONG;
    while !far.shows_cells() {
        assert!(Instant::now() < end, "no cells came");
        ui.look_at_terminal();
        ui.turn(&mut app);
        ui.drain();
        handle.input(far.take(&handle.take_output()).as_bytes());
        thread::sleep(MS);
    }
    let said = monotonic();
    far.shows(0, 0, 5_000_000, 700_000);
    wait(|| ui.gallery.link().heard().0.is_some());
    // when it was shown is not known: the word itself tells
    let beat = ui.gallery.link().heard().0.unwrap();
    assert!((said..=monotonic()).contains(&beat.at), "{beat:?}, said at {said}");
    assert_eq!(beat.lead, 0);
    // one frame a second would take it to the second one at the least
    ui.set_frame_rate(Some(1.0));
    let transition = Transition { duration: 200 * MS, ..Transition::default() };
    let frames = far.counts().parts;
    // before the transition takes its own time
    let begun = Instant::now();
    ui.animate(0.0, 1.0, transition, |at| at);
    ui.run(&mut app);
    let took = begun.elapsed();
    assert!(took >= 200 * MS && took < 900 * MS, "{took:?}");
    far.looked();
    // forty refreshes, and a machine with much else to do
    assert!((3..=42).contains(&(far.counts().parts - frames)), "{:?}", far.counts());
}

/// Ends with the animation.
struct Quits(Id<Label>);

impl App for Quits {
    type Msg = f32;

    fn update(&mut self, ui: &mut Ui<Self>, at: f32) {
        ui.get_mut(self.0).unwrap().set_text(&format!("{at:.6}"));
        if at == 1.0 {
            ui.quit();
        }
    }
}

// ---- nobody sees it --------------------------------------------------------------------

impl Stage {
    fn hide(&self) {
        self.panes[0].hide(&self.host.views[0].ui);
    }

    fn say(&mut self, text: &str) {
        let (ui, app) = self.view(0);
        ui.get_mut(app.label.unwrap()).unwrap().set_text(text);
    }
}

/// No two of them closer than a hidden screen gets them.
fn seldom(came: &[Duration]) -> bool {
    came.windows(2).all(|two| two[1] - two[0] >= 250 * MS)
}

#[test]
fn what_changes_while_nobody_looks_gets_there_now_and_then_and_the_last_of_it_always() {
    for follows in [true, false] {
        let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ240));
        stage.ui(0).follow_screen(follows);
        stage.on(20 * MS);
        stage.hide();
        stage.panes[0].refresh = None;
        stage.panes[0].came.clear();
        let begun = stage.now();
        for n in 0..=99 {
            stage.say(&format!("line {n}"));
            stage.on(10 * MS);
        }
        // the first at once, for nothing went out before it
        assert_eq!(stage.panes[0].came[0], begun);
        stage.on(250 * MS);
        assert_eq!(stage.panes[0].shown(), "line 99");
        assert!(seldom(&stage.panes[0].came), "{:?}", stage.panes[0].came);
        assert_eq!(stage.panes[0].came.len(), 5);
        assert_eq!(stage.next(), None, "nothing more to do");
        // and one alone, long after
        stage.on(Duration::from_secs(10));
        stage.say("one more");
        stage.settle();
        assert_eq!(stage.panes[0].shown(), "one more");
        assert_eq!(stage.next(), None);
    }
}

#[test]
fn a_screen_that_is_seen_again_is_drawn_at_once() {
    let mut stage = Stage::new(Zemes::Here, Some(HZ240));
    stage.hide();
    stage.panes[0].refresh = None;
    stage.say("first");
    stage.on(MS);
    stage.say("second");
    stage.on(MS);
    assert_eq!(stage.panes[0].shown(), "first");
    let now = stage.now();
    stage.panes[0].refresh = Some(HZ240);
    stage.panes[0].tell(&mut stage.host.views[0].ui);
    stage.settle();
    assert_eq!((stage.panes[0].shown().as_str(), stage.now()), ("second", now));
    // with nothing to draw nobody is woken
    stage.hide();
    let frames = stage.panes[0].came.len();
    stage.panes[0].tell(&mut stage.host.views[0].ui);
    assert!(!stage.host.run_once());
    assert_eq!(stage.panes[0].came.len(), frames);
}

#[test]
fn nothing_moves_on_a_screen_nobody_sees() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ240));
    stage.forever(0);
    stage.on(100 * MS);
    stage.hide();
    // the terminal goes on taking frames, but says nothing of showing them
    stage.panes[0].refresh = None;
    stage.on(300 * MS);
    let (steps, frames) = (stage.steps(0).len(), stage.panes[0].came.len());
    stage.on(Duration::from_secs(10));
    assert_eq!((stage.steps(0).len(), stage.panes[0].came.len()), (steps, frames));
    assert_eq!(stage.next(), None);
    // it goes on where it would be by now, at once and then on the beat
    let now = stage.now();
    stage.panes[0].refresh = Some(HZ144);
    stage.panes[0].tell(&mut stage.host.views[0].ui);
    stage.settle();
    assert_eq!(stage.panes[0].came.last(), Some(&now));
    stage.keeps(0, HZ144, true);
}

#[test]
fn an_animation_that_ends_while_nobody_looks_is_shown_at_its_end() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ240));
    stage.animate(0, 700 * MS);
    stage.on(100 * MS);
    stage.hide();
    stage.panes[0].refresh = None;
    stage.on(20 * MS);
    let frames = stage.panes[0].came.len();
    stage.on(900 * MS);
    assert_eq!(stage.panes[0].shown(), "1.000000");
    assert!(stage.panes[0].came.len() <= frames + 2);
    assert_eq!(stage.next(), None);
}

#[test]
fn a_menu_opened_while_nobody_looks_stands_open_and_closes() {
    let mut stage = Stage::new(Zemes::Here, Some(HZ240));
    // slower than frames go out, so that only the end itself brings the last one
    let (entrance, exit) = (600 * MS, 700 * MS);
    let settings = OverlaySettings { animate: true, entrance, exit, ..Default::default() };
    stage.ui(0).set_overlay_settings(settings);
    stage.hide();
    stage.panes[0].refresh = None;
    stage.panes[0].came.clear();
    let begun = stage.now();
    let same = |stage: &mut Stage| {
        let drawn: Vec<_> = {
            let cells = stage.host.views[0].ui.screen();
            let at = |x, y| crate::testing::ScreenCell::printed(cells, x, y).seen();
            (0..SIZE.w * SIZE.h).map(|i| at(i % SIZE.w, i / SIZE.w)).collect()
        };
        let shown = stage.panes[0].far.visible();
        shown.cells().iter().map(|cell| cell.seen()).eq(drawn)
    };
    let screen = |stage: &Stage| -> String { (0..SIZE.h).map(|y| stage.panes[0].row(y)).collect() };
    let items = vec![MenuItem::new("item", 0.5)];
    let menu = stage.ui(0).open(ContextMenu::new(items, Point::new(1, 1)));
    stage.on(Duration::from_secs(1));
    assert!(same(&mut stage) && screen(&stage).contains("item"));
    assert_eq!(stage.panes[0].came.last(), Some(&(begun + entrance)));
    assert!(seldom(&stage.panes[0].came) && stage.panes[0].came.len() <= 3);
    assert_eq!(stage.next(), None);
    let closed = stage.now();
    stage.ui(0).close(menu);
    stage.on(Duration::from_secs(1));
    assert!(same(&mut stage) && !screen(&stage).contains("item"));
    assert_eq!(stage.panes[0].came.last(), Some(&(closed + exit)));
    assert!(seldom(&stage.panes[0].came) && stage.panes[0].came.len() <= 6);
    assert_eq!(stage.next(), None);
}

#[test]
fn what_is_said_of_being_seen_outlasts_the_windows_connection() {
    let mut stage = Stage::new(Zemes::Elsewhere, Some(HZ240));
    stage.panes[0].refresh = None;
    // the terminal says it before the window's end is heard
    stage.panes[0].far.hides(true);
    wait(|| stage.host.views[0].ui.gallery.link().heard().1);
    stage.panes[0].far.fail(Fault::Vanish);
    stage.panes[0].catches_up(&stage.host.views[0].ui);
    stage.on(MS);
    stage.panes[0].came.clear();
    for n in 0..60 {
        stage.say(&format!("line {n}"));
        stage.on(10 * MS);
    }
    stage.on(250 * MS);
    assert_eq!(stage.panes[0].shown(), "line 59");
    assert!(seldom(&stage.panes[0].came), "{:?}", stage.panes[0].came);
    // a new window is seen until it says otherwise
    stage.panes[0].far.fail(Fault::Move);
    stage.panes[0].far.looked();
    wait(|| !stage.host.views[0].ui.gallery.link().heard().1);
    stage.forever(0);
    stage.turns_to(HZ144);
    stage.keeps(0, HZ144, true);
}
