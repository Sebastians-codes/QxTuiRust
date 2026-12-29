//! What a cell has no room for: the colour of an underline that has one of its own, and whether
//! a shape stands for the cell. Kept beside the cells.

use super::Cell;
use crate::Color;

/// Nothing at all until the first such underline: most screens never have one, and in the
/// cells it would be a quarter of what every frame compares and copies.
///
/// Whatever copies, moves or keeps cells has to do the same with these.
#[derive(Default)]
pub(super) struct Lines {
    /// One for each cell; it counts only where the cell [`Cell::is_lined`].
    pub colors: Vec<Color>,
    /// One for each cell, counting as its colour does: [`GROUND`] and [`CHARACTER`].
    pub marks: Vec<u8>,
    /// The rows that may have such a cell.
    pub rows: Vec<bool>,
}

impl Lines {
    /// Makes room for a buffer's cells, if there is none yet.
    pub fn open(&mut self, cells: usize, rows: usize) {
        if self.rows.is_empty() {
            self.colors.resize(cells, Color::DEFAULT);
            self.marks.resize(cells, 0);
            self.rows.resize(rows, false);
        }
    }

    /// Whether a cell of row `y` may have a colour here.
    pub fn in_row(&self, y: usize) -> bool {
        self.rows.get(y).is_some_and(|&row| row)
    }
}

/// A shape stands for the cell's ground, which is then not painted from the cell.
pub const GROUND: u8 = 1;

/// A shape stands for its character too; only ever with [`GROUND`].
pub const CHARACTER: u8 = 2;

/// The marks of `cell`, the one at `at` in the buffer that `marks` are of.
pub(super) fn mark(marks: &[u8], cell: &Cell, at: usize) -> u8 {
    if cell.is_lined() { marks.get(at).copied().unwrap_or(0) } else { 0 }
}

/// The colour of the underline of `cell`, the one at `at` in the buffer that `colors` are of.
pub(super) fn color(colors: &[Color], cell: &Cell, at: usize) -> Color {
    // a cell copied here from another buffer may say so with no colour kept
    if cell.is_lined() { colors.get(at).copied().unwrap_or_default() } else { Color::DEFAULT }
}
