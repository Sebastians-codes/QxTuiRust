//! Hearing that the window changed size: SIGWINCH, the one thing here that needs `libc`.
//!
//! The handler only writes a byte into the pipe of each listener, for its wait to see, and
//! calls on whoever handled the signal before. The pipes are made once and never closed, so
//! the handler can never write to a descriptor that has come to mean something else.

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use rustix::fs::{OFlags, fcntl_setfl};
use rustix::io::{FdFlags, fcntl_setfd};

/// Terminals of this process that can listen at once.
const SLOTS: usize = 16;

struct Slot {
    /// Read end, write end.
    pipe: OnceLock<(OwnedFd, OwnedFd)>,
    taken: AtomicBool,
    /// Signals heard, so that asking is a load and not a call into the system.
    heard: AtomicUsize,
}

static LISTENERS: [Slot; SLOTS] = [const { Slot::new() }; SLOTS];

impl Slot {
    const fn new() -> Self {
        Self { pipe: OnceLock::new(), taken: AtomicBool::new(false), heard: AtomicUsize::new(0) }
    }
}

/// The handler from before, and its flags, where the handler can read them.
static BEFORE: AtomicUsize = AtomicUsize::new(libc::SIG_DFL);
static BEFORE_FLAGS: AtomicI32 = AtomicI32::new(0);

struct Installed {
    listeners: usize,
    /// What to put back; `Some` while our handler is, or may still be, called.
    before: Option<libc::sigaction>,
}

static INSTALLED: Mutex<Installed> = Mutex::new(Installed { listeners: 0, before: None });

/// One terminal's ear for resizes.
pub(super) struct Resizes {
    slot: usize,
    seen: usize,
}

impl Resizes {
    pub(super) fn listen() -> io::Result<Self> {
        let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = LISTENERS
            .iter()
            .position(|slot| !slot.taken.load(Ordering::SeqCst))
            .ok_or_else(|| io::Error::other("too many terminals listen for resizes"))?;
        if LISTENERS[slot].pipe.get().is_none() {
            // only ever set under the lock
            let _ = LISTENERS[slot].pipe.set(pipe()?);
        }
        if installed.before.is_none() {
            installed.before = Some(install()?);
        }
        installed.listeners += 1;
        let mut resizes = Self { slot, seen: 0 };
        // what an earlier listener left
        resizes.take();
        LISTENERS[slot].taken.store(true, Ordering::SeqCst);
        Ok(resizes)
    }

    /// Readable once the window has changed size.
    pub(super) fn fd(&self) -> BorrowedFd<'_> {
        match LISTENERS[self.slot].pipe.get() {
            Some((read, _)) => read.as_fd(),
            None => unreachable!("a listener's pipe is made before it"),
        }
    }

    /// Whether the size changed since [`take`](Self::take) was last called.
    pub(super) fn pending(&self) -> bool {
        LISTENERS[self.slot].heard.load(Ordering::SeqCst) != self.seen
    }

    pub(super) fn take(&mut self) -> bool {
        // the pipe first: a signal right after it is counted here and only costs one empty wait
        while matches!(rustix::io::read(self.fd(), &mut [0; 64]), Ok(1..)) {}
        let heard = LISTENERS[self.slot].heard.load(Ordering::SeqCst);
        std::mem::replace(&mut self.seen, heard) != heard
    }
}

impl Drop for Resizes {
    fn drop(&mut self) {
        let mut installed = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
        LISTENERS[self.slot].taken.store(false, Ordering::SeqCst);
        installed.listeners -= 1;
        if installed.listeners == 0
            && let Some(before) = installed.before
            && uninstall(&before)
        {
            installed.before = None;
        }
    }
}

fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let (read, write) = rustix::pipe::pipe()?;
    for end in [&read, &write] {
        fcntl_setfd(end, FdFlags::CLOEXEC)?;
        // a full pipe already says what another byte would
        fcntl_setfl(end, OFlags::NONBLOCK)?;
    }
    Ok((read, write))
}

type Handler = extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void);

fn ours() -> libc::sighandler_t {
    on_resize as Handler as libc::sighandler_t
}

fn current() -> io::Result<libc::sigaction> {
    let mut now = MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: with no new action sigaction only fills in the current one.
    if unsafe { libc::sigaction(libc::SIGWINCH, std::ptr::null(), now.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: it succeeded, so it filled it in.
    Ok(unsafe { now.assume_init() })
}

fn set(action: &libc::sigaction) -> io::Result<()> {
    // SAFETY: the action is one the system gave, or ours, whose handler is safe in a signal.
    if unsafe { libc::sigaction(libc::SIGWINCH, action, std::ptr::null_mut()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Puts our handler in and returns the one it replaced.
fn install() -> io::Result<libc::sigaction> {
    let before = current()?;
    // known to the handler before it can run
    BEFORE_FLAGS.store(before.sa_flags, Ordering::SeqCst);
    BEFORE.store(before.sa_sigaction, Ordering::SeqCst);
    let mut action = before;
    action.sa_sigaction = ours();
    action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
    // SAFETY: fills in the set it is given.
    unsafe { libc::sigemptyset(&mut action.sa_mask) };
    set(&action)?;
    Ok(before)
}

/// Puts `before` back, unless someone has taken the signal since and may call on us.
fn uninstall(before: &libc::sigaction) -> bool {
    current().is_ok_and(|now| now.sa_sigaction == ours()) && set(before).is_ok()
}

fn errno() -> *mut libc::c_int {
    // SAFETY: returns this thread's errno and does nothing else.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::__errno_location()
    }
    // SAFETY: the same.
    #[cfg(not(target_os = "linux"))]
    unsafe {
        libc::__error()
    }
}

/// Runs inside a signal: atomic loads, `write`, and errno left as it was.
extern "C" fn on_resize(
    signal: libc::c_int,
    info: *mut libc::siginfo_t,
    context: *mut libc::c_void,
) {
    let errno = errno();
    // SAFETY: errno points at this thread's, which lives as long as the thread.
    let was = unsafe { *errno };
    for slot in &LISTENERS {
        if slot.taken.load(Ordering::SeqCst)
            && let Some((_, write)) = slot.pipe.get()
        {
            slot.heard.fetch_add(1, Ordering::SeqCst);
            // SAFETY: one byte from a live buffer into a descriptor that is never closed.
            unsafe { libc::write(write.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
        }
    }
    let before = BEFORE.load(Ordering::SeqCst);
    if before != libc::SIG_DFL && before != libc::SIG_IGN && before != ours() {
        if BEFORE_FLAGS.load(Ordering::SeqCst) & libc::SA_SIGINFO != 0 {
            // SAFETY: it was installed with SA_SIGINFO, so it is a handler of this form.
            let call = unsafe { std::mem::transmute::<usize, Handler>(before) };
            call(signal, info, context);
        } else {
            // SAFETY: installed without SA_SIGINFO, so it takes the signal alone.
            let call = unsafe { std::mem::transmute::<usize, extern "C" fn(libc::c_int)>(before) };
            call(signal);
        }
    }
    // SAFETY: as above.
    unsafe { *errno = was };
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::terminal::wake::{Answer, look};
    use std::sync::MutexGuard;

    /// The signal and its handler belong to the whole process: one test at a time.
    pub(in crate::terminal) fn alone() -> MutexGuard<'static, ()> {
        static ALONE: Mutex<()> = Mutex::new(());
        ALONE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(in crate::terminal) fn resize_signal() {
        // SAFETY: raises a signal that is ignored unless handled.
        unsafe { libc::raise(libc::SIGWINCH) };
    }

    #[test]
    fn every_listener_hears_a_resize_and_the_handler_from_before_too() {
        static EARLIER: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn earlier(_: libc::c_int) {
            EARLIER.fetch_add(1, Ordering::SeqCst);
        }
        let _alone = alone();
        let original = current().unwrap();
        let mut theirs = original;
        theirs.sa_sigaction = earlier as extern "C" fn(libc::c_int) as libc::sighandler_t;
        theirs.sa_flags = 0;
        set(&theirs).unwrap();

        let mut one = Resizes::listen().unwrap();
        let mut two = Resizes::listen().unwrap();
        assert!(!one.take() && !two.take());
        // SAFETY: this thread's errno.
        unsafe { *errno() = 77 };
        resize_signal();
        // SAFETY: the same.
        assert_eq!(unsafe { *errno() }, 77);
        assert!(one.pending() && look(one.fd()) == Answer::Input);
        assert!(one.take() && two.take());
        assert!(!one.pending() && !one.take(), "once");
        assert_eq!(EARLIER.load(Ordering::SeqCst), 1);
        assert_ne!(current().unwrap().sa_flags & libc::SA_RESTART, 0);

        drop(one);
        resize_signal();
        assert!(two.take());
        drop(two);
        assert_eq!(current().unwrap().sa_sigaction, theirs.sa_sigaction, "put back");
        set(&original).unwrap();
    }

    #[test]
    fn a_full_pipe_loses_nothing_and_a_new_listener_starts_clean() {
        let _alone = alone();
        let one = Resizes::listen().unwrap();
        // more than any pipe holds
        for _ in 0..100_000 {
            resize_signal();
        }
        drop(one);
        let mut next = Resizes::listen().unwrap();
        assert!(!next.pending() && !next.take() && look(next.fd()) == Answer::Nothing);
    }
}
