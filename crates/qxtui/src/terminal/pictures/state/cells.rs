//! What is known of the screen's cells in shared memory (docs/PICTURE-PROTOCOL.md, annex A):
//! whether the terminal takes them, the buffers it gave and which of those are free. The frame
//! loop writes the cells themselves (`../cells.rs`).

use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Question, State, next};
use crate::Size;
use crate::render::drawing::area;
use crate::render::shared::{Sheet, Texts};
use crate::terminal::pictures::kitty;
use crate::terminal::pictures::memory::Mapped;
use crate::terminal::pictures::message::{self, CELL, NEVER, OF_CELLS};
use crate::terminal::pictures::monotonic;
use crate::terminal::pictures::packets::{Packets, Sent};

/// The buffers asked for: one the terminal shows, one to write.
const BUFFERS: u32 = 2;

/// The most it may give.
const MOST: usize = 7;

/// How often on one connection the terminal may take the buffers back before frames are
/// printed for good.
const TAKEN_BACK: u8 = 3;

/// How the next frame gets to the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// As escape codes. `over_cells`: the terminal still shows cells from shared memory, and is
    /// to do so until its own screen has caught up. `lost`: its own screen holds something else
    /// than was printed there last.
    Print { over_cells: bool, lost: bool },
    /// Through this buffer of the ring. `whole`: nothing the terminal had before counts.
    Share { generation: u32, buffer: usize, whole: bool },
    /// Not before the terminal has said something, which wakes the loop.
    Wait,
}

/// What the loop times its frames by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// The terminal says nothing of it.
    Own,
    Screen(Beat),
    /// Nobody sees the screen.
    Hidden,
}

/// The refreshes of the screen the terminal is on, in nanoseconds of the clock that doesn't
/// jump: one it showed a frame at, and from each to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beat {
    pub at: u64,
    pub refresh: u64,
    /// How long before each of them the terminal takes what it shows then; 0: it doesn't say.
    pub lead: u64,
    /// How many frames were sent after the one it said last that it showed.
    pub unseen: u64,
}

impl Beat {
    /// What a refresh is taken for at least and at most, whatever the terminal says.
    const REFRESH: [u64; 2] = [1_000_000, 1_000_000_000];

    /// When a frame is to begin that follows one begun at `began`: at a refresh, so that it has
    /// all the time to the next. One that began between two of them counts for the nearer.
    pub fn after(self, began: u64) -> u64 {
        self.first(self.at % self.refresh, began.saturating_add(self.refresh / 2))
    }

    /// The first moment from `time` on that the terminal takes a frame at.
    pub fn taken_from(self, time: u64) -> u64 {
        self.first((self.at % self.refresh + self.ahead()) % self.refresh, time)
    }

    /// From a refresh to when the terminal takes what it shows at the next.
    pub fn ahead(self) -> u64 {
        self.refresh - self.lead % self.refresh
    }

    /// The first from `time` on of those that lie `rest` after a whole number of refreshes.
    fn first(self, rest: u64, time: u64) -> u64 {
        let since = (time % self.refresh + self.refresh - rest) % self.refresh;
        time.saturating_add((self.refresh - since) % self.refresh)
    }
}

/// Buffers for the screen, as they came.
pub struct Ring {
    pub generation: u32,
    pub sheet: Sheet,
    pub buffers: Vec<Mapped>,
    /// The store of texts all of them share, and what has been put there; none where the
    /// terminal's can't be used, and links then lead nowhere.
    pub store: Option<Mapped>,
    pub texts: Texts,
}

/// Where frames go.
#[derive(Default)]
pub enum Over {
    /// The terminal has yet to say.
    #[default]
    Nowhere,
    To(Arc<Packets>),
    /// To somebody who doesn't know of cells.
    Lacking,
}

#[derive(Clone, Copy, Default)]
enum Refused {
    #[default]
    No,
    At(Size),
    Always,
}

/// The ring the frame loop writes to.
#[derive(Clone, Copy)]
struct InUse {
    generation: u32,
    size: Size,
    count: usize,
    /// The frame in each buffer the terminal may be reading; 0 for one it is done with.
    taken: [u64; MOST],
    /// Bytes its area for drawings has.
    drawn: u32,
    /// The buffer of the last frame.
    last: Option<usize>,
}

/// How far the exchange has come, for tests that strike at each step of it.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The terminal has yet to say what it takes.
    Unsaid,
    /// It refused, or took its buffers back, or the app wants its screen printed.
    Printed,
    Asked,
    /// The buffers are there, and the loop doesn't know.
    Came,
    /// It has them, and no frame went that way.
    Unused,
    Shown,
    /// All of them are with the terminal.
    Full,
    /// The screen was printed in full, and the terminal has yet to say that it read that.
    Leaving,
}

#[cfg(test)]
impl Step {
    pub const COUNT: usize = 8;
}

#[derive(Default)]
pub struct Cells {
    /// The app wants its screen printed.
    off: bool,
    /// The terminal said hello and takes them.
    offered: bool,
    /// The one frames go to draws shapes, and drawings and free texts among them, and lets rows and
    /// shapes glide.
    shapes: bool,
    drawings: bool,
    texts: bool,
    glides: bool,
    /// Whether it paints masks, and lays pictures over the cells, and the size of its cells as it
    /// said it.
    masks: bool,
    overs: bool,
    among: bool,
    cell: Option<(u16, u16)>,
    over: Over,
    /// The last one asked for, on any connection.
    generation: u32,
    asked: Option<(Instant, Size)>,
    /// The bytes for drawings that were asked for then.
    asked_drawn: u32,
    /// The terminal takes drawings of any size (version 2).
    wide: bool,
    /// The most it has room for, where it gave less than was asked.
    most_drawn: Option<u32>,
    ring: Option<InUse>,
    /// What the loop has yet to fetch of it.
    came: Option<Ring>,
    refused: Refused,
    /// How often this terminal took the buffers back.
    gone: u8,
    /// The next frame can't count on one before it.
    whole: bool,
    /// The terminal shows cells, and nothing that is printed.
    shown: bool,
    /// The question behind a screen that was printed in full, and when it was asked: at its
    /// answer the cells go.
    leaving: Option<(u32, Instant)>,
    /// The terminal put the last cells it had on its own screen.
    copied: bool,
    /// It was told that all is printed there. One that hangs up may have done so before it read
    /// that, and have put its last cells over what was printed.
    told: bool,
    /// The loop has a frame it can't send yet.
    waits: bool,
    /// Something changed that the loop has to look at.
    due: bool,
    beat: Option<Beat>,
    /// The last frame that was sent, and the last one it said it showed.
    sent: u64,
    seen: u64,
    /// Nobody sees the screen.
    hidden: bool,
    /// The loop has something to draw once somebody does.
    held: bool,
}

impl Cells {
    /// What was known of the terminal goes; what the app wants, which numbers are used up and
    /// what is on the terminal's own screen stay.
    fn forget(&mut self) {
        let copied = self.copied || self.shown || self.told;
        *self = Self { off: self.off, generation: self.generation, copied, ..Self::default() };
    }

    /// A buffer the terminal doesn't have. The one of the last frame is what the next is
    /// compared with, so rather another.
    fn free(ring: InUse) -> Option<usize> {
        let free = (0..ring.count).filter(|&buffer| ring.taken[buffer] == 0);
        free.min_by_key(|&buffer| ring.last == Some(buffer))
    }
}

impl State {
    #[cfg(test)]
    pub fn step(&self) -> Step {
        let cells = &self.cells;
        match cells.ring {
            _ if matches!(cells.over, Over::Nowhere) => Step::Unsaid,
            _ if cells.leaving.is_some() => Step::Leaving,
            _ if cells.asked.is_some() => Step::Asked,
            _ if cells.came.is_some() => Step::Came,
            None => Step::Printed,
            Some(ring) if Cells::free(ring).is_none() => Step::Full,
            Some(_) if cells.shown => Step::Shown,
            Some(_) => Step::Unused,
        }
    }

    #[cfg(test)]
    pub fn heard(&self) -> (Option<Beat>, bool) {
        (self.cells.beat, self.cells.hidden)
    }

    pub fn allow_cells(&mut self, allowed: bool) {
        if std::mem::replace(&mut self.cells.off, !allowed) == allowed {
            if !allowed && !self.cells.shown {
                self.drop_cells();
            }
            self.look_at_cells();
        }
    }

    /// The loop is to run a frame.
    fn look_at_cells(&mut self) {
        self.cells.due = true;
        self.wake = true;
    }

    /// Whether the loop has to run a frame though nothing on the screen changed.
    pub fn cells_due(&self) -> bool {
        self.cells.due
    }

    /// The terminal said hello, and whether it takes cells. Until it names another connection
    /// frames go over the first.
    pub fn cells_offered(&mut self, session: u32, offered: bool) {
        if self.is_link(session) && offered {
            self.cells.offered = true;
            self.cells_go_first(session);
        }
    }

    /// Whether the terminal frames go to draws shapes.
    pub fn cells_shapes(&mut self, session: u32, drawn: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.shapes, drawn) != drawn {
            self.look_at_cells();
        }
    }

    /// Whether it draws drawings too.
    pub fn cells_drawings(&mut self, session: u32, drawn: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.drawings, drawn) != drawn {
            self.look_at_cells();
        }
    }

    /// The version the terminal spoke: over the first connection, which gives the buffers,
    /// and over the one frames go to, which reads them.
    pub fn cells_version(&mut self, session: u32, version: u16, first: bool) {
        if !self.is_link(session) {
            return;
        }
        let wide = version >= 2 && (first || self.cells.wide);
        if std::mem::replace(&mut self.cells.wide, wide) != wide {
            self.look_at_cells();
        }
    }

    /// Whether buffers take version 2's lists.
    pub fn cells_wide(&self) -> bool {
        self.cells.wide
    }

    /// Bytes of lists a drawing may have to be drawn sharp. A terminal of version 1 draws what
    /// it has room for of any.
    pub fn cells_room(&self) -> usize {
        match self.cells.wide {
            true => self.cells.most_drawn.unwrap_or(area::MOST) as usize,
            false => usize::MAX,
        }
    }

    /// Whether it draws free texts too.
    pub fn cells_texts(&mut self, session: u32, drawn: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.texts, drawn) != drawn {
            self.look_at_cells();
        }
    }

    /// Whether it lets rows and shapes glide too.
    pub fn cells_glides(&mut self, session: u32, glides: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.glides, glides) != glides {
            self.look_at_cells();
        }
    }

    /// Whether it paints masks too.
    pub fn cells_masks(&mut self, session: u32, painted: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.masks, painted) != painted {
            self.look_at_cells();
        }
    }

    /// Whether it lays pictures over the cells too.
    pub fn cells_overs(&mut self, session: u32, laid: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.overs, laid) != laid {
            self.look_at_cells();
        }
    }

    /// Whether it paints pictures among the shapes too.
    pub fn cells_among(&mut self, session: u32, painted: bool) {
        if self.is_link(session) && std::mem::replace(&mut self.cells.among, painted) != painted {
            self.look_at_cells();
        }
    }

    /// How large it says its cells are.
    pub fn cells_sized(&mut self, session: u32, width: u32, height: u32) {
        // a cell too large for a record's numbers is one no mask is made for
        let size = u16::try_from(width).ok().zip(u16::try_from(height).ok());
        let size = size.filter(|&(width, height)| width > 0 && height > 0);
        if self.is_link(session) && std::mem::replace(&mut self.cells.cell, size) != size {
            self.look_at_cells();
        }
    }

    /// The size of a cell of the terminal that what goes out from here on goes to, in its
    /// display's pixels.
    pub fn cells_size(&self) -> Option<(u16, u16)> {
        self.cells.cell
    }

    /// The same where it paints masks: what they are to be made for.
    pub fn cells_mask_size(&self) -> Option<(u16, u16)> {
        self.cells.cell.filter(|_| self.cells.masks && self.cells_draw_shapes())
    }

    /// The same where it lays pictures over the cells: what their places are to be counted with.
    pub fn cells_over_size(&self) -> Option<(u16, u16)> {
        self.cells.cell.filter(|_| self.cells.overs && self.cells_draw_shapes())
    }

    /// Whether what goes out from here on goes to a terminal that paints pictures among the
    /// shapes.
    pub fn cells_show_among(&self) -> bool {
        self.cells.among && self.cells_draw_shapes()
    }

    /// Whether what goes out from here on goes to a terminal that draws free texts.
    pub fn cells_draw_texts(&self) -> bool {
        self.cells.texts && self.cells_draw_shapes()
    }

    /// Whether what goes out from here on goes to a terminal that draws drawings.
    pub fn cells_draw_drawings(&self) -> bool {
        self.cells.drawings && self.cells_draw_shapes()
    }

    /// Whether what goes out from here on goes to a terminal that lets rows and shapes glide.
    pub fn cells_glide(&self) -> bool {
        self.cells.glides && self.cells_draw_shapes()
    }

    /// Whether what goes out from here on goes to a terminal that draws shapes.
    pub fn cells_draw_shapes(&self) -> bool {
        let cells = &self.cells;
        cells.shapes
            && cells.offered
            && !cells.off
            && !matches!(cells.refused, Refused::Always)
            && !matches!(cells.over, Over::Lacking)
    }

    /// Frames go over the first connection: no other is there now.
    pub fn cells_go_first(&mut self, session: u32) {
        let link = self.link.as_ref().filter(|link| link.session == session);
        if let Some(first) = link.and_then(|link| link.first.clone()) {
            self.cells_go(session, Over::To(first));
        }
    }

    /// Frames go over another connection from here on. Whoever is at its end has none yet.
    pub fn cells_go(&mut self, session: u32, over: Over) {
        if !self.is_link(session) || !self.cells.offered {
            return;
        }
        let cells = &mut self.cells;
        if let Some(ring) = &mut cells.ring {
            ring.taken = [0; MOST];
        }
        // the window that comes says so if nobody sees it either
        cells.hidden &= !matches!(over, Over::Nowhere);
        cells.cell = None;
        (cells.over, cells.whole) = (over, true);
        self.look_at_cells();
    }

    /// The terminal showed a frame, or the screen can be seen again. It wakes nobody who has
    /// nothing to draw: when frames follow, the loop asks for the pace itself.
    pub fn cells_next(&mut self, frame: u64, at: u64, refresh: u32, lead: u32) {
        let cells = &mut self.cells;
        // by the word itself it is known when frames were shown, not when they are taken
        let (at, lead) = if at == 0 { (monotonic(), 0) } else { (at, lead) };
        // 0 is not known, and the rate known before may be another screen's
        cells.beat = (refresh > 0).then(|| Beat {
            at,
            refresh: u64::from(refresh).clamp(Beat::REFRESH[0], Beat::REFRESH[1]),
            lead: lead.into(),
            unseen: 0,
        });
        cells.seen = frame;
        cells.hidden = false;
        if std::mem::take(&mut cells.held) {
            self.look_at_cells();
        }
    }

    pub fn cells_hidden(&mut self) {
        self.cells.hidden = true;
    }

    /// Whether the screen shows cells of the app, and nobody sees them.
    pub fn cells_unseen(&self) -> bool {
        self.cells.shown && self.cells.leaving.is_none() && self.cells.hidden
    }

    /// What the loop times its next frame by. `waits`: it has one to make, and is woken when a
    /// screen that is hidden now can be seen.
    pub fn pace_of_cells(&mut self, waits: bool) -> Pace {
        let cells = &mut self.cells;
        let shown = cells.shown && cells.leaving.is_none();
        cells.held = waits && shown && cells.hidden;
        match cells.beat {
            _ if !shown => Pace::Own,
            _ if cells.hidden => Pace::Hidden,
            Some(beat) => {
                Pace::Screen(Beat { unseen: cells.sent.saturating_sub(cells.seen), ..beat })
            }
            None => Pace::Own,
        }
    }

    /// Says something of the screen's buffers, which is said over the first connection alone.
    fn say_of_cells(&mut self, message: &[u8]) {
        if let Some(first) = self.link.as_ref().and_then(|link| link.first.as_ref()) {
            self.link_broken |= first.say(message, &[]) == Sent::Full;
        }
    }

    /// How a frame of `size` goes to the terminal. Asks for buffers of that size where there
    /// are none.
    /// `drawn`: the bytes the drawings of this frame take in a buffer.
    pub fn way_of_cells(&mut self, size: Size, drawn: usize) -> Next {
        let cells = &mut self.cells;
        (cells.due, cells.waits) = (false, false);
        let refused = match cells.refused {
            Refused::No => false,
            Refused::At(refused) => refused == size,
            Refused::Always => true,
        };
        let lacking = matches!(cells.over, Over::Lacking);
        if cells.off || !cells.offered || refused || lacking || self.away {
            let lost = std::mem::take(&mut cells.copied);
            return Next::Print { over_cells: cells.shown, lost };
        }
        let most = cells.most_drawn.unwrap_or(area::MOST);
        let drawn = u32::try_from(drawn).unwrap_or(u32::MAX).min(most);
        let grows = cells.wide && cells.drawings && drawn > area::LEAST;
        // room for it to grow into, so that one that does by a few asks for nothing
        let wanted = if grows { drawn.next_power_of_two().min(most) } else { 0 };
        let fits = cells.ring.filter(|ring| ring.size == size && !(grows && drawn > ring.drawn));
        if let (Over::To(_), None, Some(ring)) = (&cells.over, cells.asked, fits)
            && let Some(buffer) = Cells::free(ring)
        {
            return Next::Share { generation: ring.generation, buffer, whole: cells.whole };
        }
        if fits.is_none() && cells.asked.is_none() {
            self.ask_for_cells(size, wanted);
        }
        if self.cells.shown {
            // the frame before stays up meanwhile
            self.cells.waits = true;
            return Next::Wait;
        }
        let lost = std::mem::take(&mut self.cells.copied);
        Next::Print { over_cells: false, lost }
    }

    fn ask_for_cells(&mut self, size: Size, drawn: u32) {
        let cells = &mut self.cells;
        cells.generation += 1;
        (cells.asked, cells.asked_drawn) = (Some((Instant::now(), size)), drawn);
        // the answer to a question from before must not take the new buffers away
        cells.leaving = None;
        let message = message::cells(cells.generation, size, BUFFERS, drawn);
        self.say_of_cells(&message);
        self.watch_the_time();
    }

    /// Has the link's thread look how long an answer takes.
    fn watch_the_time(&self) {
        if let Some(asked) = self.link.as_ref().and_then(|link| link.asked.as_ref()) {
            asked.wake();
        }
    }

    /// The buffers that came since the last call.
    pub fn take_cells(&mut self) -> Option<Ring> {
        self.cells.came.take()
    }

    pub fn cells_came(&mut self, came: &message::Ring, attached: &mut Vec<OwnedFd>) {
        if came.generation != self.cells.generation {
            return;
        }
        let Some((_, size)) = self.cells.asked.take() else { return };
        match ring(came, size, attached) {
            Some(ring) => {
                let (generation, count) = (ring.generation, ring.buffers.len());
                let drawn = came.drawn;
                if drawn < self.cells.asked_drawn {
                    self.cells.most_drawn = Some(drawn.max(area::LEAST));
                }
                let taken = [0; MOST];
                let in_use = InUse { generation, size, count, taken, drawn, last: None };
                self.cells.ring = Some(in_use);
                (self.cells.came, self.cells.whole) = (Some(ring), true);
            }
            // whatever else it gives would be no better
            None => self.cells.refused = Refused::Always,
        }
        self.look_at_cells();
    }

    pub fn cells_refused(&mut self, generation: u32, why: u32) {
        if generation == self.cells.generation
            && let Some((_, size)) = self.cells.asked.take()
        {
            // more for drawings than it has: do with what there was, and at another size
            // that may be too much still, so never ask for the same again
            if self.cells.asked_drawn > area::LEAST {
                let had = self.cells.ring.map_or(0, |ring| ring.drawn);
                let most = had.min(self.cells.asked_drawn / 2);
                self.cells.most_drawn = Some(most.max(area::LEAST));
                return self.look_at_cells();
            }
            let never = NEVER.contains(&why);
            self.cells.refused = if never { Refused::Always } else { Refused::At(size) };
            self.look_at_cells();
        }
    }

    /// The store of texts of these buffers has no room left: others are asked for, with a new
    /// one. The last frame stays up meanwhile.
    pub fn cells_full(&mut self, generation: u32) {
        let cells = &mut self.cells;
        if cells.ring.take_if(|ring| ring.generation == generation).is_some() {
            cells.came = None;
            self.look_at_cells();
        }
    }

    pub fn cells_gone(&mut self, generation: u32) {
        let cells = &mut self.cells;
        if cells.ring.take_if(|ring| ring.generation == generation).is_some() {
            (cells.came, cells.beat) = (None, None);
            cells.gone += 1;
            if cells.gone >= TAKEN_BACK {
                cells.refused = Refused::Always;
            }
            self.look_at_cells();
        }
    }

    pub fn cells_freed(&mut self, generation: u32, buffer: u32, frame: u64) {
        let cells = &mut self.cells;
        // frames told to two connections are given back twice: a buffer may hold a later one
        if let Some(ring) = cells.ring.as_mut().filter(|ring| ring.generation == generation)
            && let Some(taken) = ring.taken.get_mut(buffer as usize).filter(|of| **of == frame)
        {
            *taken = 0;
            if cells.waits {
                self.look_at_cells();
            }
        }
    }

    /// Goes on without answers that don't come. Answers when to look again.
    pub(super) fn cells_overdue(&mut self, now: Instant, limit: Duration) -> Option<Instant> {
        if let Some((question, _)) = self.cells.leaving.filter(|&(_, at)| at + limit <= now) {
            // somebody else read it: better a screen that catches up than one that stands still.
            // The question stays owed, or an answer that is only late would count for the next
            // one; where none comes, each later way back takes this long
            self.cells_caught_up(question);
        }
        if let Some((_, size)) = self.cells.asked.take_if(|&mut (at, _)| at + limit <= now) {
            self.cells.refused = Refused::At(size);
            self.look_at_cells();
        }
        // never both: who asks for buffers doesn't leave
        let since = self.cells.leaving.map(|(_, at)| at).or(self.cells.asked.map(|(at, _)| at));
        since.map(|at| at + limit)
    }

    /// Tells the terminal of a frame that lies whole in its buffer. False when it had to be for
    /// somebody else by now: then it is still to be sent.
    pub fn cells_written(&mut self, screen: message::Screen) -> bool {
        let sent = self.send_cells(screen);
        // whoever hung up meanwhile goes by what is in the buffers
        self.cells.copied |= !sent;
        sent
    }

    fn send_cells(&mut self, mut screen: message::Screen) -> bool {
        let cells = &mut self.cells;
        let ring = cells.ring.as_mut().filter(|ring| ring.generation == screen.generation);
        let (Some(ring), Over::To(over)) = (ring, &cells.over) else { return false };
        if cells.whole {
            (screen.runs, screen.moved) = (None, None);
        }
        match over.say(&message::frame(&screen), &[]) {
            Sent::Yes => {}
            Sent::Full => {
                // it has not looked for longer than any frame waits
                self.link_broken = true;
                return false;
            }
            Sent::Over => return false,
        }
        ring.taken[screen.buffer as usize] = screen.frame;
        ring.last = Some(screen.buffer as usize);
        cells.sent = screen.frame;
        (cells.shown, cells.whole, cells.leaving) = (true, false, None);
        true
    }

    /// All of the screen is printed: once the terminal has read it, it is to show that.
    pub fn cells_printed(&mut self) {
        let Some(output) = self.output.as_ref().filter(|_| self.cells.shown) else { return };
        let question = next(&mut self.serials);
        self.owed.push_back(Question::Printed(question));
        self.cells.leaving = Some((question, Instant::now()));
        output.control(kitty::ATTRIBUTES);
        self.watch_the_time();
    }

    /// The terminal has read what stood before the question.
    pub(super) fn cells_caught_up(&mut self, question: u32) {
        if self.cells.leaving.is_some_and(|(newest, _)| newest == question) {
            self.say_of_cells(&message::drop_cells(true));
            self.cells.told = true;
            let waits = self.cells.waits;
            self.leave_cells();
            if waits {
                // for a buffer that is gone now
                self.look_at_cells();
            }
        }
    }

    /// Another program gets the terminal: it goes on from the last frame.
    pub fn drop_cells(&mut self) {
        if self.cells.shown || self.cells.asked.is_some() || self.cells.ring.is_some() {
            self.say_of_cells(&message::drop_cells(false));
        }
        self.cells.copied |= self.cells.shown;
        self.leave_cells();
    }

    fn leave_cells(&mut self) {
        let cells = &mut self.cells;
        (cells.asked, cells.ring, cells.came) = (None, None, None);
        (cells.shown, cells.leaving, cells.waits) = (false, None, false);
        cells.beat = None;
    }

    /// There is no connection any more, and what went over it is printed.
    pub(super) fn cells_over(&mut self) {
        self.cells.forget();
        if self.cells.copied {
            self.look_at_cells();
        }
    }
}

/// The ring that `came` for a screen of `size`; `None` for one that can't be true.
fn ring(came: &message::Ring, size: Size, attached: &mut Vec<OwnedFd>) -> Option<Ring> {
    // the last is for texts that no cell has room for
    let store = attached.pop()?;
    let mut sheet = Sheet::new(size, came.offset, came.stride)?;
    if came.records > 0 {
        sheet = sheet.with_shapes(came.area, came.records)?;
    }
    if came.drawn > 0 {
        sheet = sheet.with_drawings(came.drawings, came.drawn)?;
    }
    let len = sheet.needed() * 4;
    let good = came.kind == OF_CELLS
        && came.format == CELL
        && (came.width, came.height) == (size.w as u32, size.h as u32)
        && (2..=MOST).contains(&attached.len())
        && len as u64 <= came.size;
    if !good {
        return None;
    }
    let buffers: Option<_> = attached.drain(..).map(|fd| Mapped::sealed(fd, len).ok()).collect();
    let store = usize::try_from(came.texts).ok().and_then(|len| Mapped::sealed(store, len).ok());
    let texts = Texts::default();
    Some(Ring { generation: came.generation, sheet, buffers: buffers?, store, texts })
}
