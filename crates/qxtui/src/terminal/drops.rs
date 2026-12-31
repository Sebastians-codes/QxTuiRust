//! Drops from other programs, by kitty's drag protocol (OSC 72): what the terminal says of one,
//! and what is said back.

use std::collections::VecDeque;
use std::fmt::Write as _;

use super::pictures::kitty::base64;
use crate::{Point, Size};

/// What opens a sequence of the protocol, behind `ESC ]`.
pub(super) const PREFIX: &[u8] = b"72;";

/// The longest sequence read: a chunk's 4096 bytes and its keys.
pub(super) const LONGEST: usize = 4096 + 256;

/// The longest list of kinds kept, however many chunks say it.
const LONGEST_LIST: usize = 64 * 1024;

/// The most data taken from one drop.
pub(crate) const MOST_DATA: usize = 16 << 20;

/// The most events kept unread.
const MOST_WAITING: usize = 256;

/// Says that drops are taken, and asks whether the terminal has the protocol at all: its
/// answer is how a paste there is known to be none of a drop.
pub const ACCEPT: &[u8] = b"\x1b]72;t=q\x1b\\\x1b]72;t=a\x1b\\";

/// Says that they no longer are.
pub const REFUSE_ALL: &[u8] = b"\x1b]72;t=A\x1b\\";

/// The operations a drag allows, as bits, and the one a drop performs.
pub const COPY: u8 = 1;
pub const MOVE: u8 = 2;

/// Says that no drag is started any more.
pub const OFFER_OFF: &[u8] = b"\x1b]72;t=o:x=2\x1b\\";

/// Calls off the drag that was asked for.
pub const CANCEL: &[u8] = b"\x1b]72;t=E:y=-1\x1b\\";

/// The most bytes a chunk carries: 4096 of base64.
const CHUNK: usize = 3072;

/// The kinds a marked drag offers beside its files, each with the mark after it. A target
/// accepts the one for what it will do, which the source hears: that the drag itself is for
/// copying only says nothing of what a target that knows the mark does on its own.
pub const MARK_COPY: &str = "application/x-drag-mark.copy.";
pub const MARK_MOVE: &str = "application/x-drag-mark.move.";

/// The kind a drag offers when its pictures say what a drop will do, so that the target need not
/// say it too. It has nothing behind it, as the marks.
pub const SIGNS: &str = "application/x-drag-signs";

/// Says that drags of files can be started, and asks what the terminal knows of them. It hands
/// files to other windows only from a program on its own machine, which `machine` shows: see
/// [`machine_id`].
pub fn offer_on(machine: Option<&str>) -> Vec<u8> {
    format!("\x1b]72;t=q\x1b\\\x1b]72;t=o:x=1;{}\x1b\\", machine.unwrap_or("")).into_bytes()
}

/// Offers the files in `uri_list` for a drag from the press that is held: to copy or move,
/// or with a `mark` to copy only. `signs`: the [`picture`]s that follow say what a drop does.
/// [`START`] begins it.
pub fn offer(uri_list: &[u8], mark: &str, signs: bool) -> Vec<u8> {
    let (operations, marks) = match mark {
        "" => (3, String::new()),
        _ => (1, format!(" {MARK_COPY}{mark} {MARK_MOVE}{mark}")),
    };
    // behind the marks: which of them a target accepted is told by its place
    let said = if signs { format!(" {SIGNS}") } else { String::new() };
    let mut out =
        format!("\x1b]72;t=o:o={operations};text/uri-list{marks}{said}\x1b\\").into_bytes();
    // names with nothing behind them
    let names = marks.split_ascii_whitespace().chain(said.split_ascii_whitespace()).count();
    for at in 1..=names {
        out.extend_from_slice(format!("\x1b]72;t=p:x={at}:m=0\x1b\\").as_bytes());
    }
    for chunk in uri_list.chunks(CHUNK) {
        out.extend_from_slice(b"\x1b]72;t=p:x=0:m=1;");
        base64(chunk, &mut out);
        out.extend_from_slice(b"\x1b\\");
    }
    out.extend_from_slice(b"\x1b]72;t=p:x=0:m=0\x1b\\");
    out
}

/// Begins the drag that was offered.
pub const START: &[u8] = b"\x1b]72;t=P:x=-1\x1b\\";

/// Adds picture `index`, from 0, of what is offered: RGBA pixels. `hold` is the one the pointer
/// holds it by, for a terminal that knows of it; any other hangs it by its upper left corner.
pub fn picture(out: &mut Vec<u8>, index: usize, size: Size, hold: Option<Point>, rgba: &[u8]) {
    let last = rgba.len().div_ceil(CHUNK).saturating_sub(1);
    for (at, chunk) in rgba.chunks(CHUNK).enumerate() {
        let mut keys = format!("\x1b]72;t=p:x=-{}", index + 1);
        if at == 0 {
            _ = write!(keys, ":y=32:X={}:Y={}", size.w, size.h);
            if let Some(hold) = hold {
                _ = write!(keys, ":h={}:v={}", hold.x, hold.y);
            }
        }
        _ = write!(keys, ":m={};", u8::from(at < last));
        out.extend_from_slice(keys.as_bytes());
        base64(chunk, out);
        out.extend_from_slice(b"\x1b\\");
    }
}

/// Has the running drag show its picture `index`.
pub fn show(index: usize) -> Vec<u8> {
    format!("\x1b]72;t=P:x={index}\x1b\\").into_bytes()
}

/// The machine id of the protocol, from what `/etc/machine-id` holds.
pub fn machine_id(content: &[u8]) -> String {
    const KEY: &[u8] = b"tty-dnd-protocol-machine-id";
    let pad = |with: u8| {
        let mut block = [with; 64];
        KEY.iter().zip(&mut block).for_each(|(k, b)| *b ^= k);
        block
    };
    let inner = sha256(&[&pad(0x36)[..], content.trim_ascii_end()].concat());
    let outer = sha256(&[&pad(0x5c)[..], &inner].concat());
    outer.iter().fold(String::from("1:"), |mut id, byte| {
        _ = write!(id, "{byte:02x}");
        id
    })
}

#[rustfmt::skip]
const ROUNDS: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(message: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut padded = message.to_vec();
    padded.push(0x80);
    padded.resize((padded.len() + 8).next_multiple_of(64) - 8, 0);
    padded.extend_from_slice(&(message.len() as u64 * 8).to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_be_bytes(*bytes);
        }
        for i in 16..64 {
            let (a, b) = (w[i - 15], w[i - 2]);
            let s0 = a.rotate_right(7) ^ a.rotate_right(18) ^ (a >> 3);
            let s1 = b.rotate_right(17) ^ b.rotate_right(19) ^ (b >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = state;
        for (word, round) in w.iter().zip(ROUNDS) {
            let [a, b, c, d, e, f, g, h] = v;
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let one = h.wrapping_add(s1).wrapping_add((e & f) ^ (!e & g));
            let one = one.wrapping_add(round).wrapping_add(*word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let two = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            v = [one.wrapping_add(two), a, b, c, d.wrapping_add(one), e, f, g];
        }
        state.iter_mut().zip(v).for_each(|(s, v)| *s = s.wrapping_add(v));
    }
    let mut out = [0; 32];
    for (bytes, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(state) {
        *bytes = word.to_be_bytes();
    }
    out
}

/// What the terminal says of a drag from another program. Cells count from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropEvent {
    /// It is over a cell. `kinds`, separated by spaces, come with its first report and when
    /// they change.
    Over { x: i32, y: i32, allowed: u8, kinds: Option<String> },
    /// It left the window.
    Left,
    /// It was let go. Its data can be asked for now.
    Dropped { x: i32, y: i32, allowed: u8, kinds: String },
    /// A piece of the data of the kind `index`, counted from 1.
    Data { index: u32, bytes: Vec<u8> },
    /// All of it is here.
    Complete { index: u32 },
    /// It can't be had: the drop is over.
    Failed { index: u32 },
    /// The terminal has the protocol. `holds`: a [`picture`] can say where it is held.
    /// `pictures`: it shows them at all, which only one that says `icon=0` does not.
    Supported { holds: bool, pictures: bool },
    /// Something said of a drag could not be kept: what it is about can't be trusted.
    Lost,
    /// The press on a cell has become the gesture that drags: a drag can be asked for.
    Gesture,
    /// The drag asked for is the window system's now.
    Started,
    /// There is none: the press was over, or it isn't allowed.
    Refused,
    /// What a drop of the dragged files would do where they are now (0: nothing).
    Action(u8),
    /// A target accepts the kind at `index` of those offered, counted from 0.
    Accepted(i32),
    /// The drag asked for is over.
    Finished { cancelled: bool },
}

/// What is answered to a drag over the window: the operation a drop would perform (0: none),
/// and the kind wanted.
pub fn answer(operation: u8, kind: &str) -> Vec<u8> {
    let mut out = format!("\x1b]72;t=m:o={operation}");
    if operation != 0 {
        _ = write!(out, ";{kind}");
    }
    out.push_str("\x1b\\");
    out.into_bytes()
}

/// Asks for the data of the kind `index` of what was dropped.
pub fn ask(index: u32) -> Vec<u8> {
    format!("\x1b]72;t=r:x={index}\x1b\\").into_bytes()
}

/// Ends the drop, saying what was done with it (0: nothing).
pub fn finish(operation: u8) -> Vec<u8> {
    format!("\x1b]72;t=r:o={operation}\x1b\\").into_bytes()
}

#[derive(Clone, Copy, Debug, Default)]
struct Keys {
    kind: u8,
    x: i32,
    y: i32,
    allowed: u8,
}

/// Puts a message together from its chunks.
#[derive(Debug, Default)]
pub(super) struct Assembler {
    /// Only the first of a run of chunks has to say what they are.
    keys: Keys,
    list: Vec<u8>,
    base64: Base64,
}

impl Assembler {
    /// Reads one sequence, without its prefix and terminator.
    pub(super) fn read(&mut self, body: &[u8]) -> Option<DropEvent> {
        let semi = body.iter().position(|&b| b == b';');
        let (meta, payload) = match semi {
            Some(at) => (&body[..at], &body[at + 1..]),
            None => (body, &[][..]),
        };
        let mut keys = Keys::default();
        let mut more = false;
        for pair in meta.split(|&b| b == b':') {
            let [key, b'=', value @ ..] = pair else { continue };
            let number = || std::str::from_utf8(value).ok()?.parse::<i32>().ok();
            match key {
                b't' => keys.kind = value.first().copied().unwrap_or(0),
                b'x' => keys.x = number()?,
                b'y' => keys.y = number()?,
                b'o' => keys.allowed = number().map_or(0, |o| o as u8 & (COPY | MOVE)),
                b'm' => more = value == b"1",
                _ => {}
            }
        }
        if keys.kind == 0 {
            keys = self.keys;
        } else {
            if keys.kind != self.keys.kind || keys.x != self.keys.x {
                self.list.clear();
                self.base64 = Base64::default();
            }
            self.keys = keys;
        }
        let index = || u32::try_from(keys.x).ok().filter(|&index| index > 0);
        match keys.kind {
            b'm' | b'M' => {
                let room = LONGEST_LIST.saturating_sub(self.list.len());
                self.list.extend_from_slice(&payload[..payload.len().min(room)]);
                if more {
                    return None;
                }
                let kinds = String::from_utf8_lossy(&std::mem::take(&mut self.list)).into_owned();
                let Keys { x, y, allowed, .. } = keys;
                if keys.kind == b'M' {
                    Some(DropEvent::Dropped { x, y, allowed, kinds })
                } else if x < 0 || y < 0 {
                    Some(DropEvent::Left)
                } else {
                    let kinds = (!kinds.is_empty()).then_some(kinds);
                    Some(DropEvent::Over { x, y, allowed, kinds })
                }
            }
            b'r' if !payload.is_empty() => {
                let bytes = self.base64.decode(payload);
                Some(DropEvent::Data { index: index()?, bytes })
            }
            b'r' if !more => {
                self.base64 = Base64::default();
                Some(DropEvent::Complete { index: index()? })
            }
            b'q' => {
                let says = |what: &[u8]| payload.split(|&b| b == b':').any(|said| said == what);
                let (holds, pictures) = (says(b"hot=1"), !says(b"icon=0"));
                Some(DropEvent::Supported { holds, pictures })
            }
            b'R' => Some(DropEvent::Failed { index: index()? }),
            b'o' => Some(DropEvent::Gesture),
            b'E' if payload == b"OK" => Some(DropEvent::Started),
            b'E' => Some(DropEvent::Refused),
            b'e' if keys.x == 1 => Some(DropEvent::Accepted(keys.y)),
            b'e' if keys.x == 2 => Some(DropEvent::Action(keys.allowed)),
            b'e' if keys.x == 4 => Some(DropEvent::Finished { cancelled: keys.y != 0 }),
            _ => None,
        }
    }
}

/// Adds `event` to what waits to be read, `after` so many mouse events. Data and moves are
/// joined to what they follow on, so a large drop read at once stays whole.
pub(super) fn queue(waiting: &mut VecDeque<(DropEvent, u64)>, event: DropEvent, after: u64) {
    use DropEvent::{Data, Over};
    let event = match (waiting.back_mut(), event) {
        (Some((Data { index, bytes }, at)), Data { index: next, bytes: more })
            if *index == next && *at == after =>
        {
            // past the most that is taken it is refused anyway
            if bytes.len() <= MOST_DATA {
                bytes.extend_from_slice(&more);
            }
            return;
        }
        (
            Some((Over { x, y, allowed, kinds }, at)),
            Over { x: nx, y: ny, allowed: na, kinds: nk },
        ) if *at == after => {
            (*x, *y, *allowed) = (nx, ny, na);
            if nk.is_some() {
                *kinds = nk;
            }
            return;
        }
        (_, event) => event,
    };
    if waiting.len() < MOST_WAITING {
        waiting.push_back((event, after));
    } else {
        waiting.clear();
        waiting.push_back((DropEvent::Lost, after));
    }
}

/// Base64 as it arrives: a chunk may end inside a group, or be padded on its own.
#[derive(Debug, Default)]
struct Base64 {
    bits: u32,
    held: u32,
}

impl Base64 {
    fn decode(&mut self, text: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
        for &b in text {
            let six = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    (self.bits, self.held) = (0, 0);
                    continue;
                }
                _ => continue,
            };
            self.bits = (self.bits << 6 | u32::from(six)) & 0xff_ffff;
            self.held += 6;
            if self.held >= 8 {
                self.held -= 8;
                out.push((self.bits >> self.held) as u8);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bodies: &[&str]) -> Vec<DropEvent> {
        let mut assembler = Assembler::default();
        bodies.iter().filter_map(|body| assembler.read(body.as_bytes())).collect()
    }

    #[test]
    fn moves_leaves_and_drops() {
        let got = read(&[
            "t=m:x=3:y=4:X=30:Y=40:o=3;text/uri-list text/plain",
            "t=m:x=4:y=4:o=1",
            "t=m:x=-1:y=-1",
            "t=M:x=1:y=2:o=2:m=1;text/uri",
            "m=0;-list",
        ]);
        assert_eq!(
            got,
            [
                DropEvent::Over {
                    x: 3,
                    y: 4,
                    allowed: 3,
                    kinds: Some("text/uri-list text/plain".into())
                },
                DropEvent::Over { x: 4, y: 4, allowed: 1, kinds: None },
                DropEvent::Left,
                DropEvent::Dropped { x: 1, y: 2, allowed: 2, kinds: "text/uri-list".into() },
            ]
        );
    }

    #[test]
    fn data_in_pieces_however_it_is_cut_and_padded() {
        // "hello world" as one run cut inside a group, then as chunks padded each on its own
        for pieces in [["aGVsbG8gd2", "9ybGQ="], ["aGVsbG8=", "IHdvcmxk"]] {
            let first = format!("t=r:x=1:m=1;{}", pieces[0]);
            let second = format!("m=1;{}", pieces[1]);
            let got = read(&[&first, &second, "m=0"]);
            let bytes: Vec<u8> = got
                .iter()
                .flat_map(|event| match event {
                    DropEvent::Data { index: 1, bytes } => bytes.clone(),
                    _ => Vec::new(),
                })
                .collect();
            assert_eq!(bytes, b"hello world", "{got:?}");
            assert_eq!(got.last(), Some(&DropEvent::Complete { index: 1 }));
        }
    }

    #[test]
    fn errors_and_nonsense() {
        assert_eq!(read(&["t=R:x=2;EPERM:no"]), [DropEvent::Failed { index: 2 }]);
        assert_eq!(
            read(&[
                "",
                "t=r;abc",
                "t=r:x=0;",
                "t=m:x=z",
                "t=q;a=2:hot=1",
                "t=q;icon=0",
                "junk;junk"
            ]),
            [(true, true), (false, false), (false, true)]
                .map(|(holds, pictures)| DropEvent::Supported { holds, pictures })
        );
    }

    #[test]
    fn what_is_said_of_a_drag_asked_for() {
        let got = read(&[
            "t=o:x=3:y=1:X=30:Y=20",
            "t=E;OK",
            "t=E;EPERM",
            "t=e:x=2:o=2",
            "t=e:x=4:y=0",
            "t=e:x=4:y=1",
            "t=e:x=3",
        ]);
        let finished = |cancelled| DropEvent::Finished { cancelled };
        assert_eq!(
            got,
            [
                DropEvent::Gesture,
                DropEvent::Started,
                DropEvent::Refused,
                DropEvent::Action(2),
                finished(false),
                finished(true),
            ]
        );
    }

    #[test]
    fn a_long_list_is_sent_in_chunks_and_ended() {
        let sent = String::from_utf8(offer(&vec![b'a'; CHUNK + 1], "", false)).unwrap();
        let parts: Vec<&str> = sent.split_terminator("\x1b\\").collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "\x1b]72;t=o:o=3;text/uri-list");
        assert_eq!(parts[1].len(), "\x1b]72;t=p:x=0:m=1;".len() + 4096);
        assert_eq!(parts[2], "\x1b]72;t=p:x=0:m=1;YQ==");
        assert_eq!(parts[3], "\x1b]72;t=p:x=0:m=0");
    }

    #[test]
    fn a_picture_says_its_size_once_and_where_it_is_held_only_if_told_to() {
        let sent = |size: Size, hold, rgba: &[u8]| {
            let mut out = Vec::new();
            picture(&mut out, 1, size, hold, rgba);
            let sent = String::from_utf8(out).unwrap();
            sent.split_terminator("\x1b\\").map(str::to_owned).collect::<Vec<_>>()
        };
        let small = sent(Size::new(1, 1), Some(Point::new(3, -4)), b"abc\0");
        assert_eq!(small, ["\x1b]72;t=p:x=-2:y=32:X=1:Y=1:h=3:v=-4:m=0;YWJjAA=="]);
        let large = sent(Size::new(769, 1), None, &[0; 769 * 4]);
        assert_eq!(large.len(), 2);
        assert!(large[0].starts_with("\x1b]72;t=p:x=-2:y=32:X=769:Y=1:m=1;AAAA"));
        assert_eq!(large[1], "\x1b]72;t=p:x=-2:m=0;AAAAAA==");
        assert_eq!(show(1), b"\x1b]72;t=P:x=1\x1b\\");
    }

    #[test]
    fn the_machine_id_is_the_protocols() {
        // as `openssl dgst -sha256 -hmac tty-dnd-protocol-machine-id` has it
        assert_eq!(
            machine_id(b"0123456789abcdef0123456789abcdef\n"),
            "1:a81b6c3c9d37b0caa4a9c6b7de41059238bc101829db2975223b93d39d663b08"
        );
    }

    #[test]
    fn what_is_said_back() {
        assert_eq!(answer(1, "text/uri-list"), b"\x1b]72;t=m:o=1;text/uri-list\x1b\\");
        assert_eq!(answer(0, "text/uri-list"), b"\x1b]72;t=m:o=0\x1b\\");
        assert_eq!(ask(2), b"\x1b]72;t=r:x=2\x1b\\");
        assert_eq!(finish(2), b"\x1b]72;t=r:o=2\x1b\\");
    }
}
