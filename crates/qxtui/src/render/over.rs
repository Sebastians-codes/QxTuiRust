//! Pictures over the cells: they lie at any pixel over everything the screen shows, and take
//! nothing from what the cells below say (docs/PICTURE-PROTOCOL.md, A.12).

use super::{Kind, Shape};
use crate::Rect;

/// What a shape of [`Kind::Over`] has that others don't. Its area is the cells it may be seen in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Over {
    /// The picture's number in the terminal, which has to have it.
    pub picture: u32,
    /// Where its first corner lies from the first corner of the area, in the display's pixels.
    pub x: i16,
    pub y: i16,
    /// How large it is shown, in the same pixels.
    pub width: u16,
    pub height: u16,
    /// The width and height of the cells these pixels were counted with.
    pub made_for: (u16, u16),
}

impl Shape {
    /// A picture as `over` says, to be seen in `cells`.
    #[must_use]
    pub(crate) fn over(cells: Rect, over: Over) -> Self {
        Self { kind: Kind::Over, area: cells, over, ..Self::default() }
    }

    /// The parts of it that something laid over `area` leaves to be seen: it is painted last, so
    /// what is to hide it has to be left out of its cells.
    pub(crate) fn around(self, area: Rect) -> impl Iterator<Item = Self> {
        let (all, gone) = (self.area, self.area.intersect(area));
        let parts = match gone.is_empty() {
            true => [all, gone, gone, gone],
            false => [
                Rect::new(all.x, all.y, all.w, gone.y - all.y),
                Rect::new(all.x, gone.y, gone.x - all.x, gone.h),
                Rect::new(gone.right(), gone.y, all.right() - gone.right(), gone.h),
                Rect::new(all.x, gone.bottom(), all.w, all.bottom() - gone.bottom()),
            ],
        };
        parts.into_iter().filter_map(move |part| self.clipped(part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OVER: Over = Over { picture: 7, x: 5, y: -3, width: 90, height: 60, made_for: (10, 20) };

    #[test]
    fn a_picture_over_the_cells_is_a_record_of_its_own() {
        let mut shape = Shape::over(Rect::new(-2, 3, 9, 4), OVER);
        shape.fill_alpha = 128;
        let pair = |a: i32, b: i32| u32::from(a as u16) | u32::from(b as u16) << 16;
        let words = [
            pair(-2, 3),
            pair(9, 4),
            10,
            pair(5, -3),
            pair(90, 60),
            7,
            0,
            pair(10, 20),
            128 << 16,
            0,
        ];
        assert_eq!(shape.words(), words);
    }

    #[test]
    fn cut_at_the_left_and_the_top_it_stays_where_it_is() {
        let cut = Shape::over(Rect::new(-2, 3, 9, 4), OVER).clipped(Rect::new(0, 4, 5, 2));
        let cut = cut.unwrap();
        assert_eq!(cut.area, Rect::new(0, 4, 5, 2));
        assert_eq!((cut.over.x, cut.over.y), (5 - 20, -3 - 20));
        assert_eq!((cut.over.width, cut.over.height), (90, 60));
    }

    #[test]
    fn around_what_hides_it_every_other_cell_shows_it_once() {
        let whole = Shape::over(Rect::new(2, 1, 6, 5), OVER);
        let holes = [
            Rect::new(4, 2, 2, 2),
            Rect::new(0, 0, 4, 3),
            Rect::new(6, 4, 9, 9),
            Rect::new(0, 3, 20, 1),
            Rect::new(0, 0, 20, 20),
            Rect::new(8, 1, 3, 3),
            Rect::new(3, 2, 0, 4),
        ];
        for hole in holes {
            let parts: Vec<Shape> = whole.around(hole).collect();
            for (x, y) in (0..12).flat_map(|x| (0..12).map(move |y| (x, y))) {
                let shown = parts.iter().filter(|part| part.area.contains(x, y)).count();
                let is = whole.area.contains(x, y) && !hole.contains(x, y);
                assert_eq!(shown, usize::from(is), "{hole:?} at {x}, {y}");
            }
            for part in parts {
                let first = |s: &Shape| {
                    let (x, y) = (i32::from(s.over.x), i32::from(s.over.y));
                    (s.area.x * 10 + x, s.area.y * 20 + y)
                };
                assert_eq!(first(&part), first(&whole), "{hole:?}");
            }
        }
    }
}
