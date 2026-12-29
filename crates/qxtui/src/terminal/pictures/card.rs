//! A video whose frames a graphics card draws: where the terminal has Zemes the card draws into
//! buffers of the terminal's own card, and no pixel passes through the CPU.

use std::os::fd::{AsFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags};
use rustix::io::Errno;

use super::frames::parts_of;
pub use super::message::Card;
use super::message::{MOST_MODIFIERS, PLAIN};
use super::{Format, Frame, Frames, Shown, Wait, monotonic};
use crate::{Rect, Size};

/// Takes the frames of one video that a card draws. Everywhere else than in a terminal with
/// Zemes that shares a card's memory, and there as long as there are no such buffers, frames
/// have to be read back into memory: [`CardFrames::begin`] says which, each time anew.
pub struct CardFrames(pub(super) Frames);

/// Where the next frame goes.
pub enum Target<'a> {
    /// Read the frame back and write its rows, as a program without a card would.
    Memory(Frame<'a>),
    Card(CardFrame<'a>),
}

/// Buffers on the terminal's card, for the program to take into its own graphics library.
///
/// Where [`window`](Self::window) is another card than the one that draws, or isn't said, take
/// the first ring in on a graphics device made for the purpose: some drivers accept another
/// card's buffer and lose the whole device at its first use. A card's own buffers need no such
/// device, and making one can hold the program up for 0.3 s. What can't be taken goes back with
/// [`CardFrame::unusable`].
///
/// The terminal finds a finished frame in the layout `GENERAL`, given up to the queue family
/// `VK_QUEUE_FAMILY_FOREIGN_EXT`.
#[derive(Debug)]
pub struct CardRing {
    /// Another one than last time: these are new buffers, and those before are done with.
    pub id: u32,
    /// A dma-buf each, with one plane.
    pub buffers: Vec<OwnedFd>,
    pub size: Size,
    /// [`Format::Bgrx`] or [`Format::Bgra`], whatever the video was made with.
    pub format: Format,
    /// Bytes from one row to the next.
    pub stride: u32,
    /// Where the first row begins.
    pub offset: u64,
    pub modifier: u64,
    /// The render node of the card that shows the pictures, where the terminal says it.
    pub window: Option<u64>,
}

/// A frame for the card to draw. Dropped without [`CardFrame::show`] it is never seen.
pub struct CardFrame<'a> {
    of: &'a mut Frames,
    ring: Arc<CardRing>,
    buffer: usize,
    began: u64,
}

impl Target<'_> {
    /// The size to draw this frame at.
    pub fn size(&self) -> Size {
        match self {
            Self::Memory(frame) => frame.size(),
            Self::Card(frame) => frame.ring.size,
        }
    }
}

impl Card {
    /// The modifiers there is room for, plain rows among them if they were before.
    fn cut(mut self) -> Self {
        if let Some(rest) = self.modifiers.get(MOST_MODIFIERS..)
            && rest.contains(&PLAIN)
        {
            self.modifiers[MOST_MODIFIERS - 1] = PLAIN;
        }
        self.modifiers.truncate(MOST_MODIFIERS);
        self
    }
}

impl CardFrames {
    pub(super) fn new(frames: Frames, card: Card) -> Self {
        // a card that can draw into nothing gets memory
        if !card.modifiers.is_empty() {
            let card = card.cut();
            frames.shared.with(|state| state.draws_with(frames.id, card));
        }
        Self(frames)
    }

    /// The size to draw at, as [`Frames::size`].
    pub fn size(&self) -> Size {
        self.0.size()
    }

    /// Room for the next frame. `None` when all of it is in use: draw later. Never waits.
    pub fn begin(&mut self) -> Option<Target<'_>> {
        let (id, now) = (self.0.id, Instant::now());
        let free = self.0.shared.with(|state| {
            state.tend(id, now);
            state.free_on_card(id)
        });
        match free {
            Some((ring, buffer)) => {
                let began = monotonic();
                Some(Target::Card(CardFrame { of: &mut self.0, ring, buffer, began }))
            }
            None => self.0.begin().map(Target::Memory),
        }
    }

    /// Whether the terminal has no frame of this video, or no longer the last one. One that a
    /// card drew can't be brought there again from here as others are: a program that draws
    /// only when something changes looks at this now and then, and draws the frame again.
    pub fn lost(&self) -> bool {
        self.0.shared.state().lost(self.0.id)
    }

    /// Sleeps until a frame is worth drawing, as [`Frames::wait`].
    pub fn wait(&mut self, limit: Duration) -> Wait {
        self.0.wait(limit)
    }

    /// Which frame was last on the screen, as far as the terminal says.
    pub fn shown(&self) -> Option<Shown> {
        self.0.shown()
    }

    /// Goes on at another size, as [`Frames::resize`].
    pub fn resize(&mut self, size: Size) {
        self.0.resize(size);
    }
}

impl CardFrame<'_> {
    /// The ring whose buffer this is.
    pub fn ring(&self) -> &Arc<CardRing> {
        &self.ring
    }

    /// Which of its [`buffers`](CardRing::buffers) to draw into. What is in there is not said:
    /// all of it has to be drawn.
    pub fn buffer(&self) -> usize {
        self.buffer
    }

    /// Shows the frame, which the card is done with, and answers its number. `changed` are the
    /// parts that differ from the frame shown before; none: all of it.
    pub fn show(self, changed: &[Rect]) -> u64 {
        self.hand_over(None, changed)
    }

    /// Shows the frame as soon as `done` can be read: a sync file from the driver, or an
    /// eventfd. For a terminal that can't wait for one this waits here.
    pub fn show_when(self, done: OwnedFd, changed: &[Rect]) -> u64 {
        if self.of.shared.state().takes_fences() {
            return self.hand_over(Some(done), changed);
        }
        let mut asked = [PollFd::new(&done, PollFlags::IN)];
        while rustix::event::poll(&mut asked, None) == Err(Errno::INTR) {}
        self.hand_over(None, changed)
    }

    /// The card can't draw into these buffers: frames go into memory from here on, as long as
    /// this is the terminal.
    pub fn unusable(self) {
        let (id, ring) = (self.of.id, self.ring.id);
        self.of.shared.with(|state| state.unusable(id, ring));
    }

    fn hand_over(self, done: Option<OwnedFd>, changed: &[Rect]) -> u64 {
        let (parts, count) = parts_of(changed, self.ring.size);
        let (id, buffer) = (self.of.id, (self.ring.id, self.buffer));
        let done = done.as_ref().map(AsFd::as_fd);
        self.of
            .shared
            .with(|state| state.show_on_card(id, buffer, done, self.began, &parts[..count]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_too_many_modifiers_the_best_and_plain_rows_are_kept() {
        let cut = |modifiers: Vec<u64>| Card { device: 1, modifiers }.cut().modifiers;
        assert_eq!(cut(vec![5, 0]), [5, 0]);
        let many: Vec<u64> = (1..=100).collect();
        assert_eq!(cut(many.clone()), many[..64]);
        let with_plain = cut(many.iter().copied().chain([0]).collect());
        assert_eq!((&with_plain[..63], with_plain[63]), (&many[..63], 0));
        assert_eq!(cut((0..100).collect()), (0..64).collect::<Vec<u64>>());
    }
}
