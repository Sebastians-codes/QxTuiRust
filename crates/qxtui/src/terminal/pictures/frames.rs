//! Where a video's frames go in: owned by the thread that draws them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::card::{Card, CardFrames};
use super::kitty::{self, Body, Pixels};
use super::memory::{Files, NamedFile};
use super::message::MOST_RECTS;
use super::pixels::{Held, Memory, halve, scale, swap_in_place};
use super::state::{Begun, Done, Made, Outgrown, Ready, Way};
use super::{Format, Shared, monotonic};
use crate::{Rect, Size};

/// What [`Frames::wait`] waited for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Now is the time to draw a frame.
    Draw,
    /// Nobody can see the picture.
    Hidden,
    /// Too much is still on its way to the terminal.
    Late,
    /// The app dropped the picture.
    Over,
}

/// The last frame known to have reached the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// What [`Frame::show`] answered for it.
    pub frame: u64,
    pub at: Instant,
    /// The time from one picture of the screen to the next, where the terminal says it.
    pub refresh: Option<Duration>,
}

/// Takes the frames of one video. The newest one wins: nothing queues.
pub struct Frames {
    pub(super) shared: Arc<Shared>,
    pub(super) id: u32,
    /// As the app wants it.
    pub(super) size: Size,
    format: Format,
}

impl Frames {
    pub(super) fn new(shared: Arc<Shared>, id: u32, size: Size, format: Format) -> Self {
        Self { shared, id, size, format }
    }

    /// The size to draw at: smaller than asked for where the terminal is slow, and still an
    /// earlier one while one [`Frames::resize`] follows another.
    pub fn size(&self) -> Size {
        self.shared.state().size(self.id).unwrap_or(self.size)
    }

    /// Memory for the next frame. `None` when all of it is in use, or that of a new size is on
    /// its way: draw later. Never waits.
    pub fn begin(&mut self) -> Option<Frame<'_>> {
        let (id, now) = (self.id, Instant::now());
        let mut begun = self.shared.with(|state| {
            state.tend(id, now);
            state.begin(id)
        })?;
        if begun.way == Way::Shared && !self.format.blue_first() {
            // the terminal wants the other order: what is left in there is no longer the app's
            begun.age = 0;
        }
        Some(Frame { of: self, begun: Some(begun), began: monotonic() })
    }

    /// Shows a frame that already lies somewhere: rows of the size the app asked for, `stride`
    /// bytes apart. It is scaled where the terminal takes another. False when all memory is in
    /// use and the frame is not shown. One put after [`Frames::resize`], before there is memory
    /// of the new size, is shown in that as soon as it is there: it need not be put again.
    ///
    /// # Panics
    /// When `pixels` is too short for that.
    pub fn put(&mut self, pixels: &[u8], stride: usize) -> bool {
        let from = self.size;
        let wide = from.w as usize * 4;
        assert!(stride >= wide && pixels.len() >= stride * (from.h as usize - 1) + wide);
        let (id, now) = (self.id, Instant::now());
        let outgrown = self.shared.with(|state| {
            state.tend(id, now);
            state.outgrown(id)
        });
        if let Some(Outgrown { size, soon: true }) = outgrown {
            let held = self.keep(pixels, stride, size);
            self.shared.with(|state| state.show_later(id, held));
            return true;
        }
        let Some(mut frame) = self.begin() else { return false };
        let into = frame.size();
        fill(pixels, stride, from, frame.rows(), into);
        let whole = outgrown.map(|Outgrown { size, .. }| frame.of.keep(pixels, stride, size));
        frame.hand_over(&[], whole);
        true
    }

    /// The frame in memory of our own.
    fn keep(&self, pixels: &[u8], stride: usize, size: Size) -> Held {
        let wide = size.w as usize * 4;
        let mut bytes = self.shared.with(|state| state.spare_memory(self.id));
        bytes.resize(wide * size.h as usize, 0);
        fill(pixels, stride, self.size, bytes.chunks_mut(wide), size);
        let memory = Arc::new(Memory::Own(bytes));
        Held { memory, size, stride: wide, format: self.format }
    }

    /// Sleeps until a frame is worth drawing, at most for `limit`. Here and in
    /// [`Frames::begin`] it is noticed that a terminal lost the last frame, which then goes
    /// there again: worth a call now and then while nothing new is drawn.
    pub fn wait(&mut self, limit: Duration) -> Wait {
        let end = Instant::now().checked_add(limit);
        loop {
            let now = Instant::now();
            // looked at and slept on under one lock, so nothing changes unseen between the two
            let mut state = self.shared.state();
            let due = state.tend(self.id, now);
            let ready = state.ready(self.id);
            if state.pending() {
                drop(state);
                self.shared.with(|_| ());
                continue;
            }
            let late = end.is_some_and(|end| end <= now);
            match ready {
                Ready::Yes => return Wait::Draw,
                Ready::Over => return Wait::Over,
                Ready::Hidden if late => return Wait::Hidden,
                Ready::No if late => return Wait::Late,
                Ready::Hidden | Ready::No => {}
            }
            let until = [due, end].into_iter().flatten().min();
            self.shared.sleep(state, until.map(|until| until.saturating_duration_since(now)));
        }
    }

    /// For a program whose graphics card draws the frames: they can stay there where the
    /// terminal has Zemes.
    pub fn on_card(self, card: Card) -> CardFrames {
        CardFrames::new(self, card)
    }

    /// Which frame was last on the screen, as far as the terminal says.
    pub fn shown(&self) -> Option<Shown> {
        self.shared.state().shown(self.id)
    }

    /// Goes on at another size. The picture keeps its cells and shows the old frame until
    /// there is one of the new size. Memory of that size is asked for at once, but of those that
    /// follow within a tenth of a second only for the one that stays that long; frames put
    /// meanwhile are scaled.
    pub fn resize(&mut self, size: Size) {
        self.size = Size::new(size.w.max(1), size.h.max(1));
        self.shared.with(|state| state.resize(self.id, self.size));
    }
}

/// A frame being drawn. Dropped without [`Frame::show`] it is never seen.
pub struct Frame<'a> {
    of: &'a mut Frames,
    /// There until it is shown.
    begun: Option<Begun>,
    began: u64,
}

const HELD: &str = "a frame has its memory until it is shown";

impl Frame<'_> {
    pub fn size(&self) -> Size {
        self.begun.as_ref().expect(HELD).size
    }

    /// The rows to draw into, from the top.
    pub fn rows(&mut self) -> Rows<'_> {
        let begun = self.begun.as_mut().expect(HELD);
        let (wide, high) = (begun.size.w as usize * 4, begun.size.h as usize);
        let memory = Arc::get_mut(&mut begun.memory).expect("nobody else holds it");
        let bytes = &mut memory.bytes_mut()[..begun.stride * high];
        Rows { bytes, stride: begun.stride, wide }
    }

    /// How many frames ago this memory was drawn, whose pixels it still has; 0 when there is
    /// nothing in it to go by and all of it has to be drawn.
    pub fn age(&self) -> u32 {
        self.begun.as_ref().expect(HELD).age
    }

    /// What [`Frame::show`] would have answered when this began: [`Frame::age`] counts back
    /// from it. The program's own thread may take numbers at any time since.
    #[cfg(test)]
    pub(super) fn next_number(&self) -> u64 {
        self.begun.as_ref().expect(HELD).next
    }

    /// Hands the frame over and answers its number. `changed` are the parts that differ from
    /// the frame shown before; none: all of it.
    pub fn show(self, changed: &[Rect]) -> u64 {
        self.hand_over(changed, None)
    }

    /// `whole` is the frame at the size the app wants, where this memory is of another.
    fn hand_over(mut self, changed: &[Rect], whole: Option<Held>) -> u64 {
        let mut begun = self.begun.take().expect(HELD);
        let (parts, count) = parts_of(changed, begun.size);
        let mut format = self.of.format;
        if begun.way == Way::Shared && !format.blue_first() {
            let memory = Arc::get_mut(&mut begun.memory).expect("nobody else holds it");
            swap_in_place(memory.bytes_mut());
            format = if format.alpha() { Format::Bgra } else { Format::Bgrx };
        }
        let held = Held { memory: begun.memory, size: begun.size, stride: begun.stride, format };
        let made = make(&held, (begun.way, begun.faint), begun.file, &self.of.shared.files);
        let done = Done {
            serial: begun.serial,
            index: begun.index,
            held,
            began: self.began,
            changed: &parts[..count],
            made,
            faint: begun.faint,
        };
        self.of.shared.with(|state| state.show(self.of.id, done, whole))
    }
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        if let Some(begun) = self.begun.take() {
            let id = self.of.id;
            self.of.shared.with(|state| state.give_back(id, begun));
        }
    }
}

/// Copies a frame into `rows`, scaled where these are of another size.
fn fill<'a>(
    pixels: &[u8],
    stride: usize,
    from: Size,
    rows: impl Iterator<Item = &'a mut [u8]>,
    into: Size,
) {
    if from != into {
        return scale(pixels, stride, from, rows, into);
    }
    for (row, from) in rows.zip(pixels.chunks(stride)) {
        row.copy_from_slice(&from[..row.len()]);
    }
}

/// The parts of a picture of `size` that `changed` names, and how many; none: all of it.
pub fn parts_of(changed: &[Rect], size: Size) -> ([Rect; MOST_RECTS], usize) {
    let whole = Rect::new(0, 0, size.w, size.h);
    let mut parts = [Rect::default(); MOST_RECTS];
    let mut count = 0;
    if changed.len() <= MOST_RECTS {
        for part in changed.iter().map(|r| r.intersect(whole)).filter(|r| !r.is_empty()) {
            parts[count] = part;
            count += 1;
        }
    }
    (parts, count)
}

/// Makes of a finished picture what the terminal gets by `way`, `faint` at half its strength.
/// `spare` is a file no longer read.
pub fn make(
    held: &Held,
    (way, faint): (Way, bool),
    spare: Option<NamedFile>,
    files: &Files,
) -> Made {
    match way {
        Way::Files => {
            let stride = held.size.w as usize * 4;
            let len = stride * held.size.h as usize;
            let spare = spare.filter(|file| file.memory.bytes().len() == len);
            let Some(mut file) = spare.or_else(|| files.make(len).ok()) else {
                return Made::Nothing;
            };
            held.copy(file.memory.bytes_mut(), stride, Format::Rgba);
            if faint {
                halve(file.memory.bytes_mut());
            }
            Made::Image(Body::file(file.path(), Pixels::Rgba), Some(file))
        }
        Way::Text => Made::Image(kitty::pack(held, faint), None),
        _ => Made::Nothing,
    }
}

/// The rows of a frame, each of them the frame's width.
pub struct Rows<'a> {
    bytes: &'a mut [u8],
    stride: usize,
    wide: usize,
}

impl<'a> Rows<'a> {
    /// All rows in one piece, and the bytes from one to the next.
    pub fn whole(self) -> (&'a mut [u8], usize) {
        (self.bytes, self.stride)
    }
}

impl<'a> Iterator for Rows<'a> {
    type Item = &'a mut [u8];

    fn next(&mut self) -> Option<&'a mut [u8]> {
        let bytes = std::mem::take(&mut self.bytes);
        let (row, rest) = bytes.split_at_mut_checked(self.stride)?;
        self.bytes = rest;
        Some(&mut row[..self.wide])
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.bytes.len() / self.stride;
        (left, Some(left))
    }
}

impl ExactSizeIterator for Rows<'_> {}
