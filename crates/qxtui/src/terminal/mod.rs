//! What goes to and comes from a terminal: keys, mouse, its answers to probes, the sequences
//! that open and close a session, and the terminals themselves. No framework logic.

use std::io::{self, Write};
use std::os::fd::BorrowedFd;
use std::time::Duration;

use crate::geom::{Point, Size};

pub mod caps;
pub mod cpr;
pub mod drops;
mod fatal;
pub mod headless;
pub mod keys;
pub mod mouse;
pub mod pictures;
pub mod posix;
pub mod presenter;
pub mod restore;
pub mod sequences;
pub mod stream;
mod wake;
mod winch;

pub use cpr::CprSniffer;
pub use headless::{HeadlessHandle, HeadlessTerminal};
pub use keys::{Key, KeyEvent, KeyKind, KeyParser};
pub use mouse::{MouseEvent, MouseKind};
pub use posix::PosixTerminal;
pub use presenter::Presenter;
pub use stream::{StreamHandle, StreamTerminal};
pub(crate) use wake::Wake;
pub use wake::Waker;

/// What a client said its terminal is, where the process environment says nothing about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub term: Option<String>,
    pub term_program: Option<String>,
    pub color_term: Option<String>,
    /// The size of a cell in pixels, 0 where unknown.
    pub cell: Size,
}

/// What the mouse pointer looks like over a thing, for terminals that know OSC 22; others
/// drop the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerShape {
    /// A link or a button.
    Hand,
    /// Text that is typed in.
    Text,
    /// A line that moves left and right.
    ResizeAcross,
    /// A line that moves up and down.
    ResizeDown,
}

impl PointerShape {
    /// OSC 22 with the CSS name, or the empty one, which gives the terminal's own back.
    pub(crate) fn sequence(shape: Option<Self>) -> &'static [u8] {
        match shape {
            None => sequences::POINTER_RESET,
            Some(Self::Hand) => b"\x1b]22;pointer\x1b\\",
            Some(Self::Text) => b"\x1b]22;text\x1b\\",
            Some(Self::ResizeAcross) => b"\x1b]22;ew-resize\x1b\\",
            Some(Self::ResizeDown) => b"\x1b]22;ns-resize\x1b\\",
        }
    }
}

/// A terminal as the frame loop sees it. One thread drives it; what other threads may do with
/// it goes through its [`Waker`] and, for the writer thread, its [`writer`](Self::writer).
pub trait Terminal {
    fn size(&self) -> Size;

    /// Takes the terminal over: raw mode where there is one, and the opening sequences.
    fn enter(&mut self) -> io::Result<()>;

    /// Gives the terminal back. `keep_screen` leaves the last frame up, for a full-screen
    /// program that is about to start.
    fn exit(&mut self, keep_screen: bool) -> io::Result<()>;

    /// Shift with the mouse is about to be asked for: from now on every way of giving the
    /// terminal back, [`exit`](Self::exit) among them, takes it back first.
    fn asks_shift_mouse(&mut self) {}

    /// The mouse pointer's shape is about to be set: every way of giving the terminal back
    /// resets it first.
    fn sets_pointer(&mut self) {}

    /// A second writer whose `write` never waits: it takes what the terminal has room for, or
    /// says `WouldBlock`. With one, a small frame can go out without the writer thread. `None`
    /// where writing without waiting cannot be had.
    fn direct_writer(&self) -> Option<Box<dyn Write + Send>> {
        None
    }

    /// Another handle that writes to the same terminal, for the writer thread.
    fn writer(&self) -> Box<dyn Write + Send>;

    /// Reads what input is waiting into `into` and returns how many bytes it was; never waits.
    fn read(&mut self, into: &mut [u8]) -> usize;

    /// Sleeps until input arrives, the size changes, the [`Waker`] is used or `limit` passes.
    /// Without a limit nothing else ends it.
    fn wait(&mut self, limit: Option<Duration>);

    fn waker(&self) -> Waker;

    /// What [`wait`](Self::wait) sleeps on, for a host that sleeps on several terminals at
    /// once: once one of them has something, `wait` answers at once. All `None` where that
    /// cannot be told; such a terminal is looked at every few milliseconds.
    fn fds(&self) -> [Option<BorrowedFd<'_>>; 3] {
        [None; 3]
    }

    /// Whether it is the screen of this computer's own session, whose clipboard is then this
    /// computer's.
    fn is_local(&self) -> bool {
        false
    }

    /// The cell the pointer is on, asked of the desktop rather than the terminal, which says
    /// nothing of a pointer that hasn't moved; `cell` is a cell's size in pixels. `None` where
    /// that isn't certain.
    fn pointed_cell(&self, cell: (u16, u16)) -> Option<Point> {
        let _ = cell;
        None
    }

    /// The terminal said a button went down on cell `on`: what a desktop can learn from, to
    /// tell [`Terminal::pointed_cell`] where the cells are.
    fn pressed(&mut self, on: Point, cell: (u16, u16)) {
        let _ = (on, cell);
    }

    /// Whether the size changed since the last call.
    fn take_resize(&mut self) -> bool;

    /// The same without forgetting it: the frame pacer cuts its sleep short on it.
    fn resize_pending(&self) -> bool;

    /// Stops taking input: another program is about to use the terminal.
    fn suspend(&mut self) {}

    /// Takes input again after [`suspend`](Self::suspend).
    fn resume(&mut self) {}

    /// `None` when the process environment is the terminal's own.
    fn identity(&self) -> Option<Identity> {
        None
    }

    /// Whether the far end is gone.
    fn closed(&self) -> bool {
        false
    }
}
