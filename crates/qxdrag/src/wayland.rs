//! As much of the Wayland wire protocol as a drag needs, spoken over the socket.

use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

/// The display object every connection starts with.
pub const DISPLAY: u32 = 1;

/// What the registry offers: its number for it, the interface and the newest version.
pub type Global = (u32, String, u32);

pub struct Wayland {
    socket: UnixStream,
    next: u32,
    received: Vec<u8>,
    fds: VecDeque<OwnedFd>,
}

/// One request argument.
pub enum Arg<'a> {
    Uint(u32),
    Int(i32),
    /// Sent as 24.8 fixed point.
    Fixed(i32),
    Str(&'a str),
}

pub struct Event {
    pub object: u32,
    pub opcode: u16,
    body: Vec<u8>,
    at: usize,
}

impl Event {
    pub fn uint(&mut self) -> u32 {
        let word = self.body.get(self.at..self.at + 4);
        self.at += 4;
        word.map_or(0, |w| u32::from_ne_bytes([w[0], w[1], w[2], w[3]]))
    }

    pub fn string(&mut self) -> String {
        let length = self.uint() as usize;
        let text = self.body.get(self.at..self.at + length).unwrap_or_default();
        let text = String::from_utf8_lossy(text.strip_suffix(&[0]).unwrap_or(text)).into_owned();
        self.at += length.next_multiple_of(4);
        text
    }
}

pub fn request(object: u32, opcode: u16, args: &[Arg<'_>]) -> Vec<u8> {
    let mut message = Vec::with_capacity(32);
    message.extend(object.to_ne_bytes());
    message.extend([0; 4]);
    for arg in args {
        match arg {
            Arg::Uint(value) => message.extend(value.to_ne_bytes()),
            Arg::Int(value) => message.extend(value.to_ne_bytes()),
            Arg::Fixed(value) => message.extend((value * 256).to_ne_bytes()),
            Arg::Str(text) => {
                let length = text.len() + 1;
                message.extend((length as u32).to_ne_bytes());
                message.extend(text.as_bytes());
                message.resize(message.len() + length.next_multiple_of(4) - text.len(), 0);
            }
        }
    }
    let head = (message.len() as u32) << 16 | u32::from(opcode);
    message[4..8].copy_from_slice(&head.to_ne_bytes());
    message
}

impl Wayland {
    pub fn connect() -> io::Result<Self> {
        let missing = |name: &str| io::Error::other(format!("{name} is not set"));
        let display =
            std::env::var_os("WAYLAND_DISPLAY").ok_or_else(|| missing("WAYLAND_DISPLAY"))?;
        let mut path = PathBuf::from(display);
        if path.is_relative() {
            let runtime = std::env::var_os("XDG_RUNTIME_DIR");
            path = PathBuf::from(runtime.ok_or_else(|| missing("XDG_RUNTIME_DIR"))?).join(path);
        }
        Ok(Self::over(UnixStream::connect(path)?))
    }

    fn over(socket: UnixStream) -> Self {
        Self { socket, next: 2, received: Vec::new(), fds: VecDeque::new() }
    }

    /// The registry, and the number, interface and version of everything it offers.
    pub fn globals(&mut self) -> io::Result<(u32, Vec<Global>)> {
        let registry = self.id();
        self.send(DISPLAY, 1, &[Arg::Uint(registry)])?;
        let done = self.id();
        self.send(DISPLAY, 0, &[Arg::Uint(done)])?;
        let mut globals = Vec::new();
        loop {
            let mut event = self
                .next(Duration::from_secs(2))?
                .ok_or_else(|| io::Error::other("the compositor doesn't answer"))?;
            if event.object == done {
                return Ok((registry, globals));
            }
            if event.object == registry && event.opcode == 0 {
                let name = event.uint();
                let interface = event.string();
                globals.push((name, interface, event.uint()));
            }
        }
    }

    /// A number for a new object; the compositor wants them used in order.
    pub fn id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }

    pub fn send(&mut self, object: u32, opcode: u16, args: &[Arg<'_>]) -> io::Result<()> {
        self.send_with(object, opcode, args, None)
    }

    pub fn send_with(
        &mut self,
        object: u32,
        opcode: u16,
        args: &[Arg<'_>],
        fd: Option<BorrowedFd<'_>>,
    ) -> io::Result<()> {
        let message = request(object, opcode, args);
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        let fds;
        if let Some(fd) = fd {
            fds = [fd];
            control.push(SendAncillaryMessage::ScmRights(&fds));
        }
        let mut sent = 0;
        while sent < message.len() {
            let slice = [IoSlice::new(&message[sent..])];
            sent += sendmsg(&self.socket, &slice, &mut control, SendFlags::NOSIGNAL)?;
            control.clear();
        }
        Ok(())
    }

    /// The next event, or `None` if none came within `wait`.
    pub fn next(&mut self, wait: Duration) -> io::Result<Option<Event>> {
        loop {
            if let Some(event) = self.parse()? {
                return Ok(Some(event));
            }
            let wait = Timespec::try_from(wait).map_err(io::Error::other)?;
            let mut ready = [PollFd::new(&self.socket, PollFlags::IN)];
            match poll(&mut ready, Some(&wait)) {
                Ok(0) | Err(rustix::io::Errno::INTR) => return Ok(None),
                Ok(_) => self.receive()?,
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn receive(&mut self) -> io::Result<()> {
        let mut bytes = [0; 4096];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(28))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut slice = [IoSliceMut::new(&mut bytes)];
        let got =
            recvmsg(self.socket.as_fd(), &mut slice, &mut control, RecvFlags::CMSG_CLOEXEC)?.bytes;
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = message {
                self.fds.extend(fds);
            }
        }
        if got == 0 {
            return Err(io::Error::other("the compositor hung up"));
        }
        self.received.extend_from_slice(&bytes[..got]);
        Ok(())
    }

    fn parse(&mut self) -> io::Result<Option<Event>> {
        let Some(head) = self.received.get(..8) else { return Ok(None) };
        let object = u32::from_ne_bytes([head[0], head[1], head[2], head[3]]);
        let second = u32::from_ne_bytes([head[4], head[5], head[6], head[7]]);
        let size = (second >> 16) as usize;
        if size < 8 {
            return Err(io::Error::other("a Wayland message with no length"));
        }
        if self.received.len() < size {
            return Ok(None);
        }
        let body = self.received[8..size].to_vec();
        self.received.drain(..size);
        let mut event = Event { object, opcode: second as u16, body, at: 0 };
        if object == DISPLAY && event.opcode == 0 {
            let (at, code) = (event.uint(), event.uint());
            let said = event.string();
            return Err(io::Error::other(format!("Wayland error {code} on object {at}: {said}")));
        }
        Ok(Some(event))
    }

    /// The file descriptor that came with an event that carries one.
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        self.fds.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn a_request_is_laid_out_as_the_wire_wants_it() {
        let message = request(3, 2, &[Arg::Str("abcd"), Arg::Fixed(-1), Arg::Uint(7)]);
        let word = |n: u32| n.to_ne_bytes().to_vec();
        let mut wanted = [word(3), word(28 << 16 | 2), word(5), b"abcd\0\0\0\0".to_vec()].concat();
        wanted.extend([word(-256i32 as u32), word(7)].concat());
        assert_eq!(message, wanted);
    }

    #[test]
    fn events_are_read_whole_however_they_arrive() {
        let (mut far, near) = UnixStream::pair().unwrap();
        let mut wayland = Wayland::over(near);
        let message = request(5, 1, &[Arg::Uint(9), Arg::Str("text/uri-list")]);
        far.write_all(&message[..7]).unwrap();
        assert!(wayland.next(Duration::from_millis(1)).unwrap().is_none());
        far.write_all(&message[7..]).unwrap();
        let mut event = wayland.next(Duration::from_secs(1)).unwrap().unwrap();
        assert_eq!((event.object, event.opcode, event.uint()), (5, 1, 9));
        assert_eq!(event.string(), "text/uri-list");
        wayland.send(DISPLAY, 0, &[Arg::Uint(2)]).unwrap();
        let mut got = [0; 12];
        far.read_exact(&mut got).unwrap();
        assert_eq!(got[..4], DISPLAY.to_ne_bytes());
    }

    #[test]
    fn what_the_compositor_refuses_is_an_error() {
        let (mut far, near) = UnixStream::pair().unwrap();
        let mut wayland = Wayland::over(near);
        far.write_all(&request(DISPLAY, 0, &[Arg::Uint(4), Arg::Uint(1), Arg::Str("bad")]))
            .unwrap();
        let error = wayland.next(Duration::from_secs(1)).err().unwrap();
        assert_eq!(error.to_string(), "Wayland error 1 on object 4: bad");
    }
}
