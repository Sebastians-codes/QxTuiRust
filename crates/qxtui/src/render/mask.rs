//! Masks: small pictures of one colour that stand for some cells' characters where the terminal
//! can paint them one pixel to a pixel (docs/PICTURE-PROTOCOL.md, A.11).

use super::{CellBuffer, Kind, Shape, width};
use crate::Rect;

/// Most masks of a screen that are sent.
pub const MOST_MASKS: usize = 1024;
/// The longest side of one, in pixels.
pub const LONGEST_SIDE: u16 = 256;

/// One mask, drawn for one size of cell.
#[derive(Debug, PartialEq, Eq)]
pub struct Mask {
    /// How much of each pixel is covered, row after row: `width` x `height` bytes.
    pub bytes: &'static [u8],
    pub width: u16,
    pub height: u16,
    /// The width and height of the cell it was drawn for, in the display's pixels.
    pub made_for: (u16, u16),
    /// What the cells say without it, a line for each of their rows; what a line lacks is
    /// blank.
    pub says: &'static str,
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
    /// The cells that say what it shows, none of them cut away.
    pub cells: Rect,
    /// The cells are painted as any others and it is not sent.
    pub plain: bool,
}

impl Shape {
    /// `mask` in `cells`, its first pixel `x`, `y` from their first corner: its colour is
    /// still to be given.
    #[must_use]
    pub fn mask(cells: Rect, mask: &'static Mask, x: i16, y: i16) -> Self {
        let mask = Masked { mask: Some(mask), x, y, cells, plain: false };
        Self { kind: Kind::Mask, area: cells, mask, ..Self::default() }
    }
}

/// Works out which masks of `list` may be sent: those whose cells still say what they did, with
/// nothing laid over them: a mask lies over all shapes and grounds, so it would hide what has
/// come since. And only those made for the size of cell the terminal `paints` them at.
pub(crate) fn settle(list: &mut [Shape], cells: &CellBuffer, paints: Option<(u16, u16)>) {
    let mut room = MOST_MASKS;
    for at in 0..list.len() {
        if list[at].kind != Kind::Mask {
            continue;
        }
        let shape = &list[at];
        let over = list[at + 1..].iter().any(|later| {
            later.kind != Kind::Mask
                && (later.covers() || later.blocks.is_some())
                && !later.area.intersect(shape.area).is_empty()
        });
        let fits = shape.mask.mask.is_some_and(|mask| Some(mask.made_for) == paints);
        let sent = room > 0 && fits && !over && says(cells, shape);
        room -= usize::from(sent);
        list[at].mask.plain = !sent;
    }
}

/// Whether the cells of `shape` that are left say what its mask stands for.
fn says(cells: &CellBuffer, shape: &Shape) -> bool {
    let Some(mask) = shape.mask.mask.filter(|mask| mask.is_drawable()) else { return false };
    let (whole, left) = (shape.mask.cells, shape.area.intersect(shape.mask.cells));
    let mut lines = mask.says.lines().skip((left.y - whole.y).max(0) as usize);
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
            // of a wide character cut in two the cells have neither half
            let c = if x < left.x && x + columns > left.x { ' ' } else { c };
            for at in x.max(left.x)..(x + columns).min(left.right()) {
                let Some(cell) = cells.get(at, y) else { return false };
                let same = match () {
                    () if at == x => cell.ch() == c && !cell.is_pad(),
                    () => cell.is_pad() || cell.ch() == ' ' && c == ' ',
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;
    use crate::render::{Cut, TextStyle};

    static SIGN: Mask =
        Mask { bytes: &[9; 6], width: 3, height: 2, made_for: (8, 16), says: "界x\n y" };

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
        let mask = Shape::mask(at, &SIGN, -2, 1);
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
        // cut to its second row
        let cut = mask.clipped(Rect::new(0, 2, 8, 2)).unwrap();
        assert_eq!(sent(&mut [cut], &screen(&["", " y"])), [true]);
    }

    #[test]
    fn a_mask_is_not_sent_where_it_would_hide_what_lies_over_it_or_is_made_for_another_cell() {
        let cells = screen(&["界x", " y"]);
        let mask = Shape::mask(Rect::new(1, 1, 3, 2), &SIGN, 0, 0);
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
        static SHORT: Mask = Mask { bytes: &[9; 5], ..SIGN_LIKE };
        static SIGN_LIKE: Mask =
            Mask { bytes: &[9; 6], width: 3, height: 2, made_for: (8, 16), says: "界x\n y" };
        assert_eq!(sent(&mut [Shape::mask(mask.area, &SHORT, 0, 0)], &cells), [false]);
    }

    #[test]
    fn a_masks_record_says_where_its_pixels_lie_also_where_it_is_cut() {
        let mut mask = Shape::mask(Rect::new(-1, -1, 3, 2), &SIGN, -2, 5);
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
}
