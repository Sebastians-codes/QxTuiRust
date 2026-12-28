//! The terminal's own cursor: text fields and editors show it instead of painting one, so it
//! looks like the user's cursor everywhere else.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaretShape {
    /// A whole cell: vim's normal mode.
    Block,
    /// A line under the cell.
    Underline,
    /// A thin line before the cell: where typing goes, as in any text field.
    #[default]
    Bar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caret {
    /// The column: widget-local on a widget, screen cells for the renderer.
    pub x: i32,
    /// The row, the same.
    pub y: i32,
    pub shape: CaretShape,
    pub blink: bool,
}

impl Caret {
    /// A blinking bar.
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y, shape: CaretShape::Bar, blink: true }
    }

    /// The DECSCUSR parameter.
    pub(crate) const fn decscusr(self) -> i32 {
        let blinking = match self.shape {
            CaretShape::Block => 1,
            CaretShape::Underline => 3,
            CaretShape::Bar => 5,
        };
        if self.blink { blinking } else { blinking + 1 }
    }
}
