//! Painting into a buffer, the small painters included: parity/oracle/BenchPaint.cs.

use qxtui::render::bar::Bar;
use qxtui::render::frame::{self, BoxStyle};
use qxtui::render::half_block::HalfBlockSurface;
use qxtui::render::key_hints::{self, HintColors, KeyHintStyle};
use qxtui::render::sparkline::Sparkline;
use qxtui::render::status_line::{StatusItem, StatusLine};
use qxtui::render::{Cell, CellBuffer, RingHistory, TextStyle, width};
use qxtui::{Color, Rect};

use super::{Build, Scene, kept, named, put};
use crate::Rng;

const W: i32 = 200;
const H: i32 = 60;

struct Page {
    b: CellBuffer,
    from: CellBuffer,
    lines: Vec<String>,
    rects: Vec<Rect>,
}

/// Every cell as the C# holds it: UTF-16 units, a narrow character's low half beside it, a
/// wide one's in its pad.
fn cells(b: &CellBuffer, out: &mut Vec<u8>) {
    put(out, b.width());
    out.extend(b.row_dirty().iter().map(|&row| u8::from(row)));
    for c in b.cells() {
        let mut units = [0; 2];
        let (ch, low) = if c.is_pad() {
            (c.pad_low(), 0)
        } else {
            let units = c.ch().encode_utf16(&mut units);
            let narrow = units.len() == 2 && width::of(c.ch()) == 1;
            (units[0], if narrow { units[1] } else { 0 })
        };
        out.extend_from_slice(&ch.to_le_bytes());
        out.extend_from_slice(&low.to_le_bytes());
        out.push(u8::from(c.is_pad()));
        put(out, c.fg.raw());
        put(out, c.bg.raw());
        put(out, i32::from(c.style().bits()));
    }
}

fn show(p: &mut Page, out: &mut Vec<u8>) {
    cells(&p.b, out);
}

pub(super) const ASCII: [&str; 10] =
    ["the", "renderer", "writes", "only", "what", "changed", "since", "the", "last", "frame"];
const SWEDISH: [&str; 10] =
    ["räksmörgås", "på", "en", "ö", "är", "något", "för", "sjuttiosju", "sköterskor", "och"];
const CHINESE: [&str; 10] =
    ["终端", "只写入", "改变了", "的单元格", "，", "然后", "移动光标", "。", "颜色", "保留"];
const EMOJI: [&str; 10] = ["👨‍👩‍👧", "family", "👩‍💻", "at", "work", "🏳️‍🌈", "flag", "👨‍🍳", "ok", "🧑‍🚀"];

/// Lines of up to 60 words, many longer than the buffer is wide.
fn lines(words: &[&str], between: &str) -> Vec<String> {
    let mut rng = Rng::new(7);
    (0..97)
        .map(|_| {
            let mut line = String::new();
            for _ in 0..rng.below(60) {
                line.push_str(rng.pick(words));
                line.push_str(between);
            }
            line
        })
        .collect()
}

fn rects() -> Vec<Rect> {
    let mut rng = Rng::new(11);
    (0..200)
        .map(|_| {
            let (x, y) = (rng.range(-10, W), rng.range(-5, H));
            let (w, h) = (rng.range(1, 60), rng.range(1, 12));
            Rect::new(x, y, w, h)
        })
        .collect()
}

fn page(lines: Vec<String>) -> Page {
    let mut from = CellBuffer::new(W, H);
    for y in 0..H {
        let fg = Color::palette((y % 16) as u8);
        from.write_text(
            0,
            y,
            &lines[y as usize],
            TextStyle { fg, bg: Color::DEFAULT, bold: false },
        );
    }
    let mut b = CellBuffer::new(W, H);
    b.blit_from(&from, Rect::new(0, 0, W, H));
    Page { b, from, lines, rects: rects() }
}

fn text(p: &mut Page, frame: i32) {
    for y in 0..H {
        let line = &p.lines[(frame + y) as usize % p.lines.len()];
        let fg = Color::palette((y % 16) as u8);
        p.b.write_text(0, y, line, TextStyle { fg, bg: Color::DEFAULT, bold: y % 5 == 0 });
    }
}

fn fill(p: &mut Page, frame: i32) {
    for (i, &rect) in p.rects.iter().enumerate() {
        let bg = Color::palette(((frame as usize + i) % 250) as u8);
        p.b.fill_rect(rect, Cell::new(' ', Color::DEFAULT, bg));
    }
}

fn blend(p: &mut Page, frame: i32) {
    let over = Color::rgb((frame % 256) as u8, 40, 90);
    for c in p.b.cells_mut() {
        c.bg = c.bg.mix(over, 0.25);
    }
}

fn clear(p: &mut Page, frame: i32) {
    if let Some(cell) = p.b.get_mut(frame % W, frame % H) {
        *cell = Cell::new('x', Color::DEFAULT, Color::DEFAULT);
    }
    p.b.clear();
}

fn move_rows(p: &mut Page, frame: i32) {
    let delta = if frame % 40 < 20 { -1 } else { 1 };
    p.b.move_rows(Rect::new(0, 0, W, H), delta);
    let line = &p.lines[frame as usize % p.lines.len()];
    let y = if delta < 0 { H - 1 } else { 0 };
    p.b.write_text(0, y, line, TextStyle { fg: Color::DEFAULT, bg: Color::DEFAULT, bold: false });
}

fn blit(p: &mut Page, frame: i32) {
    for (i, &rect) in p.rects.iter().enumerate().take(60) {
        let x = rect.x + (frame + i as i32) % 7;
        p.b.blit_from(&p.from, Rect::new(x, rect.y, rect.w, rect.h));
    }
}

fn resize(p: &mut Page, frame: i32) {
    let (w, h) = if frame % 2 == 0 { (W + 10, H + 4) } else { (W, H) };
    p.b.resize(w, h, true);
}

fn boxes(p: &mut Page, frame: i32) {
    let title = TextStyle { fg: Color::palette(3), bg: Color::DEFAULT, bold: true };
    let styles = [BoxStyle::SINGLE, BoxStyle::DOUBLE, BoxStyle::ROUNDED, BoxStyle::HEAVY];
    for (i, &rect) in p.rects.iter().enumerate().take(80) {
        let name = if i % 2 == 0 { "Renderer settings" } else { "Inställningar åäö" };
        let fg = Color::palette(((frame as usize + i) % 16) as u8);
        frame::draw(&mut p.b, rect, &styles[i % 4], fg, Some((name, title)));
    }
}

const HINTS: [&str; 6] = [
    "ctrl+s save",
    "ctrl+shift+p",
    "enter",
    "g g",
    "alt+left alt+right",
    "shift+tab esc f5 pageup",
];

fn hints(p: &mut Page, frame: i32) {
    let clip = Rect::new(0, 0, W, H);
    let colors = HintColors {
        fg: Color::palette(7),
        bg: Color::DEFAULT,
        cap_bg: Color::palette((frame % 8) as u8),
    };
    for y in 0..H {
        let style = if y % 2 == 0 { KeyHintStyle::Text } else { KeyHintStyle::Caps };
        let mut x = 0;
        for i in 0..8 {
            let hint = HINTS[(y + i) as usize % HINTS.len()];
            x += key_hints::draw(&mut p.b, clip, x, y, hint, style, colors) + 2;
        }
    }
}

struct Status {
    b: CellBuffer,
    left: Vec<StatusItem>,
    right: Vec<StatusItem>,
}

fn status_items(texts: &[&str]) -> Vec<StatusItem> {
    texts
        .iter()
        .enumerate()
        .map(|(i, &text)| StatusItem {
            text: text.to_owned(),
            fg: Color::palette(i as u8 + 1),
            bg: Color::DEFAULT,
            bold: i == 0,
            priority: (i % 3) as i32,
            shrink: i % 2 == 0,
            min_width: 4,
        })
        .collect()
}

fn status(s: &mut Status, frame: i32) {
    let line = StatusLine {
        left: &s.left,
        right: &s.right,
        fg: Color::palette(7),
        bg: Color::palette(236),
        gap: 2,
    };
    let clip = Rect::new(0, 0, W, H);
    for y in 0..H {
        line.paint(&mut s.b, clip, 0, y, 20 + (frame + y * 3) % 180);
    }
}

struct Pixels {
    b: CellBuffer,
    surface: HalfBlockSurface,
}

fn half_blocks(p: &mut Pixels, frame: i32) {
    let (w, h) = (p.surface.pixel_width(), p.surface.pixel_height());
    for y in 0..h {
        for x in 0..w {
            let v = ((x + frame) / 3 + y / 2) % 5;
            let color = if v == 0 { Color::DEFAULT } else { Color::palette(v as u8 * 40) };
            p.surface.set_pixel(x, y, color);
        }
    }
    p.surface.draw(&mut p.b);
}

struct Graphs {
    b: CellBuffer,
    history: RingHistory,
    rng: Rng,
}

fn sparklines(g: &mut Graphs, frame: i32) {
    g.history.push(g.rng.below(1000) as f32 / 10.0);
    let look = Sparkline {
        fg: Color::palette(2),
        scale_max: 0.0,
        auto_floor: 1.0,
        phase: (frame % 10) as f32 / 10.0,
    };
    let clip = Rect::new(0, 0, W, H);
    for y in 0..H {
        look.draw(&mut g.b, clip, y % 7, y, 180, &g.history);
    }
}

fn bars(p: &mut Page, frame: i32) {
    let look =
        Bar { fg: Color::palette(4), fill: '█', empty: '░', empty_fg: Color::palette(238) };
    let clip = Rect::new(0, 0, W, H);
    for y in 0..H {
        for column in 0..4 {
            let fraction = f64::from((frame + y * 7 + column * 31) % 101) / 100.0;
            look.draw(&mut p.b, clip, column * 50, y, 48, fraction);
        }
    }
}

fn of_page(p: Page, step: fn(&mut Page, i32)) -> Box<dyn Scene> {
    kept(p, step, show)
}

pub(super) fn scenes() -> Vec<(String, Build)> {
    named(&[
        ("text-ascii", || of_page(page(lines(&ASCII, " ")), text)),
        ("text-swedish", || of_page(page(lines(&SWEDISH, " ")), text)),
        ("text-chinese", || of_page(page(lines(&CHINESE, "")), text)),
        ("text-emoji", || of_page(page(lines(&EMOJI, " ")), text)),
        ("fill", || of_page(page(lines(&CHINESE, " ")), fill)),
        ("blend", || of_page(page(lines(&ASCII, " ")), blend)),
        ("clear", || of_page(page(lines(&ASCII, " ")), clear)),
        ("move-rows", || of_page(page(lines(&ASCII, " ")), move_rows)),
        ("blit", || of_page(page(lines(&CHINESE, " ")), blit)),
        ("buffer-resize", || of_page(page(lines(&ASCII, " ")), resize)),
        ("boxes", || of_page(page(lines(&SWEDISH, " ")), boxes)),
        ("key-hints", || of_page(page(lines(&ASCII, " ")), hints)),
        ("status-lines", || {
            let left = status_items(&["NORMAL", "src/render/buffer.rs", "räksmörgås 设置", "+12"]);
            let right = status_items(&["Ln 120, Col 7", "UTF-8", "rust"]);
            kept(Status { b: CellBuffer::new(W, H), left, right }, status, |s, out| {
                cells(&s.b, out)
            })
        }),
        ("half-blocks", || {
            let surface = HalfBlockSurface::new(0, 0, W, H, Cell::EMPTY);
            kept(Pixels { b: CellBuffer::new(W, H), surface }, half_blocks, |p, out| {
                cells(&p.b, out)
            })
        }),
        ("sparklines", || {
            let graphs = Graphs {
                b: CellBuffer::new(W, H),
                history: RingHistory::new(400),
                rng: Rng::new(3),
            };
            kept(graphs, sparklines, |g, out| cells(&g.b, out))
        }),
        ("bars", || of_page(page(lines(&ASCII, " ")), bars)),
    ])
}
