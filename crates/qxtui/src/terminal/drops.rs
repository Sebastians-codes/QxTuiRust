//! Drops from other programs, by kitty's drag protocol (OSC 72): what the terminal says of one,
//! and what is said back.

use std::collections::VecDeque;
use std::fmt::Write as _;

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
    /// The terminal has the protocol.
    Supported,
    /// Something said of a drag could not be kept: what it is about can't be trusted.
    Lost,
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
            b'q' => Some(DropEvent::Supported),
            b'R' => Some(DropEvent::Failed { index: index()? }),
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
            read(&["", "t=r;abc", "t=r:x=0;", "t=m:x=z", "t=q;", "junk;junk"]),
            [DropEvent::Supported, DropEvent::Supported]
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
