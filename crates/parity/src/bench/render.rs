//! The renderer's scenes, each at two sizes: parity/oracle/BenchRender.cs.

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
    let kinds: [(&str, Make); 8] = [
        ("idle", idle),
        ("one-cell", one_cell),
        ("particles", particles),
        ("scroll", scroll),
        ("code", code),
        ("plasma", plasma),
        ("resize", resize),
        ("chinese", chinese),
    ];
    let mut scenes = Vec::new();
    for (w, h) in [(200, 60), (600, 180)] {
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
