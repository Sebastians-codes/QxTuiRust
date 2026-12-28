//! A moving picture that a graphics card draws, in the terminal this runs in.
//!
//!     zemes-card [size=1280x720] [fps=60] [secs=10] [card=NAME] [report=FILE] [early=60]
//!
//! Without `fps` a frame is drawn whenever the terminal wants one, without `secs` it runs until
//! `q`. `card` is a part of the name of the card that draws; without it the first one does. `r`
//! changes the size. The last line says where the frames go, and the report what became of them.
//!
//! `early` plays a broken program, for rule T21 of docs/PICTURE-PROTOCOL.md: each frame is drawn
//! that many times over, which keeps the card at it for a while, and said to be done at once. Where
//! the terminal looks whether the card is done, the picture wanders as evenly as ever; where it
//! doesn't, the squares jump. NVIDIA's driver always says that it is done, so for this rule another
//! card has to draw.

use std::error::Error;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Graphics, Picture, Ui, View, Widget};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::{CardFrames, Format, Target, Wait};
use qxtui::terminal::{KeyEvent, PosixTerminal};
use qxtui::{Color, Rect, Size};
use zemes_card::{Fault, Found, Gpu, Painter, Scene, cards};

const BACK: Color = Color::rgb(16, 18, 24);
const FRONT: Color = Color::rgb(200, 205, 215);

struct Player {
    picture: Picture,
    size: Size,
    small: bool,
    resize: Sender<Size>,
    status: String,
}

impl App for Player {
    type Msg = String;

    fn update(&mut self, _ui: &mut Ui<Self>, status: String) {
        self.status = status;
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        match key.ch {
            'q' => ui.quit(),
            'r' => {
                self.small = !self.small;
                let by = if self.small { 2 } else { 1 };
                // the player's thread may have ended, with the last frame left standing
                _ = self.resize.send(Size::new(self.size.w / by, self.size.h / by));
            }
            _ => {}
        }
    }
}

/// The picture over everything but the last row.
struct Screen;

impl Widget<Player> for Screen {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Player>, canvas: &mut Canvas<'_>) {
        let Size { w, h } = canvas.size();
        canvas.fill(BACK);
        let area = Rect::new(0, 0, w, h - 1);
        canvas.picture(area, cx.app.picture.id(), area, BACK);
        canvas.text(0, h - 1, &cx.app.status, TextStyle { fg: FRONT, bg: BACK, bold: false });
    }

    fn watch(&self, cx: &View<'_, Player>) -> u64 {
        let Graphics { colors, cell } = cx.graphics();
        let mut state = DefaultHasher::new();
        (colors, cell, &cx.app.status).hash(&mut state);
        state.finish()
    }
}

struct Options {
    size: Size,
    fps: Option<f64>,
    secs: Option<f64>,
    card: String,
    report: Option<PathBuf>,
    early: Option<u64>,
}

fn options() -> Result<Options, Box<dyn Error>> {
    let size = Size::new(1280, 720);
    let card = String::new();
    let mut o = Options { size, fps: None, secs: None, card, report: None, early: None };
    for arg in std::env::args().skip(1) {
        match arg.split_once('=').unwrap_or((&arg, "")) {
            ("size", size) => {
                let (w, h) = size.split_once('x').ok_or("size=1280x720")?;
                o.size = Size::new(w.parse()?, h.parse()?);
            }
            ("fps", fps) => o.fps = Some(fps.parse()?),
            ("secs", secs) => o.secs = Some(secs.parse()?),
            ("card", card) => o.card = card.into(),
            ("report", file) => o.report = Some(file.into()),
            ("early", times) => o.early = Some(times.parse()?),
            _ => return Err(format!("what is {arg}?").into()),
        }
    }
    Ok(o)
}

/// What became of the frames.
#[derive(Default)]
struct Log {
    /// Each frame's number, and when it was handed to the card.
    drawn: Vec<(u64, Instant)>,
    on_card: usize,
    unusable: usize,
    no_buffer: usize,
    /// From there to the screen, and when that was.
    shown: Vec<(Duration, Instant)>,
}

impl Log {
    fn look(&mut self, frames: &CardFrames) {
        let Some(shown) = frames.shown() else { return };
        if self.shown.last().is_some_and(|(_, at)| *at >= shown.at) {
            return;
        }
        if let Some((_, drawn)) = self.drawn.iter().rev().find(|(n, _)| *n == shown.frame) {
            self.shown.push((shown.at.saturating_duration_since(*drawn), shown.at));
        }
    }

    fn report(&self, card: &str, took: Duration) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let mut out = String::new();
        let mut spread = |what: &str, mut all: Vec<Duration>| {
            all.sort_unstable();
            let Some(longest) = all.last() else { return };
            let (half, most) = (all[all.len() / 2], all[all.len() * 95 / 100]);
            let (half, most, longest) = (ms(half), ms(most), ms(*longest));
            _ = writeln!(out, "{what}: half {half:.2} ms, 95 % {most:.2}, longest {longest:.2}");
        };
        spread("handed to the card to shown", self.shown.iter().map(|(age, _)| *age).collect());
        let gaps = self.shown.windows(2).map(|two| two[1].1.saturating_duration_since(two[0].1));
        spread("between two shown", gaps.collect());
        let rate = |n: usize| n as f64 / took.as_secs_f64();
        let (all, on_card) = (self.drawn.len(), self.on_card);
        _ = writeln!(out, "{card}: {on_card} frames on the card, {} by memory", all - on_card);
        let (drawn, shown) = (rate(all), rate(self.shown.len()));
        _ = write!(out, "drawn {drawn:.1} a second, shown {shown:.1}, ");
        _ = writeln!(out, "no buffer {}, unusable {}", self.no_buffer, self.unusable);
        out
    }
}

fn play(
    mut frames: CardFrames,
    gpu: &Arc<Gpu>,
    o: &Options,
    sizes: &Receiver<Size>,
    say: impl Fn(String),
) -> Result<Log, Fault> {
    let mut log = Log::default();
    // before the painter, so that it goes after it: the painter waits until the card is done
    // with what it drew, and that copies out of the scene
    let mut scene = Scene::new(gpu, frames.size())?;
    let mut painter = Painter::new(gpu);
    painter.early = o.early.is_some();
    let over = o.early.unwrap_or(0);
    let start = Instant::now();
    let (mut n, mut next, mut told) = (0, start, start);
    loop {
        let now = Instant::now();
        if o.secs.is_some_and(|secs| (now - start).as_secs_f64() >= secs) {
            return Ok(log);
        }
        match sizes.try_recv() {
            Ok(size) => frames.resize(size),
            Err(TryRecvError::Empty) => {}
            // the app has gone; at a rate of its own nothing else tells
            Err(TryRecvError::Disconnected) => return Ok(log),
        }
        log.look(&frames);
        match o.fps {
            Some(_) if now < next => {
                thread::sleep((next - now).min(Duration::from_millis(1)));
                continue;
            }
            Some(fps) => {
                let late = now - Duration::from_millis(50);
                next = (next + Duration::from_secs_f64(1.0 / fps)).max(late);
            }
            None => match frames.wait(Duration::from_millis(100)) {
                Wait::Draw => log.look(&frames),
                Wait::Over => return Ok(log),
                Wait::Hidden | Wait::Late => continue,
            },
        }
        let Some(target) = frames.begin() else {
            log.no_buffer += 1;
            continue;
        };
        let (size, on_card) = (target.size(), matches!(target, Target::Card(_)));
        if scene.size != size {
            // making one waits for all that the card was given, so none still needs the old one
            scene = Scene::new(gpu, size)?;
        }
        let begun = Instant::now();
        match painter.show(target, &[], |device, commands, into| {
            // far from where it ends up, so that a frame shown too early is seen
            (1..=over).for_each(|k| scene.draw(n + k * 13, device, commands, into));
            scene.draw(n, device, commands, into);
        })? {
            Some(number) => {
                log.drawn.push((number, begun));
                log.on_card += usize::from(on_card);
                n += 1;
            }
            None => log.unusable += 1,
        }
        if now - told >= Duration::from_secs(1) {
            let recent = |at: &Instant| now.saturating_duration_since(*at).as_secs() < 1;
            let rate = log.shown.iter().rev().take_while(|(_, at)| recent(at)).count();
            let place = if on_card { "the terminal's buffers" } else { "memory" };
            let Size { w, h } = size;
            say(format!("{} draws {w}x{h} into {place}, {rate} a second", gpu.found.name));
            told = now;
        }
    }
}

/// The first card with this in its name.
fn choose(name: &str) -> Result<Found, String> {
    let all = cards();
    let names: Vec<&str> = all.iter().map(|card| &*card.name).collect();
    let found = names.iter().position(|has| has.contains(name));
    let none = || format!("no card named {name:?} can share its pictures; there are: {names:?}");
    Ok(all[found.ok_or_else(none)?].clone())
}

fn main() -> Result<(), Box<dyn Error>> {
    let o = options()?;
    let gpu = Arc::new(choose(&o.card)?.open()?);
    let mut ui = Ui::new(80, 24);
    ui.root(Screen);
    let (picture, frames) = ui.video(o.size, Format::Bgrx);
    let frames = frames.on_card(gpu.found.card());
    let (resize, sizes) = channel();
    let mut app = Player { picture, size: o.size, small: false, resize, status: String::new() };
    ui.connect(PosixTerminal::new()?)?;
    let sender = ui.sender();
    let player = thread::spawn(move || {
        let start = Instant::now();
        let log = play(frames, &gpu, &o, &sizes, |line| sender.post(line));
        let report = log.map(|log| log.report(&gpu.found.name, start.elapsed()));
        if let (Some(file), Ok(report)) = (&o.report, &report) {
            std::fs::write(file, report).expect("the report can be written");
        }
        if o.secs.is_some() || report.is_err() {
            sender.run(|ui, _| ui.quit());
        }
        report
    });
    ui.run(&mut app);
    // the picture first: without it the player has nothing left to do
    drop(app);
    drop(ui);
    let report = player.join().map_err(|_| "the player's thread panicked")??;
    print!("{report}");
    Ok(())
}
