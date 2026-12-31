//! Brings pictures that lie here to the terminal by the way they go now: stills, and a video's
//! last frame when its way has changed. That takes long for large ones, so a thread does it
//! that lives as long as there is something to do.

use std::sync::Arc;

use super::frames::make;
use super::kitty::{Body, Pixels};
use super::memory::{Files, NamedFile};
use super::pixels::Held;
use super::state::{Begun, Done, Made, Source, State, Way};
use super::{Format, Shared, Still, monotonic, png};
use crate::Size;

/// One picture to bring, as things stood when it was taken up.
struct Task {
    id: u32,
    serial: u32,
    frame: u64,
    doing: Doing,
}

enum Doing {
    /// Its pixels have to be known first.
    Decode(Arc<[u8]>),
    /// The terminal reads the file itself.
    File {
        file: Arc<[u8]>,
        size: Size,
        way: Way,
    },
    Image {
        held: Held,
        way: Way,
        faint: bool,
        spare: Option<NamedFile>,
    },
    Buffer {
        held: Held,
        begun: Begun,
        format: Format,
    },
}

/// Starts the thread; the state says already that it works.
pub fn start(shared: &Arc<Shared>) {
    let its = shared.clone();
    let thread = std::thread::Builder::new().name("qxtui-pictures-work".into());
    if thread.spawn(move || run(&its)).is_err() {
        // no thread to be had: pictures come late, but they come
        run(shared);
    }
}

fn run(shared: &Arc<Shared>) {
    loop {
        let next = shared.with(|state| {
            let id = state.jobs.pop_front();
            state.working = id.is_some();
            id.map(|id| state.task(id))
        });
        match next {
            None => return,
            Some(None) => {}
            Some(Some(task)) => task.run(shared),
        }
    }
}

impl State {
    /// What there is to do for the picture `id`.
    fn task(&mut self, id: u32) -> Option<Task> {
        let room = self.room(id);
        let p = self.get(id).filter(|p| p.unsent)?;
        let (serial, frame, way, size) = (p.serial, p.frame, p.way, p.size());
        let file = match &p.source {
            Source::Still(Still::Png(file)) => Some(file.clone()),
            _ => None,
        };
        let faint = p.faint;
        let doing = match (way, p.last.clone(), file) {
            (Way::Waiting | Way::Nothing, ..) => return None,
            (Way::Files | Way::Text, ..) if !room => return None,
            (Way::Files | Way::Text, _, Some(file)) if !faint => {
                // its pixels may still be here from when it was faint
                p.last = None;
                Doing::File { file, size, way }
            }
            (_, None, Some(file)) => Doing::Decode(file),
            (_, None, None) => return None,
            (Way::Files | Way::Text, Some(held), _) => {
                let spare = if way == Way::Files { p.spare.pop() } else { None };
                Doing::Image { held, way, faint, spare }
            }
            (Way::Blocks, Some(_), _) => {
                self.repaint(id);
                return None;
            }
            (Way::Shared, Some(held), _) => {
                // one of another size can't go into these buffers: the next frame will
                p.ring.as_ref().filter(|ring| ring.size == held.size)?;
                let format = if p.alpha() { Format::Bgra } else { Format::Bgrx };
                Doing::Buffer { held, begun: self.begin(id)?, format }
            }
        };
        Some(Task { id, serial, frame, doing })
    }

    /// Whether nothing changed for the picture `id` since the task was taken up.
    fn holds(&mut self, id: u32, serial: u32, frame: u64) -> bool {
        self.get(id).is_some_and(|p| p.serial == serial && p.frame == frame && p.unsent)
    }
}

impl Task {
    fn run(self, shared: &Arc<Shared>) {
        let Self { id, serial, frame, doing } = self;
        match doing {
            Doing::Decode(file) => {
                let still = png::decode(&file);
                shared.with(|state| state.decoded(id, still));
            }
            Doing::File { file, size, way } => {
                let made =
                    if way == Way::Files { in_file(&file, &shared.files) } else { in_text(&file) };
                shared.with(|state| {
                    if state.holds(id, serial, frame) {
                        state.send_image(id, frame, size, made);
                    }
                });
            }
            Doing::Image { held, way, faint, spare } => {
                let made = make(&held, (way, faint), spare, &shared.files);
                shared.with(|state| {
                    if state.holds(id, serial, frame) {
                        state.send_image(id, frame, held.size, made);
                    }
                });
            }
            Doing::Buffer { held, mut begun, format } => {
                let memory = Arc::get_mut(&mut begun.memory).expect("nobody else holds it");
                held.copy(memory.bytes_mut(), begun.stride, format);
                shared.with(|state| {
                    if !state.holds(id, serial, frame) {
                        state.give_back(id, begun);
                        return;
                    }
                    let Begun { memory, size, stride, serial, index, faint, .. } = begun;
                    let held = Held { memory, size, stride, format };
                    let began = monotonic();
                    let made = Made::Nothing;
                    let done = Done { serial, index, held, began, changed: &[], made, faint };
                    match state.get(id).map(|p| &p.source) {
                        // its file is what it is brought from again
                        Some(Source::Still(_)) => state.show_as(id, done),
                        _ => state.show(id, done, None),
                    };
                });
            }
        }
    }
}

fn in_file(png: &[u8], files: &Files) -> Made {
    let Ok(mut file) = files.make(png.len()) else { return Made::Nothing };
    file.memory.bytes_mut().copy_from_slice(png);
    Made::Image(Body::file(file.path(), Pixels::Png), Some(file))
}

fn in_text(png: &[u8]) -> Made {
    Made::Image(Body::here(png, Pixels::Png), None)
}
