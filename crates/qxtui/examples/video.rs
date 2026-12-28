//! A video in a terminal, by whatever way that has: shared buffers, kitty's protocol or cells.
//!
//!     cargo run --release --example video -- [size=1280x720] [fps=60] [secs=10] [way=text]
//!                                            [part] [report=FILE]
//!
//! Without `fps` a frame is drawn whenever the terminal wants one, without `secs` it runs until
//! `q`. `way` is one of shared, files, text and blocks, and leaves out the others; `part` changes
//! a tenth of the picture in each frame. `r` changes the size. What became of the frames goes
//! to the report.

use std::error::Error;
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Graphics, Picture, Ui, View, Widget};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::{Format, Frames, Wait, Ways};
use qxtui::terminal::{KeyEvent, PosixTerminal};
use qxtui::{Color, Rect, Size};

const BACK: Color = Color::rgb(16, 18, 24);
const FRONT: Color = Color::rgb(200, 205, 215);
/// The picture changes in this many bands, one a frame.
const BANDS: usize = 10;

struct Player {
    picture: Picture,
    small: bool,
    resize: mpsc::Sender<Size>,
    size: Size,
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
        let Graphics { colors, cell } = cx.graphics();
        let line = format!("{colors:?}, cells of {}x{}  {}", cell.w, cell.h, cx.app.status);
        canvas.text(0, h - 1, &line, TextStyle { fg: FRONT, bg: BACK, bold: false });
    }

    fn watch(&self, cx: &View<'_, Player>) -> u64 {
        let mut state = DefaultHasher::new();
        (cx.graphics(), &cx.app.status).hash(&mut state);
        state.finish()
    }
}

struct Options {
    size: Size,
    fps: Option<f64>,
    secs: Option<f64>,
    ways: Ways,
    part: bool,
    report: Option<PathBuf>,
}

fn options() -> Result<Options, Box<dyn Error>> {
    let mut o = Options {
        size: Size::new(1280, 720),
        fps: None,
        secs: None,
        ways: Ways::default(),
        part: false,
        report: None,
    };
    for arg in std::env::args().skip(1) {
        match arg.split_once('=').unwrap_or((&arg, "")) {
            ("size", size) => {
                let (w, h) = size.split_once('x').ok_or("size=1280x720")?;
                o.size = Size::new(w.parse()?, h.parse()?);
            }
            ("fps", fps) => o.fps = Some(fps.parse()?),
            ("secs", secs) => o.secs = Some(secs.parse()?),
            ("way", way) => {
                let only = |name| way == name;
                o.ways = Ways {
                    shared: only("shared"),
                    files: only("files"),
                    text: only("text"),
                    blocks: only("blocks"),
                };
            }
            ("part", _) => o.part = true,
            ("report", file) => o.report = Some(file.into()),
            _ => return Err(format!("what is {arg}?").into()),
        }
    }
    Ok(o)
}

/// What became of the frames.
#[derive(Default)]
struct Log {
    /// Each frame's number, and when its pixels were done.
    made: Vec<(u64, Instant)>,
    skipped: u32,
    /// How long drawing took.
    drawing: Vec<Duration>,
    /// From a frame's pixels to the screen, and when that was.
    shown: Vec<(Duration, Instant)>,
}

impl Log {
    fn look(&mut self, frames: &Frames) {
        let Some(shown) = frames.shown() else { return };
        if self.shown.last().is_some_and(|(_, at)| *at >= shown.at) {
            return;
        }
        if let Some((_, made)) = self.made.iter().rev().find(|(n, _)| *n == shown.frame) {
            self.shown.push((shown.at.saturating_duration_since(*made), shown.at));
        }
    }

    fn report(&self, took: Duration) -> String {
        let mut out = String::new();
        let rate = |n: usize| n as f64 / took.as_secs_f64();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let mut spread = |what: &str, mut all: Vec<Duration>| {
            all.sort_unstable();
            let Some(longest) = all.last() else { return };
            let (half, most) = (all[all.len() / 2], all[all.len() * 95 / 100]);
            let (half, most, longest) = (ms(half), ms(most), ms(*longest));
            _ = writeln!(out, "{what}: half {half:.2} ms, 95 % {most:.2}, longest {longest:.2}");
        };
        spread("drawing a frame", self.drawing.clone());
        spread("pixels done to shown", self.shown.iter().map(|(age, _)| *age).collect());
        let gaps = self.shown.windows(2).map(|two| two[1].1.saturating_duration_since(two[0].1));
        spread("between two shown", gaps.collect());
        let (made, shown) = (rate(self.made.len()), rate(self.shown.len()));
        _ = writeln!(out, "made {made:.1} a second, shown {shown:.1}, no buffer {}", self.skipped);
        out
    }
}

/// The colour of a band in the frame that changes it.
fn tint(frame: u64) -> [u8; 4] {
    [(frame * 7) as u8, (frame * 3) as u8, (frame * 11) as u8, 255]
}

/// Draws frame `n` from `still`, all of it or only what the buffer lacks.
fn draw(frames: &mut Frames, still: &[u8], n: u64, part: bool) -> Option<u64> {
    let mut frame = frames.begin()?;
    let Size { w, h } = frame.size();
    let (wide, high) = (w as usize * 4, h as usize);
    let age = u64::from(frame.age());
    let band = |n: u64| {
        let at = (n % BANDS as u64) as usize;
        high * at / BANDS..high * (at + 1) / BANDS
    };
    let (pixels, stride) = frame.rows().whole();
    if !part || age == 0 || age > BANDS as u64 {
        for (row, from) in pixels.chunks_mut(stride).zip(still.chunks_exact(wide)) {
            row[..wide].copy_from_slice(from);
        }
    }
    let (from, to) = if part { (0, w) } else { (w / 4, w / 2) };
    let lacks = if !part || age == 0 { BANDS as u64 } else { age.min(BANDS as u64) };
    for n in (n + 1).saturating_sub(lacks)..=n {
        for y in band(n) {
            let row = &mut pixels[y * stride..][from as usize * 4..to as usize * 4];
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&tint(n));
            }
        }
    }
    let ys = band(n);
    let changed = [Rect::new(from, ys.start as i32, to - from, ys.len() as i32)];
    Some(frame.show(if part && age > 0 { &changed } else { &[] }))
}

/// A picture with something in every corner, blue first.
fn still(size: Size) -> Vec<u8> {
    let at = |v: i32, of: i32| (v * 255 / of.max(1)) as u8;
    let mut out = Vec::with_capacity(size.w as usize * size.h as usize * 4);
    for y in 0..size.h {
        for x in 0..size.w {
            let (dx, dy) = (x - size.w * 3 / 4, y - size.h / 2);
            let ring = (dx * dx + dy * dy).isqrt() / 8 % 2 == 0;
            let red = if ring && x > size.w / 2 { 220 } else { 40 };
            out.extend_from_slice(&[at(x, size.w), at(y, size.h), red, 255]);
        }
    }
    out
}

fn play(
    mut frames: Frames,
    o: &Options,
    sizes: &mpsc::Receiver<Size>,
    say: impl Fn(String),
) -> Log {
    let mut log = Log::default();
    let mut picture = still(frames.size());
    let mut of = frames.size();
    let start = Instant::now();
    let (mut n, mut next, mut told) = (0, start, start);
    loop {
        let now = Instant::now();
        if o.secs.is_some_and(|secs| (now - start).as_secs_f64() >= secs) {
            return log;
        }
        match sizes.try_recv() {
            Ok(size) => frames.resize(size),
            Err(TryRecvError::Empty) => {}
            // the app has gone; at a rate of its own nothing else tells
            Err(TryRecvError::Disconnected) => return log,
        }
        log.look(&frames);
        if now - told >= Duration::from_secs(1) {
            let rate =
                log.shown.iter().rev().take_while(|(_, at)| now - *at < Duration::from_secs(1));
            say(format!("{of:?} {} a second", rate.count()));
            told = now;
        }
        match o.fps {
            Some(_) if now < next => {
                thread::sleep((next - now).min(Duration::from_millis(1)));
                continue;
            }
            Some(fps) => {
                next =
                    (next + Duration::from_secs_f64(1.0 / fps)).max(now - Duration::from_millis(50))
            }
            None => match frames.wait(Duration::from_millis(100)) {
                Wait::Draw => log.look(&frames),
                Wait::Over => return log,
                Wait::Hidden | Wait::Late => continue,
            },
        }
        if frames.size() != of {
            of = frames.size();
            picture = still(of);
        }
        let began = Instant::now();
        match draw(&mut frames, &picture, n, o.part) {
            Some(number) => {
                let done = Instant::now();
                log.drawing.push(done - began);
                log.made.push((number, done));
                n += 1;
            }
            None => log.skipped += 1,
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let o = options()?;
    let mut ui = Ui::new(80, 24);
    ui.root(Screen);
    ui.allow_pictures(o.ways);
    let (picture, frames) = ui.video(o.size, Format::Bgrx);
    let (resize, sizes) = mpsc::channel();
    let mut app = Player { picture, small: false, resize, size: o.size, status: String::new() };
    ui.connect(PosixTerminal::new()?)?;
    let sender = ui.sender();
    let player = thread::spawn(move || {
        let start = Instant::now();
        let log = play(frames, &o, &sizes, |line| sender.post(line));
        let report = log.report(start.elapsed());
        if let Some(file) = &o.report {
            std::fs::write(file, &report).expect("the report can be written");
        }
        if o.secs.is_some() {
            sender.run(|ui, _| ui.quit());
        }
        report
    });
    ui.run(&mut app);
    // the picture first: without it the player has nothing left to do
    drop(app);
    drop(ui);
    let report = player.join().map_err(|_| "the player's thread panicked")?;
    print!("{report}");
    Ok(())
}
