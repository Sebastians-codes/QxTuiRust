//! What goes to and comes from a terminal: keys, mouse, its answers to probes, the sequences
//! that open and close a session. No framework logic.

pub mod caps;
pub mod cpr;
pub mod keys;
pub mod mouse;
pub mod sequences;

pub use cpr::CprSniffer;
pub use keys::{Key, KeyEvent, KeyKind, KeyParser};
pub use mouse::{MouseEvent, MouseKind};
