//! Pure cells: the buffer widgets paint, the diff against the last frame, and the bytes that
//! bring a terminal from one to the other. Knows nothing of layout, widgets or a real terminal.

pub mod bar;
mod breaks;
pub mod buffer;
pub mod cell;
pub(crate) mod chars;
pub mod frame;
pub mod grapheme;
pub mod half_block;
pub mod key_hints;
mod marks;
pub mod ring_history;
pub mod sparkline;
pub mod status_line;
pub mod text;
pub mod width;
pub mod wrap;

pub use buffer::{CellBuffer, TextStyle};
pub use cell::{Cell, Style};
pub use ring_history::RingHistory;
