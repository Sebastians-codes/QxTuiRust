//! Pictures among the shapes: the part of a picture that some cells show, painted where its
//! record stands in the list instead of with the cells. So what comes after it, a shadow or a
//! box with round corners, lies on the picture (docs/PICTURE-PROTOCOL.md, A.13).

use super::{Cell, CellBuffer, Kind, Shape, Style, image};
use crate::Rect;

/// Most of them that a terminal paints. Cells there is no record for show their part themselves.
const MOST: usize = 256;

/// What a shape of [`Kind::Among`] has that others don't. Its area is the cells it is in place of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Among {
    /// The picture's number, as its cells have it.
    pub picture: u32,
    /// Which of its rows and columns the first cell of the area shows.
    pub row: u16,
    pub column: u16,
    /// It shows at half its strength, as cells below a layer that dims do.
    pub faint: bool,
}

impl Among {
    /// What `cell` shows of a picture.
    fn of(cell: Cell) -> Option<Self> {
        let (row, column) = cell.place()?;
        let faint = cell.style().has(Style::FAINT);
        Some(Self { picture: image::id(&cell), row: row as u16, column: column as u16, faint })
    }

    /// What is as many `columns` and `rows` further in the same picture.
    pub(super) fn further(self, columns: i32, rows: i32) -> Self {
        let on = |at: u16, by: i32| i32::from(at).saturating_add(by).clamp(0, u16::MAX.into());
        Self { row: on(self.row, rows) as u16, column: on(self.column, columns) as u16, ..self }
    }
}

impl Shape {
    fn among(cells: Rect, among: Among) -> Self {
        Self { kind: Kind::Among, area: cells, among, ..Self::default() }
    }

    /// Whether it shows at (x, y), a cell of its area, what `cell` does.
    pub(super) fn shows_for(&self, cell: Cell, x: i32, y: i32) -> bool {
        Among::of(cell) == Some(self.among.further(x - self.area.x, y - self.area.y))
    }
}

/// Adds what the cells in `area` show of pictures to `list`, for something that is to lie over
/// them. A part that the list has there already stays where it is, below what came after it.
pub(crate) fn lay(cells: &CellBuffer, list: &mut Vec<Shape>, area: Rect) {
    let had = list.iter().filter(|shape| shape.kind == Kind::Among).count();
    let first = list.len();
    let there = |list: &[Shape], cell: Cell, x: i32, y: i32| {
        let mut above = list[..first].iter().rev().filter(|shape| shape.area.contains(x, y));
        let last = above.find(|shape| shape.kind == Kind::Among || shape.covers());
        last.is_some_and(|shape| shape.kind == Kind::Among && shape.shows_for(cell, x, y))
    };
    let part = |list: &[Shape], x: i32, y: i32| {
        let cell = cells.get(x, y)?;
        Among::of(cell).filter(|_| had == 0 || !there(list, cell, x, y))
    };
    for y in area.y..area.bottom() {
        let mut x = area.x;
        while x < area.right() {
            let start = x;
            x += 1;
            let Some(shown) = part(list, start, y) else { continue };
            while x < area.right() && part(list, x, y) == Some(shown.further(x - start, 0)) {
                x += 1;
            }
            let run = Rect::new(start, y, x - start, 1);
            let room = had + list.len() - first < MOST;
            let above = list[first..].iter_mut().rev().find(|shape| {
                let at = shape.area;
                (at.x, at.w, at.bottom()) == (run.x, run.w, run.y)
                    && shape.among.further(0, at.h) == shown
            });
            match above {
                Some(above) => above.area.h += 1,
                None if room => list.push(Shape::among(run, shown)),
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    const PICTURE: Color = Color::rgb(0, 1, 2);

    /// Cells with a picture at `at`, that shows its rows from `row` and columns from `column` on.
    fn shown(at: Rect, row: u32, column: u32) -> CellBuffer {
        let mut cells = CellBuffer::new(20, 10);
        for (x, y) in (at.x..at.right()).flat_map(|x| (at.y..at.bottom()).map(move |y| (x, y))) {
            let (row, column) = (row + (y - at.y) as u32, column + (x - at.x) as u32);
            *cells.get_mut(x, y).unwrap() = Cell::image(row, column, PICTURE, Color::DEFAULT);
        }
        cells
    }

    fn says(list: &[Shape]) -> Vec<(Rect, u16, u16)> {
        assert!(list.iter().all(|shape| shape.among.picture == 0x0102));
        list.iter().map(|shape| (shape.area, shape.among.row, shape.among.column)).collect()
    }

    #[test]
    fn a_part_of_a_picture_is_a_record_of_its_own() {
        let among = Among { picture: 7, row: 3, column: 5, faint: true };
        let shape = Shape::among(Rect::new(-2, 3, 9, 4), among);
        let words =
            |look: u32| [3 << 16 | 0xFFFE, 4 << 16 | 9, look, 3 << 16 | 5, 0, 7, 0, 0, 0, 0];
        assert_eq!(shape.words(), words(0x10B));
        let bright = Among { faint: false, ..among };
        assert_eq!(Shape { among: bright, ..shape }.words(), words(0xB));
        // cut, each cell shows what it did
        let cut = shape.clipped(Rect::new(0, 4, 5, 2)).unwrap();
        assert_eq!((cut.area, cut.among), (Rect::new(0, 4, 5, 2), among.further(2, 1)));
    }

    #[test]
    fn a_picture_is_one_part_however_many_rows_it_has() {
        let cells = shown(Rect::new(2, 1, 9, 6), 4, 0);
        let mut list = Vec::new();
        lay(&cells, &mut list, Rect::new(5, 0, 15, 5));
        assert_eq!(says(&list), [(Rect::new(5, 1, 6, 4), 4, 3)]);
    }

    #[test]
    fn a_hole_in_a_picture_and_another_part_of_it_stay_apart() {
        let mut cells = shown(Rect::new(0, 0, 6, 4), 0, 0);
        *cells.get_mut(2, 1).unwrap() = Cell::default();
        *cells.get_mut(5, 3).unwrap() = Cell::image(0, 0, PICTURE, Color::DEFAULT);
        cells.get_mut(0, 3).unwrap().set_style(Style::FAINT);
        let mut list = Vec::new();
        lay(&cells, &mut list, Rect::new(0, 0, 20, 10));
        let want = [
            (Rect::new(0, 0, 6, 1), 0, 0),
            (Rect::new(0, 1, 2, 1), 1, 0),
            (Rect::new(3, 1, 3, 1), 1, 3),
            (Rect::new(0, 2, 6, 1), 2, 0),
            (Rect::new(0, 3, 1, 1), 3, 0),
            (Rect::new(1, 3, 4, 1), 3, 1),
            (Rect::new(5, 3, 1, 1), 0, 0),
        ];
        assert_eq!(says(&list), want);
        let faint: Vec<bool> = list.iter().map(|shape| shape.among.faint).collect();
        assert_eq!(faint, [false, false, false, false, true, false, false]);
    }

    #[test]
    fn what_lies_on_a_part_that_is_there_stays_on_it() {
        let cells = shown(Rect::new(0, 0, 8, 4), 0, 0);
        let mut list = Vec::new();
        lay(&cells, &mut list, Rect::new(0, 0, 4, 2));
        // a shadow covers nothing, and a ground does
        list.push(Shape { kind: Kind::Shadow, area: Rect::new(0, 0, 8, 4), ..Shape::default() });
        let area = Rect::new(0, 0, 1, 1);
        list.push(Shape { kind: Kind::Ground, area, ..Shape::default() });
        let had = list.len();
        lay(&cells, &mut list, Rect::new(0, 0, 6, 3));
        let want = [
            (Rect::new(0, 0, 1, 1), 0, 0),
            (Rect::new(4, 0, 2, 2), 0, 4),
            (Rect::new(0, 2, 6, 1), 2, 0),
        ];
        assert_eq!(says(&list[had..]), want);
    }

    #[test]
    fn no_more_parts_are_laid_than_a_terminal_paints() {
        let mut cells = CellBuffer::new(40, 20);
        for (x, y) in (0..40).flat_map(|x| (0..20).map(move |y| (x, y))) {
            // each cell a picture of its own
            *cells.get_mut(x, y).unwrap() = Cell::image(0, 0, PICTURE, Color::DEFAULT);
        }
        let mut list = Vec::new();
        lay(&cells, &mut list, Rect::new(0, 0, 40, 5));
        assert_eq!(list.len(), 200);
        lay(&cells, &mut list, Rect::new(0, 5, 40, 15));
        assert_eq!(list.len(), MOST);
    }
}
