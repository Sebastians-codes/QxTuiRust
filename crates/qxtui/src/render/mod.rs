//! Pure cells: the buffer widgets paint, the diff against the last frame, and the bytes that
//! bring a terminal from one to the other. Knows nothing of layout, widgets or a real terminal.

mod breaks;
pub mod buffer;
mod caret;
pub mod cell;
pub(crate) mod chars;
pub mod damage;
pub mod grapheme;
pub mod image;
pub mod key_hints;
mod marks;
pub mod renderer;
pub mod text;
pub mod width;
pub mod wrap;
mod writer;

pub use buffer::{CellBuffer, TextStyle};
pub use caret::{Caret, CaretShape};
pub use cell::{Cell, Style};
pub use renderer::{RenderResult, Renderer, write_lines};
