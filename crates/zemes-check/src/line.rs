//! One connection, and memory that came over it.

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::mm::{MapFlags, ProtFlags};
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, SocketAddrUnix, SocketFlags, SocketType,
};

use crate::wire::{self, Said};

#[derive(Debug)]
pub struct Line(OwnedFd);

#[derive(Debug)]
pub enum Got {
    Said(Said),
    /// Nothing came in time.
    Nothing,
    HungUp,
}

/// How [`Line::send`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Yes,
    Full,
    HungUp,
}

impl Line {
    pub fn connect(path: &Path) -> io::Result<Self> {
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        let socket =
            rustix::net::socket_with(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None)?;
        let address = SocketAddrUnix::new(path)?;
        let end = Instant::now() + Duration::from_secs(1);
        // a full queue of callers says so instead of making this one wait
        while let Err(e) = rustix::net::connect(&socket, &address) {
            if e != Errno::AGAIN || Instant::now() > end {
                return Err(e.into());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(Self(socket))
    }

    pub fn from_descriptor(fd: OwnedFd) -> Self {
        Self(fd)
    }

    /// The user the other side runs as.
    pub fn peer(&self) -> io::Result<u32> {
        Ok(rustix::net::sockopt::socket_peercred(&self.0)?.uid.as_raw())
    }

    pub fn send(&self, message: &[u8]) -> Sent {
        self.send_with(message, &[])
    }

    pub fn send_with(&self, message: &[u8], attached: &[BorrowedFd<'_>]) -> Sent {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(8))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !attached.is_empty() {
            assert!(control.push(SendAncillaryMessage::ScmRights(attached)));
        }
        let flags = SendFlags::NOSIGNAL | SendFlags::DONTWAIT;
        match rustix::net::sendmsg(&self.0, &[IoSlice::new(message)], &mut control, flags) {
            Ok(_) => Sent::Yes,
            Err(Errno::AGAIN) => Sent::Full,
            Err(_) => Sent::HungUp,
        }
    }

    /// The next message, waited for as long as `limit`. An error is a message that breaks §4.
    pub fn next(&self, limit: Duration) -> Result<Got, String> {
        let limit = Timespec {
            tv_sec: limit.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: limit.subsec_nanos().into(),
        };
        let mut waiting = [PollFd::new(&self.0, PollFlags::IN)];
        if poll(&mut waiting, Some(&limit)) == Ok(0) {
            return Ok(Got::Nothing);
        }
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(16))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut bytes = [0; 8192];
        let flags = RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT;
        let mut parts = [IoSliceMut::new(&mut bytes)];
        let len = match rustix::net::recvmsg(&self.0, &mut parts, &mut control, flags) {
            Ok(got) => got.bytes,
            Err(Errno::AGAIN | Errno::INTR) => return Ok(Got::Nothing),
            Err(_) => return Ok(Got::HungUp),
        };
        let mut attached = Vec::new();
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = message {
                attached.extend(fds);
            }
        }
        if len == 0 {
            return Ok(Got::HungUp);
        }
        wire::read(&bytes[..len], attached).map(Got::Said)
    }
}

impl AsFd for Line {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// A buffer of the terminal's, mapped for reading and writing.
#[derive(Debug)]
pub struct Mapped {
    start: NonNull<u8>,
    len: usize,
}

// SAFETY: the mapping is this value's alone.
unsafe impl Send for Mapped {}

impl Mapped {
    /// `fd` is at least `len` bytes long and sealed against becoming shorter.
    pub fn new(fd: &OwnedFd, len: usize) -> io::Result<Self> {
        let access = ProtFlags::READ | ProtFlags::WRITE;
        // SAFETY: a new mapping at an address the kernel picks: no memory in use changes.
        let start = unsafe {
            rustix::mm::mmap(std::ptr::null_mut(), len, access, MapFlags::SHARED, fd, 0)?
        };
        let start = NonNull::new(start.cast()).ok_or(io::ErrorKind::Other)?;
        Ok(Self { start, len })
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: `len` mapped bytes, sealed to stay, borrowed exclusively from their one owner.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`; what borrowed from it is gone.
        let _ = unsafe { rustix::mm::munmap(self.start.as_ptr().cast(), self.len) };
    }
}
