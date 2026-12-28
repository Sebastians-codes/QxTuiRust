//! Frames that Vulkan draws, in a terminal: into the terminal's own buffers where it has Zemes
//! and shares a card's memory, and read back into memory everywhere else.
//!
//! This is as much of it as a program needs, to be copied from. [`cards`] finds the cards that
//! can do it, [`Found::card`] is what QxTui wants to know of one
//! ([`Frames::on_card`](qxtui::terminal::pictures::Frames::on_card)), and a [`Painter`] draws
//! into whatever [`CardFrames::begin`](qxtui::terminal::pictures::CardFrames::begin) gives.

mod gpu;
mod painter;
mod scene;
#[cfg(test)]
mod tests;
mod work;

pub use gpu::{Fault, Found, Gpu, cards};
pub use painter::Painter;
pub use scene::Scene;
