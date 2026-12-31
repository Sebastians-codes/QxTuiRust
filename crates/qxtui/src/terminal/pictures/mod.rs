//! Pictures and video, by the best way the terminal has.
//!
//! An app names a picture and paints cells that stand for it; how the pixels get there is
//! settled here, for each terminal and again whenever that changes: over buffers shared with
//! the terminal (Zemes, docs/PICTURE-PROTOCOL.md), as files or as text by kitty's protocol, or
//! as cells of two colours. docs/PICTURES.md §3 says why no app needs to know which.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::render::CellBuffer;
use crate::terminal::keys::{KITTY_FILE_QUERY_ID, KITTY_QUERY_ID, KeyParser, Reply};
use crate::terminal::presenter::GraphicsOut;
use crate::terminal::{Waker, caps};
use crate::{Color, Rect, Size};

mod blocks;
mod card;
pub mod cells;
mod deflate;
mod frames;
pub(in crate::terminal) mod kitty;
mod link;
pub mod memory;
pub mod message;
pub mod packets;
mod pixels;
pub(crate) mod png;
mod state;
mod work;

pub use card::{Card, CardFrame, CardFrames, CardRing, Target};
pub use frames::{Frame, Frames, Rows, Shown, Wait};
use memory::Files;
pub use state::Ask;
use state::State;
#[cfg(test)]
pub use state::cells::{Beat, Step};

/// The protocol's name, as programs ask for it and terminals answer.
pub const NAME: &str = "zemes";

/// How long the terminal has to say what it can before pictures are drawn as cells for now.
pub const GRACE: Duration = Duration::from_millis(100);

/// The order of a pixel's four bytes in memory. The fourth is alpha, not multiplied into the
/// others, or says nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bgrx,
    Bgra,
    Rgbx,
    Rgba,
}

impl Format {
    pub fn alpha(self) -> bool {
        matches!(self, Self::Bgra | Self::Rgba)
    }

    pub fn blue_first(self) -> bool {
        matches!(self, Self::Bgrx | Self::Bgra)
    }
}

/// The ways an app lets pictures go; all of them unless it says otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ways {
    /// Buffers shared with the terminal.
    pub shared: bool,
    /// Kitty's protocol, the pixels in files.
    pub files: bool,
    /// Kitty's protocol, the pixels as text.
    pub text: bool,
    /// Cells of two colours.
    pub blocks: bool,
}

impl Default for Ways {
    fn default() -> Self {
        Self { shared: true, files: true, text: true, blocks: true }
    }
}

/// How true pictures look in this terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Colors {
    Full,
    /// Each pixel is half a cell.
    Blocks,
    /// They don't show at all.
    None,
}

/// What an app may want to know before it shows something that moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Can {
    pub colors: Colors,
    /// The largest video that goes well.
    pub video: Size,
    /// How many of its frames a second.
    pub rate: u32,
}

/// A picture that stays as it is.
#[derive(Clone, Debug)]
pub enum Still {
    Png(Arc<[u8]>),
    Pixels { size: Size, format: Format, bytes: Arc<[u8]> },
}

impl Still {
    /// A PNG file's bytes.
    pub fn png(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::Png(bytes.into())
    }

    /// Pixels in rows from the top, four bytes each, nothing between the rows.
    ///
    /// # Panics
    /// When `bytes` is not of that length.
    pub fn pixels(size: Size, format: Format, bytes: impl Into<Arc<[u8]>>) -> Self {
        let bytes = bytes.into();
        assert_eq!(bytes.len(), size.w.max(0) as usize * size.h.max(0) as usize * 4);
        Self::Pixels { size, format, bytes }
    }

    /// The picture as [`Still::Pixels`], for a program that works on them: cuts a picture to
    /// size, say, or takes a colour from it. Pixels come back as they are.
    ///
    /// `None` for a PNG file that is too damaged to unpack, interlaced or of more than 67 million
    /// pixels (8192 x 8192). Checksums are not looked at: a damaged file that still unpacks gives
    /// wrong pixels. The whole file is unpacked, into four bytes a pixel, and that takes its time:
    /// not for the thread that draws.
    pub fn decoded(&self) -> Option<Self> {
        match self {
            Self::Png(file) => png::decode(file),
            Self::Pixels { .. } => Some(self.clone()),
        }
    }
}

struct Shared {
    state: Mutex<State>,
    /// The state's too: files are filled without its lock.
    files: Files,
    /// Who waits for a buffer, or for a frame to be wanted, sleeps on this.
    changed: Condvar,
}

impl Default for Shared {
    fn default() -> Self {
        let state = State::default();
        let files = state.files.clone();
        Self { state: Mutex::new(state), files, changed: Condvar::new() }
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `change` under the lock, then does what came of it and needs no lock.
    fn with<R>(self: &Arc<Self>, change: impl FnOnce(&mut State) -> R) -> R {
        let mut state = self.state();
        let result = change(&mut state);
        state.tidy();
        let work = !state.jobs.is_empty() && !state.working;
        state.working |= work;
        let stirred = std::mem::take(&mut state.stirred);
        let wake = std::mem::take(&mut state.wake);
        let waker = if wake { state.waker.clone() } else { None };
        drop(state);
        if stirred {
            self.changed.notify_all();
        }
        if let Some(waker) = waker {
            waker.wake();
        }
        if work {
            work::start(self);
        }
        result
    }

    /// Lets go of the lock until something changed or `limit` passed.
    fn sleep(&self, state: MutexGuard<'_, State>, limit: Option<Duration>) {
        match limit {
            Some(limit) => drop(self.changed.wait_timeout(state, limit)),
            None => drop(self.changed.wait(state)),
        }
    }
}

/// Nanoseconds on the clock both sides of a connection know.
pub fn monotonic() -> u64 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64
}

/// All pictures of one screen.
#[derive(Clone, Default)]
pub struct Pictures(Arc<Shared>);

impl Pictures {
    /// Limits the ways pictures go from here on.
    pub fn allow(&self, ways: Ways) {
        self.0.with(|state| {
            if state.ways != ways {
                state.ways = ways;
                state.choose_all();
            }
        });
    }

    /// Where the exchange about the screen's cells stands.
    #[cfg(test)]
    pub fn step(&self) -> Step {
        self.0.state().step()
    }

    /// What was heard of the screen's refreshes, and whether nobody sees it.
    #[cfg(test)]
    pub fn heard(&self) -> (Option<Beat>, bool) {
        self.0.state().heard()
    }

    /// How often the connection's thread has looked for something to do.
    #[cfg(test)]
    pub fn looks(&self) -> u32 {
        self.0.state().looks
    }

    /// Whether the screen itself may go over memory the terminal shares, where it does.
    pub fn allow_cells(&self, allowed: bool) {
        self.0.with(|state| state.allow_cells(allowed));
    }

    /// There is a terminal, which was just entered: asks what it can. `waker` is used when a
    /// picture's cells have to be painted again.
    pub fn connect(&self, output: GraphicsOut, waker: Waker, what: Ask) {
        self.0.with(|state| {
            state.output = Some(output);
            state.waker = Some(waker);
            state.ask_for(what);
        });
    }

    /// Another program is about to use the terminal.
    pub fn suspend(&self) {
        self.0.with(|state| {
            state.away = true;
            state.stirred = true;
            state.drop_cells();
            // whoever has the terminal then may read the answers
            state.owed.clear();
        });
    }

    /// The terminal was entered again. Unless it is the `same`, nothing known of it holds and it
    /// is asked `what` it can.
    pub fn entered(&self, same: bool, what: Ask) {
        self.0.with(|state| {
            state.away = false;
            state.forget_images();
            if !same {
                state.close_link();
                // that one never had them
                state.leaving.clear();
                state.owed.clear();
                state.ask_for(what);
            }
        });
    }

    /// Takes the terminal's answers from `parser`. `term_program` and `term` say what the
    /// terminal is where it doesn't itself.
    pub fn hear(&self, parser: &mut KeyParser, term_program: Option<&str>, term: Option<&str>) {
        while let Some(reply) = parser.take_reply() {
            self.0.with(|state| match reply {
                Reply::Image { id: KITTY_QUERY_ID, ok } => {
                    let name = parser.terminal_name();
                    state.said_kitty = ok && caps::kitty_graphics(name, term_program, term);
                }
                Reply::Image { id: KITTY_FILE_QUERY_ID, ok } => state.said_files = ok,
                Reply::Image { id: id @ kitty::FENCES.., .. } => state.passed(id),
                Reply::Image { id, ok } => state.answered(id, ok),
                Reply::Capability(value) => self.follow(state, &value),
                Reply::Attributes => state.answers_are_in(),
            });
        }
    }

    fn follow(&self, state: &mut State, value: &[u8]) {
        let Some(address) = link::Address::read(value) else { return };
        // asked twice it says the same twice
        let Some(session) = state.open_link(&address) else { return };
        let shared = self.0.clone();
        let thread = std::thread::Builder::new().name("qxtui-pictures".into());
        if thread.spawn(move || link::follow(&shared, &address, session)).is_err() {
            state.link_failed(session);
        }
    }

    /// The terminal took too long to answer: pictures go as if it had said no, until it does.
    pub fn give_up_waiting(&self) {
        self.0.with(State::settle);
    }

    /// Whether the terminal still has to say what it can.
    pub fn waiting(&self) -> bool {
        !self.0.state().settled
    }

    /// Swaps the pictures whose cells have to be painted again into `into`, which must be
    /// empty.
    pub fn take_news(&self, into: &mut Vec<u32>) {
        debug_assert!(into.is_empty());
        std::mem::swap(&mut self.0.state().news, into);
    }

    /// Adds a still picture and answers its id.
    pub fn still(&self, still: Still) -> u32 {
        self.0.with(|state| state.add(state::Source::Still(still)))
    }

    /// Adds a video of this size and answers its id, and where its frames go in.
    pub fn video(&self, size: Size, format: Format) -> (u32, Frames) {
        let size = Size::new(size.w.max(1), size.h.max(1));
        let id = self.0.with(|state| state.add(state::Source::Video { size, format }));
        (id, Frames::new(self.0.clone(), id, size, format))
    }

    /// The picture `id` is over. The terminal keeps it a moment longer, for the frame without
    /// its cells is yet to come.
    pub fn let_go(&self, id: u32) {
        self.0.with(|state| state.let_go(id));
    }

    /// Before a frame, whose time is `now`: takes images off the terminal that no cell shows any
    /// more, and has memory made for videos whose new size has rested. Answers when to do so
    /// again.
    pub fn look_after(&self, now: Duration) -> Option<Duration> {
        let state = self.0.state();
        if state.leaving.is_empty() && state.resting.is_empty() {
            return None;
        }
        drop(state);
        self.0.with(|state| {
            let clock = Instant::now();
            let rests = state.end_rests(clock).map(|until| now + (until - clock));
            state.clear_away(now).into_iter().chain(rests).min()
        })
    }

    /// Has the terminal's waker called once painting the picture `id` into `cells` shows it, which
    /// [`take_arrived`](Self::take_arrived) then says.
    pub fn tell_when_there(&self, id: u32, cells: Size) {
        self.0.with(|state| state.tell_when_there(id, cells));
    }

    pub fn is_there(&self, id: u32) -> bool {
        self.0.state().is_there(id)
    }

    /// Whether the terminal has it by its number, so that a shape can name it.
    pub fn is_shared(&self, id: u32) -> bool {
        self.0.state().is_shared(id)
    }

    pub fn take_arrived(&self) -> Vec<u32> {
        std::mem::take(&mut self.0.state().arrived)
    }

    pub fn can(&self) -> Can {
        self.0.state().can()
    }

    /// Writes the cells of picture `id` over `rect`, cut to `clip`; on `bg` where it lets
    /// something through or is not there yet.
    pub fn paint(&self, buffer: &mut CellBuffer, rect: Rect, id: u32, clip: Rect, bg: Color) {
        self.0.with(|state| state.paint(buffer, rect, id, clip, bg));
    }

    /// Says of the pictures that are `there` on the screen, in the order of their ids, whether
    /// their cells are faint; none are there once nothing dims it any more.
    pub fn dim(&self, there: &[(u32, bool)]) {
        self.0.with(|state| state.dim(there));
    }

    /// Takes every picture off the terminal: the app is done with it.
    pub fn close(&self) {
        self.0.with(State::close);
    }
}

#[cfg(test)]
pub(crate) mod tests;
