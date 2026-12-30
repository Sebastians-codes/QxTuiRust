//! A frame in memory the terminal reads for itself, in place of the bytes that would draw it:
//! the cells, the runs of them that changed, and where each lies (docs/PICTURE-PROTOCOL.md,
//! A.3 and A.4). All of it is numbers of four bytes.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

use super::buffer::is_wide;
use super::drawing::{self, MOST_DRAWINGS};
use super::free_text::FreeTexts;
use super::{Cell, CellBuffer, Kind, Scrolled, Shape, lines, mask, shapes, width};
use crate::Size;

/// Most runs told of a row: there is no room for more.
const MOST_RUNS: usize = 4;
/// Changed cells this near each other go as one run.
const JOINED: usize = 8;
/// Cells compared at a time.
const BLOCK: usize = 64;
/// Cells of the app's own screen compared at a time.
const TOGETHER: usize = 16;

/// Where a cell's marks lie in the second number of the second plane.
const MARKS: u32 = 26;

/// A cell as the terminal reads it: the text's colour, the background, the character with its
/// look.
type Shown = [u32; 3];

/// Rows that lie elsewhere than in the frame before: `rows` of them from `first` on went `up`
/// by so many, or down when it is below 0. What leaves at one end comes in at the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub first: i32,
    pub rows: i32,
    pub up: i32,
}

impl Moved {
    /// The rows that are not where they were.
    pub fn all(self) -> Range<usize> {
        self.first as usize..(self.first + self.rows) as usize
    }

    /// Where row `y` was.
    fn before(self, y: usize) -> usize {
        if !self.all().contains(&y) {
            return y;
        }
        (self.first + (y as i32 - self.first + self.up).rem_euclid(self.rows)) as usize
    }
}

/// What stands where in the store of texts (A.4) that the buffers of a ring share: each address,
/// free text, cluster and mask once, after a place 0 that stays empty. The program only ever
/// adds to it.
#[derive(Default)]
pub struct Texts {
    places: HashMap<Arc<str>, u32>,
    /// The masks', by where their bytes are: they stay there, and are not read to be found.
    masks: HashMap<(usize, usize), u32>,
    /// Bytes used.
    used: usize,
    /// One did not fit.
    full: bool,
    /// Whether all of the first frame's did; `None` before that frame is sent.
    fitted: Option<bool>,
}

impl Texts {
    /// Where `text` lies in `store`, in units of 8 bytes, written there if it is new; 0 when
    /// there is no room for it.
    fn place(&mut self, store: &mut [u8], text: &str) -> u32 {
        if let Some(&place) = self.places.get(text) {
            return place;
        }
        let place = self.add(store, text.as_bytes());
        if place > 0 {
            self.places.insert(text.into(), place);
        }
        place
    }

    /// The same for the bytes of a mask.
    fn place_mask(&mut self, store: &mut [u8], bytes: &'static [u8]) -> u32 {
        let found = (bytes.as_ptr() as usize, bytes.len());
        if let Some(&place) = self.masks.get(&found) {
            return place;
        }
        let place = self.add(store, bytes);
        if place > 0 {
            self.masks.insert(found, place);
        }
        place
    }

    fn add(&mut self, store: &mut [u8], bytes: &[u8]) -> u32 {
        let at = self.used.max(8);
        let end = at + (4 + bytes.len()).next_multiple_of(8);
        let place = (at / 8) as u32;
        let Some(to) = store.get_mut(at..end).filter(|_| place < 1 << 21) else {
            self.full = true;
            return 0;
        };
        to[..4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        to[4..4 + bytes.len()].copy_from_slice(bytes);
        self.used = end;
        place
    }

    /// Puts the free texts and masks among the shapes of `cells` into `store` and answers with
    /// `places`, in their order, where each lies. One that finds no room stays in its cells
    /// alone.
    pub(crate) fn place_free(
        &mut self,
        cells: &mut CellBuffer,
        texts: &FreeTexts,
        store: &mut [u8],
        places: &mut Vec<u32>,
    ) {
        places.clear();
        let mut lost = false;
        for at in 0..cells.shapes().len() {
            let shape = cells.shapes()[at];
            if let Some(mask) = shape.mask.mask.filter(|_| shape.kind == Kind::Mask) {
                if shape.mask.plain {
                    continue;
                }
                match self.place_mask(store, mask.bytes) {
                    0 => {
                        cells.shapes_mut()[at].mask.plain = true;
                        mask::rest_spare(&mut cells.shapes_mut()[..at], false);
                        (shape.area.y..shape.area.bottom()).for_each(|y| cells.mark_row(y));
                        lost = true;
                    }
                    place => places.push(place),
                }
                continue;
            }
            if shape.kind != Kind::Text || shape.text.plain {
                continue;
            }
            match texts.get(shape.text.id).map_or(0, |text| self.place(store, text)) {
                0 => {
                    cells.shapes_mut()[at].text.plain = true;
                    (shape.area.y..shape.area.bottom()).for_each(|y| cells.mark_row(y));
                    lost = true;
                }
                place => places.push(place),
            }
        }
        if lost {
            cells.mark_shapes();
        }
    }

    /// A frame went to the terminal. Whether a new store is to be asked for: this one has no
    /// room left, and a fresh one would take what is on the screen, which the first frame tells.
    pub fn sent(&mut self) -> bool {
        let fitted = *self.fitted.get_or_insert(!self.full);
        fitted && self.full
    }
}

/// Where everything lies in a buffer that holds a screen. Places and lengths are in numbers of
/// four bytes, but for those `new` is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sheet {
    width: usize,
    height: usize,
    /// Where the first row begins, and how far it is from one to the next.
    cells: usize,
    stride: usize,
    /// Where the shapes lie, and how many there is room for.
    area: usize,
    most: usize,
    /// Where the lists of drawings lie, and how much room there is; 0 where there is none.
    drawings: usize,
    drawn: usize,
}

impl Sheet {
    /// `None` where a screen of this size can't lie like that. `offset` and `stride` are in
    /// bytes.
    pub fn new(size: Size, offset: u64, stride: u32) -> Option<Self> {
        let side = |n: i32| u16::try_from(n).ok().filter(|&n| n > 0).map(usize::from);
        let (width, height) = (side(size.w)?, side(size.h)?);
        // in front of the cells stand the frame's number and the cursor
        let first = usize::try_from(offset).ok().filter(|at| (16..1 << 30).contains(at))?;
        let stride = stride as usize;
        let fits = first.is_multiple_of(4) && stride.is_multiple_of(4) && stride < 1 << 24;
        let (cells, stride) = (first / 4, stride / 4);
        let (area, most, drawings, drawn) = (0, 0, 0, 0);
        let sheet = Self { width, height, cells, stride, area, most, drawings, drawn };
        (fits && stride >= width * 3).then_some(sheet)
    }

    /// The same with room for `most` shapes, `offset` bytes in: behind all the rest.
    pub fn with_shapes(self, offset: u64, most: u32) -> Option<Self> {
        let area = usize::try_from(offset).ok().filter(|at| *at < 1 << 30)?;
        let most = most as usize;
        let fits = area.is_multiple_of(4) && area / 4 >= self.needed();
        (fits && (1..=shapes::MOST).contains(&most)).then_some(Self {
            area: area / 4,
            most,
            ..self
        })
    }

    /// The same with an area of `size` bytes for drawings, `offset` bytes in: behind the
    /// shapes.
    pub fn with_drawings(self, offset: u64, size: u32) -> Option<Self> {
        let at = usize::try_from(offset).ok().filter(|at| *at < 1 << 30)?;
        let fits = self.has_shapes() && at.is_multiple_of(8) && at / 4 >= self.needed();
        (fits && (drawing::area::LEAST..1 << 30).contains(&size)).then_some(Self {
            drawings: at / 4,
            drawn: size as usize / 4,
            ..self
        })
    }

    /// Where the drawings' lists lie in a buffer; empty where there is no room for any.
    pub fn drawings(&self) -> Range<usize> {
        self.drawings..self.drawings + self.drawn
    }

    /// Whether there is room for shapes at all.
    pub fn has_shapes(&self) -> bool {
        self.most > 0
    }

    /// How many shapes there is room for.
    pub fn room(&self) -> usize {
        self.most
    }

    #[cfg(test)]
    pub(crate) fn set_room(&mut self, most: usize) {
        self.most = most;
    }

    /// The list as it lies in `shown`: its count, and the records.
    #[cfg(test)]
    pub fn listed<'a>(&self, shown: &'a [u32]) -> (usize, &'a [u32]) {
        let count = shown[self.area] as usize;
        (count, &shown[self.area + 2..][..count * shapes::WORDS])
    }

    /// Writes the list, or as much of it as there is room for: the count, a number of no
    /// meaning, and the records, the scrolled areas after the shapes. `texts` are the places in
    /// the store of the free texts and masks that are drawn, in their order.
    pub fn put_shapes(&self, list: &[Shape], texts: &[u32], scrolled: &[Scrolled], to: &mut [u32]) {
        if !self.has_shapes() {
            return;
        }
        let count = (list.len() + scrolled.len()).min(self.most);
        let area = &mut to[self.area..][..2 + count * shapes::WORDS];
        (area[0], area[1]) = (count as u32, 0);
        let (records, _) = area[2..].as_chunks_mut::<{ shapes::WORDS }>();
        let mut drawings = 0;
        let mut texts = texts.iter();
        let (shaped, rest) = records.split_at_mut(list.len().min(count));
        for (record, area) in rest.iter_mut().zip(scrolled) {
            *record = area.words();
        }
        for (record, shape) in shaped.iter_mut().zip(list) {
            *record = shape.words();
            let stored = shape.kind == Kind::Text && !shape.text.plain
                || shape.kind == Kind::Mask && !shape.mask.plain && shape.mask.mask.is_some();
            if stored {
                record[5] = texts.next().copied().unwrap_or(0);
            }
            if shape.kind == Kind::Drawing {
                // each has the header of its place among them, and one too many is no shape
                match drawings {
                    MOST_DRAWINGS.. => *record = [0; shapes::WORDS],
                    n => record[2] |= (n as u32) << 16,
                }
                drawings += 1;
            }
        }
    }

    /// How long a buffer has to be.
    pub fn needed(&self) -> usize {
        if self.drawn > 0 {
            return self.drawings().end;
        }
        if self.has_shapes() {
            return self.area + 2 + self.most * shapes::WORDS;
        }
        self.runs() + self.height * MOST_RUNS * 2
    }

    pub fn height(&self) -> usize {
        self.height
    }

    fn row(&self, y: usize) -> Range<usize> {
        let at = self.cells + y * self.stride;
        at..at + self.width * 3
    }

    /// The second plane: what a cell has no room for. Two numbers each, its underline's colour,
    /// then where in the store its link's address is.
    fn more(&self, y: usize) -> Range<usize> {
        let at = self.cells + self.height * self.stride + y * self.width * 2;
        at..at + self.width * 2
    }

    fn runs(&self) -> usize {
        self.more(self.height).start
    }

    /// Writes row `y` of `from` as the terminal is to show it: the one place that knows what
    /// becomes of a [`Cell`]. The addresses its cells link to, and their clusters, go into
    /// `store`, of which `texts` knows what it holds.
    pub fn put_row(
        &self,
        from: &CellBuffer,
        y: usize,
        to: &mut [u32],
        texts: &mut Texts,
        store: &mut [u8],
    ) {
        let row = &from.cells()[y * self.width..][..self.width];
        let (shown, _) = to[self.row(y)].as_chunks_mut::<3>();
        let mut simple = true;
        for (to, cell) in shown.iter_mut().zip(row) {
            *to = cell.numbers();
            simple &= cell.is_simple();
        }
        if !simple {
            mend(row, shown, texts, store);
        }
        if from.lines.in_row(y) {
            let (more, _) = to[self.more(y)].as_chunks_mut::<2>();
            // cells next to each other mostly lead to the same place
            let mut last = (0, 0);
            for (x, to) in more.iter_mut().enumerate() {
                // a wide character's right half is underlined and linked as its left one is
                let x = x - usize::from(is_right_half(row, x));
                let kept = lines::more(&from.lines.more, &row[x], y * self.width + x);
                if kept.link != last.0 {
                    let link = from.lines.links.get(kept.link);
                    let place = link.map_or(0, |link| texts.place(store, &link.address));
                    last = (kept.link, place);
                }
                *to = [kept.color.raw() as u32, last.1 | u32::from(kept.marks) << MARKS];
            }
        }
    }

    /// Whether writing row `y` of `from` into `shown` would change nothing. With underlines that
    /// have colours of their own it says no, whatever they are. What [`mend`] made of a cell it
    /// leaves alone, so a row that lies there as it is needs no second look.
    pub fn has_row(&self, from: &CellBuffer, y: usize, shown: &[u32]) -> bool {
        let (row, last) = from.cells()[y * self.width..][..self.width].as_chunks::<TOGETHER>();
        let (shown, _) = shown[self.row(y)].as_chunks::<3>();
        let (shown, last_shown) = shown.as_chunks::<TOGETHER>();
        !from.lines.in_row(y)
            && row.iter().zip(shown).all(|(row, shown)| are_same(row, shown))
            && last.iter().zip(last_shown).all(|(cell, shown)| cell.numbers() == *shown)
    }

    /// Writes down where the rows `marked` of `new`, and those that `moved`, differ from `old`,
    /// the frame before. Answers how many runs that makes.
    pub fn compare(
        &self,
        new: &mut [u32],
        old: &[u32],
        marked: &[bool],
        moved: Option<Moved>,
    ) -> usize {
        let mut count = 0;
        let elsewhere = moved.map_or(0..0, Moved::all);
        for y in (0..self.height).filter(|y| marked[*y] || elsewhere.contains(y)) {
            let before = moved.map_or(y, |moved| moved.before(y));
            count += self.compare_row(new, y, old, before, count);
        }
        count
    }

    /// Adds the runs of one row behind the `count` there are, and answers how many.
    fn compare_row(
        &self,
        new: &mut [u32],
        y: usize,
        old: &[u32],
        before: usize,
        count: usize,
    ) -> usize {
        let (now, _) = new[self.row(y)].as_chunks::<3>();
        let (was, _) = old[self.row(before)].as_chunks::<3>();
        // cells alone can't tell that an underline has another colour
        let lined = now.iter().any(has_more);
        if now == was && !lined {
            return 0;
        }
        let (more_now, _) = new[self.more(y)].as_chunks::<2>();
        let (more_was, _) = old[self.more(before)].as_chunks::<2>();
        let same = |x: usize| {
            now[x] == was[x] && (!lined || !has_more(&now[x]) || more_now[x] == more_was[x])
        };
        let mut found = [(0, 0); MOST_RUNS];
        let mut n = 0;
        for start in (0..self.width).step_by(BLOCK) {
            let end = self.width.min(start + BLOCK);
            if now[start..end] == was[start..end] && !lined {
                continue;
            }
            let mut x = start;
            while let Some(from) = (x..end).find(|&x| !same(x)) {
                let to = (from..end).find(|&x| same(x)).unwrap_or(end);
                match found[..n].last_mut() {
                    // the last one there is room for goes on to the last change
                    Some((_, last)) if from - *last <= JOINED || n == MOST_RUNS => *last = to,
                    _ => {
                        found[n] = (from, to);
                        n += 1;
                    }
                }
                x = to;
            }
        }
        let (runs, _) = new[self.runs() + count * 2..][..n * 2].as_chunks_mut::<2>();
        for (run, (from, to)) in runs.iter_mut().zip(found) {
            *run = [(y | from << 16) as u32, (to - from) as u32];
        }
        n
    }

    /// How many cells the first runs of a buffer cover.
    pub fn told(&self, buffer: &[u32], runs: usize) -> usize {
        let (runs, _) = buffer[self.runs()..][..runs * 2].as_chunks::<2>();
        runs.iter().map(|run| run[1] as usize).sum()
    }

    /// Whether a buffer shows what `from` does: writes all of it again and looks whether that
    /// changed anything, which needs no memory of its own.
    pub fn shows(
        &self,
        buffer: &mut [u32],
        from: &CellBuffer,
        texts: &mut Texts,
        store: &mut [u8],
    ) -> bool {
        let before = self.hash(buffer);
        (0..self.height).for_each(|y| self.put_row(from, y, buffer, texts, store));
        self.hash(buffer) == before
    }

    /// Of all that is seen of a buffer.
    fn hash(&self, buffer: &[u32]) -> u64 {
        let mut hash = DefaultHasher::new();
        for y in 0..self.height {
            let (cells, _) = buffer[self.row(y)].as_chunks::<3>();
            let (more, _) = buffer[self.more(y)].as_chunks::<2>();
            for (cell, more) in cells.iter().zip(more) {
                (cell, has_more(cell).then_some(more)).hash(&mut hash);
            }
        }
        hash.finish()
    }
}

fn are_same(row: &[Cell; TOGETHER], shown: &[Shown; TOGETHER]) -> bool {
    // laid out as plain numbers first, and with no way out before the end, the compiler compares
    // several at once
    let row = row.each_ref().map(Cell::numbers);
    let pairs = row.as_flattened().iter().zip(shown.as_flattened());
    pairs.fold(0, |unlike, (now, was)| unlike | (now ^ was)) == 0
}

/// Whether the second plane says more about a cell.
fn has_more(cell: &Shown) -> bool {
    cell[2] & 1 << 31 != 0
}

fn is_right_half(row: &[Cell], x: usize) -> bool {
    row[x].is_pad() && x > 0 && is_wide(&row[x - 1])
}

/// Puts right the cells of a row that a terminal would not print as they stand: half a wide
/// character is none, and the right half of a whole one looks as the left one does. A cluster
/// says where it lies in the store, and where there is no room, its first code point stands.
fn mend(row: &[Cell], shown: &mut [Shown], texts: &mut Texts, store: &mut [u8]) {
    for (x, cell) in row.iter().enumerate() {
        if cell.is_simple() {
            continue;
        }
        let mut mended = *cell;
        if is_right_half(row, x) {
            mended = row[x - 1];
            mended.set_pad(' ');
        } else if cell.is_pad() {
            mended.set_ch(' ');
        } else if (cell.cluster().is_some() || width::may_be_wide(cell.ch()))
            && is_wide(cell)
            && !row.get(x + 1).is_some_and(Cell::is_pad)
        {
            mended.set_ch('?');
        } else if let Some(text) = cell.cluster() {
            let place = texts.place(store, text);
            if place != 0 {
                shown[x] = cell.stored(place);
                continue;
            }
            mended.set_ch(cell.ch());
        } else {
            continue;
        }
        shown[x] = mended.numbers();
    }
}

#[cfg(test)]
mod tests;
