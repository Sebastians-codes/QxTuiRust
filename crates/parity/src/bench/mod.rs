//! The scenes the port is timed against, the same as parity/oracle/Bench*.cs. Both sides hash
//! what they wrote: a scene only counts when the hashes agree.

mod bars;
mod events;
mod input;
mod latency;
mod layout;
mod loops;
mod notes;
mod overlays;
mod paint;
mod render;
mod text;
mod theme;
mod time;
mod typed;
mod widgets;

/// A scene's frames, borrowing from the scene rather than copying them out.
pub trait Scene {
    fn step(&mut self, frame: i32) -> &[u8];

    /// What the step left behind, where writing it out would swamp the step's own time: read
    /// after the clock has stopped, and hashed like what `step` wrote.
    fn shown(&mut self) -> &[u8] {
        &[]
    }
}

/// Every scene by name, built when asked for.
pub fn scenes() -> Vec<(String, Build)> {
    let mut scenes = render::scenes();
    for more in [
        paint::scenes(),
        layout::scenes(),
        time::scenes(),
        input::scenes(),
        latency::scenes(),
        theme::scenes(),
        text::scenes(),
        widgets::scenes(),
        events::scenes(),
        typed::scenes(),
        overlays::scenes(),
        loops::scenes(),
        notes::scenes(),
        bars::scenes(),
    ] {
        scenes.extend(more);
    }
    scenes
}

pub type Build = Box<dyn Fn() -> Box<dyn Scene>>;
type Make = fn() -> Box<dyn Scene>;

/// A scene made of its state, a timed step and an untimed account of the state.
struct Kept<S> {
    state: S,
    out: Vec<u8>,
    step: fn(&mut S, i32),
    show: fn(&mut S, &mut Vec<u8>),
}

impl<S> Scene for Kept<S> {
    fn step(&mut self, frame: i32) -> &[u8] {
        (self.step)(&mut self.state, frame);
        &[]
    }

    fn shown(&mut self) -> &[u8] {
        self.out.clear();
        (self.show)(&mut self.state, &mut self.out);
        &self.out
    }
}

fn kept<S: 'static>(
    state: S,
    step: fn(&mut S, i32),
    show: fn(&mut S, &mut Vec<u8>),
) -> Box<dyn Scene> {
    Box::new(Kept { state, out: Vec::with_capacity(1 << 20), step, show })
}

fn put(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn named(scenes: &[(&str, Make)]) -> Vec<(String, Build)> {
    scenes.iter().map(|&(name, make)| (name.to_owned(), Box::new(make) as Build)).collect()
}
