//! Escape sequences and numbers as bytes, appended to the frame.

use crate::Color;

/// 0 to 999 as text with a `;` after it, and in the last byte how long the two are: a colour
/// component or a small count is one load, not a division loop.
static NUMBERS: [[u8; 8]; 1000] = {
    let mut table = [[b';', b';', b';', b';', 0, 0, 0, 0]; 1000];
    let mut n = 0;
    while n < 1000 {
        let len = if n >= 100 {
            3
        } else if n >= 10 {
            2
        } else {
            1
        };
        let mut left = n;
        let mut i = len;
        while i > 0 {
            i -= 1;
            table[n][i] = b'0' + (left % 10) as u8;
            left /= 10;
        }
        table[n][7] = len as u8 + 1;
        n += 1;
    }
    table
};

pub(super) type Block = [u8; BLOCK];
/// Small enough to stay in the first cache, big enough that its copy is a small part of a frame.
pub(super) const BLOCK: usize = 4096;
/// The most that one piece takes, room for the copies at its end included.
const ROOM: usize = 64;

/// The bytes of a frame on their way to the output, put together in a block and appended a block
/// at a time. A row is hundreds of pieces of a few bytes; appended one by one, each asks for room
/// and moves the end of a vector in memory.
pub(super) struct Sink<'a> {
    out: &'a mut Vec<u8>,
    block: &'a mut Block,
    /// How much of the block is taken.
    at: usize,
}

impl<'a> Sink<'a> {
    pub(super) fn new(out: &'a mut Vec<u8>, block: &'a mut Block) -> Self {
        Self { out, block, at: 0 }
    }

    /// How long the output is with what is still in the block.
    pub(super) fn len(&self) -> usize {
        self.out.len() + self.at
    }

    /// Runs `work` on a sink of its own, which stays in registers as long as nothing there takes
    /// its address: for the loops that write most, and for calls out of them.
    #[inline(always)]
    pub(super) fn apart<R>(&mut self, work: impl FnOnce(&mut Sink<'_>) -> R) -> R {
        let mut own = Sink { out: self.out, block: self.block, at: self.at };
        let answer = work(&mut own);
        self.at = own.at;
        answer
    }

    pub(super) fn flush(&mut self) {
        append(self.out, &self.block[..self.at]);
        self.at = 0;
    }

    /// The output itself, with all there is so far in it.
    pub(super) fn whole(&mut self) -> &mut Vec<u8> {
        self.flush();
        self.out
    }

    /// Takes back everything after the first `len` bytes of the output.
    pub(super) fn cut(&mut self, len: usize) {
        if len >= self.out.len() {
            self.at = self.at.min(len - self.out.len());
        } else {
            self.out.truncate(len);
            self.at = 0;
        }
    }

    #[inline(always)]
    fn room(&mut self) -> &mut [u8; ROOM] {
        if self.at > BLOCK - ROOM {
            self.flush();
        }
        self.block[self.at..].first_chunk_mut().expect("just made")
    }

    #[inline(always)]
    pub(super) fn push(&mut self, byte: u8) {
        self.room()[0] = byte;
        self.at += 1;
    }

    /// The first `taken` of a few bytes: all of them are written, which is cheaper than a copy
    /// of a length known only here.
    #[inline(always)]
    pub(super) fn some<const N: usize>(&mut self, bytes: [u8; N], taken: usize) {
        self.room()[..N].copy_from_slice(&bytes);
        self.at += taken;
    }

    #[inline(always)]
    pub(super) fn text<const N: usize>(&mut self, text: &[u8; N]) {
        self.some(*text, N);
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) {
        if bytes.len() > BLOCK - self.at {
            self.flush();
            if bytes.len() > BLOCK {
                return self.out.extend_from_slice(bytes);
            }
        }
        self.block[self.at..self.at + bytes.len()].copy_from_slice(bytes);
        self.at += bytes.len();
    }

    /// Several parts of one sequence, with one question for room. `write` answers how long it is.
    #[inline(always)]
    fn sequence(&mut self, write: impl FnOnce(Sequence<'_>) -> usize) {
        self.at += write(Sequence { room: self.room(), len: 0 });
    }
}

/// Takes the parts of a sink, not the sink: see [`Sink::apart`].
#[cold]
#[inline(never)]
fn append(out: &mut Vec<u8>, block: &[u8]) {
    out.extend_from_slice(block);
}

struct Sequence<'a> {
    room: &'a mut [u8; ROOM],
    len: usize,
}

impl Sequence<'_> {
    #[inline(always)]
    fn text<const N: usize>(&mut self, text: &[u8; N]) {
        self.room[self.len..self.len + N].copy_from_slice(text);
        self.len += N;
    }

    /// A number below 1000 with the `;` after it.
    #[inline(always)]
    fn number(&mut self, n: usize) {
        let (text, len) = number(n);
        self.room[self.len..self.len + 4].copy_from_slice(&text);
        self.len += len;
    }

    /// `r;g;b;`
    #[inline(always)]
    fn rgb(&mut self, c: Color) {
        for part in [c.r(), c.g(), c.b()] {
            self.number(usize::from(part));
        }
    }

    /// Replaces the `;` after the last number. Answers how long the sequence is.
    #[inline(always)]
    fn end(self, end: u8) -> usize {
        self.room[self.len - 1] = end;
        self.len
    }
}

/// A number below 1000 with a `;` after it, and the length of the two.
#[inline(always)]
fn number(n: usize) -> ([u8; 4], usize) {
    let entry = u64::from_le_bytes(NUMBERS[n]);
    ((entry as u32).to_le_bytes(), (entry >> 56) as usize)
}

pub(super) fn int(out: &mut Sink<'_>, value: i32) {
    if value < 0 {
        out.push(b'-');
    }
    let mut left = value.unsigned_abs();
    if left < 1000 {
        let (text, len) = number(left as usize);
        // without its `;`
        return out.some(text, len - 1);
    }
    let mut digits = [0; 10];
    let mut at = digits.len();
    while left > 0 {
        at -= 1;
        digits[at] = b'0' + (left % 10) as u8;
        left /= 10;
    }
    out.bytes(&digits[at..]);
}

/// `ESC [ n f`.
pub(super) fn csi(out: &mut Sink<'_>, n: i32, f: u8) {
    out.text(b"\x1b[");
    int(out, n);
    out.push(f);
}

/// `ESC [ n f`, the count left out when it is 1.
pub(super) fn csi_count(out: &mut Sink<'_>, n: i32, f: u8) {
    out.text(b"\x1b[");
    if n > 1 {
        int(out, n);
    }
    out.push(f);
}

/// CUP: the cursor to `row` and `column`, both from 1. A moving cursor is said before every wide
/// character, so the sequence is one piece; a screen past 999 cells takes the long way.
pub(super) fn cup(out: &mut Sink<'_>, row: i32, column: i32) {
    if !(0..1000).contains(&row) || !(0..1000).contains(&column) {
        out.text(b"\x1b[");
        int(out, row);
        out.push(b';');
        int(out, column);
        return out.push(b'H');
    }
    out.sequence(|mut s| {
        s.text(b"\x1b[");
        s.number(row as usize);
        s.number(column as usize);
        s.end(b'H')
    });
}

/// [`cup`] to one column after another of the same row.
pub(super) struct Row {
    row: i32,
    /// `ESC [ row ;`, for a row below 1000.
    start: [u8; 8],
    len: usize,
}

impl Row {
    pub(super) fn new(row: i32) -> Self {
        let mut start = [0; 8];
        let mut len = 0;
        if (0..1000).contains(&row) {
            let (text, digits) = number(row as usize);
            start[..2].copy_from_slice(b"\x1b[");
            start[2..6].copy_from_slice(&text);
            len = 2 + digits;
        }
        Self { row, start, len }
    }

    #[inline(always)]
    pub(super) fn cup(&self, out: &mut Sink<'_>, column: i32) {
        if self.len == 0 || !(0..1000).contains(&column) {
            return out.apart(|out| cup(out, self.row, column));
        }
        out.sequence(|mut s| {
            s.text(&self.start);
            s.len = self.len;
            s.number(column as usize);
            s.end(b'H')
        });
    }
}

/// The SGR parameters of a colour that isn't the default: `kind` is 38 (text), 48
/// (background) or 58 (underline).
pub(super) fn color(out: &mut Sink<'_>, kind: &[u8; 2], c: Color) {
    if c.is_rgb() {
        out.sequence(|mut s| {
            s.text(kind);
            s.text(b";2;");
            s.rgb(c);
            // the `;` after blue is not part of the colour
            s.len - 1
        });
    } else {
        out.text(kind);
        out.text(b";5;");
        int(out, c.raw());
    }
}

/// One 24-bit colour and nothing else new: text changing colour along a line.
#[inline(always)]
pub(super) fn rgb_alone(out: &mut Sink<'_>, kind: &[u8; 2], c: Color) {
    // out of line, and its length back in a register: where the next piece goes waits for it
    #[inline(never)]
    fn write(mut s: Sequence<'_>, kind: [u8; 2], c: Color) -> usize {
        s.text(b"\x1b[");
        s.text(&kind);
        s.text(b";2;");
        s.rgb(c);
        s.end(b'm')
    }
    out.sequence(|s| write(s, *kind, c));
}

/// Both colours 24-bit and both new: the whole SGR at once (an animated picture).
#[inline(always)]
pub(super) fn rgb_both(out: &mut Sink<'_>, fg: Color, bg: Color) {
    #[inline(never)]
    fn write(mut s: Sequence<'_>, fg: Color, bg: Color) -> usize {
        s.text(b"\x1b[38;2;");
        s.rgb(fg);
        s.text(b"48;2;");
        s.rgb(bg);
        s.end(b'm')
    }
    out.sequence(|s| write(s, fg, bg));
}

#[inline(always)]
pub(super) fn char(out: &mut Sink<'_>, c: char) {
    code(out, u32::from(c));
}

/// A character by its number.
#[inline(always)]
pub(super) fn code(out: &mut Sink<'_>, code: u32) {
    if code < 0x80 {
        return out.push(code as u8);
    }
    // the bytes are put together in a register: read back from a buffer they were just
    // written to, one by one, they stall the loop
    let tail = |shift: u32| 0x80 | ((code >> shift) & 0x3F);
    let (bytes, n) = if code < 0x800 {
        (0xC0 | (code >> 6) | tail(0) << 8, 2)
    } else if code < 0x1_0000 {
        (0xE0 | (code >> 12) | tail(6) << 8 | tail(0) << 16, 3)
    } else {
        (0xF0 | (code >> 18) | tail(12) << 8 | tail(6) << 16 | tail(0) << 24, 4)
    };
    out.some(bytes.to_le_bytes(), n);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `write` appends after an `x`.
    fn written(write: impl FnOnce(&mut Sink<'_>)) -> String {
        let (mut out, mut block) = (vec![b'x'], [0; BLOCK]);
        let mut sink = Sink::new(&mut out, &mut block);
        write(&mut sink);
        sink.flush();
        String::from_utf8(out).expect("UTF-8")
    }

    #[test]
    fn a_kept_row_moves_the_cursor_as_the_whole_sequence_does() {
        let edges = [i32::MIN, -1, 0, 1, 9, 10, 99, 100, 999, 1000, 1001, i32::MAX];
        for row in edges {
            let kept = Row::new(row);
            for column in edges {
                let sent = written(|out| kept.cup(out, column));
                assert_eq!(sent, written(|out| cup(out, row, column)));
                assert_eq!(sent, format!("x\x1b[{row};{column}H"));
            }
        }
    }

    #[test]
    fn every_character_is_written_as_utf8() {
        for some in ('\0'..=char::MAX).collect::<Vec<_>>().chunks(1 << 16) {
            let text: String = some.iter().collect();
            let out = written(|out| some.iter().for_each(|&c| char(out, c)));
            assert!(out[1..] == text, "between {:?} and {:?}", some[0], some[some.len() - 1]);
        }
    }

    #[test]
    fn cursor_positions_are_written_as_the_standard_library_writes_them() {
        for n in -2..1200 {
            for (row, column) in [(n, 1), (1, n), (n, 999 - n)] {
                let out = written(|out| cup(out, row, column));
                assert_eq!(out, format!("x\x1b[{row};{column}H"));
            }
        }
    }

    #[test]
    fn colours_are_written_as_the_standard_library_writes_them() {
        for n in 0..=255u8 {
            let (fg, bg) = (Color::rgb(n, 255 - n, n / 3), Color::rgb(n / 10, n, 7));
            let parts = |c: Color| format!("{};{};{}", c.r(), c.g(), c.b());
            let out = written(|out| {
                color(out, b"58", fg);
                color(out, b"38", Color::palette(n));
                rgb_both(out, fg, bg);
                rgb_alone(out, b"48", bg);
            });
            let (a, b) = (parts(fg), parts(bg));
            let both = format!("\x1b[38;2;{a};48;2;{b}m");
            assert_eq!(out, format!("x58;2;{a}38;5;{n}{both}\x1b[48;2;{b}m"));
        }
    }

    #[test]
    fn numbers_are_written_as_the_standard_library_writes_them() {
        let ends = [i32::MIN, i32::MIN + 1, i32::MAX, -1000, -999];
        for n in (-1100..1100).chain(ends) {
            assert_eq!(written(|out| int(out, n)), format!("x{n}"));
        }
    }

    #[test]
    fn pieces_of_any_length_come_out_whole_and_in_order() {
        let long: Vec<u8> = (0..3 * BLOCK).map(|i| b'a' + (i % 23) as u8).collect();
        for around in [1, ROOM, BLOCK - ROOM, BLOCK, 2 * BLOCK] {
            for len in around - 1..around + 2 {
                for before in [0, 1, BLOCK - ROOM, BLOCK - ROOM + 1, BLOCK - 1, BLOCK] {
                    let mut expected = vec![b'x'; 1 + before];
                    expected.extend_from_slice(&long[..len]);
                    expected.extend_from_slice(b"\x1b[7;8H");
                    let out = written(|out| {
                        (0..before).for_each(|_| out.push(b'x'));
                        out.bytes(&long[..len]);
                        cup(out, 7, 8);
                        assert_eq!(out.len(), expected.len());
                    });
                    assert!(out.as_bytes() == expected, "{len} bytes after {before}");
                }
            }
        }
    }

    #[test]
    fn a_cut_leaves_the_front_of_the_output() {
        for len in [1, 5, BLOCK, BLOCK + 1, 2 * BLOCK + 7] {
            for keep in [0, 1, 4, BLOCK - 1, BLOCK, BLOCK + 1, 3 * BLOCK] {
                let out = written(|out| {
                    (0..len).for_each(|_| out.push(b'a'));
                    out.cut(keep);
                    out.push(b'z');
                });
                let whole = format!("x{}", "a".repeat(len));
                assert_eq!(out, format!("{}z", &whole[..keep.min(whole.len())]));
            }
        }
    }
}
