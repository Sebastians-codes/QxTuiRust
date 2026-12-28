//! The writer without its thread: a test takes its steps one by one, so each order of writer
//! and frame loop can be had, and had again.

use super::*;

/// Run each time the loop's thread asks for the lock, which is all that it and the writer see
/// of each other: whatever a thread of its own could do between two looks can happen here.
pub(crate) type Meanwhile = Box<dyn FnMut() + Send>;

pub(super) fn meanwhile(shared: &Shared) {
    let hook = || shared.meanwhile.lock().unwrap_or_else(PoisonError::into_inner);
    // taken out while it runs: it takes the lock as well
    let Some(mut run) = hook().take() else { return };
    run();
    *hook() = Some(run);
}

enum At {
    Idle,
    Writing,
    /// All that was taken is written, or cut.
    Written,
}

pub(crate) struct ByHand {
    shared: Arc<Shared>,
    writing: Writing,
    at: At,
}

impl ByHand {
    /// A presenter whose writer moves only by [`step`](Self::step), and looks for a resize
    /// after each `chunk` bytes of a frame.
    pub(crate) fn new(output: Box<dyn Write + Send>, chunk: usize) -> (Presenter, Self) {
        let shared = Arc::new(Shared::default());
        let writing = Writing { chunk, ..Writing::new(output) };
        let writer = Self { shared: shared.clone(), writing, at: At::Idle };
        (Presenter { shared, thread: None }, writer)
    }

    pub(crate) fn meanwhile(&self, run: Meanwhile) {
        *self.shared.meanwhile.lock().unwrap() = Some(run);
    }

    /// One step: it takes what waits, writes a piece, or says that all is written. False when
    /// there is nothing to do. The output takes all it is given; while the terminal has no
    /// room for that, the test takes no step.
    pub(crate) fn step(&mut self) -> bool {
        // not by `Shared::state`: this is the writer's side
        let lock = || self.shared.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.at = match self.at {
            At::Idle => {
                let mut state = lock();
                if !state.has_work() {
                    return false;
                }
                self.writing.take(&mut state, &self.shared.abort);
                At::Writing
            }
            At::Writing if self.writing.write(&self.shared.abort).expect("no output") => {
                At::Writing
            }
            At::Writing => At::Written,
            At::Written => {
                self.writing.done(&mut lock());
                At::Idle
            }
        };
        true
    }
}
