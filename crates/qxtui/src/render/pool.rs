//! The threads long work is split over, one set for all that asks in the process. They are
//! kept: started for each frame instead, they cost a tenth of it and allocate. With nothing to
//! do they sleep.

use std::any::Any;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread::JoinHandle;

type Work<'a> = &'a (dyn Fn(usize) + Sync);

static POOL: LazyLock<Mutex<Pool>> = LazyLock::new(Mutex::default);

/// Calls `work` once with each of `0..parts`, the first here and the others on the shared
/// threads, and returns when all have returned. A panic in any of them is passed on.
///
/// While the threads are another's, all parts run here instead, rather than wait; so does work
/// that asks from within a part. `false` says that happened.
pub(crate) fn run(parts: usize, work: Work<'_>) -> bool {
    let mut pool = match POOL.try_lock() {
        Ok(pool) => pool,
        // a panic passed on leaves the pool as good as before
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            (0..parts).for_each(work);
            return false;
        }
    };
    pool.run(parts, work);
    true
}

#[derive(Default)]
struct Pool {
    shared: Arc<Shared>,
    workers: Vec<Worker>,
    /// The stack of the threads started from now on, to have one that fails to start.
    #[cfg(test)]
    stack: Option<usize>,
}

struct Worker {
    /// Its own, so that a job wakes only those with a part in it.
    start: Arc<Condvar>,
    thread: JoinHandle<()>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    done: Condvar,
}

#[derive(Default)]
struct State {
    /// What is being run, and how many parts it has. Its lifetime is a lie, see [`Pool::run`].
    job: Option<(Work<'static>, usize)>,
    /// Counts the jobs, so that a worker takes each once.
    round: u64,
    /// The workers with a part that have not yet finished it.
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
    /// See [`run`].
    fn run(&mut self, parts: usize, work: Work<'_>) {
        while self.workers.len() + 1 < parts {
            let (shared, part) = (self.shared.clone(), self.workers.len() + 1);
            let seen = shared.state().round;
            let start = Arc::new(Condvar::new());
            let builder = std::thread::Builder::new().name("qxtui-work".into());
            #[cfg(test)]
            let builder = match self.stack {
                Some(stack) => builder.stack_size(stack),
                None => builder,
            };
            let wake = start.clone();
            match builder.spawn(move || serve(&shared, &wake, part, seen)) {
                Ok(thread) => self.workers.push(Worker { start, thread }),
                Err(_) => break,
            }
        }
        // SAFETY: only the lifetime changes. The workers use the job between taking it and
        // counting themselves out of `busy`, and `Wait` keeps this call, and so the borrow,
        // alive until `busy` is 0, also when `work(0)` panics here.
        let lent = unsafe { std::mem::transmute::<Work<'_>, Work<'static>>(work) };
        let with_a_part = self.workers.len().min(parts.saturating_sub(1));
        {
            let mut state = self.shared.state();
            state.job = Some((lent, parts));
            // one left by a run that panicked here too
            state.panic = None;
            state.round += 1;
            state.busy = with_a_part;
        }
        for worker in &self.workers[..with_a_part] {
            worker.start.notify_one();
        }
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

fn serve(shared: &Shared, start: &Condvar, part: usize, mut seen: u64) {
    let mut state = shared.state();
    loop {
        while state.round == seen && !state.quit {
            state = start.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        if state.quit {
            return;
        }
        seen = state.round;
        // one that woke by itself may find a job it has no part in, or one already over
        let Some((work, _)) = state.job.filter(|&(_, parts)| part < parts) else {
            continue;
        };
        drop(state);
        let result = panic::catch_unwind(AssertUnwindSafe(|| work(part)));
        state = shared.state();
        if let Err(panicked) = result {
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
        for worker in self.workers.drain(..) {
            worker.start.notify_one();
            // a worker catches its job's panics, so it ends well
            let _ = worker.thread.join();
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
    fn parts_without_a_thread_of_their_own_run_on_the_caller() {
        within_a_minute(|| {
            let mut pool = Pool::default();
            // more than any system can map
            pool.stack = Some(usize::MAX / 4);
            assert_eq!(counts(&mut pool, 6), [1; 6]);
            assert_eq!(pool.workers.len(), 0);
            pool.stack = None;
            assert_eq!(counts(&mut pool, 3), [1; 3]);
            pool.stack = Some(usize::MAX / 4);
            assert_eq!(counts(&mut pool, 8), [1; 8]);
            assert_eq!(pool.workers.len(), 2);
        });
    }

    #[test]
    fn who_finds_the_threads_taken_does_every_part_itself() {
        within_a_minute(|| {
            // another test may have the threads; then nothing is held here, and it is tried
            // again
            loop {
                let (ran, here) = (AtomicUsize::new(0), AtomicUsize::new(0));
                let got_inside = Mutex::new(None);
                let got = run(2, &|part| {
                    if part == 0 {
                        let caller = std::thread::current().id();
                        let got = run(3, &|part| {
                            let same = std::thread::current().id() == caller;
                            here.fetch_add(usize::from(same), Ordering::Relaxed);
                            ran.fetch_add(1 << part, Ordering::Relaxed);
                        });
                        *got_inside.lock().unwrap() = Some(got);
                    }
                });
                assert_eq!(ran.into_inner(), 0b111);
                if got {
                    assert_eq!(got_inside.into_inner().unwrap(), Some(false));
                    assert_eq!(here.into_inner(), 3);
                    break;
                }
                std::thread::yield_now();
            }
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
