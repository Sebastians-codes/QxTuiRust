//! The drawing area of a shared buffer (docs/PICTURE-PROTOCOL.md, A.9): the headers, and where
//! behind them each list lies. A buffer is only written what it lacks. Places and lengths are in
//! numbers of four bytes.

use super::{Drawings, MARK_WORDS, MOST_DRAWINGS, MOST_MARKS};
use crate::render::{Kind, Shape};

const HEADER: usize = 8;
const HEADERS: usize = MOST_DRAWINGS * HEADER;
/// Bytes an area has at least.
pub(crate) const LEAST: u32 = 1_573_120;

/// A list, and where it lies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Lies {
    /// What the shapes name it by.
    list: u32,
    at: usize,
    count: usize,
    /// What the terminal knows it by: another whenever anything above changes.
    version: u32,
}

/// What the buffers of a ring hold of the drawings.
#[derive(Default)]
pub(crate) struct Area {
    /// The points and the marks of each drawing of the last frame.
    lies: [[Lies; 2]; MOST_DRAWINGS],
    version: u32,
    /// The versions of the lists in each buffer; nothing else in it counts on being there.
    holds: Vec<[[u32; 2]; MOST_DRAWINGS]>,
}

/// Room for lists, handed out from the front.
struct Room {
    next: usize,
    end: usize,
    /// Items a list's place is rounded up to, so that one that grows by a few moves none of
    /// those after it.
    spare: usize,
    /// Something was cut.
    short: bool,
}

impl Room {
    /// Where so many of `size` numbers go, and how many of them fit.
    fn take(&mut self, count: usize, size: usize) -> (usize, usize) {
        let at = self.next.next_multiple_of(2);
        let fit = count.min(self.end.saturating_sub(at) / size);
        self.short |= fit < count;
        self.next = at + fit.next_multiple_of(self.spare) * size;
        (at, fit)
    }
}

impl Area {
    /// For a new ring of so many buffers.
    pub fn new(buffers: usize) -> Self {
        Self { holds: vec![Default::default(); buffers], ..Self::default() }
    }

    /// Works out where the lists of the drawings among `shapes` lie in an area `room` long.
    pub fn arrange(&mut self, shapes: &[Shape], drawings: &Drawings, room: usize) {
        let before = std::mem::take(&mut self.lies);
        if self.lay(&before, shapes, drawings, room, 1024) {
            self.lay(&before, shapes, drawings, room, 1);
        }
    }

    /// Answers whether something had to be cut.
    fn lay(
        &mut self,
        before: &[[Lies; 2]; MOST_DRAWINGS],
        shapes: &[Shape],
        drawings: &Drawings,
        end: usize,
        spare: usize,
    ) -> bool {
        let mut room = Room { next: HEADERS, end, spare, short: false };
        let mut marks_left = MOST_MARKS;
        let lists = shapes.iter().filter(|s| s.kind == Kind::Drawing).map(|s| s.lists);
        for (n, lists) in lists.take(MOST_DRAWINGS).enumerate() {
            for (of, list) in lists.into_iter().enumerate() {
                // a list may be used by many, and lies there once
                if let Some(same) = self.lies[..n].iter().find(|lies| lies[of].list == list) {
                    self.lies[n][of] = same[of];
                    continue;
                }
                let (at, count) = if of == 0 {
                    room.take(drawings.points(list).len(), 2)
                } else {
                    let count = drawings.marks(list).len().min(marks_left);
                    room.take(count, MARK_WORDS)
                };
                if of == 1 {
                    marks_left -= count;
                }
                let lies = Lies { list, at, count, version: before[n][of].version };
                self.lies[n][of] = if lies == before[n][of] && lies.version > 0 {
                    lies
                } else {
                    self.version = self.version.wrapping_add(1).max(1);
                    Lies { version: self.version, ..lies }
                };
            }
        }
        room.short
    }

    /// Writes into the area `to` of one buffer what it lacks of the last arrangement.
    pub fn put(&mut self, buffer: usize, drawings: &Drawings, to: &mut [u32]) {
        let held = std::mem::take(&mut self.holds[buffer]);
        let (headers, _) = to[..HEADERS].as_chunks_mut::<HEADER>();
        for (header, [points, marks]) in headers.iter_mut().zip(&self.lies) {
            let place = |lies: &Lies| [lies.at as u32 * 4, lies.count as u32, lies.version];
            let ([a, b, c], [d, e, f]) = (place(points), place(marks));
            *header = [a, b, c, d, e, f, 0, 0];
        }
        for (n, [points, marks]) in self.lies.iter().enumerate() {
            let lacks = |of: usize, lies: &Lies| {
                let has = |all: &[[u32; 2]]| all.iter().any(|v| v[of] == lies.version);
                lies.count > 0 && !has(&held) && !has(&self.holds[buffer][..n])
            };
            if lacks(0, points) {
                let (into, _) = to[points.at..][..points.count * 2].as_chunks_mut::<2>();
                for (into, point) in into.iter_mut().zip(drawings.points(points.list)) {
                    *into = point.map(f32::to_bits);
                }
            }
            if lacks(1, marks) {
                let (into, _) =
                    to[marks.at..][..marks.count * MARK_WORDS].as_chunks_mut::<MARK_WORDS>();
                for (into, mark) in into.iter_mut().zip(drawings.marks(marks.list)) {
                    *into = mark.words();
                }
            }
            self.holds[buffer][n] = [points.version, marks.version];
        }
    }
}
