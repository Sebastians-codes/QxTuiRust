//! SIGHUP, SIGINT, SIGQUIT and SIGTERM from outside: the terminals are put back, then the
//! process ends by that signal, so that its parent hears the truth.
//!
//! The handler does all of it itself, as no thread may be left to help: the app's may be busy
//! or stuck, the writer blocked on a terminal that takes nothing. It takes no lock and waits a
//! bounded time, and a second signal ends the process where it stands. A signal that was
//! ignored or had a handler when the terminal was entered is left alone.

use std::fs::File;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rustix::event::{Timespec, poll};
use rustix::io::Errno;
use rustix::termios::{OptionalActions, Termios, tcsetattr};

use super::restore::Gate;
use super::sequences;

const SIGNALS: [libc::c_int; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];

/// Terminals of this process that can be put back.
const SLOTS: usize = 16;

/// How often, a millisecond apart, a full terminal is tried again.
const TRIES: u32 = 200;

struct Held {
    /// Its writes never wait.
    tty: Arc<File>,
    mode: Termios,
    gate: Arc<Gate>,
    /// The modes are off and only the screen is still ours, for a program that runs on it.
    screen_only: AtomicBool,
}

static HELD: [AtomicPtr<Held>; SLOTS] = [const { AtomicPtr::new(std::ptr::null_mut()) }; SLOTS];
/// A signal is ending the process.
static ENDING: AtomicBool = AtomicBool::new(false);
/// Who installed the handlers: a fork that has not become another program yet has them too.
static OWNER: AtomicI32 = AtomicI32::new(0);
/// Guards the slots' filling and the handlers; the handler never takes it.
static TERMINALS: Mutex<usize> = Mutex::new(0);

/// One terminal that a signal puts back, until dropped.
pub(super) struct Guard(usize);

/// `None` past [`SLOTS`] terminals.
pub(super) fn guard(tty: Arc<File>, mode: Termios, gate: Arc<Gate>) -> Option<Guard> {
    let mut terminals = TERMINALS.lock().unwrap_or_else(PoisonError::into_inner);
    let slot = HELD.iter().position(|held| held.load(Ordering::SeqCst).is_null())?;
    let held = Held { tty, mode, gate, screen_only: AtomicBool::new(false) };
    HELD[slot].store(Box::into_raw(Box::new(held)), Ordering::SeqCst);
    if *terminals == 0 {
        // SAFETY: asks who this process is and nothing else.
        OWNER.store(unsafe { libc::getpid() }, Ordering::SeqCst);
        for signal in SIGNALS {
            if handler_of(signal) == Some(libc::SIG_DFL) {
                set(signal, ours());
            }
        }
    }
    *terminals += 1;
    Some(Guard(slot))
}

impl Guard {
    pub(super) fn screen_only(&self) {
        // SAFETY: the slot is this guard's, filled until it drops.
        let held = unsafe { &*HELD[self.0].load(Ordering::SeqCst) };
        held.screen_only.store(true, Ordering::SeqCst);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut terminals = TERMINALS.lock().unwrap_or_else(PoisonError::into_inner);
        let held = HELD[self.0].swap(std::ptr::null_mut(), Ordering::SeqCst);
        // a handler that is running may be reading it: then it is left where it is
        if !ENDING.load(Ordering::SeqCst) {
            // SAFETY: from `Box::into_raw`, and no handler can come by it any more: one that
            // starts now finds the slot empty.
            drop(unsafe { Box::from_raw(held) });
        }
        *terminals -= 1;
        if *terminals == 0 {
            for signal in SIGNALS {
                if handler_of(signal) == Some(ours()) {
                    set(signal, libc::SIG_DFL);
                }
            }
        }
    }
}

/// Never returns once a signal is ending the process: nothing may follow the restoring bytes,
/// and the program must not get to end in another way first. A call already past it when
/// the signal comes can still land behind them.
pub(super) fn hold() {
    while ENDING.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn ours() -> libc::sighandler_t {
    on_end as extern "C" fn(libc::c_int) as libc::sighandler_t
}

/// Safe in a signal, as [`set`] is.
fn handler_of(signal: libc::c_int) -> Option<libc::sighandler_t> {
    let mut now = MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: with no new action sigaction only fills in the current one.
    let asked = unsafe { libc::sigaction(signal, std::ptr::null(), now.as_mut_ptr()) };
    // SAFETY: it succeeded, so it filled it in.
    (asked == 0).then(|| unsafe { now.assume_init() }.sa_sigaction)
}

fn set(signal: libc::c_int, handler: libc::sighandler_t) {
    // SAFETY: all zeroes is a sigaction with no flags, an empty mask and the default handler.
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = handler;
    // not deferred, so that a second signal gets in while the first is being handled
    action.sa_flags = libc::SA_NODEFER | libc::SA_RESTART;
    // SAFETY: fill in the set they are given.
    unsafe {
        libc::sigemptyset(&mut action.sa_mask);
        // from the background, setting the mode must not stop the process instead
        libc::sigaddset(&mut action.sa_mask, libc::SIGTTOU);
    }
    // SAFETY: the action is the default or `on_end`, which is safe in a signal.
    unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) };
}

/// Runs inside a signal: atomic loads, `sigaction`, `tcsetattr`, `write`, `poll` and `raise`.
extern "C" fn on_end(signal: libc::c_int) {
    // another handler is the signal's now and calls on the one before: the app decides
    if handler_of(signal) != Some(ours()) {
        return;
    }
    // SAFETY: asks who this process is.
    let own = OWNER.load(Ordering::SeqCst) == unsafe { libc::getpid() };
    if own && !ENDING.swap(true, Ordering::SeqCst) {
        for held in &HELD {
            // SAFETY: a filled slot points at a `Held` that is not freed once `ENDING` is set.
            if let Some(held) = unsafe { held.load(Ordering::SeqCst).as_ref() } {
                put_back(held);
            }
        }
    }
    set(signal, libc::SIG_DFL);
    // SAFETY: the default action of each of these ends the process, here and now.
    unsafe { libc::raise(signal) };
    // not for the first process of a container, which the default action does not end
    // SAFETY: ends the process without running anything of it.
    unsafe { libc::_exit(128 + signal) };
}

fn put_back(held: &Held) {
    held.gate.close();
    // the mode is the other program's now: only the screen is left to give back
    if held.screen_only.load(Ordering::SeqCst) {
        write(&held.tty, sequences::LEAVE_SCREEN);
        return;
    }
    // the mode first: it cannot be held up, and a second signal may not leave time. Also
    // when an exit or a panic is putting the terminal back: it may not have come to the mode
    let _ = tcsetattr(&held.tty, OptionalActions::Now, &held.mode);
    if !held.gate.left() {
        write(&held.tty, sequences::CUT);
        write(&held.tty, held.gate.owed());
        write(&held.tty, sequences::EXIT);
    }
}

fn write(tty: &File, mut bytes: &[u8]) {
    let mut tries = 0;
    while !bytes.is_empty() && tries < TRIES {
        match rustix::io::write(tty, bytes) {
            Ok(n @ 1..) => bytes = &bytes[n..],
            // full, or another thread's write is under way
            Err(Errno::INTR | Errno::AGAIN) => {
                tries += 1;
                let _ = poll(&mut [], Some(&Timespec { tv_sec: 0, tv_nsec: 1_000_000 }));
            }
            // the terminal is gone
            _ => return,
        }
    }
}
