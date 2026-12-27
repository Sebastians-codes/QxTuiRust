//! The scenes the port is timed against, the same as parity/oracle/Bench*.cs. Both sides hash
//! what they wrote: a scene only counts when the hashes agree.

mod render;

/// A scene's frames, borrowing from the scene rather than copying them out.
pub trait Scene {
    fn step(&mut self, frame: i32) -> &[u8];
}

/// Every scene by name, built when asked for.
pub fn scenes() -> Vec<(String, Build)> {
    render::scenes()
}

pub type Build = Box<dyn Fn() -> Box<dyn Scene>>;
