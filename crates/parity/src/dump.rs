use std::fmt::Write;

use qxtui::render::{CellBuffer, width};

/// The buffer as the C# holds it: UTF-16 units, a narrow character's low half beside it, a
/// wide one's in its pad.
pub fn dump(b: &CellBuffer) -> String {
    let mut s = format!("{}x{} clipped {} rows ", b.width(), b.height(), u8::from(b.is_clipped()));
    s.extend(b.row_dirty().iter().map(|&row| if row { '1' } else { '0' }));
    for (i, c) in b.cells().iter().enumerate() {
        let (x, y) = (i as i32 % b.width(), i as i32 / b.width());
        if x == 0 {
            s.push('\n');
        }
        let mut units = [0; 2];
        let (ch, low) = if c.is_pad() {
            (c.pad_low(), 0)
        } else {
            let units = c.ch().encode_utf16(&mut units);
            let narrow = units.len() == 2 && width::of(c.ch()) == 1;
            (units[0], if narrow { units[1] } else { 0 })
        };
        let place = c.place().map_or(0, |(row, col)| (row + 1) << 12 | (col + 1));
        _ = write!(
            s,
            "[{ch:x} {low:x} {} {place} {} {} {} {}]",
            u8::from(c.is_pad()),
            c.fg.raw(),
            c.bg.raw(),
            b.underline(x, y).raw(),
            c.style().bits()
        );
    }
    s
}
