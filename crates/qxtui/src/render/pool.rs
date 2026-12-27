//! Threads kept to write the bands of a big frame: started for each frame instead, they cost a
//! tenth of it and allocate.

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

type Work<'a> = &'a (dyn Fn(usize) + Sync);

#[derive(Default)]
pub(super) struct Pool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    start: Condvar,
    done: Condvar,
}

#[derive(Default)]
struct State {
    /// What is being run, and how many parts it has. Its lifetime is a lie, see [`Pool::run`].
    job: Option<(Work<'static>, usize)>,
    /// Counts the jobs, so that a worker takes each once.
    round: u64,
    /// The workers that have not yet finished with the job.
    busy: usize,
    panic: Option<Box<dyn Any + Send>>,
    quit: bool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        // nothing that can panic runs while it is held
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Waits, also while unwinding, until no worker holds the job any more.
struct Wait<'a>(&'a Shared);

impl Drop for Wait<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        while state.busy > 0 {
            state = self.0.done.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.job = None;
    }
}

impl Pool {
    /// Calls `work` once with each of `0..parts`, the first here and the others on threads of
    /// their own, and returns when all have returned. A panic in any of them is passed on.
    pub(super) fn run(&mut self, parts: usize, work: Work<'_>) {
        while self.workers.len() + 1 < parts {
            let (shared, part) = (self.shared.clone(), self.workers.len() + 1);
            let seen = shared.state().round;
            let spawned = std::thread::Builder::new()
                .name("qxtui-render".into())
                .spawn(move || serve(&shared, part, seen));
            match spawned {
                Ok(worker) => self.workers.push(worker),
                Err(_) => break,
            }
        }
        // SAFETY: only the lifetime changes. The workers use the job between taking it and
        // counting themselves out of `busy`, and `Wait` keeps this call, and so the borrow,
        // alive until `busy` is 0, also when `work(0)` panics here.
        let lent = unsafe { std::mem::transmute::<Work<'_>, Work<'static>>(work) };
        {
            let mut state = self.shared.state();
            state.job = Some((lent, parts));
            // one left by a run that panicked here too
            state.panic = None;
            state.round += 1;
            state.busy = self.workers.len();
        }
        self.shared.start.notify_all();
        let wait = Wait(&self.shared);
        work(0);
        // the parts no thread could be started for
        (self.workers.len() + 1..parts).for_each(work);
        drop(wait);
        let panicked = self.shared.state().panic.take();
        if let Some(panicked) = panicked {
            panic::resume_unwind(panicked);
        }
    }
}

fn serve(shared: &Shared, part: usize, mut seen: u64) {
    let mut state = shared.state();
    loop {
        while state.round == seen && !state.quit {
            state = shared.start.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        if state.quit {
            return;
        }
        seen = state.round;
        // a job of fewer parts than there are workers leaves the last ones nothing
        let job = state.job.filter(|&(_, parts)| part < parts);
        drop(state);
        let result = job.map(|(work, _)| panic::catch_unwind(AssertUnwindSafe(|| work(part))));
        state = shared.state();
        if let Some(Err(panicked)) = result {
            state.panic = Some(panicked);
        }
        state.busy -= 1;
        if state.busy == 0 {
            shared.done.notify_one();
        }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.shared.state().quit = true;
        self.shared.start.notify_all();
        for worker in self.workers.drain(..) {
            // a worker catches its job's panics, so it ends well
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Duration;

    fn counts(pool: &mut Pool, parts: usize) -> Vec<usize> {
        let calls: Vec<AtomicUsize> = (0..parts).map(|_| AtomicUsize::new(0)).collect();
        pool.run(parts, &|part| {
            // the later parts finish last, so a run that returned early would show
            std::thread::sleep(Duration::from_micros(part as u64 * 20));
            calls[part].fetch_add(1, Ordering::Relaxed);
        });
        calls.into_iter().map(AtomicUsize::into_inner).collect()
    }

    /// A lost wake-up is a test that never ends: after a minute the whole process is stopped
    /// instead, so that it fails and nothing is left running.
    fn within_a_minute(test: impl FnOnce() + Send + 'static) {
        let (ended, end) = std::sync::mpsc::channel();
        let run = std::thread::spawn(move || {
            test();
            let _ = ended.send(());
        });
        if end.recv_timeout(Duration::from_secs(60)) == Err(RecvTimeoutError::Timeout) {
            // past the harness, which would take the message with it
            let _ = writeln!(std::io::stderr(), "the pool hangs");
            std::process::abort();
        }
        if let Err(panicked) = run.join() {
            panic::resume_unwind(panicked);
        }
    }

    #[test]
    fn no_wake_up_is_lost_over_many_rounds() {
        within_a_minute(|| {
            for pool_number in 0..50 {
                // a new pool each time: its workers are still starting when the first job is
                // given, and it is dropped while they may not have gone back to sleep
                let mut pool = Pool::default();
                for round in 0..400 {
                    let parts = 1 + (round * 7 + pool_number) % 9;
                    let ran = AtomicUsize::new(0);
                    pool.run(parts, &|part| {
                        ran.fetch_add(1 << part, Ordering::Relaxed);
                    });
                    assert_eq!(ran.into_inner(), (1 << parts) - 1, "round {round}");
                }
            }
        });
    }

    #[test]
    fn each_part_runs_once_however_the_number_of_parts_changes() {
        within_a_minute(|| {
            let mut pool = Pool::default();
            for round in 0..200 {
                let parts = 1 + (round * 7) % 12;
                assert_eq!(counts(&mut pool, parts), vec![1; parts], "round {round}");
            }
            assert_eq!(pool.workers.len(), 11);
        });
    }

    #[test]
    fn a_panic_on_any_thread_reaches_the_caller_after_the_others_are_done() {
        within_a_minute(|| {
            let mut pool = Pool::default();
            for bad in [0, 2] {
                let done = AtomicUsize::new(0);
                let result = panic::catch_unwind(AssertUnwindSafe(|| {
                    pool.run(4, &|part| {
                        if part == bad {
                            panic!("part {part}");
                        }
                        std::thread::sleep(Duration::from_millis(5));
                        done.fetch_add(1, Ordering::Relaxed);
                    });
                }));
                assert!(result.is_err());
                assert_eq!(done.load(Ordering::Relaxed), 3);
                assert_eq!(counts(&mut pool, 4), [1; 4]);
            }
        });
    }
}
