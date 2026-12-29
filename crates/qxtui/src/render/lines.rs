//! What cells have no room for, kept beside them: the colour of an underline that has one of
//! its own, whether a shape stands for the cell, and the address a cell links to.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use super::Cell;
use crate::Color;

/// Longest address that links anywhere.
const LONGEST: usize = 8192;

/// How many bytes of addresses a buffer holds before it lets go of those no cell has.
const ROOM: usize = 1 << 20;

/// What one cell has here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct More {
    /// Of the underline; the default for the text's own.
    pub color: Color,
    /// [`GROUND`] and [`CHARACTER`].
    pub marks: u8,
    /// Which of [`Links`] it leads to; 0 for none.
    pub link: u32,
}

/// Nothing at all until the first such cell: most screens never have one, and in the cells it
/// would be most of what every frame compares and copies.
///
/// Whatever copies, moves or keeps cells has to do the same with these.
#[derive(Default)]
pub(super) struct Lines {
    /// One for each cell; it counts only where the cell [`Cell::is_lined`].
    pub more: Vec<More>,
    /// The rows that may have such a cell.
    pub rows: Vec<bool>,
    pub links: Links,
}

impl Lines {
    /// Makes room for a buffer's cells, if there is none yet.
    pub fn open(&mut self, cells: usize, rows: usize) {
        if self.rows.is_empty() {
            self.more.resize(cells, More::default());
            self.rows.resize(rows, false);
        }
    }

    /// Whether a cell of row `y` may have something here.
    pub fn in_row(&self, y: usize) -> bool {
        self.rows.get(y).is_some_and(|&row| row)
    }

    /// Brings along the addresses of the cells `range`, copied from a buffer whose numbers
    /// `from` knows.
    pub fn adopt(&mut self, cells: &[Cell], range: std::ops::Range<usize>, from: &Links) {
        for at in range {
            let link = more(&self.more, &cells[at], at).link;
            if link != 0 {
                self.links.adopt(link, from);
            }
        }
    }

    /// Lets go of addresses once they take too much room. After whatever put some here has
    /// also put their numbers into the cells.
    pub fn settle(&mut self, cells: &[Cell]) {
        if self.links.bytes > self.links.room {
            self.links.sweep(cells, &self.more);
        }
    }
}

/// A shape stands for the cell's ground, which is then not painted from the cell.
pub const GROUND: u8 = 1;

/// A shape stands for its character too; only ever with [`GROUND`].
pub const CHARACTER: u8 = 2;

/// The marks of `cell`, the one at `at` in the buffer that `all` are of.
pub(super) fn mark(all: &[More], cell: &Cell, at: usize) -> u8 {
    more(all, cell, at).marks
}

/// What is kept here of `cell`, the one at `at` in the buffer that `all` are of.
pub(super) fn more(all: &[More], cell: &Cell, at: usize) -> More {
    // a cell copied here from another buffer may say so with nothing kept
    if cell.is_lined() { all.get(at).copied().unwrap_or_default() } else { More::default() }
}

/// An address cells link to.
#[derive(Clone, Debug)]
pub(super) struct Link {
    pub address: Arc<str>,
    /// Tells a terminal that cells apart from each other are one link: of the address alone, so
    /// that it is the same from frame to frame.
    pub id: u32,
}

struct Entry {
    link: Link,
    /// Asked for since the last sweep.
    wanted: bool,
}

/// The addresses of one buffer's cells by their numbers. A number is never given out twice, in
/// whichever buffer: where two cells have the same one they lead to the same place.
pub(super) struct Links {
    by_number: HashMap<u32, Entry>,
    by_address: HashMap<Arc<str>, u32>,
    bytes: usize,
    room: usize,
}

impl Default for Links {
    fn default() -> Self {
        Self::with_room(ROOM)
    }
}

impl Links {
    fn with_room(room: usize) -> Self {
        Self { by_number: HashMap::new(), by_address: HashMap::new(), bytes: 0, room }
    }

    /// How much room there is before addresses no cell has are let go of.
    #[cfg(test)]
    pub fn set_room(&mut self, room: usize) {
        self.room = room;
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.by_number.len()
    }

    /// The number of `address` here; 0 for one that links to nothing: none, one too long, or
    /// with a control character that could end the escape code it goes in.
    pub fn number(&mut self, address: &str) -> u32 {
        if let Some(&number) = self.by_address.get(address) {
            if let Some(entry) = self.by_number.get_mut(&number) {
                entry.wanted = true;
            }
            return number;
        }
        if address.is_empty() || address.len() > LONGEST || address.chars().any(char::is_control) {
            return 0;
        }
        static NEXT: AtomicU32 = AtomicU32::new(1);
        // after four thousand million addresses they start over, past 0
        let number = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            if number != 0 {
                break number;
            }
        };
        let link = Link { address: address.into(), id: hash(address.as_bytes()) };
        self.insert(number, link);
        number
    }

    pub fn get(&self, number: u32) -> Option<&Link> {
        self.by_number.get(&number).map(|entry| &entry.link)
    }

    fn adopt(&mut self, number: u32, from: &Links) {
        if let Some(entry) = self.by_number.get_mut(&number) {
            entry.wanted = true;
        } else if let Some(link) = from.get(number) {
            self.insert(number, link.clone());
        }
    }

    fn insert(&mut self, number: u32, link: Link) {
        self.bytes += link.address.len();
        self.by_address.insert(link.address.clone(), number);
        self.by_number.insert(number, Entry { link, wanted: true });
    }

    /// Keeps what a cell has, and what was asked for since the last time: a buffer that is
    /// painted again after a clear has its addresses back under the numbers they had.
    fn sweep(&mut self, cells: &[Cell], more_of: &[More]) {
        for (at, cell) in cells.iter().enumerate() {
            let link = more(more_of, cell, at).link;
            if link != 0
                && let Some(entry) = self.by_number.get_mut(&link)
            {
                entry.wanted = true;
            }
        }
        self.by_number.retain(|_, entry| std::mem::take(&mut entry.wanted));
        self.bytes = 0;
        let (by_number, bytes) = (&self.by_number, &mut self.bytes);
        self.by_address.retain(|address, number| {
            let kept = by_number.contains_key(number);
            if kept {
                *bytes += address.len();
            }
            kept
        });
        // or a screen full of them would have it swept at every new one
        self.room = self.room.max(self.bytes * 2);
    }
}

fn hash(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5, |hash, &byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_keeps_its_number_and_two_never_share_one() {
        let (mut a, mut b) = (Links::default(), Links::default());
        let one = a.number("https://one");
        assert_eq!(a.number("https://one"), one);
        assert_ne!(a.number("https://two"), one);
        assert_ne!(b.number("https://one"), one);
        assert_eq!(a.get(one).map(|l| &*l.address), Some("https://one"));
    }

    #[test]
    fn an_address_that_could_not_stand_in_an_escape_code_links_to_nothing() {
        let mut links = Links::default();
        for bad in ["", "a\x1bb", "a\x07", "a\nb", "a\x7f", "a\u{9c}b", &"a".repeat(LONGEST + 1)] {
            assert_eq!(links.number(bad), 0, "{bad:?}");
        }
        assert_ne!(links.number(&"a".repeat(LONGEST)), 0);
        assert_ne!(links.number("https://ünï.example/Ü"), 0);
    }

    #[test]
    fn a_sweep_keeps_what_cells_have_and_what_was_asked_for() {
        let mut lines = Lines { links: Links::with_room(20), ..Lines::default() };
        lines.open(2, 1);
        let mut cells = [Cell::EMPTY; 2];
        let held = lines.links.number("held-by-a-cell");
        lines.more[0].link = held;
        cells[0].set_lined(true);
        let old = lines.links.number("nobody-has-it");
        lines.settle(&cells);
        // both were asked for since the last sweep
        assert!(lines.links.get(old).is_some());
        lines.links.set_room(20);
        let new = lines.links.number("asked-for-now");
        lines.settle(&cells);
        assert!(lines.links.get(old).is_none());
        assert!(lines.links.get(held).is_some() && lines.links.get(new).is_some());
        assert_eq!(lines.links.number("held-by-a-cell"), held);
    }
}
