//! A small terminal emulator: applies the renderer's output to a grid, so a test checks what
//! the terminal would show instead of matching bytes.

use crate::render::{CellBuffer, Style, cluster, image, width};
use crate::{Color, Size};

/// What one cell of the screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenCell {
    pub ch: char,
    /// The whole of a character of several code points, `ch` its first.
    pub cluster: Option<&'static str>,
    /// The right half of a wide character.
    pub pad: bool,
    pub fg: Color,
    pub bg: Color,
    pub style: Style,
    /// The colour of its underline, where that has one of its own.
    pub underline: Color,
    /// Which link it is part of, for [`TerminalScreen::link`]; 0 for none.
    pub link: u16,
}

pub const BLANK: ScreenCell = ScreenCell {
    ch: ' ',
    cluster: None,
    pad: false,
    fg: Color::DEFAULT,
    bg: Color::DEFAULT,
    style: Style::NONE,
    underline: Color::DEFAULT,
    link: 0,
};

const LINES: Style = Style::STRIKE.with(UNDERLINES);
const UNDERLINES: Style =
    Style::UNDERLINE.with(Style::DOUBLE_UNDERLINE).with(Style::CURLY_UNDERLINE);

/// It understands exactly what the renderer sends (CUP, CUF, CUB, CUU, CUD, CHA, CR, LF, SGR,
/// DECSTBM, SU, SD, ED 2, EL, REP, DECSCUSR, OSC 8, private modes, CAN) and panics on anything else, so
/// a new sequence can't slip past. It resizes as Ghostty's alternate screen does.
#[derive(Clone)]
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
    /// Set by a resize: a frame made for the other size may still arrive.
    resized: bool,
    /// Frames for several sizes are on their way at once: no frame ends a resize's excuse.
    pub mixed_sizes: bool,
    /// This frame erased the screen and has stayed on it, so it was made for this size.
    fresh: bool,
    last_glyph: Option<char>,
    caret_shows: bool,
    /// What DECSCUSR said last.
    caret_shape: i32,
    /// The screen of full-screen programs is on.
    pub alternate: bool,
    /// As a terminal that joins nothing: each code point of a cluster is a character of its own.
    pub apart: bool,
    /// The parameters and address of each link there has been, as sent.
    links: Vec<(String, String)>,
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
            mixed_sizes: false,
            fresh: false,
            last_glyph: None,
            caret_shows: true,
            caret_shape: 0,
            alternate: false,
            apart: false,
            links: Vec::new(),
        }
    }

    /// Shows these cells and this caret from here on, whatever was there before.
    ///
    /// # Panics
    /// When there are not as many as it has.
    pub fn show(&mut self, size: Size, cells: &[ScreenCell], caret: Option<(i32, i32)>) {
        self.resize(size.w, size.h);
        self.cells.copy_from_slice(cells);
        self.caret_shows = caret.is_some();
        (self.x, self.y) = caret.unwrap_or_default();
        self.pending_wrap = false;
    }

    pub fn cells(&self) -> &[ScreenCell] {
        &self.cells
    }

    /// Where the caret stands, if it shows, and its shape.
    pub fn caret(&self) -> Option<(i32, i32, i32)> {
        self.caret_shows.then_some((self.x, self.y, self.caret_shape))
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

    /// The parameters and the address of the link at (x, y), as they were sent.
    ///
    /// # Panics
    /// When the screen has no cell there.
    pub fn link(&self, x: i32, y: i32) -> Option<(&str, &str)> {
        let link = usize::from(self.get(x, y).link).checked_sub(1)?;
        self.links.get(link).map(|(params, address)| (params.as_str(), address.as_str()))
    }

    /// Whether a link was left open.
    pub fn link_open(&self) -> bool {
        self.pen.link != 0
    }

    /// OSC 8 with its number taken off.
    fn open_link(&mut self, rest: &str) {
        let (params, address) = rest.split_once(';').expect("OSC 8 without an address");
        assert!(address.bytes().all(|b| (b' '..=b'~').contains(&b)), "unsafe address {address:?}");
        self.pen.link = if address.is_empty() {
            0
        } else {
            let link = (params.to_owned(), address.to_owned());
            let at = self.links.iter().position(|old| *old == link).unwrap_or_else(|| {
                self.links.push(link);
                self.links.len() - 1
            });
            u16::try_from(at + 1).expect("too many links")
        };
    }

    /// # Panics
    /// On bytes the renderer has no business sending.
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut text = std::str::from_utf8(bytes).expect("bad UTF-8");
        let before = text;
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
                // as a whole, where it is one: a terminal that joins puts it in one cell
                c if self.apart => {
                    self.glyph(c, None, width::of_parts(c.encode_utf8(&mut [0; 4])));
                }
                c if c == image::PLACEHOLDER => self.glyph(c, None, 1),
                c => {
                    let from = &before[before.len() - text.len() - c.len_utf8()..];
                    let (end, columns) = width::unit(from);
                    let cluster = (end > c.len_utf8()).then(|| &from[..end]);
                    text = &from[end..];
                    self.glyph(c, cluster, columns);
                }
            }
        }
    }

    fn glyph(&mut self, c: char, cluster: Option<&str>, w: i32) {
        if w == 0 {
            // combining marks and kitty's diacritics attach
            return;
        }
        let fits = self.x + w <= self.width;
        // a frame for a wider screen may still arrive after a resize: a wide character that
        // meets the edge goes to the next line
        assert!(fits || self.resized, "glyph past the right edge at ({},{})", self.x, self.y);
        self.fresh &= fits;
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
        let cluster = cluster.and_then(cluster::whole);
        self.cells[at] = ScreenCell { ch: c, cluster, pad: false, ..self.pen };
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
                (half.ch, half.cluster, half.pad) = (' ', None, false);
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
                if let Some(rest) = body[..end].strip_prefix("8;") {
                    self.open_link(rest);
                }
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
            assert!("hlupcq".contains(f), "unknown private CSI {f}");
            match (p[0], f) {
                (25, 'h' | 'l') => self.caret_shows = f == 'h',
                (2026, 'h') => self.fresh = false,
                (2026, 'l') => self.resized &= self.mixed_sizes || !self.fresh,
                (1049, 'h' | 'l') => {
                    self.alternate = f == 'h';
                    self.cells.fill(BLANK);
                }
                _ => {}
            }
            return rest;
        }
        if f == ' ' {
            self.caret_shape = p[0].max(0);
            return rest.strip_prefix('q').expect("only DECSCUSR has a blank");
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
            'm' => self.sgr(&body[..end]),
            'b' => {
                let glyph = self.last_glyph.expect("REP with nothing to repeat");
                for _ in 0..arg(0, 1) {
                    self.glyph(glyph, None, width::of(glyph));
                }
            }
            'J' => {
                assert!(arg(0, 0) == 2, "only ED 2 expected");
                self.fresh = true;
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
                // most terminals fill the new rows with the pen's background, as they erase
                let ground = ScreenCell { bg: self.pen.bg, ..BLANK };
                if f == 'S' {
                    region.copy_within(by.., 0);
                    region[kept..].fill(ground);
                } else {
                    region.copy_within(..kept, by);
                    region[..by].fill(ground);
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
            // ECH as terminals with background colour erase do it, the cursor left where it is
            'X' => {
                let from = (self.y * self.width + self.x) as usize;
                let row_end = ((self.y + 1) * self.width) as usize;
                let to = row_end.min(from + arg(0, 1).max(1) as usize);
                self.cut(from);
                if to < row_end {
                    self.cut(to);
                }
                self.cells[from..to].fill(ScreenCell { bg: self.pen.bg, ..BLANK });
            }
            // window and cell size queries, and what every terminal answers
            't' | 'c' => {}
            other => panic!("unknown CSI {other}"),
        }
        rest
    }

    fn sgr(&mut self, codes: &str) {
        let mut codes = codes.split(';');
        while let Some(code) = codes.next() {
            let pen = &mut self.pen;
            let mut turn = |style: Style, off: Style| pen.style = pen.style.without(off) | style;
            match code {
                // a reset leaves a link open, as terminals do
                "" | "0" => self.pen = ScreenCell { link: pen.link, ..BLANK },
                "1" => turn(Style::BOLD, Style::NONE),
                "2" => turn(Style::FAINT, Style::NONE),
                "3" => turn(Style::ITALIC, Style::NONE),
                "4" => turn(Style::UNDERLINE, UNDERLINES),
                "4:2" => turn(Style::UNDERLINE | Style::DOUBLE_UNDERLINE, UNDERLINES),
                "4:3" => turn(Style::UNDERLINE | Style::CURLY_UNDERLINE, UNDERLINES),
                "5" => turn(Style::BLINK, Style::NONE),
                "9" => turn(Style::STRIKE, Style::NONE),
                "22" => turn(Style::NONE, Style::BOLD | Style::FAINT),
                "23" => turn(Style::NONE, Style::ITALIC),
                "24" => turn(Style::NONE, UNDERLINES),
                "25" => turn(Style::NONE, Style::BLINK),
                "29" => turn(Style::NONE, Style::STRIKE),
                "39" => pen.fg = Color::DEFAULT,
                "49" => pen.bg = Color::DEFAULT,
                "59" => pen.underline = Color::DEFAULT,
                "38" | "48" | "58" => {
                    let mut next = || {
                        let part = codes.next().and_then(|part| part.parse().ok());
                        part.expect("short extended colour")
                    };
                    let c = match next() {
                        5 => Color::palette(next()),
                        2 => Color::rgb(next(), next(), next()),
                        kind => panic!("bad extended colour {kind}"),
                    };
                    match code {
                        "38" => pen.fg = c,
                        "48" => pen.bg = c,
                        _ => pen.underline = c,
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

    /// The first cell where the screen doesn't show `back`, but for what nobody sees.
    pub fn mismatch(&self, back: &CellBuffer) -> Option<(i32, i32)> {
        let w = back.width();
        (0..back.height())
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .find(|&(x, y)| ScreenCell::printed(back, x, y).seen() != self.get(x, y).seen())
    }
}

impl ScreenCell {
    /// What a terminal shows for a cell of `back`. Half a wide character is none.
    pub fn printed(back: &CellBuffer, x: i32, y: i32) -> Self {
        let row = &back.cells()[(y * back.width()) as usize..][..back.width() as usize];
        let x = x as usize;
        let wide = |x: usize| !row[x].is_pad() && row[x].width() == 2;
        let cell = row[x];
        let pad = cell.is_pad() && x > 0 && wide(x - 1);
        let ch = match cell.ch() {
            _ if cell.is_pad() => ' ',
            _ if cell.place().is_some() => image::PLACEHOLDER,
            _ if wide(x) && !row.get(x + 1).is_some_and(|next| next.is_pad()) => '?',
            ch => ch,
        };
        let cluster = cell.cluster().filter(|_| ch != '?');
        let underline = back.underline(x as i32, y);
        let link = 0;
        Self { ch, cluster, pad, fg: cell.fg, bg: cell.bg, style: cell.style(), underline, link }
    }

    /// The same without what nobody sees. A blank has ink only where a line through or under it
    /// is drawn in its text colour; a right half looks as its left one does.
    pub fn seen(mut self) -> Self {
        // where it leads is not to be seen
        self.link = 0;
        if self.pad {
            return Self { pad: true, ..BLANK };
        }
        let inked = self.style.has(Style::STRIKE)
            || self.style.has(UNDERLINES) && self.underline.is_default();
        if self.ch == ' ' && self.cluster.is_none() && !inked {
            self.fg = Color::DEFAULT;
            self.style = Style::from_bits(self.style.bits() & LINES.bits());
        }
        // one line is drawn, whatever else the cell asks for
        let line = if self.style.has(Style::CURLY_UNDERLINE) {
            Style::UNDERLINE | Style::CURLY_UNDERLINE
        } else if self.style.has(Style::DOUBLE_UNDERLINE) {
            Style::UNDERLINE | Style::DOUBLE_UNDERLINE
        } else if self.style.has(Style::UNDERLINE) {
            Style::UNDERLINE
        } else {
            self.underline = Color::DEFAULT;
            Style::NONE
        };
        self.style = self.style.without(UNDERLINES) | line;
        self
    }
}
