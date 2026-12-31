//! One script, drawn every way a terminal can take it: as escape codes, as cells in memory both
//! have, and with changes from one to the other at any moment. What is in front of the user is
//! always a frame the app drew, never an older one than before, and the newest at rest.

use std::process::Command;
use std::time::Instant;

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::drawings::Web;
use super::orders::Rng;
use super::*;
use crate::anim::Clock;
use crate::core::{ContextMenu, MenuItem};
use crate::render::{Anchor, Caret, CaretShape, GROUND, Kind, Mask, Says, Shape, Style, TextStyle};
use crate::terminal::pictures::tests::far::{Cards, Far, Fault, Manner, Zemes};
use crate::terminal::pictures::tests::glass::Counts;
use crate::terminal::{HeadlessHandle, HeadlessTerminal};
use crate::terminal::{Key, MouseKind};
use crate::testing::ScreenCell;
use crate::widgets::{Modal, Setting, SettingsSection, SettingsView, TreeItem, TreeView};
use crate::{Color, Point};

mod steps;

const SCREEN: Size = Size::new(40, 12);
const LABELS: usize = 3;
/// Longer than a machine with much else to do takes for an answer.
const LONG: Duration = Duration::from_secs(20);

struct Plain;

impl App for Plain {
    type Msg = u32;

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: u32) {}
}

/// Lines in every look there is, from `top` on. What stands in one hangs on its number and on
/// how often it was changed.
struct Page {
    top: i32,
    changes: [u32; 32],
}

impl Styled for Page {}

impl Widget<Plain> for Page {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Plain>, canvas: &mut Canvas<'_>) {
        canvas.scrolls(canvas.bounds(), self.top);
        canvas.fill(Color::DEFAULT);
        for y in 0..canvas.height() {
            let line = self.top + y;
            let changes = self.changes[line.rem_euclid(32) as usize];
            let mut rng = Rng((line as u64) << 32 | u64::from(changes));
            let mut x = 0;
            while x < canvas.width() {
                x += piece(&mut rng, canvas, x, y).max(1) + rng.below(4) as i32;
            }
        }
    }
}

fn piece(rng: &mut Rng, canvas: &mut Canvas<'_>, x: i32, y: i32) -> i32 {
    const PIECES: [&str; 8] = ["line", "漢字", "a", "🙂", "one two", "   ", "é", "xxxxxxxx"];
    const COLORS: [Color; 5] = [
        Color::DEFAULT,
        Color::palette(3),
        Color::rgb(10, 200, 30),
        Color::palette(200),
        Color::rgb(0, 0, 0),
    ];
    let mut color = || COLORS[rng.below(5) as usize];
    let (style, line) = (TextStyle { fg: color(), bg: color(), bold: false }, color());
    let columns = canvas.text(x, y, PIECES[rng.below(8) as usize], style);
    let mut looks = Style::NONE;
    if rng.one_in(3) {
        looks = looks.with(Style::from_bits(1 << rng.below(8)));
        looks = looks.with(Style::from_bits(1 << rng.below(8)));
    }
    for x in x..x + columns {
        if let Some(cell) = canvas.cell(x, y) {
            cell.set_style(looks);
        }
    }
    if rng.one_in(3) {
        canvas.underline(x, y, columns, line);
    }
    columns
}

#[derive(Clone, Copy, Debug)]
enum Act {
    Say(usize, u64),
    Change(i32),
    Scroll(i32),
    Open(Point, u32),
    Close,
    CloseAll,
    Caret(Option<Caret>),
    Resize(Size),
    /// Another program gets the terminal; with true the screen stays up.
    Away(bool),
    Reattach,
    Turn,
    Rest,
}

fn script(rng: &mut Rng) -> Vec<Act> {
    let mut size = SCREEN;
    let mut acts = Vec::new();
    for _ in 0..20 + rng.below(30) {
        let mut at = |past: i32| {
            let mut side = |of: i32| rng.below((of + past) as u64) as i32;
            Point::new(side(size.w), side(size.h))
        };
        let (near, far) = (at(0), at(4));
        acts.push(match rng.below(60) {
            0..=6 => Act::Say(rng.below(LABELS as u64) as usize, rng.below(1000)),
            7..=13 => Act::Change(rng.below(32) as i32),
            14..=21 => Act::Scroll(rng.below(7) as i32 - 3),
            22..=25 => Act::Open(near, 1 + rng.below(3) as u32),
            26 | 27 => Act::Close,
            28 => Act::CloseAll,
            29..=32 => {
                let shape = [CaretShape::Block, CaretShape::Underline, CaretShape::Bar];
                let shape = shape[rng.below(3) as usize];
                let caret = Caret { x: far.x, y: far.y, shape, blink: rng.one_in(2) };
                Act::Caret((!rng.one_in(4)).then_some(caret))
            }
            33 | 34 => {
                size = Size::new(1 + rng.below(50) as i32, 1 + rng.below(16) as i32);
                Act::Resize(size)
            }
            35 => Act::Away(rng.one_in(2)),
            36 if rng.one_in(2) => Act::Reattach,
            37..=43 => Act::Rest,
            _ => Act::Turn,
        });
    }
    acts.push(Act::Rest);
    acts
}

/// A screen as a user sees it.
#[derive(Clone, Debug, PartialEq)]
struct Sight {
    size: Size,
    cells: Vec<ScreenCell>,
    caret: Option<(i32, i32)>,
}

impl Sight {
    fn drawn(ui: &Ui<Plain>) -> Self {
        let cells = ui.screen();
        let size = Size::new(cells.width(), cells.height());
        let at = |i: i32| ScreenCell::printed(cells, i % size.w, i / size.w).seen();
        let caret = ui.renderer.caret;
        let caret = caret.map(|c| (c.x.clamp(0, size.w - 1), c.y.clamp(0, size.h - 1)));
        Self { size, cells: (0..size.w * size.h).map(at).collect(), caret }
    }

    fn shown(screen: &TerminalScreen) -> Self {
        Self {
            size: Size::new(screen.width(), screen.height()),
            cells: screen.cells().iter().map(|cell| cell.seen()).collect(),
            caret: screen.caret().map(|(x, y, _)| (x, y)),
        }
    }

    /// Where the two differ.
    fn unlike(&self, other: &Self) -> String {
        if (self.size, self.caret) != (other.size, other.caret) {
            let two = [(self.size, self.caret), (other.size, other.caret)];
            return format!("size and caret {two:?}");
        }
        let at = self.cells.iter().zip(&other.cells).position(|(a, b)| a != b);
        at.map_or("nothing".into(), |at| {
            let place = (at as i32 % self.size.w, at as i32 / self.size.w);
            format!("{place:?}: {:?}, {:?}", self.cells[at], other.cells[at])
        })
    }
}

struct Play {
    ui: Ui<Plain>,
    handle: HeadlessHandle,
    far: Far,
    page: Id<Page>,
    labels: Vec<Id<Label>>,
    menus: Vec<WidgetId>,
    /// The frames drawn that the user has not seen a later one than.
    drawn: Vec<Sight>,
    /// The terminal's own screen was changed by another than the app: until it shows the newest
    /// frame it may show anything.
    loose: bool,
    /// How many frames it was told of over its connection.
    frames: usize,
    allowed: bool,
    /// Nothing goes wrong, so at rest the cells have to come from shared memory.
    shares: bool,
    /// How often there was nothing to do before something came.
    waits: usize,
}

fn manner(zemes: Zemes) -> Manner {
    Manner {
        kitty: false,
        files: false,
        zemes,
        cards: Cards::No,
        silent: false,
        only_whole: false,
        cells: true,
    }
}

impl Play {
    fn new(zemes: Zemes, scroll: bool) -> Self {
        let mut ui = Ui::new(SCREEN.w, SCREEN.h);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_hardware_scroll(scroll);
        let mut settings = ui.overlay_settings();
        settings.animate = false;
        ui.set_overlay_settings(settings);
        let root = ui.root(Container::column());
        let mut label = |n| {
            let label = ui.add(root, Label::new(format!("row {n}")));
            ui.style_mut(label).unwrap().height = Some(1);
            label
        };
        let labels = (0..LABELS).map(&mut label).collect();
        let page = ui.add(root, Page { top: 0, changes: [0; 32] });
        ui.style_mut(page).unwrap().grow = 1.0;
        let terminal = HeadlessTerminal::new(SCREEN).unwrap();
        let handle = terminal.handle();
        handle.input(b"\x1bP>|foot(1.2)\x1b\\");
        ui.connect(terminal).unwrap();
        let mut far = Far::new(manner(zemes));
        far.own = Some(TerminalScreen::new(SCREEN.w, SCREEN.h));
        Self {
            ui,
            handle,
            far,
            page,
            labels,
            menus: Vec::new(),
            drawn: Vec::new(),
            loose: true,
            frames: 0,
            allowed: true,
            shares: false,
            waits: 0,
        }
    }

    fn turn(&mut self) -> Result<(), String> {
        self.draw();
        self.arrive()
    }

    /// A turn whose output is still on its way to the terminal.
    fn draw(&mut self) {
        self.ui.look_at_terminal();
        self.ui.turn(&mut Plain);
        self.ui.drain();
        let drawn = Sight::drawn(&self.ui);
        if self.drawn.last() != Some(&drawn) {
            self.drawn.push(drawn);
        }
    }

    /// The terminal takes what was sent, and what it shows is looked at.
    fn arrive(&mut self) -> Result<(), String> {
        let out = self.handle.take_output();
        let answers = self.far.take(&out);
        if !answers.is_empty() {
            self.handle.input(answers.as_bytes());
        }
        if let Some(broken) = self.far.broken().first() {
            return Err(broken.clone());
        }
        let shown = Sight::shown(&self.far.visible());
        let counts = self.far.counts();
        let frames = counts.whole + counts.parts;
        let told = std::mem::replace(&mut self.frames, frames) != frames;
        // one that came may be gone again
        let told = told && self.far.shows_cells();
        let Some(newest) = self.drawn.last() else { return Ok(()) };
        if told && shown != *newest {
            return Err(format!("the frame that came is another one: {}", shown.unlike(newest)));
        }
        match self.drawn.iter().position(|drawn| *drawn == shown) {
            Some(at) => {
                self.drawn.drain(..at);
                self.loose &= self.drawn.len() > 1;
                Ok(())
            }
            None if self.loose => Ok(()),
            None => Err(format!("nobody drew what is shown: {}", shown.unlike(newest))),
        }
    }

    fn woken(&self, limit: Duration) -> bool {
        let fds = self.ui.terminal_fds();
        let mut fds: Vec<_> =
            fds.iter().flatten().map(|fd| PollFd::new(fd, PollFlags::IN)).collect();
        assert!(!fds.is_empty(), "nothing to sleep on");
        let limit = Timespec::try_from(limit).unwrap();
        poll(&mut fds, Some(&limit)).unwrap() > 0
    }

    /// Runs as an app does, a turn for each reason there is, until `done` or for too long.
    fn until(&mut self, done: impl Fn(&Self) -> bool) -> Result<(), String> {
        let end = Instant::now() + LONG;
        for _ in 0..500 {
            if !self.woken(Duration::ZERO) {
                match self.ui.sleep_limit() {
                    Some(limit) => self.ui.clock_mut().advance(limit),
                    None if done(self) => return Ok(()),
                    None => {
                        self.waits += 1;
                        while !self.woken(Duration::from_millis(5)) {
                            // the terminal does some things without a word to the app
                            if done(self) {
                                return Ok(());
                            }
                            if Instant::now() > end {
                                let stands = self.stands();
                                return Err(format!("nothing wakes the app any more: {stands}"));
                            }
                        }
                    }
                }
            }
            self.turn()?;
        }
        Err("the app never sleeps".into())
    }

    fn settled(&self) -> bool {
        self.drawn.last().is_some_and(|newest| Sight::shown(&self.far.visible()) == *newest)
    }

    fn stands(&self) -> String {
        let shown = Sight::shown(&self.far.visible());
        let unlike = self.drawn.last().map(|drawn| shown.unlike(drawn));
        format!("{unlike:?}, {} drawn, loose {}", self.drawn.len(), self.loose)
    }

    /// Answers what is shown once nothing happens any more.
    fn rest(&mut self) -> Result<Sight, String> {
        self.until(|play| (!play.shares || play.far.shows_cells()) && play.settled())?;
        // it may have been drawn before as well, with another in between
        self.drawn.drain(..self.drawn.len() - 1);
        self.loose = false;
        let (shape, caret) = (self.far.visible().caret(), self.ui.renderer.caret);
        if shape.map(|c| c.2) != caret.map(Caret::decscusr) {
            return Err(format!("the caret {caret:?} is shown as {shape:?}"));
        }
        Ok(self.drawn[0].clone())
    }

    fn act(&mut self, act: Act) -> Result<Option<Sight>, String> {
        let ui = &mut self.ui;
        match act {
            Act::Say(row, n) => {
                let fill = if n % 3 == 0 { "漢" } else { "x" };
                let text = format!("new {n:03} {}", fill.repeat(n as usize % 20));
                ui.get_mut(self.labels[row]).unwrap().set_text(&text);
            }
            Act::Change(line) => ui.get_mut(self.page).unwrap().changes[line as usize] += 1,
            Act::Scroll(by) => ui.get_mut(self.page).unwrap().top += by,
            Act::Open(at, items) => {
                let items = (0..items).map(|i| MenuItem::new(format!("item {i}"), i)).collect();
                self.menus.push(ui.open(ContextMenu::new(items, at)).into());
            }
            Act::Close => self.menus.pop().into_iter().for_each(|menu| ui.close(menu)),
            Act::CloseAll => self.menus.drain(..).for_each(|menu| ui.close(menu)),
            Act::Caret(caret) => {
                ui.renderer.caret = caret;
                // a frame though no widget paints
                ui.unsent = true;
            }
            Act::Resize(size) => {
                self.handle.resize(size);
                self.far.own.as_mut().unwrap().resize(size.w, size.h);
                self.loose = true;
            }
            Act::Away(keep) => {
                ui.run_external(&mut Command::new("true"), keep);
                self.loose = true;
                self.arrive()?;
            }
            Act::Reattach => {
                ui.reattach();
                self.loose = true;
                self.arrive()?;
            }
            Act::Turn => self.turn()?,
            Act::Rest => return self.rest().map(Some),
        }
        Ok(None)
    }

    fn allow(&mut self, allowed: bool) {
        self.allowed = allowed;
        self.ui.allow_shared_cells(allowed);
    }

    /// Something goes wrong, or another way is wanted.
    fn trouble(&mut self, rng: &mut Rng) {
        let fault = match rng.below(15) {
            0 => Fault::Refuse,
            1 if rng.one_in(3) => Fault::Misfit,
            2 => Fault::TakeBack,
            3..=5 => Fault::Move,
            6 => Fault::Unwatched,
            7 => Fault::HangUp,
            8 | 9 => Fault::Keep,
            10 => Fault::Hide,
            _ => return self.allow(!self.allowed),
        };
        if fault == Fault::HangUp && self.far.shows_cells() {
            // on its way back to escape codes the app may have printed a later frame than the
            // cells the terminal now puts over it
            let own = Sight::shown(self.far.own.as_ref().unwrap());
            self.loose |= self.drawn.contains(&own);
        }
        self.far.fail(fault);
        if fault == Fault::HangUp {
            self.far.looked();
        }
    }

    /// The app ends.
    fn end(mut self) -> Result<Counts, String> {
        drop(self.ui);
        self.far.take(&self.handle.take_output());
        match self.far.broken().first() {
            Some(broken) => Err(broken.clone()),
            None if self.far.shows_cells() => Err("the cells outlive the app".into()),
            None => Ok(self.far.counts()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Printed,
    Shared(Zemes),
    /// From one to the other, and with everything that goes wrong on the way.
    Changing(Zemes),
}

const WAYS: [Way; 6] = [
    Way::Printed,
    Way::Shared(Zemes::Here),
    Way::Shared(Zemes::Elsewhere),
    Way::Changing(Zemes::Here),
    Way::Changing(Zemes::Elsewhere),
    Way::Changing(Zemes::Moving),
];

/// Answers what was in front of the user at each rest.
fn play(seed: u64, way: Way) -> Result<(Vec<Sight>, Counts), String> {
    let mut rng = Rng(seed);
    let scroll = rng.one_in(2);
    let acts = script(&mut rng);
    let zemes = match way {
        Way::Printed => Zemes::No,
        Way::Shared(zemes) | Way::Changing(zemes) => zemes,
    };
    let mut play = Play::new(zemes, scroll);
    play.shares = matches!(way, Way::Shared(_));
    let mut rests = Vec::new();
    for (at, act) in acts.into_iter().enumerate() {
        let failed = |what| format!("seed {seed}, {way:?}, step {at} {act:?}: {what}");
        if matches!(way, Way::Changing(_)) && at > 0 && rng.one_in(6) {
            play.trouble(&mut rng);
        }
        rests.extend(play.act(act).map_err(failed)?);
    }
    let counts = play.end().map_err(|what| format!("seed {seed}, {way:?}, the end: {what}"))?;
    Ok((rests, counts))
}

#[test]
fn every_way_shows_the_same_screen() {
    const SEEDS: u64 = 240;
    const THREADS: u64 = 8;
    let run = |first: u64| -> Result<[Counts; 6], String> {
        let mut all = [Counts::default(); 6];
        for seed in (first..SEEDS).step_by(THREADS as usize) {
            let mut printed = None;
            for (all, way) in all.iter_mut().zip(WAYS) {
                let (rests, counts) = play(seed, way)?;
                all.add(counts);
                let printed = printed.get_or_insert_with(|| rests.clone());
                if let Some(at) = printed.iter().zip(&rests).position(|(a, b)| a != b) {
                    let unlike = printed[at].unlike(&rests[at]);
                    return Err(format!("seed {seed}, {way:?}, rest {at}: {unlike}"));
                }
            }
        }
        Ok(all)
    };
    let mut all = [Counts::default(); 6];
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..THREADS).map(|first| scope.spawn(move || run(first))).collect();
        for thread in threads {
            let some = thread.join().unwrap().unwrap_or_else(|what| panic!("{what}"));
            all.iter_mut().zip(some).for_each(|(all, some)| all.add(some));
        }
    });
    println!("{all:#?}");
    let [printed, here, elsewhere, changing @ ..] = all;
    assert_eq!(printed.whole + printed.parts, 0);
    // about half of what the scripts come to, for some of it hangs on who is first
    for counts in [here, elsewhere] {
        assert!(counts.whole > 250 && counts.parts > 500 && counts.moves > 180, "{counts:?}");
        assert!(counts.lined > 700 && counts.copied > 180 && counts.torn > 10, "{counts:?}");
    }
    for counts in changing {
        assert!(counts.whole > 150 && counts.parts > 120 && counts.moves > 40, "{counts:?}");
        assert!(counts.lined > 250 && counts.copied > 80 && counts.torn > 5, "{counts:?}");
        assert!(counts.printed > 50 && counts.kept > 50, "{counts:?}");
    }
}

/// An app at rest on cells from shared memory.
fn sharing(zemes: Zemes) -> Play {
    let mut play = Play::new(zemes, true);
    play.shares = true;
    play.rest().unwrap();
    play.shares = false;
    play
}

impl Play {
    /// The app goes back to escape codes, and the terminal hasn't read them yet.
    fn on_the_way_back(&mut self) {
        self.ui.allow_shared_cells(false);
        for _ in 0..3 {
            self.ui.turn(&mut Plain);
            self.ui.drain();
        }
    }
}

/// Whatever its first hello said of windows.
#[test]
fn cells_go_to_a_terminal_whose_window_is_gone_and_to_the_next_window() {
    for zemes in [Zemes::Moving, Zemes::Elsewhere] {
        let mut play = sharing(zemes);
        play.shares = true;
        for (n, fault) in [Fault::Move, Fault::Vanish, Fault::Move].into_iter().enumerate() {
            play.far.fail(fault);
            play.far.looked();
            if fault == Fault::Vanish {
                // longer than the terminal has to say what is next
                std::thread::sleep(Duration::from_millis(1200));
            }
            play.act(Act::Say(0, n as u64)).unwrap();
            play.rest().unwrap_or_else(|what| panic!("{zemes:?}, {n}: {what}"));
        }
        play.end().unwrap();
    }
}

#[test]
fn a_new_size_refused_on_the_way_back_to_escape_codes_is_printed() {
    let mut play = sharing(Zemes::Here);
    play.on_the_way_back();
    play.far.fail(Fault::Refuse);
    play.ui.allow_shared_cells(true);
    play.act(Act::Resize(Size::new(30, 10))).unwrap();
    // the last cells, cut off, can look just as the new frame does
    play.until(|play| !play.far.shows_cells()).unwrap();
    play.rest().unwrap();
    // and another size is asked for again
    play.act(Act::Resize(SCREEN)).unwrap();
    play.shares = true;
    play.rest().unwrap();
}

#[test]
fn a_lost_answer_on_the_way_back_to_escape_codes_is_not_waited_for() {
    let mut play = sharing(Zemes::Here);
    play.on_the_way_back();
    assert_eq!(play.far.take(&play.handle.take_output()), "\x1b[?62;22c");
    assert!(play.far.shows_cells());
    play.until(|play| !play.far.shows_cells()).unwrap();
    play.rest().unwrap();
}

#[test]
fn buffers_for_cells_that_never_come_are_not_waited_for() {
    let mut play = sharing(Zemes::Here);
    play.far.fail(Fault::Ignore);
    play.act(Act::Resize(Size::new(30, 10))).unwrap();
    // the last cells, cut off, can look just as the new frame does
    play.until(|play| !play.far.shows_cells()).unwrap();
    play.rest().unwrap();
}

/// A box of the theme's control ground, two rows high.
struct Raised;

impl Styled for Raised {}

impl Widget<Plain> for Raised {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Plain>, canvas: &mut Canvas<'_>) {
        let area = Rect::new(0, 0, 4, 2);
        canvas.shape(Shape { area, fill_alpha: 255, ..Shape::default() });
        canvas.text(0, 0, "ok", TextStyle::default());
    }
}

#[test]
fn shapes_are_laid_only_for_a_terminal_that_draws_them() {
    for draws in [false, true] {
        let mut play = Play::new(Zemes::Here, false);
        if draws {
            play.far.draws_shapes();
        }
        let root = play.ui.root(Container::column());
        let raised = play.ui.add(root, Raised);
        play.ui.style_mut(raised).unwrap().height = Some(2);
        play.shares = true;
        play.rest().unwrap();
        let laid = play.ui.screen().shapes().to_vec();
        assert_eq!(laid.len(), usize::from(draws), "{laid:?}");
        if draws {
            assert_eq!(laid[0].area, Rect::new(0, 0, 4, 2));
            play.ui.allow_shapes(false);
            play.turn().unwrap();
            play.rest().unwrap();
            assert!(play.ui.screen().shapes().is_empty());
        }
    }
}

#[test]
fn a_pop_up_lies_on_a_shadow_and_a_box_over_the_page_and_leaves_with_them() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    let root = play.ui.root(Container::column());
    let raised = play.ui.add(root, Raised);
    play.ui.style_mut(raised).unwrap().height = Some(2);
    play.shares = true;
    play.rest().unwrap();
    let items = vec![MenuItem::new("one", 1), MenuItem::new("two", 2)];
    let menu = play.ui.open(ContextMenu::new(items, Point::new(1, 1)));
    play.turn().unwrap();
    play.rest().unwrap();
    let screen = play.ui.overlays.shown().expect("composed");
    let kinds: Vec<Kind> = screen.shapes().iter().map(|shape| shape.kind).collect();
    // the button under it, the menu with its shadow, though the cells have none, and the
    // menu's rows, the current one raised with its strip and the other there to fade in
    let row = [Kind::Shadow, Kind::Box, Kind::Box];
    let menu_shapes = [&[Kind::Shadow, Kind::Box], &row[..], &row].concat();
    assert_eq!(kinds[0], Kind::Box, "{:?}", screen.shapes());
    assert_eq!(kinds[1..], menu_shapes, "{:?}", screen.shapes());
    let [_, shadow, boxed, ..] = screen.shapes() else { unreachable!() };
    assert_eq!((shadow.area, boxed.radius), (boxed.area, play.ui.theme().shapes.popup_radius));
    // the cells beside the box let the shadow show
    let (right, under) = (boxed.area.right(), boxed.area.bottom());
    assert_ne!(screen.mark(right, boxed.area.y + 1) & GROUND, 0);
    assert_ne!(screen.mark(boxed.area.x + 1, under) & GROUND, 0);
    assert_eq!(screen.mark(right + 3, boxed.area.y + 1), 0);
    play.ui.close(menu);
    play.turn().unwrap();
    play.rest().unwrap();
    assert_eq!(play.ui.screen().shapes().len(), 1);
}

/// A button as an app writes one: a ground of its own over all of it, and no part named.
struct Plate;

impl Styled for Plate {}

impl Widget<Plain> for Plate {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Plain>, canvas: &mut Canvas<'_>) {
        let bg = Color::rgb(60, 60, 70);
        canvas.fill(bg);
        canvas.text(1, 0, "go", TextStyle { bg, ..TextStyle::default() });
    }
}

#[test]
fn what_is_pressed_and_filled_with_one_ground_is_drawn_as_a_control() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    let root = play.ui.root(Container::column());
    let plate = play.ui.add(root, Plate);
    let style = play.ui.style_mut(plate).unwrap();
    (style.width, style.height) = (Some(4), Some(1));
    play.shares = true;
    play.rest().unwrap();
    let screen = play.ui.screen();
    let body = screen.shapes().iter().find(|s| s.stands == Some(Color::rgb(60, 60, 70)));
    assert_eq!(body.map(|s| (s.kind, s.area.h)), Some((Kind::Box, 1)), "{:?}", screen.shapes());
    assert_eq!((screen.mark(0, 0), screen.mark(2, 0)), (GROUND, GROUND));
}

#[test]
fn the_row_the_pointer_leaves_stays_in_the_shapes_to_fade_out() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    let root = play.ui.root(Container::column());
    let tree = TreeItem::new("r", "r").child(TreeItem::new("a", "a"));
    let tree = play.ui.add(root, TreeView::new(tree.child(TreeItem::new("b", "b"))).without_root());
    play.ui.style_mut(tree).unwrap().height = Some(4);
    let settings = play.ui.overlay_settings();
    play.ui.set_overlay_settings(OverlaySettings { animate: true, ..settings });
    play.shares = true;
    play.rest().unwrap();
    let over = |play: &mut Play, y| {
        let event = MouseEvent {
            x: 2,
            y,
            button: 3,
            kind: MouseKind::Motion,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        play.ui.dispatch_mouse(&mut Plain, &event);
        play.turn().unwrap();
        play.rest().unwrap();
        // the tree's second row: its alpha and fade, if it is there
        let row = play.ui.screen().shapes().iter().find(|s| (s.area.y, s.kind) == (1, Kind::Box));
        row.map(|s| (s.fill_alpha, s.fade > 0))
    };
    assert_eq!(over(&mut play, 1), Some((255, true)));
    assert_eq!(over(&mut play, 0), Some((0, true)));
    assert_eq!(over(&mut play, 3), None, "only the row left last stays");
    // an app with its animations off has the same shapes, and nothing fades
    play.ui.set_overlay_settings(settings);
    assert_eq!(over(&mut play, 1), Some((255, false)));
    assert_eq!(over(&mut play, 0), Some((0, false)));
    assert!(play.ui.screen().shapes().iter().all(|shape| shape.fade == 0));
}

/// The cell `text` starts at on the screen.
fn found(play: &Play, text: &str) -> (i32, i32) {
    let screen = play.ui.screen();
    let row =
        |y| (0..SCREEN.w).map(|x| screen.get(x, y).map_or(' ', |c| c.ch())).collect::<String>();
    (0..SCREEN.h)
        .find_map(|y| row(y).find(text).map(|at| (row(y)[..at].chars().count() as i32, y)))
        .unwrap()
}

/// The pointer at a cell of the screen, the button down or up there.
fn point(play: &mut Play, x: i32, y: i32, kind: MouseKind, button: i32) {
    let event =
        MouseEvent { x, y, button, kind, px: -1, py: -1, shift: false, ctrl: false, alt: false };
    play.ui.dispatch_mouse(&mut Plain, &event);
    play.turn().unwrap();
    // a click keeps the app's clock running
    if kind == MouseKind::Motion {
        play.rest().unwrap();
    }
}

#[test]
fn a_hovered_settings_row_keeps_the_hue_of_the_terminals_own_ground() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    play.ui.root(Container::column());
    let items = ["One", "Two"].map(|t| Setting::toggle(t, |_: &Plain| true, |_| 0)).into();
    play.ui.open(SettingsView::new("Settings", vec![SettingsSection::new("All", items)]));
    play.shares = true;
    play.rest().unwrap();
    play.handle.input(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\");
    play.turn().unwrap();
    play.rest().unwrap();
    let (x, two) = found(&play, "Two");
    let card = |play: &Play| {
        let shapes = play.ui.screen().shapes();
        let on = |s: &&Shape| s.kind == Kind::Box && s.area.contains(x, two) && s.fill_alpha > 0;
        shapes.iter().rfind(on).unwrap().fill
    };
    let rest = card(&play);
    point(&mut play, x, two, MouseKind::Motion, 3);
    let over = card(&play);
    assert_ne!(over, rest, "the pointer lights the row");
    assert!(over.b() - over.r() >= 10 && over.r() == over.g(), "{over:?}");
}

#[test]
fn a_dialog_button_looks_pressed_while_it_is_held() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    play.ui.root(Container::column());
    play.ui.open(Modal::new("Ask").chip("ok").chip("cancel"));
    play.shares = true;
    play.rest().unwrap();
    let (x, y) = found(&play, "cancel");
    let button = |play: &Play| {
        let shapes = play.ui.screen().shapes();
        let on = |s: &&Shape| s.kind == Kind::Box && s.area.contains(x, y) && s.fill_alpha > 0;
        shapes.iter().rfind(on).unwrap().fill
    };
    point(&mut play, x, y, MouseKind::Motion, 3);
    let over = button(&play);
    point(&mut play, x, y, MouseKind::Press, 0);
    let held = button(&play);
    assert!(held.luma() < over.luma(), "{held:?} {over:?}");
    point(&mut play, x, y, MouseKind::Release, 0);
    assert_eq!(button(&play), over);
}

#[test]
fn a_repaint_lays_no_ground_over_the_widgets_own_shapes() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    play.ui.root(Container::column());
    let items = ["One", "Two"].map(|t| Setting::toggle(t, |_: &Plain| true, |_| 0)).into();
    play.ui.open(SettingsView::new("Settings", vec![SettingsSection::new("All", items)]));
    play.shares = true;
    play.rest().unwrap();
    // painted again, the cells still hold the switch's colour where its track is laid
    play.handle.input(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\");
    play.turn().unwrap();
    play.rest().unwrap();
    let (x, y) = found(&play, "●");
    point(&mut play, x, y, MouseKind::Motion, 3);
    let shapes = play.ui.screen().shapes();
    let here: Vec<&Shape> = shapes.iter().filter(|s| s.area.contains(x, y)).collect();
    let track = here.iter().position(|s| s.area.w == 5 && s.area.h == 1).unwrap();
    assert_ne!(here[track - 1].kind, Kind::Ground, "{here:?}");
}

/// An app at rest that shows a web over a terminal that draws it.
fn drawing_web() -> (Play, Id<Web>) {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_drawings();
    let root = play.ui.root(Container::column());
    let web = play.ui.add(root, Web::new().grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    (play, web)
}

/// Cells of braille on the screen.
fn dots(play: &Play) -> usize {
    let cells = Sight::drawn(&play.ui).cells;
    cells.iter().filter(|cell| ('\u{2800}'..='\u{28FF}').contains(&cell.ch)).count()
}

fn frames(play: &Play) -> usize {
    let counts = play.far.counts();
    counts.whole + counts.parts
}

/// So many marks on the web, and the app at rest with `there` of them at the terminal.
fn many_marks(play: &mut Play, web: Id<Web>, marks: usize, there: &[usize]) {
    let shown = play.ui.get_mut(web).unwrap();
    let one = shown.marks[0];
    shown.marks.edit().resize(marks, one);
    play.turn().unwrap();
    // the cells are blank either way: only the drawings tell
    play.until(|play| !play.ui.unsent && marks_there(play) == there).unwrap();
    play.rest().unwrap();
}

/// The marks of the web's drawings as the terminal has them.
fn marks_there(play: &Play) -> Vec<usize> {
    play.far.drawn().iter().map(|drawn| drawn.marks.len()).collect()
}

#[test]
fn a_drawing_larger_than_the_buffers_gets_larger_ones() {
    let (mut play, web) = drawing_web();
    let rings = play.far.counts().rings;
    many_marks(&mut play, web, 200_000, &[200_000, 1]);
    assert_eq!((play.far.counts().rings, dots(&play)), (rings + 1, 0));
    // a few more find room in them
    many_marks(&mut play, web, 201_000, &[201_000, 1]);
    assert_eq!(play.far.counts().rings, rings + 1);
}

#[test]
fn a_drawing_the_terminal_refuses_the_room_for_is_made_of_dots() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_drawings();
    play.far.draws_no_more_than(1 << 20);
    let root = play.ui.root(Container::column());
    let web = play.ui.add(root, Web::new().grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    assert_eq!((marks_there(&play).len(), dots(&play)), (2, 0));
    // the small one is still drawn, and the large one shows
    many_marks(&mut play, web, 200_000, &[1]);
    assert!(dots(&play) > 0);
    assert_eq!(play.ui.get(web).map(|web| web.marks.len()), Some(200_000));
    // small again, it is drawn again
    many_marks(&mut play, web, 2, &[2, 1]);
    assert_eq!(dots(&play), 0);
}

#[test]
fn room_refused_at_a_new_size_is_asked_for_less_until_there_is_some() {
    let (mut play, web) = drawing_web();
    many_marks(&mut play, web, 200_000, &[200_000, 1]);
    let rings = play.far.counts().rings;
    // what there was is more than it has now
    play.far.draws_no_more_than(1 << 20);
    play.act(Act::Resize(Size::new(30, 8))).unwrap();
    play.until(|play| !play.ui.unsent && marks_there(play) == [1]).unwrap();
    play.rest().unwrap();
    assert!(dots(&play) > 0);
    assert_eq!(play.far.counts().rings, rings + 1);
}

/// A web that, before it is next painted, puts another in the place of the one under it.
struct Swap {
    web: Web,
    under: Option<(WidgetId, Id<Web>)>,
}

impl Styled for Swap {}

impl Widget<Plain> for Swap {
    type Event = ();

    fn prepare(&mut self, cx: &mut Cx<'_, Plain, ()>) {
        if let Some((parent, under)) = self.under.take() {
            cx.ui.remove(under);
            cx.ui.add(parent, Web::new().grow(1.0));
        }
    }

    fn paint(&mut self, cx: &View<'_, Plain>, canvas: &mut Canvas<'_>) {
        Widget::<Plain>::paint(&mut self.web, cx, canvas);
    }
}

#[test]
fn a_drawing_widget_put_in_while_another_paints_has_no_place_yet() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_drawings();
    let root = play.ui.root(Container::column());
    let top = play.ui.add(root, Swap { web: Web::new(), under: None }.grow(1.0));
    let under = play.ui.add(root, Web::new().grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    let swap = play.ui.get_mut(top).unwrap();
    swap.under = Some((root.into(), under));
    // more for the one above, so those after it are to be painted again
    let one = swap.web.marks[0];
    swap.web.marks.edit().resize(10_000, one);
    play.turn().unwrap();
    play.until(|play| !play.ui.unsent && marks_there(play) == [10_000, 1, 3, 1]).unwrap();
}

#[test]
fn drawings_that_fit_one_by_one_but_not_together_are_not_cut() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_drawings();
    play.far.draws_no_more_than(1 << 20);
    let root = play.ui.root(Container::column());
    let top = play.ui.add(root, Web::new().grow(1.0));
    let under = play.ui.add(root, Web::new().grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    assert_eq!((marks_there(&play), dots(&play)), (vec![3, 1, 3, 1], 0));
    // about 1 MB each, and there is room for 1.5: the second is made of dots
    many_marks(&mut play, top, 40_000, &[40_000, 1, 3, 1]);
    many_marks(&mut play, under, 40_000, &[40_000, 1, 1]);
    assert!(dots(&play) > 0);
    // the one above needs less, and the one under it is judged again, untouched
    many_marks(&mut play, top, 2, &[2, 1, 40_000, 1]);
    assert_eq!(dots(&play), 0);
    many_marks(&mut play, top, 40_000, &[40_000, 1, 1]);
    assert!(dots(&play) > 0);
    // and two of one widget
    many_marks(&mut play, top, 2, &[2, 1, 40_000, 1]);
    let web = play.ui.get_mut(under).unwrap();
    let one = web.ring[0];
    web.ring.edit().resize(40_000, one);
    play.turn().unwrap();
    play.until(|play| !play.ui.unsent && marks_there(play) == [2, 1, 40_000]).unwrap();
    play.rest().unwrap();
    assert!(dots(&play) > 0);
}

#[test]
fn an_older_terminal_is_given_what_it_takes() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_drawings();
    play.far.is_older();
    let root = play.ui.root(Container::column());
    let web = play.ui.add(root, Web::new().grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    let rings = play.far.counts().rings;
    many_marks(&mut play, web, 200_000, &[1 << 16, 0]);
    assert_eq!((play.far.counts().rings, dots(&play)), (rings, 0));
    assert!(play.far.drawn()[0].marks.iter().all(|mark| mark.len() == 5));
}

#[test]
fn a_drawing_comes_to_the_terminal_as_the_app_has_it_in_every_frame() {
    let (mut play, web) = drawing_web();
    let mut rng = Rng(5);
    for n in 0..300 {
        let shown = play.ui.get_mut(web).unwrap();
        match rng.below(6) {
            0 => {
                let at = rng.below(5) as usize;
                shown.points.edit()[at] = [rng.below(40) as f32, rng.below(40) as f32];
            }
            1 => {
                let ring = shown.ring.edit();
                ring[0].alpha = rng.below(256) as u8;
            }
            2 if shown.marks.len() < 900 => {
                let more = shown.marks[0];
                shown.marks.edit().extend(std::iter::repeat_n(more, rng.below(500) as usize));
            }
            2 => shown.marks.edit().truncate(2),
            3 if n % 9 == 0 => {
                let size = Size::new(20 + rng.below(20) as i32, 6 + rng.below(6) as i32);
                play.act(Act::Resize(size)).unwrap();
            }
            _ => shown.camera.zoom = 0.5 + rng.below(100) as f32 / 40.0,
        }
        play.turn().unwrap();
        if rng.one_in(3) {
            // the cells are blank before and after: only the drawing tells the frames apart
            let zoom = play.ui.get(web).unwrap().camera.zoom.to_bits();
            let shows = |play: &Play| play.far.drawn().iter().all(|drawn| drawn.record[5] == zoom);
            play.until(|play| play.settled() && !play.ui.unsent && shows(play)).unwrap();
            play.rest().unwrap();
            let web = play.ui.get(web).unwrap();
            let drawn = play.far.drawn();
            assert_eq!(drawn.len(), 2);
            for (drawn, marks) in drawn.iter().zip([&web.marks, &web.ring]) {
                let points = web.points.iter().map(|point| point.map(f32::to_bits));
                assert_eq!(drawn.points, points.collect::<Vec<_>>());
                assert_eq!(
                    drawn.marks,
                    marks.iter().map(|m| m.words().to_vec()).collect::<Vec<_>>()
                );
                assert_eq!(drawn.record[5], web.camera.zoom.to_bits());
            }
        }
    }
    assert!(frames(&play) > 150, "{}", frames(&play));
}

#[test]
fn a_still_drawing_sends_nothing_and_a_list_alone_makes_a_frame() {
    let (mut play, web) = drawing_web();
    let before = frames(&play);
    for _ in 0..5 {
        play.ui.invalidate(web);
        play.turn().unwrap();
    }
    play.rest().unwrap();
    assert_eq!(frames(&play), before);
    play.ui.get_mut(web).unwrap().ring.edit()[0].alpha = 100;
    play.turn().unwrap();
    play.rest().unwrap();
    assert_eq!(frames(&play), before + 1);
    assert_eq!(play.far.drawn()[1].marks[0][5] >> 8 & 0xFF, 100);
}

#[test]
fn a_drawing_is_braille_at_once_when_the_cells_go_another_way() {
    let (mut play, _) = drawing_web();
    assert_eq!(dots(&play), 0);
    play.allow(false);
    play.shares = false;
    // no frame between with neither
    while play.ui.store.sharp.is_some() {
        assert_eq!(dots(&play), 0);
        play.turn().unwrap();
    }
    assert!(dots(&play) > 10);
    play.rest().unwrap();
    play.allow(true);
    play.shares = true;
    play.rest().unwrap();
    assert_eq!((dots(&play), play.far.drawn().len()), (0, 2));
}

#[test]
fn a_terminal_that_draws_shapes_and_no_drawings_gets_braille() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    let root = play.ui.root(Container::column());
    play.ui.add(root, Web::new().grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    assert!(play.ui.screen().shapes().iter().all(|shape| shape.kind != Kind::Drawing));
    assert!(dots(&play) > 10);
    assert!(play.far.shows_cells() && play.far.drawn().is_empty());
}

#[test]
fn what_scrolls_is_told_only_to_a_terminal_that_lets_it_glide() {
    let mut there = Vec::new();
    for glides in [false, true] {
        let mut play = Play::new(Zemes::Here, false);
        play.far.draws_drawings();
        if glides {
            play.far.lets_glide();
        }
        // without animation nothing glides
        let settings = play.ui.overlay_settings();
        play.ui.set_overlay_settings(OverlaySettings { animate: true, ..settings });
        let root = play.ui.root(Container::row());
        let rows = (1..40).map(|n| TreeItem::new(n, format!("row {n}")));
        let rows = rows.fold(TreeItem::new(0, "root"), TreeItem::child);
        let tree = play.ui.add(root, TreeView::new(rows).without_root().grow(1.0));
        play.ui.add(root, Web::new().width(12));
        play.ui.focus(tree);
        play.shares = true;
        play.rest().unwrap();
        for row in [0, 5, 30, 38, 2] {
            while play.ui.get(tree).unwrap().selected() != Some(&(row + 1)) {
                let down = play.ui.get(tree).unwrap().selected().is_none_or(|&at| at <= row);
                let key = KeyEvent::of(if down { Key::Down } else { Key::Up });
                play.ui.dispatch_key(&mut Plain, &key);
            }
            play.turn().unwrap();
            play.rest().unwrap();
            assert_eq!(play.far.drawn().len(), 2, "the drawing beside it stays");
            let records = play.far.gliding();
            let of = |kind: u32| records.iter().filter(move |r| r[2] & 0xFF == kind);
            let areas: Vec<i32> = of(8).map(|r| r[3] as i32).collect();
            let marks: Vec<u32> = of(1).map(|r| r[9] >> 16).collect();
            if glides {
                let offset = play.ui.screen().scrolled()[0].offset;
                assert_eq!(areas, [offset], "{records:x?}");
                there.push((offset, marks));
            } else {
                assert!(records.is_empty(), "{records:x?}");
            }
        }
        // cells that go another way take it all along
        play.allow(false);
        play.shares = false;
        play.rest().unwrap();
        assert!(play.ui.screen().scrolled().is_empty());
    }
    assert!(there.iter().any(|(offset, _)| *offset > 20), "{there:?}");
    assert!(there.iter().all(|(_, marks)| !marks.is_empty() && *marks == there[0].1), "{there:?}");
}

/// A name at a place of its own beside a few rows of others, over a terminal that draws it.
struct Labels {
    names: Vec<([f32; 2], String)>,
    anchor: Anchor,
}

impl Styled for Labels {}

impl<A: App> Widget<A> for Labels {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        for (at, name) in &self.names {
            canvas.free_text(*at, name, TextStyle::default(), self.anchor);
        }
    }
}

/// An app at rest that shows the names over a terminal that draws free texts.
fn labelled(names: &[([f32; 2], &str)]) -> (Play, Id<Labels>) {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_texts();
    let root = play.ui.root(Container::column());
    let names = names.iter().map(|&(at, name)| (at, name.to_string())).collect();
    let labels = Labels { names, anchor: Anchor::Middle };
    let labels = play.ui.add(root, labels.grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    (play, labels)
}

/// The places and texts of what the terminal draws, counted from the screen's first cell.
fn placed(play: &Play) -> Vec<([f32; 2], String)> {
    let texts = play.far.placed().into_iter().map(|placed| {
        let [x, y] = [placed.record[0] as i16, (placed.record[0] >> 16) as i16].map(f32::from);
        let [right, down] = [placed.record[3], placed.record[4]].map(f32::from_bits);
        ([x + right, y + down], placed.text)
    });
    texts.collect()
}

#[test]
fn free_texts_come_to_the_terminal_where_the_app_has_them_in_every_frame() {
    let (mut play, labels) = labelled(&[]);
    let mut rng = Rng(11);
    let words = ["one", "two words", "界 wide", "é", "a longer name than most"];
    let mut most = 0;
    for _ in 0..200 {
        let shown = play.ui.get_mut(labels).unwrap();
        let mut quarters = |most: u64| rng.below(most * 4) as f32 / 4.0;
        // one to a row, so that none covers another
        let at = |quarters: &mut dyn FnMut(u64) -> f32, row: usize| {
            [quarters(24), row as f32 * 2.0 + quarters(1)]
        };
        match shown.names.len() {
            row @ 0..4 => {
                let name = words[quarters(5) as usize].to_string();
                shown.names.push((at(&mut quarters, row), name));
            }
            _ if quarters(6) < 1.0 => shown.names.clear(),
            many => {
                let row = quarters(many as u64) as usize;
                shown.names[row].0 = at(&mut quarters, row);
            }
        }
        play.turn().unwrap();
        play.rest().unwrap();
        // two frames may differ in nothing but the place of a text
        let want = play.ui.get(labels).unwrap().names.clone();
        play.until(|play| play.settled() && !play.ui.unsent && placed(play) == want).unwrap();
        most = most.max(want.len());
    }
    assert!(most == 4 && frames(&play) > 150, "{}", frames(&play));
}

#[test]
fn a_moving_free_text_makes_a_frame_and_sends_its_string_once() {
    let (mut play, labels) = labelled(&[([12.0, 2.0], "a name")]);
    let of = |play: &Play| play.far.placed()[0].record[5];
    let (place, mut before) = (of(&play), frames(&play));
    for n in 0..40 {
        // within its cells, and out of them
        let to = [12.0 + n as f32 / 8.0, 2.25];
        play.ui.get_mut(labels).unwrap().names[0].0 = to;
        play.turn().unwrap();
        play.rest().unwrap();
        play.until(|play| placed(play) == [(to, "a name".to_string())]).unwrap();
        assert_eq!((of(&play), frames(&play)), (place, before + 1));
        before += 1;
    }
    for _ in 0..5 {
        play.ui.invalidate(labels);
        play.turn().unwrap();
    }
    play.rest().unwrap();
    assert_eq!(frames(&play), before, "at rest nothing is sent");
}

/// A line that stays, and under it rows with a name each that stands between two of them.
struct Named {
    top: i32,
}

impl Styled for Named {}

impl<A: App> Widget<A> for Named {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let Size { w, h } = canvas.size();
        let rows = Rect::new(0, 1, w, h - 1);
        canvas.scrolls(rows, self.top);
        canvas.fill(Color::DEFAULT);
        canvas.free_text([4.5, 0.0], "stays", TextStyle::default(), Anchor::Start);
        let mut canvas = canvas.clipped(rows);
        // the one before the first may still show its lower part
        for row in (self.top - 1).max(0)..self.top + h {
            let at = [w as f32 / 2.0, (1 + row - self.top) as f32 + 0.25];
            canvas.free_text(at, &format!("name {row}"), TextStyle::default(), Anchor::Middle);
        }
    }
}

#[test]
fn a_free_text_in_rows_that_scroll_goes_with_them() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_texts();
    play.far.lets_glide();
    let settings = play.ui.overlay_settings();
    play.ui.set_overlay_settings(OverlaySettings { animate: true, ..settings });
    let root = play.ui.root(Container::column());
    let page = play.ui.add(root, Named { top: 0 }.grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    let mut cut = 0;
    for top in [0, 3, 4, 9, 7, 0] {
        play.ui.get_mut(page).unwrap().top = top;
        play.ui.invalidate(page);
        play.turn().unwrap();
        play.rest().unwrap();
        let [area] = play.far.gliding()[..] else { panic!("{:x?}", play.far.gliding()) };
        assert_eq!((area[2], area[3] as i32), (8, top));
        let place = |r: &[u32]| {
            let [x, y] = [r[0] as i16, (r[0] >> 16) as i16].map(i32::from);
            Rect::new(x, y, (r[1] & 0xFFFF) as i32, (r[1] >> 16) as i32)
        };
        let rows = place(&area);
        let (texts, places) = (play.far.placed(), placed(&play));
        assert!(texts.len() as i32 >= rows.h, "{} texts", texts.len());
        for (text, ([_, y], name)) in texts.iter().zip(places) {
            // what lies wholly in the area goes along, and what reaches out of it stands
            let at = place(&text.record);
            let Some(row) = name.strip_prefix("name ") else {
                assert!(at.intersect(rows).is_empty(), "{name}: {at:?} in {rows:?}");
                continue;
            };
            assert_eq!(at.intersect(rows), at, "{name}: {at:?} in {rows:?}");
            let row: i32 = row.parse().unwrap();
            assert_eq!(y, (rows.y + row - top) as f32 + 0.25, "{name}, first row {top}");
            cut += usize::from(row < top);
        }
    }
    assert!(cut > 0, "none was cut at the edge");
}

#[test]
fn a_store_that_is_full_leaves_a_free_text_to_its_cells_until_there_is_a_new_one() {
    let (mut play, labels) = labelled(&[]);
    let rings = play.far.counts().rings;
    // the terminal's store holds 4096 bytes
    for n in 0..60 {
        let name = format!("{n} {}", "x".repeat(200));
        play.ui.get_mut(labels).unwrap().names = vec![([12.5, 1.5], name.clone())];
        play.turn().unwrap();
        play.until(|play| placed(play).iter().any(|placed| placed.1 == name)).unwrap();
    }
    play.rest().unwrap();
    assert!(play.far.counts().rings > rings + 1);
}

#[test]
fn a_free_text_is_plain_cells_at_once_when_they_go_another_way() {
    let (mut play, _) = labelled(&[([12.25, 2.5], "a name")]);
    let marked = |play: &Play| {
        let screen = play.ui.screen();
        let cells = (0..screen.height()).flat_map(|y| (0..screen.width()).map(move |x| (x, y)));
        cells.filter(|&(x, y)| screen.mark(x, y) != 0).count()
    };
    let read = |play: &Play| {
        let cells = Sight::drawn(&play.ui).cells;
        let all: String = cells.iter().map(|cell| cell.ch).collect();
        all.contains("a name")
    };
    assert!(marked(&play) > 0 && read(&play));
    play.allow(false);
    play.shares = false;
    while play.ui.store.texts {
        assert!(read(&play));
        play.turn().unwrap();
    }
    // no frame between with neither
    assert_eq!((marked(&play), read(&play)), (0, true));
    play.rest().unwrap();
    play.allow(true);
    play.shares = true;
    play.rest().unwrap();
    assert_eq!((play.far.placed().len(), read(&play)), (1, true));
}

#[test]
fn a_terminal_that_draws_shapes_and_no_free_texts_gets_cells_without_marks() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    let root = play.ui.root(Container::column());
    let names = vec![([12.25, 2.5], "a name".to_string())];
    play.ui.add(root, Labels { names, anchor: Anchor::End }.grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    assert!(play.ui.screen().shapes().iter().all(|shape| shape.kind != Kind::Text));
    assert!(play.far.shows_cells() && play.far.placed().is_empty());
}

static MARK: Mask = Mask { bytes: &[200; 12], width: 3, height: 4 };

/// Two characters with a mask laid over them, which `over` writes on.
struct Marked {
    over: Option<&'static str>,
    /// The size of a cell it was last told.
    told: Option<Size>,
}

impl Styled for Marked {}

impl<A: App> Widget<A> for Marked {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        self.told = cx.mask_cell();
        let (at, says) = (Rect::new(2, 1, 2, 1), Says::Lines("()"));
        canvas.shape(Shape::mask(at, says, &MARK, [6, 5], Size::new(8, 16)));
        canvas.text(2, 1, "()", TextStyle::default());
        if let Some(over) = self.over {
            canvas.text(3, 1, over, TextStyle::default());
        }
    }
}

#[test]
fn a_mask_reaches_a_terminal_that_paints_it_at_the_size_it_was_drawn_for() {
    for zemes in [Zemes::Here, Zemes::Elsewhere] {
        let mut play = Play::new(zemes, false);
        play.far.paints_masks(8, 16);
        let root = play.ui.root(Container::column());
        let marked = play.ui.add(root, Marked { over: None, told: None }.grow(1.0));
        play.shares = true;
        play.rest().unwrap();
        play.until(|play| play.far.painted().len() == 1).unwrap();
        let painted = &play.far.painted()[0];
        assert_eq!((painted.record[0], painted.record[1]), (2 | 1 << 16, 2 | 1 << 16));
        assert_eq!((painted.record[3], painted.record[7]), (6 | 5 << 16, 8 | 16 << 16));
        assert_eq!(painted.bytes, [200; 12]);
        let sizes = (play.ui.device_cell(), play.ui.mask_cell());
        assert_eq!(sizes, (Some(Size::new(8, 16)), Some(Size::new(8, 16))), "{zemes:?}");

        // written over, the mask would hide it
        play.ui.get_mut(marked).unwrap().over = Some("!");
        play.until(|play| play.far.painted().is_empty()).unwrap();
        play.ui.get_mut(marked).unwrap().over = None;
        play.until(|play| play.far.painted().len() == 1).unwrap();

        // another zoom: the mask is not for those cells
        play.far.resizes_cells(9, 18);
        play.until(|play| play.far.painted().is_empty()).unwrap();
        assert_eq!(play.ui.device_cell(), Some(Size::new(9, 18)));
        assert_eq!(play.ui.get(marked).unwrap().told, Some(Size::new(9, 18)));
        play.far.resizes_cells(8, 16);
        play.until(|play| play.far.painted().len() == 1).unwrap();
    }
}

#[test]
fn a_terminal_that_says_no_cell_size_gets_no_mask() {
    let mut play = Play::new(Zemes::Here, false);
    play.far.draws_shapes();
    let root = play.ui.root(Container::column());
    play.ui.add(root, Marked { over: None, told: None }.grow(1.0));
    play.shares = true;
    play.rest().unwrap();
    assert_eq!((play.far.painted().len(), play.ui.mask_cell()), (0, None));
}
