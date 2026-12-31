//! The grid of cells widgets paint into, kept between frames.

use super::lines::{self, Lines, More};
use super::renderer::PARALLEL_CELLS;
use super::{CHARACTER, Cell, GROUND, Kind, Scrolled, Shape, Style, scan, width};
use crate::{Color, Rect};
use std::ops::Range;

/// A screenful of cells, row by row.
///
/// Every way of writing marks the rows it wrote, so the renderer compares only those: a screen
/// that doesn't change costs nothing. A wide character is two cells, the second a pad; writing
/// over either half blanks the other, because a terminal erases a wide glyph whole and a half
/// left behind would leave stale pixels on screen.
pub struct CellBuffer {
    cells: Vec<Cell>,
    pub(super) lines: Lines,
    /// What a terminal with `SHAPES` draws under the cells, in paint order.
    shapes: Vec<Shape>,
    /// Which parts of it show rows of something longer.
    scrolled: Vec<Scrolled>,
    row_dirty: Vec<bool>,
    width: i32,
    height: i32,
    // the paint clip: from (cx0, cy0) up to (cx1, cy1); i32::MAX is "no limit", which also
    // survives a resize
    cx0: i32,
    cy0: i32,
    cx1: i32,
    cy1: i32,
    /// For what a painter puts together before it writes it: kept, so that no frame allocates.
    pub(super) scratch: String,
}

/// What the text writers paint with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStyle {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
}

impl CellBuffer {
    /// A buffer of blank cells.
    ///
    /// # Panics
    /// When a side isn't positive.
    pub fn new(width: i32, height: i32) -> Self {
        assert!(width > 0 && height > 0, "a buffer of {width}x{height}");
        Self {
            cells: vec![Cell::EMPTY; width as usize * height as usize],
            lines: Lines::default(),
            shapes: Vec::new(),
            scrolled: Vec::new(),
            row_dirty: vec![true; height as usize],
            width,
            height,
            cx0: 0,
            cy0: 0,
            cx1: i32::MAX,
            cy1: i32::MAX,
            scratch: String::new(),
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// The shapes under these cells, in paint order.
    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn shapes_mut(&mut self) -> &mut Vec<Shape> {
        &mut self.shapes
    }

    /// The parts of the screen that show rows of something longer, for a terminal that lets
    /// them glide.
    pub fn scrolled(&self) -> &[Scrolled] {
        &self.scrolled
    }

    pub fn scrolled_mut(&mut self) -> &mut Vec<Scrolled> {
        &mut self.scrolled
    }

    /// Limits painting to `clip` (cut to the buffer) and answers the clip set before, to put
    /// back afterwards. A width or height of `i32::MAX` is unlimited.
    pub fn set_clip(&mut self, clip: Rect) -> Rect {
        let span = |from: i32, to: i32| if to == i32::MAX { to } else { to - from };
        let old = Rect::new(self.cx0, self.cy0, span(self.cx0, self.cx1), span(self.cy0, self.cy1));
        self.cx0 = clip.x.max(0);
        self.cy0 = clip.y.max(0);
        let end = |from: i32, edge: i32, len: i32| {
            if len == i32::MAX { len } else { from.max(edge) }
        };
        self.cx1 = end(self.cx0, clip.right(), clip.w);
        self.cy1 = end(self.cy0, clip.bottom(), clip.h);
        old
    }

    /// Painting may reach the whole buffer again.
    pub fn reset_clip(&mut self) {
        (self.cx0, self.cy0, self.cx1, self.cy1) = (0, 0, i32::MAX, i32::MAX);
    }

    /// Whether a clip narrower than the buffer is set.
    pub fn is_clipped(&self) -> bool {
        self.cx0 > 0 || self.cy0 > 0 || self.cx1 < self.width || self.cy1 < self.height
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && x < self.width && y >= 0 && y < self.height
    }

    /// What row `y` shows, as text: for a test that reads a screen. Empty outside the buffer.
    pub fn row_text(&self, y: i32) -> String {
        let mut line = String::new();
        (0..self.width()).filter_map(|x| self.get(x, y)).for_each(|cell| cell.write_to(&mut line));
        line
    }

    /// The cell at (x, y), if the buffer has one, without the colour its underline may have of
    /// its own: [`underline`](Self::underline) has that. The clip doesn't limit reading.
    pub fn get(&self, x: i32, y: i32) -> Option<Cell> {
        let mut cell = self.in_bounds(x, y).then(|| self.cells[self.index(x, y)])?;
        // written elsewhere, it would take the colour last kept there for its own
        cell.set_lined(false);
        Some(cell)
    }

    /// The cell at (x, y) to write, if it is in the buffer and inside the clip.
    pub fn get_mut(&mut self, x: i32, y: i32) -> Option<&mut Cell> {
        let inside = x >= self.cx0 && y >= self.cy0 && x < self.cx1 && y < self.cy1;
        if !inside || !self.in_bounds(x, y) {
            return None;
        }
        self.row_dirty[y as usize] = true;
        let at = self.index(x, y);
        Some(&mut self.cells[at])
    }

    /// Row `y` of the buffer to write, the clip aside, marked as written; with it what is kept
    /// beside its cells, which counts where a cell says so (none for most rows).
    pub(crate) fn row_mut(&mut self, y: i32) -> (&mut [Cell], &mut [More]) {
        let Some(y) = usize::try_from(y).ok().filter(|&y| y < self.row_dirty.len()) else {
            return (&mut [], &mut []);
        };
        self.row_dirty[y] = true;
        let width = usize::try_from(self.width).unwrap_or(0);
        let row = y * width..(y + 1) * width;
        let more: &mut [More] =
            if self.lines.in_row(y) { &mut self.lines.more[row.clone()] } else { &mut [] };
        (&mut self.cells[row], more)
    }

    /// The cells of rows `from..to` of the buffer to write, the clip aside; the rows are
    /// marked as written.
    pub(crate) fn rows_mut(&mut self, from: i32, to: i32) -> &mut [Cell] {
        let height = self.row_dirty.len();
        let to = usize::try_from(to).unwrap_or(0).min(height);
        let from = usize::try_from(from).unwrap_or(0).min(to);
        self.row_dirty[from..to].fill(true);
        let width = usize::try_from(self.width).unwrap_or(0);
        &mut self.cells[from * width..to * width]
    }

    /// All cells, row by row.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// All cells to write any way the caller likes (rows from several threads, say): every row
    /// counts as written, and the clip doesn't apply.
    pub fn cells_mut(&mut self) -> &mut [Cell] {
        self.mark_all_dirty();
        &mut self.cells
    }

    /// Which rows were written since the marks were last cleared.
    pub fn row_dirty(&self) -> &[bool] {
        &self.row_dirty
    }

    /// Marks every row written.
    pub fn mark_all_dirty(&mut self) {
        self.row_dirty.fill(true);
    }

    /// Marks one row written; a row the buffer doesn't have is ignored.
    pub fn mark_row(&mut self, y: i32) {
        if let Some(mark) = usize::try_from(y).ok().and_then(|y| self.row_dirty.get_mut(y)) {
            *mark = true;
        }
    }

    /// A row written again turned out to be as it was.
    pub(crate) fn unmark_row(&mut self, y: usize) {
        self.row_dirty[y] = false;
    }

    /// The marks have been acted on.
    pub fn clear_dirty(&mut self) {
        self.row_dirty.fill(false);
    }

    /// Row `y` of `src`, a buffer of this size; marking it written is the caller's business.
    pub(crate) fn copy_row(&mut self, src: &CellBuffer, y: usize) {
        let width = self.width as usize;
        let row = y * width..(y + 1) * width;
        self.cells[row.clone()].copy_from_slice(&src.cells[row.clone()]);
        if src.lines.in_row(y) {
            self.lines.open(self.cells.len(), self.row_dirty.len());
            self.lines.more[row.clone()].copy_from_slice(&src.lines.more[row.clone()]);
            self.lines.adopt(&self.cells, row, &src.lines.links);
        }
        if let Some(lined) = self.lines.rows.get_mut(y) {
            *lined = src.lines.in_row(y);
        }
        self.lines.settle(&self.cells);
    }

    /// Blanks the rows marked written and takes the marks away: as good as new, for a buffer
    /// that was new or blanked when the marks were last taken.
    pub(crate) fn blank_written(&mut self) {
        let width = self.width as usize;
        for (y, written) in self.row_dirty.iter_mut().enumerate() {
            if std::mem::take(written) {
                blank_all(&mut self.cells[y * width..(y + 1) * width]);
                if let Some(lined) = self.lines.rows.get_mut(y) {
                    *lined = false;
                }
            }
        }
    }

    /// Blanks every cell, clip or no clip.
    pub fn clear(&mut self) {
        blank_all(&mut self.cells);
        self.lines.rows.fill(false);
        self.mark_all_dirty();
    }

    /// Copies the cells of a rect from `src`, at the same place (an overlay's painted rect over
    /// the scene). The clip doesn't apply.
    pub fn blit_from(&mut self, src: &CellBuffer, rect: Rect) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = self.width.min(src.width).min(rect.right()).max(x0);
        let y1 = self.height.min(src.height).min(rect.bottom()).max(y0);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        self.row_dirty[y0 as usize..y1 as usize].fill(true);
        let (x0, x1) = (x0 as usize, x1 as usize);
        let (width, src_width) = (self.width as usize, src.width as usize);
        for row in y0 as usize..y1 as usize {
            let at = row * width;
            // a wide char below whose right half the rect covers loses its left half too:
            // the terminal draws a wide char whole, so a half left behind would push the
            // rect's first cell (a window's border) one column right, and the row after it
            let cuts_below_left = x0 > 0 && self.cells[at + x0].is_pad();
            let cuts_below_right = x1 < width && self.cells[at + x1].is_pad();
            let from = row * src_width;
            self.cells[at + x0..at + x1].copy_from_slice(&src.cells[from + x0..from + x1]);
            if src.lines.in_row(row) {
                self.lines.open(self.cells.len(), self.row_dirty.len());
                self.lines.rows[row] = true;
                self.lines.more[at + x0..at + x1]
                    .copy_from_slice(&src.lines.more[from + x0..from + x1]);
                self.lines.adopt(&self.cells, at + x0..at + x1, &src.lines.links);
            }
            if cuts_below_left {
                self.blank(at + x0 - 1);
            }
            if cuts_below_right {
                self.blank(at + x1);
            }
            // the rect's own wide chars cut by its edges: the same, from inside
            if self.cells[at + x0].is_pad() {
                self.blank(at + x0);
            }
            if x1 < src_width && src.cells[from + x1].is_pad() {
                self.blank(at + x1 - 1);
            }
        }
        self.lines.settle(&self.cells);
    }

    /// Moves the rows of a rect by `delta`: positive moves them up (the content scrolled
    /// forward), negative down. The rows moved out of are left as they were, to be painted
    /// over. The clip doesn't apply.
    pub fn move_rows(&mut self, rect: Rect, delta: i32) {
        let x0 = rect.x.max(0);
        let x1 = self.width.min(rect.right());
        let y0 = rect.y.max(0);
        let y1 = self.height.min(rect.bottom());
        let n = i64::from(y1) - i64::from(y0) - i64::from(delta).abs();
        if delta == 0 || x1 <= x0 || n <= 0 {
            return;
        }
        let (n, by) = (n as usize, delta.unsigned_abs() as usize);
        let (x0, len) = (x0 as usize, (x1 - x0) as usize);
        let (y0, width) = (y0 as usize, self.width as usize);
        let mut copy = |from: usize, to: usize| {
            let start = from * width + x0;
            self.cells.copy_within(start..start + len, to * width + x0);
            self.row_dirty[to] = true;
            if self.lines.in_row(from) {
                self.lines.rows[to] = true;
                self.lines.more.copy_within(start..start + len, to * width + x0);
            }
        };
        if delta > 0 {
            (y0..y0 + n).for_each(|to| copy(to + by, to));
        } else {
            (y0..y0 + n).rev().for_each(|from| copy(from, from + by));
        }
    }

    /// Fills a rect, cut to the buffer and the clip. A rect from an older, larger layout may
    /// start past the edge: it paints nothing.
    pub fn fill_rect(&mut self, rect: Rect, mut cell: Cell) {
        let Some((columns, rows)) = self.paintable(rect) else { return };
        // the colour of a cell taken out of a buffer stayed there
        cell.set_lined(false);
        let width = self.width as usize;
        self.row_dirty[rows.clone()].fill(true);
        let big = self.cells.len() >= PARALLEL_CELLS;
        let rows = &mut self.cells[rows.start * width..rows.end * width];
        if big {
            fill_rows(rows, width, columns, &cell, refill);
        } else {
            fill_rows(rows, width, columns, &cell, store);
        }
    }

    /// The columns and rows of a rect that may be painted, if there are any.
    fn paintable(&self, rect: Rect) -> Option<(Range<usize>, Range<usize>)> {
        let x0 = self.cx0.max(rect.x);
        let y0 = self.cy0.max(rect.y);
        let x1 = self.width.min(self.cx1).min(rect.right());
        let y1 = self.height.min(self.cy1).min(rect.bottom());
        (x0 < x1 && y0 < y1).then_some((x0 as usize..x1 as usize, y0 as usize..y1 as usize))
    }

    /// Gives the underlines of a rect, cut to the buffer and the clip, a colour of their own
    /// (SGR 58), or with [`Color::DEFAULT`] the text's again. It goes with what is in the cells
    /// now: like a style it stays under text written later, while a fill takes it away.
    pub fn set_underline(&mut self, rect: Rect, color: Color) {
        self.set_more(rect, !color.is_default(), |more| more.color = color);
    }

    /// Makes the cells of a rect, cut to the buffer and the clip, link to `address`: a click on
    /// them opens it where the terminal can. An empty one takes a link away, and so does one that
    /// is longer than 8192 bytes or has a control character in it. It goes with what is in the
    /// cells now, as [`set_underline`](Self::set_underline) does.
    pub fn set_link(&mut self, rect: Rect, address: &str) {
        if self.paintable(rect).is_none() {
            return;
        }
        let link = self.lines.links.number(address);
        self.set_more(rect, link != 0, |more| more.link = link);
        self.lines.settle(&self.cells);
    }

    /// Changes what is kept beside the cells of a rect. `adds`: there is something to keep
    /// afterwards whatever was there before.
    fn set_more(&mut self, rect: Rect, adds: bool, change: impl Fn(&mut More)) {
        let Some((columns, rows)) = self.paintable(rect) else { return };
        if adds {
            self.lines.open(self.cells.len(), self.row_dirty.len());
        }
        for y in rows {
            self.row_dirty[y] = true;
            if adds {
                self.lines.rows[y] = true;
            }
            let row = y * self.width as usize;
            for at in row + columns.start..row + columns.end {
                let mut more = lines::more(&self.lines.more, &self.cells[at], at);
                change(&mut more);
                let kept = more != More::default();
                self.cells[at].set_lined(kept);
                if kept {
                    self.lines.more[at] = more;
                }
            }
        }
    }

    /// Cuts the list to the `most` a terminal has room for: what was cut stands for no cell, or
    /// that one would be painted by nobody.
    pub fn cut_shapes(&mut self, most: usize) {
        if self.shapes.len() <= most {
            return;
        }
        for at in most..self.shapes.len() {
            let reach = self.shapes[at].spread();
            (reach.y..reach.bottom()).for_each(|y| self.mark_row(y));
        }
        self.shapes.truncate(most);
        self.mark_shapes();
    }

    /// Works out anew, for the rows marked as written, which cells the shapes stand for
    /// ([`GROUND`], [`CHARACTER`]): from the list and what the cells now are, a later shape
    /// deciding over an earlier one. A box stands for the grounds it says, and for the box
    /// drawing characters on its outline, or with [`Shape::every`] for every character on
    /// those grounds; a line for those in its area.
    ///
    /// [`GROUND`]: super::GROUND
    /// [`CHARACTER`]: super::CHARACTER
    pub fn mark_shapes(&mut self) {
        let width = self.width as usize;
        for y in 0..self.height as usize {
            if !self.row_dirty[y] {
                continue;
            }
            if self.lines.in_row(y) {
                for at in y * width..(y + 1) * width {
                    if lines::mark(&self.lines.more, &self.cells[at], at) != 0 {
                        self.put_mark(y, at, 0);
                    }
                }
            }
            for n in 0..self.shapes.len() {
                let shape = self.shapes[n];
                self.mark_row_of(&shape, n, y);
            }
        }
    }

    /// A drawn shadow spreads round its box: the cells it reaches let it show. A box laid
    /// over it decides for its own cells afterwards.
    fn mark_shadowed(&mut self, shape: &Shape, y: usize) {
        let reach = shape.spread();
        if (y as i32) < reach.y || y as i32 >= reach.bottom() {
            return;
        }
        for x in reach.x.max(0)..reach.right().min(self.width) {
            let at = y * self.width as usize + x as usize;
            let kept = lines::mark(&self.lines.more, &self.cells[at], at) & CHARACTER;
            self.put_mark(y, at, GROUND | kept);
        }
    }

    /// The shadow or glow of a part, number `n` of the list, shows round it on the cells that
    /// have only the page's ground, where that lies under all shapes; cells without a ground let
    /// it show anyway. On another shape a cell of that colour is a patch the shape would show
    /// through.
    fn mark_cast(&mut self, shape: &Shape, n: usize, y: usize) {
        let reach = shape.spread();
        if shape.strength == 0 || (y as i32) < reach.y || y as i32 >= reach.bottom() {
            return;
        }
        let whole = Rect::new(0, 0, self.width, self.height);
        let Some(page) = self.shapes.first().and_then(|first| first.page(whole)) else { return };
        let row = Rect::new(reach.x, y as i32, reach.w, 1);
        let crosses = |s: &Shape| s.covers() && !s.area.intersect(row).is_empty();
        let covered = self.shapes[1..n].iter().any(crosses);
        for x in reach.x.max(0)..reach.right().min(self.width) {
            let at = y * self.width as usize + x as usize;
            if self.cells[at].bg != page {
                continue;
            }
            let here = |s: &&Shape| s.covers() && s.area.contains(x, y as i32);
            let under = covered.then(|| self.shapes[..n].iter().rev().find(here)).flatten();
            if under.is_none_or(|s| s.kind == Kind::Ground && s.fill == page) {
                let kept = lines::mark(&self.lines.more, &self.cells[at], at) & CHARACTER;
                self.put_mark(y, at, GROUND | kept);
            }
        }
    }

    /// The cells of a free text that is drawn at its place are not painted. Those round them
    /// that it reaches into let it show.
    fn mark_text(&mut self, shape: &Shape, y: usize) {
        let row = y as i32;
        let area = shape.area;
        if shape.text.plain || row < area.y || row >= area.bottom() {
            return;
        }
        for x in area.x.max(0)..area.right().min(self.width) {
            let at = y * self.width as usize + x as usize;
            if Some(self.cells[at].bg) == shape.stands {
                let kept = match shape.text.cells.contains(x, row) {
                    true => CHARACTER,
                    false => lines::mark(&self.lines.more, &self.cells[at], at) & CHARACTER,
                };
                self.put_mark(y, at, GROUND | kept);
            }
        }
    }

    /// The cells that show what a picture among the shapes does are not painted.
    fn mark_pictured(&mut self, shape: &Shape, y: usize) {
        let (area, row) = (shape.area, y as i32);
        if row < area.y || row >= area.bottom() {
            return;
        }
        for x in area.x.max(0)..area.right().min(self.width) {
            let at = y * self.width as usize + x as usize;
            if shape.shows_for(self.cells[at], x, row) {
                self.put_mark(y, at, GROUND | CHARACTER);
            }
        }
    }

    /// `shape` is number `n` of the list.
    fn mark_row_of(&mut self, shape: &Shape, n: usize, y: usize) {
        match shape.kind {
            _ if shape.rests => return,
            // a pop-up's has no colour of its own
            Kind::Shadow if shape.fill.is_default() => return self.mark_shadowed(shape, y),
            Kind::Shadow => return self.mark_cast(shape, n, y),
            Kind::Text => return self.mark_text(shape, y),
            Kind::Among => return self.mark_pictured(shape, y),
            _ => {}
        }
        let Some(stands) = shape.stands.or(shape.blocks) else { return };
        let area = shape.area;
        let row = y as i32;
        if row < area.y || row >= area.bottom() {
            return;
        }
        let top = row == area.y && !shape.cut.top;
        let bottom = row == area.bottom() - 1 && !shape.cut.bottom;
        for x in area.x.max(0)..area.right().min(self.width) {
            let at = y * self.width as usize + x as usize;
            let cell = self.cells[at];
            let outline = match shape.kind {
                Kind::Line => true,
                Kind::Box if shape.line_width > 0 => {
                    top || bottom
                        || (x == area.x && !shape.cut.left)
                        || (x == area.right() - 1 && !shape.cut.right)
                }
                _ => false,
            };
            let drawn = outline && matches!(cell.single_char(), '\u{2500}'..='\u{257F}');
            let marks = match () {
                // a stroke takes the character's place, on the ground it was laid for
                () if shape.kind == Kind::Stroke && cell.bg == stands => GROUND | CHARACTER,
                () if (drawn || shape.every) && cell.bg == stands => GROUND | CHARACTER,
                () if drawn => GROUND | CHARACTER,
                () if shape.blocks == Some(cell.fg)
                    && matches!(cell.single_char(), '▐' | '▌' | '▍' | '▎') =>
                {
                    GROUND | CHARACTER
                }
                // a mark stands for its half blocks alone: other cells are what is under it's
                () if shape.stands.is_none() => continue,
                () if cell.bg == stands => GROUND,
                () => 0,
            };
            self.put_mark(y, at, marks);
        }
    }

    fn put_mark(&mut self, y: usize, at: usize, marks: u8) {
        if marks != 0 {
            self.lines.open(self.cells.len(), self.row_dirty.len());
        } else if lines::mark(&self.lines.more, &self.cells[at], at) == 0 {
            return;
        }
        let mut more = lines::more(&self.lines.more, &self.cells[at], at);
        more.marks = marks;
        let lined = more != More::default();
        self.cells[at].set_lined(lined);
        if lined {
            self.lines.rows[y] = true;
            self.lines.more[at] = more;
        }
    }

    /// The marks of the cell at (x, y); none outside the buffer.
    pub fn mark(&self, x: i32, y: i32) -> u8 {
        if !self.in_bounds(x, y) {
            return 0;
        }
        let at = self.index(x, y);
        lines::mark(&self.lines.more, &self.cells[at], at)
    }

    /// The address the cell at (x, y) links to: none outside the buffer.
    pub fn link(&self, x: i32, y: i32) -> Option<&str> {
        let at = self.in_bounds(x, y).then(|| self.index(x, y))?;
        let link = lines::more(&self.lines.more, &self.cells[at], at).link;
        self.lines.links.get(link).map(|link| &*link.address)
    }

    /// The colour of the underline at (x, y): the default where it is the text's own, and
    /// outside the buffer.
    pub fn underline(&self, x: i32, y: i32) -> Color {
        if !self.in_bounds(x, y) {
            return Color::DEFAULT;
        }
        let at = self.index(x, y);
        lines::more(&self.lines.more, &self.cells[at], at).color
    }

    /// Writes text at (x, y), cut at the buffer's edges and the clip. Answers the cells written.
    pub fn write_text(&mut self, x: i32, y: i32, text: &str, style: TextStyle) -> i32 {
        self.write_text_clipped(Rect::new(0, 0, self.width, self.height), x, y, text, style)
    }

    /// Writes one line of text inside `clip` (a widget's rect) as well as the buffer and its
    /// clip; answers the cells written. A wide character takes two cells and is never cut in
    /// two; marks take none; a tab goes to the next column divisible by 8, as blanks; other
    /// control characters are blanks, never sent as they are (a stray `\r` would return the
    /// terminal's cursor mid-row). The cells keep their other styles.
    pub fn write_text_clipped(
        &mut self,
        clip: Rect,
        x: i32,
        y: i32,
        text: &str,
        style: TextStyle,
    ) -> i32 {
        let Some((row, low, end)) = self.writable(clip, y) else { return 0 };
        let at = row * self.width as usize;

        let mut written = 0;
        let mut cx = x;
        // the first cell written, and whether it was a pad before
        let mut first = None;
        let all_ascii = text.is_ascii();
        let mut chars = text.chars();
        loop {
            // printable ASCII, which text mostly is, has a column each and nothing to ask
            let ascii = chars.as_str().as_bytes().first().is_some_and(u8::is_ascii);
            if ascii && cx >= low && cx < end {
                let rest = chars.as_str();
                let cells = &mut self.cells[at + cx as usize..at + end as usize];
                let was_pad = cells[0].is_pad();
                let mut n = 0;
                // the last one before anything that may go on it is looked at with that
                let plain = if all_ascii {
                    rest.as_bytes()
                } else {
                    let bytes = rest.as_bytes();
                    let end = match bytes.iter().position(|byte| !byte.is_ascii()) {
                        Some(at) if !width::begins_anew(&bytes[at..]) => at.saturating_sub(1),
                        at => at.unwrap_or(bytes.len()),
                    };
                    &bytes[..end]
                };
                for (cell, &byte) in cells.iter_mut().zip(plain) {
                    if !(b' '..0x7F).contains(&byte) {
                        break;
                    }
                    paint(cell, char::from(byte), style);
                    n += 1;
                }
                if n > 0 {
                    first.get_or_insert((cx as usize, was_pad));
                    chars = rest[n..].chars();
                    cx += n as i32;
                    written += n as i32;
                }
            }
            let Some(c) = chars.next() else {
                break;
            };
            if c == '\t' {
                let stop = cx.div_euclid(8).wrapping_add(1).wrapping_mul(8);
                if cx < low {
                    cx = stop.min(low);
                }
                while cx < stop && cx < end {
                    let i = at + cx as usize;
                    first.get_or_insert((cx as usize, self.cells[i].is_pad()));
                    paint(&mut self.cells[i], ' ', style);
                    cx += 1;
                    written += 1;
                }
                if cx >= end {
                    break;
                }
                continue;
            }
            // the other C0 controls, and DEL
            if c < ' ' || c == '\u{7F}' {
                if cx >= low && cx < end {
                    let i = at + cx as usize;
                    first.get_or_insert((cx as usize, self.cells[i].is_pad()));
                    paint(&mut self.cells[i], ' ', style);
                    written += 1;
                }
                cx = cx.saturating_add(1);
                continue;
            }
            let rest = chars.as_str();
            let from = || &text[text.len() - rest.len() - c.len_utf8()..];
            let (length, w) = width::unit_of(c, rest, from);
            if length > c.len_utf8() {
                chars = rest[length - c.len_utf8()..].chars();
            }
            if w == 0 {
                continue;
            }
            if cx < low {
                cx = cx.saturating_add(w);
                continue;
            }
            if cx.saturating_add(w) > end {
                break;
            }
            let i = at + cx as usize;
            first.get_or_insert((cx as usize, self.cells[i].is_pad()));
            paint(&mut self.cells[i], c, style);
            // with no room in the table the first code point stands for it, a blank beside it
            // where that one is narrower, so the line keeps its columns
            let whole = length == c.len_utf8() || self.cells[i].set_cluster(&from()[..length], w);
            if w == 2 {
                if whole || width::of(c) == 2 {
                    let pad = &mut self.cells[i + 1];
                    pad.set_pad(c);
                    paint_attributes(pad, style);
                } else {
                    paint(&mut self.cells[i + 1], ' ', style);
                }
            }
            cx += w;
            written += w;
        }
        if let Some((first, was_pad)) = first {
            self.heal_span(row, first, cx.min(end).max(0) as usize, was_pad);
        }
        written
    }

    /// Writes the cells of row `y` in the columns `from..to`, each with the character and
    /// style `cell` answers for its column: what one text write per column does, with the
    /// clip worked out once. Every character must pass [`fits_one_cell`].
    pub(super) fn write_cells(
        &mut self,
        clip: Rect,
        y: i32,
        from: i32,
        to: i32,
        mut cell: impl FnMut(i32) -> (char, TextStyle),
    ) {
        let Some((row, low, end)) = self.writable(clip, y) else { return };
        let (from, to) = (from.max(low), to.min(end));
        if from >= to {
            return;
        }
        let at = row * self.width as usize;
        let (x0, x1) = (from as usize, to as usize);
        let was_pad = self.cells[at + x0].is_pad();
        for (column, here) in (from..to).zip(&mut self.cells[at + x0..at + x1]) {
            let (c, style) = cell(column);
            debug_assert!(fits_one_cell(c), "{c:?}");
            paint(here, c, style);
        }
        self.heal_span(row, x0, x1, was_pad);
    }

    /// The row a text write at `y` inside `clip` goes to, marked dirty, and the columns it
    /// may write; none when the row is cut away.
    fn writable(&mut self, mut clip: Rect, y: i32) -> Option<(usize, i32, i32)> {
        if self.is_clipped() {
            let left = clip.x.max(self.cx0);
            let top = clip.y.max(self.cy0);
            let right = clip.right().min(self.cx1);
            let bottom = clip.bottom().min(self.cy1);
            if right <= left || bottom <= top {
                return None;
            }
            clip = Rect::new(left, top, right - left, bottom - top);
        }
        if y < 0 || y >= self.height || y < clip.y || y >= clip.bottom() {
            return None;
        }
        let row = y as usize;
        self.row_dirty[row] = true;
        Some((row, clip.x.max(0), clip.right().min(self.width)))
    }

    /// Resizes. With `preserve`, the part both sizes have keeps its content, so only what is
    /// new needs painting after the terminal changed size; without, every cell is blank.
    ///
    /// # Panics
    /// When a side isn't positive.
    pub fn resize(&mut self, width: i32, height: i32, preserve: bool) {
        assert!(width > 0 && height > 0, "a buffer of {width}x{height}");
        let old = (self.width as usize, self.height as usize);
        let (w, h) = (width as usize, height as usize);
        // in place: a window dragged smaller and back touches no new memory
        if preserve {
            refit(&mut self.cells, old, (w, h), Cell::EMPTY);
            if !self.lines.rows.is_empty() {
                refit(&mut self.lines.more, old, (w, h), More::default());
                self.lines.rows.resize(h, false);
            }
        } else {
            self.cells.truncate(w * h);
            blank_all(&mut self.cells);
            self.cells.resize(w * h, Cell::EMPTY);
            self.lines.more.clear();
            self.lines.rows.clear();
        }
        self.width = width;
        self.height = height;
        self.row_dirty.clear();
        self.row_dirty.resize(h, true);
    }

    fn index(&self, x: i32, y: i32) -> usize {
        y as usize * self.width as usize + x as usize
    }

    /// Half of a wide char cut apart becomes a plain space (its colours stay).
    fn blank(&mut self, i: usize) {
        self.cells[i].set_ch(' ');
    }

    /// [`heal`] for the cells [x0, x1) of row `row`.
    fn heal_span(&mut self, row: usize, x0: usize, x1: usize, first_was_pad: bool) {
        let width = self.width as usize;
        heal(&mut self.cells[row * width..(row + 1) * width], x0, x1, first_was_pad);
    }
}

/// Resizes a grid in place from (width, height) `old` to `new`: what both have stays where it
/// was on the screen, the rest is `empty`.
fn refit<T: Copy>(grid: &mut Vec<T>, old: (usize, usize), new: (usize, usize), empty: T) {
    let ((old_w, old_h), (w, h)) = (old, new);
    let (copy_w, copy_h) = (old_w.min(w), old_h.min(h));
    if w < old_w {
        for y in 1..copy_h {
            grid.copy_within(y * old_w..y * old_w + copy_w, y * w);
        }
    }
    grid.resize(grid.len().max(w * h), empty);
    if w > old_w {
        // bottom up: each row moves to a later place than the ones above it hold
        for y in (0..copy_h).rev() {
            grid.copy_within(y * old_w..y * old_w + copy_w, y * w);
            grid[y * w + copy_w..(y + 1) * w].fill(empty);
        }
    }
    grid.truncate(w * h);
    grid[copy_h * w..].fill(empty);
}

/// After writing the cells [x0, x1) of a row: a wide character whose other half lay just
/// outside has lost it, so that half is blanked too. `first_was_pad`: the first cell was
/// a right half before the write, so its left neighbour is that character.
#[inline]
fn heal(row: &mut [Cell], x0: usize, x1: usize, first_was_pad: bool) {
    if x1 <= x0 {
        return;
    }
    if first_was_pad && x0 > 0 && !row[x0].is_pad() && !row[x0 - 1].is_pad() {
        row[x0 - 1].set_ch(' ');
    }
    if row.get(x1).is_some_and(Cell::is_pad) && !is_wide(&row[x1 - 1]) {
        row[x1].set_ch(' ');
    }
}

/// Whether a text write of `c` alone paints exactly the one cell it is at: not wide, not a
/// mark, not a control, not the joiner.
pub(super) fn fits_one_cell(c: char) -> bool {
    c >= ' ' && c != '\u{7F}' && c != '\u{200D}' && width::of(c) == 1
}

fn fill_rows(
    rows: &mut [Cell],
    width: usize,
    columns: Range<usize>,
    cell: &Cell,
    fill: impl Fn(&mut [Cell], &Cell),
) {
    for row in rows.chunks_exact_mut(width) {
        let was_pad = row[columns.start].is_pad();
        fill(&mut row[columns.clone()], cell);
        if !cell.is_pad() {
            heal(row, columns.start, columns.end, was_pad);
        }
    }
}

fn blank_all(cells: &mut [Cell]) {
    if cells.len() >= PARALLEL_CELLS {
        refill(cells, &Cell::EMPTY);
    } else {
        store(cells, &Cell::EMPTY);
    }
}

/// `slice::fill` that writes only the blocks with something else in them. A frame is cleared
/// and drawn again with most cells as they were, and memory that isn't written stays in the
/// caches of the threads that send a big frame. Where one thread both draws and sends it,
/// comparing costs more than it saves: a few changes strewn about are each a wrong guess for
/// the processor.
fn refill(cells: &mut [Cell], cell: &Cell) {
    let (blocks, rest) = cells.as_chunks_mut::<4>();
    for block in blocks {
        if !scan::all_are(block, cell) {
            store(block, cell);
        }
    }
    store(rest, cell);
}

/// `slice::fill` with the cell held in a register: that one reads it from memory again for
/// every cell it stores.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn store(cells: &mut [Cell], cell: &Cell) {
    use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_storeu_si128};
    let (blocks, rest) = cells.as_chunks_mut::<4>();
    rest.fill(*cell);
    // the sides of a box, one cell wide
    if blocks.is_empty() {
        return;
    }
    let four = [*cell; 4];
    let p = four.as_ptr().cast::<__m128i>();
    // SAFETY: SSE2 is part of every x86_64; four cells are 48 initialised bytes, no padding.
    let held = unsafe { [0, 1, 2].map(|i| _mm_loadu_si128(p.add(i))) };
    for block in blocks {
        let p = block.as_mut_ptr().cast::<__m128i>();
        // SAFETY: as above, and `held` is four whole cells.
        unsafe {
            _mm_storeu_si128(p, held[0]);
            _mm_storeu_si128(p.add(1), held[1]);
            _mm_storeu_si128(p.add(2), held[2]);
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn store(cells: &mut [Cell], cell: &Cell) {
    cells.fill(*cell);
}

/// Whether the cell is the left half of a wide character (its pad follows).
pub(super) fn is_wide(cell: &Cell) -> bool {
    !cell.is_pad() && cell.width() == 2
}

fn paint(cell: &mut Cell, ch: char, style: TextStyle) {
    cell.set_ch(ch);
    paint_attributes(cell, style);
}

/// Text sets colours and boldness; what else a cell is styled with stays.
fn paint_attributes(cell: &mut Cell, style: TextStyle) {
    cell.fg = style.fg;
    cell.bg = style.bg;
    let kept = cell.style().without(Style::BOLD);
    cell.set_style(if style.bold { kept | Style::BOLD } else { kept });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::width;

    fn fg(fg: u8) -> TextStyle {
        TextStyle { fg: Color::palette(fg), ..TextStyle::default() }
    }

    fn cell(ch: char, fg: u8) -> Cell {
        Cell::new(ch, Color::palette(fg), Color::DEFAULT)
    }

    fn at(b: &CellBuffer, x: i32, y: i32) -> Cell {
        b.get(x, y).expect("in the buffer")
    }

    fn rows(b: &CellBuffer) -> String {
        let rows: Vec<String> = b
            .cells()
            .chunks(b.width() as usize)
            .map(|row| row.iter().map(Cell::ch).collect())
            .collect();
        rows.join("|")
    }

    #[test]
    fn a_cell_written_is_read_back() {
        let mut b = CellBuffer::new(10, 5);
        *b.get_mut(3, 2).unwrap() = cell('X', 9);
        assert_eq!(at(&b, 3, 2), cell('X', 9));
    }

    #[test]
    fn there_is_no_cell_outside_the_buffer() {
        let mut b = CellBuffer::new(10, 5);
        assert!(b.get(10, 0).is_none() && b.get(0, 5).is_none());
        assert!(b.get_mut(-1, 0).is_none() && b.get_mut(0, 5).is_none());
    }

    #[test]
    fn a_new_buffer_is_blank() {
        let b = CellBuffer::new(4, 4);
        assert!(b.cells().iter().all(|&c| c == Cell::EMPTY));
    }

    #[test]
    fn a_fill_stores_the_cell_in_every_place_and_no_other() {
        let new = Cell::new('é', Color::rgb(1, 2, 3), Color::palette(4)).styled(Style::ITALIC);
        for len in 0..20 {
            for from in 0..=len {
                let mut cells = vec![Cell::EMPTY; len];
                let mut plain = cells.clone();
                store(&mut cells[from..], &new);
                plain[from..].fill(new);
                assert_eq!(cells, plain);
                // over itself, and with one cell of another kind in any place
                for other in from..len {
                    cells[other] = Cell::EMPTY;
                    refill(&mut cells[from..], &new);
                    assert_eq!(cells, plain);
                }
                cells.fill(Cell::EMPTY);
                refill(&mut cells[from..], &new);
                assert_eq!(cells, plain);
            }
        }
    }

    #[test]
    fn a_big_buffer_is_filled_as_a_small_one_is() {
        let (w, h) = (250, 90);
        let wide = TextStyle::default();
        let mut big = CellBuffer::new(w, h);
        for y in 0..h {
            big.write_text(y % 7, y, "中文 and what is not 漢字", wide);
        }
        for (x, y, rw, rh) in [(1, 0, 9, 30), (0, 20, 250, 3), (4, 60, 1, 30), (6, 3, 13, 80)] {
            // the same rows in a buffer too small to be sent by several threads
            let mut small = CellBuffer::new(w, 1);
            let mut expected = big.cells().to_vec();
            for row in y..y + rh {
                let at = (row * w) as usize..((row + 1) * w) as usize;
                small.cells_mut().copy_from_slice(&expected[at.clone()]);
                small.fill_rect(Rect::new(x, 0, rw, 1), cell('#', 1));
                expected[at].copy_from_slice(small.cells());
            }
            big.fill_rect(Rect::new(x, y, rw, rh), cell('#', 1));
            assert!(big.cells() == expected, "{x},{y} {rw}x{rh}");
        }
        big.clear();
        assert!(big.cells().iter().all(|c| *c == Cell::EMPTY));
    }

    #[test]
    fn write_text_clips_to_the_buffer() {
        let mut b = CellBuffer::new(5, 2);
        assert_eq!(b.write_text(3, 0, "hello", TextStyle::default()), 2);
        assert_eq!((at(&b, 3, 0).ch(), at(&b, 4, 0).ch()), ('h', 'e'));
        assert_eq!(b.write_text(0, 5, "offscreen", TextStyle::default()), 0);
        assert_eq!(b.write_text(0, -1, "offscreen", TextStyle::default()), 0);
    }

    #[test]
    fn write_text_clips_a_negative_start() {
        let mut b = CellBuffer::new(5, 1);
        assert_eq!(b.write_text(-2, 0, "abcd", TextStyle::default()), 2);
        assert_eq!(at(&b, 0, 0).ch(), 'c');
    }

    #[test]
    fn write_text_stops_at_the_clip_edge() {
        let mut b = CellBuffer::new(40, 5);
        let written = b.write_text_clipped(Rect::new(10, 0, 5, 5), 12, 1, "hello world", fg(7));
        assert_eq!(written, 3);
        assert_eq!(at(&b, 14, 1).ch(), 'l');
        assert_eq!((at(&b, 15, 1), at(&b, 11, 1)), (Cell::EMPTY, Cell::EMPTY));
    }

    #[test]
    fn fill_rect_clips() {
        let mut b = CellBuffer::new(6, 4);
        b.fill_rect(Rect::new(4, 2, 10, 10), cell('#', 1));
        assert_eq!((at(&b, 5, 3).ch(), at(&b, 4, 2).ch()), ('#', '#'));
        assert_eq!((at(&b, 3, 2), at(&b, 4, 1)), (Cell::EMPTY, Cell::EMPTY));
    }

    #[test]
    fn a_stale_rect_beyond_a_shrunk_buffer_paints_nothing() {
        let mut b = CellBuffer::new(40, 10);
        b.fill_rect(Rect::new(75, 2, 25, 5), cell('X', 1));
        assert!(b.cells().iter().all(|&c| c == Cell::EMPTY));
        b.fill_rect(Rect::new(35, 0, 20, 3), cell('Y', 1));
        assert_eq!((at(&b, 39, 2).ch(), at(&b, 34, 2)), ('Y', Cell::EMPTY));
    }

    #[test]
    fn resize_with_preserve_keeps_the_overlap() {
        let mut b = CellBuffer::new(4, 4);
        *b.get_mut(1, 1).unwrap() = cell('K', 5);
        *b.get_mut(3, 3).unwrap() = cell('L', 6);
        b.resize(6, 3, true);
        assert_eq!(at(&b, 1, 1).ch(), 'K');
        assert_eq!((at(&b, 4, 0), at(&b, 5, 2)), (Cell::EMPTY, Cell::EMPTY));
    }

    #[test]
    fn resize_without_preserve_clears() {
        let mut b = CellBuffer::new(4, 4);
        *b.get_mut(1, 1).unwrap() = cell('K', 5);
        b.resize(4, 4, false);
        assert_eq!(at(&b, 1, 1), Cell::EMPTY);
    }

    #[test]
    fn move_rows_shifts_a_rects_rows_either_way() {
        let mut b = CellBuffer::new(6, 5);
        for y in 0..5 {
            b.write_text(0, y, &y.to_string().repeat(6), TextStyle::default());
        }
        b.move_rows(Rect::new(1, 1, 4, 3), 1);
        assert_eq!(rows(&b), "000000|122221|233332|333333|444444");
        b.move_rows(Rect::new(1, 1, 4, 3), -2);
        assert_eq!(rows(&b), "000000|122221|233332|322223|444444");
    }

    #[test]
    fn shapes_mark_the_cells_that_show_what_they_stand_for() {
        let (ground, chosen) = (Color::rgb(1, 1, 1), Color::rgb(2, 2, 2));
        let mut b = CellBuffer::new(8, 4);
        let blank = Cell::new(' ', Color::DEFAULT, ground);
        b.fill_rect(Rect::new(0, 0, 8, 4), blank);
        let on_ground = TextStyle { bg: ground, ..TextStyle::default() };
        b.write_text(0, 0, "┌─ a ──┐", on_ground);
        b.write_text(0, 1, "│", on_ground);
        b.write_text(2, 1, "hi", TextStyle { bg: chosen, ..TextStyle::default() });
        // a scrollbar over the border is no box drawing: it stays, on the box
        b.write_text(7, 1, "⢸", on_ground);
        let shape = Shape {
            area: Rect::new(0, 0, 8, 3),
            line_width: 4,
            stands: Some(ground),
            ..Shape::default()
        };
        b.shapes_mut().push(shape);
        b.mark_shapes();
        let marks = |b: &CellBuffer, y| -> Vec<u8> { (0..8).map(|x| b.mark(x, y)).collect() };
        assert_eq!(marks(&b, 0), [3, 3, 1, 1, 1, 3, 3, 3]);
        assert_eq!(marks(&b, 1), [3, 1, 0, 0, 1, 1, 1, 1]);
        assert_eq!(marks(&b, 3), [0; 8]);
        // one that stands for every character takes them all on its ground, wherever in its
        // area: the chosen ones of another ground stay
        b.shapes_mut()[0].every = true;
        b.mark_row(1);
        b.mark_shapes();
        assert_eq!(marks(&b, 1), [3, 3, 0, 0, 3, 3, 3, 3]);
        // the list gone, the marks go from the rows that are written again, and the colour of
        // an underline stays
        b.set_underline(Rect::new(1, 1, 1, 1), chosen);
        b.shapes_mut().clear();
        b.mark_row(1);
        b.mark_shapes();
        assert_eq!((marks(&b, 1), b.underline(1, 1)), (vec![0; 8], chosen));
    }

    #[test]
    fn an_underlines_colour_stays_under_text_and_goes_with_a_fill() {
        let mut b = CellBuffer::new(6, 2);
        let red = Color::rgb(255, 0, 0);
        b.set_underline(Rect::new(1, 0, 3, 1), red);
        b.write_text(0, 0, "ab中", fg(7));
        let line =
            |b: &CellBuffer| -> Vec<bool> { (0..6).map(|x| b.underline(x, 0) == red).collect() };
        assert_eq!(line(&b), [false, true, true, true, false, false]);
        // a cell read there is written elsewhere without it, nor does it find what was there
        b.set_underline(Rect::new(0, 1, 6, 1), Color::rgb(0, 0, 255));
        let (read, taken) = (at(&b, 1, 0), *b.get_mut(1, 0).unwrap());
        *b.get_mut(5, 1).unwrap() = read;
        b.fill_rect(Rect::new(0, 1, 5, 1), taken);
        for x in [0, 5] {
            assert_eq!((at(&b, x, 1).ch(), b.underline(x, 1)), ('b', Color::DEFAULT));
        }
        b.fill_rect(Rect::new(2, 0, 1, 1), cell('x', 7));
        assert_eq!(line(&b), [false, true, false, true, false, false]);
        b.set_underline(Rect::new(0, 0, 2, 1), Color::DEFAULT);
        assert_eq!(line(&b), [false, false, false, true, false, false]);
        assert_eq!((b.underline(-1, 0), b.underline(0, 2)), (Color::DEFAULT, Color::DEFAULT));
        b.clear();
        assert_eq!(line(&b), [false; 6]);
    }

    /// The colours go wherever the cells go: a second buffer has them as the text's colour.
    #[test]
    fn an_underlines_colour_goes_where_its_cell_goes() {
        let mut rng = 5u64;
        let mut below = |n: i32| {
            rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (rng >> 33) as i32 % n
        };
        for _ in 0..2_000 {
            let (w, h) = (1 + below(12), 1 + below(6));
            let mut lined = [CellBuffer::new(w, h), CellBuffer::new(1 + below(12), 1 + below(6))];
            let mut plain = lined.each_ref().map(|b| CellBuffer::new(b.width(), b.height()));
            for step in 0..30 {
                let n = below(2) as usize;
                let rect = Rect::new(below(14) - 2, below(8) - 2, below(14), below(8));
                match below(10) {
                    0 => {
                        let color = fg(1 + below(3) as u8).fg;
                        lined[n].set_underline(rect, color);
                        plain[n].fill_rect(rect, Cell::new(' ', color, Color::DEFAULT));
                    }
                    1 => {
                        lined[n].fill_rect(rect, cell('x', 9));
                        plain[n].fill_rect(rect, Cell::EMPTY);
                    }
                    2 => _ = lined[n].write_text(rect.x, rect.y, "a中文b", fg(4)),
                    3 => {
                        let [a, b] = &mut lined;
                        let (to, from) = if n == 0 { (a, b) } else { (b, a) };
                        to.blit_from(from, rect);
                        let [a, b] = &mut plain;
                        let (to, from) = if n == 0 { (a, b) } else { (b, a) };
                        to.blit_from(from, rect);
                    }
                    4 => {
                        let delta = below(7) - 3;
                        lined[n].move_rows(rect, delta);
                        plain[n].move_rows(rect, delta);
                    }
                    5 => {
                        let (w, h, preserve) = (1 + below(12), 1 + below(6), below(4) > 0);
                        lined[n].resize(w, h, preserve);
                        plain[n].resize(w, h, preserve);
                    }
                    6 if below(4) == 0 => {
                        lined[n].clear();
                        plain[n].clear();
                    }
                    7 => {
                        let (w, h) = (lined[1 - n].width(), lined[1 - n].height());
                        let y = below(h) as usize;
                        for buffers in [&mut lined, &mut plain] {
                            let [a, b] = buffers;
                            let (to, from) = if n == 0 { (a, b) } else { (b, a) };
                            to.resize(w, h, true);
                            to.copy_row(from, y);
                        }
                    }
                    8 if below(4) == 0 => {
                        for (y, &written) in lined[n].row_dirty().iter().enumerate() {
                            if written {
                                plain[n].fill_rect(Rect::new(0, y as i32, 99, 1), Cell::EMPTY);
                            }
                        }
                        lined[n].blank_written();
                    }
                    _ => {
                        let read = lined[1 - n].get(rect.w, rect.h).unwrap_or(cell('y', 3));
                        if let Some(at) = lined[n].get_mut(rect.x, rect.y) {
                            *at = read;
                            *plain[n].get_mut(rect.x, rect.y).unwrap() = Cell::EMPTY;
                        }
                    }
                }
                for (b, plain) in lined.iter().zip(&plain) {
                    for y in 0..b.height() {
                        for x in 0..b.width() {
                            assert_eq!(
                                b.underline(x, y),
                                at(plain, x, y).fg,
                                "{x},{y} after {step}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_rect_reaching_past_the_largest_number_reaches_to_the_end() {
        let far = Rect::new(1, 1, i32::MAX, i32::MAX);
        let mut b = CellBuffer::new(3, 3);
        b.fill_rect(far, cell('#', 1));
        assert_eq!(rows(&b), "   | ##| ##");

        let mut over = CellBuffer::new(3, 3);
        over.blit_from(&b, far);
        assert_eq!(rows(&over), "   | ##| ##");

        over.move_rows(far, 1);
        assert_eq!(rows(&over), "   | ##| ##");
        over.fill_rect(Rect::new(0, 2, 3, 1), cell('x', 1));
        over.move_rows(far, 1);
        assert_eq!(rows(&over), "   | xx|xxx");

        over.set_clip(far);
        assert_eq!(over.write_text(1, 1, "ab", fg(1)), 2);
        over.reset_clip();
        assert_eq!(over.write_text_clipped(far, 1, 2, "cd", fg(1)), 2);
        assert_eq!(rows(&over), "   | ab|xcd");
    }

    #[test]
    fn nothing_is_left_behind_under_a_tab_or_a_pad() {
        let mut b = CellBuffer::new(4, 1);
        b.write_text(0, 0, "\u{1D4E3}\u{1D4E3}", fg(1));
        b.write_text(0, 0, "\r\r", fg(1));
        let mut fresh = CellBuffer::new(4, 1);
        fresh.write_text(0, 0, "  ", fg(1));
        assert!(b.cells() == fresh.cells());
    }

    #[test]
    fn tabs_become_blanks_up_to_the_next_stop() {
        let mut b = CellBuffer::new(20, 3);
        b.write_text(0, 0, "a\tb", TextStyle::default());
        assert_eq!(&rows(&b)[..9], "a       b");
    }

    #[test]
    fn control_characters_never_reach_a_cell() {
        let mut b = CellBuffer::new(20, 3);
        b.write_text(0, 0, "a\r b", TextStyle::default());
        assert!(b.cells().iter().all(|c| c.ch() >= ' '));
        assert_eq!(&rows(&b)[..4], "a  b");
    }

    #[test]
    fn a_tab_stops_at_the_clip_edge() {
        let mut b = CellBuffer::new(20, 3);
        b.write_text_clipped(Rect::new(0, 0, 6, 3), 4, 0, "a\tb", fg(5));
        assert_eq!((at(&b, 4, 0).fg, at(&b, 5, 0).fg), (Color::palette(5), Color::palette(5)));
        assert_eq!(at(&b, 6, 0), Cell::EMPTY);
    }

    #[test]
    fn a_tab_or_control_left_of_column_0_paints_nothing_there() {
        // text, the column it starts at, the columns it paints
        let cases: [(&str, i32, &[usize]); 6] = [
            ("\t", -3, &[]),
            ("\r\t", -2, &[]),
            ("\r\r\r", -1, &[0, 1]),
            ("\u{7F}\n\r", -2, &[0]),
            ("\ta", -3, &[0]),
            ("\t\t", -3, &[0, 1, 2, 3]),
        ];
        // a caller clip that starts left of the buffer, on the first row and on a later one
        for y in [0, 1] {
            for (text, x, columns) in cases {
                let mut b = CellBuffer::new(4, 2);
                let clip = Rect::new(-5, 0, 20, 2);
                let written = b.write_text_clipped(clip, x, y, text, fg(5));
                let painted: Vec<usize> = (0..8).filter(|&i| b.cells()[i] != Cell::EMPTY).collect();
                let want: Vec<usize> = columns.iter().map(|c| y as usize * 4 + c).collect();
                assert_eq!(painted, want, "{text:?} row {y}");
                assert_eq!(written as usize, want.len(), "{text:?} row {y}");
            }
        }
    }

    #[test]
    fn a_tab_left_of_column_0_stops_at_a_column_divisible_by_8() {
        for (text, x, column) in [
            ("\tZ", -1, Some(0)),
            ("\tZ", -3, Some(0)),
            ("\tZ", -7, Some(0)),
            // the stop is column -8, where nothing shows
            ("\tZ", -9, None),
            ("\t\tZ", -9, Some(0)),
        ] {
            let mut b = CellBuffer::new(10, 1);
            b.write_text(x, 0, text, TextStyle::default());
            let at = b.cells().iter().position(|c| c.ch() == 'Z');
            assert_eq!(at, column, "{text:?} at {x}");
        }
    }

    #[test]
    fn a_wide_character_skipped_at_the_largest_column_does_not_overflow() {
        let mut b = CellBuffer::new(4, 1);
        let clip = Rect::new(i32::MAX, 0, 1, 1);
        assert_eq!(b.write_text_clipped(clip, i32::MAX - 1, 0, "\u{4F60}a", fg(5)), 0);
        assert!(b.cells().iter().all(|&c| c == Cell::EMPTY));
    }

    #[test]
    fn text_at_the_largest_column_paints_nothing() {
        let mut b = CellBuffer::new(4, 1);
        for text in ["ab", "\u{4F60}", "\r\ra", "\ta"] {
            assert_eq!(b.write_text(i32::MAX, 0, text, fg(5)), 0, "{text:?}");
        }
        assert!(b.cells().iter().all(|&c| c == Cell::EMPTY));
    }

    #[test]
    fn a_run_of_cells_is_what_a_text_write_per_column_is() {
        let mut rng = 7u64;
        let mut below = |n: i32| {
            rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (rng >> 33) as i32 % n
        };
        let chars = ['a', ' ', '\u{2588}'];
        for _ in 0..20_000 {
            let (width, height) = (1 + below(8), 1 + below(3));
            let texts: Vec<(i32, i32, &str)> = (0..below(8))
                .map(|_| {
                    let text = ["\u{4F60}\u{4F60}\u{4F60}", "x\u{4F60}", "ab"][below(3) as usize];
                    (below(10) - 2, below(3), text)
                })
                .collect();
            let narrowed = (below(3) == 0)
                .then(|| Rect::new(below(10) - 2, below(4) - 1, below(10), below(4)));
            let made = || {
                let mut b = CellBuffer::new(width, height);
                for &(x, y, text) in &texts {
                    b.write_text(x, y, text, fg(1));
                }
                if let Some(clip) = narrowed {
                    b.set_clip(clip);
                }
                b.clear_dirty();
                b
            };
            let (mut run, mut one) = (made(), made());
            let clip = Rect::new(below(10) - 2, below(4) - 1, below(12), below(4));
            let (y, from) = (below(5) - 1, below(12) - 3);
            let to = from + 1 + below(10);
            let cell = |x: i32| (chars[x.rem_euclid(3) as usize], fg(2 + (x & 1) as u8));
            run.write_cells(clip, y, from, to, cell);
            for x in from..to {
                let (c, style) = cell(x);
                one.write_text_clipped(clip, x, y, c.encode_utf8(&mut [0; 4]), style);
            }
            assert_eq!(run.cells(), one.cells(), "{clip:?} {y} {from}..{to}");
            assert_eq!(run.row_dirty(), one.row_dirty(), "{clip:?} {y} {from}..{to}");
        }
    }

    #[test]
    fn a_run_of_ascii_is_what_its_letters_one_by_one_are() {
        let mut rng = 11u64;
        let mut below = |n: i32| {
            rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (rng >> 33) as i32 % n
        };
        for _ in 0..20_000 {
            let width = 1 + below(12);
            let wide = "\u{4F60}\u{4F60}\u{4F60}\u{4F60}";
            let old = ["", wide, "x\u{4F60}\u{4F60}"][below(3) as usize];
            let made = || {
                let mut b = CellBuffer::new(width, 1);
                b.write_text(0, 0, old, fg(1));
                b
            };
            let text: String = (0..below(14)).map(|i| char::from(b'a' + i as u8)).collect();
            let clip = Rect::new(below(14) - 3, 0, below(16), 1);
            let x = match below(5) {
                0 => i32::MIN,
                1 => i32::MAX - 2,
                _ => below(24) - 12,
            };
            let (mut run, mut one) = (made(), made());
            let written = run.write_text_clipped(clip, x, 0, &text, fg(2));
            let mut wanted = 0;
            for (i, c) in text.chars().enumerate() {
                let x = x.saturating_add(i as i32);
                wanted += one.write_text_clipped(clip, x, 0, c.encode_utf8(&mut [0; 4]), fg(2));
            }
            assert_eq!(run.cells(), one.cells(), "{clip:?} {x} {text:?}");
            assert_eq!(written, wanted, "{clip:?} {x} {text:?}");
        }
    }

    #[test]
    fn a_wide_character_takes_a_cell_and_a_pad() {
        let mut b = CellBuffer::new(10, 3);
        b.write_text(0, 0, "你a", fg(7));
        assert_eq!(at(&b, 0, 0).ch(), '你');
        assert!(!at(&b, 0, 0).is_pad() && at(&b, 1, 0).is_pad());
        assert_eq!(at(&b, 2, 0).ch(), 'a');
    }

    #[test]
    fn narrow_characters_past_the_first_plane_take_one_column() {
        let mut b = CellBuffer::new(12, 1);
        assert_eq!(b.write_text(0, 0, "𝓣𝓮𝓪𝓶|x", fg(7)), 6);
        assert!(!at(&b, 1, 0).is_pad());
        assert_eq!(at(&b, 4, 0).ch(), '|');
    }

    #[test]
    fn what_is_written_takes_what_was_measured() {
        for text in ["a🙌🏾|", "a❤\u{FE0F}|", "a👨\u{200D}👩\u{200D}👧|"] {
            let mut b = CellBuffer::new(20, 1);
            let written = b.write_text(0, 0, text, fg(7));
            assert_eq!(written, width::of_text(text), "{text:?}");
            assert_eq!(at(&b, written - 1, 0).ch(), '|', "{text:?}");
        }
    }

    #[test]
    fn a_window_edge_on_half_a_wide_character_leaves_no_half_behind() {
        let mut below = CellBuffer::new(10, 1);
        below.write_text(0, 0, "aイウム|", fg(7));
        let mut window = CellBuffer::new(10, 1);
        window.fill_rect(Rect::new(4, 0, 2, 1), cell('#', 1));
        below.blit_from(&window, Rect::new(4, 0, 2, 1));
        assert_eq!((at(&below, 3, 0).ch(), at(&below, 4, 0).ch()), (' ', '#'));
        assert_eq!((at(&below, 5, 0).ch(), at(&below, 6, 0).ch()), ('#', ' '));
        assert!(!at(&below, 6, 0).is_pad());
        assert_eq!(at(&below, 7, 0).ch(), '|');
    }

    /// The characters of several code points, one for each way they are written.
    const WHOLE: [(&str, i32); 9] = [
        ("❤\u{FE0F}", 2),
        ("🏳\u{FE0F}\u{200D}🌈", 2),
        ("👍🏽", 2),
        ("☝🏽", 2),
        ("1\u{FE0F}\u{20E3}", 2),
        ("👨\u{200D}👩\u{200D}👧", 2),
        ("🇩🇪", 2),
        ("e\u{301}", 1),
        ("\u{5E9}\u{5B8}\u{5C1}", 1),
    ];

    #[test]
    fn a_character_of_several_code_points_is_one_cell_and_reads_back_whole() {
        for (text, columns) in WHOLE {
            let mut b = CellBuffer::new(8, 1);
            let written = b.write_text(1, 0, &format!("{text}x"), TextStyle::default());
            assert_eq!(written, columns + 1, "{text:?}");
            assert_eq!(width::of_text(text), columns, "{text:?}");
            let cell = at(&b, 1, 0);
            assert_eq!(cell.cluster(), Some(text), "{text:?}");
            assert_eq!(cell.ch(), text.chars().next().unwrap(), "{text:?}");
            assert_eq!(cell.width(), columns, "{text:?}");
            assert_eq!(at(&b, 2, 0).is_pad(), columns == 2, "{text:?}");
            assert_eq!(at(&b, 1 + columns, 0).ch(), 'x', "{text:?}");
        }
    }

    #[test]
    fn cells_with_the_same_text_are_equal_and_with_other_marks_are_not() {
        let mut b = CellBuffer::new(6, 1);
        b.write_text(0, 0, "e\u{301}e\u{300}e\u{301}e", TextStyle::default());
        assert_eq!(at(&b, 0, 0), at(&b, 2, 0));
        assert_ne!(at(&b, 0, 0), at(&b, 1, 0));
        assert_ne!(at(&b, 0, 0), at(&b, 3, 0));
    }

    #[test]
    fn a_whole_character_is_written_whole_or_not_at_all_and_no_half_is_left() {
        let family = "👨\u{200D}👩\u{200D}👧";
        let mut b = CellBuffer::new(4, 1);
        // one column left: nothing of it
        assert_eq!(b.write_text(3, 0, family, TextStyle::default()), 0);
        assert_eq!(rows(&b), "    ");
        // its first column left of the screen: nothing, and the column it would have had stays
        b.write_text(-1, 0, &format!("{family}ab"), TextStyle::default());
        assert_eq!(rows(&b), " ab ");
        // written over one half, the other goes
        for over in [0, 1] {
            let mut b = CellBuffer::new(4, 1);
            b.write_text(0, 0, family, TextStyle::default());
            b.write_text(over, 0, "x", TextStyle::default());
            assert!(b.cells().iter().all(|c| c.cluster().is_none() && !c.is_pad()), "{over}");
            assert_eq!(at(&b, over, 0).ch(), 'x');
        }
    }

    #[test]
    fn a_stack_of_marks_too_long_to_keep_leaves_its_letter() {
        let stack = format!("a{}", "\u{301}".repeat(40));
        let mut b = CellBuffer::new(4, 1);
        assert_eq!(b.write_text(0, 0, &format!("{stack}b"), TextStyle::default()), 2);
        assert_eq!(rows(&b), "ab  ");
        assert_eq!(at(&b, 0, 0).cluster(), None);
    }
}
