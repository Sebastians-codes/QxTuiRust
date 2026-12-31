//! The screen in memory the terminal reads for itself, as the frame loop writes it
//! (docs/PICTURE-PROTOCOL.md, annex A). Which way a frame goes is the terminal's to say, and may
//! be another from one frame to the next: nothing here is known to the app.

use std::io::Write;

pub use super::state::cells::{Beat, Pace};
use super::state::cells::{Next, Ring};
use super::{Pictures, message, monotonic};
use crate::Size;
use crate::render::drawing::area::Area;
use crate::render::shapes::Named;
use crate::render::shared::Moved;
use crate::render::{Caret, CellBuffer, RenderResult, Scrolled, Shape};
use crate::terminal::Presenter;
use crate::terminal::pictures::memory::Mapped;

/// Where a frame goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// To the renderer. `anew`: whatever it believes of the terminal is wrong.
    Print { anew: bool },
    /// To [`Screen::share`].
    Share(Place),
    /// Nowhere yet: the loop is woken when that changes, and what the frame changed has to stay
    /// marked until then.
    Wait,
}

/// The buffer a frame goes into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    buffer: usize,
    /// The terminal has no frame that this one could be told against.
    whole: bool,
}

/// How far a program has come that goes on with escape codes while the terminal shows cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leaving {
    No,
    /// All of the screen is printed next.
    Next,
    /// It was, by the frame of this number or one after it.
    Printed(u64),
    /// The terminal was asked whether it has read that.
    Asked,
}

pub struct Screen {
    link: Pictures,
    ring: Option<Ring>,
    /// The rows of each buffer that have changed since it was written.
    stale: Vec<Vec<bool>>,
    /// The buffer of the last frame, when that went this way.
    last: Option<usize>,
    frame: u64,
    caret: Option<Caret>,
    /// The shapes and the scrolled areas of the last frame, and which buffers hold them.
    shapes: Vec<Shape>,
    scrolled: Vec<Scrolled>,
    shaped: Vec<bool>,
    /// Where in the store of texts the free ones among them lie.
    texts: Vec<u32>,
    /// What the buffers hold of the drawings among them.
    area: Area,
    leaving: Leaving,
}

impl Screen {
    pub fn new(link: Pictures) -> Self {
        let (ring, stale, last) = (None, Vec::new(), None);
        let (shapes, scrolled, shaped) = (Vec::new(), Vec::new(), Vec::new());
        let (frame, caret, texts, area) = (0, None, Vec::new(), Area::default());
        Self {
            link,
            ring,
            stale,
            last,
            frame,
            caret,
            shapes,
            scrolled,
            shaped,
            texts,
            area,
            leaving: Leaving::No,
        }
    }

    /// The app is done with the terminal.
    pub fn close(&self) {
        self.link.close();
    }

    /// Whether the loop has to run a frame though nothing on the screen changed.
    pub fn due(&self) -> bool {
        self.link.0.state().cells_due()
    }

    /// Whether the terminal draws shapes under what goes to it.
    pub fn draws_shapes(&self) -> bool {
        self.link.0.state().cells_draw_shapes()
    }

    /// Whether it draws drawings among them too.
    pub fn draws_drawings(&self) -> bool {
        self.link.0.state().cells_draw_drawings()
    }

    /// Bytes of lists a drawing may have to be drawn sharp.
    pub fn drawing_room(&self) -> usize {
        self.link.0.state().cells_room()
    }

    /// Whether it draws free texts among them too.
    pub fn draws_texts(&self) -> bool {
        self.link.0.state().cells_draw_texts()
    }

    /// The size of a cell in the display's pixels, where the terminal says it.
    pub fn cell_size(&self) -> Option<(u16, u16)> {
        self.link.0.state().cells_size()
    }

    /// The same where it paints masks among the shapes: what they are to be made for.
    pub fn mask_size(&self) -> Option<(u16, u16)> {
        self.link.0.state().cells_mask_size()
    }

    /// The same where it lays pictures over the cells: what their places are to be counted with.
    pub fn over_size(&self) -> Option<(u16, u16)> {
        self.link.0.state().cells_over_size()
    }

    /// Whether it paints pictures among the shapes.
    pub fn shows_among(&self) -> bool {
        self.link.0.state().cells_show_among()
    }

    /// Whether it lets rows that scroll, and shapes, glide to their places.
    pub fn glides(&self) -> bool {
        self.link.0.state().cells_glide()
    }

    /// What the loop times its next frame by; `waits` says that it has one to make.
    pub fn pace(&self, waits: bool) -> Pace {
        // on the way back to escape codes the terminal's word is of cells nobody writes any more
        if self.leaving() { Pace::Own } else { self.link.0.state().pace_of_cells(waits) }
    }

    /// Whether nobody sees what goes this way.
    pub fn unseen(&self) -> bool {
        self.link.0.state().cells_unseen()
    }

    /// The number of the last frame that went this way.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// Whether frames have to follow until something printed has reached the terminal.
    pub fn leaving(&self) -> bool {
        matches!(self.leaving, Leaving::Next | Leaving::Printed(_))
    }

    /// The size changed: a frame under way was cut.
    pub fn cut(&mut self) {
        if let Leaving::Printed(_) = self.leaving {
            self.leaving = Leaving::Next;
        }
    }

    /// Lets the terminal's own screen take over once it has all of the last frame.
    pub fn go_on_leaving(&mut self, presenter: &Presenter) {
        if let Leaving::Printed(frame) = self.leaving
            && presenter.written_id() >= frame
        {
            self.link.0.with(|state| state.cells_printed());
            self.leaving = Leaving::Asked;
        }
    }

    /// The next frame goes to the renderer, and is the loop's `number`.
    pub fn printed(&mut self, number: u64) {
        if self.leaving == Leaving::Next {
            self.leaving = Leaving::Printed(number);
        }
    }

    /// Which way the next frame goes, on a screen of `size`.
    pub fn way(&mut self, size: Size, drawn: usize) -> Way {
        let (next, came, wide) = self.link.0.with(|state| {
            let next = state.way_of_cells(size, drawn);
            (next, state.take_cells(), state.cells_wide())
        });
        if let Some(ring) = came {
            // the size may have changed since they were asked for, and may change back
            self.stale.clear();
            self.stale.resize(ring.buffers.len(), vec![true; ring.sheet.height()]);
            self.shaped.clear();
            self.shaped.resize(ring.buffers.len(), false);
            // their lists have no place in it yet
            self.shapes.clear();
            self.area = Area::new(ring.buffers.len(), wide);
            (self.ring, self.last) = (Some(ring), None);
        }
        match next {
            Next::Wait => {
                // if printing goes on after all, the terminal is asked about it anew
                self.leaving = Leaving::No;
                Way::Wait
            }
            Next::Share { generation, buffer, whole } => {
                debug_assert!(self.ring.as_ref().is_some_and(|r| r.generation == generation));
                self.leaving = Leaving::No;
                Way::Share(Place { buffer, whole: whole || self.last.is_none() })
            }
            Next::Print { over_cells, lost } => {
                let shared = self.last.take().is_some();
                if !over_cells {
                    self.leaving = Leaving::No;
                } else if shared || self.leaving == Leaving::No {
                    self.leaving = Leaving::Next;
                }
                // what is printed reaches no buffer, and the caret's shape with it
                self.caret = None;
                self.stale.iter_mut().for_each(|rows| rows.fill(true));
                Way::Print { anew: shared || lost || self.leaving == Leaving::Next }
            }
        }
    }

    /// Brings the buffer up to `cells` and tells the terminal. `None` when nobody took it: the
    /// frame is still to come then, and its marks stay.
    pub(crate) fn share(
        &mut self,
        place: Place,
        (cells, named): (&mut CellBuffer, &Named),
        caret: Option<Caret>,
        moved: Option<Moved>,
        presenter: &Presenter,
    ) -> Option<RenderResult> {
        let ring = self.ring.as_mut()?;
        let store = ring.store.as_mut().map_or(&mut [][..], Mapped::bytes_mut);
        let Place { buffer, whole } = place;
        if ring.sheet.has_shapes() {
            cells.cut_shapes(ring.sheet.room());
        }
        if let Some(last) = self.last {
            // much of what is painted again looks as before: it needs no writing, and leaves the
            // other buffers as good as they were
            let old = ring.buffers.get(last)?.numbers();
            for y in 0..cells.height() as usize {
                if cells.row_dirty()[y] && ring.sheet.has_row(cells, y, old) {
                    cells.unmark_row(y);
                }
            }
        }
        if ring.sheet.has_shapes()
            && (self.shapes != cells.shapes() || self.scrolled != cells.scrolled())
        {
            // before the cells are written, whose marks say which texts are drawn
            ring.texts.place_free(cells, &named.texts, store, &mut self.texts);
            self.shapes.clear();
            self.shapes.extend_from_slice(cells.shapes());
            self.scrolled.clear();
            self.scrolled.extend_from_slice(cells.scrolled());
            let room = ring.sheet.drawings().len();
            if room > 0 {
                self.area.arrange(&self.shapes, &named.drawings, room);
            }
            self.shaped.fill(false);
        }
        // a frame whose shapes the buffer of the last one lacks has something to say
        let reshaped = ring.sheet.has_shapes() && self.last.is_some_and(|last| !self.shaped[last]);
        let unchanged = !whole && !reshaped && moved.is_none() && caret == self.caret;
        let marked = cells.row_dirty();
        if unchanged && !marked.contains(&true) {
            return Some(RenderResult::default());
        }
        let began = monotonic();
        if whole {
            // what is printed next is all of the screen: this one is not needed any more
            presenter.cancel_pending();
        }
        let (new, old) = match self.last {
            Some(last) if last != buffer => {
                let [new, old] = ring.buffers.get_disjoint_mut([buffer, last]).ok()?;
                (new, Some(&*old))
            }
            _ => (ring.buffers.get_mut(buffer)?, None),
        };
        new.set_frame(0);
        let stale = &mut self.stale[buffer];
        for (y, stale) in stale.iter_mut().enumerate() {
            if std::mem::take(stale) || marked[y] {
                ring.sheet.put_row(cells, y, new.numbers_mut(), &mut ring.texts, store);
            }
        }
        if !std::mem::replace(&mut self.shaped[buffer], true) {
            let (texts, scrolled) = (&self.texts, &self.scrolled);
            ring.sheet.put_shapes(&self.shapes, texts, scrolled, new.numbers_mut());
            let area = &mut new.numbers_mut()[ring.sheet.drawings()];
            if !area.is_empty() {
                self.area.put(buffer, &named.drawings, area);
            }
        }
        let old = old.filter(|_| !whole);
        let runs =
            old.map(|old| ring.sheet.compare(new.numbers_mut(), old.numbers(), marked, moved));
        if runs == Some(0) && !reshaped && moved.is_none() && caret == self.caret {
            cells.clear_dirty();
            return Some(RenderResult::default());
        }
        if cfg!(debug_assertions) {
            let shows = ring.sheet.shows(new.numbers_mut(), cells, &mut ring.texts, store);
            assert!(shows, "a write missed its row's mark");
        }
        let side = |at: i32, of: i32| at.clamp(0, of - 1) as u16;
        let cursor = caret.map(|c| (side(c.x, cells.width()), side(c.y, cells.height())));
        new.set_cursor(cursor);
        self.frame += 1;
        new.set_frame(self.frame);
        let screen = message::Screen {
            generation: ring.generation,
            buffer: buffer as u32,
            frame: self.frame,
            began,
            runs: runs.map(|runs| runs as u32),
            cursor,
            moved: moved.filter(|_| runs.is_some()),
        };
        if let Some(caret) = caret
            && self.caret.is_none_or(|was| was.decscusr() != caret.decscusr())
        {
            let mut shape = Vec::with_capacity(8);
            let _ = write!(shape, "\x1b[{} q", caret.decscusr());
            presenter.submit_control(&shape);
        }
        let screen_generation = screen.generation;
        if !self.link.0.with(|state| state.cells_written(screen)) {
            // what stands here now is not the frame last taken, and rows that look as in that
            // one lose their marks: without this they would keep the refused frame's
            self.stale[buffer].fill(true);
            // and its shapes are not the last frame's either
            self.shaped.fill(false);
            return None;
        }
        (self.last, self.caret) = (Some(buffer), caret);
        if ring.texts.sent() {
            self.link.0.with(|state| state.cells_full(screen_generation));
        }
        for (_, stale) in self.stale.iter_mut().enumerate().filter(|&(of, _)| of != buffer) {
            stale.iter_mut().zip(marked).for_each(|(stale, &marked)| *stale |= marked);
        }
        let result = RenderResult {
            bytes_written: 0,
            dirty_cells: match runs {
                Some(runs) => ring.sheet.told(ring.buffers[buffer].numbers(), runs),
                None => cells.cells().len(),
            },
            damage_rects: runs.unwrap_or(1),
            full_repaint: runs.is_none(),
        };
        cells.clear_dirty();
        Some(result)
    }
}

#[cfg(test)]
mod tests;
