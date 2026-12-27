//! A canvas of square pixels, two to a cell: a terminal cell is twice as tall as it is wide,
//! so a square pixel is a cell's full width and half its height. Quarter blocks would halve
//! both and keep the 1:2 shape, making movement up and down look twice as fast.

use super::{Cell, CellBuffer};
use crate::{Color, Rect};

/// Pixels painted onto a buffer as `▀`, `▄` and `█`: the two colours of a cell are exact.
pub struct HalfBlockSurface {
    origin_x: i32,
    origin_y: i32,
    pixel_width: i32,
    pixel_height: i32,
    background: Cell,
    /// Per cell, the upper pixel's colour and the lower's; default is off.
    cells: Vec<[Color; 2]>,
}

impl HalfBlockSurface {
    /// A surface with its upper left cell at (`origin_x`, `origin_y`), unlit pixels showing
    /// `background`. A negative size is none.
    pub fn new(
        origin_x: i32,
        origin_y: i32,
        pixel_width: i32,
        pixel_height: i32,
        background: Cell,
    ) -> Self {
        let mut surface = Self {
            origin_x,
            origin_y,
            pixel_width: pixel_width.max(0),
            pixel_height: pixel_height.max(0),
            background,
            cells: Vec::new(),
        };
        let cells = surface.cell_width() as usize * surface.cell_height() as usize;
        surface.cells = vec![[Color::DEFAULT; 2]; cells];
        surface
    }

    pub fn pixel_width(&self) -> i32 {
        self.pixel_width
    }

    pub fn pixel_height(&self) -> i32 {
        self.pixel_height
    }

    pub fn cell_width(&self) -> i32 {
        self.pixel_width
    }

    pub fn cell_height(&self) -> i32 {
        self.pixel_height / 2 + self.pixel_height % 2
    }

    /// Turns every pixel off.
    pub fn clear(&mut self) {
        self.cells.fill([Color::DEFAULT; 2]);
    }

    /// Lights a pixel, or turns it off with the default colour; one outside is ignored.
    pub fn set_pixel(&mut self, x: i32, y: i32, color: Color) {
        if (0..self.pixel_width).contains(&x) && (0..self.pixel_height).contains(&y) {
            let cell = (y / 2) as usize * self.cell_width() as usize + x as usize;
            self.cells[cell][(y % 2) as usize] = color;
        }
    }

    pub fn draw(&self, buf: &mut CellBuffer) {
        let (w, h) = (self.cell_width(), self.cell_height());
        buf.fill_rect(Rect::new(self.origin_x, self.origin_y, w, h), self.background);
        if w == 0 {
            return;
        }
        for (cy, row) in (0..h).zip(self.cells.chunks(w as usize)) {
            for (cx, &[top, bottom]) in (0..w).zip(row) {
                let (glyph, fg, bg) = match (top.is_default(), bottom.is_default()) {
                    (true, true) => continue,
                    // a full block in the foreground (terminals with a see-through window make
                    // cell backgrounds translucent, never text), on the same colour behind, so
                    // one that draws the block a pixel short shows no seam
                    (false, false) if top == bottom => ('█', top, top),
                    (false, false) => ('▀', top, bottom),
                    (false, true) => ('▀', top, self.background.bg),
                    (true, false) => ('▄', bottom, self.background.bg),
                };
                let (x, y) = (self.origin_x.saturating_add(cx), self.origin_y.saturating_add(cy));
                if let Some(cell) = buf.get_mut(x, y) {
                    *cell = Cell::new(glyph, fg, bg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BG: Cell = Cell::new(' ', Color::DEFAULT, Color::palette(233));

    fn surface() -> (CellBuffer, HalfBlockSurface) {
        (CellBuffer::new(6, 4), HalfBlockSurface::new(1, 1, 4, 4, BG))
    }

    fn drawn(lit: &[(i32, i32, u8)], x: i32) -> Cell {
        let (mut buf, mut s) = surface();
        for &(px, py, color) in lit {
            s.set_pixel(px, py, Color::palette(color));
        }
        s.draw(&mut buf);
        *buf.get(x, 1).expect("a cell")
    }

    #[test]
    fn the_upper_pixel_is_the_upper_half_block() {
        let cell = drawn(&[(2, 0, 42)], 3);
        assert_eq!((cell.ch(), cell.fg, cell.bg), ('▀', Color::palette(42), BG.bg));
    }

    #[test]
    fn the_lower_pixel_is_the_lower_half_block() {
        let cell = drawn(&[(2, 1, 196)], 3);
        assert_eq!((cell.ch(), cell.fg), ('▄', Color::palette(196)));
    }

    #[test]
    fn two_pixels_of_one_colour_are_a_full_block() {
        let cell = drawn(&[(0, 0, 42), (0, 1, 42)], 1);
        assert_eq!((cell.ch(), cell.fg), ('█', Color::palette(42)));
    }

    #[test]
    fn two_colours_are_exact() {
        let cell = drawn(&[(0, 0, 46), (0, 1, 196)], 1);
        assert_eq!((cell.ch(), cell.fg, cell.bg), ('▀', Color::palette(46), Color::palette(196)));
    }

    #[test]
    fn a_cell_holds_one_column_and_two_rows() {
        let s = HalfBlockSurface::new(0, 0, 17, 9, BG);
        assert_eq!((s.cell_width(), s.cell_height()), (17, 5));
    }

    #[test]
    fn clearing_goes_back_to_the_background() {
        let (mut buf, mut s) = surface();
        s.set_pixel(1, 1, Color::palette(9));
        s.draw(&mut buf);
        assert_ne!(buf.get(2, 1).expect("a cell").ch(), ' ');
        s.clear();
        s.draw(&mut buf);
        assert_eq!(buf.get(2, 1).expect("a cell").ch(), ' ');
    }

    #[test]
    fn pixels_outside_are_ignored() {
        assert_eq!(drawn(&[(-1, 0, 9), (0, -1, 9), (99, 0, 9)], 1).ch(), ' ');
    }

    #[test]
    fn a_surface_partly_off_screen_paints_what_is_on_it() {
        let mut buf = CellBuffer::new(3, 2);
        let mut s = HalfBlockSurface::new(-1, -1, 6, 8, BG);
        for x in 0..6 {
            for y in 0..8 {
                s.set_pixel(x, y, Color::palette(1));
            }
        }
        s.draw(&mut buf);
        assert!(buf.cells().iter().all(|c| c.ch() == '█'));
        HalfBlockSurface::new(0, 0, -3, -3, BG).draw(&mut buf);
    }
}
