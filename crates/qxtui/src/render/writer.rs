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

fn rgb(out: &mut Vec<u8>, c: Color) {
    small(out, c.r() as usize);
    out.push(b';');
    small(out, c.g() as usize);
    out.push(b';');
    small(out, c.b() as usize);
}

/// The SGR parameters of a colour that isn't the default: `kind` is 38 (text), 48
/// (background) or 58 (underline).
pub(super) fn color(out: &mut Vec<u8>, kind: &[u8; 2], c: Color) {
    out.extend_from_slice(kind);
    if c.is_rgb() {
        out.extend_from_slice(b";2;");
        rgb(out, c);
    } else {
        out.extend_from_slice(b";5;");
        int(out, c.raw());
    }
}

/// Both colours 24-bit and both new: the whole SGR at once (an animated picture).
pub(super) fn rgb_both(out: &mut Vec<u8>, fg: Color, bg: Color) {
    out.extend_from_slice(b"\x1b[38;2;");
    rgb(out, fg);
    out.extend_from_slice(b";48;2;");
    rgb(out, bg);
    out.push(b'm');
}

pub(super) fn char(out: &mut Vec<u8>, c: char) {
    if c.is_ascii() {
        out.push(c as u8);
    } else {
        let mut bytes = [0; 4];
        let end = out.len() + c.encode_utf8(&mut bytes).len();
        out.extend_from_slice(&bytes);
        out.truncate(end);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
