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

/// What a descriptor polled for input has to say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Answer {
    #[default]
    Nothing,
    /// Input or its end.
    Input,
    /// An error alone, after which a read might wait, or no descriptor at all. Every further
    /// poll answers the same at once: it must not be polled again.
    Broken,
}

/// The waiting side.
pub(crate) struct Wake {
    pipe: OwnedFd,
    waker: Waker,
}

impl Wake {
    pub(crate) fn new() -> io::Result<Self> {
        let (read, write) = rustix::pipe::pipe()?;
        fcntl_setfd(&read, FdFlags::CLOEXEC)?;
        fcntl_setfd(&write, FdFlags::CLOEXEC)?;
        let sender = Sender { pending: AtomicBool::new(false), pipe: write };
        Ok(Self { pipe: read, waker: Waker(Arc::new(sender)) })
    }

    /// Readable once woken, until a wait has taken note.
    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.pipe.as_fd()
    }

    pub(crate) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Sleeps until a wake, until one of `others` can be read, or until `limit` passes. A
    /// signal ends the wait too.
    /// Says what each of `others` had to say.
    pub(crate) fn wait(
        &self,
        others: [Option<BorrowedFd<'_>>; 2],
        limit: Option<Duration>,
    ) -> [Answer; 2] {
        let limit = limit.map(timespec);
        let wake = self.pipe.as_fd();
        let mut fds = [wake; 3].map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN));
        let mut n = 1;
        for other in others.into_iter().flatten() {
            fds[n] = PollFd::from_borrowed_fd(other, PollFlags::IN);
            n += 1;
        }
        let mut answers = [Answer::Nothing; 2];
        if poll(&mut fds[..n], limit.as_ref()).is_err() {
            return answers;
        }
        let mut polled = fds[1..n].iter().map(answer);
        for (slot, other) in answers.iter_mut().zip(others) {
            if other.is_some() {
                *slot = polled.next().unwrap_or_default();
            }
        }
        if fds[0].revents().contains(PollFlags::IN) {
            // Read first, forget after: a wake in between writes nothing and is served by
            // this return. The other way round its byte could be read here with the flag left
            // set, and nothing would ever wake again.
            let _ = rustix::io::read(&self.pipe, &mut [0; 16]);
            // a swap, to see what was written before the wake
            self.waker.0.pending.swap(false, Ordering::SeqCst);
        }
        answers
    }

    /// Which of `fds` have something to say, their ends and errors with it: their places in
    /// it.
    pub(crate) fn readable(fds: &[BorrowedFd<'_>], limit: Option<Duration>) -> Vec<usize> {
        let limit = limit.map(timespec);
        let mut polled: Vec<PollFd<'_>> =
            fds.iter().map(|fd| PollFd::from_borrowed_fd(*fd, PollFlags::IN)).collect();
        if poll(&mut polled, limit.as_ref()).is_err() {
            return Vec::new();
        }
        let said = polled.iter().enumerate().filter(|(_, fd)| !fd.revents().is_empty());
        said.map(|(at, _)| at).collect()
    }

    /// Sleeps until a wake, until one of `others` has something, or until `limit` passes,
    /// and leaves all of it to be read.
    pub(crate) fn sleep(&self, others: &[BorrowedFd<'_>], limit: Option<Duration>) {
        let mut fds = vec![self.pipe.as_fd()];
        fds.extend_from_slice(others);
        Self::readable(&fds, limit);
    }
}

fn timespec(limit: Duration) -> Timespec {
    Timespec {
        tv_sec: limit.as_secs().try_into().unwrap_or(i64::MAX),
        tv_nsec: limit.subsec_nanos().into(),
    }
}

fn answer(fd: &PollFd<'_>) -> Answer {
    let events = fd.revents();
    if events.intersects(PollFlags::IN | PollFlags::HUP) {
        Answer::Input
    } else if events.intersects(PollFlags::ERR | PollFlags::NVAL) {
        Answer::Broken
    } else {
        Answer::Nothing
    }
}

/// What `fd` has to say right now.
pub(super) fn look(fd: BorrowedFd<'_>) -> Answer {
    let mut fds = [PollFd::from_borrowed_fd(fd, PollFlags::IN)];
    let now = Timespec { tv_sec: 0, tv_nsec: 0 };
    match poll(&mut fds, Some(&now)) {
        Ok(_) => answer(&fds[0]),
        Err(_) => Answer::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The write end of a pipe nobody reads: polled for input it answers an error alone.
    #[test]
    fn an_error_alone_is_broken_and_not_input() {
        let (read, write) = rustix::pipe::pipe().unwrap();
        assert_eq!(look(write.as_fd()), Answer::Nothing);
        drop(read);
        assert_eq!(look(write.as_fd()), Answer::Broken);
        let wake = Wake::new().unwrap();
        assert_eq!(wake.wait([Some(write.as_fd()), None], None), [Answer::Broken, Answer::Nothing]);
    }
}
