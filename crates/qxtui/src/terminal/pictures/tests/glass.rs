//! A terminal's end of a screen in shared memory (docs/PICTURE-PROTOCOL.md, annex A). It keeps
//! what it shows by the moves and runs it is told alone, holds that against the buffer, and
//! names every rule the program breaks.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use super::far::{memory, message, word};
use crate::Color;
use crate::Size;
use crate::render::{Style, image, width};
use crate::terminal::pictures::memory::Mapped;
use crate::testing::ScreenCell;

const SHAPES_ROOM: u32 = 64;
/// Bytes for the lists of drawings: the least there may be.
const DRAWN: u32 = 1_573_120;
/// Bytes a cell has in each plane.
const CELL: usize = 12;
const MORE: usize = 8;
/// Runs there is room for in a row.
const RUNS: usize = 4;

/// What is in front of the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sight {
    pub size: Size,
    pub cells: Vec<ScreenCell>,
    pub cursor: Option<(i32, i32)>,
}

/// How often things came up.
#[derive(Clone, Copy, Debug, Default)]
pub struct Counts {
    pub rings: usize,
    pub whole: usize,
    pub parts: usize,
    pub moves: usize,
    pub same: usize,
    pub lined: usize,
    pub copied: usize,
    pub printed: usize,
    pub kept: usize,
    /// Buffers found in the middle of a write.
    pub torn: usize,
    /// The number of the last frame.
    pub last: u64,
}

impl Counts {
    pub fn add(&mut self, more: Self) {
        self.rings += more.rings;
        self.whole += more.whole;
        self.parts += more.parts;
        self.moves += more.moves;
        self.same += more.same;
        self.lined += more.lined;
        self.last = more.last.max(self.last);
        self.copied += more.copied;
        self.printed += more.printed;
        self.kept += more.kept;
        self.torn += more.torn;
    }
}

/// What a terminal does that has not got what it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    Refused,
    Misfit,
    Ignored,
}

struct Ring {
    generation: u32,
    size: Size,
    offset: usize,
    stride: usize,
    /// Where the shapes lie, and where the drawings do; 0 where there is no room for any.
    area: usize,
    drawings: usize,
    /// Bytes for the lists there.
    drawn: usize,
    buffers: Vec<Mapped>,
    store: Mapped,
}

/// A drawing as its record and the lists behind it say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub record: Vec<u32>,
    pub points: Vec<[u32; 2]>,
    pub marks: Vec<Vec<u32>>,
}

/// A free text as its record and the store say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    pub record: Vec<u32>,
    pub text: String,
}

/// A mask as its record and the store say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Painted {
    pub record: Vec<u32>,
    pub bytes: Vec<u8>,
}

/// What a terminal has read of a generation's lists: by where they lie and their version.
type Lists = HashMap<(usize, u32), Vec<u32>>;

/// A buffer the program may not touch: its generation, itself, and the frame in it.
type Lent = (u32, usize, u64);

/// The planes of a screen: a cell's three numbers, and the two it has no room for.
type Planes = (Vec<[u32; 3]>, Vec<[u32; 2]>);

/// The frame that is shown, as it was told, and where it lies.
struct Now {
    lent: Lent,
    planes: Planes,
    sight: Sight,
    /// All that was in the buffer, while the program may not touch it.
    held: Option<Vec<u32>>,
}

#[derive(Default)]
pub struct Glass {
    /// Those the program has, the newest last.
    rings: Vec<Ring>,
    /// The last generation asked for, and when, if nobody answered.
    asked: (u32, Option<Instant>),
    /// The last generation that is of no use any more.
    over: u32,
    frame: u64,
    now: Option<Now>,
    /// Whoever draws the window has no frame yet.
    anew: bool,
    /// None that came late was missed: the next one that does is told against what is shown.
    follows: bool,
    /// Buffers go back later: from when on, once a frame has been kept.
    keep: Option<Option<Instant>>,
    kept: Vec<Lent>,
    /// It says that it draws drawings.
    pub draws: bool,
    /// It speaks version 1 of the protocol.
    pub older: bool,
    /// The most bytes it gives the lists of drawings, where it has a most.
    pub most_drawn: Option<u32>,
    /// Those of the last frame, and the lists of the generation that `lists` names.
    pub drawn: Vec<Drawn>,
    lists: (u32, Lists),
    /// It says that it draws free texts, and those of the last frame.
    pub writes: bool,
    pub placed: Vec<Placed>,
    /// It says that it paints masks, and those of the last frame.
    pub paints: bool,
    pub painted: Vec<Painted>,
    /// It says that it lays pictures over the cells, and the records of those of the last frame.
    pub lays: bool,
    pub laid: Vec<[u32; 10]>,
    /// The same of pictures among the shapes.
    pub shows_among: bool,
    pub among: Vec<[u32; 10]>,
    /// The records of what scrolls and of the marks that glide, in the last frame.
    pub gliding: Vec<[u32; 10]>,
    pub counts: Counts,
}

fn long(numbers: &[u32], at: usize) -> u64 {
    u64::from(numbers[at]) | u64::from(numbers[at + 1]) << 32
}

impl Ring {
    fn planes(&self, numbers: &[u32]) -> Planes {
        let (w, h) = (self.size.w as usize, self.size.h as usize);
        let row = |y: usize| &numbers[(self.offset + y * self.stride) / 4..][..w * 3];
        let cells = (0..h).flat_map(|y| row(y).as_chunks::<3>().0).copied().collect();
        let more = &numbers[(self.offset + h * self.stride) / 4..][..w * h * 2];
        (cells, more.as_chunks::<2>().0.to_vec())
    }

    fn runs<'a>(&self, numbers: &'a [u32]) -> &'a [[u32; 2]] {
        let (w, h) = (self.size.w as usize, self.size.h as usize);
        let at = (self.offset + h * self.stride + w * h * MORE) / 4;
        numbers[at..][..h * RUNS * 2].as_chunks::<2>().0
    }

    /// The drawings of a buffer. A list is read once for each version, as the program may take
    /// for granted.
    fn drawn(&self, numbers: &[u32], lists: &mut Lists) -> Result<Vec<Drawn>, String> {
        if self.drawings == 0 {
            return Ok(Vec::new());
        }
        let area = &numbers[self.drawings / 4..][..self.drawn / 4];
        let count = numbers[self.area / 4] as usize;
        let records = numbers[self.area / 4 + 2..][..count * 10].chunks(10);
        let mut drawn = Vec::new();
        for record in records.filter(|record| record[2] & 0xFF == 6) {
            let header = &area[(record[2] >> 16 & 0xFF) as usize * 8..][..8];
            let mut read = |at: u32, count: u32, version: u32, size: usize| {
                let (at, len) = (at as usize / 4, count as usize * size);
                if at < 64 && count > 0 || at + len > area.len() {
                    return Err(format!("a list of {count} at {at}"));
                }
                let there = &area[at..at + len];
                let known = lists.entry((at, version)).or_insert_with(|| there.to_vec());
                if known != there {
                    return Err(format!("another list of version {version} at {at}"));
                }
                Ok(there.to_vec())
            };
            drawn.push(Drawn {
                record: record.to_vec(),
                points: read(header[0], header[1], header[2], 2)?.as_chunks().0.to_vec(),
                marks: {
                    let size = if header[6] == 1 { 6 } else { 5 };
                    let marks = read(header[3], header[4], header[5], size)?;
                    marks.chunks(size).map(<[u32]>::to_vec).collect()
                },
            });
        }
        Ok(drawn)
    }

    /// The free texts of a buffer: each must be one that the terminal takes.
    fn placed(&self, numbers: &[u32]) -> Result<Vec<Placed>, String> {
        let count = numbers[self.area / 4] as usize;
        let records = numbers[self.area / 4 + 2..][..count * 10].chunks(10);
        let store: Vec<u8> = self.store.numbers().iter().flat_map(|n| n.to_le_bytes()).collect();
        let mut placed = Vec::new();
        for record in records.filter(|record| record[2] & 0xFF == 7) {
            let at = record[5] as usize * 8;
            let len = store.get(at..at + 4).map(|len| u32::from_le_bytes(len.try_into().unwrap()));
            let len = len.filter(|len| at > 0 && (1..=256).contains(len));
            let text = len.and_then(|len| store.get(at + 4..at + 4 + len as usize));
            let text = text.and_then(|text| String::from_utf8(text.to_vec()).ok());
            let finite = [record[3], record[4]].iter().all(|&n| f32::from_bits(n).is_finite());
            let zero = record[7] == 0 && record[8] & 0xFF00_FFFF == 0;
            match text.filter(|text| finite && zero && !text.chars().any(char::is_control)) {
                Some(text) => placed.push(Placed { record: record.to_vec(), text }),
                None => return Err(format!("a free text that can't be read: {record:x?}")),
            }
        }
        if placed.len() > 1024 || placed.iter().map(|p| p.text.len()).sum::<usize>() > 32_768 {
            return Err(format!("too many free texts: {}", placed.len()));
        }
        Ok(placed)
    }

    /// The pictures over the cells of a buffer: each must be one that the terminal takes.
    fn laid(&self, numbers: &[u32]) -> Result<Vec<[u32; 10]>, String> {
        let count = numbers[self.area / 4] as usize;
        let records = numbers[self.area / 4 + 2..][..count * 10].as_chunks::<10>().0;
        let laid: Vec<_> =
            records.iter().filter(|record| record[2] & 0xFF == 10).copied().collect();
        let fine = |record: &[u32; 10]| {
            let sides = [record[4], record[7]].iter().all(|n| n & 0xFFFF != 0 && n >> 16 != 0);
            let zero = record[2] == 10 && record[6] == 0 && record[8] & 0xFF00_FFFF == 0;
            sides && zero && record[5] != 0 && record[9] & 0xFFFF == 0
        };
        match laid.iter().find(|record| !fine(record)) {
            Some(record) => Err(format!("a picture that can't be laid over: {record:x?}")),
            None if laid.len() > 16 => Err(format!("too many pictures over: {}", laid.len())),
            None => Ok(laid),
        }
    }

    /// The pictures among the shapes of a buffer: each must be one that the terminal takes.
    fn among(&self, numbers: &[u32]) -> Result<Vec<[u32; 10]>, String> {
        let count = numbers[self.area / 4] as usize;
        let records = numbers[self.area / 4 + 2..][..count * 10].as_chunks::<10>().0;
        let among: Vec<_> =
            records.iter().filter(|record| record[2] & 0xFF == 11).copied().collect();
        let fine = |record: &[u32; 10]| {
            let zero = [4, 6, 7, 8, 9].iter().all(|&at| record[at] == 0);
            record[2] >> 9 == 0 && zero && record[5] != 0
        };
        match among.iter().find(|record| !fine(record)) {
            Some(record) => Err(format!("a part of a picture that can't be shown: {record:x?}")),
            None if among.len() > 256 => Err(format!("too many parts: {}", among.len())),
            None => Ok(among),
        }
    }

    /// The masks of a buffer: each must be one that the terminal takes.
    fn painted(&self, numbers: &[u32]) -> Result<Vec<Painted>, String> {
        let count = numbers[self.area / 4] as usize;
        let records = numbers[self.area / 4 + 2..][..count * 10].chunks(10);
        let store: Vec<u8> = self.store.numbers().iter().flat_map(|n| n.to_le_bytes()).collect();
        let mut painted = Vec::new();
        for record in records.filter(|record| record[2] & 0xFF == 9) {
            let at = record[5] as usize * 8;
            let [width, height] = [record[4] & 0xFFFF, record[4] >> 16];
            let len = store.get(at..at + 4).map(|len| u32::from_le_bytes(len.try_into().unwrap()));
            let len = len.filter(|&len| at > 0 && len == width * height);
            let bytes = len.and_then(|len| store.get(at + 4..at + 4 + len as usize));
            let sides = [width, height].iter().all(|side| (1..=256).contains(side));
            let zero = record[2] == 9 && record[8] & 0xFF00_FFFF == 0 && record[9] & 0xFFFF == 0;
            match bytes.filter(|_| sides && zero) {
                Some(bytes) => {
                    painted.push(Painted { record: record.to_vec(), bytes: bytes.to_vec() });
                }
                None => return Err(format!("a mask that can't be read: {record:x?}")),
            }
        }
        if painted.len() > 1024 {
            return Err(format!("too many masks: {}", painted.len()));
        }
        Ok(painted)
    }

    /// The records of a buffer that say what glides: of kind 8, or with flag 128.
    fn gliding(&self, numbers: &[u32]) -> Vec<[u32; 10]> {
        if self.area == 0 {
            return Vec::new();
        }
        let count = numbers[self.area / 4] as usize;
        let records = numbers[self.area / 4 + 2..][..count * 10].as_chunks().0;
        let glides = |record: &&[u32; 10]| record[2] & 0xFF == 8 || record[2] >> 15 & 1 != 0;
        records.iter().filter(glides).copied().collect()
    }

    /// What the numbers of a buffer stand for.
    fn sight(&self, numbers: &[u32]) -> Result<Sight, String> {
        let (cells, more) = self.planes(numbers);
        let w = self.size.w as usize;
        let mut shown: Vec<ScreenCell> = Vec::with_capacity(cells.len());
        for (at, (cell, more)) in cells.iter().zip(&more).enumerate() {
            let [fg, bg, glyph] = *cell;
            let color = |raw: u32| Color::from_raw(raw as i32);
            let known = |raw: u32| raw == u32::MAX || raw < 256 || raw >> 24 == 0x40;
            let (picture, pad) = (glyph >> 21 & 1 != 0, glyph >> 22 & 1 != 0);
            let ch = char::from_u32(glyph & 0x1F_FFFF).filter(|ch| *ch >= ' ');
            // of a right half, the character says nothing
            let ch = match (picture, pad) {
                (true, true) => None,
                (true, false) => Some(image::PLACEHOLDER),
                (false, true) => Some(' '),
                (false, false) => ch,
            };
            let place = (at % w, at / w);
            let Some(ch) = ch.filter(|_| known(fg) && known(bg)) else {
                return Err(format!("no cell at {place:?}: {cell:x?}"));
            };
            let lined = glyph >> 31 != 0;
            if lined && !known(more[0]) {
                return Err(format!("no line at {place:?}: {more:x?}"));
            }
            let left = shown.last().filter(|_| place.0 > 0);
            let whole = left.is_some_and(|left| !left.pad && width::of(left.ch) == 2);
            let new = ScreenCell {
                ch,
                cluster: None,
                pad,
                fg: color(fg),
                bg: color(bg),
                style: Style::from_bits((glyph >> 23) as u16),
                underline: if lined { color(more[0]) } else { Color::DEFAULT },
                link: 0,
            };
            let as_left =
                left.is_some_and(|left| ScreenCell { ch: ' ', cluster: None, pad, ..*left } == new);
            if pad != whole || pad && !as_left {
                return Err(format!("half a character at {place:?}: {new:?} after {left:?}"));
            }
            shown.push(new);
        }
        if shown.chunks(w).any(|row| !row[w - 1].pad && width::of(row[w - 1].ch) == 2) {
            return Err("a character over the edge".into());
        }
        let [column, row] = [numbers[2] & 0xFFFF, numbers[2] >> 16].map(|side| side as i32);
        let cursor = (numbers[3] & 0xFFFF == 1).then_some((column, row));
        Ok(Sight { size: self.size, cells: shown, cursor })
    }
}

/// The message of new buffers, with their descriptors.
type Made = (Vec<u8>, Vec<OwnedFd>);

impl Glass {
    /// Buffers for a screen, or what the program hears instead. The layout is another each time.
    pub fn ring(&mut self, m: &[u8], trouble: Option<Trouble>) -> Result<Option<Made>, String> {
        let [generation, w, h, _, zero, zeros] = [8, 12, 16, 20, 24, 28].map(|at| word(m, at));
        // version 2 says there how large the lists of drawings are to fit
        if m.len() != 32 || zeros != 0 || (self.older && zero != 0) || w == 0 || h == 0 {
            return Err(format!("a wrong question for cells: {m:?}"));
        }
        if generation <= self.asked.0 {
            return Err(format!("cells {generation} after {}", self.asked.0));
        }
        // whoever gives up on an answer has waited for a second
        if self.asked.1.is_some_and(|at| at.elapsed() < Duration::from_millis(900)) {
            return Err(format!("cells {generation} with a question open"));
        }
        self.asked = (generation, None);
        match trouble {
            Some(Trouble::Refused) => {
                return Ok(Some((message(0x8003, 0, &[0, generation, 1, 0]), Vec::new())));
            }
            Some(Trouble::Ignored) => {
                self.asked.1 = Some(Instant::now());
                return Ok(None);
            }
            Some(Trouble::Misfit) | None => {}
        }
        let offset = [16, 64, 4096][generation as usize % 3];
        let stride = w * CELL as u32 + [0, 4, 52, 256][generation as usize % 4];
        let count = 2 + generation / 2 % 2;
        // behind the runs, room for as many shapes as there may be
        let area = offset + stride * h + w * h * MORE as u32 + h * RUNS as u32 * 8;
        let drawings = (area + 8 + SHAPES_ROOM * 40).next_multiple_of(8);
        if self.most_drawn.is_some_and(|most| zero > most) {
            return Ok(Some((message(0x8003, 0, &[0, generation, 1, 0]), Vec::new())));
        }
        let drawn = if self.draws { zero.max(DRAWN) } else { 0 };
        let len = drawings + drawn;
        let store = 4096;
        let mut made: Vec<OwnedFd> = (0..count).map(|_| memory(len.into())).collect();
        let texts = memory(store);
        self.rings.push(Ring {
            generation,
            size: Size::new(w as i32, h as i32),
            offset: offset as usize,
            stride: stride as usize,
            area: area as usize,
            drawings: if self.draws { drawings as usize } else { 0 },
            drawn: drawn as usize,
            buffers: made.iter().map(|fd| Mapped::sealed(fd, len as usize).unwrap()).collect(),
            store: Mapped::sealed(&texts, store as usize).unwrap(),
        });
        made.push(texts);
        self.counts.rings += 1;
        let width = w + u32::from(trouble.is_some());
        let body = [0, generation, count, 4, width, h, 1, stride, offset, 0, 0, 0, len, 0];
        let mut body = [&body[..], &[store as u32, 0, area, 0, SHAPES_ROOM, 0]].concat();
        if self.draws {
            body.extend([drawings, 0, drawn, 0]);
        }
        Ok(Some((message(0x8002, made.len(), &body), made)))
    }

    /// Takes in a frame, and answers which buffers are free again. `late`: it came over a
    /// connection that is not the last one.
    pub fn frame(&mut self, m: &[u8], late: bool) -> Result<Vec<Vec<u8>>, String> {
        if m.len() < 64 {
            return Err(format!("a short frame: {m:?}"));
        }
        let [generation, buffer] = [8, 12].map(|at| word(m, at));
        let number = u64::from(word(m, 16)) | u64::from(word(m, 20)) << 32;
        let [runs, flags, column, row, shows, moves] =
            [32, 36, 40, 44, 48, 52].map(|at| word(m, at));
        let zero = word(m, 56) | word(m, 60);
        if m.len() != 64 + 16 * moves as usize || moves > 64 || zero != 0 || flags > 1 || shows > 1
        {
            return Err(format!("a wrong frame: {m:?}"));
        }
        if generation <= self.over {
            return Ok(Vec::new()); // sent before the program heard, or said its last word
        }
        let what = format!("frame {number} of cells {generation}");
        let Some(at) = self.rings.iter().position(|ring| ring.generation == generation) else {
            return Err(format!("{what}, which are not there"));
        };
        if number <= self.frame {
            return Err(format!("{what} after {}", self.frame));
        }
        let gap = std::mem::replace(&mut self.frame, number) + 1 != number;
        self.counts.last = number;
        let buffer = buffer as usize;
        let ring = &self.rings[at];
        let Some(memory) = ring.buffers.get(buffer) else {
            return Err(format!("{what} in buffer {buffer}"));
        };
        let shown = self.now.as_ref().filter(|now| now.held.is_some()).map(|now| &now.lent);
        if self.kept.iter().chain(shown).any(|lent| (lent.0, lent.1) == (generation, buffer)) {
            return Err(format!("{what} in a buffer that is not free"));
        }
        let numbers = memory.numbers().to_vec();
        let whole = long(&numbers, 0) == number && memory.frame() == number;
        if late && !(whole && self.follows) {
            // all buffers were the program's again when it heard of the new connection
            self.follows = false;
            return Ok(Vec::new());
        }
        if !whole {
            return Err(format!("{what} has number {}", long(&numbers, 0)));
        }
        let cursor = (shows == 1).then_some((column, row));
        let beside = cursor.map_or(0, |(x, y)| u64::from(x) | u64::from(y) << 16 | 1 << 32);
        if long(&numbers, 2) != beside {
            return Err(format!("{what} tells of the cursor {cursor:?}, not {beside:#x}"));
        }
        let (w, h) = (ring.size.w as u32, ring.size.h as u32);
        if cursor.is_some_and(|(x, y)| x >= w || y >= h) {
            return Err(format!("{what} has its cursor at {cursor:?} of {w}x{h}"));
        }

        let planes = ring.planes(&numbers);
        if flags == 1 {
            if (runs, moves) != (0, 0) {
                return Err(format!("{what} is whole and has {runs} runs and {moves} moves"));
            }
            self.counts.whole += 1;
        } else {
            let before = self.now.as_ref().filter(|now| now.lent.0 == generation);
            let Some(before) = before.filter(|_| (late || !self.anew) && !gap) else {
                return Err(format!("{what} is a part, and there is nothing it is a part of"));
            };
            let mut told = before.planes.clone();
            for m in m[64..].chunks(16) {
                let [first, rows, up, zero] = [0, 4, 8, 12].map(|at| word(m, at));
                if zero != 0 || rows == 0 || first >= h || rows > h - first {
                    return Err(format!("{what} moves {rows} rows from {first} by {up}"));
                }
                let area = (first * w) as usize..((first + rows) * w) as usize;
                let by = (up as i32).rem_euclid(rows as i32) as usize * w as usize;
                told.0[area.clone()].rotate_left(by);
                told.1[area].rotate_left(by);
                self.counts.moves += 1;
            }
            if runs > h * RUNS as u32 {
                return Err(format!("{what} has {runs} runs in {h} rows"));
            }
            for run in &ring.runs(&numbers)[..runs as usize] {
                let [y, x] = [run[0] & 0xFFFF, run[0] >> 16];
                let count = run[1];
                if count == 0 || y >= h || x >= w || count > w - x {
                    return Err(format!("{what} has a run of {count} at {x},{y}"));
                }
                let area = (y * w + x) as usize..(y * w + x + count) as usize;
                told.0[area.clone()].copy_from_slice(&planes.0[area.clone()]);
                told.1[area.clone()].copy_from_slice(&planes.1[area]);
            }
            let same = |at: usize| {
                let lined = planes.0[at][2] >> 31 != 0;
                told.0[at] == planes.0[at] && (!lined || told.1[at] == planes.1[at])
            };
            if let Some(at) = (0..(w * h) as usize).find(|&at| !same(at)) {
                let place = (at as u32 % w, at as u32 / w);
                return Err(format!("{what} doesn't tell of the change at {place:?}"));
            }
            self.counts.parts += 1;
            self.counts.same += usize::from((runs, moves) == (0, 0));
        }
        self.counts.lined += usize::from(planes.0.iter().any(|cell| cell[2] >> 31 != 0));
        let sight = ring.sight(&numbers).map_err(|wrong| format!("{what} has {wrong}"))?;
        if self.lists.0 != generation {
            self.lists = (generation, HashMap::new());
        }
        let drawn = ring.drawn(&numbers, &mut self.lists.1);
        self.drawn = drawn.map_err(|wrong| format!("{what} has {wrong}"))?;
        self.placed = ring.placed(&numbers).map_err(|wrong| format!("{what} has {wrong}"))?;
        if !self.writes && !self.placed.is_empty() {
            return Err(format!("{what} has free texts nobody said it draws"));
        }
        self.painted = ring.painted(&numbers).map_err(|wrong| format!("{what} has {wrong}"))?;
        if !self.paints && !self.painted.is_empty() {
            return Err(format!("{what} has masks nobody said it paints"));
        }
        self.laid = ring.laid(&numbers).map_err(|wrong| format!("{what} has {wrong}"))?;
        if !self.lays && !self.laid.is_empty() {
            return Err(format!("{what} has pictures over the cells nobody said it lays"));
        }
        self.among = ring.among(&numbers).map_err(|wrong| format!("{what} has {wrong}"))?;
        if !self.shows_among && !self.among.is_empty() {
            return Err(format!("{what} has pictures among the shapes nobody said it shows"));
        }
        self.gliding = ring.gliding(&numbers);

        let mut free = std::mem::take(&mut self.kept);
        // (one that comes late holds no buffer: the program may be writing to it already)
        let at_once = generation % 2 == 0 || late;
        let lent = (generation, buffer, number);
        let now = Now { lent, planes, sight, held: (!at_once).then_some(numbers) };
        if let Some(before) = self.now.replace(now)
            && let Some(held) = before.held
        {
            let (of, buffer, _) = before.lent;
            let ring = self.rings.iter().find(|ring| ring.generation == of);
            if ring.is_some_and(|ring| ring.buffers[buffer].numbers() != held) {
                return Err(format!("{what} comes, and the one shown was written to"));
            }
            free.push(before.lent);
        }
        if at_once {
            free.push(lent);
        }
        self.anew &= late;
        self.rings.drain(..at);
        free.retain(|lent| lent.0 == generation);
        if let Some(until) = &mut self.keep
            && !late
        {
            // counted from the first frame kept: one asked for before a slow program draws
            // keeps that frame all the same
            until.get_or_insert_with(|| Instant::now() + Duration::from_millis(5));
            self.kept = free;
            self.counts.kept += 1;
            return Ok(Vec::new());
        }
        Ok(free.into_iter().map(freed).collect())
    }

    /// Buffers go back later from here on, for a while.
    pub fn keep(&mut self) {
        // what is held already has no frame to count from
        self.keep =
            Some((!self.kept.is_empty()).then(|| Instant::now() + Duration::from_millis(5)));
    }

    /// The buffers that go back now.
    pub fn let_go(&mut self) -> Vec<Vec<u8>> {
        if self.keep.take_if(|until| until.is_some_and(|at| at <= Instant::now())).is_none() {
            return Vec::new();
        }
        std::mem::take(&mut self.kept).into_iter().map(freed).collect()
    }

    /// Something else draws the window from here on.
    pub fn moved(&mut self) {
        (self.anew, self.follows) = (true, true);
        self.kept.clear();
        if let Some(now) = &mut self.now {
            now.held = None;
        }
    }

    /// Takes all buffers back. What is shown stays.
    pub fn take_back(&mut self) -> Option<Vec<u8>> {
        let generation = self.rings.last()?.generation;
        self.end(generation);
        Some(message(0x8004, 0, &[0, generation, 8, 0]))
    }

    /// The program is done with its cells, or gone, and what is told of them from now on comes
    /// too late. Answers the last whole frame there is, by nothing but what is in the buffers.
    pub fn leave(&mut self) -> Option<Sight> {
        let mut last: Option<(u64, Result<Sight, String>)> = None;
        for (ring, buffer) in self.rings.iter().flat_map(|r| r.buffers.iter().map(move |b| (r, b)))
        {
            let frame = buffer.frame();
            let numbers = buffer.numbers().to_vec();
            // another one after the copy: it is being written
            let whole = frame != 0 && buffer.frame() == frame;
            self.counts.torn += usize::from(!whole && numbers[4..].iter().any(|n| *n != 0));
            if whole && last.as_ref().is_none_or(|last| last.0 < frame) {
                last = Some((frame, ring.sight(&numbers)));
            }
        }
        // where there are no buffers any more it has what it shows
        let shown = self.now.take().map(|now| now.sight);
        let sight = last.map(|(_, sight)| sight.unwrap()).or(shown);
        self.end(self.asked.0);
        sight
    }

    fn end(&mut self, generation: u32) {
        self.over = generation;
        self.asked.1 = None;
        self.rings.clear();
        self.kept.clear();
        if let Some(now) = &mut self.now {
            now.held = None;
        }
    }

    /// The program is another from here on.
    pub fn forget(&mut self) {
        *self = Self { counts: self.counts, ..Self::default() };
    }

    /// What is shown.
    pub fn shows(&self) -> Option<Sight> {
        self.now.as_ref().map(|now| now.sight.clone())
    }
}

fn freed((generation, buffer, frame): Lent) -> Vec<u8> {
    message(0x8005, 0, &[0, generation, buffer as u32, 0, frame as u32, (frame >> 32) as u32])
}
