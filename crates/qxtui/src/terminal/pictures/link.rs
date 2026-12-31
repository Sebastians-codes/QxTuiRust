//! The connection to a terminal that has Zemes: one thread reads what the terminal says, for
//! as long as any of its connections is open. What goes the other way is sent by whoever has
//! it to say.

use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::message::{
    self, AMONG, CARD, CELL_SIZE, CELLS, DRAW, ELSEWHERE, FAINT, FENCE, GLIDE, LONGEST, MASK,
    OLDEST, OVER, PACE, SHAPES, Said, TEXT, Token, VERSION,
};
use super::packets::{Got, Packets, Sent};
use super::state::cells::Over;
use super::state::{Does, State};
use super::{GRACE, Shared};
use crate::Size;
use crate::terminal::wake::Wake;

/// How long the terminal has for each of its answers before pictures go another way.
const ANSWER: Duration = Duration::from_secs(1);

/// Where the terminal takes connections, and the word that says which screen this is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    token: Token,
    path: PathBuf,
}

impl Address {
    /// Reads `1;<token>;unix:<path>`; `None` for anything this side can't follow.
    pub fn read(value: &[u8]) -> Option<Self> {
        let mut parts = std::str::from_utf8(value).ok()?.splitn(3, ';');
        let version: u16 = parts.next()?.parse().ok()?;
        let token: Token = parts.next()?.as_bytes().try_into().ok()?;
        let path = parts.next()?.strip_prefix("unix:")?;
        let hex = token.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        (version >= OLDEST && hex && path.starts_with('/'))
            .then(|| Self { token, path: path.into() })
    }
}

struct Talk<'a> {
    shared: &'a Arc<Shared>,
    /// Which of the state's links this is: a later one has taken its place when they differ.
    session: u32,
    first: Arc<Packets>,
    /// Others ask the terminal for buffers, and this thread watches how long it takes.
    asked: Wake,
    /// The connection the last `Move` brought.
    moved: Option<Arc<Packets>>,
    /// Pictures only go over a moved connection.
    elsewhere: bool,
    /// When the terminal has taken too long over what it owes now.
    due: Option<Instant>,
    /// When other ways are used for now, while this one is still being opened.
    grace: Option<Instant>,
}

/// Connects to `address` and passes on what the terminal says until it hangs up.
pub fn follow(shared: &Arc<Shared>, address: &Address, session: u32) {
    if let (Ok(first), Ok(asked)) = (Packets::connect(&address.path), Wake::new()) {
        let now = Instant::now();
        let talk = Talk {
            shared,
            session,
            first: Arc::new(first),
            asked,
            moved: None,
            elsewhere: false,
            due: Some(now + ANSWER),
            grace: Some(now + GRACE),
        };
        talk.run(&address.token);
    }
    shared.with(|state| state.link_failed(session));
}

impl Talk<'_> {
    fn run(mut self, token: &Token) {
        let asked = self.asked.waker();
        if !self.shared.with(|state| state.link_opened(self.session, &self.first, asked))
            || self.first.send(&message::hello(token), &[]) != Sent::Yes
        {
            return;
        }
        let mut read = [0; LONGEST];
        let mut attached = Vec::new();
        loop {
            // the moved one first: what it said was said before the word about its end
            if let Some(moved) = self.moved.clone()
                && !self.read(&moved, &mut read, &mut attached)
            {
                // the first one says what comes now
                self.moved = None;
                self.due = Some(Instant::now() + ANSWER);
                self.shared.with(|state| {
                    state.link_between(self.session);
                    state.cells_go_first(self.session);
                });
            }
            let first = self.first.clone();
            if !self.read(&first, &mut read, &mut attached) {
                break;
            }
            let now = Instant::now();
            let limit = self.shared.clone().with(|state| {
                #[cfg(test)]
                {
                    state.looks += 1;
                }
                if !state.is_link(self.session) {
                    return Err(());
                }
                if self.grace.is_some_and(|at| at <= now) {
                    self.grace = None;
                    state.settle();
                }
                if self.due.is_some_and(|at| at <= now) {
                    self.due = None;
                    state.link_silent(self.session);
                    if self.moved.is_some() {
                        state.cells_go_first(self.session);
                    }
                    if self.moved.is_none() && !self.elsewhere {
                        return Err(()); // it never even said hello
                    }
                }
                Ok([self.due, self.grace, state.overdue(now, ANSWER)].into_iter().flatten().min())
            });
            let Ok(limit) = limit else { break };
            let limit = limit.map(|at| at.saturating_duration_since(now));
            let moved = self.moved.as_ref().map(|moved| moved.as_fd());
            self.asked.wait([Some(self.first.as_fd()), moved], limit);
        }
        self.first.hang_up();
        if let Some(moved) = &self.moved {
            moved.hang_up();
        }
    }

    /// Takes in all that has come over one connection. False when it is over.
    fn read(&mut self, from: &Packets, into: &mut [u8], attached: &mut Vec<OwnedFd>) -> bool {
        loop {
            attached.clear();
            match from.receive(into, attached) {
                Got::Nothing => return true,
                Got::Over => return false,
                Got::Cut => {} // nothing of this version is so long
                Got::Message(n) => {
                    if let Some(said) = message::read(&into[..n], attached.len())
                        && !self.take(from, &said, attached)
                    {
                        return false;
                    }
                }
            }
        }
    }

    fn take(&mut self, from: &Packets, said: &Said, attached: &mut Vec<OwnedFd>) -> bool {
        let on_first = std::ptr::eq(from, &raw const *self.first);
        let shared = self.shared.clone();
        shared
            .with(|state| state.is_link(self.session) && self.told(state, on_first, said, attached))
    }

    fn told(
        &mut self,
        state: &mut State,
        on_first: bool,
        said: &Said,
        attached: &mut Vec<OwnedFd>,
    ) -> bool {
        match *said {
            Said::Hello { version, .. } if !(OLDEST..=VERSION).contains(&version) => return false,
            Said::Hello { version, features, width, height, card, .. } => {
                let cells = features & CELLS != 0;
                let shapes = cells && features & SHAPES != 0;
                let glides = shapes && features & GLIDE != 0;
                let drawings = shapes && features & DRAW != 0;
                let texts = shapes && features & TEXT != 0;
                // both are laid out by a cell's size, so they take the word about that too
                let sized = shapes && features & CELL_SIZE != 0;
                let masks = sized && features & MASK != 0;
                let overs = sized && features & OVER != 0;
                let among = shapes && features & AMONG != 0;
                if on_first {
                    state.cells_offered(self.session, cells);
                    state.cells_shapes(self.session, shapes);
                    state.cells_drawings(self.session, drawings);
                    state.cells_version(self.session, version, on_first);
                    state.cells_texts(self.session, texts);
                    state.cells_glides(self.session, glides);
                    state.cells_masks(self.session, masks);
                    state.cells_overs(self.session, overs);
                    state.cells_among(self.session, among);
                }
                if on_first && features & ELSEWHERE != 0 {
                    self.elsewhere = true;
                    self.due = Some(Instant::now() + ANSWER); // for Move, Hidden or End
                    return true;
                }
                let over = if on_first { &self.first } else { self.moved.as_ref().expect("read") };
                if !on_first && over.send(&message::hello(&[b'0'; 32]), &[]) != Sent::Yes {
                    return false;
                }
                let does = Does {
                    longest: Size::new(width.min(1 << 16) as i32, height.min(1 << 16) as i32),
                    paced: features & PACE != 0,
                    cards: features & CARD != 0,
                    fences: features & FENCE != 0,
                    dims: features & FAINT != 0,
                    card,
                };
                state.link_ready(self.session, over, does);
                if !on_first {
                    let over = if cells { Over::To(over.clone()) } else { Over::Lacking };
                    state.cells_go(self.session, over);
                    state.cells_shapes(self.session, shapes);
                    state.cells_drawings(self.session, drawings);
                    state.cells_version(self.session, version, on_first);
                    state.cells_texts(self.session, texts);
                    state.cells_glides(self.session, glides);
                    state.cells_masks(self.session, masks);
                    state.cells_overs(self.session, overs);
                    state.cells_among(self.session, among);
                }
                (self.due, self.grace) = (None, None);
            }
            Said::Move => {
                let Some(fd) = attached.pop() else { return true };
                let Ok(moved) = Packets::from_descriptor(fd) else { return true };
                if let Some(before) = self.moved.replace(Arc::new(moved)) {
                    before.hang_up();
                }
                // whatever its hello said, only the word on the first one brings the next
                self.elsewhere = true;
                state.link_between(self.session);
                state.cells_go(self.session, Over::Nowhere);
                self.due = Some(Instant::now() + ANSWER);
            }
            // the one frames go over says it: after a move the first connection says nothing
            Said::Cell { width, height } if !on_first || self.moved.is_none() => {
                state.cells_sized(self.session, width, height);
            }
            Said::Cell { .. } => {}
            Said::Hidden(0) if on_first => {
                // it says so instead of moving
                (self.due, self.grace) = (None, None);
                if self.elsewhere {
                    state.nobody_looks(self.session);
                } else {
                    state.hidden(0);
                }
            }
            Said::Hidden(picture) => state.hidden(picture),
            // picture 0 is the screen itself
            Said::Buffers(ring) if ring.picture == 0 => state.cells_came(&ring, attached),
            Said::Refused { picture: 0, generation, why } => state.cells_refused(generation, why),
            Said::Gone { picture: 0, generation } => state.cells_gone(generation),
            Said::Free { picture: 0, generation, buffer, frame } => {
                state.cells_freed(generation, buffer, frame);
            }
            Said::Buffers(ring) => state.buffers_came(&ring, attached),
            Said::Refused { picture, generation, why } => state.refused(picture, generation, why),
            Said::Gone { picture, generation } => state.gone(picture, generation),
            Said::Free { picture, generation, buffer, .. } => {
                state.freed(picture, generation, buffer);
            }
            Said::Next { picture, frame, at, refresh, lead } => {
                state.next(picture, frame, at, refresh, lead);
            }
            Said::End(_) => return false,
            Said::Unknown => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_read_or_left_alone() {
        let token = "0f1e2d3c4b5a69788796a5b4c3d2e1f0";
        let good = Address::read(format!("1;{token};unix:/run/a;b").as_bytes()).unwrap();
        assert_eq!((&good.token[..], good.path), (token.as_bytes(), "/run/a;b".into()));
        // a later version speaks this one too
        assert!(Address::read(format!("7;{token};unix:/run/a").as_bytes()).is_some());
        for bad in [
            format!("0;{token};unix:/run/a"),
            format!("1;{token};tcp:host"),
            format!("1;{token};unix:relative"),
            format!("1;{token}"),
            format!("1;{};unix:/run/a", token.to_uppercase()),
            "1;abc;unix:/run/a".into(),
            String::new(),
        ] {
            assert_eq!(Address::read(bad.as_bytes()), None, "{bad}");
        }
    }
}
