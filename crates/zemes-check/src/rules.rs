//! The rules, one check after another. A check opens its own connection, so that one that ends
//! badly leaves nothing behind for the next.

use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, eventfd};

use crate::line::{Got, Line, Sent};
use crate::talk::{Answer, No, Ring, SOON, Talk, end_of};
use crate::tty::{Address, Tty};
use crate::wire::{self, AR24, CARD, CELL, Card, ENCODED, FENCE, LINEAR, PACE, Picture, Said};

pub type Found = Result<String, No>;

pub struct Bench {
    pub tty: Tty,
    pub to: Address,
    /// The last picture id given out.
    id: u32,
}

/// Where in the document a check belongs, what it is, and the check.
pub type Check = (&'static str, &'static str, fn(&mut Bench) -> Found);

pub const CHECKS: &[Check] = &[
    ("T1", "the same token for every question on one screen", same_token),
    ("T1", "a token that isn't this screen's is turned away", foreign_token),
    ("T1", "eight connections with one token", many_connections),
    ("T2", "a terminal inside another one doesn't pass the question on", unseen_inner),
    ("T3", "only its user gets at the socket", private_socket),
    ("T4", "nothing is given before Hello", before_hello),
    ("T4", "forty callers that say nothing keep nobody out", silent_callers),
    ("§4.3", "a version neither has, and one only the program has", versions),
    ("§4.2", "the size of a cell is said where it is offered", cell_size),
    ("T6", "a terminal that draws elsewhere says where", elsewhere),
    ("T7", "a screen that ends hangs up", unseen_end),
    ("T10", "messages that can't be read end the connection", unreadable),
    ("§4", "longer and unknown messages are skipped", longer),
    ("T9", "nothing about pace for a program that hasn't PACE", no_pace),
    ("§4.2", "every Picture gets its answer, in order", in_order),
    ("§4.2", "what can't be is refused, with the reason", refusals),
    ("T17", "memory is sealed, long enough and can be mapped", memory),
    ("T27", "no more memory than Hello says, and it comes back", room),
    ("T11", "the newest frame wins", newest_wins),
    ("T12", "at most one buffer is kept", one_kept),
    ("T13", "frames of older buffers are ignored", older_ring),
    ("T13", "the current ring counts while a new one is asked for", ring_meanwhile),
    ("T13", "what can't come from two messages crossing ends the connection", impossible),
    (
        "T14",
        "rectangles outside the picture do no harm (`show`: all of it changes)",
        wild_rectangles,
    ),
    ("T15", "the old frame stands until the new ring has one", unseen_resize),
    ("T23", "Next after a frame was shown", next),
    ("T24", "Hidden when its cells go, Next when they come back", hidden),
    ("T26", "cells before the picture, and the picture before its cells", either_first),
    ("§6", "deleting the placement hides the picture, no more", unplaced),
    ("T8", "a program that reads nothing holds up nobody", deaf),
    ("T16", "a large video doesn't hold up the text", text_meanwhile),
    ("T28", "a program that dies in the middle of a frame", dies),
    ("T25", "a file sent whole", encoded),
    ("T18", "the terminal makes the card's buffers, and says how they lie", card_buffers),
    ("T19", "plain rows for a card that isn't the terminal's own", other_card),
    ("T20", "nothing compressed, and nothing the program didn't list", compressed),
    ("T21", "a frame that is said too early waits for the card", unseen_early),
    ("T22", "a fence that never ends costs only its frame", endless_fence),
    ("T22", "a frame is shown once its fence says it is done", late_fence),
    ("§5.3", "a descriptor that is no fence holds nothing up", no_fence),
];

impl Bench {
    pub fn new(tty: Tty, to: Address) -> Self {
        // apart from those of other programs that ran in this screen
        let id = 0x5A_0000 | (std::process::id() & 0xFF) << 8;
        Self { tty, to, id }
    }

    fn id(&mut self) -> u32 {
        self.id += 1;
        self.id
    }

    fn talk(&self) -> Result<Talk, No> {
        Talk::open(&self.to, PACE)
    }

    /// Cells for picture `id`, in the middle of nothing.
    fn place(&mut self, id: u32) {
        self.tty.place(id, 2, 3, 16, 8);
    }

    /// A small picture whose cells are on the screen.
    fn picture(&mut self, talk: &mut Talk, buffers: u32) -> Result<Ring, No> {
        let id = self.id();
        self.place(id);
        Ok(talk.ring(&Picture { buffers, ..Picture::new(id, 1, 64, 48) })?)
    }

    /// One that was seen: what the rules about pace need. Nobody may be looking.
    fn seen(&mut self, talk: &mut Talk) -> Result<Ring, No> {
        let mut ring = self.picture(talk, 3)?;
        let frame = talk.show(&mut ring, [200, 80, 40])?;
        if talk.shown(ring.id, frame)?.is_some() {
            return Ok(ring);
        }
        let hidden = talk.find(Duration::ZERO, |said| match said {
            Said::Hidden(_) => Ok(()),
            other => Err(other),
        })?;
        Err(match hidden {
            Some(()) => No::Unseen("nobody sees this screen: Hidden".into()),
            None => "a frame in plain sight, and neither Next nor Hidden within 2 s".into(),
        })
    }
}

fn unseen(why: &str) -> Found {
    Err(No::Unseen(why.into()))
}

fn same_token(b: &mut Bench) -> Found {
    match b.tty.address()? {
        Some(again) if again == b.to => Ok(String::new()),
        Some(_) => {
            // a new one each time would do too, as long as the first stays good
            b.talk()?;
            Ok("a new one each time, and the first stays good".into())
        }
        None => Err("asked again, the terminal doesn't speak the protocol".into()),
    }
}

fn foreign_token(b: &mut Bench) -> Found {
    let mut token = b.to.token;
    token[31] = if token[31] == b'0' { b'1' } else { b'0' };
    let line = Line::connect(&b.to.path).map_err(|e| e.to_string())?;
    line.send(&wire::hello(1, PACE, &token));
    match end_of(&line)? {
        1 => Ok(String::new()),
        why => Err(format!("End says {why}, not 1").into()),
    }
}

fn many_connections(b: &mut Bench) -> Found {
    let mut talks = Vec::new();
    for _ in 0..8 {
        talks.push(b.talk()?);
    }
    for talk in &mut talks {
        let id = b.id();
        talk.works(id)?;
    }
    Ok(String::new())
}

fn unseen_inner(_: &mut Bench) -> Found {
    unseen("run this inside tmux or screen: it must say that the terminal doesn't have it")
}

fn private_socket(b: &mut Bench) -> Found {
    let me = rustix::process::geteuid().as_raw();
    let path = std::fs::canonicalize(&b.to.path).map_err(|e| e.to_string())?;
    let private = path.ancestors().skip(1).any(|folder| {
        std::fs::metadata(folder).is_ok_and(|its| its.uid() == me && its.mode() & 0o011 == 0)
    });
    if !private {
        return Err(format!("others can enter every folder above {}", path.display()).into());
    }
    let line = Line::connect(&path).map_err(|e| e.to_string())?;
    match line.peer() {
        Ok(user) if user == me => Ok(String::new()),
        other => Err(format!("the other side runs as {other:?}, this one as {me}").into()),
    }
}

fn before_hello(b: &mut Bench) -> Found {
    for first in [Picture::new(1, 1, 64, 64).message(), wire::drop(1), vec![7; 3]] {
        let line = Line::connect(&b.to.path).map_err(|e| e.to_string())?;
        line.send(&first);
        loop {
            match line.next(SOON)? {
                Got::Said(Said::End { .. } | Said::Unknown(_)) => {}
                Got::Said(other) => return Err(format!("came {other:?}").into()),
                Got::Nothing => return Err("the connection stays open".into()),
                Got::HungUp => break,
            }
        }
    }
    Ok(String::new())
}

fn silent_callers(b: &mut Bench) -> Found {
    let callers: Vec<_> = (0..40).map(|_| Line::connect(&b.to.path)).collect();
    let start = Instant::now();
    b.talk()?;
    let took = start.elapsed();
    let kept = callers.iter().flatten().count();
    Ok(format!("{kept} waiting, connected in {took:.1?}"))
}

fn versions(b: &mut Bench) -> Found {
    let line = Line::connect(&b.to.path).map_err(|e| e.to_string())?;
    line.send(&wire::hello(0, PACE, &b.to.token));
    let why = end_of(&line)?;
    if why != 2 {
        return Err(format!("version 0: End says {why}, not 2").into());
    }
    let line = Line::connect(&b.to.path).map_err(|e| e.to_string())?;
    line.send(&wire::hello(900, PACE | 0x8000_0000, &b.to.token));
    match line.next(SOON)? {
        Got::Said(Said::Hello(hello)) if (1..900).contains(&hello.version) => {
            Ok(format!("it speaks version {}", hello.version))
        }
        other => Err(format!("version 900 is answered with {other:?}").into()),
    }
}

fn cell_size(b: &mut Bench) -> Found {
    let mut talk = Talk::open(&b.to, PACE | CELL)?;
    if talk.hello.features & CELL == 0 {
        return unseen("the terminal doesn't offer CELL");
    }
    let said = talk.find(Duration::from_secs(2), |said| match said {
        Said::Cell { width, height } => Ok((width, height)),
        other => Err(other),
    })?;
    match said {
        Some((0, _) | (_, 0)) => Err("a cell with a side of no pixels".into()),
        Some((width, height)) => Ok(format!("{width} by {height}")),
        None => unseen("none came: its cells may not be whole numbers of pixels"),
    }
}

fn elsewhere(b: &mut Bench) -> Found {
    let talk = b.talk()?;
    let Some(first) = &talk.first else { return Ok("it draws where it reads".into()) };
    match first.next(Duration::from_millis(300))? {
        Got::HungUp => Err("the first connection was closed after Move".into()),
        _ => Ok("Move, and the first connection stays open".into()),
    }
}

fn unseen_end(_: &mut Bench) -> Found {
    unseen("run `nohup zemes-check watch FILE` in a pane and close it: FILE must end in HungUp")
}

/// A `Picture` or `Ready` with one number of its body changed.
fn changed(mut m: Vec<u8>, at: usize, to: u32) -> Vec<u8> {
    m[at..at + 4].copy_from_slice(&to.to_le_bytes());
    m
}

fn unreadable(b: &mut Bench) -> Found {
    let picture = Picture::new(b.id(), 1, 64, 48).message();
    let ready = wire::ready(1, 1, 0, 1, &[[0, 0, 1, 1]]);
    let mut attached = picture.clone();
    attached[6] = 1;
    let wrong: [(&str, Vec<u8>, bool); 12] = [
        ("three bytes", vec![1, 2, 3], false),
        ("a header alone", wire::message(wire::PICTURE, 0, &[]), false),
        ("a Picture cut short", wire::message(wire::PICTURE, 0, &[1, 1, 1, 64]), false),
        ("a length of 64 for 72 bytes", changed(picture.clone(), 0, 64), false),
        ("a length of 80 for 72 bytes", changed(picture.clone(), 0, 80), false),
        ("a length no multiple of 8", wire::message(wire::DROP, 0, &[1, 0, 0]), false),
        ("three modifiers named, none there", changed(picture.clone(), 64, 3), false),
        ("a billion modifiers", changed(picture.clone(), 64, 1 << 30), false),
        ("two rectangles named, one there", changed(ready.clone(), 40, 2), false),
        ("8192 bytes", wire::message(wire::PICTURE, 0, &[1; 2046]), false),
        ("a descriptor named, none there", attached.clone(), false),
        ("a descriptor nobody asked for", attached, true),
    ];
    let mut reasons = Vec::new();
    for (what, message, with_descriptor) in &wrong {
        let talk = b.talk()?;
        let own = talk.line.as_fd();
        let attached = if *with_descriptor { &[own][..] } else { &[] };
        talk.line.send_with(message, attached);
        reasons.push(end_of(&talk.line).map_err(|e| format!("{what}: {e}"))?);
    }
    if let Some(at) = reasons.iter().position(|why| *why != 3) {
        return Err(format!("{}: End says {}, not 3", wrong[at].0, reasons[at]).into());
    }
    let id = b.id();
    b.talk()?.works(id)?;
    Ok(format!("{} of them, and the next program is served", wrong.len()))
}

fn longer(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    talk.say(&wire::message(0x0F00, 0, &[1, 2, 3, 4]))?;
    let own = talk.line.as_fd();
    if talk.line.send_with(&wire::message(0x0F01, 1, &[]), &[own]) != Sent::Yes {
        return Err("an unknown message with a descriptor isn't taken".into());
    }
    let id = b.id();
    let mut m = Picture::new(id, 1, 64, 48).message();
    m.extend([9; 16]);
    let len = m.len() as u32;
    talk.say(&changed(m, 0, len))?;
    match talk.answer(id, 1)? {
        Answer::Ring(_) => Ok(String::new()),
        Answer::Refused(why) => Err(format!("a longer Picture is refused: {why}").into()),
    }
}

fn no_pace(b: &mut Bench) -> Found {
    let mut talk = Talk::open(&b.to, 0)?;
    let mut ring = b.picture(&mut talk, 3)?;
    for n in 0..5 {
        talk.show(&mut ring, [n * 50, 0, 90])?;
        std::thread::sleep(Duration::from_millis(30));
    }
    b.tty.clear();
    let came = talk.find(Duration::from_secs(1), |said| match said {
        Said::Next { .. } => Ok("Next".to_owned()),
        Said::Hidden(id) if id != 0 => Ok(format!("Hidden for picture {id}")),
        other => Err(other),
    })?;
    came.map_or(Ok(String::new()), |what| Err(format!("{what} came").into()))
}

fn in_order(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let id = b.id();
    for generation in 1..=6 {
        // one among them that can't be
        let kind = if generation == 4 { 99 } else { 1 };
        let want = Picture { kind, ..Picture::new(id, generation, 10 * generation, 20) };
        talk.say(&want.message())?;
    }
    for want in 1..=6 {
        let got = talk.find(SOON, |said| match said {
            Said::Buffers(b) => Ok((b.generation, Some((b.id, b.width, b.height, b.kind)))),
            Said::Refused { generation, .. } => Ok((generation, None)),
            other => Err(other),
        })?;
        let same = (want != 4).then_some((id, 10 * want, 20, 1));
        if got != Some((want, same)) {
            return Err(format!("generation {want} is answered with {got:?}").into());
        }
    }
    Ok(String::new())
}

fn refusals(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let id = b.id();
    let good = Picture::new(id, 1, 64, 48);
    let (wide, high) = (talk.hello.width, talk.hello.height);
    if wide < 1920 || high < 1080 {
        return Err(format!("the largest picture is {wide} by {high}").into());
    }
    let wrong = [
        ("a kind there isn't", Picture { kind: 77, ..good }, 4),
        ("a format there isn't", Picture { format: 0x3131_3131, ..good }, 3),
        ("a colour there isn't", Picture { color: 5, ..good }, 3),
        ("too wide", Picture { width: wide.saturating_add(1), ..good }, 2),
        ("too high", Picture { height: high.saturating_add(1), ..good }, 2),
    ];
    let mut notes = Vec::new();
    for (generation, (what, want, reason)) in (1..).zip(wrong) {
        match talk.ask(&Picture { generation, ..want })? {
            Answer::Refused(why) if why == reason => {}
            Answer::Refused(why) => notes.push(format!("{what}: refused with {why}, not {reason}")),
            Answer::Ring(_) => return Err(format!("{what}: it gave buffers").into()),
        }
    }
    talk.ring(&Picture { generation: 9, format: AR24, alpha: 1, ..good })?;
    if !notes.is_empty() {
        return Err(notes.join("; ").into());
    }
    Ok(format!("up to {wide} by {high}, {} pictures", talk.hello.pictures))
}

fn memory(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let id = b.id();
    let mut notes = Vec::new();
    // what the messages promise is checked wherever buffers come in
    for (generation, (w, h, buffers)) in
        (1..).zip([(1, 1, 1), (333, 77, 2), (1920, 1080, 3), (1000, 10, 8), (64, 64, 0)])
    {
        let want = Picture { buffers, ..Picture::new(id, generation, w, h) };
        let mut ring = talk.ring(&want)?;
        let made = &ring.made;
        if (made.width, made.height, made.format, made.kind) != (w, h, want.format, 1) {
            return Err(format!("asked for {want:?}, got {made:?}").into());
        }
        if made.flags & 1 != 0 {
            notes.push("dma-bufs".to_owned());
        }
        if buffers != 0 && made.memory.len() != buffers as usize {
            notes.push(format!("{} buffers for {buffers}", made.memory.len()));
        }
        for buffer in 0..ring.memory.len() {
            ring.fill(buffer, [1, 2, 3]);
        }
    }
    Ok(notes.join(", "))
}

fn room(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let limit = talk.hello.room;
    let mut given = 0;
    let mut ids = Vec::new();
    let refused = loop {
        let id = b.id();
        ids.push(id);
        match talk.ask(&Picture::new(id, 1, 2048, 1024))? {
            Answer::Ring(ring) => given += ring.made.size * ring.memory.len() as u64,
            Answer::Refused(why) => break why,
        }
        if given > limit {
            return Err(format!("{given} bytes given, {limit} said in Hello").into());
        }
    };
    if refused != 1 && refused != 5 {
        return Err(format!("the one too many is refused with {refused}").into());
    }
    for id in ids {
        talk.say(&wire::drop(id))?;
    }
    let id = b.id();
    talk.ring(&Picture::new(id, 1, 2048, 1024)).map_err(|e| format!("after Drop: {e}"))?;
    talk.say(&wire::drop(id))?;
    // and as many as it says, however small
    let most = talk.hello.pictures;
    let first = b.id();
    b.id += most.min(2000);
    let count = (0..most.min(2000) + 1).try_fold(0, |n, at| {
        let answer = talk.ask(&Picture { buffers: 1, ..Picture::new(first + at, 1, 1, 1) })?;
        Ok::<_, String>(n + u32::from(matches!(answer, Answer::Ring(_))))
    })?;
    if count != most.min(2001) {
        return Err(format!("{count} pictures given, {most} said in Hello").into());
    }
    Ok(format!("{} of {} MiB, {count} pictures", given >> 20, limit >> 20))
}

fn newest_wins(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let mut ring = b.picture(&mut talk, 3)?;
    let mut passed = 0;
    for round in 0..20 {
        for buffer in 0..ring.mine.len() {
            while !ring.mine[buffer] {
                let before = passed;
                passed += talk.take_back(&mut ring, Duration::from_millis(50))?;
                if passed == before && !ring.mine[buffer] {
                    break;
                }
            }
            if ring.mine[buffer] {
                ring.fill(buffer, [round * 12, 100, 0]);
                talk.ready(&mut ring, buffer)?;
            }
        }
    }
    passed += talk.take_back(&mut ring, Duration::from_millis(500))?;
    let kept = ring.mine.iter().filter(|mine| !**mine).count();
    if kept > 1 {
        return Err(format!("{kept} buffers aren't given back").into());
    }
    let last = ring.frame;
    match talk.shown(ring.id, last)? {
        Some(_) => Ok(format!("{last} frames at once, {passed} passed over, the last shown")),
        None if passed > 0 => Ok(format!("{passed} of {last} passed over; nobody looks")),
        None => Err("the last frame was never shown".into()),
    }
}

fn one_kept(b: &mut Bench) -> Found {
    let mut notes = Vec::new();
    for buffers in [2, 3] {
        let mut talk = b.talk()?;
        let mut ring = b.picture(&mut talk, buffers)?;
        for n in 1..=6 {
            talk.show(&mut ring, [n * 40, n * 40, 0]).map_err(|e| format!("frame {n}: {e}"))?;
        }
        talk.take_back(&mut ring, Duration::from_millis(500))?;
        let kept = ring.mine.iter().filter(|mine| !**mine).count();
        if kept > 1 {
            return Err(format!("{kept} of {buffers} buffers stay with the terminal").into());
        }
        notes.push(format!("{kept} of {}", ring.mine.len()));
    }
    Ok(notes.join(", "))
}

fn older_ring(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let mut old = b.picture(&mut talk, 3)?;
    talk.show(&mut old, [0, 0, 200])?;
    let mut new = talk.ring(&Picture::new(old.id, 2, 80, 60))?;
    let buffer = talk.free(&mut old)?;
    old.frame += 10;
    talk.ready(&mut old, buffer)?;
    new.frame = old.frame;
    talk.show(&mut new, [0, 200, 0])?;
    talk.take_back(&mut new, Duration::from_millis(500))?;
    let id = b.id();
    talk.works(id)?;
    Ok(String::new())
}

fn ring_meanwhile(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let mut ring = b.picture(&mut talk, 3)?;
    talk.show(&mut ring, [90, 0, 90])?;
    // refused, so the ring there is stays the one that counts
    talk.say(&Picture { kind: 99, ..Picture::new(ring.id, 2, 80, 60) }.message())?;
    let frame = talk.show(&mut ring, [90, 90, 0])?;
    if let Answer::Ring(_) = talk.answer(ring.id, 2)? {
        return Err("a kind there isn't gets buffers".into());
    }
    let seen = talk.shown(ring.id, frame)?.is_some();
    for n in 0..4 {
        talk.show(&mut ring, [0, n * 60, 0])?;
    }
    Ok(if seen { String::new() } else { "nobody looks".into() })
}

/// What is wrong with a message, and the message for a picture's id.
type Wrong = (&'static str, fn(u32) -> Vec<u8>);

fn impossible(b: &mut Bench) -> Found {
    fn ready(id: u32, generation: u32, buffer: u32, frame: u64) -> Vec<u8> {
        wire::ready(id, generation, buffer, frame, &[])
    }
    fn small(id: u32, generation: u32, w: u32, h: u32) -> Vec<u8> {
        Picture::new(id, generation, w, h).message()
    }
    // each comes after frame 5 in buffer 0 of generation 3
    let wrong: [Wrong; 9] = [
        ("a frame in a buffer there isn't", |id| ready(id, 3, 8, 6)),
        ("a frame of a picture there isn't", |id| ready(id + 9999, 3, 1, 6)),
        ("a frame of a generation never asked for", |id| ready(id, 4, 1, 6)),
        ("the same frame number again", |id| ready(id, 3, 1, 5)),
        ("a smaller frame number", |id| ready(id, 3, 1, 4)),
        ("a Picture with the number 0", |_| small(0, 4, 8, 8)),
        ("a Picture 0 wide", |id| small(id, 4, 0, 8)),
        ("a Picture 0 high", |id| small(id, 4, 8, 0)),
        ("a Picture of the same generation", |id| small(id, 3, 8, 8)),
    ];
    for (what, message) in &wrong {
        let mut talk = b.talk()?;
        let id = b.id();
        talk.ring(&Picture::new(id, 3, 64, 48))?;
        talk.say(&ready(id, 3, 0, 5))?;
        talk.say(&message(id))?;
        match end_of(&talk.line).map_err(|e| format!("{what}: {e}"))? {
            4 => {}
            why => return Err(format!("{what}: End says {why}, not 4").into()),
        }
    }
    let at_once = lent_twice(b)?;
    let note = if at_once { "; a buffer comes back at once" } else { "" };
    Ok(format!("{} of them{note}", wrong.len() + usize::from(!at_once)))
}

/// Sends a buffer a second time without waiting for its `Free`. Gives whether the terminal was
/// so quick to give it back that this was no mistake.
fn lent_twice(b: &mut Bench) -> Result<bool, No> {
    let mut talk = b.talk()?;
    let id = b.id();
    talk.ring(&Picture::new(id, 1, 64, 48))?;
    for frame in [1, 2] {
        talk.say(&wire::ready(id, 1, 0, frame, &[]))?;
    }
    let mut at_once = false;
    loop {
        match talk.line.next(SOON)? {
            Got::Said(Said::End { why: 4, .. }) => return Ok(false),
            Got::Said(Said::End { why, .. }) => {
                return Err(format!("a buffer sent twice: End says {why}, not 4").into());
            }
            // passed over, it was still the terminal's when the second came
            Got::Said(Said::Free { frame: 1, passed_over: false, .. }) => at_once = true,
            Got::Said(_) => {}
            Got::Nothing if at_once => return Ok(true),
            Got::Nothing => return Err("a buffer sent twice is taken".into()),
            Got::HungUp => return Err("a buffer sent twice: it hung up without End".into()),
        }
    }
}

fn wild_rectangles(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let mut ring = b.picture(&mut talk, 3)?;
    talk.show(&mut ring, [120, 0, 120])?;
    let most = u32::MAX;
    let parts: [&[[u32; 4]]; 5] = [
        &[[60, 40, 100, 100]],
        &[[most, most, most, most]],
        &[[0, 0, 0, 0]],
        &[[1, 1, most, 1], [2, 2, 3, 3]],
        &[[5, 5, 1, 1]; 16],
    ];
    for parts in parts {
        let buffer = talk.free(&mut ring)?;
        talk.ready_in(&mut ring, buffer, parts)?;
    }
    talk.take_back(&mut ring, Duration::from_millis(500))?;
    let id = b.id();
    talk.works(id)?;
    Ok(String::new())
}

fn unseen_resize(_: &mut Bench) -> Found {
    unseen("`zemes-check resize` changes the size over and over: nothing may flicker")
}

fn next(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let mut ring = b.seen(&mut talk)?;
    let mut took = Vec::new();
    let mut between = 0;
    for n in 0..60 {
        let start = Instant::now();
        let frame = talk.show(&mut ring, [n * 4, 255 - n * 4, 0])?;
        let Some((at, refresh)) = talk.shown(ring.id, frame)? else {
            return Err(format!("frame {frame}: no Next within 2 s").into());
        };
        took.push(start.elapsed());
        let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
        let now = now.tv_sec as u64 * 1_000_000_000 + now.tv_nsec as u64;
        if at != 0 && (at > now || now - at > 1_000_000_000) {
            return Err(format!("shown at {at}, and now it is {now}").into());
        }
        between = refresh;
    }
    took.sort();
    let every = if between == 0 {
        "the refresh isn't said".into()
    } else {
        format!("a refresh every {:.1} ms", f64::from(between) / 1e6)
    };
    Ok(format!("half within {:.1?}, all within {:.1?}, {every}", took[30], took[59]))
}

fn hidden(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let ring = b.seen(&mut talk)?;
    b.tty.clear();
    wait_hidden(&mut talk, ring.id)?;
    b.place(ring.id);
    match talk.shown(ring.id, 0)? {
        Some(_) => Ok(String::new()),
        None => Err("its cells are back, and no Next came within 2 s".into()),
    }
}

/// `Next` may still be on its way from before; the last word counts.
fn wait_hidden(talk: &mut Talk, picture: u32) -> Result<(), No> {
    let hidden = talk.find(SOON, |said| match said {
        Said::Hidden(id) if id == picture || id == 0 => Ok(()),
        other => Err(other),
    })?;
    // what it said before that is over
    while talk.shown_now(picture)? {}
    hidden.ok_or("its cells are gone, and no Hidden came within 2 s".into())
}

impl Talk {
    /// Whether a `Next` for `picture` has come already; takes it.
    fn shown_now(&mut self, picture: u32) -> Result<bool, String> {
        let next = self.find(Duration::ZERO, |said| match said {
            Said::Next { id, .. } if id == picture => Ok(()),
            other => Err(other),
        })?;
        Ok(next.is_some())
    }
}

fn either_first(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    // the cells first
    b.seen(&mut talk)?;
    // the frame first, and long before
    let id = b.id();
    let mut ring = talk.ring(&Picture::new(id, 1, 64, 48))?;
    let frame = talk.show(&mut ring, [10, 200, 200])?;
    std::thread::sleep(Duration::from_millis(300));
    b.place(id);
    match talk.shown(id, frame)? {
        Some(_) => Ok(String::new()),
        None => Err("cells written after the frame, and no Next came within 2 s".into()),
    }
}

fn unplaced(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let mut ring = b.seen(&mut talk)?;
    let id = ring.id;
    b.tty.write(&format!("\x1b_Ga=d,d=i,i={id},q=2\x1b\\"));
    wait_hidden(&mut talk, id)?;
    b.place(id);
    if talk.shown(id, 0)?.is_none() {
        return Err("placed again, and no Next came within 2 s".into());
    }
    let frame = talk.show(&mut ring, [0, 60, 200])?;
    talk.shown(id, frame)?.ok_or("no frame is shown any more")?;
    Ok(String::new())
}

fn deaf(b: &mut Bench) -> Found {
    let idle = b.tty.round_trip()?;
    let deaf = b.talk()?;
    let id = b.id();
    let start = Instant::now();
    let mut sent = 0;
    // each of these has an answer nobody reads
    while start.elapsed() < Duration::from_secs(1) {
        let m = Picture::new(id, sent + 1, 8 + sent % 8, 8).message();
        match deaf.line.send(&m) {
            Sent::Yes => sent += 1,
            Sent::Full => std::thread::sleep(Duration::from_millis(1)),
            Sent::HungUp => break,
        }
    }
    let text = b.tty.round_trip()?;
    let start = Instant::now();
    let mut talk = b.talk()?;
    let mut ring = b.picture(&mut talk, 3)?;
    for n in 0..10 {
        talk.show(&mut ring, [n * 20, 0, 0])?;
    }
    let other = start.elapsed();
    if text > Duration::from_millis(500) || other > SOON {
        return Err(format!("text waits {text:.1?}, another picture {other:.1?}").into());
    }
    Ok(format!("{sent} unread answers; text {text:.1?} (idle {idle:.1?}), others {other:.1?}"))
}

/// The half and the longest of some round trips through the text stream.
fn round_trips(tty: &mut Tty, time: Duration) -> Result<[Duration; 2], String> {
    let start = Instant::now();
    let mut took = Vec::new();
    while start.elapsed() < time {
        took.push(tty.round_trip()?);
        std::thread::sleep(Duration::from_millis(3));
    }
    took.sort();
    Ok([took[took.len() / 2], took[took.len() - 1]])
}

fn text_meanwhile(b: &mut Bench) -> Found {
    let mut talk = b.talk()?;
    let id = b.id();
    b.place(id);
    let (w, h) = if talk.hello.width >= 3840 { (3840, 2160) } else { (1920, 1080) };
    let mut ring = match talk.ask(&Picture::new(id, 1, w, h))? {
        Answer::Ring(ring) => ring,
        Answer::Refused(_) => talk.ring(&Picture::new(id, 2, 1920, 1080))?,
    };
    let size = (ring.made.width, ring.made.height);
    let idle = round_trips(&mut b.tty, Duration::from_secs(2))?;
    let stop = AtomicBool::new(false);
    let (busy, frames) = std::thread::scope(|scope| {
        let video = scope.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                // its rows needn't be drawn anew: the terminal can't know that they are the same
                let buffer = talk.free(&mut ring)?;
                talk.ready(&mut ring, buffer)?;
                std::thread::sleep(Duration::from_millis(8));
            }
            Ok::<_, String>(ring.frame)
        });
        let busy = round_trips(&mut b.tty, Duration::from_secs(4));
        stop.store(true, Ordering::Relaxed);
        (busy, video.join().expect("the video's thread"))
    });
    let (busy, frames) = (busy?, frames?);
    let note = format!(
        "{} by {}, {frames} frames in 4 s: text {:.1?} by half and {:.1?} at most; idle {:.1?} \
         and {:.1?}",
        size.0, size.1, busy[0], busy[1], idle[0], idle[1]
    );
    // a repaint may lie in between, a frame's copying may not
    if busy[0] > idle[0] + Duration::from_millis(5) || busy[1] > Duration::from_millis(100) {
        return Err(note.into());
    }
    Ok(note)
}

fn dies(b: &mut Bench) -> Found {
    for n in 0..10 {
        let mut talk = b.talk()?;
        let mut ring = b.picture(&mut talk, 3)?;
        talk.show(&mut ring, [n * 20, 50, 50])?;
        if n % 2 == 0 {
            // asked for and never taken
            talk.say(&Picture::new(ring.id, 2, 1920, 1080).message())?;
        }
    }
    b.tty.round_trip()?;
    let id = b.id();
    b.talk()?.works(id)?;
    Ok(String::new())
}

fn encoded(b: &mut Bench) -> Found {
    let talk = b.talk()?;
    if talk.hello.features & ENCODED == 0 {
        return unseen("the terminal doesn't offer ENCODED");
    }
    unseen("offered, and this program can't check it yet")
}

/// Modifiers whose buffers have more to them than their pixels: a compressed one of NVIDIA's, two
/// that AMD's driver lists for a 780M with two and three planes, and the number for "not known".
const COMPRESSED: &[u64] =
    &[0x0300_0000_00E0_8014, 0x0200_0000_1046_BB04, 0x0200_0000_1043_7B04, 0x00FF_FFFF_FFFF_FFFF];

/// Two cards nobody has: one that isn't named, and a device number that is none.
const NO_CARDS: [Card; 2] = [(0, 0), (1, 0xFFFF_FFFF_FFFF)];

/// A connection for kind 2, where the terminal has it.
fn card(b: &Bench) -> Result<Talk, No> {
    let talk = Talk::open(&b.to, PACE | CARD | FENCE)?;
    if talk.hello.features & CARD == 0 {
        return Err(No::Unseen("the terminal doesn't offer CARD".into()));
    }
    Ok(talk)
}

/// A picture on a card that can only draw plain rows.
fn plain(id: u32, generation: u32, card: Card) -> Picture {
    Picture { kind: 2, card, modifiers: &[LINEAR], ..Picture::new(id, generation, 320, 200) }
}

fn card_buffers(b: &mut Bench) -> Found {
    let mut talk = card(b)?;
    let own = talk.hello.card;
    let mut notes = match own {
        (0, _) => vec!["the terminal doesn't name its card".to_owned()],
        (1, number) => vec![node(number).ok_or(format!("{number:#x} is no card's number"))?],
        (kind, number) => vec![format!("card {number:#x} of kind {kind}")],
    };
    let id = b.id();
    for (generation, buffers) in (1..).zip([0, 2, 3, 8]) {
        let want = Picture { buffers, ..plain(id, generation, own) };
        // what a ring promises is checked wherever one comes in
        let ring = talk.ring(&want)?;
        let made = &ring.made;
        if (made.width, made.height, made.format, made.kind) != (320, 200, want.format, 2) {
            return Err(format!("asked for {want:?}, got {made:?}").into());
        }
        if made.modifier != LINEAR {
            return Err(format!("modifier {:#x}, which wasn't listed", made.modifier).into());
        }
        if buffers == 0 {
            let seen = if ring.memory[0].is_some() { "" } else { " the processor can't see" };
            notes.push(format!("{} buffers{seen}, {} a row", made.memory.len(), made.stride));
        }
    }
    // a program that never said CARD doesn't get them
    match b.talk()?.ask(&plain(b.id(), 1, own))? {
        Answer::Refused(4) => {}
        Answer::Refused(why) => return Err(format!("without CARD: refused with {why}").into()),
        Answer::Ring(_) => return Err("buffers on the card for a program without CARD".into()),
    }
    Ok(notes.join(", "))
}

/// The card with this device number.
fn node(number: u64) -> Option<String> {
    let nodes = std::fs::read_dir("/dev/dri").ok()?.flatten();
    let mut its = nodes.filter(|node| node.metadata().is_ok_and(|m| m.rdev() == number));
    Some(its.next()?.file_name().to_string_lossy().into_owned())
}

fn other_card(b: &mut Bench) -> Found {
    const LISTED: &[u64] = &[0x0300_0000_0060_6014, 0x0200_0000_1040_1B04, LINEAR];
    let mut talk = card(b)?;
    for other in NO_CARDS {
        let id = b.id();
        let made = talk.ring(&Picture { modifiers: LISTED, ..plain(id, 1, other) })?.made;
        if made.modifier != LINEAR {
            return Err(format!("for card {other:?} modifier {:#x}", made.modifier).into());
        }
        // and none at all where plain rows are out of the question
        match talk.ask(&Picture { modifiers: &LISTED[..2], ..plain(id, 2, other) })? {
            Answer::Refused(6) => {}
            Answer::Refused(why) => return Err(format!("refused with {why}, not 6").into()),
            Answer::Ring(ring) => {
                return Err(format!("{:#x} for a foreign card", ring.made.modifier).into());
            }
        }
    }
    Ok("where they lie can't be seen from here".into())
}

fn compressed(b: &mut Bench) -> Found {
    let mut talk = card(b)?;
    let (id, own) = (b.id(), talk.hello.card);
    for (generation, modifiers) in (1..).zip([&[], COMPRESSED]) {
        match talk.ask(&Picture { modifiers, ..plain(id, generation, own) })? {
            Answer::Refused(6) => {}
            Answer::Refused(why) => {
                return Err(format!("{modifiers:x?}: refused with {why}, not 6").into());
            }
            Answer::Ring(ring) => {
                return Err(format!("{modifiers:x?}: gave {:#x}", ring.made.modifier).into());
            }
        }
    }
    talk.ring(&plain(id, 9, own)).map_err(|e| format!("after them, plain rows: {e}"))?;
    Ok(String::new())
}

fn unseen_early(_: &mut Bench) -> Found {
    unseen("only a program that draws on a card can be early: `zemes-card early=60`")
}

/// A picture whose frames may carry a fence: on the card where there is one.
fn fenced(b: &mut Bench) -> Result<(Talk, Ring), No> {
    let mut talk = Talk::open(&b.to, PACE | CARD | FENCE)?;
    if talk.hello.features & FENCE == 0 {
        return Err(No::Unseen("the terminal doesn't offer FENCE".into()));
    }
    let id = b.id();
    b.place(id);
    let want = plain(id, 1, talk.hello.card);
    let kind = if talk.hello.features & CARD == 0 { 1 } else { 2 };
    let mut ring = talk.ring(&Picture { kind, ..want })?;
    let frame = talk.show(&mut ring, [40, 80, 200])?;
    match talk.shown(id, frame)? {
        Some(_) => Ok((talk, ring)),
        None => Err(No::Unseen("nobody sees this screen".into())),
    }
}

fn fence() -> Result<OwnedFd, String> {
    let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
    eventfd(0, flags).map_err(|e| format!("eventfd: {e}"))
}

fn endless_fence(b: &mut Bench) -> Found {
    let (mut talk, mut ring) = fenced(b)?;
    let never = fence()?;
    for round in 0..10 {
        let buffer = talk.free(&mut ring)?;
        ring.fill(buffer, [255, 0, 0]);
        let stuck = talk.ready_after(&mut ring, buffer, &never)?;
        let frame = talk.show(&mut ring, [0, 100 + round * 10, 0])?;
        if talk.shown(ring.id, frame)?.is_none() {
            return Err(format!("frame {frame} waits behind frame {stuck}, never done").into());
        }
        // its buffer comes back though its fence is still silent
        let end = Instant::now() + SOON;
        while !ring.mine[buffer] {
            if Instant::now() > end {
                return Err(format!("the buffer of frame {stuck} never comes back").into());
            }
            talk.take_back(&mut ring, Duration::from_millis(20))?;
        }
    }
    b.tty.round_trip()?;
    Ok(String::new())
}

fn late_fence(b: &mut Bench) -> Found {
    const LATE: Duration = Duration::from_millis(120);
    let (mut talk, mut ring) = fenced(b)?;
    let mut took = Vec::new();
    for _ in 0..5 {
        let buffer = talk.free(&mut ring)?;
        ring.fill(buffer, [200, 200, 0]);
        let done = fence()?;
        let frame = talk.ready_after(&mut ring, buffer, &done)?;
        let early = talk.find(LATE, |said| match said {
            Said::Next { id, frame: f, .. } if id == ring.id && f >= frame => Ok(()),
            other => Err(other),
        })?;
        if early.is_some() {
            return Err(format!("frame {frame} was shown before it was done").into());
        }
        let start = Instant::now();
        rustix::io::write(&done, &1u64.to_ne_bytes()).map_err(|e| e.to_string())?;
        if talk.shown(ring.id, frame)?.is_none() {
            return Err(format!("frame {frame} is done, and wasn't shown within 2 s").into());
        }
        took.push(start.elapsed());
    }
    Ok(format!("shown {:.1?} after it at most", took.iter().max().expect("five of them")))
}

fn no_fence(b: &mut Bench) -> Found {
    let (mut talk, mut ring) = fenced(b)?;
    // never readable in the way a fence is, and nothing a card has to do with
    let (_other_end, pipe) = rustix::pipe::pipe().map_err(|e| e.to_string())?;
    let buffer = talk.free(&mut ring)?;
    talk.ready_after(&mut ring, buffer, &pipe)?;
    let note = match talk.show(&mut ring, [0, 0, 200]).and_then(|f| talk.shown(ring.id, f)) {
        Ok(Some(_)) => "it is passed over",
        Ok(None) => return Err("the frame after it isn't shown within 2 s".into()),
        Err(_) => "the connection ends",
    };
    b.tty.round_trip()?;
    let id = b.id();
    b.talk()?.works(id)?;
    Ok(note.into())
}
