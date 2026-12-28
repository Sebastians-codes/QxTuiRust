//! The frame loop, its writer and the terminal in every order: a seed picks when the writer
//! takes a step, how far the terminal has read, when it changes size and what the clock says.
//! Whenever the loop would sleep and all it sent is read, the terminal shows what was drawn.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Write};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::*;
use crate::Point;
use crate::anim::Clock;
use crate::core::{ContextMenu, MenuItem};
use crate::terminal::presenter::by_hand::ByHand;
use crate::terminal::{HeadlessHandle, HeadlessTerminal};

/// Between two frames that follow one another.
const FRAME: Duration = Duration::from_micros(16_667);
/// How long before its own change a terminal may tell of a new size: less than the loop waits
/// for the last of a row of resizes.
const EARLY: Duration = Duration::from_millis(100);
const LABELS: usize = 6;

struct Plain;

impl App for Plain {
    type Msg = u32;

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: u32) {}
}

/// Numbered lines from `top` on; it says when they are the last ones, moved.
struct Lines {
    top: i32,
    painted: Option<i32>,
}

impl Styled for Lines {}

impl Widget<Plain> for Lines {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Plain>, canvas: &mut Canvas<'_>) {
        if let Some(was) = self.painted.replace(self.top)
            && cx.intact()
        {
            canvas.scroll_hint(self.top - was);
        }
        canvas.fill(crate::Color::DEFAULT);
        let style = crate::render::TextStyle {
            fg: crate::Color::palette(3),
            bg: crate::Color::DEFAULT,
            bold: false,
        };
        for y in 0..canvas.height() {
            canvas.text_fit(0, y, canvas.width(), &format!("line {}", self.top + y), style);
        }
    }
}

pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        (z ^ (z >> 31)) % n
    }

    pub(super) fn one_in(&mut self, n: u64) -> bool {
        self.below(n) == 0
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What lies between the program and the terminal.
#[derive(Default)]
struct Wire {
    queue: VecDeque<u8>,
    room: usize,
    /// What the writer's thread is stuck with, for want of room.
    stuck: VecDeque<u8>,
    cuts: usize,
    parts: usize,
    scrolls: usize,
}

impl Wire {
    fn refill(&mut self) {
        let n = self.stuck.len().min(self.room.saturating_sub(self.queue.len()));
        self.queue.extend(self.stuck.drain(..n));
    }
}

/// An end of it: the writer's thread waits at its own (true), the loop's takes no more than
/// there is room for.
struct End(Arc<Mutex<Wire>>, bool);

impl Write for End {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut wire = lock(&self.0);
        if self.1 {
            wire.cuts += usize::from(bytes[0] == 0x18);
            wire.stuck.extend(bytes);
            wire.refill();
            return Ok(bytes.len());
        }
        let n = bytes.len().min(wire.room.saturating_sub(wire.queue.len()));
        if n == 0 {
            return Err(ErrorKind::WouldBlock.into());
        }
        wire.parts += usize::from(n < bytes.len());
        wire.queue.extend(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// All that goes on beside the loop's thread.
struct Outside {
    rng: Rng,
    wire: Arc<Mutex<Wire>>,
    writer: ByHand,
    handle: HeadlessHandle,
    screen: TerminalScreen,
    /// The start of a sequence or character the terminal has not read to its end.
    begun: Vec<u8>,
    /// One look in how many the writer and the terminal are awake.
    lazy: (u64, u64),
    resizes: bool,
    /// The size it told of before it took it on itself, and for how long that can still wait.
    coming: Option<(Size, Duration)>,
    /// So it was in this round: only the repaint after a resize puts the screen right.
    told_early: bool,
    /// The loop has a reason to turn.
    woken: bool,
    log: Option<Vec<String>>,
}

impl Outside {
    fn say(&mut self, what: impl FnOnce() -> String) {
        if let Some(log) = &mut self.log {
            log.push(what());
        }
    }

    fn write(&mut self) -> bool {
        let moved = lock(&self.wire).stuck.is_empty() && self.writer.step();
        if moved {
            self.say(|| "  the writer steps".into());
        }
        moved
    }

    fn read(&mut self, most: usize) -> bool {
        let mut wire = lock(&self.wire);
        let n = most.min(wire.queue.len());
        let mut scrolls = 0;
        for byte in wire.queue.drain(..n) {
            // it ends whatever had begun
            if byte == 0x18 {
                self.begun.clear();
            }
            self.begun.push(byte);
            let whole = match self.begun[..] {
                [0x1b] | [0x1b, b'['] => false,
                [0x1b, b'[', .., last] => (0x40..0x7f).contains(&last),
                [lead, ..] => self.begun.len() == (lead.leading_ones() as usize).max(1),
                [] => false,
            };
            if whole {
                scrolls += usize::from(matches!(self.begun[..], [0x1b, .., b'S' | b'T']));
                self.screen.feed(&self.begun);
                self.begun.clear();
            }
        }
        wire.scrolls += scrolls;
        wire.refill();
        drop(wire);
        if n > 0 {
            self.say(|| format!("  the terminal reads {n}"));
        }
        n > 0
    }

    fn resize(&mut self) {
        let of =
            |rng: &mut Rng, most| 1 + if rng.one_in(8) { rng.below(4) } else { rng.below(most) };
        let size = Size::new(of(&mut self.rng, 45) as i32, of(&mut self.rng, 14) as i32);
        self.take_on_size();
        self.handle.resize(size);
        self.woken = true;
        self.say(|| format!("  the terminal says it is {}x{}", size.w, size.h));
        self.coming = Some((size, EARLY));
        if self.rng.one_in(2) {
            self.take_on_size();
        } else {
            self.told_early = true;
            // it hears of frames for another size from here on
            self.screen.resize(self.screen.width(), self.screen.height());
        }
    }

    fn take_on_size(&mut self) {
        if let Some((size, _)) = self.coming.take() {
            self.screen.resize(size.w, size.h);
            self.say(|| format!("  the terminal is {}x{}", size.w, size.h));
        }
    }

    /// Before the clock moves on by `by`.
    fn pass(&mut self, by: Duration) {
        if let Some((_, left)) = &mut self.coming {
            *left = left.saturating_sub(by);
            if left.is_zero() {
                self.take_on_size();
            }
        }
    }

    /// Something happens, or nothing.
    fn happen(&mut self) {
        match self.rng.below(8) {
            0..=3 if self.rng.one_in(self.lazy.0) => _ = self.write(),
            4..=6 if self.rng.one_in(self.lazy.1) => {
                let most = [3, 40, 400, usize::MAX][self.rng.below(4) as usize];
                self.read(most);
            }
            7 if self.rng.one_in(10) => self.take_on_size(),
            7 if self.resizes && self.rng.one_in(50) => self.resize(),
            _ => {}
        }
    }

    fn drain(&mut self) {
        while self.write() || self.read(usize::MAX) {}
    }
}

/// How often what the test is about came up.
#[derive(Debug, Default)]
struct Seen {
    checks: usize,
    waited: usize,
    dropped: u64,
    cuts: usize,
    parts: usize,
    scrolls: usize,
}

fn page(size: Size, rows: usize) -> (Ui<Plain>, Id<Container>, Vec<Id<Label>>) {
    let mut ui = Ui::new(size.w, size.h);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::column());
    let mut row = |i| {
        let label = ui.add(root, Label::new(format!("row {i}")));
        ui.style_mut(label).unwrap().height = Some(1);
        label
    };
    let labels = (0..rows).map(&mut row).collect();
    (ui, root, labels)
}

/// Gives it a terminal at the end of `wire`, and a writer that has no thread.
fn connect(
    ui: &mut Ui<Plain>,
    wire: &Arc<Mutex<Wire>>,
    chunk: usize,
    direct: bool,
) -> (ByHand, HeadlessHandle) {
    let terminal = HeadlessTerminal::new(ui.size()).unwrap();
    let handle = terminal.handle();
    ui.connect(terminal).unwrap();
    let (presenter, writer) = ByHand::new(Box::new(End(wire.clone(), true)), chunk);
    let direct = direct.then(|| Box::new(End(wire.clone(), false)) as Box<_>);
    ui.host.as_mut().unwrap().presenter = presenter.with_direct(direct);
    (writer, handle)
}

struct Play {
    ui: Ui<Plain>,
    out: Arc<Mutex<Outside>>,
    labels: Vec<Id<Label>>,
    lines: Id<Lines>,
    menus: Vec<WidgetId>,
    seen: Seen,
}

impl Play {
    fn new(seed: u64, log: bool) -> Self {
        let mut rng = Rng(seed);
        let size = Size::new(40, 10);
        let (mut ui, root, labels) = page(size, LABELS);
        ui.set_hardware_scroll(rng.one_in(2));
        let mut settings = ui.overlay_settings();
        settings.animate = rng.one_in(3);
        settings.shadows = rng.one_in(3);
        ui.set_overlay_settings(settings);
        let lines = ui.add(root, Lines { top: 0, painted: None });
        ui.style_mut(lines).unwrap().height = Some(5);
        let room = [30, 300, 4096][rng.below(3) as usize];
        let chunk = [20, 200, 64 * 1024][rng.below(3) as usize];
        let wire = Arc::new(Mutex::new(Wire { room, ..Wire::default() }));
        let (writer, handle) = connect(&mut ui, &wire, chunk, rng.one_in(2));
        let out = Arc::new(Mutex::new(Outside {
            rng,
            wire,
            writer,
            handle,
            screen: {
                let mut screen = TerminalScreen::new(size.w, size.h);
                screen.mixed_sizes = true;
                screen
            },
            begun: Vec::new(),
            lazy: (1, 1),
            resizes: true,
            coming: None,
            told_early: false,
            woken: true,
            log: log.then(Vec::new),
        }));
        let theirs = Arc::downgrade(&out);
        lock(&out).writer.meanwhile(Box::new(move || {
            if let Some(out) = theirs.upgrade() {
                lock(&out).happen();
            }
        }));
        Self { ui, out, labels, lines, menus: Vec::new(), seen: Seen::default() }
    }

    fn below(&self, n: u64) -> u64 {
        lock(&self.out).rng.below(n)
    }

    fn say(&self, what: impl FnOnce() -> String) {
        lock(&self.out).say(what);
    }

    fn turn(&mut self) {
        self.say(|| "turn".into());
        lock(&self.out).woken = false;
        self.ui.turn(&mut Plain);
        self.seen.waited += usize::from(self.ui.unsent);
    }

    fn advance(&mut self, by: Duration) {
        lock(&self.out).pass(by);
        self.ui.clock_mut().advance(by);
    }

    /// Something the app does.
    fn act(&mut self) {
        match self.below(9) {
            0..=2 => {
                let (at, n) = (self.below(LABELS as u64) as usize, self.below(1000));
                let fill = if n % 3 == 0 { "漢" } else { "x" };
                let text = format!("new {n:03} {}", fill.repeat(n as usize % 20));
                self.say(|| format!("row {at} reads {text:?}"));
                self.ui.get_mut(self.labels[at]).unwrap().set_text(&text);
            }
            3 | 4 => {
                let by = self.below(7) as i32 - 3;
                self.say(|| format!("the lines move by {by}"));
                self.ui.get_mut(self.lines).unwrap().top += by;
            }
            5 | 6 => {
                let at = Point::new(self.below(40) as i32, self.below(12) as i32);
                let items = 1 + self.below(3) as u32;
                self.say(|| format!("a menu of {items} opens at {},{}", at.x, at.y));
                let items = (0..items).map(|i| MenuItem::new(format!("item {i}"), i)).collect();
                let menu = self.ui.open(ContextMenu::new(items, at));
                self.menus.push(menu.into());
            }
            7 => {
                if let Some(menu) = self.menus.pop() {
                    self.say(|| "the last menu closes".into());
                    self.ui.close(menu);
                }
            }
            _ => {
                self.say(|| "all menus close".into());
                for menu in self.menus.drain(..) {
                    self.ui.close(menu);
                }
            }
        }
    }

    /// A few things happen, then all comes to rest.
    fn round(&mut self) -> Result<(), String> {
        let lazy = [1, 1, 4, 30];
        for _ in 0..self.below(12) {
            if self.below(3) == 0 {
                let lazy = (lazy[self.below(4) as usize], lazy[self.below(4) as usize]);
                lock(&self.out).lazy = lazy;
            }
            if self.below(6) > 0 {
                self.act();
            }
            for _ in 0..[0, 1, 5, 20][self.below(4) as usize] {
                lock(&self.out).happen();
            }
            if self.below(3) > 0 {
                self.turn();
            }
            let by = [0, 1, 17, 60, 130][self.below(5) as usize];
            self.advance(Duration::from_millis(by));
        }
        // no more resizes, nobody sleeps for long, and the loop runs as long as it finds
        // something to do
        let lazy = (1 + self.below(4), 1 + self.below(4));
        let mut out = lock(&self.out);
        (out.resizes, out.lazy) = (false, lazy);
        drop(out);
        for _ in 0..200 {
            if !lock(&self.out).woken && self.ui.sleep_limit() != Some(Duration::ZERO) {
                let mut out = lock(&self.out);
                out.drain();
                let right = !out.told_early || self.ui.sleep_limit().is_none();
                drop(out);
                if right {
                    self.check()?;
                }
            }
            if !lock(&self.out).woken {
                match self.ui.sleep_limit() {
                    None => {
                        let mut out = lock(&self.out);
                        (out.resizes, out.told_early) = (true, false);
                        return Ok(());
                    }
                    Some(limit) => {
                        let limit = if limit.is_zero() { FRAME } else { limit };
                        self.advance(limit);
                    }
                }
            }
            self.turn();
        }
        Err("the loop never sleeps".into())
    }

    fn check(&mut self) -> Result<(), String> {
        self.seen.checks += 1;
        let (out, drawn) = (lock(&self.out), self.ui.screen());
        let sizes = [(drawn.width(), drawn.height()), (out.screen.width(), out.screen.height())];
        if sizes[0] != sizes[1] || !out.begun.is_empty() {
            return Err(format!("sizes {sizes:?}, left in the terminal {:?}", out.begun));
        }
        match out.screen.mismatch(drawn) {
            Some(at) => Err(format!("a wrong cell at {at:?} of {:?}", sizes[0])),
            None => Ok(()),
        }
    }
}

/// Six rounds of one seed. Answers what went wrong and, with `log`, all that led to it.
fn play(seed: u64, log: bool, seen: &mut Seen) -> Result<(), (String, Vec<String>)> {
    let mut play = Play::new(seed, log);
    for round in 0..6 {
        play.say(|| format!("-- round {round}"));
        if let Err(what) = play.round() {
            return Err((what, lock(&play.out).log.take().unwrap_or_default()));
        }
    }
    seen.checks += play.seen.checks;
    seen.waited += play.seen.waited;
    seen.dropped += play.ui.host.as_ref().unwrap().presenter.dropped();
    let wire = lock(&play.out).wire.clone();
    let wire = lock(&wire);
    seen.cuts += wire.cuts;
    seen.parts += wire.parts;
    seen.scrolls += wire.scrolls;
    Ok(())
}

#[test]
fn whatever_the_order_of_loop_writer_and_terminal_the_screen_ends_right() {
    let mut seen = Seen::default();
    for seed in 0..3000 {
        if let Err((what, _)) = play(seed, false, &mut seen) {
            let (_, log) = play(seed, true, &mut seen).expect_err("the same again");
            panic!("seed {seed}: {what}\n{}", log.join("\n"));
        }
    }
    let Seen { checks, waited, dropped, cuts, parts, scrolls } = seen;
    let often = checks.min(waited).min(dropped as usize).min(parts).min(scrolls);
    assert!(often > 2000 && cuts > 200, "the scripts miss their ground: {seen:?}");
}

/// Who compares before that turn finds the row missing on the terminal.
#[test]
fn a_frame_behind_one_that_cannot_be_taken_back_goes_out_with_the_next_turn() {
    let (mut ui, _, rows) = page(Size::new(42, 13), 12);
    let wire = Arc::new(Mutex::new(Wire { room: usize::MAX, ..Wire::default() }));
    let (mut writer, _handle) = connect(&mut ui, &wire, 64 * 1024, false);
    let mut screen = TerminalScreen::new(42, 13);
    let mut arrive = |ui: &Ui<Plain>, writer: &mut ByHand| {
        while writer.step() {}
        screen.feed(lock(&wire).queue.make_contiguous());
        lock(&wire).queue.clear();
        screen.mismatch(ui.screen())
    };
    let text = |ui: &mut Ui<Plain>, row: usize, text| ui.get_mut(rows[row]).unwrap().set_text(text);
    text(&mut ui, 7, "new 325 xxxxx");
    ui.turn(&mut Plain);
    assert_eq!(arrive(&ui, &mut writer), None);

    // made for an idle writer, so nothing was kept to take it back with
    text(&mut ui, 0, "new 949 xxxxxxxxx");
    ui.turn(&mut Plain);
    text(&mut ui, 7, "new 831 xxxxxxxxxxx");
    ui.turn(&mut Plain);
    assert_eq!(ui.sleep_limit(), Some(Duration::ZERO), "it is drawn and still to be sent");
    assert_eq!(arrive(&ui, &mut writer), Some((5, 7)));

    ui.turn(&mut Plain);
    assert_eq!(arrive(&ui, &mut writer), None);
    assert_eq!(ui.sleep_limit(), None);
}
