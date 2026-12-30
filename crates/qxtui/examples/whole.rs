//! The program of the whole-package timing (scripts/whole): the twin of parity/whole, the same
//! scenes with the same content.
//!
//!     whole SCENE HZ [escapes]
//!
//! SCENE is keys, scroll, burst, hover, popup, picture or still. It writes its size to `size`
//! and runs until it is ended. With `escapes` it takes nothing over shared memory, as in a
//! terminal without Zemes.

use std::collections::VecDeque;
use std::error::Error;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::thread;
use std::time::Duration;

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{App, Id, OverlaySettings, Picture, Styled, Ui, View, Widget};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::{Format, Frames, Ways};
use qxtui::terminal::{KeyEvent, PosixTerminal};
use qxtui::widgets::{Container, Modal, TreeItem, TreeView};
use qxtui::{Color, Rect, Size};

const BACK: Color = Color::rgb(16, 18, 24);
const FRONT: Color = Color::rgb(200, 205, 215);
const INKS: [Color; 5] = [
    Color::rgb(198, 120, 221),
    Color::rgb(97, 175, 239),
    Color::rgb(152, 195, 121),
    Color::rgb(229, 192, 123),
    Color::rgb(171, 178, 191),
];
const WORDS: [&str; 12] = [
    "let",
    "frame",
    "=",
    "buffer.diff(&last)",
    "if",
    "row",
    "{",
    "return",
    "Some(cell)",
    "}",
    "// kept",
    "width",
];
const PICTURE: Size = Size::new(640, 360);
const PLACE: Size = Size::new(80, 22);
/// What a burst writes.
const BURST: u32 = 200_000;
const KEPT: usize = 200;

#[derive(Clone, Copy, PartialEq)]
enum Scene {
    Keys,
    Scroll,
    Burst,
    Hover,
    Popup,
    Picture,
    Still,
}

enum Msg {
    Tick,
    Line(u32),
}

struct Whole {
    scene: Scene,
    tick: u32,
    keys: u32,
    offset: u32,
    log: VecDeque<u32>,
    /// How many bursts have arrived whole.
    bursts: u32,
    picture: Option<(Picture, Frames)>,
}

/// One line of the text every scene shows, the same as the C# program's.
fn code(n: u32, out: &mut Vec<(i32, &'static str, Color)>) {
    out.clear();
    let mut x = 7 + (n % 4) as i32 * 4;
    for k in 0..6 {
        let pick = (n.wrapping_mul(31).wrapping_add(k * 7) % WORDS.len() as u32) as usize;
        out.push((x, WORDS[pick], INKS[((n + k) % 5) as usize]));
        x += WORDS[pick].len() as i32 + 1;
    }
}

fn style(fg: Color, bg: Color) -> TextStyle {
    TextStyle { fg, bg, bold: false }
}

fn line(canvas: &mut Canvas<'_>, y: i32, n: u32, words: &mut Vec<(i32, &'static str, Color)>) {
    canvas.text(0, y, &format!("{n:06}"), style(INKS[4], BACK));
    code(n, words);
    for &(x, word, ink) in words.iter() {
        canvas.text(x, y, word, style(ink, BACK));
    }
}

struct Header;

impl Styled for Header {}

impl Widget<Whole> for Header {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Whole>, canvas: &mut Canvas<'_>) {
        let w = canvas.size().w;
        canvas.fill(BACK);
        canvas.text(0, 0, " ", style(FRONT, Color::rgb(255, 0, 255)));
        canvas.text(2, 0, "whole package", style(FRONT, BACK));
        if matches!(cx.app.scene, Scene::Keys | Scene::Picture) {
            let room = (w - 31).max(1);
            let at = 30 + (cx.app.tick % room as u32) as i32;
            for x in 30..w - 1 {
                canvas.text(x, 0, if x == at { "█" } else { "─" }, style(INKS[1], BACK));
            }
        }
    }

    fn watch(&self, cx: &View<'_, Whole>) -> u64 {
        u64::from(cx.app.tick)
    }
}

struct Footer;

impl Styled for Footer {}

impl Widget<Whole> for Footer {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Whole>, canvas: &mut Canvas<'_>) {
        let w = canvas.size().w;
        let app = cx.app;
        canvas.fill(BACK);
        if app.keys > 0 {
            let ground =
                [Color::rgb(230, 230, 230), Color::rgb(230, 120, 40)][(app.keys % 2) as usize];
            canvas.fill_rect(Rect::new(10, 0, 10, 1), ground);
            canvas.text(10, 0, &format!("k{}", app.keys), style(BACK, ground));
        }
        if app.bursts > 0 {
            // a colour of its own for each, so that one burst's end isn't taken for the next
            let ground =
                [Color::rgb(40, 120, 230), Color::rgb(40, 200, 80)][(app.bursts % 2) as usize];
            canvas.fill_rect(Rect::new(30, 0, 10, 1), ground);
        }
        if app.scene == Scene::Picture {
            canvas.text(50, 0, &format!("t{}", app.tick % 1000), style(FRONT, BACK));
        }
        canvas.text(w - 1, 0, " ", style(FRONT, Color::rgb(0, 255, 255)));
    }

    fn watch(&self, cx: &View<'_, Whole>) -> u64 {
        let mut state = DefaultHasher::new();
        let app = cx.app;
        let tick = app.tick * u32::from(app.scene == Scene::Picture);
        (app.keys, app.bursts, tick).hash(&mut state);
        state.finish()
    }
}

struct Body;

impl Styled for Body {}

impl Widget<Whole> for Body {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Whole>, canvas: &mut Canvas<'_>) {
        let h = canvas.size().h;
        let app = cx.app;
        let mut words = Vec::new();
        canvas.fill(BACK);
        match app.scene {
            Scene::Burst => {
                for (y, &n) in
                    app.log.iter().skip(app.log.len().saturating_sub(h as usize)).enumerate()
                {
                    line(canvas, y as i32, n, &mut words);
                }
            }
            Scene::Picture => {
                if let Some((picture, _)) = &app.picture {
                    let area = Rect::new(0, 0, PLACE.w, PLACE.h);
                    canvas.picture(area, picture.id(), area, BACK);
                }
            }
            _ => {
                for y in 0..h {
                    line(canvas, y, app.offset + y as u32, &mut words);
                }
            }
        }
    }

    fn watch(&self, cx: &View<'_, Whole>) -> u64 {
        let mut state = DefaultHasher::new();
        let app = cx.app;
        (app.offset, app.log.back()).hash(&mut state);
        state.finish()
    }
}

/// The next frame of the video: a gradient that wanders, the same bytes as the C# program's.
fn draw(frames: &mut Frames, tick: u32) {
    let Some(mut frame) = frames.begin() else { return };
    let (pixels, stride) = frame.rows().whole();
    for (y, row) in pixels.chunks_mut(stride).take(PICTURE.h as usize).enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().take(PICTURE.w as usize).enumerate()
        {
            let moved = x as u32 + tick * 4;
            // blue first
            *pixel = [(moved / 3) as u8, (y * 255 / 360) as u8, (moved / 5 + y as u32) as u8, 255];
        }
    }
    frame.show(&[]);
}

impl App for Whole {
    type Msg = Msg;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Tick => {
                self.tick += 1;
                if let Some((_, frames)) = &mut self.picture {
                    draw(frames, self.tick);
                }
            }
            Msg::Line(n) => {
                if self.log.len() == KEPT {
                    self.log.pop_front();
                }
                self.log.push_back(n);
                if (n + 1) % BURST == 0 {
                    self.bursts += 1;
                }
            }
        }
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        match (self.scene, key.ch) {
            (Scene::Keys | Scene::Picture, _) => self.keys += 1,
            (Scene::Scroll, 'j') => self.offset += 1,
            (Scene::Burst, 'b') => {
                let sender = ui.sender();
                let from = self.bursts * BURST;
                thread::spawn(move || (from..from + BURST).for_each(|n| sender.post(Msg::Line(n))));
            }
            (Scene::Popup, 'o') => {
                let mut modal = Modal::<Self>::new("Pop-up").chip("ok");
                for n in 0..6 {
                    modal = modal.line(format!("line {n} of a pop-up that can be moved"));
                }
                ui.open(modal);
            }
            _ => {}
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let name = args.next().ok_or("whole SCENE HZ")?;
    let scene = match name.as_str() {
        "keys" => Scene::Keys,
        "scroll" => Scene::Scroll,
        "burst" => Scene::Burst,
        "hover" => Scene::Hover,
        "popup" => Scene::Popup,
        "picture" => Scene::Picture,
        "still" => Scene::Still,
        _ => return Err("which scene?".into()),
    };
    let hz: f64 = args.next().ok_or("whole SCENE HZ")?.parse()?;
    let how: Vec<String> = args.collect();
    let escapes = how.iter().any(|word| word == "escapes");
    let own_look = how.iter().any(|word| word == "own-look");

    let mut ui = Ui::new(80, 24);
    if escapes {
        ui.allow_shared_cells(false);
        ui.allow_pictures(Ways { shared: false, ..Ways::default() });
    }
    ui.connect(PosixTerminal::new()?)?;
    ui.set_frame_rate(Some(hz));
    // the C# library's default, so that all columns show the same colours
    ui.set_theme(Theme::NIGHT);
    // and the same picture behind the pop-up: its flat ground, not the port's faded page
    ui.set_overlay_settings(OverlaySettings { original_look: !own_look, ..ui.overlay_settings() });
    let root: Id<_> = ui.root(Container::column());
    ui.add(root, Header.height(1));
    let tree = if scene == Scene::Hover {
        let mut top = TreeItem::new(0u32, "items");
        for i in 1..=200u32 {
            top = top.child(TreeItem::new(i, format!("item {i}: {}", WORDS[i as usize % 12])));
        }
        Some(ui.add(root, TreeView::new(top).without_root().grow(1.0)))
    } else {
        ui.add(root, Body.grow(1.0));
        None
    };
    ui.add(root, Footer.height(1));
    if let Some(tree) = tree {
        ui.focus(tree);
    }
    let picture = (scene == Scene::Picture).then(|| ui.video(PICTURE, Format::Bgrx));
    let mut app =
        Whole { scene, tick: 0, keys: 0, offset: 0, log: VecDeque::new(), bursts: 0, picture };
    if matches!(scene, Scene::Keys | Scene::Picture) {
        ui.every(Duration::from_secs_f64(1.0 / hz), || Msg::Tick);
    }
    let Size { w, h } = ui.size();
    std::fs::write("size", format!("{w} {h}"))?;
    ui.run(&mut app);
    Ok(())
}
