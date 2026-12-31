//! The drawing area of a shared buffer (docs/PICTURE-PROTOCOL.md, A.9): the headers, and where
//! behind them each list lies. A buffer is only written what it lacks. Places and lengths are in
//! numbers of four bytes.
//!
//! A terminal of version 2 takes lists of any length, in an area as large as they need; one of
//! version 1 takes what its 16 bits and its fixed area have room for.

use super::{Drawings, MARK_WORDS, MOST_DRAWINGS, Mark, NARROW_WORDS};
use crate::render::{Kind, Shape};

const HEADER: usize = 8;
const HEADERS: usize = MOST_DRAWINGS * HEADER;
/// Bytes an area has at least.
pub(crate) const LEAST: u32 = 1_573_120;
/// The most one is asked to have: what a graphics card with no more than the usual limits takes
/// as one list.
pub(crate) const MOST: u32 = 128 << 20;
/// What a terminal of version 1 takes: points in a list, and marks on a screen.
pub(crate) const NARROW_POINTS: usize = 1 << 15;
pub(crate) const NARROW_MARKS: usize = 1 << 16;
/// What the header says of marks with 32-bit point numbers.
const WIDE: u32 = 1;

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
    /// The terminal takes version 2's marks.
    wide: bool,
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
    pub fn new(buffers: usize, wide: bool) -> Self {
        Self { holds: vec![Default::default(); buffers], wide, ..Self::default() }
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
        let (most_points, mut marks_left, mark_words) = if self.wide {
            (usize::MAX, usize::MAX, MARK_WORDS)
        } else {
            (NARROW_POINTS, NARROW_MARKS, NARROW_WORDS)
        };
        let lists = shapes.iter().filter(|s| s.kind == Kind::Drawing).map(|s| s.lists);
        for (n, lists) in lists.take(MOST_DRAWINGS).enumerate() {
            for (of, list) in lists.into_iter().enumerate() {
                // a list may be used by many, and lies there once
                if let Some(same) = self.lies[..n].iter().find(|lies| lies[of].list == list) {
                    self.lies[n][of] = same[of];
                    continue;
                }
                let (at, count) = if of == 0 {
                    room.take(drawings.points(list).len().min(most_points), 2)
                } else {
                    let count = drawings.marks(list).len().min(marks_left);
                    room.take(count, mark_words)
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
            let kind = if self.wide && f != 0 { WIDE } else { 0 };
            *header = [a, b, c, d, e, f, kind, 0];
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
                let list = drawings.marks(marks.list);
                let into = &mut to[marks.at..];
                if self.wide {
                    write(into, marks.count, list, Mark::words);
                } else {
                    write(into, marks.count, list, Mark::narrow_words);
                }
            }
            self.holds[buffer][n] = [points.version, marks.version];
        }
    }
}

/// Writes the first `count` of `marks`, each as the `N` numbers `words` makes of it.
fn write<const N: usize>(
    to: &mut [u32],
    count: usize,
    marks: &[Mark],
    words: impl Fn(&Mark) -> [u32; N],
) {
    let (into, _) = to[..count * N].as_chunks_mut::<N>();
    for (into, mark) in into.iter_mut().zip(marks) {
        *into = words(mark);
    }
}

/// Bytes an area takes for one drawing of so many points and marks.
pub(crate) fn bytes(points: usize, marks: usize) -> usize {
    (points.next_multiple_of(1024) * 2 + marks.next_multiple_of(1024) * MARK_WORDS) * 4
}

/// Bytes an area takes for all the drawings among `shapes`, a list that many use once.
pub(crate) fn needed<'a>(
    shapes: impl IntoIterator<Item = &'a Shape>,
    drawings: &Drawings,
) -> usize {
    needed_with(shapes, drawings, None)
}

/// The same with one more drawing behind them: what names its lists, and how long they are.
pub(crate) fn needed_with<'a>(
    shapes: impl IntoIterator<Item = &'a Shape>,
    drawings: &Drawings,
    more: Option<([u32; 2], [usize; 2])>,
) -> usize {
    let laid = shapes.into_iter().filter(|s| s.kind == Kind::Drawing).map(|s| {
        let [points, marks] = s.lists;
        (s.lists, [drawings.points(points).len(), drawings.marks(marks).len()])
    });
    let mut seen = [[0; 2]; MOST_DRAWINGS];
    let mut sum = HEADERS * 4;
    for (n, (lists, lens)) in laid.chain(more).take(MOST_DRAWINGS).enumerate() {
        let new = |of: usize| seen[..n].iter().all(|had| had[of] != lists[of]);
        let len = |of: usize| if new(of) { lens[of] } else { 0 };
        sum += bytes(len(0), len(1));
        seen[n] = lists;
    }
    sum
}
