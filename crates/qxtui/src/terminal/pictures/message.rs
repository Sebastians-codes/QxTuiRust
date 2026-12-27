//! The messages of Zemes (docs/PICTURE-PROTOCOL.md §4), as a program writes and reads them.
//! Every number is little-endian; every message starts with its length, its type and how many
//! descriptors came with it.

use crate::Rect;

/// The longest message.
pub const LONGEST: usize = 4096;

/// The version spoken here.
pub const VERSION: u16 = 1;

/// Feature bits.
pub const PACE: u32 = 1 << 2;
pub const ELSEWHERE: u32 = 1 << 5;

/// The kind of buffer asked for: memory.
pub const MEMORY: u32 = 1;

/// The two formats every terminal takes, as DRM names them.
pub const XR24: u32 = 0x3432_5258;
pub const AR24: u32 = 0x3432_5241;

/// Most rectangles in a `Ready`.
pub const MOST_RECTS: usize = 16;

pub type Token = [u8; 32];

/// What a program asks buffers for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub picture: u32,
    pub generation: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    /// 0: none, 1: straight.
    pub alpha: u32,
    /// 0: as the terminal likes.
    pub buffers: u32,
}

/// A ring the terminal made, as it lies in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ring {
    pub picture: u32,
    pub generation: u32,
    pub count: u16,
    pub flags: u16,
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub stride: u32,
    pub offset: u64,
    /// Bytes of one buffer.
    pub size: u64,
}

/// A message from the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Hello {
        version: u16,
        features: u32,
        /// Longest sides; they say nothing where pictures go elsewhere.
        width: u32,
        height: u32,
    },
    Buffers(Ring),
    Refused {
        picture: u32,
        generation: u32,
        why: u32,
    },
    Gone {
        picture: u32,
        generation: u32,
    },
    Free {
        picture: u32,
        generation: u32,
        buffer: u32,
    },
    Next {
        picture: u32,
        frame: u64,
        /// Nanoseconds on the monotonic clock; 0: not known.
        at: u64,
        refresh: u32,
    },
    /// Picture 0: all of them.
    Hidden(u32),
    /// With the descriptor of the connection to go on with.
    Move,
    End(u32),
    /// Not known here: passed over.
    Unknown,
}

fn u16_at(m: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([m[at], m[at + 1]])
}

fn u32_at(m: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([m[at], m[at + 1], m[at + 2], m[at + 3]])
}

fn u64_at(m: &[u8], at: usize) -> u64 {
    u64::from(u32_at(m, at)) | u64::from(u32_at(m, at + 4)) << 32
}

/// Reads one message that came with `attached` descriptors; `None` when it cannot be one.
pub fn read(m: &[u8], attached: usize) -> Option<Said> {
    let whole =
        m.len() >= 8 && u32_at(m, 0) as usize == m.len() && usize::from(u16_at(m, 6)) == attached;
    if !whole {
        return None;
    }
    let kind = u16_at(m, 4);
    let shortest = match kind {
        0x8001 => 56,
        0x8002 => 64,
        0x8003 | 0x8004 => 24,
        0x8005 => 32,
        0x8006 => 40,
        0x8007..=0x8009 => 16,
        _ => return Some(Said::Unknown),
    };
    let descriptors = match kind {
        0x8002 => usize::from(u16_at(m, 16.min(m.len() - 2))),
        0x8008 => 1,
        _ => 0,
    };
    if m.len() < shortest || attached != descriptors {
        return None;
    }
    let (picture, generation) = (u32_at(m, 8), u32_at(m, 12));
    Some(match kind {
        0x8001 => Said::Hello {
            version: u16_at(m, 8),
            features: u32_at(m, 12),
            width: u32_at(m, 24),
            height: u32_at(m, 28),
        },
        0x8002 => Said::Buffers(Ring {
            picture,
            generation,
            count: u16_at(m, 16),
            flags: u16_at(m, 18),
            kind: u32_at(m, 20),
            width: u32_at(m, 24),
            height: u32_at(m, 28),
            format: u32_at(m, 32),
            stride: u32_at(m, 36),
            offset: u64_at(m, 40),
            size: u64_at(m, 56),
        }),
        0x8003 => Said::Refused { picture, generation, why: u32_at(m, 16) },
        0x8004 => Said::Gone { picture, generation },
        0x8005 => Said::Free { picture, generation, buffer: u32_at(m, 16) },
        0x8006 => {
            Said::Next { picture, frame: u64_at(m, 16), at: u64_at(m, 24), refresh: u32_at(m, 32) }
        }
        0x8007 => Said::Hidden(picture),
        0x8008 => Said::Move,
        _ => Said::End(u32_at(m, 8)),
    })
}

/// A message being written; none from here is longer.
#[derive(Clone, Copy, Debug)]
pub struct Bytes {
    bytes: [u8; 48 + 16 * MOST_RECTS],
    len: usize,
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Bytes {
    fn new(kind: u16) -> Self {
        let empty = Self { bytes: [0; 48 + 16 * MOST_RECTS], len: 4 };
        empty.put(&kind.to_le_bytes()).put(&[0; 2])
    }

    fn put(mut self, v: &[u8]) -> Self {
        self.bytes[self.len..self.len + v.len()].copy_from_slice(v);
        self.len += v.len();
        self
    }

    fn u32(self, v: u32) -> Self {
        self.put(&v.to_le_bytes())
    }

    fn u64(self, v: u64) -> Self {
        self.put(&v.to_le_bytes())
    }

    fn done(mut self) -> Self {
        let len = self.len as u32;
        self.bytes[..4].copy_from_slice(&len.to_le_bytes());
        self
    }
}

pub fn hello(token: &Token) -> Bytes {
    Bytes::new(0x0001).u32(VERSION.into()).u32(PACE).put(token).done()
}

pub fn picture(w: &Wanted) -> Bytes {
    let m = Bytes::new(0x0002).u32(w.picture).u32(w.generation).u32(MEMORY);
    let m = m.u32(w.width).u32(w.height).u32(w.format).u32(0).u32(w.alpha);
    m.u64(0).u64(0).u32(0).u32(w.buffers).u32(0).u32(0).done()
}

/// `changed` are at most [`MOST_RECTS`] parts of the picture; none: all of it.
pub fn ready(
    picture: u32,
    generation: u32,
    buffer: u32,
    frame: u64,
    began: u64,
    changed: &[Rect],
) -> Bytes {
    debug_assert!(changed.len() <= MOST_RECTS);
    let m = Bytes::new(0x0003).u32(picture).u32(generation).u32(buffer).u32(0);
    let mut m = m.u64(frame).u64(began).u32(changed.len() as u32).u32(0);
    for r in changed {
        m = [r.x, r.y, r.w, r.h].iter().fold(m, |m, &v| m.u32(v as u32));
    }
    m.done()
}

pub fn drop(picture: u32) -> Bytes {
    Bytes::new(0x0004).u32(picture).u32(0).done()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers of a message's body, four bytes each.
    fn words(m: &[u8]) -> Vec<u32> {
        (8..m.len()).step_by(4).map(|at| u32_at(m, at)).collect()
    }

    fn head(m: &[u8]) -> (usize, u16, u16) {
        (u32_at(m, 0) as usize, u16_at(m, 4), u16_at(m, 6))
    }

    #[test]
    fn what_is_said_lies_where_the_protocol_has_it() {
        let m = hello(b"0123456789abcdef0123456789abcdef");
        assert_eq!((head(&m), m.len()), ((48, 1, 0), 48));
        assert_eq!((u32_at(&m, 8), u32_at(&m, 12), &m[16..20]), (1, PACE, &b"0123"[..]));

        let wanted = Wanted {
            picture: 5,
            generation: 6,
            width: 7,
            height: 8,
            format: AR24,
            alpha: 1,
            buffers: 3,
        };
        let m = picture(&wanted);
        assert_eq!((head(&m), m.len()), ((72, 2, 0), 72));
        assert_eq!(words(&m), [5, 6, 1, 7, 8, AR24, 0, 1, 0, 0, 0, 0, 0, 3, 0, 0]);

        let m = ready(5, 6, 2, 1 << 32 | 9, 10, &[Rect::new(1, 2, 3, 4)]);
        assert_eq!((head(&m), m.len()), ((64, 3, 0), 64));
        assert_eq!(words(&m), [5, 6, 2, 0, 9, 1, 10, 0, 1, 0, 1, 2, 3, 4]);
        assert_eq!(ready(5, 6, 2, 9, 0, &[Rect::default(); MOST_RECTS]).len(), 304);

        let m = drop(5);
        assert_eq!((head(&m), words(&m)), ((16, 4, 0), vec![5, 0]));
    }

    fn said(kind: u16, attached: u16, body: &[u32]) -> Vec<u8> {
        let mut m = (8 + body.len() as u32 * 4).to_le_bytes().to_vec();
        m.extend([kind.to_le_bytes(), attached.to_le_bytes()].concat());
        m.extend(body.iter().flat_map(|v| v.to_le_bytes()));
        m
    }

    #[test]
    fn what_the_terminal_says_is_read() {
        let m = said(0x8001, 0, &[1, 36, 0, 0, 800, 600, 4, 0, 0, 0, 1, 0]);
        let hello = Said::Hello { version: 1, features: 36, width: 800, height: 600 };
        assert_eq!(read(&m, 0), Some(hello));

        let body = [5, 6, 3, 1, 70, 80, XR24, 320, 64, 0, 0, 0, 25_664, 0];
        let ring = Ring {
            picture: 5,
            generation: 6,
            count: 3,
            flags: 0,
            kind: 1,
            width: 70,
            height: 80,
            format: XR24,
            stride: 320,
            offset: 64,
            size: 25_664,
        };
        assert_eq!(read(&said(0x8002, 3, &body), 3), Some(Said::Buffers(ring)));
        // descriptors that got lost, or more than there are buffers
        assert_eq!(read(&said(0x8002, 3, &body), 2), None);
        assert_eq!(read(&said(0x8002, 2, &body), 2), None);

        let short = [
            (0x8003, vec![5, 6, 2, 0], Said::Refused { picture: 5, generation: 6, why: 2 }),
            (0x8004, vec![5, 6, 8, 0], Said::Gone { picture: 5, generation: 6 }),
            (0x8005, vec![5, 6, 2, 1, 9, 0], Said::Free { picture: 5, generation: 6, buffer: 2 }),
            (
                0x8006,
                vec![5, 0, 9, 1, 7, 0, 16, 0],
                Said::Next { picture: 5, frame: 1 << 32 | 9, at: 7, refresh: 16 },
            ),
            (0x8007, vec![5, 0], Said::Hidden(5)),
            (0x8009, vec![4, 3], Said::End(4)),
            (0x9000, vec![], Said::Unknown),
        ];
        for (kind, mut body, want) in short {
            assert_eq!(read(&said(kind, 0, &body), 0), Some(want));
            // a later version may say more at the end
            body.extend([1, 2]);
            assert_eq!(read(&said(kind, 0, &body), 0), Some(want));
            body.truncate(1);
            let cut = read(&said(kind, 0, &body), 0);
            assert_eq!(cut.is_some(), want == Said::Unknown, "{kind:#x}");
        }
        assert_eq!(read(&said(0x8008, 1, &[0, 0]), 1), Some(Said::Move));
        assert_eq!(read(&said(0x8008, 1, &[0, 0]), 0), None);
    }

    #[test]
    fn what_is_no_message_is_not_read() {
        let good = said(0x8007, 0, &[5, 0]);
        for len in 0..good.len() {
            assert_eq!(read(&good[..len], 0), None);
        }
        let mut long = good.clone();
        long.push(0);
        assert_eq!(read(&long, 0), None);
    }
}
