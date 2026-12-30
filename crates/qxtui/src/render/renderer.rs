//! From the buffer the widgets painted to the bytes that bring the terminal up to it: the
//! rows written since the last frame are compared with that frame, the changed runs are
//! merged into rects, and each is written with as few bytes as we can manage, one write per
//! frame. No terminal is needed for any of it.

use super::buffer::is_wide;
use super::damage::{DamageRect, coalesce};
use super::lines::{self, Links, More};
use super::pool;
use super::shared::Moved;
use super::writer::{self, BLOCK, Block, Sink};
use super::{Caret, CaretShape, Cell, CellBuffer, Style, image, scan, width};
use crate::{Color, Rect};
use std::ops::Range;
use std::sync::{Mutex, PoisonError};

#[cfg(test)]
mod tests;

/// More changed runs than this: the whole screen is one rect (merging is quadratic).
const MAX_DIRTY_RUNS: usize = 256;
/// The fewest trailing blanks worth an erase (`ESC[K`) instead of writing them.
const MIN_ERASE: i32 = 4;
/// Moving the cursor forward costs about 5 bytes: only runs of unchanged palette cells this
/// long are jumped (a truecolor cell costs about 35 to send again: even one is worth it).
const MIN_SKIP: i32 = 4;
/// Rects at least this large are serialized in bands on several cores.
pub(super) const PARALLEL_CELLS: usize = 20_000;
const MAX_BANDS: usize = 64;
/// What the bands wrote is joined on several cores from this many bytes on.
const PARALLEL_BYTES: usize = 512 * 1024;

const BOLD: Style = Style::BOLD;
const UNDERLINES: Style =
    Style::UNDERLINE.with(Style::DOUBLE_UNDERLINE).with(Style::CURLY_UNDERLINE);
/// What is seen of a blank's text colour.
const LINES: Style = UNDERLINES.with(Style::STRIKE);
/// What a blank cannot show (weight, slant, dimness, blinking): a blank keeps the pen's, so
/// runs of spaces don't toggle them. Lines through or under a blank do show (see [`look`]).
const KEEP_ON_BLANK: Style = BOLD.with(Style::ITALIC).with(Style::FAINT).with(Style::BLINK);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderResult {
    pub bytes_written: usize,
    /// Cells that differ from the last frame.
    pub dirty_cells: usize,
    pub damage_rects: usize,
    pub full_repaint: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    Nothing,
    /// `held` is `prev`.
    Now,
    /// One frame has been rendered since; `resync` and `clear` are what it was owed.
    Before {
        resync: bool,
        clear: bool,
        /// What the pen was left with before it.
        ground: Option<Color>,
    },
}

/// Turns frames into bytes, remembering what the terminal shows.
///
/// The bytes of a frame are appended to the caller's buffer; a frame that changes nothing
/// appends nothing.
pub struct Renderer {
    /// What the terminal shows, row by row.
    prev: Vec<Cell>,
    /// What was kept beside them, as long as it is needed (see [`lines::Lines`]).
    prev_lines: Vec<More>,
    width: i32,
    height: i32,
    damage: Vec<DamageRect>,
    /// The terminal's content is unknown: the next frame sends everything.
    resync: bool,
    /// With the next resync, erase the screen first: what lies outside the grid we know of
    /// (a terminal still at another size) is wiped too.
    clear_pending: bool,
    /// `prev` changed outside a render: rows the back buffer believes clean can differ from
    /// it, so the next diff compares every row.
    scan_all: bool,
    scroll: Option<(Rect, i32)>,
    sent_caret: Option<Caret>,
    caret_shown: bool,
    /// The background the terminal's pen was left with; `None` when that isn't known.
    ground: Option<Color>,
    bands: Bands,
    block: Box<Block>,
    /// What [`Renderer::hold`] kept.
    held: Vec<Cell>,
    held_lines: Vec<More>,
    holds: Held,

    /// The terminal's cursor for the next frame, in screen cells; `None` hides it.
    pub caret: Option<Caret>,
    /// Frames are wrapped in synchronized output.
    pub synchronized_output: bool,
    /// Runs of identical cells as one glyph and REP (`ESC[nb`). Only for terminals known to
    /// have it.
    pub use_rep: bool,
    /// Scroll with DECSTBM and SU/SD where [`Renderer::scroll_hint`] says so, so only the
    /// rows that came into view are sent. Off by default: not every terminal does it well.
    pub hardware_scroll: bool,
    /// The terminal erases in the pen's background colour: trailing blanks in a colour of
    /// their own can be erased too, not only those in the default background.
    pub erase_with_background: bool,
    /// A resync may erase the whole screen first. An inline terminal shares the screen with
    /// the shell, so it turns this off and every cell is sent.
    pub clear_screen: bool,
    /// Rows are addressed relative to the cursor, for an inline band on the normal screen:
    /// every frame starts with the cursor on the buffer's row 0 and leaves it there, so a
    /// terminal that re-wraps on a resize carries the cursor along with the band.
    pub relative_rows: bool,
    /// The most bands a large frame is split into; the machine's cores.
    pub threads: usize,
}

impl Renderer {
    /// # Panics
    /// When a side isn't positive.
    pub fn new(width: i32, height: i32) -> Self {
        assert!(width > 0 && height > 0, "a renderer of {width}x{height}");
        Self {
            prev: vec![Cell::EMPTY; width as usize * height as usize],
            prev_lines: Vec::new(),
            width,
            height,
            damage: Vec::with_capacity(64),
            resync: false,
            clear_pending: false,
            scan_all: false,
            scroll: None,
            sent_caret: None,
            caret_shown: false,
            ground: Some(Color::DEFAULT),
            bands: Bands::default(),
            block: Box::new([0; BLOCK]),
            held: Vec::new(),
            held_lines: Vec::new(),
            holds: Held::Nothing,
            caret: None,
            synchronized_output: true,
            use_rep: false,
            hardware_scroll: false,
            erase_with_background: false,
            clear_screen: true,
            relative_rows: false,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// The terminal changed size: the next frame clears it and sends everything.
    ///
    /// # Panics
    /// When a side isn't positive.
    pub fn resize(&mut self, width: i32, height: i32) {
        assert!(width > 0 && height > 0, "a renderer of {width}x{height}");
        (self.width, self.height) = (width, height);
        // what it holds is not looked at before the next frame has replaced it
        self.prev.resize(width as usize * height as usize, Cell::EMPTY);
        self.holds = Held::Nothing;
        self.request_clear();
    }

    /// The next frame clears the screen and sends all of it: the terminal's content and its
    /// idea of the size are suspect.
    pub fn request_clear(&mut self) {
        self.resync();
        self.clear_pending = true;
    }

    /// The terminal's content is unknown: the next frame sends the whole screen, blanks too.
    pub fn resync(&mut self) {
        self.resync = true;
        self.ground = None;
        self.forget_caret();
    }

    /// A resync was asked for and not yet rendered.
    pub fn resync_pending(&self) -> bool {
        self.resync
    }

    /// The next frame erases the screen first.
    pub fn clear_pending(&self) -> bool {
        self.resync && self.clear_pending
    }

    /// Makes room for [`Renderer::hold`] ahead of it: whether a frame has to be held is up to
    /// the writer's timing, so left to the first hold it would allocate in whichever frame
    /// that turned out to be.
    pub(crate) fn make_room_to_hold(&mut self) {
        self.held.reserve(self.prev.len().saturating_sub(self.held.len()));
        self.held_lines.reserve(self.prev_lines.len().saturating_sub(self.held_lines.len()));
    }

    /// Keeps what the terminal shows now, so that the next frame can be taken back with
    /// [`Renderer::undo`]. It copies the screen: for when that frame may have to wait.
    pub fn hold(&mut self) {
        // still so after an undo: nothing has been rendered since
        if self.holds != Held::Now {
            self.held.clone_from(&self.prev);
            self.held_lines.clone_from(&self.prev_lines);
        }
        self.holds = Held::Now;
    }

    /// Whether the last frame can be taken back.
    pub fn can_undo(&self) -> bool {
        matches!(self.holds, Held::Before { .. })
    }

    /// The frame rendered since [`Renderer::hold`] never reached the terminal: the next one
    /// is compared with what was there before it, and repaints all if that one was to.
    pub fn undo(&mut self) {
        let Held::Before { resync, clear, ground } = self.holds else { return };
        self.holds = Held::Now;
        self.ground = ground;
        self.prev.clone_from(&self.held);
        self.prev_lines.clone_from(&self.held_lines);
        self.forget_caret();
        self.scan_all = true;
        self.resync |= resync;
        self.clear_pending |= clear;
    }

    /// Takes `content` as what the terminal shows. After frames were dropped, the terminal
    /// is at the last one it was sent, not the last one rendered: comparing against that
    /// repairs it with a small frame, where a full repaint would flood a struggling terminal.
    /// Content of another size is ignored.
    pub fn adopt_prev(&mut self, content: &CellBuffer) {
        // the withdrawn frame may have moved it, and changed the pen
        self.forget_caret();
        self.ground = None;
        if (content.width(), content.height()) != (self.width, self.height) {
            return;
        }
        self.prev.copy_from_slice(content.cells());
        self.prev_lines.clone_from(&content.lines.more);
        self.holds = Held::Nothing;
        self.resync = false;
        self.scan_all = true;
    }

    /// Takes the size and content of `back`, which kept its content through a resize: only
    /// what widgets paint from now on is sent.
    pub fn resize_to_content(&mut self, back: &CellBuffer) {
        self.holds = Held::Nothing;
        (self.width, self.height) = (back.width(), back.height());
        self.prev.clear();
        self.prev.extend_from_slice(back.cells());
        self.prev_lines.clone_from(&back.lines.more);
        self.scan_all = true;
    }

    /// A widget's word that `rect` holds the last frame's content moved by `delta` rows
    /// (positive: up). With [`Renderer::hardware_scroll`] the terminal scrolls it itself.
    /// Ignored when no row stays.
    pub fn scroll_hint(&mut self, rect: Rect, delta: i32) {
        if delta == 0 || i64::from(delta.unsigned_abs()) >= i64::from(rect.h) {
            return;
        }
        self.scroll = Some((rect, delta));
        self.scan_all = true;
    }

    /// Whether `rect` is made of whole rows of the screen, as only those can move.
    fn whole_rows(&self, rect: Rect) -> bool {
        let across = rect.x == 0 && rect.right() == self.width;
        across && rect.y >= 0 && rect.bottom() <= self.height
    }

    /// The rows that moved by the word of a widget: for who shows the next frame without
    /// [`Renderer::render`].
    pub fn take_moved(&mut self) -> Option<Moved> {
        let (rect, up) = self.scroll.take()?;
        self.whole_rows(rect).then_some(Moved { first: rect.y, rows: rect.h, up })
    }

    /// Somebody else changed what the terminal shows, its caret too: the next frame sends all.
    pub fn forget(&mut self) {
        self.resync = true;
        (self.sent_caret, self.caret_shown) = (None, true);
    }

    /// The caret the terminal was last sent, as far as the renderer knows.
    pub fn sent_caret(&self) -> Option<Caret> {
        self.sent_caret
    }

    /// What the terminal shows of the caret is unknown: the next frame sends it again,
    /// hidden first.
    fn forget_caret(&mut self) {
        if self.sent_caret.is_none() && !self.caret_shown {
            return;
        }
        self.sent_caret = None;
        self.caret_shown = true;
    }

    /// Appends the bytes of one frame to `out`, and remembers `back` as what the terminal
    /// shows. `force_full` sends the whole screen whatever changed.
    ///
    /// # Panics
    /// When `back` isn't the renderer's size.
    pub fn render(
        &mut self,
        back: &mut CellBuffer,
        out: &mut Vec<u8>,
        force_full: bool,
    ) -> RenderResult {
        assert!(
            (back.width(), back.height()) == (self.width, self.height),
            "a back buffer of {}x{} for a renderer of {}x{}: resize first",
            back.width(),
            back.height(),
            self.width,
            self.height
        );
        self.holds = match self.holds {
            Held::Now => Held::Before {
                resync: self.resync,
                clear: self.clear_pending(),
                ground: self.ground,
            },
            _ => Held::Nothing,
        };

        // the scroll comes before the diff: with prev shifted, only new rows differ
        let mut scrolled = None;
        if let Some((r, delta)) = self.scroll.take() {
            // SU/SD move whole rows: a narrower rect shares them with its neighbours, which
            // would move on the terminal while prev says they stayed
            if self.hardware_scroll && !force_full && !self.resync && self.whole_rows(r) {
                self.shift_prev(r, delta);
                scrolled = Some((r, delta));
            }
        }

        let unknown = force_full || self.resync;
        let scanned_all = self.scan_all || unknown;
        self.scan_all = false;
        self.damage.clear();
        self.compare_lines(back, scanned_all);
        let (width, height) = (self.width, self.height);
        let split = if self.relative_rows { 1 } else { self.threads };
        let Changes { cells: dirty_cells, too_many: mut full_repaint, passed_over } = if unknown {
            Changes { cells: back.cells().len(), too_many: true, passed_over: false }
        } else {
            self.diff(back, scanned_all, split)
        };
        // too many scattered changes for rects of their own: the screen is one rect, but
        // unchanged cells inside are jumped over (a moving scene changes every row, yet much
        // of it stays the same between frames)
        let mut skip_unchanged = full_repaint && !unknown;
        if unknown {
            self.resync = false;
            full_repaint = true;
            scrolled = None;
        }

        let mut sink = Sink::new(out, &mut self.block);
        let out = &mut sink;
        let start = out.len();
        if self.synchronized_output {
            out.text(b"\x1b[?2026h");
        }
        let frame_start = out.len();
        // the caret stands where the last frame left it: without synchronized output it is
        // hidden while the frame draws, or it is seen jumping along the rows
        if self.caret_shown && !self.relative_rows && !self.synchronized_output {
            out.text(b"\x1b[?25l");
        }
        let draw_start = out.len();

        let mut erased = false;
        if unknown && self.clear_pending {
            if self.clear_screen {
                // default colours first: terminals erase in the current background. The
                // screen is then known to be blank, so only what isn't needs sending
                out.text(b"\x1b[0m\x1b[2J");
                self.ground = Some(Color::DEFAULT);
                erased = true;
                skip_unchanged = true;
            }
            self.clear_pending = false;
        }

        if let Some((r, delta)) = scrolled {
            // most terminals fill the rows that come into view with the pen's background, where
            // prev has them blank
            if self.ground != Some(Color::DEFAULT) {
                out.text(b"\x1b[49m");
                self.ground = Some(Color::DEFAULT);
            }
            out.text(b"\x1b[");
            writer::int(out, r.y + 1);
            out.push(b';');
            writer::int(out, r.bottom());
            out.push(b'r');
            writer::csi(out, delta.abs(), if delta > 0 { b'S' } else { b'T' });
            out.text(b"\x1b[r");
        }

        // one pen for the whole frame: colours and the cursor carry over between rects
        let mut pen = Pen { ground: self.ground, ..Pen::default() };
        let body_start = out.len();
        if self.relative_rows {
            pen.y = Some(0);
        }
        // rows never written equal prev: with unchanged cells skipped anyway, scanning them is
        // pure cost, as long as prev is trusted
        let only_written = full_repaint && skip_unchanged && !scanned_all;
        let frame = Frame {
            cells: back.cells(),
            lines: &back.lines.more,
            lined_rows: &back.lines.rows,
            links: &back.lines.links,
            width,
            relative_rows: self.relative_rows,
            use_rep: self.use_rep,
            erase_with_background: self.erase_with_background,
            skip_unchanged,
            erased,
            rows: only_written.then(|| back.row_dirty()),
        };
        // half of it is remembered if this panics
        self.resync = true;
        if full_repaint {
            // a bare ESC[H marks a full repaint; an inline band is already on its row 0
            out.bytes(if self.relative_rows { b"\r" } else { b"\x1b[H" });
            pen.x = Some(0);
            pen.y = Some(0);
            let all = DamageRect::new(0, 0, width, height);
            frame.serialize(out, &mut pen, all, &mut self.prev, split, &mut self.bands);
        } else {
            for &rect in &self.damage {
                frame.serialize(out, &mut pen, rect, &mut self.prev, split, &mut self.bands);
            }
        }
        self.resync = false;

        let caret = if self.relative_rows { None } else { self.caret };
        if self.relative_rows {
            // the cursor parks on the band's first row, the saved cursor (DECSC) on its
            // last: a terminal that re-wraps carries both along, so the band can be found
            // again. Column 1 always: a cursor left far right wraps onto the next line when
            // the window narrows past it. An empty frame moved nothing
            if out.len() > body_start {
                let last = height - 1;
                move_rows(out, last - pen.y.unwrap_or(0));
                out.text(b"\r\x1b7");
                move_rows(out, -last);
                out.push(b'\r');
            }
        } else if pen.y.is_some_and(|y| y > 0) && caret.is_none() {
            // park the hidden cursor top left: left low, a terminal getting shorter would
            // push rows off the top to keep the cursor's on screen. (Spelled 1;1H: a bare
            // ESC[H marks a full repaint.)
            out.text(b"\x1b[1;1H");
        }

        // the caret last: when the frame drew anything (which moved the cursor) or the
        // caret itself changed
        let drew = out.len() != draw_start;
        let caret_sent = drew || caret != self.sent_caret;
        if caret_sent {
            if let Some(c) = caret {
                let covers = |r: &DamageRect| {
                    (r.x..r.right()).contains(&c.x) && (r.y..r.bottom()).contains(&c.y)
                };
                let written = drew && (full_repaint || self.damage.iter().any(covers));
                if written || scrolled.is_some() || caret != self.sent_caret {
                    frame.ink_under(out, &mut pen, c);
                }
                out.text(b"\x1b[");
                writer::int(out, c.y.wrapping_add(1));
                out.push(b';');
                writer::int(out, c.x.wrapping_add(1));
                out.push(b'H');
                if self.sent_caret.is_none_or(|was| was.decscusr() != c.decscusr()) {
                    out.text(b"\x1b[");
                    writer::int(out, c.decscusr());
                    out.text(b" q");
                }
                out.text(b"\x1b[?25h");
                self.caret_shown = true;
            } else if self.caret_shown {
                out.text(b"\x1b[?25l");
                self.caret_shown = false;
            }
            self.sent_caret = caret;
        }
        self.ground = pen.ground;

        // a frame that changed nothing is not sent at all: an empty synchronized pair per
        // tick is bytes, a wake-up and a parse in the terminal for nothing
        if out.len() == frame_start || !caret_sent {
            out.cut(start);
        } else if self.synchronized_output {
            out.text(b"\x1b[?2026l");
        }

        let bytes_written = out.len() - start;
        out.flush();

        let damage_rects = if full_repaint { 1 } else { self.damage.len() };
        // what was sent was remembered as it was written
        if passed_over && !full_repaint {
            let w = width as usize;
            let rows = back.cells().chunks_exact(w).zip(self.prev.chunks_exact_mut(w));
            for ((new, old), &dirty) in rows.zip(back.row_dirty()) {
                if dirty || scanned_all {
                    copy_changed(new, old);
                }
            }
        }
        self.remember_lines(back, scanned_all);
        back.clear_dirty();
        debug_assert!(self.shows(back), "a write missed its row's mark");

        RenderResult { bytes_written, dirty_cells, damage_rects, full_repaint }
    }

    /// The changed runs of the rows written, merged into `self.damage`.
    fn diff(&mut self, back: &CellBuffer, scan_all: bool, split: usize) -> Changes {
        let width = self.width as usize;
        let marks = back.row_dirty();
        let next = |y| if scan_all { y } else { scan::next_marked(marks, y) };
        let compared = Compared { new: back.cells(), old: &self.prev, width };
        let damage = &mut self.damage;
        let mut changes = Changes { cells: 0, too_many: false, passed_over: false };
        let mut looked_at = 0;
        let mut y = next(0);
        while y < marks.len() && !changes.too_many {
            // most frames that change all over have shown it by now
            if looked_at >= PARALLEL_CELLS
                && (marks.len() - y) * width >= PARALLEL_CELLS
                && split > 1
            {
                compared.on_threads(y, &next, damage, &mut changes, split, &mut self.bands);
                break;
            }
            looked_at += width;
            changes.passed_over |= compared.row(y, |run, cells| {
                changes.cells += cells;
                damage.push(run);
                changes.too_many = damage.len() > MAX_DIRTY_RUNS;
                !changes.too_many
            });
            y = next(y + 1);
        }
        if changes.too_many {
            damage.clear();
        } else {
            coalesce(damage);
        }
        changes
    }

    /// Cells that differ in nothing but what is kept beside them are equal: here `prev` forgets
    /// that it has anything for those, which makes them differ.
    fn compare_lines(&mut self, back: &mut CellBuffer, scan_all: bool) {
        let width = self.width as usize;
        for y in 0..back.lines.rows.len() {
            if !(back.lines.rows[y] && (scan_all || back.row_dirty()[y])) {
                continue;
            }
            let row = y * width..(y + 1) * width;
            let mut lined = false;
            for (at, old) in row.clone().zip(&mut self.prev[row]) {
                let new = &back.cells()[at];
                if new.is_lined() {
                    lined = true;
                    if self.prev_lines.get(at) != back.lines.more.get(at) {
                        old.set_lined(false);
                    }
                }
            }
            back.lines.rows[y] = lined;
        }
    }

    /// Copies what a frame has sent beside its cells, as those were.
    fn remember_lines(&mut self, back: &CellBuffer, scan_all: bool) {
        let (width, more) = (self.width as usize, &back.lines.more);
        self.prev_lines.resize(more.len(), More::default());
        for (y, _) in back.lines.rows.iter().enumerate().filter(|&(_, &lined)| lined) {
            if scan_all || back.row_dirty()[y] {
                let row = y * width..(y + 1) * width;
                self.prev_lines[row.clone()].copy_from_slice(&more[row]);
            }
        }
    }

    /// Whether what is remembered is what the buffer holds.
    fn shows(&self, back: &CellBuffer) -> bool {
        let mut cells = back.cells().iter().zip(&self.prev).enumerate();
        cells.all(|(at, (new, old))| {
            // what is kept for a cell put here by hand is nobody's
            let known = back.lines.in_row(at / self.width as usize);
            let more = |all| lines::more(all, new, at);
            new == old && (!known || more(&back.lines.more) == more(&self.prev_lines))
        })
    }

    /// Does to `prev` what SU/SD do on the terminal to the rows of `r`.
    fn shift_prev(&mut self, r: Rect, delta: i32) {
        let width = self.width as usize;
        let (top, bottom) = (r.y as usize * width, r.bottom() as usize * width);
        let region = &mut self.prev[top..bottom];
        let by = delta.unsigned_abs() as usize * width;
        // the rows left behind are blank on the terminal, so they are blank here: old
        // content left there would make the diff skip cells the terminal no longer has
        let kept = region.len() - by;
        if delta > 0 {
            region.copy_within(by.., 0);
            region[kept..].fill(Cell::EMPTY);
        } else {
            region.copy_within(..kept, by);
            region[..by].fill(Cell::EMPTY);
        }
        if let Some(region) = self.prev_lines.get_mut(top..bottom) {
            if delta > 0 {
                region.copy_within(by.., 0);
            } else {
                region.copy_within(..kept, by);
            }
        }
    }
}

/// What a comparison with the last frame found.
struct Changes {
    /// How many cells differ.
    cells: usize,
    /// There are more runs of them than is worth merging.
    too_many: bool,
    /// Some cells differ, yet are shown as they are: they are in no rect.
    passed_over: bool,
}

/// A frame and the one before it.
#[derive(Clone, Copy)]
struct Compared<'a> {
    new: &'a [Cell],
    old: &'a [Cell],
    width: usize,
}

impl Compared<'_> {
    /// Gives `found` each changed run of a row, and how many cells differ in it, until it
    /// answers false. Answers whether cells were passed over, see [`Changes`].
    fn row(self, y: usize, mut found: impl FnMut(DamageRect, usize) -> bool) -> bool {
        let row = y * self.width..(y + 1) * self.width;
        let (new, old) = (&self.new[row.clone()], &self.old[row]);
        let width = new.len();
        let mut passed_over = false;
        let mut x = 0;
        while x < width {
            x += scan::equal_run(&new[x..], &old[x..]);
            if x >= width {
                break;
            }
            // two emoji that count as the same are sent from their pads; beside a pad
            // that stayed, another emoji's, the change is the lead's own
            if same(&new[x], &old[x])
                && (new[x] == old[x]
                    || new.get(x + 1).is_none_or(|next| !next.is_pad() || *next != old[x + 1]))
            {
                passed_over = true;
                x += 1;
                continue;
            }
            let run = x;
            x += 1;
            loop {
                x += scan::changed_run(&new[x..], &old[x..]);
                if x >= width || same(&new[x], &old[x]) {
                    break;
                }
                x += 1;
            }
            let cells = x - run;
            // cells beside the run that look different for it: a wide character that
            // lost its right half, and a right half that lost its character
            let lost_pad =
                run > 0 && old[run].is_pad() && !new[run].is_pad() && is_wide(&new[run - 1]);
            let from = run - usize::from(lost_pad);
            if x < width && new[x].is_pad() && is_wide(&old[x - 1]) && !is_wide(&new[x - 1]) {
                x += 1;
            }
            let rect = DamageRect::new(from as i32, y as i32, (x - from) as i32, 1);
            if !found(rect, cells) {
                break;
            }
        }
        passed_over
    }

    /// The rest of a diff, from row `from` on: the bands find their own runs, which are then
    /// taken in row order up to where one thread would have stopped.
    fn on_threads(
        self,
        from: usize,
        next: &(impl Fn(usize) -> usize + Sync),
        damage: &mut Vec<DamageRect>,
        changes: &mut Changes,
        threads: usize,
        kept: &mut Bands,
    ) {
        let height = self.new.len() / self.width;
        let bands = band_count(threads, height);
        let slots = kept.first(bands);
        pool::run(bands, &|b| {
            let mut band = slots[b].lock().unwrap_or_else(PoisonError::into_inner);
            let Band { runs, passed_over, .. } = &mut *band;
            runs.clear();
            *passed_over = false;
            // the rows this thread writes too: they are in its cache then
            let rows = band_rows(height, b, bands);
            let mut y = next(rows.start.max(from));
            while y < rows.end && runs.len() <= MAX_DIRTY_RUNS {
                *passed_over |= self.row(y, |run, cells| {
                    runs.push((run, cells as u32));
                    runs.len() <= MAX_DIRTY_RUNS
                });
                y = next(y + 1);
            }
        });
        for band in slots {
            let band = band.get_mut().unwrap_or_else(PoisonError::into_inner);
            changes.passed_over |= band.passed_over;
            for &(run, cells) in &band.runs {
                changes.cells += cells as usize;
                damage.push(run);
                if damage.len() > MAX_DIRTY_RUNS {
                    changes.too_many = true;
                    return;
                }
            }
        }
    }
}

/// Makes `old` equal to `new`, writing only near the cells that differ.
fn copy_changed(new: &[Cell], old: &mut [Cell]) {
    let mut x = 0;
    while x < new.len() {
        x += scan::equal_run(&new[x..], &old[x..]);
        let end = new.len().min(x + 4);
        old[x..end].copy_from_slice(&new[x..end]);
        x = end;
    }
}

/// Whether the terminal already shows `new` where it has `old`.
///
/// Two wide characters from the same block of 1024 past U+FFFF count as the same cell: their
/// pads differ, so the diff still sends the character, starting from the pad.
fn same(new: &Cell, old: &Cell) -> bool {
    if new.equals(old) {
        return true;
    }
    if !new.may_be_past_bmp() || !old.may_be_past_bmp() {
        return false;
    }
    let (a, b) = (new.single_char(), old.single_char());
    let block = |c: char| (u32::from(c) - 0x1_0000) >> 10;
    if a <= '\u{FFFF}' || b <= '\u{FFFF}' || block(a) != block(b) {
        return false;
    }
    let mut as_old = *new;
    as_old.set_ch(b);
    width::of(a) == 2 && width::of(b) == 2 && as_old == *old
}

/// CUD (positive) or CUU (negative) by `dy` rows; nothing for 0.
fn move_rows(out: &mut Sink<'_>, dy: i32) {
    if dy != 0 {
        writer::csi_count(out, dy.abs(), if dy > 0 { b'B' } else { b'A' });
    }
}

/// What writing a big frame on several threads keeps from one to the next.
#[derive(Default)]
struct Bands {
    out: Vec<Mutex<Band>>,
}

struct Band {
    out: Vec<u8>,
    block: Block,
    /// The changed runs of its rows, with the cells that differ in each.
    runs: Vec<(DamageRect, u32)>,
    passed_over: bool,
    /// The background its pen ended with, if it wrote anything.
    ground: Option<Color>,
}

impl Bands {
    /// What so many bands keep.
    fn first(&mut self, bands: usize) -> &mut [Mutex<Band>] {
        if self.out.len() < bands {
            self.out.resize_with(bands, || {
                Mutex::new(Band {
                    out: Vec::with_capacity(64 * 1024),
                    block: [0; BLOCK],
                    runs: Vec::with_capacity(MAX_DIRTY_RUNS + 1),
                    passed_over: false,
                    ground: None,
                })
            });
        }
        &mut self.out[..bands]
    }
}

fn band_count(threads: usize, rows: usize) -> usize {
    threads.min(rows / 8).clamp(1, MAX_BANDS)
}

fn band_rows(rows: usize, band: usize, bands: usize) -> Range<usize> {
    rows * band / bands..rows * (band + 1) / bands
}

/// Appends what the bands wrote, in their order. A moving picture is megabytes: each thread
/// copies what it wrote, which is still in its own cache.
fn join(out: &mut Vec<u8>, bands: &mut [Mutex<Band>]) {
    let mut lengths = [0; MAX_BANDS];
    for (len, band) in lengths.iter_mut().zip(&mut *bands) {
        *len = band.get_mut().unwrap_or_else(PoisonError::into_inner).out.len();
    }
    let total = lengths.iter().sum();
    out.reserve(total);
    if total < PARALLEL_BYTES {
        for band in bands {
            out.extend_from_slice(&band.get_mut().unwrap_or_else(PoisonError::into_inner).out);
        }
        return;
    }
    let mut rest = &mut out.spare_capacity_mut()[..total];
    let places = lengths.map(|len| {
        let (own, after) = std::mem::take(&mut rest).split_at_mut(len);
        rest = after;
        Mutex::new(own)
    });
    let bands = &*bands;
    pool::run(bands.len(), &|b| {
        let band = bands[b].lock().unwrap_or_else(PoisonError::into_inner);
        let mut place = places[b].lock().unwrap_or_else(PoisonError::into_inner);
        place.write_copy_of_slice(&band.out);
    });
    // SAFETY: `total` bytes past the end were reserved and split into the places, and each was
    // written whole: a copy of another length panics, and `run` passes a panic on.
    unsafe { out.set_len(out.len() + total) };
}

/// What the terminal's pen holds while a frame is written; `None` until said outright.
#[derive(Clone, Copy, Default)]
struct Pen {
    ink: Option<Ink>,
    x: Option<i32>,
    y: Option<i32>,
    /// The number of the address that is open; 0 between the rows.
    link: u32,
    /// The background after the last rect: known where `ink` isn't, after bands.
    ground: Option<Color>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ink {
    fg: Color,
    bg: Color,
    style: Style,
    underline: Color,
}

impl Ink {
    /// A terminal's pen after a reset.
    const PLAIN: Ink = Ink {
        fg: Color::DEFAULT,
        bg: Color::DEFAULT,
        style: Style::NONE,
        underline: Color::DEFAULT,
    };
}

/// What a frame is written from; shared between the bands.
#[derive(Clone, Copy)]
struct Frame<'a> {
    cells: &'a [Cell],
    /// What is kept beside them: where `lined_rows` says so.
    lines: &'a [More],
    lined_rows: &'a [bool],
    links: &'a Links,
    width: i32,
    relative_rows: bool,
    use_rep: bool,
    erase_with_background: bool,
    /// Cells that are as in the last frame are jumped over.
    skip_unchanged: bool,
    /// The terminal was just erased: it shows blanks, whatever the last frame was.
    erased: bool,
    /// The rows to look at; all of them when `None`.
    rows: Option<&'a [bool]>,
}

impl Frame<'_> {
    /// Writes a rect, split into bands of rows on several threads when it is big (a
    /// full-screen animation is megabytes a frame). Each band starts from an unknown pen, so
    /// it is right whatever the one before it left; they are joined in row order.
    fn serialize(
        self,
        out: &mut Sink<'_>,
        pen: &mut Pen,
        rect: DamageRect,
        prev: &mut [Cell],
        threads: usize,
        kept: &mut Bands,
    ) {
        let w = self.width as usize;
        let prev = &mut prev[rect.y as usize * w..rect.bottom() as usize * w];
        let cells = rect.w as usize * rect.h as usize;
        if cells < PARALLEL_CELLS || rect.h < 16 || threads < 2 {
            self.serialize_rect(out, pen, rect, prev);
            pen.ground = pen.ink.map(|ink| ink.bg).or(pen.ground);
            return;
        }
        let height = rect.h as usize;
        let bands = band_count(threads, height);
        let slots = kept.first(bands);
        let mut rest = prev;
        let prev: [_; MAX_BANDS] = std::array::from_fn(|b| {
            let rows = if b < bands { band_rows(height, b, bands).len() } else { 0 };
            let (own, below) = std::mem::take(&mut rest).split_at_mut(rows * w);
            rest = below;
            Mutex::new(own)
        });
        pool::run(bands, &|b| {
            // nothing else locks what is a band's own while it is written
            let mut prev = prev[b].lock().unwrap_or_else(PoisonError::into_inner);
            let mut slot = slots[b].lock().unwrap_or_else(PoisonError::into_inner);
            let Band { out, block, ground, .. } = &mut *slot;
            out.clear();
            let mut out = Sink::new(out, block);
            let rows = band_rows(height, b, bands);
            let part =
                DamageRect::new(rect.x, rect.y + rows.start as i32, rect.w, rows.len() as i32);
            let mut pen = Pen::default();
            self.serialize_rect(&mut out, &mut pen, part, &mut prev);
            *ground = pen.ink.map(|ink| ink.bg);
            out.flush();
        });
        let before = out.len();
        join(out.whole(), slots);
        // The terminal's pen is whatever the last band that wrote left: of that the frame needs
        // the background. Its cursor is low if any band wrote, which the frame must still know
        // to park it.
        let mut left = slots
            .iter_mut()
            .rev()
            .map(|slot| slot.get_mut().unwrap_or_else(PoisonError::into_inner).ground);
        let ground = left.find_map(|ground| ground).or(pen.ground);
        let low = out.len() > before || pen.y.is_some_and(|y| y > 0);
        *pen = Pen { y: low.then_some(rect.bottom() - 1), ground, ..Pen::default() };
    }

    /// Sends the blank under a block caret with its own colours: many terminals draw the block
    /// in the text colour of its cell, and a blank was sent with whatever the pen had, or erased.
    fn ink_under(self, out: &mut Sink<'_>, pen: &mut Pen, caret: Caret) {
        let (Ok(x), Ok(y)) = (usize::try_from(caret.x), usize::try_from(caret.y)) else { return };
        let width = self.width as usize;
        if caret.shape != CaretShape::Block || x >= width {
            return;
        }
        let Some(row) = self.cells.chunks_exact(width).nth(y) else { return };
        let alone = row[x].is_pad() && !(x > 0 && is_wide(&row[x - 1]));
        let cell = if alone { blanked(row[x]) } else { row[x] };
        if !cell.is_blank() {
            return;
        }
        writer::cup(out, caret.y + 1, caret.x + 1);
        let mut ink = None;
        let ink = set_ink(out, &mut ink, cell.fg, cell.bg, cell.style());
        pen.ground = Some(cell.bg);
        if cell.style().has(UNDERLINES) {
            change_underline(out, ink, lines::more(self.lines, &cell, y * width + x).color);
        }
        let mut link = 0;
        self.change_link(out, &mut link, lines::more(self.lines, &cell, y * width + x).link);
        out.push(b' ');
        self.change_link(out, &mut link, 0);
    }

    /// Puts the cursor at (x, y) with the shortest sequence that is certain.
    fn move_to(self, out: &mut Sink<'_>, pen: &mut Pen, x: i32, y: i32) {
        if self.relative_rows {
            move_rows(out, y - pen.y.unwrap_or(0));
            match pen.x {
                Some(at) if x > at => writer::csi_count(out, x - at, b'C'),
                Some(at) if x == at => {}
                _ => writer::csi(out, x + 1, b'G'),
            }
        } else {
            match pen.x {
                Some(at) if pen.y == Some(y) && x > at => writer::csi_count(out, x - at, b'C'),
                _ => writer::cup(out, y + 1, x + 1),
            }
        }
        (pen.x, pen.y) = (Some(x), Some(y));
    }

    /// The column behind the last cell of the row that begins at `at` and links somewhere;
    /// 0 for none.
    fn links_to(self, row: &[Cell], at: usize) -> usize {
        if !self.lined_rows.get(at / row.len()).is_some_and(|&lined| lined) {
            return 0;
        }
        let linked = |x: usize| lines::more(self.lines, &row[x], at + x).link != 0;
        (0..row.len()).rev().find(|&x| linked(x)).map_or(0, |x| x + 1)
    }

    /// Opens the address `number` (OSC 8), or with 0 closes the one that is open. Out of line:
    /// few rows have any.
    #[cold]
    #[inline(never)]
    fn change_link(self, out: &mut Sink<'_>, open: &mut u32, number: u32) {
        if number == *open {
            return;
        }
        match self.links.get(number) {
            Some(link) => {
                write_link(out, link);
                *open = number;
            }
            None if *open != 0 => {
                out.text(LINK_END);
                *open = 0;
            }
            None => {}
        }
    }

    /// Writes a rect, and copies it to `prev`, its rows of the last frame: a second pass over a
    /// big frame would fetch both from memory again, on one core.
    fn serialize_rect(
        self,
        out: &mut Sink<'_>,
        pen: &mut Pen,
        rect: DamageRect,
        prev: &mut [Cell],
    ) {
        let bw = self.width;
        let w = bw as usize;
        let skip_unchanged = self.skip_unchanged;
        for (y, prev) in (rect.y..rect.bottom()).zip(prev.chunks_exact_mut(w)) {
            if self.rows.is_some_and(|rows| !rows[y as usize]) {
                continue;
            }
            let row_start = out.len();
            let at = y as usize * w;
            let row = &self.cells[at..at + w];
            if self.erased {
                prev.fill(Cell::EMPTY);
            }
            // an image cell just past the damage takes its place from the last cell inside
            // it (see `settled`): it is part of this row's work
            let mut right = rect.right();
            if right > 0 && right < bw && row[right as usize].place().is_some() {
                right += 1;
            }
            // a run starting on the right half of a wide character starts at its left half:
            // the pad writes nothing, and printing into half of one erases it
            let mut x = rect.x;
            if x > 0 && row[x as usize].is_pad() {
                x -= 1;
            }
            let (mut content_end, mut erase_bg) = self.blank_tail(row, right);
            // a row with links goes cell by cell, and a blank that leads somewhere is content
            let linked = self.links_to(row, at);
            content_end = content_end.max((linked as i32).min(right));
            // the column right after the last image cell written in this row
            let mut place_run_end = -1;
            let prev_shown = skip_unchanged.then_some(&*prev);
            let mut line = Line { row, prev: prev_shown, y, to: right.min(content_end), right };
            // a terminal that doesn't join a cluster's code points draws them over the cells
            // behind it: up to here they are sent again, changed or not
            let mut spilt = 0;
            while x < right {
                // a repeat is looked for from each cell, so with REP they go one at a time
                if !self.use_rep && linked == 0 && x >= spilt {
                    x = self.usual_cells(out, pen, line, x);
                    if x >= right {
                        break;
                    }
                }
                let i = x as usize;
                let mut cell = row[i];
                // a right half is stepped over with its character, so one met here has lost it,
                // or belongs to a character that was not written. Asked of the row: a byte read
                // back from the copy just made stalls the loop
                if row[i].is_pad() {
                    if x > 0 && is_wide(&row[i - 1]) {
                        x += 1;
                        continue;
                    }
                    cell = blanked(cell);
                }

                // the cursor moves only right before something is written
                if x >= content_end {
                    if !skip_unchanged
                        || x < spilt
                        || scan::equal_run(&row[i..], &prev[i..]) < w - i
                    {
                        self.change_link(out, &mut pen.link, 0);
                        self.erase(out, pen, x, y, erase_bg);
                    }
                    break;
                }

                if skip_unchanged
                    && x >= spilt
                    && plain(&cell)
                    && cell.equals(&prev[i])
                    && settled(row, prev, i)
                {
                    let end = unchanged_run(row, prev, i, right as usize) as i32;
                    if end >= right {
                        break;
                    }
                    let threshold = if cell.fg.is_rgb() || cell.bg.is_rgb() { 1 } else { MIN_SKIP };
                    if end - x >= threshold {
                        x = end;
                        continue;
                    }
                }

                if pen.y != Some(y) || pen.x != Some(x) {
                    self.move_to(out, pen, x, y);
                }

                if linked != 0 {
                    let link = lines::more(self.lines, &cell, at + i).link;
                    self.change_link(out, &mut pen.link, link);
                }
                let underline = || lines::more(self.lines, &cell, at + i).color;
                let own = (cell.fg, cell.style());
                let (fg, style) = pen.ink.map_or(own, |ink| look(&cell, ink, underline));
                let ink = set_ink(out, &mut pen.ink, fg, cell.bg, style);
                // the underline's colour only where a line is drawn, so an underlined word
                // costs one change, not two
                if style.has(UNDERLINES) {
                    change_underline(out, ink, underline());
                }

                if let Some((image_row, col)) = cell.place() {
                    // a cell that goes on the run just written (same image and row, the next
                    // column) goes out bare: kitty takes its place from the neighbour. The
                    // rarely used diacritics of far columns then never reach the terminal,
                    // and ghostty mishandles some of them at an image's edge
                    let continues = place_run_end == x
                        && x > 0
                        && row[i - 1].fg == cell.fg
                        && row[i - 1].place().is_some_and(|(r, c)| r == image_row && c + 1 == col);
                    if continues {
                        writer::char(out, image::PLACEHOLDER);
                    } else {
                        image::encode(out, image_row, col);
                    }
                    place_run_end = x + 1;
                    if x + 1 < right && row[i + 1].place().is_some() {
                        pen.x = Some(x + 1);
                    } else {
                        // where the terminal put the cursor is its call
                        pen.x = None;
                        if x + 1 < right {
                            self.move_to(out, pen, x + 1, y);
                        }
                    }
                    x += 1;
                    continue;
                }

                if let Some(text) = cell.cluster() {
                    let pad = x + 1 < bw && row[i + 1].is_pad();
                    let end = self.put_cluster(out, pen, &cell, text, pad, (x, y));
                    x += cell.width().min(1 + i32::from(pad));
                    if end > right {
                        right = end;
                        (content_end, erase_bg) = self.blank_tail(row, right);
                        content_end = content_end.max((linked as i32).min(right));
                        (line.to, line.right) = (right.min(content_end), right);
                    }
                    spilt = spilt.max(end);
                    if x < right && pen.x != Some(x) {
                        self.move_to(out, pen, x, y);
                    }
                    continue;
                }

                let ch = cell.single_char();
                // ASCII apart from the rest: with one call for both, every frame runs more instructions
                let after_pad = x + 1 < bw && row[i + 1].is_pad();
                if ch.is_ascii() {
                    out.push(ch as u8);
                } else {
                    writer::char(
                        out,
                        if after_pad || !width::may_be_wide(ch) { ch } else { alone(ch) },
                    );
                }
                let next_is_pad = after_pad && is_wide(&cell);
                let next = x + 1 + i32::from(next_is_pad);
                if measures_oddly(ch, next_is_pad) {
                    pen.x = None;
                    if next < right {
                        self.move_to(out, pen, next, y);
                    }
                } else {
                    // past the last column the cursor stays on it, or wraps late: unknown
                    pen.x = (next < bw).then_some(next);
                    if self.use_rep && plain(&cell) {
                        let more = lines::more(self.lines, &cell, at + i);
                        let k = (i + 1..right as usize)
                            .take_while(|&k| row[k] == cell)
                            .take_while(|&k| lines::more(self.lines, &cell, at + k) == more)
                            .count();
                        let digits = k.checked_ilog10().map_or(1, |d| d as usize + 1);
                        if k * ch.len_utf8() > 3 + digits {
                            writer::csi(out, k as i32, b'b');
                            x += k as i32;
                            pen.x = (x + 1 < bw).then_some(x + 1);
                        }
                    }
                }
                x += 1 + i32::from(next_is_pad);
                if next_is_pad
                    && linked == 0
                    && !self.use_rep
                    && !self.relative_rows
                    && let Pen { ink: Some(ink), x: Some(at), .. } = pen
                {
                    x += wide_cells(out, ink, line, x) as i32;
                    *at = x;
                    if x >= right {
                        pen.x = None;
                    }
                }
            }
            if pen.link != 0 {
                self.change_link(out, &mut pen.link, 0);
            }
            let sent = rect.x as usize..rect.right() as usize;
            let (new, old) = (&row[sent.clone()], &mut prev[sent]);
            // few bytes: few cells changed, and the others need no write back to memory
            if skip_unchanged && out.len() - row_start < w / 4 {
                copy_changed(new, old);
            } else {
                old.copy_from_slice(new);
            }
        }
    }

    /// Writes the cluster of the cell at (x, y), where the cursor is, `pad` telling whether a
    /// right half stands beside it. Answers the column up to which what a terminal that doesn't
    /// join it may have drawn has to be sent again; 0 for none. The cursor is left where it is
    /// certain, or unknown.
    #[cold]
    #[inline(never)]
    fn put_cluster(
        self,
        out: &mut Sink<'_>,
        pen: &mut Pen,
        cell: &Cell,
        text: &str,
        pad: bool,
        (x, y): (i32, i32),
    ) -> i32 {
        let wide = cell.width() == 2;
        let after = |columns: i32| (x + columns < self.width).then_some(x + columns);
        if wide && !pad {
            out.push(b'?');
            pen.x = after(1);
            return 0;
        }
        let columns = cell.width();
        let apart = width::of_parts(text);
        if !wide && apart <= 1 {
            out.bytes(text.as_bytes());
            pen.x = after(1);
            return 0;
        }
        // it may draw less, too, and leave what was there
        // ghostty, autowrap off, shows a widened sign narrow once a space was written in the last
        // column: there the room is erased, where that keeps the ground
        if x + columns == self.width && (cell.bg.is_default() || self.erase_with_background) {
            writer::csi(out, columns, b'X');
        } else {
            (0..columns).for_each(|_| out.push(b' '));
            pen.x = None;
            self.move_to(out, pen, x, y);
        }
        out.bytes(text.as_bytes());
        pen.x = None;
        if apart > columns { (x + apart).min(self.width) } else { 0 }
    }

    /// Sends the cells from column `x` on for as long as they are the usual ones: changed or not,
    /// in any look, but one column wide. Answers where it stopped. Nearly every cell of a frame
    /// is one, and the loop that knows them all has far more to ask.
    #[inline(never)]
    fn usual_cells(self, out: &mut Sink<'_>, pen: &mut Pen, line: Line<'_>, x: i32) -> i32 {
        let Line { row, prev, y, to, right } = line;
        let Some(mut ink) = pen.ink else { return x };
        let (to, right) = (to as usize, right as usize);
        let row = &row[..right];
        let prev = prev.map(|prev| &prev[..right]);
        let mut x = x as usize;
        out.apart(|out| {
            while x < to {
                let cell = &row[x];
                if !is_usual(cell) {
                    break;
                }
                if let Some(prev) = prev
                    && cell.equals(&prev[x])
                    && plain(cell)
                {
                    let near = if cell.fg.is_rgb() || cell.bg.is_rgb() { 1 } else { MIN_SKIP };
                    let near = near as usize;
                    // mostly a letter or two that happen to be the same
                    if near == 1
                        || x + near > right
                        || scan::equal_run(&row[x..x + near], &prev[x..x + near]) == near
                    {
                        let end = unchanged_run(row, prev, x, right);
                        if end >= right {
                            x = right;
                            break;
                        }
                        if end - x >= near {
                            x = end;
                            continue;
                        }
                    }
                }
                if pen.y != Some(y) || pen.x != Some(x as i32) {
                    match pen.x {
                        Some(at) if pen.y == Some(y) && x as i32 > at => {
                            writer::csi_count(out, x as i32 - at, b'C');
                        }
                        _ => out.apart(|out| self.move_to(out, pen, x as i32, y)),
                    }
                    pen.y = Some(y);
                }
                let at = y as usize * self.width as usize + x;
                let underline = || lines::more(self.lines, cell, at).color;
                let (fg, style) = look(cell, ink, underline);
                change_ink(out, &mut ink, fg, cell.bg, style);
                let lined = style.has(LINES);
                if lined && style.has(UNDERLINES) {
                    out.apart(|out| change_underline(out, &mut ink, underline()));
                }
                writer::code(out, cell.code());
                x += 1;
                // most that follow need nothing or other colours
                while x < to
                    && let cell = &row[x]
                    && prev.is_none_or(|prev| !cell.equals(&prev[x]))
                {
                    if cell.is_printable_in(style)
                        && cell.fg == ink.fg
                        && cell.bg == ink.bg
                        && (!lined || ink.underline.is_default())
                    {
                        out.push(cell.ascii());
                    } else if cell.style() == style && !lined && is_usual(cell) {
                        let fg = if cell.is_blank() { ink.fg } else { cell.fg };
                        change_ink(out, &mut ink, fg, cell.bg, style);
                        writer::code(out, cell.code());
                    } else {
                        break;
                    }
                    x += 1;
                }
                pen.x = Some(x as i32);
            }
        });
        pen.ink = Some(ink);
        // past the last column the cursor stays on it, or wraps late: unknown
        pen.x = pen.x.filter(|&x| x < self.width);
        x as i32
    }

    /// Where a row's trailing blanks start that are erased (`ESC[K`) instead of written, and
    /// the background to erase them in; the row's end when there are none.
    fn blank_tail(self, row: &[Cell], right: i32) -> (i32, Color) {
        let bw = self.width;
        if right != bw {
            return (bw, Color::DEFAULT);
        }
        if self.relative_rows {
            // inline: a written blank carries the text colour, and a terminal re-wrapping a
            // narrowed window may count it as content, so the band would wrap into more
            // rows than the app knows of
            let content = row.iter().rposition(|c| !is_empty_tail(c)).map_or(0, |i| i + 1);
            return (content as i32, Color::DEFAULT);
        }
        // full screen: a tail of like blanks (a tinted cursor line, the rows of a panel)
        let erasable = |c: &Cell| c.is_blank() && c.style().without(KEEP_ON_BLANK) == Style::NONE;
        let last = row[row.len() - 1];
        if !erasable(&last) || !(last.bg.is_default() || self.erase_with_background) {
            return (bw, Color::DEFAULT);
        }
        let tail = row.iter().rev().take_while(|c| erasable(c) && c.bg == last.bg).count() as i32;
        if tail >= MIN_ERASE { (bw - tail, last.bg) } else { (bw, Color::DEFAULT) }
    }

    /// Erases from (x, y) to the end of the row.
    fn erase(self, out: &mut Sink<'_>, pen: &mut Pen, x: i32, y: i32, bg: Color) {
        if pen.y != Some(y) || pen.x != Some(x) {
            self.move_to(out, pen, x, y);
        }
        if self.relative_rows {
            out.text(b"\x1b[0m\x1b[K");
            pen.ink = Some(Ink::PLAIN);
            return;
        }
        // EL fills with the pen's background; lines through or under blanks don't show on
        // erased cells, so they go
        let (fg, style) = pen.ink.map_or((Color::DEFAULT, Style::NONE), |ink| {
            (ink.fg, Style::from_bits(ink.style.bits() & KEEP_ON_BLANK.bits()))
        });
        set_ink(out, &mut pen.ink, fg, bg, style);
        out.text(b"\x1b[K");
    }
}

/// The part of a row that a rect covers.
#[derive(Clone, Copy)]
struct Line<'a> {
    row: &'a [Cell],
    /// What the row showed, where cells that are as they were are jumped over.
    prev: Option<&'a [Cell]>,
    y: i32,
    /// The column where the row's erased tail starts, or its part of the rect ends.
    to: i32,
    /// The column where its part of the rect ends.
    right: i32,
}

/// Sends the wide characters from column `x` on that need no more than other colours. Answers
/// how many columns.
#[inline(never)]
fn wide_cells(out: &mut Sink<'_>, pen: &mut Ink, line: Line<'_>, x: i32) -> usize {
    let Line { row, y, to, right, .. } = line;
    let style = pen.style;
    if style.has(UNDERLINES) || x >= to {
        return 0;
    }
    let row = &row[x as usize..to as usize];
    let line = writer::Row::new(y + 1);
    let mut n = 0;
    out.apart(|out| {
        while let Some([cell, half]) = row.get(n..n + 2)
            && half.is_pad()
            && cell.style() == style
            && let Some(c) = cell.wide_char()
        {
            change_ink(out, pen, cell.fg, cell.bg, style);
            writer::char(out, c);
            n += 2;
            // a terminal may give it another width, so the next column is said outright
            let next = x + n as i32;
            if next < right {
                line.cup(out, next + 1);
            }
        }
    });
    n
}

/// Where the cells from `x` on that are as they were, and may be jumped over, end. The first is
/// known to be one; those after it need no [`settled`], as their left neighbour is unchanged.
fn unchanged_run(row: &[Cell], prev: &[Cell], x: usize, right: usize) -> usize {
    let mut end = x + 1;
    loop {
        end += scan::unchanged_simple_run(&row[end..right], &prev[end..right]);
        // the few plain cells that aren't simple, one at a time
        if end >= right || !row[end].equals(&prev[end]) || !plain(&row[end]) {
            return end;
        }
        end += 1;
    }
}

/// The text colour and style that `cell` needs. A blank shows only its background: the
/// foreground and weight stay as the terminal has them, so solid cells don't force a colour
/// change. (Not so for a full block: terminals may draw it a pixel short of the cell, and the
/// background shows in the gap.) A line through or under a blank is drawn in its text colour,
/// unless `underline`, the colour of an underline, is one of its own: such a blank has ink, and
/// is sent as a character is.
#[inline(always)]
fn look(cell: &Cell, pen: Ink, underline: impl FnOnce() -> Color) -> (Color, Style) {
    let style = cell.style();
    let inked = || style.has(LINES) && (style.has(Style::STRIKE) || underline().is_default());
    if !cell.is_blank() || inked() {
        return (cell.fg, style);
    }
    let kept = pen.style.bits() & KEEP_ON_BLANK.bits();
    (pen.fg, Style::from_bits(kept | style.without(KEEP_ON_BLANK).bits()))
}

/// A character that every terminal draws one column wide.
#[inline(always)]
fn is_usual(c: &Cell) -> bool {
    matches!(c.code(), ..0x1100 | 0x1160..0x2100 | 0x2500..0x25A0 | 0x2800..0x2900)
}

/// A plain blank in the default background: nothing to see.
fn is_empty_tail(c: &Cell) -> bool {
    c.is_blank() && c.style().without(BOLD) == Style::NONE && c.bg.is_default()
}

/// The character to send for the cell at `i`; a blank for a right half. A wide character
/// has its two columns only with a right half beside it, its own or what a move left there of
/// another; with none there is room for one column, and it is a `?`.
fn shown(row: &[Cell], i: usize) -> char {
    let ch = row[i].single_char();
    if width::may_be_wide(ch) && !row.get(i + 1).is_some_and(Cell::is_pad) { alone(ch) } else { ch }
}

/// The character to send for one that has no right half beside it. Out of line, as nearly no
/// cell gets here.
#[inline(never)]
fn alone(ch: char) -> char {
    if width::of(ch) == 2 { '?' } else { ch }
}

/// An unchanged cell may be skipped, unless it is an image's whose left neighbour changed: a
/// bare placeholder means "the piece after the one to my left", which the terminal reads from
/// its screen as it is now. Beside a window's new border it would start over at the image's
/// left edge.
fn settled(row: &[Cell], prev: &[Cell], x: usize) -> bool {
    row[x].place().is_none() || x == 0 || same(&row[x - 1], &prev[x - 1])
}

/// A one-column cell with nothing special about it: safe to jump over. Wide characters and
/// those past the Basic Multilingual Plane are always sent whole.
fn plain(c: &Cell) -> bool {
    c.is_simple() || plain_past_latin(c)
}

fn plain_past_latin(c: &Cell) -> bool {
    !c.is_pad() && (c.place().is_some() || is_drawing(c.single_char()))
}

/// Box drawing, blocks and braille, which every frame is made of and every terminal draws one
/// column wide.
fn is_drawing(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259F}' | '\u{2800}'..='\u{28FF}')
}

/// Whether a terminal might give this character another width than we did: emoji, anything
/// wide, and the symbol blocks terminals and Unicode versions disagree on.
fn measures_oddly(c: char, next_is_pad: bool) -> bool {
    next_is_pad
        || c > '\u{FFFF}'
        || matches!(c, '\u{2100}'..='\u{2BFF}' | '\u{FE00}'..='\u{FE0F}' | '\u{3000}'..)
            && !is_drawing(c)
}

/// Brings the pen to these colours and styles, sending only what changes (a moving picture
/// changes one colour far more often than both), and answers what it then holds.
#[inline(always)]
fn set_ink<'a>(
    out: &mut Sink<'_>,
    held: &'a mut Option<Ink>,
    fg: Color,
    bg: Color,
    style: Style,
) -> &'a mut Ink {
    match held {
        Some(ink) => {
            change_ink(out, ink, fg, bg, style);
            ink
        }
        None => {
            full_sgr(out, fg, bg, style);
            held.insert(Ink { fg, bg, style, underline: Color::DEFAULT })
        }
    }
}

#[inline(always)]
fn change_ink(out: &mut Sink<'_>, ink: &mut Ink, fg: Color, bg: Color, style: Style) {
    // changed where it lies: handed back by value, it is stored in words and read back in
    // pairs, and the processor waits for that on every cell of a moving picture
    if (fg, bg, style) != (ink.fg, ink.bg, ink.style) {
        if style == ink.style && fg != ink.fg && bg != ink.bg && fg.is_rgb() && bg.is_rgb() {
            writer::rgb_both(out, fg, bg);
        } else if style == ink.style && bg == ink.bg && fg.is_rgb() {
            writer::rgb_alone(out, b"38", fg);
        } else {
            out.apart(|out| changed_sgr(out, *ink, fg, bg, style));
        }
        (ink.fg, ink.bg, ink.style) = (fg, bg, style);
    }
}

fn underline_code(style: Style) -> &'static [u8] {
    if style.has(Style::CURLY_UNDERLINE) {
        b"4:3"
    } else if style.has(Style::DOUBLE_UNDERLINE) {
        b"4:2"
    } else {
        b"4"
    }
}

/// The pen is unknown: a reset, then everything.
fn full_sgr(out: &mut Sink<'_>, fg: Color, bg: Color, style: Style) {
    out.text(b"\x1b[0");
    for (flag, code) in [(BOLD, &b";1"[..]), (Style::FAINT, b";2"), (Style::ITALIC, b";3")] {
        if style.has(flag) {
            out.bytes(code);
        }
    }
    if style.has(UNDERLINES) {
        out.push(b';');
        out.bytes(underline_code(style));
    }
    if style.has(Style::BLINK) {
        out.text(b";5");
    }
    if style.has(Style::STRIKE) {
        out.text(b";9");
    }
    for (kind, c) in [(b"38", fg), (b"48", bg)] {
        if !c.is_default() {
            out.push(b';');
            writer::color(out, kind, c);
        }
    }
    out.push(b'm');
}

fn changed_sgr(out: &mut Sink<'_>, ink: Ink, fg: Color, bg: Color, style: Style) {
    out.text(b"\x1b[");
    let first = out.len();
    let sep = |out: &mut Sink<'_>| {
        if out.len() > first {
            out.push(b';');
        }
    };
    let param = |out: &mut Sink<'_>, code: &[u8]| {
        sep(out);
        out.bytes(code);
    };
    let was = ink.style;
    let changed = Style::from_bits(was.bits() ^ style.bits());
    // bold and faint share their "off" (22): a change to either resets both, then turns on
    // again whichever stays
    let weight = BOLD.with(Style::FAINT);
    if changed.has(weight) {
        let off = was.without(style).has(weight);
        if off {
            param(out, b"22");
        }
        for (flag, code) in [(BOLD, b"1"), (Style::FAINT, b"2")] {
            if style.has(flag) && (off || !was.has(flag)) {
                param(out, code);
            }
        }
    }
    if changed.has(Style::ITALIC) {
        param(out, if style.has(Style::ITALIC) { b"3" } else { b"23" });
    }
    if changed.has(UNDERLINES) {
        param(out, if style.has(UNDERLINES) { underline_code(style) } else { b"24" });
    }
    if changed.has(Style::BLINK) {
        param(out, if style.has(Style::BLINK) { b"5" } else { b"25" });
    }
    if changed.has(Style::STRIKE) {
        param(out, if style.has(Style::STRIKE) { b"9" } else { b"29" });
    }
    for (new, old, kind, default) in [(fg, ink.fg, b"38", b"39"), (bg, ink.bg, b"48", b"49")] {
        if new == old {
            continue;
        }
        if new.is_default() {
            param(out, default);
        } else {
            sep(out);
            writer::color(out, kind, new);
        }
    }
    out.push(b'm');
}

/// SGR 58 (the underline's colour) or 59 (the text's own again), if the pen needs it.
fn change_underline(out: &mut Sink<'_>, ink: &mut Ink, c: Color) {
    if c == ink.underline {
        return;
    }
    ink.underline = c;
    if c.is_default() {
        out.text(b"\x1b[59m");
    } else {
        out.text(b"\x1b[");
        writer::color(out, b"58", c);
        out.push(b'm');
    }
}

const LINK_END: &[u8; 7] = b"\x1b]8;;\x1b\\";

/// OSC 8. Its `id` makes cells that are apart, over several rows or painted at different times,
/// one link to the terminal. The address may hold only printable ASCII there, and a byte of a
/// character past that could end the code early: all of those go percent-encoded.
fn write_link(out: &mut Sink<'_>, link: &lines::Link) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.text(b"\x1b]8;id=qx");
    for shift in (0..8).rev() {
        out.push(HEX[(link.id >> (shift * 4) & 15) as usize]);
    }
    out.push(b';');
    for &byte in link.address.as_bytes() {
        if (b' '..=b'~').contains(&byte) {
            out.push(byte);
        } else {
            out.push(b'%');
            out.push(HEX[usize::from(byte >> 4)]);
            out.push(HEX[usize::from(byte & 15)]);
        }
    }
    out.text(b"\x1b\\");
}

/// The buffer as ordinary lines of text, to print into the scrollback: no cursor movement,
/// clears or modes. With `color`, each row is SGR runs as in a frame, reset at its end;
/// without, no escape at all. Trailing blanks in the default background are left out.
pub fn write_lines(back: &CellBuffer, out: &mut Vec<u8>, color: bool) {
    let mut block = [0; BLOCK];
    let out = &mut Sink::new(out, &mut block);
    for (y, row) in back.cells().chunks_exact(back.width() as usize).enumerate() {
        let at = y * back.width() as usize;
        let link_at = |x: usize| lines::more(&back.lines.more, &row[x], at + x).link;
        let mut end = row.iter().rposition(|c| !is_empty_tail(c)).map_or(0, |i| i + 1);
        // a blank that leads somewhere is content, where that can be said
        if color && back.lines.in_row(y) {
            end = end.max((0..row.len()).rev().find(|&x| link_at(x) != 0).map_or(0, |x| x + 1));
        }
        let mut open = 0;
        // each line starts on the default pen, so one in default colours has no escape
        let mut held = Ink::PLAIN;
        for (x, cell) in row[..end].iter().enumerate() {
            let mut cell = *cell;
            if cell.is_pad() {
                if x > 0 && is_wide(&row[x - 1]) {
                    continue;
                }
                cell.set_ch(' ');
            }
            if color {
                let link = link_at(x);
                if link != open {
                    match back.lines.links.get(link) {
                        Some(link) => write_link(out, link),
                        None if open != 0 => out.text(LINK_END),
                        None => {}
                    }
                    open = link;
                }
                let underline = || lines::more(&back.lines.more, &cell, at + x).color;
                let (fg, style) = look(&cell, held, underline);
                change_ink(out, &mut held, fg, cell.bg, style);
                if style.has(UNDERLINES) {
                    change_underline(out, &mut held, underline());
                }
            }
            match cell.place() {
                Some((image_row, col)) if color => image::encode(out, image_row, col),
                // an image cell has no text to show
                Some(_) => out.push(b' '),
                None => match cell.cluster() {
                    Some(text) if !is_wide(&cell) || row.get(x + 1).is_some_and(Cell::is_pad) => {
                        out.bytes(text.as_bytes())
                    }
                    Some(_) => out.push(b'?'),
                    None => writer::char(out, shown(row, x)),
                },
            }
        }
        if back.lines.links.get(open).is_some() {
            out.text(LINK_END);
        }
        if held != Ink::PLAIN {
            out.text(b"\x1b[0m");
        }
        out.push(b'\n');
    }
    out.flush();
}

/// Out of line: changed in place, the copy of every cell costs the writing loop more.
#[cold]
#[inline(never)]
fn blanked(mut cell: Cell) -> Cell {
    cell.set_ch(' ');
    cell
}
