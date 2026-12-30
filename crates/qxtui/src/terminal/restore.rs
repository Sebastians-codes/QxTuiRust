//! Puts real terminals back when a thread panics. The hook runs before the message is printed,
//! so that it can be read, and before an aborting build aborts.

use std::cell::Cell;
use std::fs::File;
use std::io;
use std::os::fd::AsFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::termios::{OptionalActions, Termios, tcsetattr};

use super::sequences;

/// How long a terminal that takes nothing can hold up whoever puts it back, at each step.
const WAIT: Duration = Duration::from_millis(200);

/// What a terminal shares with those who write to it and with the panic hook.
#[derive(Default)]
pub(super) struct Gate {
    /// The hook has put the terminal back: nothing more may be written to it.
    given_back: AtomicBool,
    /// All that leaving writes is on the terminal. Set behind the writes, where `given_back`
    /// is set ahead of them and ahead of the mode.
    left: AtomicBool,
    /// Held around each write, so that none lands after the restoring bytes.
    writing: Mutex<()>,
    /// Shift with the mouse was asked for, so leaving has it to take back.
    shift_mouse: AtomicBool,
    /// The pointer's shape was set.
    pointer: AtomicBool,
}

impl Gate {
    pub(super) fn given_back(&self) -> bool {
        self.given_back.load(Ordering::SeqCst)
    }

    /// From here on nothing is written. Safe in a signal.
    pub(super) fn close(&self) {
        self.given_back.store(true, Ordering::SeqCst);
    }

    pub(super) fn asked_shift_mouse(&self) {
        self.shift_mouse.store(true, Ordering::SeqCst);
    }

    pub(super) fn set_pointer(&self) {
        self.pointer.store(true, Ordering::SeqCst);
    }

    /// What leaving writes ahead of the usual sequences. Safe in a signal.
    pub(super) fn owed(&self) -> &'static [u8] {
        let load = |flag: &AtomicBool| flag.load(Ordering::SeqCst);
        sequences::owed(load(&self.shift_mouse), load(&self.pointer))
    }

    pub(super) fn left(&self) -> bool {
        self.left.load(Ordering::SeqCst)
    }

    pub(super) fn open(&self) {
        self.left.store(false, Ordering::SeqCst);
        self.given_back.store(false, Ordering::SeqCst);
    }

    /// Runs `write` unless the terminal has been given back.
    pub(super) fn write<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        (!self.given_back()).then(write)
    }

    /// The write lock, or none when a write under way does not end: the thread that asks may
    /// be the one writing, and a terminal that takes nothing must not keep it waiting.
    fn lock_soon(&self) -> Option<MutexGuard<'_, ()>> {
        let until = Instant::now() + WAIT;
        loop {
            match self.writing.try_lock() {
                Ok(writing) => return Some(writing),
                Err(TryLockError::Poisoned(writing)) => return Some(writing.into_inner()),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(TryLockError::WouldBlock) => return None,
            }
        }
    }

    /// Writes the leaving `bytes` to a `tty` that never waits, in bounded time, unless the
    /// hook has put the terminal back.
    pub(super) fn leave(&self, tty: impl AsFd, bytes: &[u8]) -> io::Result<()> {
        let writing = self.lock_soon();
        if self.given_back() {
            return Ok(());
        }
        if writing.is_none() {
            // nothing more of the stuck write's frame may follow
            self.given_back.store(true, Ordering::SeqCst);
            write_soon(&tty, sequences::CUT)?;
        }
        write_soon(&tty, self.owed())?;
        write_soon(&tty, bytes)?;
        if bytes == sequences::EXIT {
            self.left.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// Writes to a `tty` that never waits, giving a full one [`WAIT`] to make room.
fn write_soon(tty: impl AsFd, mut bytes: &[u8]) -> io::Result<()> {
    let until = Instant::now() + WAIT;
    while !bytes.is_empty() {
        match rustix::io::write(&tty, bytes) {
            Ok(n @ 1..) => bytes = &bytes[n..],
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Err(Errno::INTR | Errno::AGAIN) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(Errno::INTR | Errno::AGAIN) => return Err(io::ErrorKind::TimedOut.into()),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// A terminal to put back: how to write to it without waiting, and its mode from before.
struct Entry {
    id: u64,
    tty: Arc<File>,
    mode: Termios,
    gate: Arc<Gate>,
}

static ENTERED: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

thread_local! {
    static CATCHING: Cell<bool> = const { Cell::new(false) };
}

/// Runs `call`, whose panic the caller catches: the hook leaves the terminals alone then.
pub fn catching<T>(call: impl FnOnce() -> T) -> T {
    struct Before(bool);
    impl Drop for Before {
        fn drop(&mut self) {
            CATCHING.set(self.0);
        }
    }
    let _before = Before(CATCHING.replace(true));
    call()
}

/// Remembers a terminal that is about to be taken over, until [`remove`].
pub(super) fn add(tty: Arc<File>, mode: Termios, gate: Arc<Gate>) -> u64 {
    static HOOK: Once = Once::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    HOOK.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !CATCHING.get() {
                restore();
            }
            before(info);
        }));
    });
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    entered().push(Entry { id, tty, mode, gate });
    id
}

pub(super) fn remove(id: u64) {
    entered().retain(|entry| entry.id != id);
}

fn entered() -> std::sync::MutexGuard<'static, Vec<Entry>> {
    ENTERED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn restore() {
    for entry in std::mem::take(&mut *entered()) {
        entry.gate.given_back.store(true, Ordering::SeqCst);
        let _writing = entry.gate.lock_soon();
        // A frame may be cut in half: it is ended first. `tty` never waits, so that a full
        // terminal cannot keep the mode from being put back.
        let written = write_soon(&entry.tty, sequences::CUT)
            .and_then(|()| write_soon(&entry.tty, entry.gate.owed()))
            .and_then(|()| write_soon(&entry.tty, sequences::EXIT));
        if written.is_ok() {
            entry.gate.left.store(true, Ordering::SeqCst);
        }
        let _ = tcsetattr(&entry.tty, OptionalActions::Now, &entry.mode);
    }
}
