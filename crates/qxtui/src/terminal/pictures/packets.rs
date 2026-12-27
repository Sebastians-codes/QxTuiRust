//! A connection that carries whole messages with descriptors beside them (`SOCK_SEQPACKET`).
//! Nothing here waits but [`wait`].

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, Shutdown, SocketAddrUnix, SocketFlags,
    SocketType,
};

/// The most descriptors that go with one message: a ring's buffers.
pub const MAX_ATTACHED: usize = 8;

const FLAGS: SocketFlags = SocketFlags::CLOEXEC.union(SocketFlags::NONBLOCK);

/// One end of a connection.
#[derive(Debug)]
pub struct Packets(OwnedFd);

/// What [`Packets::receive`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    /// A message of this many bytes.
    Message(usize),
    /// A message longer than the room given, or with more than [`MAX_ATTACHED`] descriptors.
    Cut,
    /// None is there yet.
    Nothing,
    /// The other side is gone.
    Over,
}

/// How [`Packets::send`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    Yes,
    /// The other side has not read what was sent before; nothing was sent.
    Full,
    Over,
}

impl Packets {
    pub fn pair() -> io::Result<(Self, Self)> {
        let (a, b) =
            rustix::net::socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, FLAGS, None)?;
        Ok((Self(a), Self(b)))
    }

    /// Connects to who listens at `path`, if that is a program of the same user.
    pub fn connect(path: &Path) -> io::Result<Self> {
        let socket =
            rustix::net::socket_with(AddressFamily::UNIX, SocketType::SEQPACKET, FLAGS, None)?;
        rustix::net::connect(&socket, &SocketAddrUnix::new(path)?)?;
        let peer = rustix::net::sockopt::socket_peercred(&socket)?;
        if peer.uid != rustix::process::geteuid() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self(socket))
    }

    /// The end of a connection that came as a descriptor.
    pub fn from_descriptor(fd: OwnedFd) -> io::Result<Self> {
        rustix::io::ioctl_fionbio(&fd, true)?;
        Ok(Self(fd))
    }

    /// Sends one message, whole or not at all.
    pub fn send(&self, message: &[u8], attached: &[BorrowedFd<'_>]) -> Sent {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_ATTACHED))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !attached.is_empty() && !control.push(SendAncillaryMessage::ScmRights(attached)) {
            return Sent::Over;
        }
        let flags = SendFlags::NOSIGNAL | SendFlags::DONTWAIT;
        loop {
            match rustix::net::sendmsg(&self.0, &[IoSlice::new(message)], &mut control, flags) {
                Ok(_) => return Sent::Yes,
                Err(Errno::INTR) => {}
                Err(e) if e == Errno::AGAIN => return Sent::Full,
                Err(_) => return Sent::Over,
            }
        }
    }

    /// Takes the next message into `into`, its descriptors onto `attached`.
    pub fn receive(&self, into: &mut [u8], attached: &mut Vec<OwnedFd>) -> Got {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_ATTACHED))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let flags = RecvFlags::CMSG_CLOEXEC | RecvFlags::DONTWAIT;
        let got = loop {
            let mut parts = [IoSliceMut::new(into)];
            match rustix::net::recvmsg(&self.0, &mut parts, &mut control, flags) {
                Ok(got) => break got,
                Err(Errno::INTR) => {}
                Err(e) if e == Errno::AGAIN => return Got::Nothing,
                Err(_) => return Got::Over,
            }
        };
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = message {
                attached.extend(fds);
            }
        }
        if got.bytes == 0 {
            return Got::Over;
        }
        if got.flags.intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC) {
            return Got::Cut;
        }
        Got::Message(got.bytes)
    }

    /// Ends the connection for both sides, whoever else holds a copy of this end.
    pub fn hang_up(&self) {
        let _ = rustix::net::shutdown(&self.0, Shutdown::Both);
    }
}

impl AsFd for Packets {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// Sleeps until one of two connections has something to say or `limit` passes. `false` when it
/// passed.
pub fn wait(first: &Packets, second: Option<&Packets>, limit: Option<Duration>) -> bool {
    let limit = limit.map(|limit| Timespec {
        tv_sec: limit.as_secs().try_into().unwrap_or(i64::MAX),
        tv_nsec: limit.subsec_nanos().into(),
    });
    let second = second.unwrap_or(first);
    let mut fds = [first, second].map(|p| PollFd::new(p, PollFlags::IN));
    !matches!(poll(&mut fds, limit.as_ref()), Ok(0))
}
