//! QxTui: a terminal UI framework, ported from the C# QxTui (see PORTING.md).

pub mod anim;
pub mod color;
pub mod core;
pub mod geom;
pub mod layout;
pub mod render;
pub mod signal;
pub mod terminal;
pub mod testing;
pub mod text;
pub mod widgets;

pub use color::Color;
pub use geom::{Point, Rect, Size};
