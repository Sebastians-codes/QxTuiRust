//! The colours of the underlines that have one of their own, kept beside the cells.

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
    /// The rows that may have such a cell.
    pub rows: Vec<bool>,
}

impl Lines {
    /// Makes room for a buffer's cells, if there is none yet.
    pub fn open(&mut self, cells: usize, rows: usize) {
        if self.rows.is_empty() {
            self.colors.resize(cells, Color::DEFAULT);
            self.rows.resize(rows, false);
        }
    }

    /// Whether a cell of row `y` may have a colour here.
    pub fn in_row(&self, y: usize) -> bool {
        self.rows.get(y).is_some_and(|&row| row)
    }
}

/// The colour of the underline of `cell`, the one at `at` in the buffer that `colors` are of.
pub(super) fn color(colors: &[Color], cell: &Cell, at: usize) -> Color {
    // a cell copied here from another buffer may say so with no colour kept
    if cell.is_lined() { colors.get(at).copied().unwrap_or_default() } else { Color::DEFAULT }
}
