//! How another thread ends a terminal's wait: a byte in a pipe that the wait polls beside the
//! input.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{FdFlags, fcntl_setfd};

/// Ends the current wait of its terminal, or the next one at once. Any thread.
#[derive(Clone, Debug)]
pub struct Waker(Arc<Sender>);

#[derive(Debug)]
struct Sender {
    /// A byte is in the pipe or about to be: there is at most one, so writing never blocks.
    pending: AtomicBool,
    pipe: OwnedFd,
}

impl Waker {
    pub fn wake(&self) {
        if !self.0.pending.swap(true, Ordering::SeqCst) {
            // the read end lives as long as the terminal; after it there is nobody to wake
            let _ = rustix::io::write(&self.0.pipe, &[1]);
        }
    }
}

/// The waiting side.
pub(super) struct Wake {
    pipe: OwnedFd,
    waker: Waker,
}

impl Wake {
    pub(super) fn new() -> io::Result<Self> {
        let (read, write) = rustix::pipe::pipe()?;
        fcntl_setfd(&read, FdFlags::CLOEXEC)?;
        fcntl_setfd(&write, FdFlags::CLOEXEC)?;
        let sender = Sender { pending: AtomicBool::new(false), pipe: write };
        Ok(Self { pipe: read, waker: Waker(Arc::new(sender)) })
    }

    pub(super) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Sleeps until a wake, until one of `others` can be read, or until `limit` passes. A
    /// signal ends the wait too.
    /// Says which of `others` have something to read, or have ended.
    pub(super) fn wait(
        &self,
        others: [Option<BorrowedFd<'_>>; 2],
        limit: Option<Duration>,
    ) -> [bool; 2] {
        let limit = limit.map(|limit| Timespec {
            tv_sec: limit.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: limit.subsec_nanos().into(),
        });
        let wake = self.pipe.as_fd();
        let mut fds = [wake; 3].map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN));
        let mut n = 1;
        for other in others.into_iter().flatten() {
            fds[n] = PollFd::from_borrowed_fd(other, PollFlags::IN);
            n += 1;
        }
        let mut ready = [false; 2];
        if poll(&mut fds[..n], limit.as_ref()).is_err() {
            return ready;
        }
        let mut answered = fds[1..n].iter().map(has_input);
        for (ready, other) in ready.iter_mut().zip(others) {
            *ready = other.is_some() && answered.next() == Some(true);
        }
        if fds[0].revents().contains(PollFlags::IN) {
            // Read first, forget after: a wake in between writes nothing and is served by
            // this return. The other way round its byte could be read here with the flag left
            // set, and nothing would ever wake again.
            let _ = rustix::io::read(&self.pipe, &mut [0; 16]);
            // a swap, to see what was written before the wake
            self.waker.0.pending.swap(false, Ordering::SeqCst);
        }
        ready
    }
}

/// Input or its end; not an error alone, after which a read might wait.
fn has_input(fd: &PollFd<'_>) -> bool {
    fd.revents().intersects(PollFlags::IN | PollFlags::HUP)
}

/// Whether `fd` has something to read, or has ended, right now.
pub(super) fn readable(fd: BorrowedFd<'_>) -> bool {
    let mut fds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
    let now = Timespec { tv_sec: 0, tv_nsec: 0 };
    poll(&mut fds, Some(&now)).is_ok() && has_input(&fds[0])
}
