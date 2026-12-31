//! What is known of the terminal and of each picture, and which way each one goes. Everything
//! here runs under one lock and only keeps books: pixels are moved outside it, by the thread
//! that draws a video or by the worker (`work.rs`).

use std::collections::{HashMap, VecDeque};
use std::os::fd::{BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::card::CardRing;
use super::kitty::{self, Body, Image, Pixels};
use super::link::Address;
use super::memory::{Files, Mapped, NamedFile};
use super::message::{self, AR24, Card, MEMORY, NEVER, ON_CARD, PLAIN, Told, Wanted, XR24};
use super::packets::{Packets, Sent};
use super::pixels::{Held, Memory};
use super::{Can, Colors, Format, Shown, Still, Ways, blocks};
use crate::render::{Cell, CellBuffer, image};
use crate::terminal::Waker;
use crate::terminal::presenter::{GraphicsOut, Queued};
use crate::{Color, Rect, Size};

pub mod cells;

use cells::Cells;

/// A size that follows another within this time has to rest as long before buffers of it are made:
/// a window dragged by its edge would have them made at every step.
const REST: Duration = Duration::from_millis(100);

/// The largest video that goes as text, and as cells: more would only take longer.
const TEXT: Size = Size::new(960, 540);
const BLOCKS: Size = Size::new(640, 360);

/// The buffers of a ring made here.
const RING: usize = 3;

/// So many refusals in a row, or one try without any answer, and the terminal is not asked to
/// put new pixels in an image's place again.
const GIVEN_UP: u8 = 2;

/// How a picture gets to the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    /// The terminal has not said yet what it can.
    #[default]
    Waiting,
    Shared,
    Files,
    Text,
    Blocks,
    Nothing,
}

impl Way {
    pub fn kitty(self) -> bool {
        matches!(self, Self::Files | Self::Text)
    }

    /// How many frames may be on their way to the terminal without an answer: as many as can
    /// be, and when a new one is worth drawing.
    fn unanswered(self) -> (usize, usize) {
        if self == Self::Text { (2, 2) } else { (RING, 1) }
    }

    /// How long an answer may take before the frame counts as lost.
    fn patience(self) -> Duration {
        Duration::from_secs(if self == Self::Text { 5 } else { 1 })
    }

    /// The size a video of `size` is drawn at.
    fn fit(self, size: Size) -> Size {
        let most = match self {
            Self::Text => TEXT,
            Self::Blocks => BLOCKS,
            _ => return size,
        };
        let (w, h) = (i64::from(size.w), i64::from(size.h));
        let (mw, mh) = (i64::from(most.w), i64::from(most.h));
        if w <= mw && h <= mh {
            size
        } else if w * mh >= h * mw {
            Size::new(most.w, (h * mw / w).max(1) as i32)
        } else {
            Size::new((w * mh / h).max(1) as i32, most.h)
        }
    }
}

pub enum Source {
    Still(Still),
    Video { size: Size, format: Format },
}

/// Buffers to draw a video into.
pub struct Ring {
    /// Unlike any other ring's.
    pub serial: u32,
    pub size: Size,
    pub stride: usize,
    /// The generation the terminal made; `None` for memory of our own.
    pub shared: Option<u32>,
    /// The buffers themselves where they lie on a card; the slots have no memory then.
    card: Option<Arc<CardRing>>,
    pub slots: Vec<Slot>,
}

#[derive(Default)]
pub struct Slot {
    /// Out while it is drawn into.
    pub memory: Option<Arc<Memory>>,
    /// The frame in it; 0: none whole.
    pub frame: u64,
    /// The terminal may be reading it.
    pub taken: bool,
}

/// An image sent the kitty way whose answer is still to come.
struct Sending {
    frame: u64,
    size: Size,
    pixels: Pixels,
    file: Option<NamedFile>,
    /// It only replaced pixels.
    again: bool,
    at: Instant,
    /// The question asked right before it, until that is answered.
    fence: Option<u32>,
    /// Nobody waits for its answer any more. It may still come, and must not be taken for that
    /// of a later one.
    lost: bool,
}

/// Buffers the terminal was asked for.
#[derive(Clone, Copy)]
struct Asked {
    at: Instant,
    size: Size,
    on_card: bool,
}

/// Whether to ask for buffers on the card that draws a picture, rather than for memory.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OnCard {
    #[default]
    Yes,
    NotAtThisSize,
    /// Not in this terminal.
    Never,
}

pub struct Picture {
    pub source: Source,
    /// As the app wants it.
    size: Size,
    resized: Option<Instant>,
    /// Buffers of this size are not made before it has rested.
    rests: bool,
    pub way: Way,
    /// Raised whenever what was begun before no longer fits.
    pub serial: u32,
    pub ring: Option<Ring>,
    /// The newest frame, or a still's pixels once they are known.
    pub last: Option<Held>,
    /// Its number.
    pub frame: u64,
    /// The terminal does not have `last` by the way that is used now.
    pub unsent: bool,
    /// Columns and rows it covers.
    cells: Option<Size>,
    /// The terminal showed the last frame, or never had one.
    seen: bool,
    /// How far the terminal is with the first frame of a picture it shares.
    first: First,
    hidden: bool,
    shown: Option<Shown>,
    /// Its cells are faint: it lies below a layer that dims.
    dimmed: bool,
    /// It goes to the terminal at half its strength, which does not see to that by the cells.
    pub faint: bool,

    /// The last one asked for: the ring in use may still be an earlier one.
    pub generation: u32,
    asked: Option<Asked>,
    refused: bool,
    /// The app draws it with this card.
    card: Option<Card>,
    on_card: OnCard,
    /// How often in a row its buffers were taken away.
    gone: u8,

    sending: VecDeque<Sending>,
    /// Files the terminal has read, to be filled again.
    pub spare: Vec<NamedFile>,
    /// The size of the image the terminal is known to have, and what its pixels came as: those
    /// of another kind can't take their place, for they may have no room for what is clear.
    known: Option<(Size, Pixels)>,
    failures: u8,
    no_files: bool,
    no_text: bool,
    /// A PNG file that can't be read here.
    unreadable: bool,
}

/// Cells go another way to the terminal than the word of a shared frame, and may be there before
/// it: until the terminal has taken a first frame in, they show nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum First {
    Unsent,
    Sent(Instant),
    Taken,
}

/// How long a terminal may be silent about a picture's first frame before it counts as taken: one
/// that reads the buffer itself gives it back only for the next.
const SILENT: Duration = Duration::from_millis(100);

/// How long the image of a picture that was let go stays in the terminal: the frame that paints
/// over its cells may go another way than the word that deletes it, and come after it.
const LINGER: Duration = Duration::from_millis(100);

/// The image of a picture that was let go.
pub struct Leaving {
    id: u32,
    way: Way,
    /// Not known before the next frame.
    until: Option<Duration>,
}

/// The buffers are not of the size the app wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outgrown {
    /// What the next ones will be of.
    pub size: Size,
    /// They are on their way.
    pub soon: bool,
}

/// What a frame is drawn into.
pub struct Begun {
    pub way: Way,
    pub serial: u32,
    pub index: usize,
    pub memory: Arc<Memory>,
    pub size: Size,
    pub stride: usize,
    pub age: u32,
    /// The number [`Begun::age`] counts back from.
    #[cfg(test)]
    pub next: u64,
    pub file: Option<NamedFile>,
    /// What is made of it for the terminal is to be of half its strength.
    pub faint: bool,
}

/// A frame ready to be shown.
pub struct Done<'a> {
    pub serial: u32,
    pub index: usize,
    pub held: Held,
    /// When drawing it began, on the monotonic clock.
    pub began: u64,
    pub changed: &'a [Rect],
    pub made: Made,
    /// That is of half its strength.
    pub faint: bool,
}

/// A frame as the kitty ways send it.
pub enum Made {
    Nothing,
    /// With the file its pixels lie in.
    Image(Body, Option<NamedFile>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ready {
    Yes,
    No,
    Hidden,
    Over,
}

/// What the terminal at the other end of a connection does.
#[derive(Clone, Copy, Debug)]
pub struct Does {
    pub longest: Size,
    /// It says when a frame was shown.
    pub paced: bool,
    /// It gives buffers on its card.
    pub cards: bool,
    /// It takes frames a card still draws.
    pub fences: bool,
    /// It shows a picture at half its strength where its cells are faint.
    pub dims: bool,
    /// The card that shows the pictures.
    pub card: Option<u64>,
}

enum Stage {
    /// Not a word yet, or only that pictures go elsewhere.
    Opening,
    Ready(Arc<Packets>, Does),
    /// The terminal will say where to go on.
    Between,
    /// It has nobody to show pictures to.
    Unwatched,
    /// It owes an answer: other ways are used.
    Silent,
}

/// What a terminal is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Nothing,
    /// Whether it has Zemes, for the screen itself.
    Link,
    /// All that pictures can go by as well.
    All,
}

/// What the terminal's next answer to the question every terminal knows is about: they come in
/// the order the questions went.
pub enum Question {
    /// What it can.
    Can,
    /// Whether it has read the screen that was printed before this one.
    Printed(u32),
}

struct Link {
    session: u32,
    to: Address,
    first: Option<Arc<Packets>>,
    /// Wakes its thread, which sleeps for good while the terminal owes no answer.
    asked: Option<Waker>,
    stage: Stage,
}

pub struct State {
    pub ways: Ways,
    pub output: Option<GraphicsOut>,
    pub waker: Option<Waker>,
    /// Another program has the terminal.
    pub away: bool,
    closed: bool,

    /// The terminal said what it can, or took too long.
    pub settled: bool,
    answers_in: bool,
    pub said_kitty: bool,
    pub said_files: bool,
    pub files: Files,
    /// The file it was asked to read.
    probe: Option<NamedFile>,
    link: Option<Link>,
    /// Something could not be sent over the link.
    link_broken: bool,
    /// What the terminal last said of [`Does::dims`], for as long as there is a link.
    dims: bool,
    /// How often in a row the terminal did not take pixels for an image it has; from
    /// `GIVEN_UP` on images are always sent whole.
    not_replaced: u8,
    pub owed: VecDeque<Question>,
    #[cfg(test)]
    pub looks: u32,
    cells: Cells,

    pictures: HashMap<u32, Picture>,
    last_id: u32,
    serials: u32,
    sessions: u32,

    /// Pictures whose cells have to be painted again.
    pub news: Vec<u32>,
    /// Pictures somebody waits for, until painting them shows them, and those it does by now.
    awaited: Vec<u32>,
    pub arrived: Vec<u32>,
    pub leaving: Vec<Leaving>,
    /// Pictures whose size may have to rest.
    pub resting: Vec<u32>,
    pub wake: bool,
    /// Something changed that a waiting thread may want to know.
    pub stirred: bool,
    /// Pictures for the worker to look at.
    pub jobs: VecDeque<u32>,
    pub working: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            ways: Ways::default(),
            output: None,
            waker: None,
            away: false,
            closed: false,
            settled: true,
            answers_in: true,
            said_kitty: false,
            said_files: false,
            files: Files::default(),
            probe: None,
            link: None,
            link_broken: false,
            dims: false,
            not_replaced: 0,
            owed: VecDeque::new(),
            #[cfg(test)]
            looks: 0,
            cells: Cells::default(),
            pictures: HashMap::new(),
            // apps that share a screen, one started from the other, share its ids too
            last_id: 0x100 + std::process::id().wrapping_mul(0x9E37_79B1) % 0xF0_0000,
            serials: 0,
            sessions: 0,
            news: Vec::new(),
            awaited: Vec::new(),
            arrived: Vec::new(),
            leaving: Vec::new(),
            resting: Vec::new(),
            wake: false,
            stirred: false,
            jobs: VecDeque::new(),
            working: false,
        }
    }
}

impl State {
    // ---- the terminal ------------------------------------------------------------------

    /// Asks a terminal nothing is known of.
    pub fn ask_for(&mut self, what: Ask) {
        match what {
            Ask::Nothing => {}
            Ask::Link => self.ask_for_link(),
            Ask::All => self.ask(),
        }
    }

    /// Asks the terminal whether it has Zemes, by which more goes than pictures.
    pub fn ask_for_link(&mut self) {
        if let Some(output) = self.output.as_ref().filter(|_| self.link.is_none()) {
            output.control(&kitty::ask_for_link());
        }
    }

    /// Asks the terminal what it can. Until it has said so no picture is sent.
    pub fn ask(&mut self) {
        self.ask_for_link();
        let Some(output) = &self.output else { return };
        if self.probe.is_none() {
            self.probe = self.files.make(3).ok();
        }
        output.control(&kitty::questions(self.probe.as_ref().map(NamedFile::path)));
        self.owed.push_back(Question::Can);
        (self.settled, self.answers_in) = (false, false);
        (self.said_kitty, self.said_files) = (false, false);
        self.not_replaced = 0;
        self.choose_all();
    }

    /// What was asked before one of the questions that every terminal answers has its answer now,
    /// or never gets one.
    pub fn answers_are_in(&mut self) {
        if let Some(Question::Printed(question)) = self.owed.pop_front() {
            self.cells_caught_up(question);
            return;
        }
        self.answers_in = true;
        self.probe = None;
        self.settle_if_known();
    }

    fn settle_if_known(&mut self) {
        let opening = matches!(self.link, Some(Link { stage: Stage::Opening, .. }));
        if self.answers_in && !opening {
            self.settled = true;
        }
        self.choose_all();
    }

    /// Goes on with what is known by now.
    pub fn settle(&mut self) {
        self.settled = true;
        self.choose_all();
    }

    /// The terminal lost its images: another program had it, or it is another one.
    pub fn forget_images(&mut self) {
        for (&id, p) in &mut self.pictures {
            if p.way.kitty() {
                p.forget();
                p.serial = next(&mut self.serials);
                self.jobs.push_back(id);
            }
            (p.no_files, p.no_text) = (false, false);
            // its cells say how large it is, once they are painted
            p.cells = None;
            self.news.push(id);
        }
        self.stirred = true;
    }

    // ---- the link ----------------------------------------------------------------------

    /// `None` when there is one to this address.
    pub fn open_link(&mut self, to: &Address) -> Option<u32> {
        if self.link.as_ref().is_some_and(|link| link.to == *to) {
            return None;
        }
        self.close_link();
        let session = next(&mut self.sessions);
        let (to, stage) = (to.clone(), Stage::Opening);
        self.link = Some(Link { session, to, first: None, asked: None, stage });
        Some(session)
    }

    pub fn close_link(&mut self) {
        if let Some(link) = self.link.take() {
            // its thread sees that and ends
            if let Some(first) = &link.first {
                first.hang_up();
            }
            if let Stage::Ready(over, _) = &link.stage {
                over.hang_up();
            }
            self.cells_over();
            self.terminal_dims(false);
        }
    }

    pub fn is_link(&self, session: u32) -> bool {
        self.link.as_ref().is_some_and(|link| link.session == session)
    }

    fn stage(&mut self, session: u32) -> Option<&mut Stage> {
        self.link.as_mut().filter(|link| link.session == session).map(|link| &mut link.stage)
    }

    /// Whether it is still wanted.
    pub fn link_opened(&mut self, session: u32, first: &Arc<Packets>, asked: Waker) -> bool {
        match &mut self.link {
            Some(link) if link.session == session => {
                (link.first, link.asked) = (Some(first.clone()), Some(asked));
                true
            }
            _ => false,
        }
    }

    /// Pictures can go over `over` now; none has yet.
    pub fn link_ready(&mut self, session: u32, over: &Arc<Packets>, does: Does) {
        let Some(stage) = self.stage(session) else { return };
        *stage = Stage::Ready(over.clone(), does);
        self.terminal_dims(does.dims);
        for p in self.pictures.values_mut() {
            (p.refused, p.on_card, p.gone) = (false, OnCard::Yes, 0);
        }
        for id in self.shared() {
            self.drop_ring(id);
            self.want_buffers(id);
        }
        self.settle_if_known();
    }

    /// The connection pictures went over is gone; the terminal is about to say what is next.
    pub fn link_between(&mut self, session: u32) {
        let Some(stage) = self.stage(session) else { return };
        if !matches!(stage, Stage::Opening | Stage::Silent) {
            *stage = Stage::Between;
            for id in self.shared() {
                self.drop_ring(id);
            }
        }
    }

    pub fn nobody_looks(&mut self, session: u32) {
        let Some(stage) = self.stage(session) else { return };
        *stage = Stage::Unwatched;
        for id in self.shared() {
            self.drop_ring(id);
        }
        self.settle_if_known();
        self.hidden(0);
    }

    /// It did not say what is next.
    pub fn link_silent(&mut self, session: u32) {
        let Some(stage) = self.stage(session) else { return };
        *stage = Stage::Silent;
        self.settle_if_known();
    }

    pub fn link_failed(&mut self, session: u32) {
        if self.is_link(session) {
            self.close_link();
            self.settle_if_known();
        }
    }

    fn shared(&self) -> Vec<u32> {
        let shared = self.pictures.iter().filter(|(_, p)| p.way == Way::Shared);
        shared.map(|(&id, _)| id).collect()
    }

    /// Its frames are on their way nowhere: what comes next starts over.
    fn drop_ring(&mut self, id: u32) {
        let p = self.pictures.get_mut(&id).expect("a picture");
        p.serial = next(&mut self.serials);
        (p.ring, p.asked) = (None, None);
        (p.hidden, p.seen, p.unsent) = (false, true, true);
        p.first = First::Unsent;
        self.stirred = true;
    }

    /// The connection pictures go over now, and what the terminal behind it does.
    fn ready_link(&self) -> Option<(&Arc<Packets>, Does)> {
        match &self.link {
            Some(Link { stage: Stage::Ready(over, does), .. }) => Some((over, *does)),
            _ => None,
        }
    }

    /// Sends over the link. Where the terminal doesn't read, there is no link any more.
    fn say(&mut self, message: &[u8]) {
        self.say_with(message, None);
    }

    fn say_with(&mut self, message: &[u8], attached: Option<BorrowedFd<'_>>) {
        let Some((over, _)) = self.ready_link() else { return };
        self.link_broken |= over.say(message, attached.as_slice()) == Sent::Full;
    }

    /// Called at the end of each turn under the lock.
    pub fn tidy(&mut self) {
        // giving up the link sends nothing, so once is enough
        if std::mem::take(&mut self.link_broken) {
            self.close_link();
            self.settle_if_known();
        }
        if !self.awaited.is_empty() {
            let awaited = std::mem::take(&mut self.awaited);
            let (there, awaited) =
                awaited.into_iter().partition::<Vec<_>, _>(|&id| self.is_there(id));
            self.wake |= !there.is_empty();
            self.arrived.extend(there);
            self.awaited = awaited;
        }
    }

    /// Whether its cells would show it.
    pub fn is_there(&self, id: u32) -> bool {
        let Some(p) = self.pictures.get(&id) else { return true };
        match p.way {
            Way::Waiting => false,
            // it is only sent to a terminal somebody looks at
            Way::Shared => {
                p.first == First::Taken
                    || matches!(self.link, Some(Link { stage: Stage::Unwatched, .. }))
            }
            Way::Files | Way::Text => p.known.is_some(),
            Way::Blocks => p.last.is_some(),
            Way::Nothing => true,
        }
    }

    /// Whether it goes to the terminal over the connection the screen's cells go over.
    pub fn is_shared(&self, id: u32) -> bool {
        self.pictures.get(&id).is_some_and(|p| p.way == Way::Shared)
    }

    /// Puts `id` among the [`arrived`](Self::arrived) once painting it into `cells` shows it.
    pub fn tell_when_there(&mut self, id: u32, cells: Size) {
        // its place goes by the text stream and may be read after cells that go another way, so
        // it is told as early as can be
        if let Some(p) = self.pictures.get_mut(&id).filter(|p| p.cells.is_none())
            && cells.w > 0
            && cells.h > 0
        {
            p.cells = Some(at_most(cells));
            self.place(id);
        }
        self.awaited.push(id);
        self.look_again();
    }

    /// Has the link's thread ask for what is [`overdue`](Self::overdue) anew.
    fn look_again(&self) {
        if let Some(Link { asked: Some(asked), .. }) = &self.link {
            asked.wake();
        }
    }

    /// Asks for buffers of the picture's size, on the card that draws it if that may work.
    fn want_buffers(&mut self, id: u32) {
        let Some((_, does)) = self.ready_link() else { return };
        let p = self.pictures.get_mut(&id).expect("a picture");
        let on_card = does.cards && p.on_card == OnCard::Yes && p.card.is_some();
        p.generation += 1;
        p.asked = Some(Asked { at: Instant::now(), size: p.size, on_card });
        p.rests = false;
        let alpha = p.alpha();
        let wanted = Wanted {
            picture: id,
            generation: p.generation,
            width: p.size.w as u32,
            height: p.size.h as u32,
            format: if alpha { AR24 } else { XR24 },
            alpha: alpha.into(),
            buffers: match p.source {
                Source::Still(_) => 1,
                Source::Video { .. } => 0,
            },
        };
        let message = message::picture(&wanted, p.card.as_ref().filter(|_| on_card));
        self.say(&message);
        self.look_again();
    }

    pub fn buffers_came(&mut self, came: &message::Ring, attached: &mut Vec<OwnedFd>) {
        let window = self.ready_link().and_then(|(_, does)| does.card);
        let Some(p) = self.pictures.get_mut(&came.picture) else { return };
        let Some(asked) = p.asked else { return };
        if p.way != Way::Shared || p.generation != came.generation {
            return;
        }
        let serial = next(&mut self.serials);
        let ring = if asked.on_card {
            p.card.as_ref().and_then(|card| on_card(came, attached, card, serial, window))
        } else {
            in_memory(came, attached, serial)
        };
        let Some(ring) = ring else {
            // whatever else is asked for would be no better
            self.not_given(came.picture, Some(NEVER[1]));
            return;
        };
        (p.asked, p.serial, p.ring) = (None, serial, Some(ring));
        (p.hidden, p.seen, p.unsent) = (false, true, true);
        self.jobs.push_back(came.picture);
        self.stirred = true;
    }

    pub fn refused(&mut self, id: u32, generation: u32, why: u32) {
        if self.pictures.get(&id).is_some_and(|p| p.generation == generation) {
            self.not_given(id, Some(why));
        }
    }

    /// The buffers asked for don't come, and this is `why`, if the terminal said it. Where
    /// they were to be on the card, memory is asked for next. Those of a size nobody wants any
    /// more say nothing about others.
    fn not_given(&mut self, id: u32, why: Option<u32>) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        let Some(asked) = p.asked.take() else { return };
        let wanted = asked.size == p.size;
        self.stirred = true;
        if !asked.on_card {
            p.refused |= wanted;
            self.choose_for(id);
            return;
        }
        if why.is_some_and(|why| NEVER.contains(&why)) {
            p.on_card = OnCard::Never;
        } else if wanted {
            p.on_card = OnCard::NotAtThisSize;
        }
        if wanted {
            self.want_buffers(id);
        }
    }

    /// The app draws the picture `id` with `card` from here on.
    pub fn draws_with(&mut self, id: u32, card: Card) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        (p.card, p.on_card) = (Some(card), OnCard::Yes);
        if p.way == Way::Shared && self.ready_link().is_some_and(|(_, does)| does.cards) {
            self.drop_ring(id);
            self.want_buffers(id);
        }
    }

    /// The app's card can do nothing with the ring `serial`: memory has to do.
    pub fn unusable(&mut self, id: u32, serial: u32) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        if p.ring.as_ref().is_some_and(|ring| ring.serial == serial) {
            p.on_card = OnCard::Never;
            self.drop_ring(id);
            self.want_buffers(id);
        }
    }

    pub fn gone(&mut self, id: u32, generation: u32) {
        if let Some(p) = self.pictures.get_mut(&id)
            && p.has_ring(generation)
        {
            p.gone += 1;
            if p.gone > 2 {
                if p.ring.as_ref().is_some_and(|ring| ring.card.is_some()) {
                    (p.on_card, p.gone) = (OnCard::NotAtThisSize, 0);
                } else {
                    p.refused = true;
                    self.choose_for(id);
                    return;
                }
            }
            let asked = p.asked;
            self.drop_ring(id);
            if asked.is_none() {
                self.want_buffers(id);
            } else if let Some(p) = self.pictures.get_mut(&id) {
                p.asked = asked; // others are on their way already
            }
        }
    }

    pub fn freed(&mut self, id: u32, generation: u32, buffer: u32) {
        if let Some(p) = self.pictures.get_mut(&id)
            && p.has_ring(generation)
            && let Some(slot) = p.ring.as_mut().and_then(|r| r.slots.get_mut(buffer as usize))
        {
            slot.taken = false;
            p.first = First::Taken;
            self.stirred = true;
        }
    }

    pub fn next(&mut self, id: u32, frame: u64, at: u64, refresh: u32, lead: u32) {
        if id == 0 {
            return self.cells_next(frame, at, refresh, lead);
        }
        let Some(p) = self.pictures.get_mut(&id).filter(|p| p.way == Way::Shared) else { return };
        p.hidden = false;
        p.first = First::Taken;
        p.gone = 0;
        p.seen |= frame >= p.frame;
        let refresh = (refresh > 0).then(|| Duration::from_nanos(refresh.into()));
        p.shown = Some(Shown { frame, at: instant(at), refresh });
        self.stirred = true;
    }

    /// Nobody sees the picture `id`, or any and the screen itself for 0.
    pub fn hidden(&mut self, id: u32) {
        if id == 0 {
            self.cells_hidden();
        }
        for (&this, p) in &mut self.pictures {
            p.hidden |= p.way == Way::Shared && (id == 0 || id == this);
        }
    }

    /// Goes another way with pictures whose buffers don't come, and waits no longer for word of
    /// first frames. Answers when to look again.
    pub fn overdue(&mut self, now: Instant, limit: Duration) -> Option<Instant> {
        let mut first = self.cells_overdue(now, limit);
        for id in &self.awaited {
            let Some(p) = self.pictures.get_mut(id) else { continue };
            let First::Sent(at) = p.first else { continue };
            if at + SILENT <= now {
                p.first = First::Taken;
            } else {
                first = Some(first.map_or(at + SILENT, |first| first.min(at + SILENT)));
            }
        }
        let mut late = Vec::new();
        for (&id, p) in &mut self.pictures {
            let Some(at) = p.asked.map(|asked| asked.at + limit) else { continue };
            if at <= now {
                late.push(id);
            } else {
                first = Some(first.map_or(at, |first| first.min(at)));
            }
        }
        for id in late {
            // what is asked for now wakes who asks here
            self.not_given(id, None);
        }
        first
    }

    // ---- the ways ----------------------------------------------------------------------

    fn choose(&self, p: &Picture) -> Way {
        if self.closed {
            return Way::Nothing;
        }
        if !self.settled {
            return Way::Waiting;
        }
        let shared = self.ways.shared
            && !p.refused
            && !p.unreadable
            && match self.link.as_ref().map(|link| &link.stage) {
                Some(Stage::Ready(_, does)) => {
                    p.size.w <= does.longest.w && p.size.h <= does.longest.h
                }
                Some(Stage::Between | Stage::Unwatched) => true,
                _ => false,
            };
        let files = self.ways.files && self.said_kitty && self.said_files && !p.no_files;
        let text = self.ways.text && self.said_kitty && !p.no_text;
        let blocks = self.ways.blocks && !p.unreadable;
        let mut ways =
            [(Way::Shared, shared), (Way::Files, files), (Way::Text, text), (Way::Blocks, blocks)];
        if matches!(p.source, Source::Still(Still::Png(_))) {
            // where the terminal reads the file itself nobody here has to
            ways[..3].rotate_left(1);
        }
        ways.into_iter().find(|&(_, can)| can).map_or(Way::Nothing, |(way, _)| way)
    }

    pub fn choose_all(&mut self) {
        let ids: Vec<u32> = self.pictures.keys().copied().collect();
        for id in ids {
            self.choose_for(id);
        }
    }

    fn choose_for(&mut self, id: u32) {
        let Some(p) = self.pictures.get(&id) else { return };
        let (had, way) = (p.way, self.choose(p));
        if way == had {
            return;
        }
        if had == Way::Shared {
            self.say(&message::drop(id));
        } else if had.kitty()
            && !way.kitty()
            && let Some(output) = &self.output
        {
            // among the images and in place of one still waiting: control bytes go out behind
            // them, and would take off the next image instead
            let delete = kitty::delete(id);
            if output.submit(id as i32, delete.clone()) == Queued::No {
                output.control(&delete);
            }
        }
        self.drop_ring(id);
        let p = self.pictures.get_mut(&id).expect("just found");
        p.way = way;
        p.forget();
        if had == Way::Shared {
            p.rests = false;
        }
        match way {
            Way::Shared => {
                p.hidden = matches!(self.link, Some(Link { stage: Stage::Unwatched, .. }));
                self.place(id);
                self.want_buffers(id);
            }
            Way::Files | Way::Text | Way::Blocks => self.make_ring(id),
            Way::Waiting | Way::Nothing => {}
        }
        self.jobs.push_back(id);
        self.tell(id);
    }

    /// The cells of which pictures are faint, of those `there`, which are in the order of their
    /// ids; none are there when nothing dims any more. One out of sight stays as it was, for it
    /// may come back into it below the same layer.
    pub fn dim(&mut self, there: &[(u32, bool)]) {
        for (id, p) in &mut self.pictures {
            let at = there.binary_search_by_key(id, |&(id, _)| id);
            p.dimmed = !there.is_empty() && at.map_or(p.dimmed, |at| there[at].1);
        }
        self.see_who_is_faint();
    }

    /// Whether the terminal shows pictures faint where their cells are.
    fn terminal_dims(&mut self, dims: bool) {
        self.dims = dims;
        self.see_who_is_faint();
    }

    /// Has the pictures sent again that are to be of another strength than they were.
    fn see_who_is_faint(&mut self) {
        for (&id, p) in &mut self.pictures {
            let faint = p.dimmed && !self.dims && !p.unreadable;
            if std::mem::replace(&mut p.faint, faint) == faint || !p.way.kitty() {
                continue;
            }
            // what is being made of it is as it was before
            p.serial = next(&mut self.serials);
            p.unsent = true;
            self.jobs.push_back(id);
        }
    }

    /// Memory of our own to draw a video into.
    fn make_ring(&mut self, id: u32) {
        let p = self.pictures.get_mut(&id).expect("a picture");
        p.rests = false;
        if matches!(p.source, Source::Still(_)) {
            return;
        }
        let size = p.way.fit(p.size);
        let stride = size.w as usize * 4;
        let bytes = stride * size.h as usize;
        let slot =
            || Slot { memory: Some(Arc::new(Memory::Own(vec![0; bytes]))), ..Slot::default() };
        p.serial = next(&mut self.serials);
        let slots = std::iter::repeat_with(slot).take(RING).collect();
        p.ring = Some(Ring { serial: p.serial, size, stride, shared: None, card: None, slots });
        p.seen = true;
        self.stirred = true;
    }

    /// The picture's cells have to be painted again.
    fn tell(&mut self, id: u32) {
        if !self.news.contains(&id) {
            self.news.push(id);
        }
        self.wake = true;
    }

    pub fn can(&self) -> Can {
        let kitty = self.settled && self.said_kitty;
        let shared = match self.link.as_ref().map(|link| &link.stage) {
            Some(Stage::Ready(_, does)) if self.settled => Some(does.longest),
            Some(Stage::Between | Stage::Unwatched) if self.settled => Some(Size::new(3840, 2160)),
            _ => None,
        };
        let full = |video, rate| Can { colors: Colors::Full, video, rate };
        if let Some(longest) = shared.filter(|_| self.ways.shared) {
            full(longest, 60)
        } else if kitty && self.said_files && self.ways.files {
            full(Size::new(1920, 1080), 60)
        } else if kitty && self.ways.text {
            full(TEXT, 30)
        } else if self.ways.blocks {
            Can { colors: Colors::Blocks, video: BLOCKS, rate: 30 }
        } else {
            Can { colors: Colors::None, video: Size::new(0, 0), rate: 0 }
        }
    }

    // ---- pictures ----------------------------------------------------------------------

    pub fn add(&mut self, source: Source) -> u32 {
        let last = match &source {
            Source::Still(still) => Held::of(still),
            Source::Video { .. } => None,
        };
        let size = match &source {
            Source::Still(Still::Png(file)) => super::png::size(file),
            Source::Still(Still::Pixels { size, .. }) | Source::Video { size, .. } => Some(*size),
        };
        let id = loop {
            self.last_id = if self.last_id >= 0xFF_FFFF { 0x100 } else { self.last_id + 1 };
            if !self.pictures.contains_key(&self.last_id) {
                break self.last_id;
            }
        };
        let picture = Picture {
            source,
            size: size.unwrap_or(Size::new(1, 1)),
            resized: None,
            rests: false,
            way: Way::Waiting,
            serial: next(&mut self.serials),
            ring: None,
            last,
            frame: 0,
            unsent: true,
            cells: None,
            seen: true,
            first: First::Unsent,
            hidden: false,
            shown: None,
            dimmed: false,
            faint: false,
            generation: 0,
            asked: None,
            refused: false,
            card: None,
            on_card: OnCard::Yes,
            gone: 0,
            sending: VecDeque::new(),
            spare: Vec::new(),
            known: None,
            failures: 0,
            no_files: false,
            no_text: false,
            unreadable: size.is_none(),
        };
        self.pictures.insert(id, picture);
        self.choose_for(id);
        id
    }

    pub fn get(&mut self, id: u32) -> Option<&mut Picture> {
        self.pictures.get_mut(&id)
    }

    /// The app has no more use for it. The terminal keeps its image until
    /// [`clear_away`](Self::clear_away), for the screen still shows it.
    pub fn let_go(&mut self, id: u32) {
        let Some(p) = self.pictures.remove(&id) else { return };
        if let Some(output) = &self.output {
            output.cancel(id as i32);
        }
        self.awaited.retain(|&one| one != id);
        self.leaving.push(Leaving { id, way: p.way, until: None });
        self.tell(id);
        self.stirred = true;
    }

    /// Before a frame: takes the images off the terminal whose cells have been painted over
    /// for [`LINGER`]. Answers when there will be more to do.
    pub fn clear_away(&mut self, now: Duration) -> Option<Duration> {
        let mut leaving = std::mem::take(&mut self.leaving);
        leaving.retain_mut(|one| {
            let stays = *one.until.get_or_insert(now + LINGER) > now;
            if !stays {
                self.delete_image(one.id, one.way);
            }
            stays
        });
        self.leaving = leaving;
        self.leaving.iter().filter_map(|one| one.until).min()
    }

    pub fn close(&mut self) {
        self.closed = true;
        let ids: Vec<u32> = self.pictures.keys().copied().collect();
        for id in ids {
            self.let_go(id);
        }
        for one in std::mem::take(&mut self.leaving) {
            self.delete_image(one.id, one.way);
        }
        self.close_link();
        self.files.close();
    }

    /// Takes the image and what is known of its place off the terminal, for good.
    fn delete_image(&mut self, id: u32, way: Way) {
        if way == Way::Shared {
            self.say(&message::drop(id));
        }
        if let Some(output) = &self.output
            && matches!(way, Way::Shared | Way::Files | Way::Text)
        {
            output.control(&kitty::delete(id));
        }
    }

    /// Tells the terminal how many cells the picture covers.
    fn place(&mut self, id: u32) {
        let p = &self.pictures[&id];
        // an image not there yet takes its place with it
        let there =
            p.way == Way::Shared || p.way.kitty() && (p.known.is_some() || !p.sending.is_empty());
        if there
            && !self.away
            && let (Some(cells), Some(output)) = (p.cells, &self.output)
        {
            output.control(&kitty::place(id, cells));
        }
    }

    pub fn paint(&mut self, buffer: &mut CellBuffer, rect: Rect, id: u32, clip: Rect, bg: Color) {
        let blank = |buffer: &mut CellBuffer| {
            buffer.fill_rect(rect.intersect(clip), Cell::new(' ', Color::DEFAULT, bg));
        };
        let Some(p) = self.pictures.get_mut(&id).filter(|_| !rect.is_empty()) else {
            blank(buffer);
            return;
        };
        let cells = at_most(Size::new(rect.w, rect.h));
        let moved = p.cells != Some(cells);
        p.cells = Some(cells);
        match p.way {
            Way::Shared | Way::Files | Way::Text => {
                image::put(buffer, rect.x, rect.y, rect.w, rect.h, id, clip, bg);
                if moved {
                    self.place(id);
                }
            }
            Way::Blocks => {
                match &p.last {
                    Some(last) => blocks::paint(buffer, rect, clip, last, bg),
                    None => blank(buffer),
                }
                if !p.seen {
                    p.seen = true;
                    p.shown = Some(Shown { frame: p.frame, at: Instant::now(), refresh: None });
                    self.stirred = true;
                }
            }
            Way::Waiting | Way::Nothing => blank(buffer),
        }
    }

    // ---- frames ------------------------------------------------------------------------

    pub fn resize(&mut self, id: u32, size: Size) {
        if let Some(p) = self.pictures.get_mut(&id)
            && p.size != size
        {
            p.size = size;
            p.refused = false;
            if p.on_card == OnCard::NotAtThisSize {
                p.on_card = OnCard::Yes;
            }
            let now = Instant::now();
            p.rests = p.resized.replace(now).is_some_and(|at| now < at + REST);
            if !p.rests {
                self.fit(id);
            } else if !self.resting.contains(&id) {
                self.resting.push(id);
                self.wake = true;
            }
        }
    }

    /// Has buffers made of the size the app wants, unless there are some or they are coming.
    fn fit(&mut self, id: u32) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        p.rests = false;
        // what was asked for last takes the place of what is there
        let ring = p.ring.as_ref().map(|ring| ring.size);
        let size = p.way.fit(p.size);
        let fits = p.asked.map(|asked| asked.size).or(ring) == Some(size);
        let way = p.way;
        self.choose_for(id);
        if self.pictures[&id].way != way || fits {
            return;
        }
        match way {
            Way::Shared => self.want_buffers(id),
            Way::Files | Way::Text | Way::Blocks => {
                self.make_ring(id);
                let p = self.pictures.get_mut(&id).expect("just found");
                if p.last.as_ref().is_some_and(|last| last.size == size) {
                    p.unsent = true;
                    self.jobs.push_back(id);
                }
            }
            Way::Waiting | Way::Nothing => {}
        }
    }

    /// Has buffers made of the sizes that have rested by now. Answers when to look again.
    pub fn end_rests(&mut self, now: Instant) -> Option<Instant> {
        let mut resting = std::mem::take(&mut self.resting);
        let mut first: Option<Instant> = None;
        resting.retain(|&id| {
            let until = self.end_rest(id, now);
            first = first.into_iter().chain(until).min();
            until.is_some()
        });
        self.resting = resting;
        first
    }

    fn end_rest(&mut self, id: u32, now: Instant) -> Option<Instant> {
        let until = self.pictures.get(&id)?.rests_until()?;
        if until > now {
            return Some(until);
        }
        self.fit(id);
        None
    }

    /// Whether a frame of the size the app wants goes into no buffer that is there now.
    pub fn outgrown(&self, id: u32) -> Option<Outgrown> {
        let p = self.pictures.get(&id)?;
        let size = p.way.fit(p.size);
        if p.comes() {
            Some(Outgrown { size, soon: true })
        } else {
            let ring = p.ring.as_ref()?;
            (ring.size != size).then_some(Outgrown { size, soon: false })
        }
    }

    /// The memory of the last frame, if it is of no use but as memory. Cells are painted from
    /// that frame at any time.
    pub fn spare_memory(&mut self, id: u32) -> Vec<u8> {
        let last = self.pictures.get_mut(&id).filter(|p| p.way != Way::Blocks);
        match last.and_then(|p| p.last.take()).and_then(|last| Arc::into_inner(last.memory)) {
            Some(Memory::Own(bytes)) => bytes,
            _ => Vec::new(),
        }
    }

    /// Shows `held` when there are buffers of its size.
    pub fn show_later(&mut self, id: u32, held: Held) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        p.last = Some(held);
        p.frame += 1;
        p.unsent = true;
        self.jobs.push_back(id);
        self.stirred = true;
    }

    /// The size to draw at.
    pub fn size(&self, id: u32) -> Option<Size> {
        let p = self.pictures.get(&id)?;
        let ring = p.ring.as_ref().filter(|_| !p.comes());
        Some(ring.map_or_else(|| p.way.fit(p.size), |ring| ring.size))
    }

    pub fn shown(&self, id: u32) -> Option<Shown> {
        self.pictures.get(&id)?.shown
    }

    /// Does what is due for a video: buffers of a new size, answers that never came. Answers
    /// when to look again.
    pub fn tend(&mut self, id: u32, now: Instant) -> Option<Instant> {
        let p = self.pictures.get_mut(&id)?;
        let patience = p.way.patience();
        if let Some(sent) = p.sending.iter_mut().find(|sent| !sent.lost)
            && sent.at + patience <= now
        {
            sent.lost = true;
            p.known = None;
            if sent.again {
                // it doesn't know how to put pixels in an image's place: the others that did
                // no more than that are lost as well
                self.not_replaced = GIVEN_UP;
                for sent in &mut p.sending {
                    sent.lost |= sent.again;
                }
                if p.sending.back().is_some_and(|newest| newest.again) {
                    p.unsent = true;
                    self.jobs.push_back(id);
                }
            }
            p.keep_few_lost();
            self.stirred = true;
        }
        let rests = self.end_rest(id, now);
        let p = &self.pictures[&id];
        let owed = p.sending.iter().find(|sent| !sent.lost);
        let lost = owed.map(|sent| sent.at + p.way.patience());
        lost.into_iter().chain(rests).min()
    }

    /// Whether a frame is worth drawing.
    pub fn ready(&self, id: u32) -> Ready {
        let Some(p) = self.pictures.get(&id) else { return Ready::Over };
        let seen = match p.way {
            Way::Files | Way::Text => p.owed() < p.way.unanswered().1,
            _ => p.seen,
        };
        if p.hidden || self.away && p.way != Way::Shared || p.way == Way::Nothing {
            Ready::Hidden
        } else if seen && self.free(p).is_some() {
            Ready::Yes
        } else {
            Ready::No
        }
    }

    /// The buffer to draw the next frame into.
    fn free(&self, p: &Picture) -> Option<usize> {
        let ring = p.ring.as_ref().filter(|_| !p.comes())?;
        if p.way.kitty() && (self.away || p.owed() >= p.way.unanswered().0) {
            return None;
        }
        let free = ring.slots.iter().enumerate().filter(|(_, slot)| {
            if ring.card.is_some() {
                return !slot.taken;
            }
            let Some(memory) = &slot.memory else { return false };
            // the last frame is kept, for it may have to go another way; only where there is no
            // other buffer it can't be
            let given_up = ring.slots.len() == 1 && p.holds(memory);
            !slot.taken && Arc::strong_count(memory) == 1 + usize::from(given_up)
        });
        // the newest has the least to draw again
        free.max_by_key(|(_, slot)| slot.frame).map(|(index, _)| index)
    }

    /// Memory for the next frame; `None` too while the buffers lie on a card.
    pub fn begin(&mut self, id: u32) -> Option<Begun> {
        let p = self.pictures.get(&id)?;
        p.ring.as_ref().filter(|ring| ring.card.is_none())?;
        let index = self.free(p)?;
        let p = self.pictures.get_mut(&id)?;
        let ring = p.ring.as_mut()?;
        let slot = &mut ring.slots[index];
        let frame = std::mem::take(&mut slot.frame);
        let age = if frame == 0 { 0 } else { (p.frame + 1 - frame).min(u32::MAX.into()) as u32 };
        let memory = slot.memory.take()?;
        p.last.take_if(|last| Arc::ptr_eq(&last.memory, &memory));
        Some(Begun {
            way: p.way,
            serial: ring.serial,
            index,
            memory,
            size: ring.size,
            stride: ring.stride,
            age,
            #[cfg(test)]
            next: p.frame + 1,
            file: if p.way == Way::Files { p.spare.pop() } else { None },
            faint: p.faint,
        })
    }

    /// A buffer on the card for the next frame. One app draws one frame at a time, so none is
    /// marked before it is shown.
    pub fn free_on_card(&self, id: u32) -> Option<(Arc<CardRing>, usize)> {
        let p = self.pictures.get(&id)?;
        let card = p.ring.as_ref()?.card.clone()?;
        Some((card, self.free(p)?))
    }

    /// Whether the terminal takes a frame that a card still draws.
    pub fn takes_fences(&self) -> bool {
        self.ready_link().is_some_and(|(_, does)| does.fences)
    }

    /// Whether the terminal has no frame of the picture `id`, or lost the last.
    pub fn lost(&self, id: u32) -> bool {
        self.pictures.get(&id).is_some_and(|p| p.unsent)
    }

    /// Shows what the card drew, or still draws until `done` says otherwise. Answers the
    /// frame's number.
    pub fn show_on_card(
        &mut self,
        id: u32,
        (serial, index): (u32, usize),
        done: Option<BorrowedFd<'_>>,
        began: u64,
        changed: &[Rect],
    ) -> u64 {
        let Some(p) = self.pictures.get_mut(&id) else { return 0 };
        // nobody here has the pixels: an earlier frame must not come after this one
        p.last = None;
        p.frame += 1;
        let frame = p.frame;
        let missed = std::mem::replace(&mut p.unsent, true);
        self.stirred = true;
        let Some(ring) = p.ring.as_mut().filter(|ring| ring.serial == serial) else {
            return frame;
        };
        let slot = &mut ring.slots[index];
        (slot.taken, slot.frame) = (true, frame);
        self.tell_ready(id, index, began, if missed { &[] } else { changed }, done);
        frame
    }

    /// Tells the terminal of the newest frame, which is in the buffer `index`.
    fn tell_ready(
        &mut self,
        id: u32,
        index: usize,
        began: u64,
        changed: &[Rect],
        done: Option<BorrowedFd<'_>>,
    ) {
        let paced = self.ready_link().is_some_and(|(_, does)| does.paced);
        let Some(p) = self.pictures.get_mut(&id) else { return };
        (p.unsent, p.seen) = (false, !paced);
        let is_first = p.first == First::Unsent;
        if is_first {
            p.first = First::Sent(Instant::now());
        }
        let told = Told {
            picture: id,
            generation: p.ring.as_ref().and_then(|ring| ring.shared).unwrap_or(0),
            buffer: index as u32,
            frame: p.frame,
            began,
            changed,
            fenced: done.is_some(),
        };
        self.say_with(&message::ready(&told), done);
        if is_first && self.awaited.contains(&id) {
            self.look_again();
        }
    }

    /// A frame was begun and not shown.
    pub fn give_back(&mut self, id: u32, begun: Begun) {
        if let Some(p) = self.pictures.get_mut(&id)
            && let Some(ring) = p.ring.as_mut().filter(|ring| ring.serial == begun.serial)
        {
            ring.slots[begun.index].memory = Some(begun.memory);
            p.spare.extend(begun.file);
            self.stirred = true;
        }
    }

    /// Shows a frame, by the way it was made for if that is still the way. Answers its number.
    /// `whole` is the same frame at the size the app wants, where the buffers are of another.
    pub fn show(&mut self, id: u32, done: Done<'_>, whole: Option<Held>) -> u64 {
        let Some(p) = self.pictures.get_mut(&id) else { return 0 };
        p.last = Some(whole.unwrap_or_else(|| done.held.clone()));
        self.show_as(id, done)
    }

    /// Shows a frame that is not the picture's last one but has the same pixels.
    pub fn show_as(&mut self, id: u32, done: Done<'_>) -> u64 {
        let Some(p) = self.pictures.get_mut(&id) else { return 0 };
        p.frame += 1;
        // what changed is told against the frame before, which the terminal may not have
        let missed = std::mem::replace(&mut p.unsent, true);
        let frame = p.frame;
        self.stirred = true;
        let Some(ring) = p.ring.as_mut().filter(|ring| ring.serial == done.serial) else {
            // too late for that way: the worker brings it by the one used now
            self.jobs.push_back(id);
            return frame;
        };
        let slot = &mut ring.slots[done.index];
        slot.memory = Some(done.held.memory);
        slot.frame = frame;
        match p.way {
            Way::Shared => {
                slot.taken = true;
                let changed = if missed { &[] } else { done.changed };
                self.tell_ready(id, done.index, done.began, changed, None);
            }
            Way::Files | Way::Text if done.faint != p.faint => {
                // the worker brings it as it is wanted now
                if let Made::Image(_, file) = done.made {
                    p.spare.extend(file);
                }
                self.jobs.push_back(id);
            }
            Way::Files | Way::Text => self.send_image(id, frame, done.held.size, done.made),
            Way::Blocks => {
                (p.unsent, p.seen) = (false, false);
                self.tell(id);
            }
            Way::Waiting | Way::Nothing => {}
        }
        frame
    }

    /// Whether another image may be sent the kitty way.
    pub fn room(&self, id: u32) -> bool {
        let p = self.pictures.get(&id);
        !self.away && p.is_some_and(|p| p.owed() < p.way.unanswered().0)
    }

    /// Sends an image the kitty way.
    pub fn send_image(&mut self, id: u32, frame: u64, size: Size, made: Made) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        let Made::Image(body, file) = made else {
            // no room for its file
            p.no_files = true;
            self.choose_for(id);
            return;
        };
        // one of another size may be on its way, and be there when this one arrives
        let its = (size, body.pixels());
        let fits =
            p.known == Some(its) && p.sending.iter().all(|sent| (sent.size, sent.pixels) == its);
        let again = fits && body.replaces() && self.not_replaced < GIVEN_UP;
        let mut bytes = kitty::send(&Image { id, size, cells: p.cells, again }, &body);
        let mut fence = None;
        if p.sending.iter().any(|sent| sent.lost) {
            // so that whatever is said after its answer is about this image
            let question = kitty::FENCES | (next(&mut self.serials) % kitty::FENCES);
            bytes.splice(..0, kitty::question(question));
            fence = Some(question);
        }
        let queued = match &self.output {
            Some(output) if !self.away => output.submit(id as i32, bytes),
            _ => Queued::No,
        };
        if queued == Queued::No {
            p.spare.extend(file);
            return;
        }
        // otherwise what it replaced was no image, or one nobody waits for
        if queued == Queued::Replaced
            && let Some(before) = p.sending.pop_back_if(|before| !before.lost)
        {
            p.spare.extend(before.file);
        }
        p.unsent = false;
        let at = Instant::now();
        let pixels = body.pixels();
        p.sending.push_back(Sending { frame, size, pixels, file, again, at, fence, lost: false });
    }

    /// The pixels of a still whose file had to be read here, if it could be.
    pub fn decoded(&mut self, id: u32, still: Option<Still>) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        match still.as_ref().and_then(Held::of) {
            Some(held) => {
                p.last = Some(held);
                self.jobs.push_back(id);
            }
            None => {
                (p.unreadable, p.faint) = (true, false);
                self.choose_for(id);
                // by a way that stays as it is, it goes as it lies in its file
                self.jobs.push_back(id);
            }
        }
    }

    /// The cells show the picture as it is once they are painted.
    pub fn repaint(&mut self, id: u32) {
        if let Some(p) = self.pictures.get_mut(&id) {
            (p.unsent, p.seen) = (false, false);
            self.tell(id);
        }
    }

    /// Whether something is left to do that needs more than this lock.
    pub fn pending(&self) -> bool {
        self.wake || self.link_broken || !self.jobs.is_empty() && !self.working
    }

    /// The terminal took the oldest image of `id` it has not answered for, or did not.
    pub fn answered(&mut self, id: u32, ok: bool) {
        let Some(p) = self.pictures.get_mut(&id) else { return };
        // with a question before it still open, this is about an image forgotten since
        let Some(mut sent) = p.sending.pop_front_if(|sent| sent.fence.is_none()) else { return };
        p.read(sent.file.take());
        self.stirred = true;
        if !p.way.kitty() {
            return;
        }
        if ok {
            p.shown = Some(Shown { frame: sent.frame, at: Instant::now(), refresh: None });
            if !sent.lost {
                if sent.again && self.not_replaced < GIVEN_UP {
                    self.not_replaced = 0;
                }
                p.known = Some((sent.size, sent.pixels));
                p.failures = 0;
            }
            if p.unsent {
                // there may have been no room when it changed
                self.jobs.push_back(id);
            }
            return;
        }
        p.known = None;
        if sent.lost {
            // it says nothing of the way that is used now
        } else if sent.again {
            self.not_replaced = (self.not_replaced + 1).min(GIVEN_UP);
        } else {
            p.failures += 1;
            if p.failures > 1 {
                p.failures = 0;
                match p.way {
                    Way::Files => p.no_files = true,
                    _ => p.no_text = true,
                }
                self.choose_for(id);
                return;
            }
        }
        if p.sending.is_empty() {
            p.unsent = true;
            self.jobs.push_back(id);
        }
    }

    /// The terminal answered a question: what was sent before it and has no answer gets none.
    pub fn passed(&mut self, fence: u32) {
        for p in self.pictures.values_mut() {
            let Some(at) = p.sending.iter().position(|sent| sent.fence == Some(fence)) else {
                continue;
            };
            for mut sent in p.sending.drain(..at).collect::<Vec<_>>() {
                if !sent.lost {
                    p.known = None;
                }
                p.read(sent.file.take());
            }
            p.sending[0].fence = None;
            self.stirred = true;
        }
    }
}

/// The ring that `came`, whose buffers are memory; `None` for one that can't be true.
fn in_memory(came: &message::Ring, attached: &mut Vec<OwnedFd>, serial: u32) -> Option<Ring> {
    let need = came.offset + u64::from(came.stride) * u64::from(came.height);
    let good = came.kind == MEMORY
        && came.offset == 0
        && came.stride as usize >= came.width as usize * 4
        && came.stride.is_multiple_of(4)
        && need <= came.size
        && !attached.is_empty();
    let map = |fd: OwnedFd| {
        let mapped = Mapped::sealed(fd, need as usize).ok()?;
        let memory = Some(Arc::new(Memory::Shared(mapped)));
        Some(Slot { memory, ..Slot::default() })
    };
    let slots: Option<Vec<Slot>> = attached.drain(..).map(map).collect();
    Some(Ring {
        serial,
        size: Size::new(came.width as i32, came.height as i32),
        stride: came.stride as usize,
        shared: Some(came.generation),
        card: None,
        slots: slots.filter(|_| good)?,
    })
}

/// The same for buffers on a card, which were asked for with `card`. The driver has to say
/// whether it can take them.
fn on_card(
    came: &message::Ring,
    attached: &mut Vec<OwnedFd>,
    card: &Card,
    serial: u32,
    window: Option<u64>,
) -> Option<Ring> {
    let rows = u64::from(came.stride) * u64::from(came.height);
    let plain = came.stride as usize >= came.width as usize * 4
        && came.offset.checked_add(rows).is_some_and(|need| need <= came.size);
    let good = came.kind == ON_CARD
        && matches!(came.format, XR24 | AR24)
        && (1..=1 << 16).contains(&came.width)
        && (1..=1 << 16).contains(&came.height)
        && card.modifiers.contains(&came.modifier)
        && (came.modifier != PLAIN || plain)
        && !attached.is_empty();
    if !good {
        return None;
    }
    let buffers = std::mem::take(attached);
    let size = Size::new(came.width as i32, came.height as i32);
    let slots = buffers.iter().map(|_| Slot::default()).collect();
    let its = CardRing {
        id: serial,
        buffers,
        size,
        format: if came.format == AR24 { Format::Bgra } else { Format::Bgrx },
        stride: came.stride,
        offset: came.offset,
        modifier: came.modifier,
        window,
    };
    let (stride, shared) = (came.stride as usize, Some(came.generation));
    Some(Ring { serial, size, stride, shared, card: Some(Arc::new(its)), slots })
}

impl Picture {
    /// As the app wants it.
    pub fn size(&self) -> Size {
        self.size
    }

    pub fn alpha(&self) -> bool {
        match &self.source {
            // how it is read is known only later
            Source::Still(Still::Png(_)) => true,
            Source::Still(Still::Pixels { format, .. }) | Source::Video { format, .. } => {
                format.alpha()
            }
        }
    }

    /// Whether buffers of the size the app wants are on their way, and there are none yet: soon
    /// enough for a frame to wait for them.
    fn comes(&self) -> bool {
        self.asked.is_some_and(|asked| asked.size == self.size)
            && self.ring.as_ref().is_none_or(|ring| ring.size != self.size)
    }

    /// When its size has rested, if it does.
    fn rests_until(&self) -> Option<Instant> {
        self.resized.filter(|_| self.rests).map(|at| at + REST)
    }

    /// Whether it is drawn into the buffers of this generation.
    fn has_ring(&self, generation: u32) -> bool {
        self.ring.as_ref().is_some_and(|ring| ring.shared == Some(generation))
    }

    /// How many images the terminal is still waited for.
    fn owed(&self) -> usize {
        self.sending.iter().filter(|sent| !sent.lost).count()
    }

    /// The terminal is done with `file`.
    fn read(&mut self, file: Option<NamedFile>) {
        if matches!(self.source, Source::Video { .. }) {
            self.spare.extend(file);
        }
    }

    /// A terminal that has stopped answering must not cost more and more memory.
    fn keep_few_lost(&mut self) {
        while self.sending.iter().filter(|sent| sent.lost).count() > RING {
            let oldest = self.sending.iter().position(|sent| sent.lost).expect("just counted");
            self.sending.remove(oldest);
        }
    }

    /// The terminal has no image of it.
    fn forget(&mut self) {
        for sent in &mut self.sending {
            // nothing is to come of them, so their files can go too
            (sent.lost, sent.file) = (true, None);
        }
        self.keep_few_lost();
        self.spare.clear();
        self.known = None;
        self.failures = 0;
        self.unsent = true;
    }

    fn holds(&self, memory: &Arc<Memory>) -> bool {
        self.last.as_ref().is_some_and(|last| Arc::ptr_eq(&last.memory, memory))
    }
}

/// As many cells as a picture can cover.
fn at_most(cells: Size) -> Size {
    Size::new(cells.w.min(image::MAX_CELLS), cells.h.min(image::MAX_CELLS))
}

fn next(count: &mut u32) -> u32 {
    *count += 1;
    *count
}

/// A time on the monotonic clock in nanoseconds; now where it is 0.
fn instant(at: u64) -> Instant {
    let now = Instant::now();
    let ago = Duration::from_nanos(super::monotonic().saturating_sub(at));
    if at == 0 { now } else { now.checked_sub(ago).unwrap_or(now) }
}
