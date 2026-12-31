//! Pure cells: the buffer widgets paint, the diff against the last frame, and the bytes that
//! bring a terminal from one to the other. Knows nothing of layout, widgets or a real terminal.

pub mod bar;
mod breaks;
pub mod buffer;
mod caret;
pub mod cell;
pub(crate) mod chars;
pub(crate) mod cluster;
pub mod damage;
pub mod drawing;
pub mod frame;
pub mod free_text;
pub mod grapheme;
pub mod half_block;
pub mod image;
pub mod key_hints;
mod lines;
mod marks;
pub mod mask;
pub mod over;
pub mod pacer;
mod pool;
pub mod renderer;
pub mod ring_history;
mod scan;
pub mod shapes;
pub mod shared;
pub mod sparkline;
pub(crate) mod split;
pub mod status_line;
pub mod text;
pub mod width;
pub mod wrap;
mod writer;

pub use buffer::{CellBuffer, TextStyle};
pub use caret::{Caret, CaretShape};
pub use cell::{Cell, Style};
pub use free_text::{Anchor, FreeText};
pub use lines::{CHARACTER, GROUND};
pub use mask::{Mask, Masked, Says};
pub use over::Over;
pub use pacer::FramePacer;
pub use renderer::{RenderResult, Renderer, write_lines};
pub use ring_history::RingHistory;
pub use shapes::{Cut, Kind, Scrolled, Seen, Shape};
