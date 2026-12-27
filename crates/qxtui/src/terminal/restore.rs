//! Puts real terminals back when a thread panics. The hook runs before the message is printed,
//! so that it can be read, and before an aborting build aborts.

use std::cell::Cell;
use std::os::fd::OwnedFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::termios::{OptionalActions, Termios, tcsetattr};

use super::sequences;

/// What a terminal shares with those who write to it and with the panic hook.
#[derive(Default)]
pub(super) struct Gate {
    /// The hook has put the terminal back: nothing more may be written to it.
    given_back: AtomicBool,
    /// Held around each write, so that none lands after the restoring bytes.
    writing: Mutex<()>,
}

impl Gate {
    pub(super) fn given_back(&self) -> bool {
        self.given_back.load(Ordering::SeqCst)
    }

    pub(super) fn open(&self) {
        self.given_back.store(false, Ordering::SeqCst);
    }

    /// Runs `write` unless the terminal has been given back.
    pub(super) fn write<T>(&self, write: impl FnOnce() -> T) -> Option<T> {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        (!self.given_back()).then(write)
    }
}

/// A terminal to put back: how to write to it without waiting, and its mode from before.
struct Entry {
    id: u64,
    tty: OwnedFd,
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
pub(super) fn add(tty: OwnedFd, mode: Termios, gate: Arc<Gate>) -> u64 {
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
        // Waits for a write under way, but not for ever: the thread that panicked may be the
        // one writing, and a terminal that takes nothing must not keep the message back.
        let until = Instant::now() + Duration::from_millis(200);
        let mut writing = entry.gate.writing.try_lock();
        while matches!(writing, Err(TryLockError::WouldBlock)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
            writing = entry.gate.writing.try_lock();
        }
        // a frame may be cut in half: CAN ends its escape sequence, then its synchronized
        // update is closed
        // `tty` never waits, so that a full terminal cannot keep the mode from being put back
        let until = Instant::now() + Duration::from_millis(200);
        for mut bytes in [&b"\x18\x1b[?2026l"[..], sequences::EXIT] {
            while !bytes.is_empty() {
                match rustix::io::write(&entry.tty, bytes) {
                    Ok(n @ 1..) => bytes = &bytes[n..],
                    Err(Errno::INTR | Errno::AGAIN) if Instant::now() < until => {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    _ => break,
                }
            }
        }
        let _ = tcsetattr(&entry.tty, OptionalActions::Now, &entry.mode);
    }
}
