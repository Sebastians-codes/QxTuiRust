use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::render::{Cell, CellBuffer, Style, TextStyle, width};
use qxtui::{Color, Rect};

fn rect(l: &mut Line) -> Rect {
    Rect::new(l.int(), l.int(), l.int(), l.int())
}

fn color(l: &mut Line) -> Color {
    Color::from_raw(l.int())
}

fn text_style(l: &mut Line) -> TextStyle {
    TextStyle { fg: color(l), bg: color(l), bold: l.bool() }
}

/// A cell as the script describes it (see parity/oracle/Buffer.cs).
fn cell(l: &mut Line) -> Cell {
    let mut cell = Cell::EMPTY;
    let kind = l.text().to_owned();
    match kind.as_str() {
        "c" => cell.set_ch(l.text().chars().next().expect("a character")),
        "p" => cell.set_pad(l.text().chars().next().unwrap_or(' ')),
        "i" => {
            let (row, col) = (l.int() as u32, l.int() as u32);
            cell = Cell::image(row, col, Color::DEFAULT, Color::DEFAULT);
        }
        other => panic!("no kind of cell: {other}"),
    }
    cell.fg = color(l);
    cell.bg = color(l);
    cell.underline = color(l);
    cell.set_style(Style::from_bits(l.int() as u16));
    cell
}

/// The buffer as the C# holds it: UTF-16 units, a narrow character's low half beside it, a
/// wide one's in its pad.
fn dump(b: &CellBuffer) -> String {
    let mut s = format!("{}x{} clipped {} rows ", b.width(), b.height(), u8::from(b.is_clipped()));
    s.extend(b.row_dirty().iter().map(|&row| if row { '1' } else { '0' }));
    for (i, c) in b.cells().iter().enumerate() {
        if i % b.width() as usize == 0 {
            s.push('\n');
        }
        let mut units = [0; 2];
        let (ch, low) = if c.is_pad() {
            (c.pad_low(), 0)
        } else {
            let units = c.ch().encode_utf16(&mut units);
            let narrow = units.len() == 2 && width::of(c.ch()) == 1;
            (units[0], if narrow { units[1] } else { 0 })
        };
        let place = c.place().map_or(0, |(row, col)| (row + 1) << 12 | (col + 1));
        _ = write!(
            s,
            "[{ch:x} {low:x} {} {place} {} {} {} {}]",
            u8::from(c.is_pad()),
            c.fg.raw(),
            c.bg.raw(),
            c.underline.raw(),
            c.style().bits()
        );
    }
    s
}

fn port(script: &Script) -> Reply {
    let mut buffers: [Option<CellBuffer>; 2] = [None, None];
    script
        .lines()
        .iter()
        .map(|l| {
            let mut l = Line::new(l);
            let n = l.int() as usize;
            if l.verb() == "new" {
                buffers[n] = Some(CellBuffer::new(l.int(), l.int()));
            }
            let mut b = buffers[n].take().expect("a buffer");
            let answer = match l.verb() {
                "set_clip" => {
                    let old = b.set_clip(rect(&mut l));
                    format!("{} {} {} {}", old.x, old.y, old.w, old.h)
                }
                "text" => {
                    let clip = rect(&mut l);
                    let (x, y, text) = (l.int(), l.int(), l.text().to_owned());
                    b.write_text_clipped(clip, x, y, &text, text_style(&mut l)).to_string()
                }
                "plain" => {
                    let (x, y, text) = (l.int(), l.int(), l.text().to_owned());
                    b.write_text(x, y, &text, text_style(&mut l)).to_string()
                }
                verb => {
                    match verb {
                        "new" => {}
                        "reset_clip" => b.reset_clip(),
                        "put" => {
                            let (x, y) = (l.int(), l.int());
                            let cell = cell(&mut l);
                            if let Some(at) = b.get_mut(x, y) {
                                *at = cell;
                            }
                        }
                        "fill" => {
                            let area = rect(&mut l);
                            b.fill_rect(area, cell(&mut l));
                        }
                        "blit" => {
                            let from = l.int() as usize;
                            b.blit_from(buffers[from].as_ref().expect("a source"), rect(&mut l));
                        }
                        "move" => {
                            let area = rect(&mut l);
                            b.move_rows(area, l.int());
                        }
                        "resize" => b.resize(l.int(), l.int(), l.bool()),
                        "clear" => b.clear(),
                        "clear_dirty" => b.clear_dirty(),
                        "mark_row" => b.mark_row(l.int()),
                        "mark_all" => b.mark_all_dirty(),
                        verb => panic!("no verb {verb}"),
                    }
                    String::new()
                }
            };
            let reply = format!("{answer}\n{}", dump(&b)).into_bytes();
            buffers[n] = Some(b);
            reply
        })
        .collect()
}

const CHARS: &[char] = &[
    'a',
    'b',
    ' ',
    '-',
    'é',
    '│',
    '你',
    '好',
    'ア',
    '✅',
    '☕',
    '☀',
    '❤',
    '😀',
    '😁',
    '👨',
    '👩',
    '𝓣',
    '𝓮',
    '🖥',
    '\u{1100}',
    '\u{20000}',
];
const MARKS: &[char] = &['\u{301}', '\u{592}', '\u{200D}', '\u{FE0F}', '\u{1F3FD}', '\u{1D185}'];
const CONTROLS: &[char] = &['\t', '\t', '\r', '\n', '\u{1}', '\u{1B}', '\u{7F}'];

/// The text with each tab the C# gets wrong, left of column 0 and not at a stop, written as the
/// control characters that reach the stop: from there both sides go on the same
/// (parity/DIVERGENCES.md).
fn csharp_tabs(x: i32, text: &str) -> String {
    let mut cx = x;
    let mut joined = false;
    let mut out = String::new();
    for c in text.chars() {
        if cx < 0 && c == '\t' {
            let stop = (cx.div_euclid(8) + 1) * 8;
            if cx.rem_euclid(8) == 0 {
                out.push(c);
            } else {
                out.extend((cx..stop).map(|_| '\r'));
            }
            cx = stop;
            continue;
        }
        out.push(c);
        if cx < 0 {
            if c < ' ' || c == '\u{7F}' {
                cx += 1;
            } else if c == '\u{200D}' {
                joined = true;
            } else if width::of(c) > 0 && !std::mem::take(&mut joined) {
                cx += width::of(c);
            }
        }
    }
    out
}

/// Whether the C# throws on this text written at column i32::MAX, on a row it may paint: the
/// first character that takes a column is a printable or a control, not a tab
/// (parity/DIVERGENCES.md).
fn csharp_throws_at_the_largest_column(text: &str) -> bool {
    let mut joined = false;
    for c in text.chars() {
        if c == '\t' {
            return false;
        }
        if c < ' ' || c == '\u{7F}' {
            return true;
        }
        if c == '\u{200D}' {
            joined = true;
        } else if width::of(c) > 0 && !std::mem::take(&mut joined) {
            return true;
        }
    }
    false
}

/// Whether the C# call, with no buffer clip, would write a tab or control character left of
/// column 0: it lands in the row above, or throws on row 0 (parity/DIVERGENCES.md).
fn csharp_writes_left_of_zero(clip_x: i32, end: i32, x: i32, text: &str) -> bool {
    let mut cx = x;
    let mut joined = false;
    for c in text.chars() {
        if c == '\t' {
            let stop = (cx / 8 + 1).saturating_mul(8);
            if cx < clip_x {
                cx = stop.min(clip_x);
            }
            if cx < 0 && cx < stop.min(end) {
                return true;
            }
            cx = cx.max(stop.min(end));
            if cx >= end {
                break;
            }
        } else if c < ' ' || c == '\u{7F}' {
            if cx < 0 && cx >= clip_x && cx < end {
                return true;
            }
            cx = cx.saturating_add(1);
        } else if c == '\u{200D}' {
            joined = true;
        } else if width::of(c) > 0 && !std::mem::take(&mut joined) {
            if cx >= 0 && cx >= clip_x {
                break; // from here on, nothing is left of column 0
            }
            cx = cx.saturating_add(width::of(c));
        }
    }
    false
}

/// A length from `at` that ends at i32::MAX at the latest: the C# sum wraps past it
/// (parity/DIVERGENCES.md), the port's stops there.
fn fit(at: i32, len: i32) -> i32 {
    if at > 0 { len.min(i32::MAX - at) } else { len }
}

struct Gen {
    rng: Rng,
    /// The size of each buffer, to aim at.
    size: [(i32, i32); 2],
    /// Buffers that only follow the clips and sizes, to know when a clip is set.
    clips: [CellBuffer; 2],
}

impl Gen {
    fn side(&mut self) -> i32 {
        if self.rng.one_in(30) { self.rng.range(20, 40) } else { self.rng.range(1, 13) }
    }

    fn color(&mut self) -> i32 {
        match self.rng.below(5) {
            0 => -1,
            1 => Color::rgb(self.rng.below(256) as u8, 7, 9).raw(),
            _ => self.rng.below(3),
        }
    }

    /// Mostly around the buffer, sometimes far off or huge.
    fn at(&mut self, side: i32) -> i32 {
        match self.rng.below(40) {
            0 => i32::MAX,
            1 => -1_000_000,
            2 => 1_000_000,
            _ => self.rng.range(-4, side + 4),
        }
    }

    fn len(&mut self, side: i32) -> i32 {
        match self.rng.below(20) {
            0 => i32::MAX,
            1 => 0,
            2 => -self.rng.range(1, 5),
            _ => self.rng.range(1, side + 4),
        }
    }

    fn rect(&mut self, n: usize) -> String {
        let (w, h) = self.size[n];
        let (x, y) = (self.at(w), self.at(h));
        format!("{x} {y} {} {}", fit(x, self.len(w)), fit(y, self.len(h)))
    }

    fn cell(&mut self) -> String {
        let shows = match self.rng.below(12) {
            0 => format!("p {}", Script::quote(&self.rng.pick(&['你', '😀', '😁']).to_string())),
            1 => format!("i {} {}", self.rng.below(300), self.rng.below(300)),
            2 => "c \" \"".to_owned(),
            _ => format!("c {}", Script::quote(&self.rng.pick(CHARS).to_string())),
        };
        let style = if self.rng.one_in(2) { 0 } else { self.rng.below(256) };
        format!("{shows} {} {} {} {style}", self.color(), self.color(), self.color())
    }

    fn text(&mut self) -> String {
        let long = if self.rng.one_in(10) { 30 } else { 9 };
        (0..self.rng.below(long))
            .map(|_| match self.rng.below(12) {
                0 => *self.rng.pick(MARKS),
                1 => *self.rng.pick(CONTROLS),
                _ => *self.rng.pick(CHARS),
            })
            .collect()
    }

    /// Whether a text write inside `clip` gets as far as painting row `y`.
    fn paints_row(&mut self, n: usize, clip: Rect, y: i32) -> bool {
        let buffer = &mut self.clips[n];
        let mut top = clip.y;
        let mut bottom = clip.bottom();
        if buffer.is_clipped() {
            // setting a clip answers the one before it
            let set = buffer.set_clip(clip);
            buffer.set_clip(set);
            top = top.max(set.y);
            bottom = bottom.min(set.bottom());
            if clip.right().min(set.right()) <= clip.x.max(set.x) || bottom <= top {
                return false;
            }
        }
        (0..self.size[n].1).contains(&y) && y >= top && y < bottom
    }

    fn op(&mut self, n: usize) -> String {
        let (w, h) = self.size[n];
        match self.rng.below(24) {
            0..=6 => {
                let mut text = self.text();
                // mostly on a row the buffer has, inside a clip that holds it
                let mut x = self.at(w);
                let y = if self.rng.one_in(8) { self.at(h) } else { self.rng.below(h) };
                let style = format!("{} {} {}", self.color(), self.color(), self.rng.below(2));
                text = csharp_tabs(x, &text);
                let throws = x == i32::MAX && csharp_throws_at_the_largest_column(&text);
                if self.rng.one_in(3) {
                    if throws && self.paints_row(n, Rect::new(0, 0, w, h), y) {
                        x = 1_000_000;
                    }
                    return format!("plain {n} {x} {y} {} {style}", Script::quote(&text));
                }
                let mut clip_x = if self.rng.one_in(2) { 0 } else { self.at(w) };
                let (clip_y, clip_w, clip_h) = if self.rng.one_in(2) {
                    (0, w, h)
                } else {
                    (self.rng.range(-2, h), self.len(w), self.len(h))
                };
                let (clip_w, clip_h) = (fit(clip_x, clip_w), fit(clip_y, clip_h));
                let right = clip_x + clip_w;
                if !self.clips[n].is_clipped()
                    && (0..h).contains(&y)
                    && y >= clip_y
                    && y < clip_y + clip_h
                    && csharp_writes_left_of_zero(clip_x, right.min(w), x, &text)
                {
                    clip_x = 0;
                }
                if throws && self.paints_row(n, Rect::new(clip_x, clip_y, clip_w, clip_h), y) {
                    x = 1_000_000;
                }
                let text = Script::quote(&text);
                format!("text {n} {clip_x} {clip_y} {clip_w} {clip_h} {x} {y} {text} {style}")
            }
            7 | 8 => format!("put {n} {} {} {}", self.at(w), self.at(h), self.cell()),
            9..=11 => format!("fill {n} {} {}", self.rect(n), self.cell()),
            12 => {
                let (x, y) = (self.at(w), self.at(h));
                // i32::MAX is "no limit" to both, and compared as it is
                let (mut cw, mut ch) = (self.len(w), self.len(h));
                if cw != i32::MAX {
                    cw = fit(x, cw);
                }
                if ch != i32::MAX {
                    ch = fit(y, ch);
                }
                self.clips[n].set_clip(Rect::new(x, y, cw, ch));
                format!("set_clip {n} {x} {y} {cw} {ch}")
            }
            13 => {
                self.clips[n].reset_clip();
                format!("reset_clip {n}")
            }
            14..=16 => format!("blit {n} {} {}", 1 - n, self.rect(n)),
            17 | 18 => {
                let delta = self.rng.range(-h - 1, h + 2);
                let area = self.rect(n);
                format!("move {n} {area} {delta}")
            }
            19 => {
                self.size[n] = (self.side(), self.side());
                let (w, h) = self.size[n];
                self.clips[n].resize(w, h, false);
                format!("resize {n} {w} {h} {}", self.rng.below(2))
            }
            20 => format!("clear {n}"),
            21 | 22 => format!("clear_dirty {n}"),
            _ if self.rng.one_in(2) => format!("mark_row {n} {}", self.at(h)),
            _ => format!("mark_all {n}"),
        }
    }
}

#[test]
fn a_buffer_painted_at_random_holds_what_the_csharp_one_holds() {
    let mut oracle = Oracle::start();
    let mut g = Gen {
        rng: Rng::new(1),
        size: [(1, 1); 2],
        clips: [CellBuffer::new(1, 1), CellBuffer::new(1, 1)],
    };
    for _ in 0..3000 {
        let mut script = Script::new("buffer");
        for n in 0..2 {
            g.size[n] = (g.side(), g.side());
            // the two sizes mostly agree, as a layer and the scene do
            if n == 1 && !g.rng.one_in(4) {
                g.size[1] = g.size[0];
            }
            let (w, h) = g.size[n];
            g.clips[n] = CellBuffer::new(w, h);
            script.push(format!("new {n} {w} {h}"));
        }
        for _ in 0..g.rng.range(4, 30) {
            let n = usize::from(g.rng.one_in(4));
            script.push(g.op(n));
        }
        assert_same(&mut oracle, &script, port);
    }
}
