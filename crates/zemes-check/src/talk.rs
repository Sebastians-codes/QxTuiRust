//! A program's side of a connection, as far as the checks need one.

use std::collections::VecDeque;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use crate::line::{Got, Line, Mapped, Sent};
use crate::tty::Address;
use crate::wire::{self, Buffers, ELSEWHERE, Hello, Picture, Said};

/// How long the terminal has for whatever it must answer.
pub const SOON: Duration = Duration::from_secs(2);

/// Why a check didn't end well.
#[derive(Debug, PartialEq, Eq)]
pub enum No {
    /// A rule is broken.
    Broken(String),
    /// It can't be seen from here.
    Unseen(String),
}

impl From<String> for No {
    fn from(what: String) -> Self {
        Self::Broken(what)
    }
}

impl From<&str> for No {
    fn from(what: &str) -> Self {
        Self::Broken(what.into())
    }
}

pub struct Talk {
    /// The connection that `Move` came over, while pictures go over another one.
    pub first: Option<Line>,
    pub line: Line,
    pub hello: Hello,
    /// What came while something else was waited for.
    heard: VecDeque<Said>,
}

/// A picture's buffers.
pub struct Ring {
    pub id: u32,
    pub generation: u32,
    pub made: Buffers,
    /// Nothing for memory of a card that the processor doesn't get at.
    pub memory: Vec<Option<Mapped>>,
    /// Which of them are this side's to write to.
    pub mine: Vec<bool>,
    /// The frame that was last sent in each.
    frames: Vec<u64>,
    pub frame: u64,
}

pub enum Answer {
    Ring(Ring),
    Refused(u32),
}

impl Talk {
    /// Connects, says `Hello` with these features and follows a `Move`.
    pub fn open(to: &Address, features: u32) -> Result<Self, No> {
        let line = Line::connect(&to.path).map_err(|e| format!("connecting: {e}"))?;
        let hello = greet(&line, &wire::hello(1, features, &to.token))?;
        if hello.features & ELSEWHERE == 0 {
            return Ok(Self { first: None, line, hello, heard: VecDeque::new() });
        }
        let end = Instant::now() + Duration::from_secs(4);
        let mut hidden = false;
        loop {
            match line.next(end.saturating_duration_since(Instant::now()))? {
                Got::Said(Said::Move(fd)) => {
                    let moved = Line::from_descriptor(fd);
                    let hello = expect_hello(&moved)?;
                    if moved.send(&wire::hello(1, features, &[b'0'; 32])) != Sent::Yes {
                        return Err("the moved connection takes no Hello".into());
                    }
                    let first = Some(line);
                    return Ok(Self { first, line: moved, hello, heard: VecDeque::new() });
                }
                Got::Said(Said::Hidden(0)) => hidden = true,
                Got::Said(Said::Unknown(_)) => {}
                Got::Said(Said::End { why, .. }) => {
                    return Err(No::Unseen(format!("the terminal takes no pictures: End {why}")));
                }
                Got::Said(other) => return Err(format!("instead of Move came {other:?}").into()),
                Got::Nothing if hidden => {
                    return Err(No::Unseen("nobody looks at this screen: Hidden 0".into()));
                }
                Got::Nothing => return Err("no Move, no Hidden 0 and no End in 4 s".into()),
                Got::HungUp => return Err("it hung up instead of sending Move".into()),
            }
        }
    }

    pub fn say(&self, message: &[u8]) -> Result<(), String> {
        self.say_with(message, &[])
    }

    pub fn say_with(&self, message: &[u8], attached: &[BorrowedFd<'_>]) -> Result<(), String> {
        match self.line.send_with(message, attached) {
            Sent::Yes => Ok(()),
            Sent::Full => Err("the terminal reads nothing".into()),
            // what it said before it hung up tells more
            Sent::HungUp => loop {
                match self.line.next(Duration::ZERO)? {
                    Got::Said(Said::End { why, about }) => return Err(ended(why, about)),
                    Got::Said(_) => {}
                    Got::Nothing | Got::HungUp => return Err("the terminal hung up".into()),
                }
            },
        }
    }

    /// The first thing heard that `pick` takes; the rest is kept for later. `None` when it
    /// hasn't come within `limit`.
    pub fn find<T>(
        &mut self,
        limit: Duration,
        mut pick: impl FnMut(Said) -> Result<T, Said>,
    ) -> Result<Option<T>, String> {
        for _ in 0..self.heard.len() {
            let Some(said) = self.heard.pop_front() else { break };
            match pick(said) {
                Ok(found) => return Ok(Some(found)),
                Err(said) => self.heard.push_back(said),
            }
        }
        let end = Instant::now() + limit;
        loop {
            match self.line.next(end.saturating_duration_since(Instant::now()))? {
                Got::Said(Said::End { why, about }) => return Err(ended(why, about)),
                Got::Said(said) => match pick(said) {
                    Ok(found) => return Ok(Some(found)),
                    Err(said) => self.heard.push_back(said),
                },
                Got::Nothing if Instant::now() >= end => return Ok(None),
                Got::Nothing => {}
                Got::HungUp => return Err("the terminal hung up".into()),
            }
        }
    }

    /// The terminal's answer to `Picture`.
    pub fn answer(&mut self, id: u32, generation: u32) -> Result<Answer, String> {
        let answer = self.find(SOON, |said| match said {
            Said::Buffers(b) if (b.id, b.generation) == (id, generation) => Ok(Ok(b)),
            Said::Refused { id: i, generation: g, why } if (i, g) == (id, generation) => {
                Ok(Err(why))
            }
            other => Err(other),
        })?;
        match answer {
            None => Err(format!("Picture {id}, generation {generation}: no answer in 2 s")),
            Some(Err(why)) => Ok(Answer::Refused(why)),
            Some(Ok(made)) => Ring::new(made).map(Answer::Ring),
        }
    }

    pub fn ask(&mut self, want: &Picture) -> Result<Answer, String> {
        self.say(&want.message())?;
        self.answer(want.id, want.generation)
    }

    /// Buffers for a picture that no terminal has a reason to refuse.
    pub fn ring(&mut self, want: &Picture) -> Result<Ring, String> {
        match self.ask(want)? {
            Answer::Ring(ring) => Ok(ring),
            Answer::Refused(why) => {
                Err(format!("{} by {} was refused: {why}", want.width, want.height))
            }
        }
    }

    /// Takes in every `Free` for `ring`. Gives how many frames were passed over.
    pub fn take_back(&mut self, ring: &mut Ring, limit: Duration) -> Result<u32, String> {
        let (mut passed, mut left) = (0, limit);
        let end = Instant::now() + limit;
        while let Some(over) = self.take_one(ring, left)? {
            passed += u32::from(over);
            left = end.saturating_duration_since(Instant::now());
            if ring.mine.iter().all(|mine| *mine) {
                break;
            }
        }
        Ok(passed)
    }

    /// Fills a free buffer with one colour and says it is ready. Gives the frame's number.
    pub fn show(&mut self, ring: &mut Ring, color: [u8; 3]) -> Result<u64, String> {
        let buffer = self.free(ring)?;
        ring.fill(buffer, color);
        self.ready(ring, buffer)
    }

    pub fn free(&mut self, ring: &mut Ring) -> Result<usize, String> {
        let end = Instant::now() + SOON;
        loop {
            if let Some(buffer) = ring.mine.iter().position(|mine| *mine) {
                return Ok(buffer);
            }
            if Instant::now() > end {
                return Err("no buffer came back within 2 s".into());
            }
            self.take_one(ring, SOON)?;
        }
    }

    /// Waits for a `Free` for `ring`. Gives whether its frame was passed over.
    fn take_one(&mut self, ring: &mut Ring, limit: Duration) -> Result<Option<bool>, String> {
        let free = self.find(limit, |said| match said {
            Said::Free { id, generation, buffer, passed_over, frame }
                if (id, generation) == (ring.id, ring.generation) =>
            {
                Ok((buffer as usize, passed_over, frame))
            }
            other => Err(other),
        })?;
        let Some((buffer, passed_over, frame)) = free else { return Ok(None) };
        match ring.mine.get(buffer) {
            None => return Err(format!("Free for buffer {buffer}, which there isn't")),
            Some(true) => return Err(format!("Free for buffer {buffer}, which was free")),
            Some(false) => ring.mine[buffer] = true,
        }
        let sent = ring.frames[buffer];
        if frame != sent {
            return Err(format!("Free for buffer {buffer} says frame {frame}, it had {sent}"));
        }
        Ok(Some(passed_over))
    }

    pub fn ready(&mut self, ring: &mut Ring, buffer: usize) -> Result<u64, String> {
        self.ready_in(ring, buffer, &[])
    }

    /// The same for a frame of which only `parts` changed.
    pub fn ready_in(
        &mut self,
        ring: &mut Ring,
        buffer: usize,
        parts: &[[u32; 4]],
    ) -> Result<u64, String> {
        let ready = ring.next(buffer, parts);
        self.say(&ready)?;
        Ok(ring.frame)
    }

    /// The same for a frame that is done when `fence` says so.
    pub fn ready_after(
        &mut self,
        ring: &mut Ring,
        buffer: usize,
        fence: impl AsFd,
    ) -> Result<u64, String> {
        let ready = wire::fenced(ring.next(buffer, &[]));
        self.say_with(&ready, &[fence.as_fd()])?;
        Ok(ring.frame)
    }

    /// Waits until the terminal says frame `frame` or a later one was shown. Gives when, and
    /// the refresh.
    pub fn shown(&mut self, picture: u32, frame: u64) -> Result<Option<(u64, u32)>, String> {
        self.find(SOON, |said| match said {
            Said::Next { id, frame: f, at, refresh } if id == picture && f >= frame => {
                Ok((at, refresh))
            }
            other => Err(other),
        })
    }

    /// Whether the connection still works: a picture is asked for and answered.
    pub fn works(&mut self, id: u32) -> Result<(), String> {
        self.ring(&Picture::new(id, u32::MAX, 4, 4))?;
        self.say(&wire::drop(id))
    }
}

impl Ring {
    /// Checks everything the messages promise about the buffers.
    pub fn new(made: Buffers) -> Result<Self, String> {
        use rustix::fs::SealFlags;
        let count = made.memory.len();
        if count > 8 {
            return Err(format!("{count} buffers"));
        }
        if made.kind == 2 && count < 2 {
            return Err("one buffer alone, which the card would draw into while it is shown".into());
        }
        if made.stride < made.width.saturating_mul(4) {
            return Err(format!("a stride of {} for {} pixels", made.stride, made.width));
        }
        let needed = made.offset
            + u64::from(made.stride) * u64::from(made.height.max(1) - 1)
            + u64::from(made.width) * 4;
        if made.size < needed {
            return Err(format!("buffers of {} bytes for {needed}", made.size));
        }
        let mut memory = Vec::new();
        for fd in &made.memory {
            let len = rustix::fs::fstat(fd).map_err(|e| e.to_string())?.st_size;
            if u64::try_from(len).unwrap_or(0) < made.size {
                return Err(format!("a buffer of {len} bytes that should have {}", made.size));
            }
            if made.kind == 1 && made.flags & 1 == 0 {
                let all = SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL;
                let seals = rustix::fs::fcntl_get_seals(fd).map_err(|e| format!("seals: {e}"))?;
                if !seals.contains(all) {
                    return Err(format!("the buffers are sealed with {seals:?} only"));
                }
            }
            let mapped = Mapped::new(fd, made.size as usize);
            if made.kind == 2 {
                on_a_card(fd)?;
                memory.push(mapped.ok());
            } else {
                memory.push(Some(mapped.map_err(|e| format!("mapping: {e}"))?));
            }
        }
        let (id, generation) = (made.id, made.generation);
        let (mine, frames) = (vec![true; count], vec![0; count]);
        Ok(Self { id, generation, made, memory, mine, frames, frame: 0 })
    }

    /// The next frame's `Ready`, in `buffer`.
    fn next(&mut self, buffer: usize, parts: &[[u32; 4]]) -> Vec<u8> {
        self.frame += 1;
        (self.mine[buffer], self.frames[buffer]) = (false, self.frame);
        wire::ready(self.id, self.generation, buffer as u32, self.frame, parts)
    }

    /// Row `y` of a buffer: four bytes a pixel. Empty where the processor doesn't get at it.
    pub fn row(&mut self, buffer: usize, y: u32) -> &mut [u8] {
        let at = self.made.offset as usize + self.made.stride as usize * y as usize;
        let Some(memory) = &mut self.memory[buffer] else { return &mut [] };
        &mut memory.bytes_mut()[at..][..self.made.width as usize * 4]
    }

    /// `color` is red, green, blue.
    pub fn fill(&mut self, buffer: usize, [r, g, b]: [u8; 3]) {
        for y in 0..self.made.height {
            self.row(buffer, y).as_chunks_mut::<4>().0.iter_mut().for_each(|p| {
                p.copy_from_slice(&[b, g, r, 255]);
            });
        }
    }
}

/// Whether a descriptor is memory of the kind graphics cards share.
fn on_a_card(fd: &OwnedFd) -> Result<(), String> {
    let link = format!("/proc/self/fd/{}", fd.as_raw_fd());
    let what = std::fs::read_link(link).map_err(|e| e.to_string())?;
    match what.to_string_lossy() {
        name if name.starts_with("/dmabuf:") => Ok(()),
        name => Err(format!("a buffer that is no dma-buf but {name}")),
    }
}

pub fn ended(why: u32, about: u32) -> String {
    format!("the terminal said End {why} about message {about:#x}")
}

pub fn greet(line: &Line, hello: &[u8]) -> Result<Hello, String> {
    if line.send(hello) != Sent::Yes {
        return Err("the terminal takes no Hello".into());
    }
    expect_hello(line)
}

fn expect_hello(line: &Line) -> Result<Hello, String> {
    match line.next(Duration::from_secs(1))? {
        Got::Said(Said::Hello(hello)) if hello.version == 1 => Ok(hello),
        Got::Said(Said::Hello(hello)) => Err(format!("version {} for 1", hello.version)),
        Got::Said(Said::End { why, about }) => Err(ended(why, about)),
        Got::Said(other) => Err(format!("before Hello came {other:?}")),
        Got::Nothing => Err("no Hello within a second".into()),
        Got::HungUp => Err("the terminal hung up before Hello".into()),
    }
}

/// Reads on until the terminal hangs up. Gives the reason, 0 where it gave none.
pub fn end_of(line: &Line) -> Result<u32, String> {
    let end = Instant::now() + SOON;
    let mut reason = 0;
    while Instant::now() < end {
        match line.next(Duration::from_millis(100))? {
            Got::Said(Said::End { why, .. }) => reason = why,
            Got::Said(_) | Got::Nothing => {}
            Got::HungUp => return Ok(reason),
        }
    }
    Err(match reason {
        0 => "no End, and the connection stays open".into(),
        why => format!("End {why}, but the connection stays open"),
    })
}
