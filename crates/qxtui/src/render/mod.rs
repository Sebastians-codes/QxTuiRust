//! Pure cells: the buffer widgets paint, the diff against the last frame, and the bytes that
//! bring a terminal from one to the other. Knows nothing of layout, widgets or a real terminal.

pub mod cell;

pub use cell::{Cell, Style};
