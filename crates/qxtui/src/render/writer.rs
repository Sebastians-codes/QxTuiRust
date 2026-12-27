//! Escape sequences and numbers as bytes, appended to the frame.

use crate::Color;

/// "000" to "999" without their leading zeros, and how long each is: a colour component or a
/// small count is a table lookup, not a division loop.
const SMALL: [[u8; 4]; 1000] = {
    let mut table = [[0; 4]; 1000];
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
        table[n][3] = len as u8;
        n += 1;
    }
    table
};

/// 0..1000, as digits.
fn small(out: &mut Vec<u8>, n: usize) {
    let entry = SMALL[n];
    // a copy of fixed size, cut back, is cheaper than one of a length known only here
    out.extend_from_slice(&entry[..3]);
    out.truncate(out.len() - 3 + entry[3] as usize);
}

pub(super) fn int(out: &mut Vec<u8>, value: i32) {
    if value < 0 {
        out.push(b'-');
    }
    let mut left = value.unsigned_abs();
    if left < 1000 {
        return small(out, left as usize);
    }
    let mut digits = [0; 10];
    let mut at = digits.len();
    while left > 0 {
        at -= 1;
        digits[at] = b'0' + (left % 10) as u8;
        left /= 10;
    }
    out.extend_from_slice(&digits[at..]);
}

/// `ESC [ n f`.
pub(super) fn csi(out: &mut Vec<u8>, n: i32, f: u8) {
    out.extend_from_slice(b"\x1b[");
    int(out, n);
    out.push(f);
}

/// `ESC [ n f`, the count left out when it is 1.
pub(super) fn csi_count(out: &mut Vec<u8>, n: i32, f: u8) {
    out.extend_from_slice(b"\x1b[");
    if n > 1 {
        int(out, n);
    }
    out.push(f);
}

/// CUP: the cursor to `row` and `column`, both from 1. A moving cursor is said before every wide
/// character, so the sequence is one write; a screen past 999 cells takes the long way.
pub(super) fn cup(out: &mut Vec<u8>, row: i32, column: i32) {
    if !(0..1000).contains(&row) || !(0..1000).contains(&column) {
        out.extend_from_slice(b"\x1b[");
        int(out, row);
        out.push(b';');
        int(out, column);
        out.push(b'H');
        return;
    }
    let mut s = Sequence::new(out, b"\x1b[");
    s.number(row as usize);
    s.number(column as usize);
    s.end(Some(b'H'));
}

/// A colour component with the `;` after it, and how long the two are.
const COMPONENT: [([u8; 4], u8); 256] = {
    let mut table = [([b';'; 4], 0); 256];
    let mut n = 0;
    while n < 256 {
        let len = SMALL[n][3] as usize;
        let mut i = 0;
        while i < len {
            table[n].0[i] = SMALL[n][i];
            i += 1;
        }
        table[n].1 = len as u8 + 1;
        n += 1;
    }
    table
};

/// A sequence written straight into room made for all of it at once: a picture writes two
/// colours for every cell, and an append for every part of them was most of its bytes' cost.
/// (Put together on the stack and appended, it is read back before its small writes are
/// through, and that costs more than it saves.)
struct Sequence<'a> {
    out: &'a mut Vec<u8>,
    len: usize,
}

impl<'a> Sequence<'a> {
    /// The longest there is, two 24-bit colours, and room for the copy at its end.
    const ROOM: usize = 48;

    #[inline(always)]
    fn new<const N: usize>(out: &'a mut Vec<u8>, head: &[u8; N]) -> Self {
        let len = out.len();
        out.extend_from_slice(&[0; Self::ROOM]);
        let mut sequence = Self { out, len };
        sequence.text(head);
        sequence
    }

    #[inline(always)]
    fn text<const N: usize>(&mut self, text: &[u8; N]) {
        self.out[self.len..self.len + N].copy_from_slice(text);
        self.len += N;
    }

    /// A number below 1000 with the `;` after it.
    #[inline(always)]
    fn number(&mut self, n: usize) {
        if n < 256 {
            let (text, len) = &COMPONENT[n];
            self.out[self.len..self.len + 4].copy_from_slice(text);
            self.len += usize::from(*len);
        } else {
            let entry = SMALL[n];
            let digits = usize::from(entry[3]);
            self.out[self.len..self.len + 3].copy_from_slice(&entry[..3]);
            self.out[self.len + digits] = b';';
            self.len += digits + 1;
        }
    }

    /// `r;g;b;`
    #[inline(always)]
    fn rgb(&mut self, c: Color) {
        for part in [c.r(), c.g(), c.b()] {
            self.number(usize::from(part));
        }
    }

    /// Cuts the room left over, the last byte replaced by `end` if that is given.
    #[inline(always)]
    fn end(self, end: Option<u8>) {
        if let Some(end) = end {
            self.out[self.len - 1] = end;
        }
        self.out.truncate(self.len);
    }
}

/// The SGR parameters of a colour that isn't the default: `kind` is 38 (text), 48
/// (background) or 58 (underline).
pub(super) fn color(out: &mut Vec<u8>, kind: &[u8; 2], c: Color) {
    if c.is_rgb() {
        let mut s = Sequence::new(out, kind);
        s.text(b";2;");
        s.rgb(c);
        // the `;` after blue is not part of the colour
        s.len -= 1;
        s.end(None);
    } else {
        out.extend_from_slice(kind);
        out.extend_from_slice(b";5;");
        int(out, c.raw());
    }
}

/// One 24-bit colour and nothing else new: text changing colour along a line.
pub(super) fn rgb_alone(out: &mut Vec<u8>, kind: &[u8; 2], c: Color) {
    let mut s = Sequence::new(out, b"\x1b[");
    s.text(kind);
    s.text(b";2;");
    s.rgb(c);
    s.end(Some(b'm'));
}

/// Both colours 24-bit and both new: the whole SGR at once (an animated picture).
pub(super) fn rgb_both(out: &mut Vec<u8>, fg: Color, bg: Color) {
    let mut s = Sequence::new(out, b"\x1b[38;2;");
    s.rgb(fg);
    s.text(b"48;2;");
    s.rgb(bg);
    s.end(Some(b'm'));
}

#[inline]
pub(super) fn char(out: &mut Vec<u8>, c: char) {
    if c.is_ascii() {
        out.push(c as u8);
    } else {
        // the bytes are put together in a register: read back from a buffer they were just
        // written to, one by one, they stall the loop
        let code = u32::from(c);
        let tail = |shift: u32| 0x80 | ((code >> shift) & 0x3F);
        let (bytes, n) = if code < 0x800 {
            (0xC0 | (code >> 6) | tail(0) << 8, 2)
        } else if code < 0x1_0000 {
            (0xE0 | (code >> 12) | tail(6) << 8 | tail(0) << 16, 3)
        } else {
            (0xF0 | (code >> 18) | tail(12) << 8 | tail(6) << 16 | tail(0) << 24, 4)
        };
        let end = out.len() + n;
        out.extend_from_slice(&bytes.to_le_bytes());
        out.truncate(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_is_written_as_utf8() {
        let mut out = Vec::new();
        for c in '\0'..=char::MAX {
            out.clear();
            out.push(b'x');
            char(&mut out, c);
            assert_eq!(out[1..], *c.encode_utf8(&mut [0; 4]).as_bytes(), "{c:?}");
        }
    }

    #[test]
    fn cursor_positions_are_written_as_the_standard_library_writes_them() {
        for n in -2..1200 {
            for (row, column) in [(n, 1), (1, n), (n, 999 - n)] {
                let mut out = vec![b'x'];
                cup(&mut out, row, column);
                assert_eq!(String::from_utf8(out), Ok(format!("x\x1b[{row};{column}H")));
            }
        }
    }

    #[test]
    fn colours_are_written_as_the_standard_library_writes_them() {
        for n in 0..=255u8 {
            let (fg, bg) = (Color::rgb(n, 255 - n, n / 3), Color::rgb(n / 10, n, 7));
            let parts = |c: Color| format!("{};{};{}", c.r(), c.g(), c.b());
            let mut out = vec![b'x'];
            color(&mut out, b"58", fg);
            color(&mut out, b"38", Color::palette(n));
            rgb_both(&mut out, fg, bg);
            rgb_alone(&mut out, b"48", bg);
            let (a, b) = (parts(fg), parts(bg));
            let both = format!("\x1b[38;2;{a};48;2;{b}m");
            let expected = format!("x58;2;{a}38;5;{n}{both}\x1b[48;2;{b}m");
            assert_eq!(String::from_utf8(out), Ok(expected));
        }
    }

    #[test]
    fn numbers_are_written_as_the_standard_library_writes_them() {
        let ends = [i32::MIN, i32::MIN + 1, i32::MAX, -1000, -999];
        for n in (-1100..1100).chain(ends) {
            let mut out = vec![b'x'];
            int(&mut out, n);
            assert_eq!(out, format!("x{n}").into_bytes());
        }
    }
}
