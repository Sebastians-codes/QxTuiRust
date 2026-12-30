//! Masks: small pictures of one colour that stand for some cells' characters where the terminal
//! can paint them one pixel to a pixel (docs/PICTURE-PROTOCOL.md, A.11).

use super::{Cell, CellBuffer, Kind, Shape, width};
use crate::{Rect, Size};

/// Most masks of a screen that are sent.
pub const MOST_MASKS: usize = 1024;
/// The longest side of one, in pixels.
pub const LONGEST_SIDE: u16 = 256;

/// One mask, in the display's pixels.
#[derive(Debug)]
pub struct Mask {
    /// How much of each pixel is covered, row after row: `width` x `height` bytes.
    pub bytes: &'static [u8],
    pub width: u16,
    pub height: u16,
}

/// By where the bytes lie: they may be many, and shapes are compared several times a frame.
impl PartialEq for Mask {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.bytes, other.bytes)
            && (self.width, self.height) == (other.width, other.height)
    }
}

impl Eq for Mask {}

/// What the cells of a mask say without it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    /// This, a line for each of their rows; what a line lacks is blank.
    Lines(&'static str),
    /// One of these, wherever in their one row and whatever blanks are in it. Of such a mask no
    /// part alone is sent.
    Any(&'static [&'static str]),
    /// Whatever the widget has written there by the end of its paint, which the library puts
    /// into the number; nothing where that is blank. Of such a mask no part alone is sent either.
    Written(u32),
}

impl Says {
    /// Whether the mask is sent only where none of its cells is cut away.
    pub(super) const fn is_whole(self) -> bool {
        matches!(self, Self::Any(_) | Self::Written(_))
    }
}

impl Default for Says {
    fn default() -> Self {
        Self::Lines("")
    }
}

impl Mask {
    /// Whether the terminal takes it.
    pub(crate) fn is_drawable(&self) -> bool {
        let sides = 1..=LONGEST_SIDE;
        sides.contains(&self.width)
            && sides.contains(&self.height)
            && self.bytes.len() == usize::from(self.width) * usize::from(self.height)
    }
}

/// What a shape of [`Kind::Mask`] has that others don't. Its colour is `fill`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Masked {
    pub mask: Option<&'static Mask>,
    /// Where its first pixel lies from the first corner of the shape's area.
    pub x: i16,
    pub y: i16,
    /// The width and height of the cells it is laid out for, in the display's pixels: at any
    /// other size it is not painted.
    pub made_for: (u16, u16),
    /// The cells that say what it shows, none of them cut away. The shape's area is what is
    /// left of them, or reaches further, into cells that have to be blank.
    pub cells: Rect,
    pub says: Says,
    /// The cells are painted as any others and it is not sent.
    pub plain: bool,
}

impl Shape {
    /// `mask` in `cells`, which say `says` without it, its first pixel `x`, `y` from their
    /// first corner where a cell is as large as `made_for`, mostly
    /// [`View::mask_cell`](crate::core::View::mask_cell): its colour is still to be given.
    #[must_use]
    pub fn mask(
        cells: Rect,
        says: Says,
        mask: &'static Mask,
        [x, y]: [i16; 2],
        made_for: Size,
    ) -> Self {
        let [w, h] = [made_for.w, made_for.h].map(|side| u16::try_from(side).unwrap_or(0));
        let made_for = (w, h);
        let mask = Masked { mask: Some(mask), x, y, made_for, cells, says, plain: false };
        Self { kind: Kind::Mask, area: cells, mask, ..Self::default() }
    }
}

/// Has the masks of a widget that has just painted `cells` remember what it wrote in theirs.
pub(crate) fn note(list: &mut [Shape], cells: &CellBuffer) {
    for shape in list.iter_mut().filter(|shape| shape.kind == Kind::Mask) {
        if let Says::Written(_) = shape.mask.says {
            shape.mask.says = Says::Written(written(cells, shape.mask.cells));
        }
    }
}

/// Works out which masks of `list` may be sent: those whose cells still say what they did, with
/// nothing laid over them: a mask lies over all shapes and grounds, so it would hide what has
/// come since. And only those made for the size of cell the terminal `paints` them at. What was
/// laid right before one to be [`Shape::spare`] shows where it is not.
pub(crate) fn settle(list: &mut [Shape], cells: &CellBuffer, paints: Option<(u16, u16)>) {
    let mut room = MOST_MASKS;
    for at in 0..list.len() {
        if list[at].kind != Kind::Mask {
            continue;
        }
        let shape = &list[at];
        let over = || {
            list[at + 1..].iter().any(|later| {
                later.kind != Kind::Mask
                    && (later.covers() || later.blocks.is_some())
                    && !later.area.intersect(shape.area).is_empty()
            })
        };
        let fits = Some(shape.mask.made_for) == paints;
        let sent = room > 0 && fits && says(cells, shape) && !over();
        room -= usize::from(sent);
        list[at].mask.plain = !sent;
        rest_spare(&mut list[..at], sent);
    }
}

/// Whether the shapes at the end of `list` that are there in case the mask after them is not
/// sent have to rest.
pub(super) fn rest_spare(list: &mut [Shape], rests: bool) {
    let spare = list.iter_mut().rev().take_while(|shape| shape.spare);
    spare.for_each(|shape| shape.rests = rests);
}

/// Whether the cells of `shape` that are left say what its mask stands for.
fn says(cells: &CellBuffer, shape: &Shape) -> bool {
    if !shape.mask.mask.is_some_and(Mask::is_drawable) {
        return false;
    }
    match shape.mask.says {
        Says::Lines(lines) => says_lines(cells, shape, lines),
        Says::Any(texts) => says_one(cells, shape, texts),
        Says::Written(what) => {
            let own = shape.mask.cells;
            let blank = |x, y| cells.get(x, y).is_some_and(|c| c.shown() == Cell::EMPTY.shown());
            let mut rows = shape.area.y..shape.area.bottom();
            what != 0
                && shape.area.intersect(own) == own
                && written(cells, own) == what
                && rows.all(|y| {
                    let mut columns = shape.area.x..shape.area.right();
                    columns.all(|x| own.contains(x, y) || blank(x, y))
                })
        }
    }
}

/// A number for what the cells of `area` show; 0 for nothing, or what is not all in them.
fn written(cells: &CellBuffer, area: Rect) -> u32 {
    let blank = Cell::EMPTY.shown();
    let (mut number, mut bare) = (0x811C_9DC5_u32, true);
    for y in area.y..area.bottom() {
        // half of a wide character is in the cell beside them
        let halved = |x| cells.get(x, y).is_some_and(|cell| cell.is_pad());
        if halved(area.x) || halved(area.right()) {
            return 0;
        }
        for x in area.x..area.right() {
            let Some(shown) = cells.get(x, y).and_then(|cell| cell.shown()) else { return 0 };
            bare &= Some(shown) == blank;
            number = (number ^ shown).wrapping_mul(0x0100_0193).rotate_left(5);
        }
    }
    if bare { 0 } else { number.max(1) }
}

fn says_lines(cells: &CellBuffer, shape: &Shape, lines: &str) -> bool {
    let (whole, left) = (shape.mask.cells, shape.area.intersect(shape.mask.cells));
    let mut lines = lines.lines().skip((left.y - whole.y).max(0) as usize);
    (left.y..left.bottom()).all(|y| {
        let mut rest = lines.next().unwrap_or_default();
        let mut x = whole.x;
        while x < left.right() {
            let (length, columns) = match rest {
                "" => (0, 1),
                _ => width::unit(rest),
            };
            let (unit, after) = rest.split_at(length);
            rest = after;
            // what takes no cell is not in the cells
            if columns == 0 {
                continue;
            }
            let c = unit.chars().next().unwrap_or(' ');
            // of a wide character cut in two the cells may have neither half
            let halved = x < left.x && x + columns > left.x || x + columns > left.right();
            for at in x.max(left.x)..(x + columns).min(left.right()) {
                let Some(cell) = cells.get(at, y) else { return false };
                let blank = cell.ch() == ' ' && !cell.is_pad();
                let same = match () {
                    () if halved && blank => true,
                    () if at == x => cell.ch() == c && !cell.is_pad(),
                    () => cell.is_pad() || blank && c == ' ',
                };
                if !same || cell.place().is_some() {
                    return false;
                }
            }
            x += columns;
        }
        true
    })
}

fn says_one(cells: &CellBuffer, shape: &Shape, texts: &[&str]) -> bool {
    let (area, saying) = (shape.area, shape.mask.cells);
    let whole = area.intersect(saying) == saying && area.h == 1;
    let own = || (area.x..area.right()).map(|x| cells.get(x, area.y));
    // half of a wide character, a picture or something joined to a character is none of them
    let plain = own().all(|cell| {
        cell.is_some_and(|c| !c.is_pad() && c.place().is_none() && c.cluster().is_none())
    });
    let written = |c: &char| *c != ' ';
    let said = || own().flatten().map(|cell| cell.ch()).filter(written);
    whole && plain && texts.iter().any(|text| text.chars().filter(written).eq(said()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;
    use crate::render::{Cut, TextStyle};

    static SIGN: Mask = Mask { bytes: &[9; 6], width: 3, height: 2 };
    const CELL: Size = Size::new(8, 16);
    const LINES: Says = Says::Lines("界x\n y");

    fn screen(lines: &[&str]) -> CellBuffer {
        let mut cells = CellBuffer::new(8, 4);
        for (y, line) in lines.iter().enumerate() {
            cells.write_text(1, 1 + y as i32, line, TextStyle::default());
        }
        cells
    }

    fn sent(list: &mut [Shape], cells: &CellBuffer) -> Vec<bool> {
        settle(list, cells, Some((8, 16)));
        list.iter().filter(|s| s.kind == Kind::Mask).map(|s| !s.mask.plain).collect()
    }

    #[test]
    fn a_mask_is_sent_while_its_cells_say_what_it_stands_for() {
        let at = Rect::new(1, 1, 3, 2);
        let mask = Shape::mask(at, LINES, &SIGN, [-2, 1], CELL);
        assert_eq!(sent(&mut [mask], &screen(&["界x", " y"])), [true]);
        // another character, half a wide one written over, and something on a blank of its line
        for wrong in [["界z", " y"], [" 界", " y"], ["界x", "ay"], ["界x", " y!"]] {
            assert_eq!(sent(&mut [mask], &screen(&wrong)), [false], "{wrong:?}");
        }
        // cut to its second column: of the wide character there is a half, which is blank
        let cut = mask.clipped(Rect::new(2, 1, 6, 3)).unwrap();
        assert_eq!(sent(&mut [cut], &screen(&["  x", " y"])), [true]);
        assert_eq!(sent(&mut [cut], &screen(&["界x", " y"])), [true]);
        assert_eq!(sent(&mut [cut], &screen(&["  ", " y"])), [false]);
        // cut within the wide character at its end: the first half, or the blank that a line
        // cut there has
        let cut = mask.clipped(Rect::new(0, 1, 2, 3)).unwrap();
        for (line, says) in [("界", true), ("  ", true), ("漢", false), ("x", false)] {
            assert_eq!(sent(&mut [cut], &screen(&[line, " y"])), [says], "{line:?}");
        }
        // cut to its second row
        let cut = mask.clipped(Rect::new(0, 2, 8, 2)).unwrap();
        assert_eq!(sent(&mut [cut], &screen(&["", " y"])), [true]);
    }

    #[test]
    fn a_mask_is_not_sent_where_it_would_hide_what_lies_over_it_or_is_made_for_another_cell() {
        let cells = screen(&["界x", " y"]);
        let mask = Shape::mask(Rect::new(1, 1, 3, 2), LINES, &SIGN, [0, 0], CELL);
        let ground = |area| Shape { kind: Kind::Ground, area, ..Shape::default() };
        let over = ground(Rect::new(3, 2, 2, 2));
        let beside = ground(Rect::new(4, 1, 2, 2));
        assert_eq!(sent(&mut [mask, over], &cells), [false]);
        assert_eq!(sent(&mut [over, mask, beside], &cells), [true]);
        for paints in [None, Some((8, 17)), Some((9, 16))] {
            let mut list = [mask];
            settle(&mut list, &cells, paints);
            assert!(list[0].mask.plain, "{paints:?}");
            assert_eq!(list[0].words(), [0; 10]);
        }
        static SHORT: Mask = Mask { bytes: &[9; 5], width: 3, height: 2 };
        let short = Shape::mask(mask.area, LINES, &SHORT, [0, 0], CELL);
        assert_eq!(sent(&mut [short], &cells), [false]);
    }

    #[test]
    fn a_masks_record_says_where_its_pixels_lie_also_where_it_is_cut() {
        let mut mask = Shape::mask(Rect::new(-1, -1, 3, 2), LINES, &SIGN, [-2, 5], CELL);
        (mask.fill, mask.fill_alpha, mask.key) = (Color::rgb(1, 2, 3), 200, 7);
        let words = mask.clipped(Rect::new(0, 0, 8, 4)).unwrap().words();
        let pair = |a: i16, b: i16| u32::from(a as u16) | u32::from(b as u16) << 16;
        let colour = Color::rgb(1, 2, 3).raw() as u32;
        let want = [
            0,
            pair(2, 1),
            9,
            pair(-10, -11),
            pair(3, 2),
            0,
            colour,
            pair(8, 16),
            200 << 16,
            7 << 16,
        ];
        assert_eq!(words, want);
        assert_eq!(
            mask.clipped(Rect::new(0, 0, 8, 4)).unwrap().cut,
            Cut { left: true, top: true, ..Cut::default() }
        );
    }
    #[test]
    fn a_mask_of_one_of_several_texts_needs_all_else_in_its_cells_blank() {
        let any = Says::Any(&["[x]", "☑"]);
        let mask = Shape::mask(Rect::new(1, 1, 5, 1), any, &SIGN, [0, 0], CELL);
        for (line, says) in [
            ("[x]", true),
            ("  [x]", true),
            ("  ☑", true),
            ("☑    z", true),
            ("", false),
            ("☑☑", false),
            ("☑   z", false),
            ("[ ]", false),
            ("x", false),
            ("☑   界", false),
        ] {
            assert_eq!(sent(&mut [mask], &screen(&[line])), [says], "{line:?}");
        }
        // the rest of one would stand beside nothing
        let cut = mask.clipped(Rect::new(0, 0, 4, 4)).unwrap();
        assert_eq!(sent(&mut [cut], &screen(&["☑"])), [false]);
    }

    #[test]
    fn what_stands_by_for_a_mask_rests_while_that_is_sent() {
        let any = Says::Any(&["×"]);
        let mask = Shape::mask(Rect::new(1, 1, 3, 1), any, &SIGN, [0, 0], CELL);
        let area = Rect::new(1, 1, 3, 1);
        let stroke = Shape { kind: Kind::Stroke, area, ..Shape::default() };
        let spare = Shape { spare: true, ..stroke };
        let mut list = [spare, stroke, spare, spare, mask, stroke];
        for (line, sends) in [(" ×", true), (" y", false), (" ×", true)] {
            assert_eq!(sent(&mut list, &screen(&[line])), [sends]);
            let rests: Vec<bool> = list.iter().map(|shape| shape.rests).collect();
            assert_eq!(rests, [false, false, sends, sends, false, false]);
            assert_eq!(list[2].words() == [0; 10], sends);
        }
    }
}
