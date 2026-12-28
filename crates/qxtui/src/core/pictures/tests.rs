use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use super::*;
use crate::core::canvas::Canvas;
use crate::core::{Id, View, Widget};
use crate::render::{CellBuffer, image};
use crate::terminal::pictures::tests::far::{Cards, Far, Manner, Seen, Zemes};
use crate::terminal::{HeadlessHandle, HeadlessTerminal};
use crate::{Color, Rect};

const SCREEN: Size = Size::new(12, 6);
const BG: Color = Color::palette(4);

#[derive(Default)]
struct Mine {
    picture: Option<Picture>,
}

impl App for Mine {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: ()) {}
}

/// Paints one picture over all of itself but the last column.
#[derive(Default)]
struct Wall {
    painted: u32,
    can: Option<Graphics>,
    asks: bool,
    bare: bool,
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
        if let Some(picture) = cx.app.picture.as_ref().filter(|_| !self.bare) {
            canvas.picture(all, picture.id(), Rect { w: size.w - 1, ..all }, BG);
        }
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
};

impl Bench {
    fn new(manner: Manner, wall: Wall) -> Self {
        let mut ui = Ui::new(SCREEN.w, SCREEN.h);
        let wall = ui.root(wall);
        let terminal = HeadlessTerminal::new(SCREEN).unwrap();
        let handle = terminal.handle();
        // it says who it is, so that the tests don't depend on where they run
        handle.input(if manner.kitty {
            b"\x1bP>|kitty(0.40)\x1b\\"
        } else {
            b"\x1bP>|foot(1.2)\x1b\\"
        });
        ui.connect(terminal).unwrap();
        Self { ui, app: Mine::default(), wall, far: Far::new(manner), handle }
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

    fn painted(&self) -> u32 {
        self.ui.get(self.wall).unwrap().painted
    }

    /// The colours of the cell in the corner, where it is painted in cells.
    fn corner(&self) -> (Color, Color) {
        let cell = self.ui.screen().get(0, 0).unwrap();
        if cell.ch() == '█' { (cell.fg, cell.fg) } else { (cell.fg, cell.bg) }
    }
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
fn a_widget_hears_what_the_terminal_can() {
    let kitty = Manner { kitty: true, ..PLAIN };
    let mut b = Bench::new(kitty, Wall { asks: true, ..Wall::default() });
    b.turn();
    b.handle.input(b"\x1b[6;20;10t");
    let want = Graphics { colors: Colors::Full, cell: Size::new(10, 20) };
    b.until(|b| b.ui.get(b.wall).unwrap().can == Some(want));
}

#[test]
fn an_app_without_pictures_asks_nothing() {
    let mut b = Bench::new(PLAIN, Wall::default());
    b.ui.turn(&mut b.app);
    b.ui.drain();
    let out = b.handle.take_output();
    let asks = |what: &[u8]| out.windows(what.len()).any(|part| part == what);
    assert!(!asks(b"\x1b_G") && !asks(b"\x1bP"));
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
