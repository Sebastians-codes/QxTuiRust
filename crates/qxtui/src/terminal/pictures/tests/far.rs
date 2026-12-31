//! The other end: a terminal that keeps the pictures it is sent, by kitty's protocol and by
//! Zemes, and fails in every way a real one can.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::fs::{MemfdFlags, SealFlags};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};

use super::glass::{Counts, Drawn, Glass, Painted, Placed, Sight, Trouble};
use crate::Size;
use crate::terminal::pictures::memory::Mapped;
use crate::terminal::pictures::packets::{Got, Packets, Sent};
use crate::terminal::pictures::{Ask, Pictures, Still, png};
use crate::terminal::wake::{Wake, Waker};
use crate::terminal::{KeyParser, Presenter};
use crate::testing::TerminalScreen;

/// The card that draws its window, and the one the app draws with.
pub const WINDOW: u64 = 226 << 8 | 128;
pub const DEVICE: u64 = 1 << 32 | 226 << 8 | 129;

/// Where the first row begins in buffers on a card.
const OFFSET: u32 = 128;

const TOKEN: &[u8; 32] = b"00112233445566778899aabbccddeeff";

/// Where pictures of its Zemes go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zemes {
    No,
    /// It says it has it, and nobody answers there.
    Dead,
    /// It takes connections and says nothing.
    Mute,
    Here,
    /// Over a connection of its own.
    Elsewhere,
    /// The same, and that connection comes only with a `Fault::Move`.
    Slow,
    /// Over the first one, until a `Fault::Move`: its hello says nothing of it.
    Moving,
}

impl Zemes {
    fn elsewhere(self) -> bool {
        matches!(self, Self::Elsewhere | Self::Slow)
    }

    fn moves(self) -> bool {
        self.elsewhere() || self == Self::Moving
    }
}

/// Whether its Zemes has buffers on a card, for which plain memory stands in here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cards {
    No,
    /// And it takes frames that are still being drawn.
    Fenced,
    /// Frames have to be done.
    Unfenced,
}

#[derive(Clone, Copy, Debug)]
pub struct Manner {
    pub kitty: bool,
    /// It can read this machine's files.
    pub files: bool,
    pub zemes: Zemes,
    pub cards: Cards,
    /// It answers no question at all.
    pub silent: bool,
    /// New pixels for an image that is there mean nothing to it: it neither takes nor answers
    /// them.
    pub only_whole: bool,
    /// Its Zemes takes the screen's cells.
    pub cells: bool,
}

/// Something that goes wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The next buffers asked for are refused.
    Refuse,
    /// The same for the next on the card, for this reason.
    RefuseCard(u32),
    /// The next buffers on the card are laid out in a way the app didn't name.
    Misfit,
    /// All buffers are taken back.
    TakeBack,
    /// Everything goes over another connection from here on.
    Move,
    /// The window is closed, for a while.
    Unwatched,
    /// The window is gone, and nobody has said so yet.
    Vanish,
    HangUp,
    /// The next messages are not read for a while.
    Stall(u64),
    /// Word of a frame is heard only so many milliseconds later from here on.
    Lag(u64),
    /// Every picture is out of sight for a while.
    Hide,
    /// The next images sent as text or files are refused.
    Lose,
    /// The next image sent as text or files is taken, and the answer gets lost.
    Swallow,
    /// Images are taken from here on, and the answers held back until they are let go.
    Late,
    /// Whoever asks for buffers from here on hears nothing.
    Ignore,
    /// Buffers of cells go back late, for a while.
    Keep,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub size: Size,
    pub rgba: Vec<u8>,
    pub cells: Option<Size>,
}

#[derive(Default)]
struct Store {
    /// What came as kitty's images: the pixels, and how many cells they cover.
    images: HashMap<u32, (Size, Vec<u8>)>,
    places: HashMap<u32, Size>,
    /// What came over Zemes.
    shared: HashMap<u32, (Size, Vec<u8>)>,
    /// The cells it shows in place of its own screen.
    glass: Option<Sight>,
    /// Those that go onto its own screen before anything else is printed there.
    handed: Option<Sight>,
    counts: Counts,
    /// Its Zemes says that it draws shapes.
    shapes: bool,
    /// And drawings among them, and those that it shows.
    draws: bool,
    older: bool,
    most_drawn: Option<u32>,
    drawn: Vec<Drawn>,
    /// And free texts, likewise.
    writes: bool,
    placed: Vec<Placed>,
    /// The size of a cell it says, and that it paints masks, and those of the last frame.
    cell: Option<(u32, u32)>,
    painted: Vec<Painted>,
    /// It says that it lays pictures over the cells, and the records of those of the last frame.
    lays: bool,
    laid: Vec<[u32; 10]>,
    /// The same of pictures among the shapes.
    shows_among: bool,
    among: Vec<[u32; 10]>,
    /// It says that it shows pictures faint where their cells are.
    dims: bool,
    /// It says that rows and marks glide there.
    glides: bool,
    gliding: Vec<[u32; 10]>,
    /// Rules the program broke.
    broken: Vec<String>,
}

#[derive(Clone, Default)]
struct Written(Arc<Mutex<Vec<u8>>>);

impl Write for Written {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Far {
    pub manner: Manner,
    written: Written,
    unread: Vec<u8>,
    pub presenter: Presenter,
    wake: Wake,
    parser: KeyParser,
    answers: String,
    store: Arc<Mutex<Store>>,
    /// The command being sent in pieces: its head and the text so far.
    pieces: Option<(String, String)>,
    /// How many of the next images are refused.
    pub lose: u32,
    swallow: bool,
    late: Option<VecDeque<String>>,
    /// The images that came the kitty way, each by the letter of its command.
    pub images: String,
    /// What is printed, for tests that look at it.
    pub own: Option<TerminalScreen>,
    server: Option<Server>,
}

/// What the terminal's own thread is told.
enum Order {
    Fail(Fault),
    /// To take in all that has come, and say so.
    Look(Sender<()>),
    /// To say this, over the first connection or the one frames come over.
    Say {
        on_first: bool,
        message: Vec<u8>,
    },
}

struct Server {
    path: PathBuf,
    orders: Sender<Order>,
    waker: Option<Waker>,
    thread: Option<JoinHandle<()>>,
}

impl Far {
    pub fn new(manner: Manner) -> Self {
        let written = Written::default();
        let wake = Wake::new().unwrap();
        let presenter = Presenter::new(Box::new(written.clone()), Some(wake.waker())).unwrap();
        let store = Arc::new(Mutex::new(Store::default()));
        let server = (manner.zemes != Zemes::No).then(|| Server::start(manner, &store));
        Self {
            manner,
            written,
            unread: Vec::new(),
            presenter,
            wake,
            parser: KeyParser::new(),
            answers: String::new(),
            store,
            pieces: None,
            lose: 0,
            swallow: false,
            late: None,
            images: String::new(),
            own: None,
            server,
        }
    }

    pub fn connect(&self, pictures: &Pictures) {
        pictures.connect(self.presenter.graphics(), self.wake.waker(), Ask::All);
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap()
    }

    /// A fault in the next answer is there before anything else the app says is heard.
    pub fn fail(&mut self, fault: Fault) {
        use Fault::{Ignore, Misfit, Refuse, RefuseCard};
        match (fault, &self.server) {
            (Fault::Lose, _) => self.lose = 2,
            (Fault::Swallow, _) => self.swallow = true,
            (Fault::Late, _) => self.late = Some(VecDeque::new()),
            (_, Some(server)) => {
                server.order(Order::Fail(fault));
                // the others may strike at any moment
                if matches!(fault, Refuse | RefuseCard(_) | Misfit | Ignore) {
                    self.looked();
                }
            }
            _ => {}
        }
    }

    /// Says that it showed the frame of that number `at`, and that it shows one every `refresh`
    /// nanoseconds.
    pub fn shows(&self, frame: u64, at: u64, refresh: u32, lead: u32) {
        self.say(false, shown(0, frame, at, [refresh, lead]));
    }

    /// Says that nobody sees the screen.
    pub fn hides(&self, on_first: bool) {
        self.say(on_first, message(0x8007, 0, &[0, 0]));
    }

    /// Says what no version knows, so that the app's end looks up and does nothing.
    pub fn nudges(&self) {
        self.say(false, message(0x9000, 0, &[]));
    }

    fn say(&self, on_first: bool, message: Vec<u8>) {
        self.server.as_ref().unwrap().order(Order::Say { on_first, message });
    }

    /// As long as this is held the terminal takes nothing of what is written.
    pub fn takes_nothing(&self) -> impl Drop + use<> {
        struct Full(Option<JoinHandle<()>>, Sender<()>);
        impl Drop for Full {
            fn drop(&mut self) {
                self.1 = channel().0;
                self.0.take().unwrap().join().unwrap();
            }
        }
        let written = self.written.0.clone();
        let ((full, is_full), (release, released)) = (channel(), channel::<()>());
        let thread = std::thread::spawn(move || {
            let _written = written.lock().unwrap();
            full.send(()).unwrap();
            let _ = released.recv();
        });
        is_full.recv().unwrap();
        Full(Some(thread), release)
    }

    /// Lets go of the oldest answers held back; once none is left later ones come at once.
    pub fn let_go(&mut self, count: usize) {
        let Some(late) = &mut self.late else { return };
        self.answers.extend(late.drain(..count.min(late.len())));
        self.late.take_if(|late| late.is_empty());
    }

    pub fn broken(&self) -> Vec<String> {
        self.store().broken.clone()
    }

    /// The picture `id`, if the terminal has it by one way and not by two.
    pub fn sees(&self, id: u32) -> Option<Seen> {
        let store = self.store();
        let (size, rgba) = match (store.images.get(&id), store.shared.get(&id)) {
            (Some(one), None) | (None, Some(one)) => one.clone(),
            _ => return None,
        };
        Some(Seen { size, rgba, cells: store.places.get(&id).copied() })
    }

    /// The cells it was told of for each picture, whether it has the picture or not.
    pub fn places(&self) -> Vec<(u32, Size)> {
        self.store().places.iter().map(|(&id, &cells)| (id, cells)).collect()
    }

    /// How many pictures it keeps.
    pub fn keeps(&self) -> usize {
        let store = self.store();
        store.images.len() + store.shared.len()
    }

    /// Takes in what was written and lets the app hear the answers.
    pub fn pump(&mut self, pictures: &Pictures) {
        let written = std::mem::take(&mut *self.written.0.lock().unwrap());
        let answers = self.take(&written);
        self.parser.feed(answers.as_bytes(), 0);
        pictures.hear(&mut self.parser, None, Some("xterm-kitty"));
    }

    /// What is in front of the user: cells from the program's memory, or what it printed.
    pub fn visible(&self) -> TerminalScreen {
        let own = self.own.as_ref().unwrap();
        match &self.store().glass {
            Some(sight) if own.alternate => {
                let mut screen = own.clone();
                screen.show(sight.size, &sight.cells, sight.cursor);
                screen
            }
            _ => own.clone(),
        }
    }

    /// To be called before the app connects: its hello says so.
    pub fn draws_shapes(&self) {
        self.store().shapes = true;
    }

    /// The same, of drawings among the shapes.
    pub fn draws_drawings(&self) {
        self.draws_shapes();
        self.store().draws = true;
    }

    /// The same, speaking version 1 of the protocol.
    pub fn is_older(&self) {
        self.store().older = true;
    }

    /// The most bytes it gives the lists of drawings.
    pub fn draws_no_more_than(&self, bytes: u32) {
        self.store().most_drawn = Some(bytes);
    }

    /// The same, of rows and marks that glide.
    pub fn lets_glide(&self) {
        self.draws_shapes();
        self.store().glides = true;
    }

    /// The records of what glides in the last frame.
    pub fn gliding(&self) -> Vec<[u32; 10]> {
        self.store().gliding.clone()
    }

    /// The drawings of the last frame.
    pub fn drawn(&self) -> Vec<Drawn> {
        self.store().drawn.clone()
    }

    /// The same, of free texts among the shapes.
    pub fn draws_texts(&self) {
        self.draws_shapes();
        self.store().writes = true;
    }

    /// To be called before the app connects: it says that its cells are of this size, and
    /// that it paints masks among the shapes.
    pub fn paints_masks(&self, width: u32, height: u32) {
        self.draws_shapes();
        self.store().cell = Some((width, height));
    }

    /// The same, and that it lays pictures over the cells.
    pub fn lays_over(&self, width: u32, height: u32) {
        self.paints_masks(width, height);
        self.store().lays = true;
    }

    /// To be called before the app connects: it says that it paints pictures among the shapes.
    pub fn shows_among(&self) {
        self.draws_shapes();
        self.store().shows_among = true;
    }

    /// The records of the pictures among the shapes in the last frame.
    pub fn among(&self) -> Vec<[u32; 10]> {
        self.store().among.clone()
    }

    /// To be called before the app connects: it says that it shows pictures faint where their
    /// cells are.
    pub fn dims_pictures(&self) {
        self.store().dims = true;
    }

    /// Its cells are of another size from here on, and it says so.
    pub fn resizes_cells(&self, width: u32, height: u32) {
        self.store().cell = Some((width, height));
        self.say(false, cell_size(width, height));
    }

    /// The masks of the last frame.
    pub fn painted(&self) -> Vec<Painted> {
        self.store().painted.clone()
    }

    /// The records of the pictures over the cells of the last frame.
    pub fn laid_over(&self) -> Vec<[u32; 10]> {
        self.store().laid.clone()
    }

    /// The free texts of the last frame.
    pub fn placed(&self) -> Vec<Placed> {
        self.store().placed.clone()
    }

    pub fn shows_cells(&self) -> bool {
        self.store().glass.is_some()
    }

    pub fn counts(&self) -> Counts {
        self.store().counts
    }

    /// Waits until the terminal's own thread has done all it was told, and taken in what came.
    pub fn looked(&self) {
        let Some(server) = &self.server else { return };
        let (done, is_done) = channel();
        server.order(Order::Look(done));
        // an error: there is nobody
        let _ = is_done.recv();
    }

    /// Looks at what came over Zemes, which has to be after what was printed is read and before
    /// it is acted on.
    fn look(&mut self) {
        if !self.manner.cells {
            return;
        }
        self.looked();
        let handed = self.store().handed.take();
        if let (Some(sight), Some(own)) = (handed, &mut self.own) {
            let size = Size::new(own.width(), own.height());
            own.show(sight.size, &sight.cells, sight.cursor);
            if size != sight.size {
                own.resize(size.w, size.h);
            }
        }
    }

    /// Takes in what an app wrote, and answers it.
    pub fn take(&mut self, written: &[u8]) -> String {
        self.unread.extend_from_slice(written);
        self.look();
        let bytes = std::mem::take(&mut self.unread);
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            let text = rest.iter().take_while(|b| **b != 0x1b).count();
            if text > 0 {
                if let Some(own) = &mut self.own {
                    own.feed(&rest[..text]);
                }
                rest = &rest[text..];
                continue;
            }
            let Some(len) = sequence(rest) else {
                self.unread = rest.to_vec();
                break;
            };
            let (one, later) = rest.split_at(len);
            rest = later;
            if let Some(own) = &mut self.own {
                let was = own.alternate;
                own.feed(one);
                if was && !own.alternate && self.shows_cells() {
                    self.store().broken.push("it leaves its screen and not its cells".into());
                }
            }
            let one = std::str::from_utf8(one).unwrap();
            if let Some(command) = one.strip_prefix("\x1b_G") {
                self.graphics(command.strip_suffix("\x1b\\").unwrap());
            } else if one == "\x1bP+q7a656d6573\x1b\\" {
                self.capability();
            } else if one == "\x1b[c" {
                self.answer("\x1b[?62;22c");
            }
        }
        std::mem::take(&mut self.answers)
    }

    fn answer(&mut self, text: &str) {
        if !self.manner.silent {
            self.answers.push_str(text);
        }
    }

    fn capability(&mut self) {
        let Some(server) = &self.server else {
            self.answer("\x1bP0+r7a656d6573\x1b\\");
            return;
        };
        let token = std::str::from_utf8(TOKEN).unwrap();
        let value = format!("1;{token};unix:{}", server.path.display());
        let hex: String = value.bytes().map(|b| format!("{b:02x}")).collect();
        self.answer(&format!("\x1bP1+r7a656d6573={hex}\x1b\\"));
    }

    fn graphics(&mut self, command: &str) {
        let (head, text) = command.split_once(';').unwrap_or((command, ""));
        let more = value(head, "m") == Some("1");
        assert!(text.len() <= 4096);
        let (head, text) = match self.pieces.take() {
            Some((first, mut before)) => {
                assert!(head.starts_with("m="), "{head} between the pieces of {first}");
                before.push_str(text);
                (first, before)
            }
            None => (head.to_owned(), text.to_owned()),
        };
        if more {
            self.pieces = Some((head, text));
            return;
        }
        // where a picture goes is told the kitty way for Zemes too
        let place = matches!(value(&head, "a"), Some("p" | "d"));
        if !(self.manner.kitty || place && self.manner.zemes != Zemes::No) {
            return;
        }
        let id: u32 = value(&head, "i").unwrap().parse().unwrap();
        let mut quiet = value(&head, "q") == Some("2");
        let action = value(&head, "a").unwrap();
        if matches!(action, "t" | "T" | "f") {
            self.images.push_str(action);
            if action == "f" && self.manner.only_whole {
                return;
            }
            quiet |= std::mem::take(&mut self.swallow);
        }
        let done = self.command(&head, &text, id);
        if !quiet {
            let word = if done.is_some() { "OK" } else { "ENODATA:no" };
            let answer = format!("\x1b_Gi={id};{word}\x1b\\");
            match &mut self.late {
                Some(late) => late.push_back(answer),
                None => self.answer(&answer),
            }
        }
    }

    fn command(&mut self, head: &str, text: &str, id: u32) -> Option<()> {
        let action = value(head, "a").unwrap();
        let cells = || {
            let side = |key| value(head, key)?.parse().ok();
            Some(Size::new(side("c")?, side("r")?))
        };
        match action {
            "p" => {
                assert_eq!(value(head, "U"), Some("1"));
                self.store().places.insert(id, cells().unwrap());
            }
            "d" => {
                let mut store = self.store();
                store.images.remove(&id);
                store.places.remove(&id);
            }
            "q" | "t" | "T" | "f" => {
                let bytes = unbase64(text);
                let bytes = if value(head, "t") == Some("f") {
                    if !self.manner.files {
                        return None;
                    }
                    std::fs::read(std::str::from_utf8(&bytes).unwrap()).ok()?
                } else {
                    bytes
                };
                let (size, rgba) = pixels(head, bytes);
                if action == "q" {
                    return Some(());
                }
                if self.lose > 0 {
                    self.lose -= 1;
                    return None;
                }
                let mut store = self.store();
                if action == "f" {
                    // pixels in place of an image's that is there
                    assert_eq!((value(head, "r"), value(head, "X")), (Some("1"), Some("1")));
                    let image = store.images.get_mut(&id)?;
                    if image.0 != size {
                        let what = format!("pixels of {size:?} for an image of {:?}", image.0);
                        store.broken.push(what);
                        return None;
                    }
                    image.1 = rgba;
                    return Some(());
                }
                // an image sent anew loses the place it had
                store.places.remove(&id);
                if action == "T" {
                    store.places.insert(id, cells().unwrap());
                }
                store.images.insert(id, (size, rgba));
            }
            _ => panic!("{head}"),
        }
        Some(())
    }
}

/// The length of the escape sequence `bytes` begin with, if all of it is there.
fn sequence(bytes: &[u8]) -> Option<usize> {
    assert_eq!(bytes[0], 0x1b);
    match bytes.get(1)? {
        b'_' | b'P' | b']' => bytes.windows(2).position(|two| two == b"\x1b\\").map(|at| at + 2),
        b'[' => bytes[2..].iter().position(|b| (0x40..0x7f).contains(b)).map(|at| at + 3),
        other => panic!("unexpected escape {other}"),
    }
}

fn value<'a>(head: &'a str, key: &str) -> Option<&'a str> {
    head.split(',').find_map(|pair| pair.split_once('=').filter(|(k, _)| *k == key)).map(|p| p.1)
}

fn pixels(head: &str, bytes: Vec<u8>) -> (Size, Vec<u8>) {
    if value(head, "f") == Some("100") {
        let Some(Still::Pixels { size, bytes, .. }) = png::decode(&bytes) else { panic!("a PNG") };
        return (size, bytes.to_vec());
    }
    let side = |key| value(head, key).unwrap().parse::<i32>().unwrap();
    let size = Size::new(side("s"), side("v"));
    let each = value(head, "f").unwrap().parse::<usize>().unwrap() / 8;
    let len = (size.w * size.h) as usize * each;
    let bytes = if value(head, "o") == Some("z") {
        png::unpack(&bytes[2..], len).expect("packed pixels")
    } else {
        bytes
    };
    assert_eq!(bytes.len(), len, "{head}");
    let rgba = bytes.chunks(each).flat_map(|p| [p[0], p[1], p[2], *p.get(3).unwrap_or(&255)]);
    (size, rgba.collect())
}

fn unbase64(text: &str) -> Vec<u8> {
    let digit = |b: u8| match b {
        b'A'..=b'Z' => b - b'A',
        b'a'..=b'z' => b - b'a' + 26,
        b'0'..=b'9' => b - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        other => panic!("not base64: {other}"),
    };
    let mut out = Vec::new();
    for four in text.as_bytes().chunks(4) {
        assert_eq!(four.len(), 4);
        let digits: Vec<u8> = four.iter().take_while(|b| **b != b'=').map(|b| digit(*b)).collect();
        let n = digits.iter().fold(0u32, |n, d| n << 6 | u32::from(*d)) << (6 * (4 - digits.len()));
        out.extend_from_slice(&n.to_be_bytes()[1..digits.len()]);
    }
    out
}

// ---- Zemes ---------------------------------------------------------------------------------

impl Server {
    fn start(manner: Manner, store: &Arc<Mutex<Store>>) -> Self {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("qxtui-test-{}-{n}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        let (orders, taken) = channel();
        let (mut thread, mut waker) = (None, None);
        if manner.zemes != Zemes::Dead {
            let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
            let listener =
                rustix::net::socket_with(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None);
            let listener = listener.unwrap();
            rustix::net::bind(&listener, &SocketAddrUnix::new(&path).unwrap()).unwrap();
            rustix::net::listen(&listener, 8).unwrap();
            let wake = Wake::new().unwrap();
            waker = Some(wake.waker());
            let serving = Serving {
                wake,
                glass: manner.cells.then(Glass::default),
                zemes: manner.zemes,
                cards: manner.cards,
                store: store.clone(),
                knocking: Vec::new(),
                first: None,
                parted: false,
                moved: None,
                pictures: HashMap::new(),
                refuse: 0,
                refuse_card: None,
                misfit: false,
                lag: std::time::Duration::ZERO,
                ignore: false,
            };
            thread = Some(std::thread::spawn(move || serving.run(&listener, &taken)));
        }
        Self { path, orders, waker, thread }
    }

    fn order(&self, order: Order) {
        // nobody is there to hear it at a dead one
        let _ = self.orders.send(order);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // the thread ends when nobody can order anything any more
        self.orders = channel().0;
        let failed = self.thread.take().is_some_and(|thread| thread.join().is_err());
        let _ = std::fs::remove_file(&self.path);
        assert!(!failed || std::thread::panicking(), "the terminal's own thread failed");
    }
}

struct Serving {
    wake: Wake,
    glass: Option<Glass>,
    zemes: Zemes,
    cards: Cards,
    store: Arc<Mutex<Store>>,
    /// Connections nobody has said hello on.
    knocking: Vec<Packets>,
    first: Option<Packets>,
    /// It has sent the program to another one since.
    parted: bool,
    moved: Option<Packets>,
    pictures: HashMap<u32, Shared>,
    refuse: u32,
    refuse_card: Option<u32>,
    misfit: bool,
    lag: std::time::Duration,
    ignore: bool,
}

/// A picture that came over the connection.
#[derive(Default)]
struct Shared {
    generation: u32,
    size: Size,
    alpha: bool,
    buffers: Vec<Mapped>,
    /// Where the first row begins in each.
    offset: u32,
    /// The buffer on the screen, and what was in it when it came.
    shown: Option<(u32, u64, Vec<u8>)>,
    frame: u64,
}

pub fn message(kind: u16, attached: usize, body: &[u32]) -> Vec<u8> {
    let len = 8 + body.len() as u32 * 4;
    let mut m = len.to_le_bytes().to_vec();
    m.extend_from_slice(&kind.to_le_bytes());
    m.extend_from_slice(&(attached as u16).to_le_bytes());
    m.extend(body.iter().flat_map(|v| v.to_le_bytes()));
    m
}

pub fn word(m: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(m[at..at + 4].try_into().unwrap())
}

const CARD: u32 = 1;
const FENCE: u32 = 2;
const PACE: u32 = 4;
const CELLS: u32 = 16;
const ELSEWHERE: u32 = 32;
const SHAPES: u32 = 64;
const DRAW: u32 = 128;
const TEXT: u32 = 256;
const GLIDE: u32 = 512;
const CELL_SIZE: u32 = 1024;
const MASK: u32 = 2048;
const OVER: u32 = 4096;
const FAINT: u32 = 8192;
const AMONG: u32 = 16384;

fn cell_size(width: u32, height: u32) -> Vec<u8> {
    message(0x800A, 0, &[width, height])
}

impl Serving {
    fn hello(&self, elsewhere: bool) -> Vec<u8> {
        let cards = match self.cards {
            Cards::No => 0,
            Cards::Unfenced => CARD,
            Cards::Fenced => CARD | FENCE,
        };
        let (more, longest) = if elsewhere { (ELSEWHERE, 0) } else { (cards, 4096) };
        let window = [WINDOW as u32, (WINDOW >> 32) as u32];
        let [kind, low, high] = if more & CARD == 0 { [0; 3] } else { [1, window[0], window[1]] };
        let more = if self.glass.is_some() { more | CELLS } else { more };
        let store = self.store.lock().unwrap();
        let more = if store.shapes { more | SHAPES } else { more };
        let more = if store.draws { more | DRAW } else { more };
        let more = if store.writes { more | TEXT } else { more };
        let more = if store.glides { more | GLIDE } else { more };
        let more = if store.cell.is_some() { more | CELL_SIZE | MASK } else { more };
        let more = if store.lays { more | OVER } else { more };
        let more = if store.dims { more | FAINT } else { more };
        let more = if store.shows_among { more | AMONG } else { more };
        let version = if store.older { 1 } else { 2 };
        let body = [version, PACE | more, 1 << 28, 0, longest, longest, 64, kind, low, high, 0, 0];
        message(0x8001, 0, &body)
    }

    fn say_cell(&self) {
        if let Some((width, height)) = self.store.lock().unwrap().cell {
            self.say(&cell_size(width, height), &[]);
        }
    }

    fn run(mut self, listener: &OwnedFd, orders: &Receiver<Order>) {
        loop {
            match orders.try_recv() {
                Ok(Order::Fail(fault)) => self.fail(fault),
                Ok(Order::Look(done)) => {
                    self.look(listener);
                    self.tell();
                    let _ = done.send(());
                    continue;
                }
                Ok(Order::Say { on_first, message }) => {
                    let to = self.moved.as_ref().filter(|_| !on_first).or(self.first.as_ref());
                    // the app may have ended since
                    if let Some(to) = to {
                        assert_ne!(to.send(&message, &[]), Sent::Full);
                    }
                    continue;
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            self.tell();
            let mut fds = vec![PollFd::new(listener, PollFlags::IN)];
            fds.push(PollFd::from_borrowed_fd(self.wake.fd(), PollFlags::IN));
            for one in self.knocking.iter().chain(&self.first).chain(&self.moved) {
                fds.push(PollFd::new(one, PollFlags::IN));
            }
            let _ = poll(&mut fds, Some(&Timespec { tv_sec: 0, tv_nsec: 2_000_000 }));
            // takes note of what woke it
            self.wake.wait([None, None], Some(std::time::Duration::ZERO));
            self.look(listener);
        }
    }

    /// Takes in all that has come.
    fn look(&mut self, listener: &OwnedFd) {
        while let Ok(fd) = rustix::net::accept(listener) {
            self.knocking.push(Packets::from_descriptor(fd).unwrap());
        }
        if self.zemes == Zemes::Mute {
            return;
        }
        for one in std::mem::take(&mut self.knocking) {
            let (mut read, mut attached) = ([0; 4096], Vec::new());
            match one.receive(&mut read, &mut attached) {
                Got::Nothing => self.knocking.push(one),
                // only now does it take the place of the one before
                Got::Message(n) => {
                    self.hang_up();
                    self.first = Some(one);
                    if !self.take(true, &read[..n], &mut attached) {
                        self.hang_up();
                    }
                }
                Got::Over | Got::Cut => {}
            }
        }
        if !self.listen(true) || !self.listen(false) {
            self.hang_up();
        }
        for free in self.glass.as_mut().map(Glass::let_go).unwrap_or_default() {
            self.say(&free, &[]);
        }
    }

    /// Lets the tests see the cells it shows.
    fn tell(&self) {
        if let Some(glass) = &self.glass {
            let mut store = self.store.lock().unwrap();
            (store.glass, store.counts) = (glass.shows(), glass.counts);
            store.drawn.clone_from(&glass.drawn);
            store.placed.clone_from(&glass.placed);
            store.painted.clone_from(&glass.painted);
            store.laid.clone_from(&glass.laid);
            store.among.clone_from(&glass.among);
            store.gliding.clone_from(&glass.gliding);
        }
    }

    /// The program's cells are over: the last ones go onto the terminal's own screen, unless it
    /// has `printed` them there.
    fn leave_cells(&mut self, printed: bool) {
        let Some(glass) = &mut self.glass else { return };
        let last = glass.leave();
        let count = if printed { &mut glass.counts.printed } else { &mut glass.counts.copied };
        *count += usize::from(last.is_some());
        if let Some(sight) = last.filter(|_| !printed) {
            self.store.lock().unwrap().handed = Some(sight);
        }
    }

    fn broken(&self, what: String) -> bool {
        self.store.lock().unwrap().broken.push(what);
        false
    }

    fn hang_up(&mut self) {
        (self.first, self.moved, self.parted) = (None, None, false);
        self.leave_cells(false);
        if let Some(glass) = &mut self.glass {
            glass.forget();
        }
        self.forget();
    }

    /// What came over a connection goes with it.
    fn forget(&mut self) {
        for (id, _) in self.pictures.drain() {
            self.store.lock().unwrap().shared.remove(&id);
        }
    }

    /// Says it over the connection pictures use now.
    fn say(&self, message: &[u8], attached: &[OwnedFd]) {
        let attached: Vec<_> = attached.iter().map(AsFd::as_fd).collect();
        if let Some(to) = self.moved.as_ref().or(self.first.as_ref()) {
            // the program may just have gone
            let sent = to.send(message, &attached);
            assert_ne!(sent, Sent::Full);
        }
    }

    fn move_on(&mut self) {
        let Some(first) = &self.first else { return };
        let (ours, theirs) = Packets::pair().unwrap();
        ours.send(&self.hello(false), &[]);
        first.send(&message(0x8008, 1, &[0, 0]), &[theirs.as_fd()]);
        (self.moved, self.parted) = (Some(ours), true);
        if let Some(glass) = &mut self.glass {
            glass.moved();
        }
        self.forget();
    }

    fn fail(&mut self, fault: Fault) {
        match fault {
            Fault::Refuse => self.refuse += 1,
            Fault::RefuseCard(why) => self.refuse_card = Some(why),
            Fault::Misfit => self.misfit = true,
            Fault::Ignore => self.ignore = true,
            Fault::Keep => {
                if let Some(glass) = &mut self.glass {
                    glass.keep();
                }
            }
            Fault::TakeBack => {
                let gone = self.glass.as_mut().and_then(Glass::take_back);
                if let (Some(gone), Some(first)) = (gone, &self.first) {
                    first.send(&gone, &[]);
                }
                for (&id, p) in &mut self.pictures {
                    if !p.buffers.is_empty() {
                        p.buffers.clear();
                        p.shown = None;
                        let gone = message(0x8004, 0, &[id, p.generation, 8, 0]);
                        if let Some(to) = self.moved.as_ref().or(self.first.as_ref()) {
                            to.send(&gone, &[]);
                        }
                    }
                }
            }
            Fault::Move if self.zemes.moves() => self.move_on(),
            Fault::Unwatched if self.zemes.moves() => {
                self.moved = None;
                if let Some(glass) = &mut self.glass {
                    glass.moved();
                }
                self.forget();
                if let Some(first) = &self.first {
                    first.send(&message(0x8007, 0, &[0, 0]), &[]);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
                self.move_on();
            }
            Fault::Vanish => {
                self.moved = None;
                if let Some(glass) = &mut self.glass {
                    glass.moved();
                }
                self.forget();
            }
            Fault::HangUp => {
                self.knocking.clear();
                self.hang_up();
            }
            Fault::Stall(ms) => std::thread::sleep(std::time::Duration::from_millis(ms)),
            Fault::Lag(ms) => self.lag = std::time::Duration::from_millis(ms),
            Fault::Hide => {
                self.say(&message(0x8007, 0, &[0, 0]), &[]);
                std::thread::sleep(std::time::Duration::from_millis(5));
                self.say(&next(0, 0), &[]);
                for (&id, p) in &self.pictures {
                    self.say(&next(id, p.frame), &[]);
                }
            }
            Fault::Move | Fault::Unwatched | Fault::Lose | Fault::Swallow | Fault::Late => {}
        }
    }

    fn listen(&mut self, on_first: bool) -> bool {
        let mut read = [0; 4096];
        let mut attached = Vec::new();
        loop {
            let from = if on_first { &self.first } else { &self.moved };
            let Some(from) = from else { return true };
            match from.receive(&mut read, &mut attached) {
                Got::Nothing => return true,
                Got::Over => return false,
                Got::Cut => return self.broken("too long".into()),
                Got::Message(n) => {
                    if !self.take(on_first, &read[..n], &mut attached) {
                        return false;
                    }
                }
            }
        }
    }

    fn take(&mut self, on_first: bool, m: &[u8], attached: &mut Vec<OwnedFd>) -> bool {
        if m.len() < 8 || word(m, 0) as usize != m.len() || !m.len().is_multiple_of(8) {
            return self.broken(format!("not a message: {m:?}"));
        }
        let fence = attached.pop();
        let fenced = word(m, 4) == 0x1_0003 && word(m, 20) == 1 && self.cards == Cards::Fenced;
        if fence.is_some() != fenced || !attached.is_empty() {
            return self.broken(format!("a descriptor, or none: {m:?}"));
        }
        let over_moved = self.moved.is_some() && !on_first;
        match word(m, 4) & 0xFFFF {
            0x0001 => {
                let token = if on_first { *TOKEN } else { [b'0'; 32] };
                if m.len() != 48 || m[16..48] != token {
                    return self.broken("a wrong hello".into());
                }
                if on_first && self.zemes.elsewhere() {
                    self.say(&self.hello(true), &[]);
                    if self.zemes == Zemes::Elsewhere {
                        self.move_on();
                    }
                } else if on_first {
                    self.say(&self.hello(false), &[]);
                    self.say_cell();
                } else {
                    // the window it moved to has the program's hello now
                    self.say_cell();
                }
                true
            }
            0x0005 if self.glass.is_some() => {
                let trouble = if self.ignore {
                    Some(Trouble::Ignored)
                } else if self.refuse > 0 {
                    self.refuse -= 1;
                    Some(Trouble::Refused)
                } else {
                    std::mem::take(&mut self.misfit).then_some(Trouble::Misfit)
                };
                let glass = self.glass.as_mut().unwrap();
                let store = self.store.lock().unwrap();
                (glass.draws, glass.writes) = (store.draws, store.writes);
                (glass.older, glass.most_drawn) = (store.older, store.most_drawn);
                (glass.paints, glass.lays) = (store.cell.is_some(), store.lays);
                glass.shows_among = store.shows_among;
                drop(store);
                match glass.ring(m, trouble) {
                    _ if !on_first => self.broken("a question for cells to the window".into()),
                    Ok(Some((answer, made))) => {
                        let made: Vec<_> = made.iter().map(AsFd::as_fd).collect();
                        self.first.as_ref().unwrap().send(&answer, &made);
                        true
                    }
                    Ok(None) => true,
                    Err(what) => self.broken(what),
                }
            }
            0x0006 if self.glass.is_some() => {
                let late = on_first && self.moved.is_some();
                match self.glass.as_mut().unwrap().frame(m, late) {
                    Ok(free) => {
                        free.iter().for_each(|free| self.say(free, &[]));
                        true
                    }
                    Err(what) => self.broken(what),
                }
            }
            0x0004 if self.glass.is_some() && word(m, 8) == 0 => {
                if !on_first {
                    return self.broken("the end of the cells to the window".into());
                }
                self.leave_cells(word(m, 12) == 1);
                true
            }
            // said before the program had read of the move
            _ if self.zemes == Zemes::Moving && self.parted && on_first => true,
            _ if self.zemes.elsewhere() && !over_moved => {
                self.broken("a picture over the first connection".into())
            }
            0x0002 => self.picture(m),
            0x0003 => self.ready(m, fence.as_ref()),
            0x0004 => {
                let id = word(m, 8);
                self.pictures.remove(&id);
                self.store.lock().unwrap().shared.remove(&id);
                true
            }
            other => self.broken(format!("message {other:#x}")),
        }
    }

    fn picture(&mut self, m: &[u8]) -> bool {
        let (id, generation) = (word(m, 8), word(m, 12));
        let size = Size::new(word(m, 20) as i32, word(m, 24) as i32);
        let device = u64::from(word(m, 48)) | u64::from(word(m, 52)) << 32;
        let modifiers = m[72..].chunks(8).map(|m| u64::from_le_bytes(m.try_into().unwrap()));
        let modifiers: Vec<u64> = modifiers.collect();
        let on_card = word(m, 16) == 2;
        let right = match word(m, 16) {
            1 => device == 0 && word(m, 56) == 0 && modifiers.is_empty(),
            2 if self.cards == Cards::No => false,
            2 => device == DEVICE && word(m, 56) == 1 && (1..=64).contains(&modifiers.len()),
            _ => false,
        };
        let listed = word(m, 64) as usize == modifiers.len();
        if !right || !listed || id == 0 || size.w < 1 || size.h < 1 {
            return self.broken(format!("a wrong picture: {m:?}"));
        }
        let last = self.pictures.get(&id).map_or(0, |p| p.generation);
        if generation <= last {
            return self.broken(format!("generation {generation} after {last}"));
        }
        if self.ignore {
            return true;
        }
        if self.refuse > 0 {
            self.refuse -= 1;
            self.say(&message(0x8003, 0, &[id, generation, 1, 0]), &[]);
            return true;
        }
        if on_card && let Some(why) = self.refuse_card.take() {
            self.say(&message(0x8003, 0, &[id, generation, why, 0]), &[]);
            return true;
        }
        // rows need not follow each other without a gap
        let (offset, gap) = if on_card { (OFFSET, 256) } else { (0, 64) };
        let stride = (size.w as u32 * 4).next_multiple_of(gap);
        let len = offset + stride * size.h as u32;
        let count = if word(m, 60) == 1 { 1 } else { 3 };
        let made: Vec<OwnedFd> = (0..count).map(|_| memory(len.into())).collect();
        let p = self.pictures.entry(id).or_default();
        p.alpha = word(m, 28) == 0x3432_5241;
        p.buffers = made.iter().map(|fd| Mapped::sealed(fd, len as usize).unwrap()).collect();
        (p.generation, p.size, p.offset, p.shown) = (generation, size, offset, None);
        let format = word(m, 28);
        let (w, h) = (size.w as u32, size.h as u32);
        let kind = word(m, 16);
        let mut modifier = modifiers.first().copied().unwrap_or(0);
        if on_card && std::mem::take(&mut self.misfit) {
            modifier += 1;
        }
        let modifier = [modifier as u32, (modifier >> 32) as u32];
        let [low, high] = modifier;
        let body =
            [id, generation, count, kind, w, h, format, stride, offset, 0, low, high, len, 0];
        self.say(&message(0x8002, made.len(), &body), &made);
        true
    }

    fn ready(&mut self, m: &[u8], fence: Option<&OwnedFd>) -> bool {
        std::thread::sleep(self.lag);
        if let Some(fence) = fence {
            let limit = Timespec { tv_sec: 5, tv_nsec: 0 };
            if poll(&mut [PollFd::new(fence, PollFlags::IN)], Some(&limit)) != Ok(1) {
                return self.broken("a frame that is never done".into());
            }
        }
        let (id, generation, buffer) = (word(m, 8), word(m, 12), word(m, 16));
        let frame = u64::from(word(m, 24)) | u64::from(word(m, 28)) << 32;
        let Some(p) = self.pictures.get_mut(&id) else {
            return self.broken(format!("a frame of picture {id}, which is not there"));
        };
        if generation < p.generation {
            return true; // sent before the program knew of the new one
        }
        if generation > p.generation || frame <= p.frame {
            let had = (p.generation, p.frame);
            return self.broken(format!("generation {generation} frame {frame} after {had:?}"));
        }
        p.frame = frame;
        let Some(memory) = p.buffers.get(buffer as usize) else {
            // taken back a moment ago
            return p.buffers.is_empty() || self.broken(format!("buffer {buffer}"));
        };
        let rects = word(m, 40) as usize;
        let (w, h) = (p.size.w as u32, p.size.h as u32);
        for at in (0..rects).map(|n| 48 + n * 16) {
            let [x, y, rw, rh] = [0, 4, 8, 12].map(|o| word(m, at + o));
            if rw == 0 || rh == 0 || x + rw > w || y + rh > h {
                return self.broken(format!("changed {x},{y} {rw}x{rh} of {w}x{h}"));
            }
        }
        if rects > 0 && p.shown.is_none() {
            return self.broken(format!("generation {generation} begins with a part of a frame"));
        }
        let bytes = memory.bytes()[p.offset as usize..].to_vec();
        let stride = bytes.len() / h as usize;
        // only what is said to have changed is looked at, as a terminal does that uploads
        // no more than that
        let mut store = self.store.lock().unwrap();
        let (size, rgba) =
            store.shared.entry(id).or_insert_with(|| (p.size, vec![0; (w * h * 4) as usize]));
        let whole = rects == 0;
        if *size != p.size {
            (*size, *rgba) = (p.size, vec![0; (w * h * 4) as usize]);
        }
        let mut upload = |x: u32, y: u32, rw: u32, rh: u32| {
            for (y, x) in (y..y + rh).flat_map(|y| (x..x + rw).map(move |x| (y, x))) {
                let from = &bytes[y as usize * stride + x as usize * 4..][..4];
                let alpha = if p.alpha { from[3] } else { 255 };
                let to = (y * w + x) as usize * 4;
                rgba[to..to + 4].copy_from_slice(&[from[2], from[1], from[0], alpha]);
            }
        };
        if whole {
            upload(0, 0, w, h);
        } else {
            for at in (0..rects).map(|n| 48 + n * 16) {
                upload(word(m, at), word(m, at + 4), word(m, at + 8), word(m, at + 12));
            }
        }
        drop(store);
        let before = p.shown.replace((buffer, frame, bytes));
        if let Some((buffer, frame, bytes)) = before {
            if p.buffers[buffer as usize].bytes()[p.offset as usize..] != bytes {
                return self.broken(format!("frame {frame} was written to while it was shown"));
            }
            let free = [id, generation, buffer, 0, frame as u32, (frame >> 32) as u32];
            self.say(&message(0x8005, 0, &free), &[]);
        }
        self.say(&next(id, frame), &[]);
        true
    }
}

fn next(id: u32, frame: u64) -> Vec<u8> {
    shown(id, frame, crate::terminal::pictures::monotonic(), [16_666_667, 0])
}

fn shown(id: u32, frame: u64, at: u64, [refresh, lead]: [u32; 2]) -> Vec<u8> {
    let words = [frame as u32, (frame >> 32) as u32, at as u32, (at >> 32) as u32];
    message(0x8006, 0, &[id, 0, words[0], words[1], words[2], words[3], refresh, lead])
}

pub fn memory(len: u64) -> OwnedFd {
    let flags = MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC;
    let fd = rustix::fs::memfd_create("qxtui-test", flags).unwrap();
    rustix::fs::ftruncate(&fd, len).unwrap();
    rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW).unwrap();
    fd
}
