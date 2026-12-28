//! Input to an app with a big tree: a pointer crossing 1,000 widgets and a key to one sixty
//! levels down, at 200x60 and at three times that: parity/oracle/BenchEvents.cs.

use std::fmt::Write as _;

use qxtui::color::Color;
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{App, Cx, Flags, Styled, Ui, View, Widget, WidgetId};
use qxtui::render::TextStyle;
use qxtui::terminal::keys::{KeyEvent, KeyParser};
use qxtui::widgets::Container;

use super::{Build, Scene};

const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];

struct Quiet;

impl App for Quiet {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

/// Shows whether the pointer is over it and how many keys it took.
struct Probe {
    keys: usize,
    focusable: bool,
}

impl Styled for Probe {}

impl Widget<Quiet> for Probe {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        canvas.text(0, 0, if cx.hovered() { "#" } else { "." }, TextStyle::default());
        canvas.text(2, 0, DIGITS[self.keys % 10], TextStyle::default());
    }

    fn flags(&self) -> Flags {
        Flags { focusable: self.focusable, ..Flags::default() }
    }

    fn key(&mut self, _cx: &mut Cx<'_, Quiet, ()>, _key: &KeyEvent) -> bool {
        self.keys += 1;
        true
    }
}

struct Input {
    ui: Ui<Quiet>,
    parser: KeyParser,
    typed: String,
    out: Vec<u8>,
    send: Typing,
    scale: i32,
}

/// Writes a step's input, for a screen `scale` times 200x60.
type Typing = fn(&mut String, i32, i32);

impl Scene for Input {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        self.typed.clear();
        (self.send)(&mut self.typed, frame, self.scale);
        let now = frame as u64 * 16;
        self.parser.feed(self.typed.as_bytes(), now);
        while let Some(key) = self.parser.read_key() {
            self.ui.dispatch_key(&mut Quiet, &key);
        }
        while let Some(event) = self.parser.read_mouse() {
            self.ui.dispatch_mouse(&mut Quiet, &event);
        }
        self.ui.frame(&mut Quiet, &mut self.out);
        &self.out
    }
}

/// 50 rows of 20 probes, covering the screen.
fn wide(ui: &mut Ui<Quiet>, root: WidgetId, scale: i32) -> Option<WidgetId> {
    for _ in 0..50 {
        let row = ui.add(root, Container::row().height(scale));
        for _ in 0..20 {
            ui.add(row, Probe { keys: 0, focusable: false }.grow(1.0));
        }
    }
    None
}

/// One probe under sixty containers.
fn deep(ui: &mut Ui<Quiet>, root: WidgetId, _scale: i32) -> Option<WidgetId> {
    let mut at = root;
    for d in 0..60 {
        let next = if d % 2 == 0 { Container::row() } else { Container::column() };
        at = ui.add(at, next.grow(1.0)).into();
    }
    Some(ui.add(at, Probe { keys: 0, focusable: true }.grow(1.0)).into())
}

type Tree = fn(&mut Ui<Quiet>, WidgetId, i32) -> Option<WidgetId>;

fn build(tree: Tree, scale: i32, send: Typing) -> Box<dyn Scene> {
    let mut ui: Ui<Quiet> = Ui::new(200 * scale, 60 * scale);
    ui.set_theme(Theme::NIGHT);
    let root = ui.root(Container::column()).into();
    if let Some(focused) = tree(&mut ui, root, scale) {
        ui.focus(focused);
    }
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut Quiet, &mut out);
    let parser = KeyParser::new();
    Box::new(Input { ui, parser, typed: String::with_capacity(32), out, send, scale })
}

pub fn scenes() -> Vec<(String, Build)> {
    let mouse: Typing = |typed, frame, scale| {
        let (x, y) = (frame * 37 % (200 * scale) + 1, frame * 7 % (50 * scale) + 1);
        // writing to a String cannot fail
        _ = write!(typed, "\x1b[<35;{x};{y}M");
    };
    let key: Typing = |typed, _, _| typed.push('a');
    let mut scenes = Vec::new();
    for (name, tree, send) in [("mouse-move", wide as Tree, mouse), ("key-deep", deep as Tree, key)]
    {
        for (scale, size) in [(1, ""), (3, "-600x180")] {
            let build: Build = Box::new(move || build(tree, scale, send));
            scenes.push((format!("app-{name}{size}"), build));
        }
    }
    scenes
}
