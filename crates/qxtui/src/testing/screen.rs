//! A small terminal emulator: applies the renderer's output to a grid, so a test checks what
//! the terminal would show instead of matching bytes.

use crate::Color;
use crate::render::{CellBuffer, image, width};

/// What one cell of the screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenCell {
    pub ch: char,
    /// The right half of a wide character.
    pub pad: bool,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
}

const BLANK: ScreenCell =
    ScreenCell { ch: ' ', pad: false, fg: Color::DEFAULT, bg: Color::DEFAULT, bold: false };

/// It understands exactly what the renderer sends (CUP, CUF, CUB, CUU, CUD, CHA, CR, LF, SGR,
/// DECSTBM, SU, SD, ED 2, EL, REP, private modes, CAN) and panics on anything else, so a new
/// sequence can't slip past. It resizes as Ghostty's alternate screen does.
pub struct TerminalScreen {
    cells: Vec<ScreenCell>,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    top: i32,
    bottom: i32,
    pen: ScreenCell,
    pending_wrap: bool,
    resized: bool,
    last_glyph: Option<char>,
}

impl TerminalScreen {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            cells: vec![BLANK; (width * height) as usize],
            width,
            height,
            x: 0,
            y: 0,
            top: 0,
            bottom: height,
            pen: BLANK,
            pending_wrap: false,
            resized: false,
            last_glyph: None,
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// # Panics
    /// When the screen has no cell there.
    pub fn get(&self, x: i32, y: i32) -> ScreenCell {
        assert!((0..self.width).contains(&x) && (0..self.height).contains(&y));
        self.cells[(y * self.width + x) as usize]
    }

    /// # Panics
    /// On bytes the renderer has no business sending.
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut text = std::str::from_utf8(bytes).expect("bad UTF-8");
        while let Some(c) = text.chars().next() {
            text = &text[c.len_utf8()..];
            match c {
                '\x1b' => text = self.escape(text),
                '\r' => {
                    self.x = 0;
                    self.pending_wrap = false;
                }
                '\n' => {
                    self.y = (self.y + 1).min(self.height - 1);
                    self.pending_wrap = false;
                }
                // CAN cancels a sequence; between sequences it does nothing
                '\x18' => {}
                c if c < ' ' => panic!("unexpected control byte {c:?}"),
                c => self.glyph(c),
            }
        }
    }

    fn glyph(&mut self, c: char) {
        let w = if c == image::PLACEHOLDER { 1 } else { width::of(c) };
        if w == 0 {
            // combining marks and kitty's diacritics attach
            return;
        }
        let fits = self.x + w <= self.width;
        // a frame for a wider screen may still arrive after a resize: a wide character that
        // meets the edge goes to the next line
        assert!(fits || self.resized, "glyph past the right edge at ({},{})", self.x, self.y);
        if self.pending_wrap || !fits {
            self.pending_wrap = false;
            self.x = 0;
            self.y = (self.y + 1).min(self.height - 1);
        }
        if w > self.width {
            return;
        }
        self.last_glyph = Some(c);
        let at = (self.y * self.width + self.x) as usize;
        self.cut(at);
        self.cut(at + w as usize);
        self.cells[at] = ScreenCell { ch: c, pad: false, ..self.pen };
        if w == 2 {
            self.cells[at + 1] = ScreenCell { ch: ' ', pad: true, ..self.pen };
        }
        self.x += w;
        if self.x >= self.width {
            self.x = self.width - 1;
            self.pending_wrap = true;
        }
    }

    /// Writing or erasing from `at` on: a wide character that reaches across it is lost
    /// whole, as terminals do it.
    fn cut(&mut self, at: usize) {
        if self.cells.get(at).is_some_and(|c| c.pad) {
            for half in &mut self.cells[at - 1..=at] {
                (half.ch, half.pad) = (' ', false);
            }
        }
    }

    /// Acts on the sequence after an ESC, and answers what follows it.
    fn escape<'a>(&mut self, text: &'a str) -> &'a str {
        let mut chars = text.chars();
        match chars.next().expect("truncated escape") {
            // APC, DCS, OSC (graphics, queries): up to ST or BEL, no effect on cells
            '_' | 'P' | ']' => {
                let body = chars.as_str();
                let end = body.find(['\x07', '\x1b']).expect("unterminated string");
                let st = if body.as_bytes()[end] == 0x07 { 1 } else { 2 };
                return &body[end + st..];
            }
            '[' => {}
            other => panic!("unknown escape ESC {other}"),
        }
        let body = chars.as_str();
        let private = body.starts_with(['?', '>', '<', '=']);
        let body = &body[usize::from(private)..];
        let end = body
            .find(|c: char| !(c.is_ascii_digit() || c == ';' || c == ':'))
            .expect("truncated CSI");
        // -1: a parameter left out
        let p: Vec<i32> = body[..end].split([';', ':']).map(|n| n.parse().unwrap_or(-1)).collect();
        let f = body[end..].chars().next().expect("truncated CSI");
        let rest = &body[end + f.len_utf8()..];
        if private {
            assert!("hlupc".contains(f), "unknown private CSI {f}");
            return rest;
        }
        let arg = |k: usize, default: i32| p.get(k).copied().filter(|&v| v > 0).unwrap_or(default);
        if f != 'm' && f != 'b' {
            self.pending_wrap = false;
        }
        let (last_x, last_y) = (self.width - 1, self.height - 1);
        match f {
            'H' => {
                self.y = (arg(0, 1) - 1).clamp(0, last_y);
                self.x = (arg(1, 1) - 1).clamp(0, last_x);
            }
            'C' => self.x = (self.x + arg(0, 1)).min(last_x),
            'D' => self.x = (self.x - arg(0, 1)).max(0),
            'A' => self.y = (self.y - arg(0, 1)).max(0),
            'B' => self.y = (self.y + arg(0, 1)).min(last_y),
            'G' => self.x = (arg(0, 1) - 1).clamp(0, last_x),
            'm' => self.sgr(&p),
            'b' => {
                let glyph = self.last_glyph.expect("REP with nothing to repeat");
                for _ in 0..arg(0, 1) {
                    self.glyph(glyph);
                }
            }
            'J' => {
                assert!(arg(0, 0) == 2, "only ED 2 expected");
                self.cells.fill(ScreenCell { bg: self.pen.bg, ..BLANK });
            }
            'r' => {
                let (top, bottom) = (arg(0, 1) - 1, arg(1, self.height).min(self.height));
                // from a frame for a taller screen there may be nothing left of it: as
                // terminals do, it goes unheard
                if top < bottom {
                    (self.top, self.bottom) = (top, bottom);
                    (self.x, self.y) = (0, 0);
                }
            }
            'S' | 'T' => {
                let w = self.width as usize;
                let region = &mut self.cells[self.top as usize * w..self.bottom as usize * w];
                let rows = region.len() / w;
                let by = (arg(0, 1) as usize).min(rows) * w;
                let kept = region.len() - by;
                if f == 'S' {
                    region.copy_within(by.., 0);
                    region[kept..].fill(BLANK);
                } else {
                    region.copy_within(..kept, by);
                    region[..by].fill(BLANK);
                }
            }
            // EL 0 as terminals with background colour erase do it: blanks in the pen's bg
            'K' => {
                assert!(arg(0, 0) == 0, "only EL 0 expected");
                let from = (self.y * self.width + self.x) as usize;
                let to = ((self.y + 1) * self.width) as usize;
                self.cut(from);
                self.cells[from..to].fill(ScreenCell { bg: self.pen.bg, ..BLANK });
            }
            // window and cell size queries
            't' => {}
            other => panic!("unknown CSI {other}"),
        }
        rest
    }

    fn sgr(&mut self, p: &[i32]) {
        let mut p = p.iter().map(|&v| v.max(0));
        while let Some(v) = p.next() {
            match v {
                0 => self.pen = BLANK,
                1 => self.pen.bold = true,
                22 => self.pen.bold = false,
                39 => self.pen.fg = Color::DEFAULT,
                49 => self.pen.bg = Color::DEFAULT,
                38 | 48 => {
                    let mut next = || p.next().expect("short extended colour") as u8;
                    let c = match next() {
                        5 => Color::palette(next()),
                        2 => Color::rgb(next(), next(), next()),
                        kind => panic!("bad extended colour {kind}"),
                    };
                    if v == 38 {
                        self.pen.fg = c;
                    } else {
                        self.pen.bg = c;
                    }
                }
                other => panic!("unknown SGR {other}"),
            }
        }
    }

    /// Columns are cut or added on the right. With fewer rows, trailing rows without text go
    /// from the bottom (stopping at the cursor's row) and the rest off the top: the picture
    /// shifts up.
    pub fn resize(&mut self, width: i32, height: i32) {
        let mut excess = (self.height - height).max(0);
        let mut bottom = self.height;
        while excess > 0 && bottom - 1 > self.y && !self.row_has_text(bottom - 1) {
            bottom -= 1;
            excess -= 1;
        }
        let shift = excess;
        let mut cells = vec![BLANK; (width * height) as usize];
        let copy = width.min(self.width) as usize;
        for y in 0..height.min(bottom - shift) {
            let from = ((y + shift) * self.width) as usize;
            let to = (y * width) as usize;
            cells[to..to + copy].copy_from_slice(&self.cells[from..from + copy]);
        }
        self.cells = cells;
        (self.width, self.height) = (width, height);
        (self.top, self.bottom) = (0, height);
        self.resized = true;
        self.y -= shift;
        if self.y < 0 {
            (self.x, self.y) = (0, 0);
        }
        (self.x, self.y) = (self.x.min(width - 1), self.y.min(height - 1));
        self.pending_wrap = false;
    }

    fn row_has_text(&self, y: i32) -> bool {
        (0..self.width).any(|x| self.get(x, y).ch != ' ')
    }

    /// The first cell where the screen doesn't show `back`: characters and backgrounds
    /// everywhere, foreground and weight where there is ink.
    pub fn mismatch(&self, back: &CellBuffer) -> Option<(i32, i32)> {
        let w = back.width();
        (0..back.height()).flat_map(|y| (0..w).map(move |x| (x, y))).find(|&(x, y)| {
            let want = back.cells()[(y * w + x) as usize];
            let got = self.get(x, y);
            if want.is_pad() != got.pad {
                return true;
            }
            if want.is_pad() {
                return false;
            }
            let ch = if want.place().is_some() { image::PLACEHOLDER } else { want.ch() };
            if ch != got.ch || want.bg != got.bg {
                return true;
            }
            let bold = want.style().has(crate::render::Style::BOLD);
            !want.is_blank() && (want.fg != got.fg || bold != got.bold)
        })
    }
}
