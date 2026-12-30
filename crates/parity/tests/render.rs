use std::ops::Range;

use parity::{Ground, Line, Oracle, Reply, Rng, Script};
use qxtui::render::{
    Caret, CaretShape, Cell, CellBuffer, Renderer, Style, TextStyle, image, width, write_lines,
};
use qxtui::{Color, Rect};

const GLYPHS: [char; 15] =
    [' ', ' ', 'a', 'a', 'b', '▀', '█', '中', '😀', '😁', '🎉', '𝓣', '⠿', 'é', '─'];

fn colours() -> [Color; 9] {
    let mut c = [Color::DEFAULT; 9];
    c[2..].copy_from_slice(&[
        Color::palette(0),
        Color::palette(7),
        Color::palette(42),
        Color::palette(255),
        Color::rgb(1, 2, 3),
        Color::rgb(255, 0, 0),
        Color::rgb(9, 9, 9),
    ]);
    c
}

fn rect(l: &mut Line) -> Rect {
    Rect::new(l.int(), l.int(), l.int(), l.int())
}

fn color(l: &mut Line) -> Color {
    Color::from_raw(l.int())
}

fn make(ch: char, pad: bool, fg: Color, bg: Color, style: u16) -> Cell {
    let mut cell = Cell::new(' ', fg, bg);
    if pad {
        cell.set_pad(ch);
    } else {
        cell.set_ch(ch);
    }
    cell.set_style(Style::from_bits(style));
    cell
}

/// A cell as the script describes it, and its underline's colour.
fn cell(l: &mut Line) -> (Cell, Color) {
    let pad = l.text() == "p";
    let ch = l.text().chars().next().expect("a character");
    let (fg, bg, underline) = (color(l), color(l), color(l));
    (make(ch, pad, fg, bg, l.int() as u16), underline)
}

/// The same frames as `Renders.Noise` in parity/oracle/Render.cs.
fn noise(b: &mut CellBuffer, seed: u64, percent: i32) {
    let colours = colours();
    let mut rng = Rng::new(seed);
    for y in 0..b.height() {
        let mut x = 0;
        while x < b.width() {
            if rng.below(100) >= percent {
                x += 1;
                continue;
            }
            let ch = *rng.pick(&GLYPHS);
            let fg = *rng.pick(&colours);
            let bg = *rng.pick(&colours);
            let style = if rng.one_in(8) { rng.below(256) as u16 } else { 0 };
            let underline = if rng.one_in(10) { *rng.pick(&colours) } else { Color::DEFAULT };
            let wide = width::of(ch) == 2;
            if wide && x + 1 >= b.width() {
                x += 1;
                continue;
            }
            *b.get_mut(x, y).expect("inside") = make(ch, false, fg, bg, style);
            b.set_underline(Rect::new(x, y, 1, 1), underline);
            if wide {
                x += 1;
                *b.get_mut(x, y).expect("inside") = make(ch, true, fg, bg, style);
                b.set_underline(Rect::new(x, y, 1, 1), underline);
            }
            x += 1;
        }
    }
}

/// Writes what the port shows for half a wide character in its place, as `Renders.Halve` in
/// parity/oracle/Render.cs does: the C# draws such cells otherwise (parity/DIVERGENCES.md).
fn halve(b: &mut CellBuffer) {
    let wide = |c: &Cell| !c.is_pad() && width::of(c.ch()) == 2;
    for y in 0..b.height() {
        for x in 0..b.width() {
            let cell = b.get(x, y).expect("inside");
            let alone = if cell.is_pad() {
                (!b.get(x - 1, y).as_ref().is_some_and(wide)).then_some(' ')
            } else {
                (wide(&cell) && !b.get(x + 1, y).is_some_and(|c| c.is_pad())).then_some('?')
            };
            if let Some(ch) = alone {
                b.get_mut(x, y).expect("inside").set_ch(ch);
            }
        }
    }
}

/// An emoji the port draws where the C# draws something else: its left half stands beside the
/// right half of another wide character, as a move through part of the rows leaves them. The C#
/// joins another emoji's half into a third character and has a `?` for any other
/// (parity/DIVERGENCES.md). Each as the port's character and the C#'s.
fn halves(b: &CellBuffer) -> Vec<(char, char)> {
    let mut found = Vec::new();
    for row in b.cells().chunks_exact(b.width() as usize) {
        for pair in row.windows(2) {
            let (lead, low) = (pair[0].ch(), pair[1].pad_low());
            let wide = lead > '\u{FFFF}' && width::of(lead) == 2;
            let own = 0xDC00 | (u32::from(lead) & 0x3FF) as u16;
            if wide && pair[1].is_pad() && low != own {
                let high = (u32::from(lead) - 0x1_0000) >> 10;
                let joined = 0x1_0000 + (high << 10 | u32::from(low) & 0x3FF);
                let joined = char::from_u32(joined).expect("past U+FFFF");
                found.push((lead, if low == 0 { '?' } else { joined }));
            }
        }
    }
    found
}

/// What a part of the reply holds, and what to allow for in comparing it.
enum Part {
    /// A frame's bytes. `may_park`: it may park the cursor where the C# forgets to, after bands.
    Frame {
        halves: Vec<(char, char)>,
        may_park: bool,
        block: Option<Block>,
        /// Where the frame sets the default background for its scroll.
        ground: Option<Range<usize>>,
    },
    /// The numbers of the frame before them, the first of them its length.
    Numbers,
    Lines {
        halves: Vec<(char, char)>,
    },
}

/// A block caret on a blank, whose colours the port sends before the caret and the C# doesn't
/// (parity/DIVERGENCES.md).
struct Block {
    /// The bytes that send the blank.
    blank: Vec<u8>,
    /// Those that put the caret in its place, right after them.
    place: Vec<u8>,
    /// Another caret than the last frame's: the blank has to be there.
    moved: bool,
}

impl Block {
    fn new(b: &CellBuffer, caret: Caret, last: Option<Caret>) -> Option<Self> {
        let cell = b.get(caret.x, caret.y).filter(Cell::is_blank)?;
        let place = format!("\x1b[{};{}H", caret.y + 1, caret.x + 1);
        let style = cell.style();
        let mut blank = format!("{place}\x1b[0");
        let line = if style.has(Style::CURLY_UNDERLINE) {
            ";4:3"
        } else if style.has(Style::DOUBLE_UNDERLINE) {
            ";4:2"
        } else {
            ";4"
        };
        let lines = Style::UNDERLINE | Style::DOUBLE_UNDERLINE | Style::CURLY_UNDERLINE;
        for (flag, code) in [
            (Style::BOLD, ";1"),
            (Style::FAINT, ";2"),
            (Style::ITALIC, ";3"),
            (lines, line),
            (Style::BLINK, ";5"),
            (Style::STRIKE, ";9"),
        ] {
            blank += if style.has(flag) { code } else { "" };
        }
        let color = |kind: u8, c: Color| match c {
            c if c.is_default() => String::new(),
            c if c.is_rgb() => format!(";{kind};2;{};{};{}", c.r(), c.g(), c.b()),
            c => format!(";{kind};5;{}", c.raw()),
        };
        blank += &format!("{}{}m", color(38, cell.fg), color(48, cell.bg));
        let underline = b.underline(caret.x, caret.y);
        if style.has(lines) && !underline.is_default() {
            blank += &format!("\x1b[{}m", &color(58, underline)[1..]);
        }
        blank.push(' ');
        let moved = last != Some(caret);
        (caret.shape == CaretShape::Block).then(|| Self {
            blank: blank.into_bytes(),
            place: place.into_bytes(),
            moved,
        })
    }

    /// Takes the blank out of a frame; answers how many bytes that were.
    fn take(&self, frame: &mut Vec<u8>) -> usize {
        let place = frame.windows(self.place.len()).rposition(|bytes| bytes == self.place);
        let found = place.filter(|&at| frame[..at].ends_with(&self.blank));
        assert!(found.is_some() || !self.moved, "a block caret came to a blank not sent again");
        let Some(at) = found else { return 0 };
        frame.drain(at - self.blank.len()..at);
        self.blank.len()
    }
}

struct Answer {
    reply: Reply,
    parts: Vec<Part>,
}

fn port(script: &Script, cores: usize) -> Answer {
    let mut back = CellBuffer::new(1, 1);
    let mut snap = CellBuffer::new(1, 1);
    let mut r = Renderer::new(1, 1);
    let mut reply = Reply::new();
    let mut parts = Vec::new();
    let mut last_caret = None;
    let mut ground = Ground::default();
    for line in script.lines() {
        let mut l = Line::new(line);
        match l.verb() {
            "new" => {
                let (w, h) = (l.int(), l.int());
                back = CellBuffer::new(w, h);
                snap = CellBuffer::new(w, h);
                r = Renderer::new(w, h);
                r.synchronized_output = l.bool();
                r.threads = cores;
                ground = Ground::default();
            }
            "opts" => {
                r.use_rep = l.bool();
                r.hardware_scroll = l.bool();
                r.erase_with_background = l.bool();
                r.clear_screen = l.bool();
                r.relative_rows = l.bool();
            }
            "text" => {
                let (x, y) = (l.int(), l.int());
                let text = l.text().to_owned();
                let style = TextStyle { fg: color(&mut l), bg: color(&mut l), bold: l.bool() };
                back.write_text(x, y, &text, style);
            }
            "fill" => {
                let area = rect(&mut l);
                let (cell, underline) = cell(&mut l);
                back.fill_rect(area, cell);
                back.set_underline(area, underline);
            }
            "put" => {
                let (x, y) = (l.int(), l.int());
                let (new, underline) = cell(&mut l);
                if let Some(old) = back.get_mut(x, y) {
                    *old = new;
                    back.set_underline(Rect::new(x, y, 1, 1), underline);
                }
            }
            "img" => {
                let (x, y, cols, rows) = (l.int(), l.int(), l.int(), l.int());
                let id = l.int() as u32;
                let clip = rect(&mut l);
                image::put(&mut back, x, y, cols, rows, id, clip, color(&mut l));
            }
            "move" => {
                let area = rect(&mut l);
                back.move_rows(area, l.int());
            }
            "noise" => noise(&mut back, l.int() as u64, l.int()),
            "hint" => {
                let area = rect(&mut l);
                r.scroll_hint(area, l.int());
            }
            "caret" => {
                let (x, y) = (l.int(), l.int());
                let shape =
                    [CaretShape::Block, CaretShape::Underline, CaretShape::Bar][l.int() as usize];
                r.caret = Some(Caret { x, y, shape, blink: l.bool() });
            }
            "nocaret" => r.caret = None,
            "resize" => {
                let (w, h) = (l.int(), l.int());
                back.resize(w, h, l.bool());
                r.resize(w, h);
            }
            "content" => {
                let (w, h) = (l.int(), l.int());
                back.resize(w, h, l.bool());
                r.resize_to_content(&back);
            }
            "snap" => {
                halve(&mut back);
                snap = CellBuffer::new(back.width(), back.height());
                snap.blit_from(&back, Rect::new(0, 0, back.width(), back.height()));
            }
            "adopt" => {
                r.adopt_prev(&snap);
                ground.unknown();
            }
            "resync" => r.resync(),
            "request_clear" => r.request_clear(),
            "render" => {
                halve(&mut back);
                let halves = halves(&back);
                let big =
                    cores > 1 && back.height() >= 16 && back.width() * back.height() >= 20_000;
                let may_park = big && r.caret.is_none() && !r.relative_rows;
                // where rows are counted from the last frame's, no caret is shown
                let caret = r.caret.filter(|_| !r.relative_rows);
                let block = caret.and_then(|caret| Block::new(&back, caret, last_caret));
                last_caret = caret;
                let mut out = Vec::new();
                let res = r.render(&mut back, &mut out, l.bool());
                let ground = ground.before_scroll(&out);
                parts.extend([Part::Frame { halves, may_park, block, ground }, Part::Numbers]);
                reply.push(out);
                reply.push(
                    format!(
                        "{} {} {} {} {} {}",
                        res.bytes_written,
                        res.dirty_cells,
                        res.damage_rects,
                        u8::from(res.full_repaint),
                        u8::from(r.resync_pending()),
                        u8::from(r.clear_pending()),
                    )
                    .into_bytes(),
                );
            }
            "lines" => {
                halve(&mut back);
                parts.push(Part::Lines { halves: halves(&back) });
                let mut out = Vec::new();
                write_lines(&back, &mut out, l.bool());
                reply.push(out);
            }
            other => panic!("no such line: {other}"),
        }
    }
    Answer { reply, parts }
}

/// Writes the C#'s character over the port's emoji wherever the two differ by one of `halves`;
/// answers how many bytes shorter that made `ours`.
fn allow_halves(theirs: &[u8], ours: &mut Vec<u8>, halves: &[(char, char)]) -> usize {
    if halves.is_empty() {
        return 0;
    }
    let their_text = String::from_utf8_lossy(theirs);
    let mut their_chars = their_text.chars();
    let mut allowed = String::new();
    for mine in String::from_utf8_lossy(ours).chars() {
        match their_chars.next() {
            Some(c) if c != mine && halves.contains(&(mine, c)) => allowed.push(c),
            _ => allowed.push(mine),
        }
    }
    let saved = ours.len() - allowed.len();
    *ours = allowed.into_bytes();
    saved
}

const PARK: &[u8] = b"\x1b[1;1H";
const SYNC_END: &[u8] = b"\x1b[?2026l";
const HIDE: &[u8] = b"\x1b[?25l";

/// Whether a frame wrote or erased any cell, past what it says before and after them.
fn wrote_cells(frame: &[u8]) -> bool {
    let mut bytes = frame.iter();
    while let Some(&b) = bytes.next() {
        if b != 0x1b {
            return true;
        }
        // a CSI: `[`, then parameters up to the final byte
        bytes.next();
        if bytes.find(|b| (0x40..=0x7e).contains(*b)) == Some(&b'K') {
            return true;
        }
    }
    false
}

/// Takes the port's parking out of a frame the C# didn't park; answers whether it did. Parking
/// stays in a frame that wrote no cell, where it is the port's mistake.
fn unpark(theirs: &[u8], ours: &mut Vec<u8>) -> bool {
    // what may follow the parking: the caret's hiding, and the end of the synchronized frame
    let body = |frame: &[u8]| {
        let frame = frame.strip_suffix(SYNC_END).unwrap_or(frame);
        frame.strip_suffix(HIDE).unwrap_or(frame).len()
    };
    let (their_end, our_end) = (body(theirs), body(ours));
    let parked = wrote_cells(theirs)
        && ours[..our_end].ends_with(PARK)
        && !theirs[..their_end].ends_with(PARK);
    if parked {
        ours.drain(our_end - PARK.len()..our_end);
    }
    parked
}

/// Scripts for one buffer and renderer, frame after frame.
struct Gen {
    rng: Rng,
    script: Script,
    w: i32,
    h: i32,
}

impl Gen {
    fn color(&mut self) -> i32 {
        self.rng.pick(&colours()).raw()
    }

    /// From a little left of 0 to a little past `size`.
    fn around(&mut self, size: i32) -> i32 {
        self.rng.range(-3, size + 3)
    }

    fn area(&mut self) -> String {
        let (x, y) = (self.around(self.w), self.around(self.h));
        let w = self.rng.range(-1, self.w + 3);
        let h = self.rng.range(-1, self.h + 3);
        format!("{x} {y} {w} {h}")
    }

    fn cell(&mut self) -> String {
        let pad = self.rng.one_in(8);
        let ch = *self.rng.pick(if pad { &['中', '😀', '😁', '🎉'] } else { &GLYPHS[..] });
        let pad = if pad { "p" } else { "c" };
        let (fg, bg) = (self.color(), self.color());
        let underline = if self.rng.one_in(4) { self.color() } else { -1 };
        let style = if self.rng.one_in(2) { self.rng.below(256) } else { 0 };
        format!("{pad} {} {fg} {bg} {underline} {style}", Script::quote(&ch.to_string()))
    }

    fn size(&mut self) -> (i32, i32) {
        let w = if self.rng.one_in(5) { self.rng.range(1, 6) } else { self.rng.range(6, 40) };
        let h = if self.rng.one_in(5) { self.rng.range(1, 3) } else { self.rng.range(3, 10) };
        (w, h)
    }

    fn edit(&mut self) {
        let words = [
            "hello",
            "中文字",
            "a😀b",
            "░▒▓█",
            "  ",
            "x",
            "ｗｉｄｅ",
            "é",
            "𝓣ext",
            "😁",
            "🎉a😀",
            "────────",
            "aaaaaaaaaaaaaaaa",
            "          ",
            "a b c",
        ];
        match self.rng.below(12) {
            0..3 => {
                let (x, y) = (self.around(self.w), self.around(self.h));
                let text = *self.rng.pick(&words);
                let (fg, bg, bold) = (self.color(), self.color(), self.rng.below(2));
                self.script.push(format!("text {x} {y} {} {fg} {bg} {bold}", Script::quote(text)));
            }
            3 | 4 => {
                // blanks to the row's end, for the erases
                let (area, mut cell) = (self.area(), self.cell());
                if self.rng.one_in(2) {
                    let (bg, style) = (self.color(), *self.rng.pick(&[0, 1, 2, 4, 8, 64]));
                    cell = format!("c \" \" -1 {bg} -1 {style}");
                    let (x, y) = (self.rng.below(self.w), self.rng.below(self.h));
                    self.script.push(format!("fill {x} {y} {} 1 {cell}", self.w));
                } else {
                    self.script.push(format!("fill {area} {cell}"));
                }
            }
            5 | 6 => {
                let (x, y, cell) = (self.rng.below(self.w), self.rng.below(self.h), self.cell());
                self.script.push(format!("put {x} {y} {cell}"));
            }
            7 => {
                let (x, y) = (self.around(self.w), self.around(self.h));
                let (cols, rows) = (self.rng.range(-1, 8), self.rng.range(-1, 4));
                let id = *self.rng.pick(&[0, 1, 7, 0xFF_FFFF, 0x100_0000]);
                let (clip, bg) = (self.area(), self.color());
                self.script.push(format!("img {x} {y} {cols} {rows} {id} {clip} {bg}"));
            }
            8 => {
                let (area, by) = (self.area(), self.rng.range(-3, 4));
                self.script.push(format!("move {area} {by}"));
            }
            _ => {
                let seed = self.rng.below(1 << 30);
                let percent = *self.rng.pick(&[1, 5, 30, 100]);
                self.script.push(format!("noise {seed} {percent}"));
            }
        }
    }

    /// A scroll: the rows moved in the buffer, as a list moves them, and the renderer told.
    fn scroll(&mut self) {
        let full = !self.rng.one_in(4);
        let y = self.rng.range(-1, self.h);
        let h = self.rng.range(0, self.h - y.max(0) + 2);
        let area = if full { format!("0 {y} {} {h}", self.w) } else { self.area() };
        let by = self.rng.range(-4, 5);
        if !self.rng.one_in(4) {
            self.script.push(format!("move {area} {}", -by));
        }
        self.script.push(format!("hint {area} {by}"));
    }

    fn frame(&mut self) {
        for _ in 0..*self.rng.pick(&[0, 1, 1, 2, 3, 8]) {
            self.edit();
        }
        if self.rng.one_in(6) {
            self.scroll();
        }
        if self.rng.one_in(5) {
            if self.rng.one_in(3) {
                self.script.push("nocaret");
            } else {
                let (x, y) = (self.around(self.w), self.around(self.h));
                let (shape, blink) = (self.rng.below(3), self.rng.below(2));
                self.script.push(format!("caret {x} {y} {shape} {blink}"));
            }
        }
        match self.rng.below(40) {
            0 => {
                (self.w, self.h) = self.size();
                let keep = self.rng.below(2);
                self.script.push(format!("resize {} {} {keep}", self.w, self.h));
            }
            1 => {
                (self.w, self.h) = self.size();
                let keep = self.rng.below(2);
                self.script.push(format!("content {} {} {keep}", self.w, self.h));
            }
            2 => self.script.push("snap"),
            3 => self.script.push("adopt"),
            4 => self.script.push("resync"),
            5 => self.script.push("request_clear"),
            6 => {
                let color = self.rng.below(2);
                self.script.push(format!("lines {color}"));
            }
            _ => {}
        }
        let force = u8::from(self.rng.one_in(30));
        self.script.push(format!("render {force}"));
    }

    fn opts(&mut self) {
        let rep = self.rng.below(2);
        let scroll = u8::from(!self.rng.one_in(4));
        let erase = self.rng.below(2);
        let clear = u8::from(!self.rng.one_in(5));
        let relative = u8::from(self.rng.one_in(6));
        self.script.push(format!("opts {rep} {scroll} {erase} {clear} {relative}"));
    }

    /// Runs of blanks that differ in the text colour and the lines they carry, with every
    /// shortcut on and a block caret among them: what a terminal trusted by its name is sent.
    fn blanks(seed: u64) -> Script {
        let mut g = Gen { rng: Rng::new(seed), script: Script::new("render"), w: 0, h: 0 };
        (g.w, g.h) = (g.rng.range(6, 40), g.rng.range(1, 6));
        g.script.push(format!("new {} {} 0", g.w, g.h));
        let scroll = g.rng.below(2);
        g.script.push(format!("opts 1 {scroll} 1 1 0"));
        for _ in 0..8 {
            for _ in 0..g.rng.range(1, 5) {
                let (x, y) = (g.rng.below(g.w), g.rng.below(g.h));
                let width = if g.rng.one_in(2) { g.w } else { g.rng.range(1, 12) };
                let (fg, bg) = (g.color(), *g.rng.pick(&[-1, -1, 4, 196]));
                let line = *g.rng.pick(&[0, 0, 0, 1, 2, 4, 8, 32, 64, 128]);
                let underline = if g.rng.one_in(4) { g.color() } else { -1 };
                let ch = *g.rng.pick(&[" ", " ", " ", "a"]);
                let cell = format!("c \"{ch}\" {fg} {bg} {underline} {line}");
                g.script.push(format!("fill {x} {y} {width} 1 {cell}"));
            }
            if g.rng.one_in(2) {
                let (x, y) = (g.rng.below(g.w), g.rng.below(g.h));
                let shape = *g.rng.pick(&[0, 0, 0, 1, 2]);
                g.script.push(format!("caret {x} {y} {shape} 0"));
            }
            g.script.push("render 0");
        }
        g.script
    }

    fn scenario(seed: u64, size: Option<(i32, i32)>) -> Script {
        let mut g = Gen { rng: Rng::new(seed), script: Script::new("render"), w: 0, h: 0 };
        let big = size.is_some();
        (g.w, g.h) = size.unwrap_or_else(|| g.size());
        let sync = g.rng.below(2);
        g.script.push(format!("new {} {} {sync}", g.w, g.h));
        g.opts();
        if big {
            // banded frames: all of it painted, then parts of it
            g.script.push(format!("noise {seed} 100"));
            g.script.push("render 0");
            g.script.push("snap");
            for percent in [30, 3, 90] {
                g.script.push(format!("noise {} {percent}", seed + percent));
                g.script.push("render 0");
            }
            g.script.push("adopt");
            g.script.push("render 0");
            g.script.push("render 1");
            // nothing changed: no cell to write, no cursor to park
            g.script.push("render 0");
            // a frame that draws and hides the caret
            g.script.push("caret 1 1 0 0");
            g.script.push("render 0");
            g.script.push("nocaret");
            g.script.push(format!("noise {} 30", seed + 1));
            g.script.push("render 0");
        } else {
            for _ in 0..12 {
                g.frame();
                if g.rng.one_in(20) {
                    g.opts();
                }
            }
            let color = g.rng.below(2);
            g.script.push(format!("lines {color}"));
        }
        g.script
    }
}

/// What was taken out of the port's frames before comparing them.
#[derive(Default)]
struct Taken {
    parkings: usize,
    /// Blanks under a block caret.
    blanks: usize,
    /// Backgrounds set to the default before a scroll.
    grounds: usize,
}

/// Runs `script` on both sides, and counts in `taken` what it takes out of the port's frames.
#[track_caller]
fn check(oracle: &mut Oracle, script: &Script, cores: usize, taken: &mut Taken) {
    let want = oracle.ask(script);
    let mut got = port(script, cores);
    // how much longer the last frame was in the port than in what is compared
    let mut extra = 0;
    for ((theirs, ours), part) in want.iter().zip(&mut got.reply).zip(&got.parts) {
        match part {
            Part::Frame { halves, may_park, block, ground } => {
                extra = block.as_ref().map_or(0, |block| block.take(ours));
                taken.blanks += usize::from(extra > 0);
                if let Some(set) = ground {
                    extra += set.len();
                    ours.drain(set.clone());
                    taken.grounds += 1;
                }
                extra += allow_halves(theirs, ours, halves);
                if *may_park && unpark(theirs, ours) {
                    extra += PARK.len();
                    taken.parkings += 1;
                }
            }
            Part::Numbers if extra > 0 => {
                let numbers = String::from_utf8_lossy(ours).into_owned();
                let (bytes, rest) = numbers.split_once(' ').expect("numbers");
                let bytes = bytes.parse::<usize>().expect("a length") - extra;
                *ours = format!("{bytes} {rest}").into_bytes();
            }
            Part::Numbers => {}
            Part::Lines { halves } => {
                allow_halves(theirs, ours, halves);
            }
        }
    }
    parity::assert_replies(script, &want, &got.reply);
}

fn cores(oracle: &mut Oracle) -> usize {
    let reply = oracle.ask(&Script::new("cores"));
    std::str::from_utf8(&reply[0]).expect("text").parse().expect("a number")
}

#[test]
fn frames_are_the_same_bytes() {
    let mut oracle = Oracle::start();
    let cores = cores(&mut oracle);
    let mut taken = Taken::default();
    for seed in 0..3000 {
        check(&mut oracle, &Gen::scenario(seed, None), cores, &mut taken);
    }
    assert!(taken.blanks > 100, "only {} blanks under a block caret", taken.blanks);
    assert!(taken.grounds > 100, "only {} scrolls with a coloured pen", taken.grounds);
}

#[test]
fn blank_runs_in_their_own_colours_are_the_same_bytes() {
    let mut oracle = Oracle::start();
    let cores = cores(&mut oracle);
    let mut taken = Taken::default();
    for seed in 0..2000 {
        check(&mut oracle, &Gen::blanks(5000 + seed), cores, &mut taken);
    }
    assert!(taken.blanks > 500, "only {} blanks under a block caret", taken.blanks);
}

#[test]
fn big_frames_are_the_same_bytes() {
    let mut oracle = Oracle::start();
    let cores = cores(&mut oracle);
    // around the size where frames are split into bands, and well past it
    let mut taken = Taken::default();
    for (i, size) in [(200, 99), (200, 100), (1334, 15), (1250, 16), (320, 120), (401, 57)]
        .into_iter()
        .enumerate()
    {
        let script = Gen::scenario(1000 + i as u64, Some(size));
        check(&mut oracle, &script, cores, &mut taken);
    }
    assert!(cores < 2 || taken.parkings > 0, "no banded frame was parked: nothing was tried");
}
