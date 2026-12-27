//! Pure cells: the buffer widgets paint, the diff against the last frame, and the bytes that
//! bring a terminal from one to the other. Knows nothing of layout, widgets or a real terminal.

pub mod buffer;
pub mod cell;
pub mod key_hints;
mod marks;
pub mod width;

pub use buffer::{CellBuffer, TextStyle};
pub use cell::{Cell, Style};
