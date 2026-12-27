//! QxTui: a terminal UI framework, ported from the C# QxTui (see PORTING.md).

pub mod color;
pub mod geom;
pub mod render;
pub mod terminal;

pub use color::Color;
pub use geom::{Point, Rect, Size};
