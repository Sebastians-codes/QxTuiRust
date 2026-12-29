use std::time::{Duration, Instant};

use super::*;
use crate::render::{Cell, Shape};
use crate::terminal::pictures::tests::far::{Cards, Far, Fault, Manner, Zemes};
use crate::terminal::pictures::tests::glass::Counts;
use crate::testing::TerminalScreen;
use crate::{Color, Rect};

const LARGE: Size = Size::new(160, 50);
const LONG: Duration = Duration::from_secs(20);

/// The frame loop's part, with frames of one letter each and the caret where their number says.
struct Bench {
    far: Far,
    link: Pictures,
    screen: Screen,
    cells: CellBuffer,
    drawings: Drawings,
    drawn: i32,
}

fn letter(frame: i32) -> char {
    char::from(b'a' + (frame % 26) as u8)
}

fn caret(frame: i32) -> (i32, i32) {
    (frame % LARGE.w, frame % LARGE.h)
}

impl Bench {
    /// With a terminal that takes cells and has given its buffers.
    fn new() -> Self {
        let mut far = Far::new(Manner {
            kitty: false,
            files: false,
            zemes: Zemes::Here,
            cards: Cards::No,
            silent: false,
            only_whole: false,
            cells: true,
        });
        let mut own = TerminalScreen::new(LARGE.w, LARGE.h);
        own.alternate = true;
        far.own = Some(own);
        let link = Pictures::default();
        far.connect(&link);
        let cells = CellBuffer::new(LARGE.w, LARGE.h);
        let (screen, drawings) = (Screen::new(link.clone()), Drawings::default());
        let mut bench = Self { far, screen, link, cells, drawings, drawn: 0 };
        bench.place();
        bench
    }

    /// The next free buffer, or `None` when nothing goes this way any more.
    fn try_place(&mut self) -> Option<Place> {
        let end = Instant::now() + LONG;
        loop {
            match self.screen.way(LARGE) {
                Way::Share(place) => return Some(place),
                Way::Print { .. } if self.drawn > 0 => return None,
                _ => {}
            }
            assert!(Instant::now() < end, "no buffer");
            if self.drawn == 0 {
                self.far.pump(&self.link);
            }
            std::thread::yield_now();
        }
    }

    /// Until the terminal's answer to the last question is there, or is given up on.
    fn answered(&mut self) {
        let end = Instant::now() + LONG;
        while !self.screen.due() {
            assert!(Instant::now() < end, "no answer");
            self.far.pump(&self.link);
            std::thread::yield_now();
        }
    }

    fn place(&mut self) -> Place {
        self.try_place().expect("a buffer")
    }

    /// Draws the next frame; false when nobody took it.
    fn draw(&mut self, place: Place) -> bool {
        self.drawn += 1;
        let cell = Cell::new(letter(self.drawn), Color::DEFAULT, Color::DEFAULT);
        self.cells.fill_rect(Rect::new(0, 0, LARGE.w, LARGE.h), cell);
        let (x, y) = caret(self.drawn);
        let (caret, presenter) = (Some(Caret::new(x, y)), &self.far.presenter);
        let shown = (&mut self.cells, &self.drawings);
        self.screen.share(place, shown, caret, None, presenter).is_some()
    }

    /// Leaves the next frame as it is in the middle of being written: its number taken away,
    /// and some of it there.
    fn half_draw(&mut self) {
        let place = self.place();
        let ring = self.screen.ring.as_mut().unwrap();
        let buffer = &mut ring.buffers[place.buffer];
        buffer.set_frame(0);
        buffer.set_cursor(Some((9, 9)));
        buffer.numbers_mut()[4..].iter_mut().step_by(5).for_each(|number| *number = 7);
    }

    /// The frame on the terminal's own screen, whole and with its own caret.
    fn copied(&mut self) -> i32 {
        self.far.pump(&self.link);
        assert!(!self.far.shows_cells());
        assert_eq!(self.far.broken(), Vec::<String>::new());
        let own = self.far.own.as_ref().unwrap();
        let (x, y, _) = own.caret().expect("a caret");
        let first = own.get(0, 0).ch;
        assert!(own.cells().iter().all(|cell| cell.ch == first), "two frames in one");
        let frame = (1..=self.drawn).rev().find(|&n| letter(n) == first && caret(n) == (x, y));
        frame.unwrap_or_else(|| panic!("{first} with the caret at {x}, {y}: nobody drew that"))
    }
}

#[test]
fn a_shape_there_is_no_room_for_stands_for_no_cell() {
    let mut b = Bench::new();
    let place = b.place();
    assert!(b.draw(place));
    b.screen.ring.as_mut().unwrap().sheet.set_room(1);
    let shape = |x| Shape {
        area: Rect::new(x, 0, 2, 1),
        stands: Some(Color::DEFAULT),
        kind: crate::render::Kind::Line,
        ..Shape::default()
    };
    b.cells.shapes_mut().extend([shape(0), shape(4)]);
    b.cells.mark_all_dirty();
    b.cells.mark_shapes();
    assert_ne!(b.cells.mark(4, 0), 0);
    let place = b.place();
    let presenter = &b.far.presenter;
    assert!(
        b.screen
            .share(place, (&mut b.cells, &b.drawings), b.screen.caret, None, presenter)
            .is_some()
    );
    assert_eq!((b.cells.mark(0, 0) != 0, b.cells.mark(4, 0)), (true, 0));
    let ring = b.screen.ring.as_ref().unwrap();
    assert_eq!(ring.sheet.listed(ring.buffers[place.buffer].numbers()).0, 1);
}

#[test]
fn shapes_alone_make_a_frame_and_every_buffer_it_goes_into_has_the_list() {
    let mut b = Bench::new();
    for _ in 0..3 {
        let place = b.place();
        assert!(b.draw(place));
    }
    let shape = |x| Shape { area: Rect::new(x, 0, 4, 2), key: 1, ..Shape::default() };
    for x in [2, 3] {
        b.cells.shapes_mut().clear();
        b.cells.shapes_mut().push(shape(x));
        let (place, last) = (b.place(), b.screen.frame);
        let presenter = &b.far.presenter;
        assert!(
            b.screen
                .share(place, (&mut b.cells, &b.drawings), b.screen.caret, None, presenter)
                .is_some()
        );
        assert_eq!(b.screen.frame, last + 1, "a frame for the list alone");
        let ring = b.screen.ring.as_ref().unwrap();
        let (count, records) = ring.sheet.listed(ring.buffers[place.buffer].numbers());
        assert_eq!((count, records), (1, &shape(x).words()[..]));
    }
    // the same list again is no frame, and the next buffer of other cells still gets it
    let (place, last) = (b.place(), b.screen.frame);
    let presenter = &b.far.presenter;
    assert!(
        b.screen
            .share(place, (&mut b.cells, &b.drawings), b.screen.caret, None, presenter)
            .is_some()
    );
    assert_eq!(b.screen.frame, last);
    let place = b.place();
    assert!(b.draw(place));
    let ring = b.screen.ring.as_ref().unwrap();
    assert_eq!(ring.sheet.listed(ring.buffers[place.buffer].numbers()).1, &shape(3).words()[..]);
    assert_eq!(b.far.broken(), Vec::<String>::new());
}

#[test]
fn a_frame_half_written_at_the_end_leaves_the_one_before_with_its_caret() {
    let mut b = Bench::new();
    for _ in 0..5 {
        let place = b.place();
        assert!(b.draw(place));
    }
    b.half_draw();
    b.link.close();
    assert_eq!(b.copied(), 5);
}

#[test]
fn a_terminal_that_hangs_up_in_the_middle_of_a_frame_has_the_one_before() {
    let mut b = Bench::new();
    for _ in 0..5 {
        let place = b.place();
        assert!(b.draw(place));
    }
    b.half_draw();
    b.far.fail(Fault::HangUp);
    b.far.looked();
    assert_eq!(b.copied(), 5);
    assert_eq!(b.far.counts().torn, 1);
}

#[test]
fn after_a_frame_nobody_was_told_of_all_is_printed() {
    let mut b = Bench::new();
    for _ in 0..3 {
        let place = b.place();
        assert!(b.draw(place));
    }
    let place = b.place();
    b.link.0.with(|state| state.close_link());
    assert!(!b.draw(place));
    // whichever of the two it found
    assert!(b.copied() >= 3);
    assert_eq!(b.screen.way(LARGE), Way::Print { anew: true });
}

/// Nobody has noticed yet that the terminal is gone: the buffer of the frame it did not take
/// is handed out again, for one that in part looks as the last one taken.
#[test]
fn a_buffer_whose_frame_nobody_took_is_written_again_the_next_time() {
    let mut b = Bench::new();
    let place = b.place();
    assert!(b.draw(place));
    let place = b.place();
    b.far.fail(Fault::HangUp);
    b.far.looked();
    assert!(!b.draw(place), "nobody is there to take it");
    // the first frame's letter again, with the caret elsewhere
    let cell = Cell::new(letter(1), Color::DEFAULT, Color::DEFAULT);
    b.cells.fill_rect(Rect::new(0, 0, LARGE.w, LARGE.h), cell);
    let caret = Some(Caret::new(9, 9));
    assert!(
        b.screen.share(place, (&mut b.cells, &b.drawings), caret, None, &b.far.presenter).is_none()
    );
    let ring = b.screen.ring.as_mut().unwrap();
    let new = ring.buffers[place.buffer].numbers_mut();
    let store = ring.store.as_mut().unwrap().bytes_mut();
    assert!(ring.sheet.shows(new, &b.cells, &mut ring.texts, store));
}

#[test]
fn whoever_hangs_up_at_any_moment_has_a_whole_frame() {
    let mut all = Counts::default();
    // How many hang-ups fall in the middle of a write is chance, and a busy machine has fewer
    // of them: the rounds go on until enough did.
    for round in 0..1500 {
        if round >= 150 && all.torn > 10 {
            break;
        }
        let mut b = Bench::new();
        for _ in 0..=round % 4 {
            let place = b.place();
            assert!(b.draw(place));
        }
        let told = b.drawn;
        b.far.fail(Fault::HangUp);
        while let Some(place) = b.try_place() {
            b.draw(place);
        }
        assert!(b.copied() >= told);
        all.add(b.far.counts());
    }
    assert!(all.copied > 100 && all.torn > 10, "{all:?}");
}

#[test]
fn a_terminal_that_hangs_up_before_it_hears_that_all_is_printed_gets_all_of_it_again() {
    let mut b = Bench::new();
    let place = b.place();
    assert!(b.draw(place));
    b.link.allow_cells(false);
    assert_eq!(b.screen.way(LARGE), Way::Print { anew: true });
    b.link.0.with(|state| state.cells_printed());
    {
        // nobody hears yet that the terminal is gone
        let mut state = b.link.0.state();
        b.far.fail(Fault::HangUp);
        b.far.looked();
        state.answers_are_in();
    }
    b.answered();
    assert_eq!(b.screen.way(LARGE), Way::Print { anew: true });
}

#[test]
fn new_buffers_may_be_fewer_than_the_ones_before() {
    let mut b = Bench::new();
    let place = b.place();
    assert!(b.draw(place));
    let generation = b.screen.ring.as_ref().unwrap().generation;
    // the frame before stood in the last of seven, as many as there may be
    b.screen.last = Some(6);
    b.link.0.with(|state| state.cells_gone(generation));
    let place = b.place();
    assert!(b.screen.ring.as_ref().unwrap().generation > generation);
    assert!(place.whole && b.draw(place));
}

#[test]
fn buffers_that_came_as_the_size_changed_are_whole_when_it_changes_back() {
    for (fault, rows) in [(Fault::Refuse, 70), (Fault::Refuse, 20), (Fault::Ignore, 70)] {
        let mut b = Bench::new();
        let generation = b.screen.ring.as_ref().unwrap().generation;
        b.link.0.with(|state| state.cells_gone(generation));
        assert_ne!(b.screen.way(LARGE), Way::Wait);
        b.answered();
        b.far.fail(fault);
        b.screen.way(Size::new(LARGE.w, rows));
        b.answered();
        let place = b.place();
        assert_eq!(b.screen.ring.as_ref().unwrap().generation, generation + 1);
        assert!(place.whole && b.draw(place));
        b.link.close();
        assert_eq!(b.copied(), 1);
    }
}

#[test]
fn a_frame_given_back_again_frees_no_later_one() {
    let mut b = Bench::new();
    for _ in 0..200 {
        let place = b.place();
        assert!(b.draw(place));
        let (generation, frame) = (b.screen.ring.as_ref().unwrap().generation, b.screen.frame);
        b.link.0.with(|state| state.cells_freed(generation, place.buffer as u32, frame - 1));
        // before the terminal has given the other one back, mostly
        if let Way::Share(next) = b.screen.way(LARGE) {
            assert_ne!(next.buffer, place.buffer);
        }
    }
}

#[test]
fn the_cells_stay_until_what_was_printed_is_out() {
    let mut b = Bench::new();
    let place = b.place();
    assert!(b.draw(place));
    b.link.allow_cells(false);
    assert_eq!(b.screen.way(LARGE), Way::Print { anew: true });
    b.screen.printed(1);
    let presenter = &b.far.presenter;
    b.screen.go_on_leaving(presenter);
    assert!(b.screen.leaving());
    // a new size cuts it off: another has to come
    b.screen.cut();
    b.screen.go_on_leaving(presenter);
    assert!(b.screen.leaving());
    assert_eq!(b.screen.way(LARGE), Way::Print { anew: true });
    b.screen.printed(2);
    let end = Instant::now() + LONG;
    for frame in 1..=2 {
        assert!(b.screen.leaving());
        presenter.submit(&mut b"all of it".to_vec(), frame);
        while presenter.written_id() < frame {
            assert!(Instant::now() < end, "never written");
            std::thread::yield_now();
        }
        b.screen.go_on_leaving(presenter);
    }
    assert!(!b.screen.leaving());
    while b.far.shows_cells() {
        assert!(Instant::now() < end, "the cells stay");
        b.far.pump(&b.link);
        std::thread::yield_now();
    }
}

#[test]
fn a_frame_begins_at_the_first_refresh_that_leaves_half_of_one_between() {
    let check = |at: u64, refresh: u64, began: u64| {
        let next = Beat { at, refresh, lead: 0, unseen: 0 }.after(began);
        let said = format!("{at} every {refresh}, begun at {began}: {next}");
        assert_eq!(next.abs_diff(at) % refresh, 0, "{said}");
        let earliest = began + refresh / 2;
        assert!((earliest..earliest + refresh).contains(&next), "{said}");
    };
    let mut seed = 7_u64;
    let mut below = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 20) % n
    };
    for refresh in [1_000_000, 4_166_667, 6_944_444, 16_666_667, 1_000_000_000] {
        for _ in 0..2_000 {
            // shown before the frame was begun, or by a clock that is a little ahead
            let began = 40_000_000_000 + below(1 << 40);
            check(began + below(refresh) - below(40_000_000_000), refresh, began);
        }
        for near in 0..4 {
            check(5 * refresh, refresh, 7 * refresh + near - 2);
            check(5 * refresh, refresh, 7 * refresh + refresh / 2 + near - 2);
        }
    }
    // what a terminal may say, whatever it means by it
    for at in [0, 1, u64::MAX] {
        for began in [0, 1, u64::MAX] {
            assert!(Beat { at, refresh: 1_000_000, lead: 0, unseen: 0 }.after(began) >= began);
        }
    }
}

#[test]
fn a_full_store_of_addresses_brings_new_buffers_with_an_empty_one() {
    let mut b = Bench::new();
    // the terminal's store holds 4096 bytes: three of these
    for n in 0..12 {
        let end = Instant::now() + LONG;
        let place = loop {
            b.far.pump(&b.link);
            if let Way::Share(place) = b.screen.way(LARGE) {
                break place;
            }
            assert!(Instant::now() < end, "no buffer for frame {n}");
        };
        let address = format!("https://{n}.example/{}", "x".repeat(1000));
        b.cells.fill_rect(Rect::new(0, 0, LARGE.w, LARGE.h), Cell::EMPTY);
        b.cells.set_link(Rect::new(0, 0, 4, 1), &address);
        assert!(
            b.screen
                .share(place, (&mut b.cells, &b.drawings), None, None, &b.far.presenter)
                .is_some()
        );
    }
    b.far.pump(&b.link);
    assert_eq!(b.far.broken(), Vec::<String>::new());
    // every fourth frame found no room, and the next went through new buffers
    assert!(b.far.counts().rings >= 3, "{}", b.far.counts().rings);
}
