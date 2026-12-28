//! What only eyes can judge, and what happens when windows come and go.

use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::line::{Got, Line, Sent};
use crate::talk::{Answer, No, Ring, Talk};
use crate::tty::{Address, Tty};
use crate::wire::{self, ELSEWHERE, PACE, Picture, Said};

const ZEMES: u32 = 0x5B_0001;
const KITTY: u32 = 0x5B_0002;
const COLS: u32 = 36;
const ROWS: u32 = 18;

/// A test card: single pixels, thin lines, ramps and a circle. `turn` moves a bar through it.
fn card(w: u32, h: u32, x: u32, y: u32, turn: u32) -> [u8; 3] {
    let ramp = |at: u32, of: u32| (at * 255 / of.max(1)) as u8;
    let (dx, dy) = (2 * i64::from(x) - i64::from(w), 2 * i64::from(y) - i64::from(h));
    let away = (dx * dx + dy * dy).isqrt() as u32;
    if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
        [255, 255, 255]
    } else if turn > 0 && x / 4 == turn % (w / 4).max(1) {
        [255, 0, 255]
    } else if away.abs_diff(h * 3 / 4) < 3 {
        [255, 255, 0]
    } else if x < w / 4 && y < h / 4 {
        [((x + y) % 2 * 255) as u8; 3]
    } else if x >= w - w / 4 && y < h / 4 {
        [(x % 2 * 255) as u8, 0, (y % 2 * 255) as u8]
    } else {
        match y * 4 / h {
            0 | 1 => [ramp(x, w), ramp(y, h), 128],
            2 => [ramp(x, w); 3],
            _ => [[ramp(x, w), 0, 0], [0, ramp(x, w), 0], [0, 0, ramp(x, w)]][x as usize / 8 % 3],
        }
    }
}

fn draw(ring: &mut Ring, buffer: usize, turn: u32) {
    let (w, h) = (ring.made.width, ring.made.height);
    for y in 0..h {
        for (x, pixel) in (0..).zip(ring.row(buffer, y).as_chunks_mut::<4>().0) {
            let [r, g, b] = card(w, h, x, y, turn);
            pixel.copy_from_slice(&[b, g, r, 0]);
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let at = |n: usize| u32::from(three.get(n).copied().unwrap_or(0));
        let all = at(0) << 16 | at(1) << 8 | at(2);
        for n in 0..4 {
            let digit = DIGITS[(all >> (18 - 6 * n) & 63) as usize];
            out.push(if n <= three.len() { digit.into() } else { '=' });
        }
    }
    out
}

/// The same card twice, over Zemes and over kitty's protocol, until a key is pressed.
pub fn show(tty: &mut Tty, to: &Address) -> Result<(), No> {
    let (cw, ch) = tty.cell().unwrap_or((10, 20));
    let (w, h) = (COLS * cw, ROWS * ch);
    let mut talk = Talk::open(to, PACE)?;
    tty.title(&format!("left Zemes, right kitty: {w} by {h}, one pixel to a pixel. Any key ends."));
    tty.place(ZEMES, 1, 2, COLS, ROWS);
    let mut ring = talk.ring(&Picture::new(ZEMES, 1, w, h))?;
    // Grey first. Then the card is said to have changed in a part that reaches out of it, which
    // means all of it (T14): a terminal that takes only the part leaves the rest grey.
    let grey = talk.show(&mut ring, [128; 3])?;
    let first = talk.shown(ZEMES, grey)?;
    let buffer = talk.free(&mut ring)?;
    draw(&mut ring, buffer, 0);
    let frame = talk.ready_in(&mut ring, buffer, &[[w - 8, h - 8, 100, 100]])?;

    let pixels: Vec<u8> =
        (0..h).flat_map(|y| (0..w).flat_map(move |x| card(w, h, x, y, 0))).collect();
    let text = base64(&pixels);
    let mut head = format!("a=t,f=24,s={w},v={h},i={KITTY},q=2,");
    let mut rest = &text[..];
    while !rest.is_empty() {
        let (part, behind) = rest.split_at(rest.len().min(4096));
        tty.write(&format!("\x1b_G{head}m={};{part}\x1b\\", u32::from(!behind.is_empty())));
        head.clear();
        rest = behind;
    }
    tty.place(KITTY, COLS + 3, 2, COLS, ROWS);
    if first.is_none() || talk.shown(ZEMES, frame)?.is_none() {
        tty.title("the terminal hasn't said that the left one was shown");
    }
    while tty.read(Duration::from_secs(1)).is_some_and(|keys| keys.is_empty()) {}
    tty.write(&format!("\x1b_Ga=d,d=I,i={KITTY},q=2\x1b\\"));
    Ok(())
}

/// A picture that changes its size twice a second, for as long as no key is pressed.
pub fn resize(tty: &mut Tty, to: &Address) -> Result<(), No> {
    let mut talk = Talk::open(to, PACE)?;
    tty.title("the size changes twice a second: nothing may flicker or jump. Any key ends.");
    tty.place(ZEMES, 1, 2, COLS, ROWS);
    let mut frame = 0;
    for generation in 1.. {
        let scale = 1 + generation % 5;
        let want = Picture::new(ZEMES, generation, 180 * scale, 90 * scale);
        let Answer::Ring(mut ring) = talk.ask(&want)? else {
            return Err("a new size was refused".into());
        };
        ring.frame = frame;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(500) {
            let buffer = talk.free(&mut ring)?;
            let turn = 1 + ring.frame as u32;
            draw(&mut ring, buffer, turn);
            talk.ready(&mut ring, buffer)?;
            if tty.read(Duration::from_millis(16)).is_none_or(|keys| !keys.is_empty()) {
                return Ok(());
            }
        }
        frame = ring.frame;
    }
    Ok(())
}

struct Watch {
    log: File,
    start: Instant,
    ring: Option<Ring>,
    generation: u32,
    frame: u64,
    shown: u64,
}

impl Watch {
    fn note(&mut self, what: &str) -> Result<(), No> {
        let at = self.start.elapsed().as_secs_f64();
        writeln!(self.log, "{at:9.3} {what}").map_err(|e| e.to_string().into())
    }

    fn ask(&mut self, line: &Line) {
        self.generation += 1;
        self.ring = None;
        line.send(&Picture::new(ZEMES, self.generation, 360, 180).message());
    }

    fn draw(&mut self, line: &Line) {
        let Some(ring) = &mut self.ring else { return };
        let Some(buffer) = ring.mine.iter().position(|mine| *mine) else { return };
        self.frame += 1;
        draw(ring, buffer, self.frame as u32);
        let ready = wire::ready(ZEMES, self.generation, buffer as u32, self.frame, &[]);
        ring.mine[buffer] = line.send(&ready) != Sent::Yes;
    }

    /// Takes in one message. Gives the connection that came with it.
    fn hear(&mut self, line: &Line, said: Said) -> Result<Option<Line>, No> {
        match said {
            Said::Next { .. } => {
                self.shown += 1;
                self.draw(line);
            }
            Said::Free { generation, buffer, .. } if generation == self.generation => {
                if let Some(mine) = self.ring.as_mut().and_then(|r| r.mine.get_mut(buffer as usize))
                {
                    *mine = true;
                }
            }
            Said::Free { .. } => {}
            Said::Buffers(made) => {
                self.note(&format!("Buffers, generation {}", made.generation))?;
                self.ring = Some(Ring::new(made)?);
                self.draw(line);
            }
            Said::Move(fd) => {
                let shown = self.shown;
                self.note(&format!("Move, after {shown} frames shown"))?;
                return Ok(Some(Line::from_descriptor(fd)));
            }
            Said::Gone { id, generation, why } => {
                self.note(&format!("Gone, picture {id}, generation {generation}, why {why}"))?;
                self.ask(line);
            }
            Said::Unknown(kind) => self.note(&format!("a message of type {kind:#06x}"))?,
            other => {
                let shown = self.shown;
                self.note(&format!("{other:?}, after {shown} frames shown"))?;
            }
        }
        Ok(None)
    }
}

/// A small video, and every word of the terminal but `Next` and `Free` in the file `log`, until
/// `q` is pressed or every connection has ended.
pub fn watch(tty: &mut Tty, to: &Address, log: &Path) -> Result<(), No> {
    let first = Line::connect(&to.path).map_err(|e| e.to_string())?;
    let mut w = Watch {
        log: File::create(log).map_err(|e| e.to_string())?,
        start: Instant::now(),
        ring: None,
        generation: 0,
        frame: 0,
        shown: 0,
    };
    tty.title("every message goes to the file; q ends.");
    tty.place(ZEMES, 1, 2, COLS, ROWS);
    first.send(&wire::hello(1, PACE, &to.token));
    let mut moved: Option<Line> = None;
    let mut here = true;
    loop {
        if here {
            match tty.read(Duration::ZERO) {
                Some(keys) if keys.contains(&b'q') => return Ok(()),
                Some(_) => {}
                None => {
                    here = false;
                    w.note("the screen is gone")?;
                }
            }
        }
        match first.next(Duration::from_millis(if moved.is_some() { 1 } else { 10 }))? {
            Got::Said(Said::Hello(hello)) => {
                w.note(&format!("{hello:?}"))?;
                if hello.features & ELSEWHERE == 0 {
                    w.ask(&first);
                }
            }
            Got::Said(said) => {
                if let Some(line) = w.hear(&first, said)? {
                    w.ring = None;
                    moved = Some(line);
                }
            }
            Got::Nothing => {}
            Got::HungUp => {
                let shown = w.shown;
                return w.note(&format!("HungUp, after {shown} frames shown"));
            }
        }
        let Some(line) = &moved else { continue };
        match line.next(Duration::from_millis(5))? {
            Got::Said(Said::Hello(hello)) => {
                w.note(&format!("moved: {hello:?}"))?;
                line.send(&wire::hello(1, PACE, &[b'0'; 32]));
                w.ask(line);
            }
            Got::Said(said) => {
                w.hear(line, said)?;
            }
            Got::Nothing => {}
            Got::HungUp => {
                w.note("the moved connection hung up")?;
                w.ring = None;
                moved = None;
            }
        }
    }
}
