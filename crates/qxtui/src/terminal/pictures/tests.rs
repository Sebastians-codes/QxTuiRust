//! Pictures against a terminal that keeps what it is sent (`far.rs`).

pub mod far;
pub mod glass;

use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, eventfd};

use super::memory::Mapped;
use super::pixels::Held;
use super::state::Way;
use super::*;
use crate::render::{CellBuffer, image};
use far::{Cards, DEVICE, Far, Fault, Manner, WINDOW, Zemes};

const BG: Color = Color::palette(5);
const PLACE: Rect = Rect::new(1, 1, 8, 4);

struct Rng(u64);

impl Rng {
    fn next(&mut self, below: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 24) as u32) % below
    }

    fn of<T: Copy>(&mut self, these: &[T]) -> T {
        these[self.next(these.len() as u32) as usize]
    }
}

/// A screen with pictures on it, painted again only where the pictures say so.
struct Screen {
    far: Far,
    pictures: Pictures,
    buffers: std::collections::HashMap<u32, CellBuffer>,
    news: Vec<u32>,
    began: Instant,
}

impl Screen {
    fn new(manner: Manner, ways: Ways) -> Self {
        let screen = Self {
            far: Far::new(manner),
            pictures: Pictures::default(),
            buffers: Default::default(),
            news: Vec::new(),
            began: Instant::now(),
        };
        screen.pictures.allow(ways);
        screen.far.connect(&screen.pictures);
        screen
    }

    fn add(&mut self, id: u32) {
        self.buffers.insert(id, CellBuffer::new(10, 6));
        self.paint(id);
    }

    fn paint(&mut self, id: u32) {
        if let Some(buffer) = self.buffers.get_mut(&id) {
            self.pictures.paint(buffer, PLACE, id, PLACE, BG);
        }
    }

    fn turn(&mut self) {
        self.far.pump(&self.pictures);
        self.pictures.look_after(self.began.elapsed());
        let mut news = std::mem::take(&mut self.news);
        self.pictures.take_news(&mut news);
        for id in news.drain(..) {
            self.paint(id);
        }
        self.news = news;
    }

    fn way(&self, id: u32) -> Way {
        self.pictures.0.state().get(id).unwrap().way
    }

    /// Turns until `done`. False when that takes too long.
    fn until(&mut self, mut done: impl FnMut(&Self) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.turn();
            if done(self) {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether what is on the screen is `want`.
    fn shows(&self, id: u32, want: &Held) -> bool {
        let mut expected = CellBuffer::new(10, 6);
        let pixels = match self.way(id) {
            Way::Blocks => {
                blocks::paint(&mut expected, PLACE, PLACE, want, BG);
                true
            }
            Way::Waiting | Way::Nothing => return false,
            _ => {
                let (at, size) = ((PLACE.x, PLACE.y), Size::new(PLACE.w, PLACE.h));
                image::put(&mut expected, at.0, at.1, size.w, size.h, id, PLACE, BG);
                self.far.sees(id).is_some_and(|seen| {
                    seen.size == want.size && seen.cells == Some(size) && seen.rgba == rgba(want)
                })
            }
        };
        pixels && *self.buffers[&id].cells() == *expected.cells()
    }
}

fn rgba(held: &Held) -> Vec<u8> {
    let stride = held.size.w as usize * 4;
    let mut bytes = vec![0; stride * held.size.h as usize];
    held.copy(&mut bytes, stride, Format::Rgba);
    bytes
}

/// Where a video's frames go in.
enum Feed {
    Plain(Frames),
    Card(CardFrames),
}

impl std::ops::Deref for Feed {
    type Target = Frames;

    fn deref(&self) -> &Frames {
        match self {
            Self::Plain(frames) | Self::Card(CardFrames(frames)) => frames,
        }
    }
}

impl std::ops::DerefMut for Feed {
    fn deref_mut(&mut self) -> &mut Frames {
        match self {
            Self::Plain(frames) | Self::Card(CardFrames(frames)) => frames,
        }
    }
}

/// A frame as an app's card would draw it: it takes a while.
struct Drawing {
    into: Mapped,
    offset: usize,
    stride: usize,
    pixels: Held,
    format: Format,
}

impl Drawing {
    fn new(frame: &CardFrame<'_>, pixels: Held) -> Self {
        let ring = frame.ring();
        assert_eq!((ring.window, ring.size), (Some(WINDOW), pixels.size));
        assert!(ring.modifier == 7 && ring.offset == 128 && ring.stride.is_multiple_of(256));
        let (offset, stride) = (ring.offset as usize, ring.stride as usize);
        let fd = ring.buffers[frame.buffer()].try_clone().unwrap();
        let into = Mapped::sealed(fd, offset + stride * ring.size.h as usize).unwrap();
        Self { into, offset, stride, pixels, format: ring.format }
    }

    fn draw(mut self) {
        let into = &mut self.into.bytes_mut()[self.offset..];
        self.pixels.copy(into, self.stride, self.format);
    }
}

/// A video and what it should look like.
struct Video {
    id: u32,
    frames: Feed,
    format: Format,
    /// Frame by frame, by their numbers: what is in a buffer can be as old as these.
    drawn: Vec<(u64, Size, Vec<u8>)>,
}

impl Video {
    fn new(screen: &mut Screen, size: Size, format: Format) -> Self {
        let (id, frames) = screen.pictures.video(size, format);
        screen.add(id);
        Self { id, frames: Feed::Plain(frames), format, drawn: Vec::new() }
    }

    fn on_card(screen: &mut Screen, size: Size, format: Format) -> Self {
        let (id, frames) = screen.pictures.video(size, format);
        screen.add(id);
        let card = Card { device: DEVICE, modifiers: vec![7, 0] };
        Self { id, frames: Feed::Card(frames.on_card(card)), format, drawn: Vec::new() }
    }

    fn begin(&mut self) -> Option<Target<'_>> {
        match &mut self.frames {
            Feed::Plain(frames) => frames.begin().map(Target::Memory),
            Feed::Card(frames) => frames.begin(),
        }
    }

    /// Whether frames go into buffers on the card now; `None` while there is no room.
    fn is_on_card(&mut self) -> Option<bool> {
        self.begin().map(|target| matches!(target, Target::Card(_)))
    }

    fn last(&self) -> Option<Held> {
        let (_, size, bytes) = self.drawn.last()?;
        Held::of(&Still::pixels(*size, self.format, bytes.clone()))
    }

    /// Draws a frame that differs from the last in one part, and only what the buffer lacks.
    fn draw(&mut self, rng: &mut Rng) -> bool {
        let target = match &mut self.frames {
            Feed::Plain(frames) => frames.begin().map(Target::Memory),
            Feed::Card(frames) => frames.begin(),
        };
        let Some(target) = target else { return false };
        let size = target.size();
        let wide = size.w as usize * 4;
        let noise = |rng: &mut Rng| [0; 4].map(|_| rng.next(256) as u8);
        let mut now = match self.drawn.last() {
            Some((_, was, bytes)) if *was == size => bytes.clone(),
            _ => vec![0; wide * size.h as usize],
        };
        let (x, y) = (rng.next(size.w as u32) as i32, rng.next(size.h as u32) as i32);
        let w = 1 + rng.next((size.w - x) as u32) as i32;
        let h = 1 + rng.next((size.h - y) as u32) as i32;
        let part = Rect::new(x, y, w, h);
        let ink = noise(rng);
        for y in part.y..part.bottom() {
            for x in part.x..part.right() {
                now[y as usize * wide + x as usize * 4..][..4].copy_from_slice(&ink);
            }
        }
        let same_size = self.drawn.last().is_some_and(|(_, was, _)| *was == size);
        let changed = if same_size && rng.next(2) == 0 { &[part][..] } else { &[] };
        let mut frame = match target {
            Target::Memory(frame) => frame,
            Target::Card(frame) => {
                let number = by_card(frame, size, self.format, &now, changed, rng);
                self.drawn.push((number, size, now));
                return true;
            }
        };
        let age = frame.age() as usize;
        let before = (age > 0).then(|| {
            // the frame that is in there, by its number; numbers may be left out in between
            let next = frame.next_number();
            let of = self.drawn.iter().rev().find(|(n, ..)| *n <= next - age as u64);
            of.expect("a frame of that age").2.clone()
        });
        for (at, row) in frame.rows().enumerate() {
            let want = &now[at * wide..][..wide];
            match &before {
                Some(before) => {
                    assert!(row == &before[at * wide..][..wide], "row {at}, {age} frames old");
                    row.copy_from_slice(want);
                }
                None => row.copy_from_slice(want),
            }
        }
        let number = frame.show(changed);
        self.drawn.push((number, size, now));
        true
    }

    /// Draws the last frame again where nobody but the app's card has its pixels.
    fn draw_what_is_lost(&mut self, rng: &mut Rng) {
        let Feed::Card(frames) = &mut self.frames else { return };
        let Some((number, size, now)) = self.drawn.last_mut() else { return };
        if !frames.lost() || frames.size() != *size {
            return;
        }
        match frames.begin() {
            Some(Target::Card(frame)) if frame.ring().size == *size => {
                *number = by_card(frame, *size, self.format, now, &[], rng);
            }
            Some(Target::Memory(mut frame)) if frame.size() == *size => {
                let wide = size.w as usize * 4;
                frame.rows().zip(now.chunks(wide)).for_each(|(row, now)| row.copy_from_slice(now));
                *number = frame.show(&[]);
            }
            _ => {}
        }
    }

    /// Draws one more frame as soon as that can be done.
    fn finish(&mut self, screen: &mut Screen, rng: &mut Rng) -> bool {
        let size = self.frames.size;
        let drawn = screen.until(|_| {
            self.frames.wait(Duration::ZERO) == Wait::Draw
                && self.frames.size() == size
                && self.draw(rng)
        });
        drawn && self.stands(screen, rng)
    }

    fn stands(&mut self, screen: &mut Screen, rng: &mut Rng) -> bool {
        let last = self.last().unwrap();
        screen.until(|screen| {
            // what a terminal lost without a word is noticed only by those who ask
            if screen.far.manner.only_whole {
                self.frames.wait(Duration::ZERO);
            }
            self.draw_what_is_lost(rng);
            screen.shows(self.id, &last)
        })
    }
}

/// Shows `now` once it is drawn, or right away with the word that says when.
fn by_card(
    frame: CardFrame<'_>,
    size: Size,
    format: Format,
    now: &[u8],
    changed: &[Rect],
    rng: &mut Rng,
) -> u64 {
    let drawing = Drawing::new(&frame, Held::of(&Still::pixels(size, format, now)).unwrap());
    if rng.next(2) == 0 {
        drawing.draw();
        return frame.show(changed);
    }
    let done = eventfd(0, EventfdFlags::CLOEXEC).unwrap();
    let ours = done.try_clone().unwrap();
    let takes = Duration::from_micros(rng.next(3000).into());
    std::thread::spawn(move || {
        std::thread::sleep(takes);
        drawing.draw();
        rustix::io::write(ours, &1u64.to_ne_bytes()).unwrap();
    });
    frame.show_when(done, changed)
}

const ALL: Ways = Ways { shared: true, files: true, text: true, blocks: true };

fn manner(zemes: Zemes) -> Manner {
    let cards = Cards::Fenced;
    Manner {
        kitty: true,
        files: true,
        zemes,
        cards,
        silent: false,
        only_whole: false,
        cells: false,
    }
}

/// The ways a picture can go, each with a terminal it goes that way in.
fn ways() -> [(Way, Manner); 5] {
    let plain = Manner { files: false, ..manner(Zemes::No) };
    [
        (Way::Shared, manner(Zemes::Here)),
        (Way::Shared, manner(Zemes::Elsewhere)),
        (Way::Files, manner(Zemes::No)),
        (Way::Text, plain),
        (Way::Blocks, Manner { kitty: false, ..plain }),
    ]
}

const FORMATS: [Format; 4] = [Format::Bgrx, Format::Bgra, Format::Rgbx, Format::Rgba];

#[test]
fn every_way_is_taken_and_shows_the_picture() {
    for (way, manner) in ways() {
        for format in FORMATS {
            let mut rng = Rng(77);
            let mut screen = Screen::new(manner, ALL);
            let mut video = Video::new(&mut screen, Size::new(37, 21), format);
            assert!(screen.until(|s| s.way(video.id) == way), "{manner:?}");
            for n in 0..12 {
                assert!(video.finish(&mut screen, &mut rng), "{manner:?} {format:?} {n}");
            }
            let bytes = video.last().unwrap();
            let still = Still::pixels(bytes.size, format, bytes.memory.bytes());
            let still = screen.pictures.still(still);
            screen.add(still);
            assert!(screen.until(|s| s.shows(still, &bytes)), "{manner:?} {format:?}");
            assert_eq!(screen.far.broken(), [""; 0]);
            assert_eq!(screen.way(video.id), way);

            screen.pictures.let_go(still);
            screen.pictures.close();
            assert!(screen.until(|s| s.far.keeps() == 0), "{manner:?}");
            assert_eq!(video.frames.wait(Duration::ZERO), Wait::Over);
        }
    }
}

#[test]
fn a_png_goes_whole_or_is_read_here() {
    let (_, file, want) = png::tests::all().swap_remove(0);
    let want = Held::of(&Still::pixels(Size::new(11, 7), Format::Rgba, want)).unwrap();
    for (_, manner) in ways() {
        for ways in [ALL, Ways { files: false, text: false, ..ALL }] {
            let mut screen = Screen::new(manner, ways);
            let id = screen.pictures.still(Still::png(file.clone()));
            screen.add(id);
            assert!(screen.until(|s| s.shows(id, &want)), "{manner:?} {ways:?}");
        }
    }
}

#[test]
fn a_terminal_that_answers_nothing_gets_blocks() {
    for zemes in [Zemes::No, Zemes::Here] {
        let mut screen = Screen::new(Manner { silent: true, ..manner(zemes) }, ALL);
        let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
        assert_eq!(screen.way(video.id), Way::Waiting);
        screen.pictures.give_up_waiting();
        assert_eq!(screen.way(video.id), Way::Blocks);
        assert!(video.finish(&mut screen, &mut Rng(5)));
    }
}

#[test]
fn a_connection_that_leads_nowhere_costs_only_a_moment() {
    for zemes in [Zemes::Dead, Zemes::Mute] {
        let mut screen = Screen::new(manner(zemes), ALL);
        let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
        assert!(screen.until(|s| s.way(video.id) == Way::Files), "{zemes:?}");
        assert!(video.finish(&mut screen, &mut Rng(5)));
    }
}

#[test]
fn a_window_that_comes_late_still_gets_its_buffers() {
    // within the second the terminal has for its answer, and long after
    for late in [0, 1100] {
        let mut screen = Screen::new(manner(Zemes::Slow), ALL);
        let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
        let mut rng = Rng(5);
        assert!(screen.until(|s| s.way(video.id) == Way::Files));
        std::thread::sleep(Duration::from_millis(late));
        assert!(video.finish(&mut screen, &mut rng), "{late}");
        assert_eq!(screen.way(video.id), Way::Files);

        screen.far.fail(Fault::Move);
        assert!(screen.until(|s| s.way(video.id) == Way::Shared), "{late}");
        // the frame that is there goes over by itself, and its image goes
        let last = video.last().unwrap();
        assert!(screen.until(|s| s.shows(video.id, &last) && s.far.keeps() == 1), "{late}");
        assert!(video.finish(&mut screen, &mut rng), "{late}");
        assert_eq!(screen.far.broken(), [""; 0]);
    }
}

/// Whatever the terminal's first hello said of windows.
#[test]
fn a_window_that_was_gone_for_long_gets_the_pictures_again() {
    for zemes in [Zemes::Moving, Zemes::Elsewhere] {
        let mut screen = Screen::new(manner(zemes), ALL);
        let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
        let mut rng = Rng(5);
        assert!(video.finish(&mut screen, &mut rng));
        screen.far.fail(Fault::Move);
        assert!(video.finish(&mut screen, &mut rng), "{zemes:?}");
        assert_eq!(screen.way(video.id), Way::Shared);

        screen.far.fail(Fault::Vanish);
        assert!(screen.until(|s| s.way(video.id) == Way::Files), "{zemes:?}");
        assert!(video.finish(&mut screen, &mut rng), "{zemes:?}");
        screen.far.fail(Fault::Move);
        assert!(screen.until(|s| s.way(video.id) == Way::Shared), "{zemes:?}");
        assert!(video.finish(&mut screen, &mut rng), "{zemes:?}");
        assert_eq!(screen.far.broken(), [""; 0]);
    }
}

/// The window's connection may end at any moment, and only the screen's says what comes then.
#[test]
fn what_is_said_to_a_window_that_has_just_gone_does_not_end_the_screens_connection() {
    let mut screen = Screen::new(manner(Zemes::Elsewhere), ALL);
    let mut rng = Rng(5);
    let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
    let mut other = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
    assert!(video.finish(&mut screen, &mut rng) && other.finish(&mut screen, &mut rng));
    let shared = screen.pictures.0.clone();
    shared.with(|state| {
        // as long as this holds the lock, nobody else finds out
        screen.far.fail(Fault::Vanish);
        screen.far.looked();
        state.let_go(other.id);
        state.clear_away(Duration::ZERO);
        assert_eq!(state.clear_away(Duration::from_secs(1)), None);
    });
    screen.far.fail(Fault::Move);
    assert!(video.finish(&mut screen, &mut rng));
    assert_eq!(screen.way(video.id), Way::Shared);
    assert_eq!(screen.far.broken(), [""; 0]);
}

#[test]
fn a_terminal_that_takes_only_whole_images_gets_them() {
    let mut screen = Screen::new(Manner { only_whole: true, ..manner(Zemes::No) }, ALL);
    let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
    let mut rng = Rng(5);
    for n in 0..5 {
        assert!(video.finish(&mut screen, &mut rng), "frame {n}");
    }
    // one try, and the same frame again
    assert_eq!(screen.far.images, "TfTTTT");
}

/// The terminal has an image of another size than the last one it answered for.
#[test]
fn an_answer_that_gets_lost_spoils_no_later_image() {
    let (one, other) = (Size::new(8, 8), Size::new(12, 5));
    for patient in [false, true] {
        let mut screen = Screen::new(manner(Zemes::No), ALL);
        let mut video = Video::new(&mut screen, one, Format::Bgrx);
        let mut rng = Rng(5);
        assert!(video.finish(&mut screen, &mut rng));
        video.frames.resize(other);
        screen.far.fail(Fault::Swallow);
        assert!(video.finish(&mut screen, &mut rng));
        video.frames.resize(one);
        assert!(screen.until(|_| {
            let wait = video.frames.wait(Duration::ZERO);
            video.frames.size() == one && (!patient || wait == Wait::Draw)
        }));
        assert!(video.draw(&mut rng));
        assert!(video.stands(&mut screen, &mut rng), "{patient}");
        assert_eq!(screen.far.images, "TTT", "{patient}");
        assert_eq!(screen.far.broken(), [""; 0]);
    }
}

/// By then the thread that listens to the terminal has nothing to wait for.
#[test]
fn buffers_that_never_come_are_not_waited_for_even_later_on() {
    for resized in [false, true] {
        let mut screen = Screen::new(manner(Zemes::Here), ALL);
        let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
        let mut rng = Rng(5);
        assert!(video.finish(&mut screen, &mut rng));
        assert_eq!(screen.way(video.id), Way::Shared);
        screen.far.fail(Fault::Ignore);
        std::thread::sleep(Duration::from_millis(50));
        if resized {
            video.frames.resize(Size::new(12, 5));
        } else {
            video = Video::new(&mut screen, Size::new(12, 5), Format::Bgrx);
        }
        assert!(
            screen.until(|s| {
                video.frames.wait(Duration::ZERO);
                s.way(video.id) == Way::Files
            }),
            "resized: {resized}"
        );
        assert!(video.finish(&mut screen, &mut rng), "resized: {resized}");
    }
}

/// The buffers of the size in between come after others were asked for, or are refused before.
#[test]
fn a_video_back_at_its_old_size_stays_there() {
    let (one, other) = (Size::new(8, 8), Size::new(12, 5));
    for refused in [false, true] {
        let mut screen = Screen::new(manner(Zemes::Here), ALL);
        let mut video = Video::new(&mut screen, one, Format::Bgrx);
        let mut rng = Rng(5);
        assert!(video.finish(&mut screen, &mut rng));
        let rest = Duration::from_millis(110);
        if refused {
            screen.far.fail(Fault::Refuse);
        }
        screen.far.fail(Fault::Stall(150));
        std::thread::sleep(Duration::from_millis(if refused { 80 } else { 10 }));
        video.frames.resize(other); // asks for it at once
        video.frames.resize(one);
        std::thread::sleep(rest);
        video.frames.wait(Duration::ZERO);
        std::thread::sleep(rest);
        assert!(video.finish(&mut screen, &mut rng), "refused: {refused}");
        assert_eq!(video.last().unwrap().size, one, "refused: {refused}");
        assert_eq!(screen.way(video.id), Way::Shared, "refused: {refused}");
    }
}

/// Puts a frame of this size of which no two columns are alike, and answers it.
fn put_stripes(video: &mut Video, size: Size) -> (Held, bool) {
    let pixel = |n: i32| [(n % size.w * 5) as u8, (n / size.w) as u8, 9, 255];
    let bytes: Vec<u8> = (0..size.w * size.h).flat_map(pixel).collect();
    let is_put = video.frames.put(&bytes, size.w as usize * 4);
    (Held::of(&Still::pixels(size, video.format, bytes)).unwrap(), is_put)
}

/// How often memory was made for the frames of the picture `id`, `rings` being what is known of it.
fn count_rings(screen: &Screen, id: u32, rings: &mut Vec<u32>) -> usize {
    let mut state = screen.pictures.0.state();
    let p = state.get(id).unwrap();
    if p.way == Way::Shared {
        return p.generation as usize;
    }
    let ring = p.ring.as_ref().map(|ring| ring.serial);
    rings.extend(ring.filter(|ring| !rings.contains(ring)));
    rings.len()
}

/// The app puts it once, too early for memory of the new size, and then sleeps.
#[test]
fn a_frame_put_right_after_a_new_size_is_shown_in_that_size() {
    for (way, manner) in ways() {
        for steps in [1, 5] {
            let mut screen = Screen::new(manner, ALL);
            let mut video = Video::new(&mut screen, Size::new(16, 9), Format::Rgba);
            assert!(video.finish(&mut screen, &mut Rng(5)));
            let mut rings = Vec::new();
            let before = count_rings(&screen, video.id, &mut rings);
            let mut want = None;
            for step in 1..=steps {
                let size = Size::new(16 + 7 * step, 9 + 4 * step);
                video.frames.resize(size);
                if step == 1 {
                    let made = count_rings(&screen, video.id, &mut rings) - before;
                    assert_eq!(made, 1, "{way:?}: memory is made at once");
                }
                assert!(
                    screen.until(|_| {
                        let (held, is_put) = put_stripes(&mut video, size);
                        want = Some(held);
                        is_put
                    }),
                    "{way:?} {step}"
                );
            }
            let want = want.unwrap();
            assert!(screen.until(|s| s.shows(video.id, &want)), "{way:?} after {steps}");
            assert_eq!(screen.far.broken(), [""; 0]);
        }
    }
}

/// Memory for frames is dear: it is made for the first size and the last, not for those between.
#[test]
fn a_window_dragged_by_its_edge_makes_no_memory_at_every_step() {
    for (way, manner) in ways() {
        let mut screen = Screen::new(manner, ALL);
        let mut video = Video::new(&mut screen, Size::new(20, 9), Format::Bgrx);
        assert!(video.finish(&mut screen, &mut Rng(5)));
        let mut rings = Vec::new();
        let before = count_rings(&screen, video.id, &mut rings);
        let (mut last, mut pauses) = (Instant::now(), 0);
        let mut size = Size::new(20, 9);
        for _ in 0..25 {
            size.w += 1;
            // a busy machine may pause here for as long as a size has to rest
            pauses += usize::from(last.elapsed() > Duration::from_millis(90));
            last = Instant::now();
            video.frames.resize(size);
            put_stripes(&mut video, size);
            screen.turn();
            count_rings(&screen, video.id, &mut rings);
            std::thread::sleep(Duration::from_millis(4));
        }
        let want = put_stripes(&mut video, size);
        if want.1 {
            assert!(screen.until(|s| s.shows(video.id, &want.0)), "{way:?}");
        }
        let made = count_rings(&screen, video.id, &mut rings) - before;
        assert!((1..=2 + 2 * pauses).contains(&made), "{way:?}: {made} times, {pauses} pauses");
    }
}

/// The last image is refused, and the terminal says so only after it has answered for others
/// nobody waits for any more: one that took too long, or more than are remembered.
#[test]
fn a_late_answer_counts_for_its_own_image() {
    for forgotten in [0, 4] {
        let mut screen = Screen::new(manner(Zemes::No), ALL);
        let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
        let mut rng = Rng(5);
        assert!(screen.until(|s| s.way(video.id) == Way::Files));
        screen.far.fail(Fault::Late);
        assert!(video.draw(&mut rng));
        assert!(screen.until(|s| s.far.images.len() == 1));
        for n in 1..=forgotten {
            screen.pictures.suspend();
            screen.pictures.entered(true, Ask::All);
            assert!(screen.until(|s| s.far.images.len() == 1 + n), "{n}");
        }
        if forgotten == 0 {
            assert!(screen.until(|_| video.frames.wait(Duration::ZERO) == Wait::Draw));
        }
        screen.far.lose = 1;
        assert!(screen.until(|_| video.draw(&mut rng)));
        assert!(screen.until(|s| s.far.images.len() == 2 + forgotten));
        screen.far.let_go(usize::MAX);
        assert!(video.stands(&mut screen, &mut rng), "forgotten: {forgotten}");
        assert_eq!(screen.way(video.id), Way::Files);
    }
}

#[test]
fn what_is_said_of_files_is_not_taken_for_text() {
    let mut screen = Screen::new(manner(Zemes::No), ALL);
    let mut video = Video::new(&mut screen, Size::new(8, 8), Format::Bgrx);
    let mut rng = Rng(5);
    assert!(screen.until(|s| s.way(video.id) == Way::Files));
    screen.far.fail(Fault::Late);
    screen.far.lose = 3;
    for n in 1..=3 {
        assert!(screen.until(|_| video.draw(&mut rng)), "{n}");
        assert!(screen.until(|s| s.far.images.len() == n), "{n}");
    }
    screen.far.let_go(2);
    assert!(screen.until(|s| s.way(video.id) == Way::Text && s.far.images.len() == 4));
    screen.far.let_go(usize::MAX);
    assert!(video.stands(&mut screen, &mut rng));
    for _ in 0..30 {
        screen.turn();
        std::thread::sleep(Duration::from_millis(1));
    }
    // the text was taken: nothing goes there again
    assert_eq!(screen.far.images, "TTTT");
}

/// The terminal is slow, and the picture goes another way and back before it has read of it.
#[test]
fn an_image_is_not_taken_off_with_the_one_before_it() {
    for files in [false, true] {
        let mut screen = Screen::new(Manner { files, ..manner(Zemes::No) }, ALL);
        let size = Size::new(6, 5);
        let still = Still::pixels(size, Format::Rgba, vec![200; 6 * 5 * 4]);
        let id = screen.pictures.still(still.clone());
        screen.add(id);
        let want = Held::of(&still).unwrap();
        assert!(screen.until(|s| s.shows(id, &want)));

        let a_moment = || std::thread::sleep(Duration::from_millis(30));
        let full = screen.far.takes_nothing();
        screen.far.presenter.submit_control(b"-");
        a_moment(); // the writer is stuck with that
        screen.pictures.allow(Ways { files: false, text: false, ..ALL });
        assert_eq!(screen.way(id), Way::Blocks);
        screen.pictures.allow(ALL);
        a_moment(); // the image waits
        drop(full);
        a_moment();
        assert!(screen.until(|s| s.shows(id, &want)), "files: {files}");
        assert_eq!(screen.far.images, "TT");
    }
}

#[test]
fn a_card_draws_into_buffers_of_the_terminals_card() {
    for cards in [Cards::Fenced, Cards::Unfenced] {
        for format in FORMATS {
            let mut rng = Rng(9);
            let mut screen = Screen::new(Manner { cards, ..manner(Zemes::Here) }, ALL);
            let mut video = Video::on_card(&mut screen, Size::new(37, 21), format);
            assert!(screen.until(|_| video.is_on_card() == Some(true)));
            let mut rings = Vec::new();
            for n in 0..12 {
                if n == 6 {
                    video.frames.resize(Size::new(12, 30));
                }
                assert!(video.finish(&mut screen, &mut rng), "{cards:?} {format:?} {n}");
                let Some(Target::Card(frame)) = video.begin() else { panic!("frame {n}") };
                rings.push(frame.ring().id);
                assert_eq!(frame.ring().format.alpha(), format.alpha());
                assert!(frame.ring().format.blue_first());
            }
            rings.dedup();
            assert_eq!(rings.len(), 2, "a ring has its number for as long as it is there");
            assert_eq!(screen.far.broken(), [""; 0]);
        }
    }
}

/// The first asks for buffers again at another size, the others only in another window.
#[test]
fn without_buffers_on_the_card_frames_go_into_shared_memory() {
    let not_here = [Some(Fault::RefuseCard(6)), Some(Fault::RefuseCard(4)), Some(Fault::Misfit)];
    let cases = [(Some(Fault::RefuseCard(1)), true)].into_iter();
    for (fault, again) in cases.chain(not_here.map(|f| (f, false))).chain([(None, false)]) {
        let mut rng = Rng(3);
        let mut screen = Screen::new(manner(Zemes::Elsewhere), ALL);
        let mut first = Video::on_card(&mut screen, Size::new(9, 9), Format::Bgrx);
        assert!(first.finish(&mut screen, &mut rng));
        if let Some(fault) = fault {
            screen.far.fail(fault);
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut video = Video::on_card(&mut screen, Size::new(8, 8), Format::Rgbx);
        if fault.is_none() {
            // the driver won't have them
            screen.until(|_| match video.begin() {
                Some(Target::Card(frame)) => {
                    frame.unusable();
                    true
                }
                _ => false,
            });
        }
        assert!(video.finish(&mut screen, &mut rng), "{fault:?}");
        assert_eq!(video.is_on_card(), Some(false), "{fault:?}");
        assert_eq!(screen.way(video.id), Way::Shared, "{fault:?}");
        assert_eq!(first.is_on_card(), Some(true), "{fault:?}");

        video.frames.resize(Size::new(14, 8));
        assert!(video.finish(&mut screen, &mut rng), "{fault:?}");
        assert_eq!(video.is_on_card(), Some(again), "{fault:?}");

        screen.far.fail(Fault::Move);
        let there = |video: &mut Video| video.is_on_card() == Some(true);
        assert!(screen.until(|_| there(&mut video) && there(&mut first)), "{fault:?}");
        assert!(video.finish(&mut screen, &mut rng), "{fault:?}");
        assert_eq!(screen.far.broken(), [""; 0]);
    }
}

#[test]
fn buffers_on_the_card_that_never_come_give_way_to_other_ways() {
    let mut rng = Rng(4);
    let mut screen = Screen::new(manner(Zemes::Here), ALL);
    let mut first = Video::on_card(&mut screen, Size::new(9, 9), Format::Bgrx);
    assert!(first.finish(&mut screen, &mut rng));
    screen.far.fail(Fault::Ignore);
    std::thread::sleep(Duration::from_millis(50));
    let mut video = Video::on_card(&mut screen, Size::new(8, 8), Format::Bgrx);
    assert!(screen.until(|s| s.way(video.id) == Way::Files));
    assert!(video.finish(&mut screen, &mut rng));
}

#[test]
fn a_frame_on_the_card_that_is_gone_is_asked_for_again() {
    let mut rng = Rng(5);
    let mut screen = Screen::new(manner(Zemes::Here), ALL);
    let mut video = Video::on_card(&mut screen, Size::new(8, 8), Format::Bgrx);
    let lost = |video: &Video| matches!(&video.frames, Feed::Card(frames) if frames.lost());
    // the number of the buffers on the card, or none for memory
    let ring = |video: &mut Video| match video.begin() {
        Some(Target::Card(frame)) => Some(Some(frame.ring().id)),
        Some(Target::Memory(_)) => Some(None),
        None => None,
    };
    assert!(lost(&video), "there was none yet");
    assert!(video.finish(&mut screen, &mut rng));
    assert!(!lost(&video));
    // the third time in a row there is no trusting the card, and memory does
    for n in 0..3 {
        let before = ring(&mut video);
        assert!(matches!(before, Some(Some(_))), "{n}");
        screen.far.fail(Fault::TakeBack);
        let mut now = None;
        assert!(screen.until(|_| {
            now = ring(&mut video);
            now.is_some() && now != before
        }));
        assert_eq!(now.flatten().is_some(), n < 2, "{n}");
        assert!(lost(&video), "{n}");
    }
    assert!(video.stands(&mut screen, &mut rng));
    assert_eq!(screen.far.broken(), [""; 0]);
}

#[test]
fn a_thread_still_at_work_at_the_end_leaves_no_file() {
    let pictures = Pictures::default();
    let held = pictures.0.files.make(10).unwrap();
    pictures.close();
    assert!(!held.path().exists());
}

/// The picture stays with what was shown last, and no buffer gets lost.
#[test]
fn a_frame_of_the_card_that_is_dropped_is_never_seen() {
    let mut rng = Rng(6);
    let mut screen = Screen::new(manner(Zemes::Here), ALL);
    let mut video = Video::on_card(&mut screen, Size::new(8, 8), Format::Bgrx);
    assert!(video.finish(&mut screen, &mut rng));
    let last = video.last().unwrap();
    for _ in 0..10 {
        assert!(video.is_on_card() == Some(true));
    }
    assert!(screen.shows(video.id, &last));
    assert!(video.finish(&mut screen, &mut rng));
}

/// Whatever fails at whatever time, by whichever way: in the end the terminal shows the last
/// frame of every video, and every still.
#[test]
fn every_way_shows_the_same() {
    let threads = 8;
    std::thread::scope(|scope| {
        for thread in 0..threads {
            scope.spawn(move || {
                for seed in (thread..400).step_by(threads) {
                    let done = std::panic::catch_unwind(|| scenario(seed as u64));
                    assert!(done.is_ok(), "seed {seed}");
                }
            });
        }
    });
}

fn scenario(seed: u64) {
    let mut rng = Rng((seed + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let rng = &mut rng;
    let zemes = [Zemes::No, Zemes::Here, Zemes::Elsewhere, Zemes::Elsewhere];
    let mut manner = || {
        let files = rng.next(2) > 0;
        Manner {
            kitty: rng.next(4) > 0,
            files,
            zemes: rng.of(&zemes),
            cards: rng.of(&[Cards::No, Cards::Fenced, Cards::Unfenced]),
            silent: rng.next(10) == 0,
            // as text it takes five seconds to be noticed
            only_whole: files && rng.next(6) == 0,
            cells: rng.next(2) > 0,
        }
    };
    let (first, second) = (manner(), manner());
    let size = |rng: &mut Rng| Size::new(1 + rng.next(40) as i32, 1 + rng.next(30) as i32);
    let mut screen = Screen::new(first, ALL);
    let mut videos: Vec<Video> = Vec::new();
    for _ in 0..1 + rng.next(2) {
        let (size, format) = (size(rng), rng.of(&FORMATS));
        let new = if rng.next(2) == 0 { Video::new } else { Video::on_card };
        videos.push(new(&mut screen, size, format));
    }
    let mut stills: Vec<(u32, Held)> = Vec::new();
    let mut second = Some(second);

    for _ in 0..40 {
        match rng.next(20) {
            0..8 => {
                let at = rng.next(videos.len() as u32) as usize;
                videos[at].draw(rng);
            }
            8..12 => screen.turn(),
            12 => std::thread::sleep(Duration::from_millis(rng.next(4).into())),
            13 => {
                let at = rng.next(videos.len() as u32) as usize;
                videos[at].frames.resize(size(rng));
            }
            14 if stills.len() < 3 => {
                let (size, format) = (size(rng), rng.of(&FORMATS));
                let bytes: Vec<u8> =
                    (0..size.w * size.h * 4).map(|_| rng.next(256) as u8).collect();
                let still = Still::pixels(size, format, bytes);
                let id = screen.pictures.still(still.clone());
                screen.add(id);
                stills.push((id, Held::of(&still).unwrap()));
            }
            15 if !stills.is_empty() => {
                let (id, _) = stills.swap_remove(rng.next(stills.len() as u32) as usize);
                screen.pictures.let_go(id);
                screen.buffers.remove(&id);
            }
            16 => {
                let at = rng.next(videos.len() as u32) as usize;
                videos[at].frames.wait(Duration::from_millis(rng.next(5).into()));
            }
            17 => screen.pictures.give_up_waiting(),
            18 => match rng.next(3) {
                0 => {
                    screen.pictures.suspend();
                    videos[0].draw(rng);
                    screen.pictures.entered(true, Ask::All);
                }
                1 if let Some(second) = second.take() => {
                    // the screen goes on in another terminal
                    screen.pictures.suspend();
                    screen.far = Far::new(second);
                    screen.far.connect(&screen.pictures);
                    screen.pictures.entered(false, Ask::All);
                }
                _ => {}
            },
            _ => {
                use Fault::*;
                let faults = [Refuse, TakeBack, Move, Unwatched, HangUp, Stall(150), Hide, Lose];
                let on_card = [RefuseCard(1), RefuseCard(6), Misfit];
                let faults = if rng.next(4) == 0 { &on_card[..] } else { &faults };
                screen.far.fail(rng.of(faults));
            }
        }
    }
    screen.pictures.give_up_waiting();
    for video in &mut videos {
        // a last frame that was drawn before all that has to be there as well as a new one
        if video.last().is_some_and(|last| last.size == video.frames.size) && rng.next(2) == 0 {
            assert!(video.stands(&mut screen, rng), "{:?} {first:?}", screen.way(video.id));
        } else {
            assert!(video.finish(&mut screen, rng), "{:?} {first:?}", screen.way(video.id));
        }
    }
    for (id, still) in &stills {
        assert!(screen.until(|s| s.shows(*id, still)), "{:?} {first:?}", screen.way(*id));
    }
    assert_eq!(screen.far.broken(), [""; 0]);
    screen.pictures.close();
    assert!(screen.until(|s| s.far.keeps() == 0));
}
