//! The messages of Zemes (docs/PICTURE-PROTOCOL.md §4), as a program writes and reads them.
//! Every number is little-endian; every message starts with its length, its type and how many
//! descriptors came with it.

use crate::render::shared::Moved;
use crate::{Rect, Size};

/// The longest message.
pub const LONGEST: usize = 4096;

/// The version spoken here.
pub const VERSION: u16 = 2;
/// The oldest one spoken. Version 2 takes drawings of any size.
pub const OLDEST: u16 = 1;

/// Feature bits.
pub const CARD: u32 = 1;
pub const FENCE: u32 = 1 << 1;
pub const PACE: u32 = 1 << 2;
pub const CELLS: u32 = 1 << 4;
pub const ELSEWHERE: u32 = 1 << 5;
pub const SHAPES: u32 = 1 << 6;
pub const DRAW: u32 = 1 << 7;
pub const TEXT: u32 = 1 << 8;
pub const GLIDE: u32 = 1 << 9;
pub const CELL_SIZE: u32 = 1 << 10;
pub const MASK: u32 = 1 << 11;
pub const OVER: u32 = 1 << 12;
pub const FAINT: u32 = 1 << 13;
pub const AMONG: u32 = 1 << 14;

/// The kinds of buffers asked for: memory, and memory a graphics card draws into.
pub const MEMORY: u32 = 1;
pub const ON_CARD: u32 = 2;
/// The kind of a ring that holds the screen's cells, and its format: the 12 bytes of
/// [`Cell`](crate::render::Cell).
pub const OF_CELLS: u32 = 4;
pub const CELL: u32 = 1;

/// The number of a card is that of its render node.
const RENDER_NODE: u32 = 1;

/// Why buffers are refused, where it says that asking for them at another size is no use
/// either: the format, the kind, and that there is no memory both cards can use.
pub const NEVER: [u32; 3] = [3, 4, 6];

/// The modifier of plain rows.
pub const PLAIN: u64 = 0;

/// Most modifiers in a `Picture`.
pub const MOST_MODIFIERS: usize = 64;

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

/// A graphics card that draws pictures, and how it can.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    /// The device number (`st_rdev`) of its render node, `/dev/dri/renderD…`.
    pub device: u64,
    /// The DRM modifiers it can draw into for `XR24` and `AR24`, best first: only those with
    /// one plane and without compression. A window that another card draws needs plain rows,
    /// `0`, among them.
    pub modifiers: Vec<u64>,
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
    /// For buffers on a card.
    pub modifier: u64,
    /// Bytes of one buffer.
    pub size: u64,
    /// Bytes of the store of texts, which comes with buffers of cells; 0 where it isn't said.
    pub texts: u64,
    /// For buffers of cells with `SHAPES`: where the shapes lie in one, and how many there is
    /// room for.
    pub area: u64,
    pub records: u32,
    /// With `DRAW` as well: where the lists of drawings lie, and the bytes for them.
    pub drawings: u64,
    pub drawn: u32,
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
        /// The render node of the card that shows the pictures, where the terminal says it.
        card: Option<u64>,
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
        frame: u64,
    },
    Next {
        picture: u32,
        frame: u64,
        /// Nanoseconds on the monotonic clock; 0: not known.
        at: u64,
        refresh: u32,
        /// How long before a refresh a frame is taken to be shown at it; 0: not known.
        lead: u32,
    },
    /// Picture 0: all of them.
    Hidden(u32),
    /// With the descriptor of the connection to go on with.
    Move,
    /// How large a cell of the screen is, in the display's pixels.
    Cell {
        width: u32,
        height: u32,
    },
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
        0x8007..=0x800A => 16,
        _ => return Some(Said::Unknown),
    };
    if m.len() < shortest {
        return None;
    }
    let descriptors = match kind {
        // behind the buffers of cells comes the store of their texts
        0x8002 => usize::from(u16_at(m, 16)) + usize::from(u32_at(m, 20) == OF_CELLS),
        0x8008 => 1,
        _ => 0,
    };
    if attached != descriptors {
        return None;
    }
    let (picture, generation) = (u32_at(m, 8), u32_at(m, 12));
    Some(match kind {
        0x8001 => Said::Hello {
            version: u16_at(m, 8),
            features: u32_at(m, 12),
            width: u32_at(m, 24),
            height: u32_at(m, 28),
            card: (u32_at(m, 36) == RENDER_NODE).then(|| u64_at(m, 40)),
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
            modifier: u64_at(m, 48),
            size: u64_at(m, 56),
            texts: if m.len() < 72 { 0 } else { u64_at(m, 64) },
            area: if m.len() >= 88 { u64_at(m, 72) } else { 0 },
            records: if m.len() >= 88 { u32_at(m, 80) } else { 0 },
            drawings: if m.len() >= 104 { u64_at(m, 88) } else { 0 },
            drawn: if m.len() >= 104 { u32_at(m, 96) } else { 0 },
        }),
        0x8003 => Said::Refused { picture, generation, why: u32_at(m, 16) },
        0x8004 => Said::Gone { picture, generation },
        0x8005 => Said::Free { picture, generation, buffer: u32_at(m, 16), frame: u64_at(m, 24) },
        0x8006 => Said::Next {
            picture,
            frame: u64_at(m, 16),
            at: u64_at(m, 24),
            refresh: u32_at(m, 32),
            lead: u32_at(m, 36),
        },
        0x8007 => Said::Hidden(picture),
        0x8008 => Said::Move,
        0x800A => Said::Cell { width: u32_at(m, 8), height: u32_at(m, 12) },
        _ => Said::End(u32_at(m, 8)),
    })
}

/// A message being written. Only a `Picture` with modifiers is longer.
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
        Self::with(kind, 0)
    }

    fn with(kind: u16, attached: u16) -> Self {
        let empty = Self { bytes: [0; 48 + 16 * MOST_RECTS], len: 4 };
        empty.put(&kind.to_le_bytes()).put(&attached.to_le_bytes())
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
    Bytes::new(0x0001)
        .u32(VERSION.into())
        .u32(
            CARD | FENCE
                | PACE
                | CELLS
                | SHAPES
                | DRAW
                | TEXT
                | GLIDE
                | CELL_SIZE
                | MASK
                | OVER
                | FAINT
                | AMONG,
        )
        .put(token)
        .done()
}

/// Asks for memory, or for buffers that `card` can draw into: it has at most
/// [`MOST_MODIFIERS`].
pub fn picture(w: &Wanted, card: Option<&Card>) -> Vec<u8> {
    let (device, modifiers) = card.map_or((0, &[][..]), |card| (card.device, &card.modifiers));
    debug_assert!(modifiers.len() <= MOST_MODIFIERS);
    let (kind, number) = if card.is_some() { (ON_CARD, RENDER_NODE) } else { (MEMORY, 0) };
    let m = Bytes::new(0x0002).u32(w.picture).u32(w.generation).u32(kind);
    let m = m.u32(w.width).u32(w.height).u32(w.format).u32(0).u32(w.alpha);
    let m = m.u64(0).u64(device).u32(number).u32(w.buffers).u32(modifiers.len() as u32).u32(0);
    let mut m = m.to_vec();
    m.extend(modifiers.iter().flat_map(|modifier| modifier.to_le_bytes()));
    let len = m.len() as u32;
    m[..4].copy_from_slice(&len.to_le_bytes());
    m
}

/// A frame that is there, or that the card still draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told<'a> {
    pub picture: u32,
    pub generation: u32,
    pub buffer: u32,
    pub frame: u64,
    /// When it was begun, on the monotonic clock.
    pub began: u64,
    /// At most [`MOST_RECTS`] parts of the picture; none: all of it.
    pub changed: &'a [Rect],
    /// Whether a descriptor goes with it that says when the frame is done.
    pub fenced: bool,
}

pub fn ready(t: &Told<'_>) -> Bytes {
    debug_assert!(t.changed.len() <= MOST_RECTS);
    let m = Bytes::with(0x0003, t.fenced.into());
    let m = m.u32(t.picture).u32(t.generation).u32(t.buffer).u32(t.fenced.into());
    let mut m = m.u64(t.frame).u64(t.began).u32(t.changed.len() as u32).u32(0);
    for r in t.changed {
        m = [r.x, r.y, r.w, r.h].iter().fold(m, |m, &v| m.u32(v as u32));
    }
    m.done()
}

pub fn drop(picture: u32) -> Bytes {
    Bytes::new(0x0004).u32(picture).u32(0).done()
}

/// Asks for `buffers` buffers that hold a screen of `size` cells each.
/// `drawn`: bytes the area for drawings is to have; 0 for the least a terminal gives. Only a
/// terminal of version 2 reads it.
pub fn cells(generation: u32, size: Size, buffers: u32, drawn: u32) -> Bytes {
    let m = Bytes::new(0x0005).u32(generation).u32(size.w as u32).u32(size.h as u32);
    m.u32(buffers).u32(drawn).u32(0).done()
}

/// Ends the cells. `printed`: the terminal's own screen shows the newest already; else it takes
/// over the last whole frame.
pub fn drop_cells(printed: bool) -> Bytes {
    Bytes::new(0x0004).u32(0).u32(printed.into()).done()
}

/// The screen as it lies in a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub generation: u32,
    pub buffer: u32,
    pub frame: u64,
    /// When it was begun, on the monotonic clock.
    pub began: u64,
    /// How many runs of changed cells the buffer names; `None`: all of it changed.
    pub runs: Option<u32>,
    /// Where the cursor stands, if it shows.
    pub cursor: Option<(u16, u16)>,
    pub moved: Option<Moved>,
}

pub fn frame(s: &Screen) -> Bytes {
    let (x, y) = s.cursor.unwrap_or_default();
    let m = Bytes::new(0x0006).u32(s.generation).u32(s.buffer).u64(s.frame).u64(s.began);
    let m = m.u32(s.runs.unwrap_or(0)).u32(s.runs.is_none().into());
    let m = m.u32(x.into()).u32(y.into()).u32(s.cursor.is_some().into());
    let m = m.u32(s.moved.is_some().into()).u64(0);
    let Some(moved) = s.moved else { return m.done() };
    m.u32(moved.first as u32).u32(moved.rows as u32).u32(moved.up as u32).u32(0).done()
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
        assert_eq!((u32_at(&m, 8), u32_at(&m, 12), &m[16..20]), (2, 32727, &b"0123"[..]));

        let wanted = Wanted {
            picture: 5,
            generation: 6,
            width: 7,
            height: 8,
            format: AR24,
            alpha: 1,
            buffers: 3,
        };
        let m = picture(&wanted, None);
        assert_eq!((head(&m), m.len()), ((72, 2, 0), 72));
        assert_eq!(words(&m), [5, 6, 1, 7, 8, AR24, 0, 1, 0, 0, 0, 0, 0, 3, 0, 0]);

        let card = Card { device: 1 << 32 | 226, modifiers: vec![3 << 56 | 1, 0] };
        let m = picture(&wanted, Some(&card));
        assert_eq!((head(&m), m.len()), ((88, 2, 0), 88));
        let body = [5, 6, 2, 7, 8, AR24, 0, 1, 0, 0, 226, 1, 1, 3, 2, 0, 1, 3 << 24, 0, 0];
        assert_eq!(words(&m), body);
        let most = Card { device: 1, modifiers: vec![0; MOST_MODIFIERS] };
        assert!(picture(&wanted, Some(&most)).len() <= LONGEST);

        let changed = &[Rect::new(1, 2, 3, 4)][..];
        let (frame, began) = (1 << 32 | 9, 10);
        let told =
            Told { picture: 5, generation: 6, buffer: 2, frame, began, changed, fenced: false };
        let m = ready(&told);
        assert_eq!((head(&m), m.len()), ((64, 3, 0), 64));
        assert_eq!(words(&m), [5, 6, 2, 0, 9, 1, 10, 0, 1, 0, 1, 2, 3, 4]);
        let m = ready(&Told { fenced: true, ..told });
        assert_eq!((head(&m), m.len()), ((64, 3, 1), 64));
        assert_eq!(words(&m), [5, 6, 2, 1, 9, 1, 10, 0, 1, 0, 1, 2, 3, 4]);
        let most = ready(&Told { changed: &[Rect::default(); MOST_RECTS], ..told });
        assert_eq!(most.len(), 304);

        let m = drop(5);
        assert_eq!((head(&m), words(&m)), ((16, 4, 0), vec![5, 0]));
    }

    #[test]
    fn what_is_said_of_cells_lies_where_the_protocol_has_it() {
        let m = cells(3, Size::new(200, 50), 2, 0);
        assert_eq!((head(&m), words(&m)), ((32, 5, 0), vec![3, 200, 50, 2, 0, 0]));
        assert_eq!(words(&drop_cells(false)), [0, 0]);
        assert_eq!((head(&drop_cells(true)), words(&drop_cells(true))), ((16, 4, 0), vec![0, 1]));

        let (number, began) = (1 << 32 | 9, 2 << 32 | 10);
        let whole = Screen {
            generation: 3,
            buffer: 1,
            frame: number,
            began,
            runs: None,
            cursor: None,
            moved: None,
        };
        let m = frame(&whole);
        assert_eq!(head(&m), (64, 6, 0));
        assert_eq!(words(&m), [3, 1, 9, 1, 10, 2, 0, 1, 0, 0, 0, 0, 0, 0]);
        let moved = Some(Moved { first: 4, rows: 20, up: -3 });
        let m = frame(&Screen { runs: Some(7), cursor: Some((12, 5)), moved, ..whole });
        assert_eq!(head(&m), (80, 6, 0));
        let body = [3, 1, 9, 1, 10, 2, 7, 0, 12, 5, 1, 1, 0, 0, 4, 20, -3i32 as u32, 0];
        assert_eq!(words(&m), body);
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
        let hello =
            |card| Some(Said::Hello { version: 1, features: 36, width: 800, height: 600, card });
        assert_eq!(read(&m, 0), hello(None));
        let m = said(0x8001, 0, &[1, 36, 0, 0, 800, 600, 4, 1, 226, 1, 0, 0]);
        assert_eq!(read(&m, 0), hello(Some(1 << 32 | 226)));
        // a number of a kind that means nothing here
        let m = said(0x8001, 0, &[1, 36, 0, 0, 800, 600, 4, 2, 226, 1, 0, 0]);
        assert_eq!(read(&m, 0), hello(None));

        let body = [5, 6, 3, 1, 70, 80, XR24, 320, 64, 0, 9, 3 << 24, 25_664, 0];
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
            modifier: 3 << 56 | 9,
            size: 25_664,
            texts: 0,
            area: 0,
            records: 0,
            drawings: 0,
            drawn: 0,
        };
        assert_eq!(read(&said(0x8002, 3, &body), 3), Some(Said::Buffers(ring)));
        // descriptors that got lost, or more than there are buffers
        assert_eq!(read(&said(0x8002, 3, &body), 2), None);
        assert_eq!(read(&said(0x8002, 2, &body), 2), None);
        // two buffers of cells, and the store of their texts
        let cells = [0, 6, 2, 4, 200, 50, 1, 2432, 64, 0, 0, 0, 1 << 20, 0, 4096, 0];
        let Some(Said::Buffers(ring)) = read(&said(0x8002, 3, &cells), 3) else { panic!() };
        assert_eq!((ring.picture, ring.count, ring.kind, ring.format), (0, 2, OF_CELLS, CELL));
        assert_eq!((ring.area, ring.records), (0, 0));
        assert_eq!(read(&said(0x8002, 2, &cells), 2), None);
        let shaped = [&cells[..], &[8192, 0, 4096, 0]].concat();
        let Some(Said::Buffers(ring)) = read(&said(0x8002, 3, &shaped), 3) else { panic!() };
        assert_eq!((ring.area, ring.records), (8192, 4096));
        assert_eq!((ring.drawings, ring.drawn), (0, 0));
        let drawn = [&shaped[..], &[1 << 18, 0, 1_573_120, 0]].concat();
        let Some(Said::Buffers(ring)) = read(&said(0x8002, 3, &drawn), 3) else { panic!() };
        assert_eq!((ring.area, ring.drawings, ring.drawn), (8192, 1 << 18, 1_573_120));

        let short = [
            (0x8003, vec![5, 6, 2, 0], Said::Refused { picture: 5, generation: 6, why: 2 }),
            (0x8004, vec![5, 6, 8, 0], Said::Gone { picture: 5, generation: 6 }),
            (
                0x8005,
                vec![5, 6, 2, 1, 9, 0],
                Said::Free { picture: 5, generation: 6, buffer: 2, frame: 9 },
            ),
            (
                0x8006,
                vec![5, 0, 9, 1, 7, 0, 16, 3],
                Said::Next { picture: 5, frame: 1 << 32 | 9, at: 7, refresh: 16, lead: 3 },
            ),
            (0x8007, vec![5, 0], Said::Hidden(5)),
            (0x8009, vec![4, 3], Said::End(4)),
            (0x800A, vec![11, 23], Said::Cell { width: 11, height: 23 }),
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
