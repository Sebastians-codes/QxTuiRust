//! The renderer's scenes, each at three sizes: parity/oracle/BenchRender.cs.

use qxtui::render::half_block::HalfBlockSurface;
use qxtui::render::{Cell, CellBuffer, Renderer, Style, TextStyle};
use qxtui::{Color, Rect};

use super::{Build, Scene};
use crate::Rng;

type Paint = Box<dyn FnMut(&mut CellBuffer, &mut Renderer, i32)>;

struct Screen {
    back: CellBuffer,
    renderer: Renderer,
    out: Vec<u8>,
    paint: Paint,
}

impl Scene for Screen {
    fn step(&mut self, frame: i32) -> &[u8] {
        (self.paint)(&mut self.back, &mut self.renderer, frame);
        self.out.clear();
        self.renderer.render(&mut self.back, &mut self.out, false);
        &self.out
    }
}

fn screen(w: i32, h: i32, paint: Paint) -> Box<dyn Scene> {
    Box::new(Screen {
        back: CellBuffer::new(w, h),
        renderer: Renderer::new(w, h),
        out: Vec::with_capacity(1 << 20),
        paint,
    })
}

type Make = fn(i32, i32) -> Box<dyn Scene>;

pub(super) fn scenes() -> Vec<(String, Build)> {
    let kinds: [(&str, Make); 11] = [
        ("idle", idle),
        ("one-cell", one_cell),
        ("status", status),
        ("side", side),
        ("particles", particles),
        ("scroll", scroll),
        ("code", code),
        ("plasma", plasma),
        ("resize", resize),
        ("chinese", chinese),
        ("picture", picture),
    ];
    let mut scenes = Vec::new();
    for (w, h) in [(200, 60), (600, 180), (1920, 540)] {
        for (name, make) in kinds {
            let build: Build = Box::new(move || make(w, h));
            scenes.push((format!("{name}-{w}x{h}"), build));
        }
    }
    scenes
}

const WORDS: [&str; 20] = [
    "the", "renderer", "writes", "only", "what", "changed", "since", "last", "frame", "and", "a",
    "terminal", "shows", "it", "cursor", "moves", "are", "short", "colours", "kept",
];

fn lines(count: usize, width: i32) -> Vec<String> {
    let mut rng = Rng::new(5);
    (0..count)
        .map(|_| {
            let mut line = " ".repeat(rng.below(4) as usize * 4);
            let length = rng.below(width) as usize;
            while line.len() < length {
                line.push_str(rng.pick(&WORDS));
                line.push(' ');
            }
            line
        })
        .collect()
}

const PLAIN: TextStyle = TextStyle { fg: Color::DEFAULT, bg: Color::DEFAULT, bold: false };

fn page(b: &mut CellBuffer, lines: &[String], from: i32) {
    b.fill_rect(Rect::new(0, 0, b.width(), b.height()), Cell::EMPTY);
    for y in 0..b.height() {
        b.write_text(0, y, &lines[(from + y) as usize % lines.len()], PLAIN);
    }
}

fn put(b: &mut CellBuffer, x: i32, y: i32, cell: Cell) {
    *b.get_mut(x, y).expect("inside") = cell;
}

fn idle(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w);
    let mut painted = false;
    screen(
        w,
        h,
        Box::new(move |b, _, _| {
            if !painted {
                page(b, &text, 0);
                painted = true;
            }
        }),
    )
}

fn one_cell(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w);
    let mut painted = false;
    screen(
        w,
        h,
        Box::new(move |b, _, frame| {
            if !painted {
                page(b, &text, 0);
                painted = true;
            }
            let ch = char::from(b'0' + (frame % 10) as u8);
            put(b, frame % w, h / 2, Cell::new(ch, Color::palette(3), Color::DEFAULT));
        }),
    )
}

/// A clock in the last row and a spinner in every tenth, the rest stands still.
fn status(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w);
    let mut painted = false;
    screen(
        w,
        h,
        Box::new(move |b, _, frame| {
            if !painted {
                page(b, &text, 0);
                painted = true;
            }
            let spinner = ['⠋', '⠙', '⠹', '⠸'][frame as usize % 4];
            for y in (0..h).step_by(10) {
                put(b, 2, y, Cell::new(spinner, Color::palette(3), Color::DEFAULT));
            }
            let mut time = frame * 37;
            for x in (w - 8..w).rev() {
                let digit = char::from(b'0' + (time % 10) as u8);
                put(b, x, h - 1, Cell::new(digit, Color::DEFAULT, Color::DEFAULT));
                time /= 10;
            }
        }),
    )
}

/// A list of 38 columns that scrolls beside text that stands still.
fn side(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w - 40);
    let mut names = lines(500, 38);
    names.iter_mut().for_each(|name| name.truncate(38));
    let mut painted = false;
    screen(
        w,
        h,
        Box::new(move |b, _, frame| {
            if !painted {
                for y in 0..h {
                    b.write_text(40, y, &text[y as usize % text.len()], PLAIN);
                }
                painted = true;
            }
            b.fill_rect(Rect::new(0, 0, 38, h), Cell::EMPTY);
            for y in 0..h {
                b.write_text(0, y, &names[(frame + y) as usize % names.len()], PLAIN);
            }
        }),
    )
}

fn particles(w: i32, h: i32) -> Box<dyn Scene> {
    let mut rng = Rng::new(9);
    // x, y, their speeds (all in sixteenths of a cell), colour
    let mut at: Vec<(i32, i32, i32, i32, Color)> = (0..500)
        .map(|_| {
            let (x, y) = (rng.below(w * 16), rng.below(h * 16));
            let (dx, dy) = (rng.below(33) - 16, rng.below(17) - 8);
            let (r, g, b) = (rng.below(256), rng.below(256), rng.below(256));
            (x, y, dx, dy, Color::rgb(r as u8, g as u8, b as u8))
        })
        .collect();
    screen(
        w,
        h,
        Box::new(move |b, _, _| {
            b.clear();
            for (x, y, dx, dy, colour) in &mut at {
                *x += *dx;
                *y += *dy;
                if *x < 0 || *x >= w * 16 {
                    *dx = -*dx;
                    *x += 2 * *dx;
                }
                if *y < 0 || *y >= h * 16 {
                    *dy = -*dy;
                    *y += 2 * *dy;
                }
                put(b, *x / 16, *y / 16, Cell::new('•', *colour, Color::DEFAULT));
            }
        }),
    )
}

fn scroll(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w);
    screen(w, h, Box::new(move |b, _, frame| page(b, &text, frame)))
}

fn code(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w);
    let colours = [
        Color::rgb(197, 134, 192),
        Color::rgb(86, 156, 214),
        Color::rgb(206, 145, 120),
        Color::rgb(181, 206, 168),
        Color::rgb(220, 220, 170),
        Color::rgb(212, 212, 212),
        Color::rgb(106, 153, 85),
        Color::rgb(78, 201, 176),
    ];
    let background = Color::rgb(30, 30, 30);
    screen(
        w,
        h,
        Box::new(move |b, _, frame| {
            let blank = Cell::new(' ', Color::DEFAULT, background);
            b.fill_rect(Rect::new(0, 0, w, h), blank);
            for y in 0..h {
                let line = &text[(frame + y) as usize % text.len()];
                let mut colour = 0;
                for (x, ch) in (0..w).zip(line.chars()) {
                    if ch == ' ' {
                        colour = (colour + 3) % colours.len();
                        continue;
                    }
                    let cell = Cell::new(ch, colours[colour], background);
                    let bold = if colour == 1 { Style::BOLD } else { Style::NONE };
                    put(b, x, y, cell.styled(bold));
                }
            }
        }),
    )
}

/// A wave of 0..255 and back, in whole numbers: both sides get the same.
fn wave(at: i32) -> u8 {
    let v = at & 511;
    (if v < 256 { v } else { 511 - v }) as u8
}

fn plasma(w: i32, h: i32) -> Box<dyn Scene> {
    screen(
        w,
        h,
        Box::new(move |buffer, _, frame| {
            for y in 0..h {
                for x in 0..w {
                    let a = wave(x * 5 + frame * 7);
                    let b = wave(y * 11 + frame * 3);
                    let c = wave((x + y) * 3 + frame * 5);
                    let cell = Cell::new('▀', Color::rgb(a, b, c), Color::rgb(c, a, b));
                    put(buffer, x, y, cell);
                }
            }
        }),
    )
}

fn resize(w: i32, h: i32) -> Box<dyn Scene> {
    let text = lines(500, w);
    screen(
        w,
        h,
        Box::new(move |b, renderer, frame| {
            let (nw, nh) = (w - frame % 2 * 10, h - frame % 2 * 3);
            b.resize(nw, nh, false);
            renderer.resize(nw, nh);
            page(b, &text, 0);
        }),
    )
}

/// Wide characters only, every one changed each frame.
fn chinese(w: i32, h: i32) -> Box<dyn Scene> {
    let lines = ["中文字符测试终端", "文中符字试测端终"].map(|part| part.repeat(w as usize / 8));
    screen(
        w,
        h,
        Box::new(move |b, _, frame| {
            for y in 0..h {
                b.write_text(0, y, &lines[(frame + y) as usize % 2], PLAIN);
            }
        }),
    )
}

/// A picture in half blocks that moves sideways: every pixel is set, nearly every one changes.
fn picture(w: i32, h: i32) -> Box<dyn Scene> {
    const MARGIN: i32 = 256;
    let mut rng = Rng::new(11);
    let mut image = Vec::new();
    for y in 0..h * 2 {
        for x in 0..w + MARGIN {
            let grain = rng.below(12) as u8;
            let part = |wave: u8, least: u8| wave / 2 + least + grain;
            image.push(Color::rgb(
                part(wave(x), 40),
                part(wave(y + x / 3), 60),
                part(wave(x / 2 - y), 80),
            ));
        }
    }
    let mut surface = HalfBlockSurface::new(0, 0, w, h * 2, Cell::EMPTY);
    screen(
        w,
        h,
        Box::new(move |b, _, frame| {
            let from = frame * 3 % MARGIN;
            for y in 0..h * 2 {
                for x in 0..w {
                    surface.set_pixel(x, y, image[(y * (w + MARGIN) + from + x) as usize]);
                }
            }
            surface.draw(b);
        }),
    )
}
