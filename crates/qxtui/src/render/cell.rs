//! One terminal cell, 12 bytes (the C# cell is 24): the diff, the copy to the front buffer and
//! every fill are bound by memory, so half of it is half the work.

use super::{cluster, width};
use crate::Color;

/// What a cell shows besides its character and colours.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
#[repr(transparent)]
pub struct Style(u16);

impl Style {
    pub const NONE: Style = Style(0);
    pub const BOLD: Style = Style(1);
    /// A line through the cell (SGR 9), its blanks too.
    pub const STRIKE: Style = Style(1 << 1);
    pub const ITALIC: Style = Style(1 << 2);
    /// A straight underline (SGR 4).
    pub const UNDERLINE: Style = Style(1 << 3);
    /// Two lines (SGR 4:2); set with `UNDERLINE`.
    pub const DOUBLE_UNDERLINE: Style = Style(1 << 4);
    /// A wavy line (SGR 4:3); set with `UNDERLINE`.
    pub const CURLY_UNDERLINE: Style = Style(1 << 5);
    /// Dim (SGR 2).
    pub const FAINT: Style = Style(1 << 6);
    pub const BLINK: Style = Style(1 << 7);

    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Bits that are no style are dropped.
    pub const fn from_bits(bits: u16) -> Self {
        Self(bits & 0xFF)
    }

    pub const fn has(self, other: Style) -> bool {
        self.0 & other.0 != 0
    }

    pub const fn with(self, other: Style) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn without(self, other: Style) -> Self {
        Self(self.0 & !other.0)
    }
}

impl std::ops::BitOr for Style {
    type Output = Style;
    fn bitor(self, o: Style) -> Style {
        self.with(o)
    }
}

/// One cell. Two cells are equal exactly when their 12 bytes are: there is no padding.
///
/// An underline of its own colour is too rare to have room in every cell: its buffer keeps the
/// colour ([`CellBuffer::set_underline`]), and the cell only says that there is one.
/// [`CellBuffer::blit_from`] and [`CellBuffer::move_rows`] take it along, and a cell read with
/// [`CellBuffer::get`] comes without it. One copied out of [`CellBuffer::get_mut`] or the slices
/// of all cells still says so: where it is written, a colour kept there before shows until
/// `set_underline` gives the place its own, or none.
///
/// [`CellBuffer::set_underline`]: super::CellBuffer::set_underline
/// [`CellBuffer::blit_from`]: super::CellBuffer::blit_from
/// [`CellBuffer::move_rows`]: super::CellBuffer::move_rows
/// [`CellBuffer::get`]: super::CellBuffer::get
/// [`CellBuffer::get_mut`]: super::CellBuffer::get_mut
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Cell {
    pub fg: Color,
    pub bg: Color,
    // bits 0..21 the character, or an image cell's place, or (with both flags below) the number
    // of a cluster and whether it is wide; then the flags, then Style, then LINED
    glyph: u32,
}

const CHAR: u32 = 0x1F_FFFF;
const PLACE: u32 = 1 << 21;
const PAD: u32 = 1 << 22;
/// Both: the cell shows a character of several code points.
const CLUSTER: u32 = PLACE | PAD;
const CLUSTER_WIDE: u32 = 1 << 13;
const STYLE_SHIFT: u32 = 23;
const LINED: u32 = 1 << 31;
const PLACE_COL_BITS: u32 = 10;

impl Cell {
    /// A blank in the terminal's own colours.
    pub const EMPTY: Cell = Cell::new(' ', Color::DEFAULT, Color::DEFAULT);

    pub const fn new(ch: char, fg: Color, bg: Color) -> Self {
        Self { fg, bg, glyph: ch as u32 }
    }

    pub const fn styled(mut self, style: Style) -> Self {
        self.set_style(style);
        self
    }

    /// The right half of a wide character: it shows nothing of its own, the character before
    /// it covers it.
    pub const fn pad(fg: Color, bg: Color) -> Self {
        Self { fg, bg, glyph: PAD }
    }

    /// Makes this cell the right half of `wide`; colours and style stay.
    ///
    /// A pad remembers the low UTF-16 half of a character past U+FFFF, so the pads of two
    /// such characters differ.
    pub const fn set_pad(&mut self, wide: char) {
        let cp = wide as u32;
        let low = if cp > 0xFFFF { 0xDC00 | (cp & 0x3FF) } else { 0 };
        self.glyph = self.glyph & !(CHAR | PLACE) | PAD | low;
    }

    /// What [`Cell::set_pad`] remembered: the low UTF-16 half of the wide character, or 0.
    pub const fn pad_low(&self) -> u16 {
        if self.is_pad() { (self.glyph & CHAR) as u16 } else { 0 }
    }

    /// One cell of a kitty image: its row and column in the image (each below 1024), with
    /// the image's id as an RGB foreground.
    pub const fn image(row: u32, col: u32, id: Color, bg: Color) -> Self {
        debug_assert!(row < 1 << PLACE_COL_BITS && col < 1 << PLACE_COL_BITS);
        Self { fg: id, bg, glyph: PLACE | (row << PLACE_COL_BITS | col) & CHAR }
    }

    /// The character; a blank for an image cell or a wide character's right half. Of a cell
    /// with a [`Cell::cluster`], its first.
    pub fn ch(&self) -> char {
        if self.glyph & CLUSTER == 0 {
            char::from_u32(self.glyph & CHAR).unwrap_or(' ')
        } else {
            self.first_of_cluster()
        }
    }

    /// [`Cell::ch`] where a cluster counts as no character, like a right half. It calls
    /// nothing, so the loops that ask it of one cell at a time set up no call for the rare one.
    #[inline]
    pub(super) const fn single_char(&self) -> char {
        if self.glyph & CLUSTER != 0 {
            return ' ';
        }
        match char::from_u32(self.glyph & CHAR) {
            Some(c) => c,
            None => ' ',
        }
    }

    /// [`Cell::ch`] of what is no single character, out of the loops that read every cell.
    #[inline(never)]
    fn first_of_cluster(&self) -> char {
        self.cluster().and_then(|text| text.chars().next()).unwrap_or(' ')
    }

    /// The text of a cell that shows a character of several code points: a letter with its
    /// marks, a joined emoji, a flag.
    pub fn cluster(&self) -> Option<&'static str> {
        (self.glyph & CLUSTER == CLUSTER).then(|| cluster::text((self.glyph & 0x1FFF) as u16))
    }

    /// Adds what the cell shows to `line`, whole; of a wide character's right half, nothing.
    pub(crate) fn write_to(&self, line: &mut String) {
        match self.cluster() {
            Some(text) => line.push_str(text),
            None if self.is_pad() => {}
            None => line.push(self.ch()),
        }
    }

    /// Tells what the cell shows from everything else one can show, whatever its colours and
    /// style. Of a picture, nothing.
    pub(super) const fn shown(&self) -> Option<u32> {
        if self.glyph & CLUSTER == PLACE { None } else { Some(self.glyph & (CHAR | CLUSTER)) }
    }

    /// The columns what the cell shows takes: 2 for a wide character (its pad follows).
    pub fn width(&self) -> i32 {
        match self.glyph & CLUSTER {
            0 => width::of(char::from_u32(self.glyph & CHAR).unwrap_or(' ')),
            CLUSTER => 1 + i32::from(self.glyph & CLUSTER_WIDE != 0),
            _ => 1,
        }
    }

    /// The character of a cell that shows one wide one and nothing else.
    #[inline]
    pub(super) fn wide_char(&self) -> Option<char> {
        let c = char::from_u32(self.glyph & CHAR)?;
        (self.glyph & CLUSTER == 0 && width::of(c) == 2).then_some(c)
    }

    /// Shows `text`, the character of several code points that takes `columns`. False where the
    /// table of them has no room for it: the cell is as it was.
    pub(super) fn set_cluster(&mut self, text: &str, columns: i32) -> bool {
        let Some(number) = cluster::number(text) else { return false };
        let wide = if columns == 2 { CLUSTER_WIDE } else { 0 };
        self.glyph = self.glyph & !CHAR | CLUSTER | wide | u32::from(number);
        true
    }

    /// Shows `ch` here, in place of whatever the cell was (an image's cell, half a wide
    /// character); colours and style stay.
    pub const fn set_ch(&mut self, ch: char) {
        self.glyph = self.glyph & !(CHAR | PLACE | PAD) | ch as u32;
    }

    /// Whether the buffer keeps a colour for this cell's underline.
    pub(super) const fn is_lined(&self) -> bool {
        self.glyph & LINED != 0
    }

    pub(super) const fn set_lined(&mut self, lined: bool) {
        self.glyph = self.glyph & !LINED | (lined as u32) << 31;
    }

    pub const fn style(&self) -> Style {
        Style::from_bits((self.glyph >> STYLE_SHIFT) as u16)
    }

    pub const fn set_style(&mut self, style: Style) {
        let kept = LINED | ((1 << STYLE_SHIFT) - 1);
        self.glyph = self.glyph & kept | (style.bits() as u32) << STYLE_SHIFT;
    }

    pub const fn is_pad(&self) -> bool {
        self.glyph & CLUSTER == PAD
    }

    /// The row and column of the image this cell shows, if it shows one.
    pub const fn place(&self) -> Option<(u32, u32)> {
        if self.glyph & CLUSTER != PLACE {
            return None;
        }
        let at = self.glyph & CHAR;
        Some((at >> PLACE_COL_BITS, at & ((1 << PLACE_COL_BITS) - 1)))
    }

    /// A character below U+1100, not an image's cell or half of a wide one: what nearly
    /// every cell is, told by one comparison.
    pub(super) const fn is_simple(&self) -> bool {
        self.glyph & Self::SIMPLE_MASK < Self::SIMPLE_LIMIT
    }

    /// [`Cell::is_simple`]'s two halves, for comparisons of several cells at once: the bits of
    /// the last word it looks at, and where they stop being simple.
    pub(super) const SIMPLE_MASK: u32 = CHAR | PLACE | PAD;
    pub(super) const SIMPLE_LIMIT: u32 = 0x1100;

    /// The character as a number, for a glance at it; no character's for an image cell or a
    /// wide character's right half.
    pub(super) const fn code(&self) -> u32 {
        self.glyph & (CHAR | PLACE | PAD)
    }

    /// Whether the character may lie past U+FFFF (an emoji, mostly); an image's cell may
    /// answer yes too.
    pub(super) const fn may_be_past_bmp(&self) -> bool {
        self.glyph & Self::PAST_BMP != 0
    }

    /// The bits of the last word that [`Cell::may_be_past_bmp`] looks at.
    pub(super) const PAST_BMP: u32 = CHAR & !0xFFFF;

    /// The cell as a terminal reads it from shared memory, but for what it says of its
    /// neighbours.
    pub(super) const fn numbers(&self) -> [u32; 3] {
        [self.fg.raw() as u32, self.bg.raw() as u32, self.glyph]
    }

    /// [`Cell::numbers`] of a cell with a cluster that lies at `place` of the store of texts.
    pub(super) const fn stored(&self, place: u32) -> [u32; 3] {
        let [fg, bg, glyph] = self.numbers();
        [fg, bg, glyph & !CHAR | place]
    }

    /// `==` without a branch per field, for the loops that compare whole screens.
    pub(super) const fn equals(&self, o: &Cell) -> bool {
        (self.fg.raw() ^ o.fg.raw() | self.bg.raw() ^ o.bg.raw()) == 0 && self.glyph == o.glyph
    }

    /// Printable ASCII in exactly this style: no image, no half of a wide character.
    pub(super) const fn is_printable_in(&self, style: Style) -> bool {
        let look = (style.bits() as u32) << STYLE_SHIFT;
        (self.glyph ^ look).wrapping_sub(' ' as u32) < 0x7F - ' ' as u32
    }

    /// The character of a cell that [`Cell::is_printable_in`] said yes to.
    pub(super) const fn ascii(&self) -> u8 {
        self.glyph as u8
    }

    /// Whether the character is one of those lines and frames are drawn with.
    pub(crate) const fn is_box_drawing(&self) -> bool {
        self.code().wrapping_sub(0x2500) < 0x80
    }

    /// A plain blank: no image, no half of a wide character (its style may still draw a line).
    pub const fn is_blank(&self) -> bool {
        self.glyph & (CHAR | PLACE | PAD) == ' ' as u32
    }
}

impl Default for Cell {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl std::fmt::Debug for Cell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.place() {
            Some((row, col)) => write!(f, "[image {row},{col}")?,
            None if self.is_pad() => f.write_str("[pad")?,
            None => match self.cluster() {
                Some(text) => write!(f, "[{text:?}")?,
                None => write!(f, "[{:?}", self.ch())?,
            },
        }
        write!(f, " {:?} on {:?} {:?}]", self.fg, self.bg, self.style())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_twelve_bytes_and_every_part_counts_in_equality() {
        assert_eq!(size_of::<Cell>(), 12);
        let a = Cell::new('x', Color::palette(3), Color::DEFAULT);
        let changes: [fn(&mut Cell); 6] = [
            |c| c.set_ch('y'),
            |c| c.fg = Color::palette(4),
            |c| c.bg = Color::palette(0),
            |c| c.set_lined(true),
            |c| c.set_style(Style::BLINK),
            |c| *c = Cell::image(0, 0, c.fg, c.bg),
        ];
        for change in changes {
            let mut b = a;
            change(&mut b);
            assert_ne!(a, b);
        }
    }

    #[test]
    fn the_parts_of_a_cell_do_not_touch_each_other() {
        let all = Style::from_bits(0xFF);
        let mut c = Cell::new('\u{10FFFF}', Color::rgb(1, 2, 3), Color::DEFAULT).styled(all);
        assert_eq!((c.ch(), c.style()), ('\u{10FFFF}', all));
        c.set_style(Style::STRIKE);
        assert_eq!((c.ch(), c.style()), ('\u{10FFFF}', Style::STRIKE));
        c.set_ch('a');
        assert_eq!((c.ch(), c.style(), c.fg), ('a', Style::STRIKE, Color::rgb(1, 2, 3)));

        let mut image = Cell::image(296, 295, Color::rgb(0, 0, 9), Color::DEFAULT);
        assert_eq!((image.place(), image.ch(), image.is_blank()), (Some((296, 295)), ' ', false));
        image.set_ch(' ');
        assert_eq!((image.place(), image.is_blank()), (None, true));

        c.set_lined(true);
        c.set_style(all);
        c.set_ch('b');
        assert_eq!((c.ch(), c.style(), c.is_lined()), ('b', all, true));
        c.set_lined(false);
        assert_eq!((c.ch(), c.style(), c.is_lined()), ('b', all, false));

        let mut pad = Cell::pad(Color::DEFAULT, Color::DEFAULT);
        assert!(pad.is_pad() && !pad.is_blank());
        pad.set_ch(' ');
        assert!(!pad.is_pad() && pad.is_blank());
    }
}
