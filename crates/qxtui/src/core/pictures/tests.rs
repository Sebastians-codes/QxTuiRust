use std::any::Any;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::Command;
use std::time::Instant;

use super::*;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::{
    AppHost, Cx, Drag, DragData, DragLook, DragPicture, DropEffect, Id, Overlay, PaintDrag, View,
    ViewId, Widget,
};
use crate::render::{CHARACTER, CellBuffer, GROUND, Kind, Shape, TextStyle, image};
use crate::terminal::pictures::tests::far::{Cards, Far, Fault, Manner, Seen, Zemes};
use crate::terminal::pictures::{Wait, png};
use crate::terminal::{HeadlessHandle, HeadlessTerminal};
use crate::{Color, Point, Rect};

const SCREEN: Size = Size::new(12, 6);
const BG: Color = Color::palette(4);

#[derive(Default)]
struct Mine {
    picture: Option<Picture>,
}

impl App for Mine {
    /// Takes the place of the one there is.
    type Msg = Picture;

    fn update(&mut self, ui: &mut Ui<Self>, picture: Picture) {
        self.picture = Some(picture);
        ui.invalidate_all();
    }
}

/// Paints one picture over all of itself but the last column.
#[derive(Default)]
struct Wall {
    painted: u32,
    can: Option<Graphics>,
    asks: bool,
    bare: bool,
    /// Keeps one cell clear on every side.
    framed: bool,
    /// Says a letter in every cell but the last row's right half, on a ground of its own in the
    /// lower rows, and takes drops in the right half.
    letters: bool,
    /// What it was sent, which it paints rather than the app's.
    own: Option<Picture>,
}

impl Widget<Mine> for Wall {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        self.painted += 1;
        if self.asks {
            self.can = Some(cx.graphics());
        }
        let size = canvas.size();
        let all = Rect::new(0, 0, size.w, size.h);
        canvas.fill(Color::DEFAULT);
        let inside = Rect::new(1, 1, size.w - 2, size.h - 2);
        let mut canvas = canvas.clipped(if self.framed { inside } else { all });
        let picture = self.own.as_ref().or(cx.app.picture.as_ref());
        if let Some(picture) = picture.filter(|_| !self.bare) {
            canvas.picture(all, picture.id(), Rect { w: size.w - 1, ..all }, BG);
        }
        for y in (0..size.h).filter(|_| self.letters) {
            let bg = if y < 3 { Color::DEFAULT } else { BG };
            let letters = if y < 5 { "abcdefghijkl" } else { "abcdef" };
            canvas.text(0, y, letters, TextStyle { bg, ..TextStyle::default() });
        }
    }

    fn drag_over(&mut self, _cx: &mut Cx<'_, Mine, ()>, _drag: &mut Drag, at: Point) -> DropEffect {
        if self.letters && at.x >= 6 { DropEffect::Copy } else { DropEffect::None }
    }

    fn received(&mut self, _cx: &mut Cx<'_, Mine, ()>, what: Box<dyn Any + Send>) {
        self.own = what.downcast().ok().map(|picture| *picture);
    }

    fn watch(&self, cx: &View<'_, Mine>) -> u64 {
        let mut state = DefaultHasher::new();
        self.asks.then(|| cx.graphics()).hash(&mut state);
        state.finish()
    }
}

struct Bench {
    ui: Ui<Mine>,
    app: Mine,
    wall: Id<Wall>,
    far: Far,
    handle: HeadlessHandle,
}

const PLAIN: Manner = Manner {
    kitty: false,
    files: false,
    zemes: Zemes::No,
    cards: Cards::No,
    silent: false,
    only_whole: false,
    cells: false,
};

impl Bench {
    fn new(manner: Manner, wall: Wall) -> Self {
        Self::after(manner, wall, |_| None)
    }

    /// The terminal comes after `first`, which may make the picture.
    fn after(
        manner: Manner,
        wall: Wall,
        first: impl FnOnce(&mut Ui<Mine>) -> Option<Picture>,
    ) -> Self {
        let mut ui = Ui::new(SCREEN.w, SCREEN.h);
        let wall = ui.root(wall);
        let app = Mine { picture: first(&mut ui) };
        let terminal = HeadlessTerminal::new(SCREEN).unwrap();
        let handle = terminal.handle();
        name(&handle, manner);
        ui.connect(terminal).unwrap();
        Self { ui, app, wall, far: Far::new(manner), handle }
    }

    fn turn(&mut self) {
        self.ui.turn(&mut self.app);
        self.ui.drain();
        let answers = self.far.take(&self.handle.take_output());
        if !answers.is_empty() {
            self.handle.input(answers.as_bytes());
        }
    }

    fn until(&mut self, mut done: impl FnMut(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < end, "it did not happen");
            self.turn();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Whether the user sees the app's picture, and nothing else, after a turn.
    fn shows(&self) -> bool {
        let id = self.app.picture.as_ref().unwrap().id().0;
        let cell = self.ui.screen().get(0, 0).unwrap();
        // blocks of colour need nothing of the terminal
        !cell.is_blank() && (cell.ch() == '▀' || cell.ch() == '█' || self.far.sees(id).is_some())
    }

    /// The same, where the app may not have it yet.
    fn shows_one(&self) -> bool {
        self.app.picture.is_some() && self.shows()
    }

    fn painted(&self) -> u32 {
        self.ui.get(self.wall).unwrap().painted
    }

    /// The colours of the cell in the corner, where it is painted in cells.
    fn corner(&self) -> (Color, Color) {
        let cell = self.ui.screen().get(0, 0).unwrap();
        if cell.ch() == '█' { (cell.fg, cell.fg) } else { (cell.fg, cell.bg) }
    }
}

/// The terminal says who it is, so that the tests don't depend on where they run.
fn name(handle: &HeadlessHandle, manner: Manner) {
    handle.input(if manner.kitty {
        b"\x1bP>|kitty(0.40)\x1b\\"
    } else {
        b"\x1bP>|foot(1.2)\x1b\\"
    });
}

fn plain(color: [u8; 4], size: Size) -> Vec<u8> {
    color.repeat((size.w * size.h) as usize)
}

#[test]
fn a_picture_is_on_the_screen_by_every_way_and_gone_with_its_handle() {
    let size = Size::new(9, 5);
    let kitty = Manner { kitty: true, ..PLAIN };
    let elsewhere = Manner { zemes: Zemes::Elsewhere, ..PLAIN };
    for manner in [kitty, Manner { files: true, ..kitty }, elsewhere] {
        let mut b = Bench::new(manner, Wall::default());
        b.turn();
        let bytes = plain([10, 20, 30, 0], size);
        b.app.picture = Some(b.ui.picture(Still::pixels(size, Format::Rgbx, bytes)));
        b.ui.invalidate(b.wall.raw());
        let id = b.app.picture.as_ref().unwrap().id();
        let want = Seen { size, rgba: plain([10, 20, 30, 255], size), cells: Some(SCREEN) };
        b.until(|b| b.far.sees(id.0).as_ref() == Some(&want));

        let mut cells = CellBuffer::new(SCREEN.w, SCREEN.h);
        let clip = Rect::new(0, 0, SCREEN.w - 1, SCREEN.h);
        image::put(&mut cells, 0, 0, SCREEN.w, SCREEN.h, id.0, clip, BG);
        assert_eq!(b.ui.screen().cells(), cells.cells());

        // its cells go before anyone asks for a repaint
        b.app.picture = None;
        b.until(|b| b.far.keeps() == 0 && b.ui.screen().get(0, 0).unwrap().is_blank());
    }
}

#[test]
fn a_picture_takes_anothers_place_without_a_gap() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let elsewhere = Manner { zemes: Zemes::Elsewhere, ..PLAIN };
    let files = png::tests::all();
    for manner in [PLAIN, kitty, Manner { files: true, ..kitty }, elsewhere] {
        for png in [false, true] {
            let mut b = Bench::new(manner, Wall::default());
            b.ui.set_clock(Clock::Virtual(Duration::ZERO));
            let still = |n: u8| match png {
                true => Still::png(files[n as usize].1.clone()),
                false => {
                    let size = Size::new(9, 5);
                    Still::pixels(size, Format::Rgbx, plain([n + 1, 20, 30, 0], size))
                }
            };
            b.ui.picture_then(still(0), SCREEN, |picture| picture);
            b.until(|b| b.app.picture.is_some());
            assert!(b.shows(), "{manner:?} {png}: the first");
            for n in 1..3 {
                let old = b.app.picture.as_ref().unwrap().id();
                b.ui.picture_then(still(n), SCREEN, |picture| picture);
                b.until(|b| {
                    assert!(b.shows(), "{manner:?} {png} {n}");
                    b.app.picture.as_ref().unwrap().id() != old
                });
                // the terminal may come to draw the new cells only now
                let cells = b.ui.screen().get(0, 0).unwrap().ch();
                assert!(cells == '▀' || cells == '█' || b.far.sees(old.0).is_some(), "{manner:?}");
                // and nothing but the old one brings the frame that takes it away
                assert!(b.ui.gallery.deadline().is_some(), "{manner:?}");
                b.ui.clock_mut().advance(Duration::from_secs(1));
                b.until(|b| b.far.keeps() <= 1 && b.ui.gallery.deadline().is_none());
                assert!(b.shows());
            }
            // blocks of colour leave nothing with the terminal
            if !manner.kitty && !matches!(manner.zemes, Zemes::Elsewhere) {
                continue;
            }
            // one the terminal has already takes its place in the very next frame
            let next = b.ui.picture(still(0));
            b.until(|b| b.far.sees(next.id().0).is_some());
            let old = b.app.picture.replace(next).unwrap().id();
            b.ui.invalidate_all();
            b.turn();
            assert!(b.shows() && b.far.sees(old.0).is_some(), "{manner:?}");
        }
    }
}

#[test]
fn a_shared_picture_takes_anothers_place_once_the_terminal_has_taken_it_in() {
    let size = Size::new(9, 5);
    let still = |n: u8| Still::pixels(size, Format::Rgbx, plain([n, 20, 30, 0], size));
    let mut b = Bench::new(Manner { zemes: Zemes::Elsewhere, ..PLAIN }, Wall::default());
    b.ui.picture_then(still(1), SCREEN, |picture| picture);
    b.until(|b| b.app.picture.is_some());
    let mut then = |lag: u64, seen: bool| {
        b.far.fail(Fault::Lag(lag));
        let old = b.app.picture.as_ref().unwrap().id();
        b.ui.picture_then(still(lag as u8), SCREEN, |picture| picture);
        b.until(|b| {
            assert!(!seen || b.shows(), "its cells came before it");
            b.app.picture.as_ref().unwrap().id() != old
        });
        assert_eq!(b.shows(), seen);
        b.until(Bench::shows);
    };
    then(30, true);
    // one that gives no word of it is not waited for long
    then(250, false);
}

#[test]
fn a_video_takes_a_pictures_place_once_the_terminal_has_its_first_frame() {
    let size = Size::new(9, 5);
    let kitty = Manner { kitty: true, ..PLAIN };
    let elsewhere = Manner { zemes: Zemes::Elsewhere, ..PLAIN };
    for manner in [PLAIN, kitty, Manner { files: true, ..kitty }, elsewhere] {
        let mut b = Bench::new(manner, Wall::default());
        let still = Still::pixels(size, Format::Rgbx, plain([1, 20, 30, 0], size));
        b.ui.picture_then(still, SCREEN, |picture| picture);
        b.until(|b| b.app.picture.is_some());
        if matches!(manner.zemes, Zemes::Elsewhere) {
            b.far.fail(Fault::Lag(30));
        }
        let old = b.app.picture.as_ref().unwrap().id();
        let (video, mut frames) = b.ui.video(size, Format::Rgbx);
        let pixels = plain([2, 20, 30, 0], size);
        b.until(|_| frames.put(&pixels, size.w as usize * 4));
        b.ui.when_there(video, SCREEN, |picture| picture);
        b.until(|b| {
            assert!(b.shows(), "{manner:?}");
            b.app.picture.as_ref().unwrap().id() != old
        });
        assert!(b.shows(), "{manner:?}: its cells came before its first frame");
    }
}

#[test]
fn a_terminal_hears_a_pictures_place_before_its_cells() {
    let size = Size::new(9, 5);
    let still = |n: u8| Still::pixels(size, Format::Rgbx, plain([n, 20, 30, 0], size));
    let mut b = Bench::new(Manner { zemes: Zemes::Elsewhere, ..PLAIN }, Wall::default());
    b.far.fail(Fault::Lag(20));
    for n in 0..3 {
        let old = b.app.picture.as_ref().map(Picture::id);
        b.ui.picture_then(still(n), SCREEN, |picture| picture);
        // what it knew before the turn that paints it
        let mut before = Vec::new();
        b.until(|b| {
            let now = b.app.picture.as_ref().map(Picture::id);
            if now == old {
                before = b.far.places();
            }
            now != old
        });
        let id = b.app.picture.as_ref().unwrap().id().0;
        assert!(before.contains(&(id, SCREEN)), "{n}: {before:?}");
        assert_eq!(b.far.sees(id).unwrap().cells, Some(SCREEN));
    }
}

#[test]
fn a_picture_the_terminal_says_nothing_about_comes_all_the_same() {
    let mut b = Bench::new(Manner { kitty: true, ..PLAIN }, Wall::default());
    b.ui.pictures_can();
    b.until(|b| b.ui.gallery.colors() == Colors::Full);
    b.ui.set_clock(Clock::Virtual(Duration::ZERO));
    let size = Size::new(4, 4);
    let bytes = plain([1, 2, 3, 0], size);
    b.ui.picture_then(Still::pixels(size, Format::Rgbx, bytes), SCREEN, |picture| picture);
    let turn = |b: &mut Bench, on: u64| {
        b.ui.clock_mut().advance(Duration::from_millis(on));
        b.ui.turn(&mut b.app);
        b.ui.drain();
        b.app.picture.is_some()
    };
    assert!(!turn(&mut b, 0) && !turn(&mut b, 4999));
    // nothing else brings the frame that hands it out
    assert!(b.ui.sleep_limit().is_some_and(|limit| limit <= Duration::from_millis(1)));
    assert!(turn(&mut b, 1));
}

#[test]
fn a_widgets_picture_comes_to_it_or_goes_with_it() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall::default());
    let over = b.ui.open(Wall::default());
    let size = Size::new(4, 4);
    let ask = |b: &mut Bench, wall: Id<Wall>, color: [u8; 4]| {
        let still = Still::pixels(size, Format::Rgbx, plain(color, size));
        b.ui.with(&mut b.app, wall, |_, cx| cx.ui.picture_then(still, SCREEN, |own| Box::new(own)));
    };
    ask(&mut b, over, [1, 2, 3, 0]);
    let wall = b.wall;
    ask(&mut b, wall, [4, 5, 6, 0]);
    b.ui.close(over);
    b.until(|b| b.ui.get(b.wall).unwrap().own.is_some());
    let id = b.ui.get(b.wall).unwrap().own.as_ref().unwrap().id().0;
    assert_eq!(b.far.sees(id).unwrap().rgba, plain([4, 5, 6, 255], size));
    b.until(|b| b.far.keeps() == 1);
}

#[test]
fn frames_paint_only_the_widgets_that_show_them() {
    let size = Size::new(4, 4);
    let mut b = Bench::new(PLAIN, Wall::default());
    let (picture, mut frames) = b.ui.video(size, Format::Rgbx);
    b.app.picture = Some(picture);
    let (_other, mut others) = b.ui.video(size, Format::Rgbx);
    for color in [[1, 2, 3, 0], [4, 5, 6, 0]] {
        // the first frame may find the terminal still thinking
        b.until(|_| frames.put(&plain(color, size), 16));
        let color = Color::rgb(color[0], color[1], color[2]);
        b.until(|b| b.corner() == (color, color));
    }
    let painted = b.painted();
    for _ in 0..10 {
        others.put(&plain([9, 9, 9, 0], size), 16);
        b.turn();
    }
    assert_eq!(b.painted(), painted);
}

#[test]
fn a_picture_in_an_overlay_moves_and_goes_with_it() {
    let size = Size::new(4, 4);
    let mut b = Bench::new(PLAIN, Wall { bare: true, ..Wall::default() });
    let (picture, mut frames) = b.ui.video(size, Format::Rgbx);
    b.app.picture = Some(picture);
    let over = b.ui.open(Wall::default());
    for color in [[1, 2, 3, 0], [4, 5, 6, 0]] {
        b.until(|_| frames.put(&plain(color, size), 16));
        let color = Color::rgb(color[0], color[1], color[2]);
        b.until(|b| b.corner() == (color, color));
    }
    b.ui.close(over);
    b.until(|b| b.ui.screen().get(0, 0).unwrap().is_blank());
}

#[test]
fn a_picture_in_what_a_drag_carries_is_painted_again_with_each_of_its_frames() {
    let size = Size::new(4, 4);
    let mut b = Bench::new(PLAIN, Wall { bare: true, ..Wall::default() });
    let (picture, mut frames) = b.ui.video(size, Format::Rgbx);
    let cells: PaintDrag = Box::new(move |_, canvas| {
        let area = Rect::new(0, 0, 4, 2);
        canvas.picture(area, picture.id(), area, Color::DEFAULT);
        vec![area]
    });
    let look = DragLook { cells: Some(cells), ..DragLook::default() };
    let wall = b.wall;
    assert!(b.ui.begin_drag(wall, DragData { look, ..DragData::default() }, Point::new(0, 0)));
    for color in [[1, 2, 3, 0], [4, 5, 6, 0]] {
        b.until(|_| frames.put(&plain(color, size), 16));
        let color = Color::rgb(color[0], color[1], color[2]);
        b.until(|b| b.corner() == (color, color));
    }
}

/// A drag with a look of both kinds: "cells" beside the pointer, and pictures two cells wide and
/// one high, their left half clear, held in the middle of that.
fn both_looks() -> DragLook {
    let picture = |answer| {
        let half = |alpha| [200, 100, 0, alpha].repeat(10);
        let rgba = [half(0), half(255)].concat().repeat(20);
        let (size, hold) = (Size::new(20, 20), Point::new(5, 10));
        DragPicture { answer, makes_way: false, size, hold, rgba }
    };
    let cells: PaintDrag = Box::new(|drag, canvas| {
        let Point { x, y } = drag.at();
        canvas.text(x, y + 1, "cells", TextStyle::default());
        vec![Rect::new(x, y + 1, 5, 1)]
    });
    let pictures = vec![picture(None), picture(Some(DropEffect::Copy))];
    DragLook { cells: Some(cells), pictures, coming: false }
}

fn row(b: &Bench, y: i32) -> String {
    let cells = (0..SCREEN.w).filter_map(|x| b.ui.screen().get(x, y));
    cells.map(|cell| if cell.place().is_some() { '#' } else { cell.ch() }).collect()
}

/// Moves the held pointer.
fn hold(b: &mut Bench, x: i32, y: i32) {
    b.handle.input(format!("\x1b[<32;{};{}M", x + 1, y + 1).as_bytes());
}

#[test]
fn what_is_dragged_is_the_apps_picture_where_the_terminal_shows_one() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall { letters: true, ..Wall::default() });
    let wall = b.wall;
    b.handle.input(b"\x1b[6;20;10t");
    b.turn();
    let data = DragData { look: both_looks(), ..DragData::default() };
    assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
    // the pointer's own cell shows nothing of it, and what the page says there stays
    b.until(|b| row(b, 1) == "abc#efghijkl");
    assert_eq!(row(&b, 2), "abcdefghijkl");
    let there = |b: &Bench, x, y| b.ui.screen().get(x, y).unwrap();
    let first = there(&b, 3, 1);
    assert_eq!(first.bg, Color::DEFAULT);

    // another place, on another ground
    hold(&mut b, 4, 4);
    b.until(|b| row(b, 4) == "abcde#ghijkl");
    assert_eq!(row(&b, 1), "abcdefghijkl");
    assert_eq!((there(&b, 5, 4).fg, there(&b, 5, 4).bg), (first.fg, BG));

    // for another answer its own picture, and until that has come the last one
    hold(&mut b, 7, 4);
    b.until(|b| {
        let cell = there(b, 8, 4);
        assert!(cell.place().is_some() || there(b, 5, 4).place().is_some());
        cell.place().is_some() && cell.fg != first.fg
    });
    b.ui.cancel_drag();
    b.until(|b| row(b, 4) == "abcdefghijkl");
}

#[test]
fn a_new_look_takes_the_place_of_the_last_once_the_terminal_has_it() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall { letters: true, ..Wall::default() });
    let wall = b.wall;
    b.handle.input(b"\x1b[6;20;10t");
    b.turn();
    let data = DragData { look: both_looks(), ..DragData::default() };
    assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
    let shown = |b: &Bench| {
        let cell = b.ui.screen().get(3, 1).unwrap();
        cell.place().map(|_| cell.fg)
    };
    b.until(|b| shown(b).is_some());
    // twice, the second before the first has got there
    let first = shown(&b);
    for _ in 0..2 {
        assert!(b.ui.set_drag_look(both_looks()));
        b.turn();
        assert!(shown(&b).is_some(), "nothing at the pointer");
    }
    b.until(|b| {
        assert!(shown(b).is_some(), "nothing at the pointer");
        shown(b) != first
    });
    // one without pictures is painted at once
    let look = DragLook { pictures: Vec::new(), ..both_looks() };
    assert!(b.ui.set_drag_look(look));
    b.until(|b| row(b, 2) == "abcellshijkl");
    assert_eq!(row(&b, 1), "abcdefghijkl");
}

/// A terminal that shares its cells, and on the display they are twice as large as the 10 by 20
/// pixels the pointer is reported in.
fn over_the_cells(zemes: Zemes, far: impl FnOnce(&Far)) -> Bench {
    let shares = Manner { zemes, cells: true, ..PLAIN };
    let mut b = Bench::new(shares, Wall { letters: true, ..Wall::default() });
    far(&b.far);
    b.turn();
    for answer in ["\x1b[6;20;10t", "\x1b[?1016;2$y", "\x1b[?1016;1$y"] {
        b.handle.input(answer.as_bytes());
        b.turn();
    }
    b
}

/// Where a record says that the picture is: the first cell and how many, its first pixel from
/// there, and how large it is.
fn lies(record: &[u32; 10]) -> [(i32, i32); 4] {
    let pair = |n: u32| (i32::from(n as u16 as i16), i32::from((n >> 16) as u16 as i16));
    assert_eq!((pair(record[7]), record[8]), ((20, 40), 255 << 16));
    [record[0], record[1], record[3], record[4]].map(pair)
}

const LETTERS: [&str; 6] = [
    "abcdefghijkl",
    "abcdefghijkl",
    "abcdefghijkl",
    "abcdefghijkl",
    "abcdefghijkl",
    "abcdef      ",
];

#[test]
fn what_is_dragged_lies_over_the_letters_at_the_pointers_own_pixel() {
    for zemes in [Zemes::Here, Zemes::Elsewhere] {
        let mut b = over_the_cells(zemes, |far| far.lays_over(20, 40));
        let wall = b.wall;
        let data = DragData { look: both_looks(), ..DragData::default() };
        assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
        // the middle of its cell where no pixel has been told yet
        b.until(|b| b.far.laid_over().len() == 1);
        assert_eq!(lies(&b.far.laid_over()[0]), [(2, 1), (2, 1), (0, 0), (40, 40)], "{zemes:?}");

        // from the middle, at 5 and 10 of a cell's 10 and 20 pixels, in the display's own
        let moves = [
            ((28, 23), [(2, 0), (3, 2), (6, 26), (40, 40)]),
            ((29, 23), [(2, 0), (3, 2), (8, 26), (40, 40)]),
            ((25, 30), [(2, 1), (2, 1), (0, 0), (40, 40)]),
            // cut at the screen's edges it stays where it is
            ((1, 2), [(0, 0), (2, 1), (-8, -16), (40, 40)]),
            ((119, 119), [(11, 5), (1, 1), (8, 18), (40, 40)]),
        ];
        for ((x, y), want) in moves {
            b.handle.input(format!("\x1b[<32;{};{}M", x + 1, y + 1).as_bytes());
            let there = |b: &Bench| matches!(&b.far.laid_over()[..], [one] if lies(one) == want);
            b.until(|b| {
                let page: Vec<_> = (0..SCREEN.h).map(|y| row(b, y)).collect();
                assert_eq!(page, LETTERS, "{zemes:?} at {x}, {y}");
                there(b)
            });
            let id = b.far.laid_over()[0][5];
            assert!(b.far.sees(id).is_some(), "{zemes:?} at {x}, {y}");
        }
        b.ui.cancel_drag();
        b.until(|b| b.far.laid_over().is_empty());
        assert_eq!(b.far.broken(), Vec::<String>::new());
    }
}

/// A layer over the cells it names.
#[derive(Default)]
struct Lid {
    at: Rect,
    dims: bool,
    /// Shows the app's picture.
    shows: bool,
    /// Casts a shadow.
    casts: bool,
}

impl Widget<Mine> for Lid {
    type Event = ();

    fn overlay(&self) -> Overlay {
        let (shadow, dims) = (self.casts, self.dims);
        Overlay { shadow, animates: false, dims, ..Overlay::default() }
    }

    fn overlay_box(&self, _cx: &View<'_, Mine>, _screen: Rect) -> Option<Rect> {
        Some(self.at)
    }

    fn paint(&mut self, cx: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        canvas.fill(BG);
        if let Some(picture) = cx.app.picture.as_ref().filter(|_| self.shows) {
            // as large as the wall has it: a terminal shows it at one size
            let all = Rect::new(0, 0, SCREEN.w, SCREEN.h);
            canvas.picture(all, picture.id(), all, BG);
        }
    }
}

/// Over a corner of the screen.
const FAR_OFF: Lid = Lid { at: Rect::new(8, 4, 2, 1), dims: false, shows: false, casts: false };

#[test]
fn a_layer_opened_during_a_drag_hides_the_picture_below_it() {
    let mut b = over_the_cells(Zemes::Here, |far| far.lays_over(20, 40));
    let wall = b.wall;
    let data = DragData { look: both_looks(), ..DragData::default() };
    assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
    b.until(|b| b.far.laid_over().len() == 1);
    let above = b.ui.open(Lid { at: Rect::new(3, 1, 4, 2), ..Lid::default() });
    b.until(|b| matches!(&b.far.laid_over()[..], [one] if lies(one)[1] == (1, 1)));
    assert_eq!(lies(&b.far.laid_over()[0]), [(2, 1), (1, 1), (0, 0), (40, 40)]);
    b.ui.close(above);
    b.until(|b| matches!(&b.far.laid_over()[..], [one] if lies(one)[1] == (2, 1)));
}

#[test]
fn what_is_dragged_goes_faint_with_the_page_below_a_dimming_layer() {
    let mut b = over_the_cells(Zemes::Here, |far| far.lays_over(20, 40));
    let wall = b.wall;
    let data = DragData { look: both_looks(), ..DragData::default() };
    assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
    b.until(|b| b.far.laid_over().len() == 1);
    let bright = b.far.laid_over()[0];
    assert_eq!(bright[8], 255 << 16);
    let above = b.ui.open(Lid { dims: true, ..FAR_OFF });
    b.until(|b| matches!(&b.far.laid_over()[..], [one] if one[8] != bright[8]));
    let mut faint = bright;
    faint[8] = 127 << 16;
    assert_eq!(b.far.laid_over(), [faint]);
    b.ui.close(above);
    b.until(|b| b.far.laid_over() == [bright]);
}

#[test]
fn what_is_dragged_goes_into_the_cells_where_none_lies_over_them() {
    let start = |b: &mut Bench| {
        let data = DragData { look: both_looks(), ..DragData::default() };
        assert!(b.ui.begin_drag(b.wall, data, Point::new(2, 1)));
    };
    let mut b = over_the_cells(Zemes::Here, |far| far.paints_masks(20, 40));
    start(&mut b);
    b.until(|b| row(b, 1) == "abc#efghijkl");
    assert_eq!((b.far.laid_over(), b.far.broken()), (Vec::new(), Vec::new()));

    // and from one to the other while it is held
    let mut b = over_the_cells(Zemes::Here, |far| far.lays_over(20, 40));
    start(&mut b);
    b.until(|b| b.far.laid_over().len() == 1);
    assert_eq!(row(&b, 1), LETTERS[1]);
    b.ui.allow_shared_cells(false);
    b.until(|b| row(b, 1) == "abc#efghijkl");
    // moved meanwhile, so that no record from before is taken for the new one
    b.handle.input(b"\x1b[<32;66;91M");
    b.until(|b| row(b, 4) == "abcdefg#ijkl");
    b.ui.allow_shared_cells(true);
    b.until(|b| matches!(&b.far.laid_over()[..], [one] if lies(one)[0] == (6, 4)));
    assert_eq!(row(&b, 4), LETTERS[4]);
}

#[test]
fn the_shadow_of_what_is_dragged_falls_beside_the_letters() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall { letters: true, ..Wall::default() });
    let wall = b.wall;
    b.handle.input(b"\x1b[6;20;10t");
    b.turn();
    // three cells wide and two high, the middle one of the upper row solid
    let alpha = |x, y| if (10..20).contains(&x) && y < 20 { 255 } else { 90 };
    let pixels = (0..40).flat_map(|y| (0..30).map(move |x| (x, y)));
    let rgba = pixels.flat_map(|(x, y)| [200, 100, 0, alpha(x, y)]).collect();
    let (size, hold) = (Size::new(30, 40), Point::new(15, 10));
    let picture = DragPicture { answer: None, makes_way: false, size, hold, rgba };
    let look = DragLook { pictures: vec![picture], ..DragLook::default() };
    assert!(b.ui.begin_drag(wall, DragData { look, ..DragData::default() }, Point::new(6, 4)));
    b.until(|b| row(b, 4) == "abcdef#hijkl");
    assert_eq!(row(&b, 5), "abcdef##    ");
}

#[test]
fn what_is_dragged_is_painted_in_cells_where_the_terminal_shows_no_pictures() {
    let mut b = Bench::new(PLAIN, Wall { letters: true, ..Wall::default() });
    let wall = b.wall;
    b.handle.input(b"\x1b[6;20;10t");
    let data = DragData { look: both_looks(), ..DragData::default() };
    assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
    b.until(|b| row(b, 2) == "abcellshijkl");
    assert_eq!(row(&b, 1), "abcdefghijkl");
}

#[test]
fn nothing_shows_of_what_is_dragged_until_its_look_has_come() {
    let kitty = Manner { kitty: true, ..PLAIN };
    for (manner, shown) in [(kitty, "abc#efghijkl"), (PLAIN, "abcdefghijkl")] {
        let mut b = Bench::new(manner, Wall { letters: true, ..Wall::default() });
        let wall = b.wall;
        b.handle.input(b"\x1b[6;20;10t");
        b.turn();
        let page = |b: &Bench| (0..SCREEN.h).map(|y| row(b, y)).collect::<Vec<_>>();
        let before = page(&b);
        let look = DragLook { coming: true, ..DragLook::default() };
        let data = DragData { label: "file".into(), look, ..DragData::default() };
        assert!(b.ui.begin_drag(wall, data, Point::new(2, 1)));
        for _ in 0..3 {
            b.turn();
            assert_eq!(page(&b), before);
        }
        assert!(b.ui.set_drag_look(both_looks()));
        let below = if shown.contains('#') { "abcdefghijkl" } else { "abcellshijkl" };
        b.until(|b| row(b, 1) == shown && row(b, 2) == below);
    }
}

#[test]
fn a_widget_hears_what_the_terminal_can() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall { asks: true, ..Wall::default() });
    b.turn();
    b.handle.input(b"\x1b[6;20;10t");
    let want = Graphics { colors: Colors::Full, cell: Size::new(10, 20) };
    b.until(|b| b.ui.get(b.wall).unwrap().can == Some(want));
}

#[test]
fn an_app_without_pictures_asks_for_shared_cells_at_most() {
    for allowed in [true, false] {
        let mut ui = Ui::new(SCREEN.w, SCREEN.h);
        ui.root(Wall::default());
        ui.allow_shared_cells(allowed);
        ui.set_clock(crate::anim::Clock::Virtual(Duration::ZERO));
        let terminal = HeadlessTerminal::new(SCREEN).unwrap();
        let handle = terminal.handle();
        ui.connect(terminal).unwrap();
        ui.turn(&mut Mine { picture: None });
        ui.drain();
        let out = String::from_utf8(handle.take_output()).unwrap();
        assert!(!out.contains("\x1b_G") && !out.contains("\x1b[c"), "{out:?}");
        assert_eq!(out.matches("\x1bP").count(), usize::from(allowed), "{out:?}");
        assert_eq!(out.contains("\x1bP+q7a656d6573\x1b\\"), allowed, "{out:?}");
    }
}

#[test]
fn a_widget_that_wants_to_know_is_enough_to_have_the_terminal_asked() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall { asks: true, ..Wall::default() });
    // one frame, for an app at rest draws no second one
    b.turn();
    assert!(b.ui.sleep_limit().is_some_and(|limit| limit <= GRACE));
    let colors = |b: &Bench| b.ui.get(b.wall).unwrap().can.map(|can| can.colors);
    assert_eq!(colors(&b), Some(Colors::Blocks));
    b.turn();
    assert_eq!(colors(&b), Some(Colors::Full));
}

#[test]
fn a_picture_made_before_the_terminal_is_there_goes_to_each_one_that_comes() {
    let (size, bytes) = (Size::new(3, 3), plain([10, 20, 30, 0], Size::new(3, 3)));
    let kitty = Manner { kitty: true, ..PLAIN };
    let still = Still::pixels(size, Format::Rgbx, bytes);
    let mut b = Bench::after(kitty, Wall::default(), |ui| Some(ui.picture(still)));
    let id = b.app.picture.as_ref().unwrap().id().0;
    b.until(|b| b.far.sees(id).is_some());

    // another terminal has none of what the last one was sent
    b.far = Far::new(kitty);
    b.ui.reattach();
    name(&b.handle, kitty);
    b.until(|b| b.far.sees(id).is_some());

    b.far = Far::new(kitty);
    assert_eq!(b.ui.run_external(&mut Command::new("true"), false), Some(0));
    b.until(|b| b.far.sees(id).is_some());
}

#[test]
fn a_silent_terminal_is_not_waited_for() {
    let mut b = Bench::new(Manner { silent: true, ..PLAIN }, Wall::default());
    let (color, size) = ([7, 8, 9, 0], Size::new(2, 2));
    b.app.picture = Some(b.ui.picture(Still::pixels(size, Format::Rgbx, plain(color, size))));
    assert!(b.ui.sleep_limit().is_some_and(|limit| limit <= GRACE));
    b.until(|b| b.corner() == (Color::rgb(7, 8, 9), Color::rgb(7, 8, 9)));
    b.turn();
    assert_eq!(b.ui.gallery.deadline(), None);
}

#[test]
fn a_picture_keeps_to_the_inside_of_a_widget_with_a_margin() {
    let mut b = Bench::new(PLAIN, Wall { framed: true, ..Wall::default() });
    let (size, color) = (Size::new(4, 4), Color::rgb(1, 2, 3));
    let (picture, mut frames) = b.ui.video(size, Format::Rgbx);
    b.app.picture = Some(picture);
    b.until(|_| frames.put(&plain([1, 2, 3, 0], size), 16));
    b.until(|b| b.ui.screen().get(1, 1).unwrap().fg == color);
    for (y, x) in (0..SCREEN.h).flat_map(|y| (0..SCREEN.w).map(move |x| (y, x))) {
        let within = (1..SCREEN.w - 1).contains(&x) && (1..SCREEN.h - 1).contains(&y);
        let blank = b.ui.screen().get(x, y).unwrap().is_blank();
        assert_eq!(blank, !within, "{x},{y}");
    }
}

/// Adds a view with a video in it to `host`.
fn view(host: &mut AppHost<Mine>) -> (ViewId, Id<Wall>, Frames, HeadlessHandle) {
    let mut ui = Ui::new(SCREEN.w, SCREEN.h);
    let wall = ui.root(Wall::default());
    let (picture, frames) = ui.video(Size::new(4, 4), Format::Rgbx);
    let terminal = HeadlessTerminal::new(SCREEN).unwrap();
    let handle = terminal.handle();
    let id = host.add(ui, Mine { picture: Some(picture) }, terminal).unwrap();
    (id, wall, frames, handle)
}

#[test]
fn in_a_host_a_frame_wakes_only_the_view_that_shows_it() {
    let mut host = AppHost::<Mine>::new().unwrap();
    let (one, wall, mut frames, _one) = view(&mut host);
    let (other, others, _frames, _other) = view(&mut host);
    let end = Instant::now() + Duration::from_secs(20);
    let pass = |host: &mut AppHost<Mine>| {
        assert!(Instant::now() < end, "it did not happen");
        std::thread::sleep(Duration::from_millis(1));
        host.run_once()
    };
    // these terminals never answer: only the time they are given ends the wait
    let waits = |host: &mut AppHost<Mine>, id| host.view_mut(id).unwrap().0.next_deadline();
    while waits(&mut host, one).is_some() || waits(&mut host, other).is_some() {
        pass(&mut host);
    }
    while pass(&mut host) {}
    let painted = |host: &mut AppHost<Mine>, id, wall| {
        host.view_mut(id).unwrap().0.get::<Wall>(wall).unwrap().painted
    };
    let before = (painted(&mut host, one, wall), painted(&mut host, other, others));
    while pass(&mut host) {}

    assert!(frames.put(&plain([1, 2, 3, 0], Size::new(4, 4)), 16));
    while !pass(&mut host) {}
    while pass(&mut host) {}
    let after = (painted(&mut host, one, wall), painted(&mut host, other, others));
    assert_eq!(after, (before.0 + 1, before.1));

    // the view goes before its app does, which still holds the picture
    assert!(host.remove(one));
    assert_eq!(frames.wait(Duration::ZERO), Wait::Over);
}

/// Whether the picture's cell in the corner is there, and faint.
fn corner_is_faint(b: &Bench) -> Option<bool> {
    let cell = b.ui.screen().get(0, 0).unwrap();
    cell.place().map(|_| cell.style().has(Style::FAINT))
}

#[test]
fn a_picture_below_a_dimming_layer_stays_and_is_seen_at_half_its_strength() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let elsewhere = Manner { zemes: Zemes::Elsewhere, ..PLAIN };
    let both = Manner { kitty: true, files: true, ..elsewhere };
    let size = Size::new(9, 5);
    let half = |seen: Seen| {
        let halved = seen.rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2], p[3].div_ceil(2)]);
        Seen { rgba: halved.collect(), ..seen }
    };
    for manner in [kitty, Manner { files: true, ..kitty }, elsewhere, both] {
        for kind in ["png", "pixels", "video"] {
            let mut b = Bench::new(manner, Wall::default());
            let dims = manner.zemes != Zemes::No;
            if dims {
                b.far.dims_pictures();
            }
            b.turn();
            let mut frames = None;
            let picture = match kind {
                "png" => b.ui.picture(Still::png(png::tests::all()[0].1.clone())),
                "pixels" => {
                    let bytes = plain([10, 20, 30, 200], size);
                    b.ui.picture(Still::pixels(size, Format::Rgba, bytes))
                }
                _ => {
                    let (picture, its) = b.ui.video(size, Format::Rgbx);
                    frames = Some(its);
                    picture
                }
            };
            let id = picture.id().0;
            b.app.picture = Some(picture);
            b.ui.invalidate_all();
            let mut put = |b: &mut Bench, red: u8| {
                let Some(frames) = &mut frames else { return };
                b.until(|_| frames.put(&plain([red, 20, 30, 0], size), size.w as usize * 4));
                b.until(|b| b.far.sees(id).is_some_and(|seen| seen.rgba[0] == red));
            };
            put(&mut b, 1);
            b.until(|b| b.far.sees(id).is_some() && corner_is_faint(b) == Some(false));
            let mut bright = b.far.sees(id).unwrap();

            for red in [2, 4] {
                let above = b.ui.open(Lid { dims: true, ..FAR_OFF });
                let want = if dims { bright.clone() } else { half(bright.clone()) };
                b.until(|b| {
                    assert!(b.far.sees(id).is_some(), "{manner:?} {kind}: a gap");
                    b.far.sees(id).as_ref() == Some(&want) && corner_is_faint(b) == Some(true)
                });
                // a video goes on faint
                put(&mut b, red);
                let seen = b.far.sees(id).unwrap();
                assert_eq!(seen.rgba[3], want.rgba[3], "{manner:?} {kind}");

                b.ui.close(above);
                put(&mut b, red + 1);
                bright.rgba =
                    if kind == "video" { plain([red + 1, 20, 30, 255], size) } else { bright.rgba };
                b.until(|b| {
                    b.far.sees(id).as_ref() == Some(&bright) && corner_is_faint(b) == Some(false)
                });
            }
            assert_eq!(b.far.broken(), Vec::<String>::new());
        }
    }
}

#[test]
fn a_picture_that_a_dimming_layer_shows_itself_stays_bright() {
    let size = Size::new(9, 5);
    let mut b = Bench::new(Manner { kitty: true, ..PLAIN }, Wall::default());
    let still = Still::pixels(size, Format::Rgbx, plain([1, 20, 30, 0], size));
    b.ui.picture_then(still, SCREEN, |picture| picture);
    b.until(Bench::shows_one);
    b.ui.open(Lid { dims: true, shows: true, ..FAR_OFF });
    b.until(|b| corner_is_faint(b) == Some(true));
    for _ in 0..20 {
        b.turn();
        assert_eq!(b.far.images, "T");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_picture_is_bright_again_however_late_the_terminal_answers() {
    let size = Size::new(9, 5);
    for files in [false, true] {
        let mut b = Bench::new(Manner { kitty: true, files, ..PLAIN }, Wall::default());
        let still = Still::pixels(size, Format::Rgbx, plain([1, 20, 30, 0], size));
        b.ui.picture_then(still, SCREEN, |picture| picture);
        b.until(Bench::shows_one);
        let id = b.app.picture.as_ref().unwrap().id().0;
        b.far.fail(Fault::Late);
        for _ in 0..4 {
            let above = b.ui.open(Lid { dims: true, ..FAR_OFF });
            b.until(|b| corner_is_faint(b) == Some(true));
            for _ in 0..5 {
                b.turn();
                std::thread::sleep(Duration::from_millis(1));
            }
            b.ui.close(above);
            b.until(|b| corner_is_faint(b) == Some(false));
        }
        let alpha = |b: &Bench| b.far.sees(id).unwrap().rgba[3];
        b.far.let_go(9);
        b.until(|b| alpha(b) == 255);
        for _ in 0..20 {
            b.turn();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(alpha(&b), 255);
    }
}

/// The parts of pictures among the shapes of the screen, in their order: where, the row and
/// column of the picture in the first cell, and whether faint.
fn parts(b: &Bench) -> Vec<(Rect, (u16, u16), bool)> {
    let parts = b.ui.screen().shapes().iter().filter(|shape| shape.kind == Kind::Among);
    parts.map(|s| (s.area, (s.among.row, s.among.column), s.among.faint)).collect()
}

/// A terminal that shares its cells, with a picture on them, as `far` says.
fn pictured(zemes: Zemes, far: impl FnOnce(&Far)) -> Bench {
    let mut b = Bench::new(Manner { zemes, cells: true, ..PLAIN }, Wall::default());
    far(&b.far);
    let size = Size::new(9, 5);
    let still = Still::pixels(size, Format::Rgbx, plain([1, 20, 30, 0], size));
    b.ui.picture_then(still, SCREEN, |picture| picture);
    b.until(|b| b.ui.screen().get(0, 0).unwrap().place().is_some() && b.far.shows_cells());
    b
}

#[test]
fn a_box_and_its_shadow_lie_on_the_picture_below_them() {
    for zemes in [Zemes::Here, Zemes::Elsewhere] {
        let mut b = pictured(zemes, Far::shows_among);
        assert_eq!(parts(&b), []);
        let id = b.app.picture.as_ref().unwrap().id().0;
        let first = b.ui.open(Lid { at: Rect::new(3, 1, 4, 2), casts: true, ..Lid::default() });
        b.until(|b| b.far.among().len() == 1);
        let around = (Rect::new(1, 0, 8, 4), (0, 1), false);
        assert_eq!(parts(&b), [around]);
        assert_eq!(b.far.among()[0], [1, 4 << 16 | 8, 11, 1, 0, id, 0, 0, 0, 0]);
        // the shadow and the box after it
        let kinds = |b: &Bench| -> Vec<Kind> {
            let shapes = b.ui.screen().shapes().iter();
            shapes.map(|s| s.kind).filter(|kind| *kind != Kind::Ground).collect()
        };
        assert_eq!(kinds(&b), [Kind::Among, Kind::Shadow, Kind::Box]);
        // no cell in reach of it shows the picture itself, and every other does
        let own = |b: &Bench| -> String {
            let cells = (0..6).flat_map(|y| (0..11).map(move |x| (x, y)));
            let mark = |(x, y)| match b.ui.screen().get(x, y).unwrap().place() {
                Some(_) if b.ui.screen().mark(x, y) == GROUND | CHARACTER => '.',
                Some(_) => '#',
                None => ' ',
            };
            cells.map(mark).collect()
        };
        let mut want = [
            "#........##",
            "#..    ..##",
            "#..    ..##",
            "#........##",
            "###########",
            "###########",
        ];
        assert_eq!(own(&b), want.concat());

        // another lies on what the first one's shadow lies on, and that shadow stays
        let second = b.ui.open(Lid { at: Rect::new(6, 2, 3, 2), casts: true, ..Lid::default() });
        b.until(|b| b.far.among().len() == 3);
        let more = [(Rect::new(9, 1, 2, 3), (1, 9), false), (Rect::new(4, 4, 7, 1), (4, 4), false)];
        assert_eq!(parts(&b), [around, more[0], more[1]]);
        let order = [
            Kind::Among,
            Kind::Shadow,
            Kind::Box,
            Kind::Among,
            Kind::Among,
            Kind::Shadow,
            Kind::Box,
        ];
        assert_eq!(kinds(&b), order);
        want = [
            "#........##",
            "#..    ....",
            "#..      ..",
            "#.....   ..",
            "####.......",
            "###########",
        ];
        assert_eq!(own(&b), want.concat());

        b.ui.close(second);
        b.ui.close(first);
        b.until(|b| b.far.among().is_empty());
        assert!(own(&b).chars().all(|c| c == '#'));
        assert_eq!(b.far.broken(), Vec::<String>::new());
    }
}

#[test]
fn a_picture_under_a_box_goes_faint_with_the_page() {
    let mut b = pictured(Zemes::Here, |far| {
        far.shows_among();
        far.dims_pictures();
    });
    b.ui.open(Lid { at: Rect::new(3, 1, 4, 2), casts: true, ..Lid::default() });
    b.until(|b| b.far.among().len() == 1);
    let above = b.ui.open(Lid { dims: true, ..FAR_OFF });
    // both that of the first box and the one the dimming layer itself lies on
    b.until(|b| b.far.among().len() == 2);
    let faint = [(Rect::new(1, 0, 8, 4), (0, 1), true), (FAR_OFF.at, (4, 8), true)];
    assert_eq!(parts(&b), faint);
    assert!(b.far.among().iter().all(|record| record[2] == 0x10B));
    assert_eq!(b.ui.screen().mark(1, 0), GROUND | CHARACTER);
    b.ui.close(above);
    b.until(|b| b.far.among().len() == 1);
    assert_eq!(parts(&b), [(Rect::new(1, 0, 8, 4), (0, 1), false)]);
}

#[test]
fn a_terminal_that_paints_no_pictures_among_the_shapes_gets_them_in_the_cells() {
    let mut b = pictured(Zemes::Here, Far::draws_shapes);
    b.ui.open(Lid { at: Rect::new(3, 1, 4, 2), casts: true, ..Lid::default() });
    let there = |s: &Shape| s.kind == Kind::Shadow;
    b.until(|b| b.ui.screen().shapes().iter().any(there));
    assert_eq!(parts(&b), []);
    let screen = b.ui.screen();
    assert!(screen.get(2, 1).unwrap().place().is_some());
    assert_eq!(screen.mark(2, 1) & CHARACTER, 0);
    // nor one the app allows no shapes
    let mut b = pictured(Zemes::Here, Far::shows_among);
    b.ui.open(Lid { at: Rect::new(3, 1, 4, 2), casts: true, ..Lid::default() });
    b.until(|b| b.far.among().len() == 1);
    b.ui.allow_shapes(false);
    b.until(|b| b.far.among().is_empty());
    assert_eq!((parts(&b), b.ui.screen().mark(2, 1)), (Vec::new(), 0));
}
