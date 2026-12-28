//! Whole frames of an app: a deep tree and a wide one of labels that read the app's state:
//! parity/oracle/BenchWidgets.cs. Each runs at 200x60 and 600x180, a full repaint and a small
//! change also at 1920x540. The wide tree's rows grow in height with the screen to cover it.

use qxtui::core::theme::Theme;
use qxtui::core::{App, Id, Node, Styled, Ui};
use qxtui::layout::Direction;
use qxtui::widgets::{Container, LabelText, LiveLabel, Split};

use super::{Build, Scene};

const WORDS: [&str; 7] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];

pub(super) struct State {
    texts: Vec<&'static str>,
}

impl State {
    /// The change of the `one` scenes, on the wide tree.
    pub(super) fn change_one(&mut self, frame: usize) {
        self.texts[137] = WORDS[frame % WORDS.len()];
    }

    /// The change of the `all` scenes.
    pub(super) fn change_all(&mut self, frame: usize) {
        for (i, text) in self.texts.iter_mut().enumerate() {
            *text = WORDS[(i + frame) % WORDS.len()];
        }
    }
}

/// The wide tree, not yet framed.
pub(super) fn wide(size: (i32, i32)) -> (State, Ui<State>) {
    let (state, ui, _) = rooted(size);
    (state, ui)
}

/// The wide tree and the column it stands in.
pub(super) fn rooted((width, height): (i32, i32)) -> (State, Ui<State>, Id<Container>) {
    let mut ui: Ui<State> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    let root = ui.root(Container::column());
    let tree = ui.add(root, Container::column().grow(1.0));
    rows(&mut ui, tree, height);
    (State { texts: (0..1000).map(|i| WORDS[i % WORDS.len()]).collect() }, ui, root)
}

/// 50 rows of 20 labels, growing in height with the screen to cover it.
fn rows(ui: &mut Ui<State>, tree: Id<Container>, height: i32) {
    for r in 0..50 {
        let row = ui.add(tree, Container::row().height(height / 50));
        for c in 0..20 {
            ui.add(row, label(r * 20 + c).grow(1.0));
        }
    }
}

impl App for State {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Frames {
    app: State,
    ui: Ui<State>,
    out: Vec<u8>,
    root: Id<Container>,
    extra: Option<Id<Container>>,
    one: usize,
    scale: i32,
    change: Change,
}

impl Scene for Frames {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        (self.change)(self, frame as usize);
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

fn label(i: usize) -> LiveLabel<impl Fn(&State, &mut LabelText<'_>)> {
    LiveLabel::new(move |app: &State, out: &mut LabelText<'_>| out.push_str(app.texts[i]))
}

fn flex(direction: Direction) -> Node<Container> {
    match direction {
        Direction::Row => Container::row(),
        Direction::Column => Container::column(),
    }
}

fn build(deep: bool, (width, height): (i32, i32), change: Change) -> Box<dyn Scene> {
    let scale = height / 60;
    let mut ui: Ui<State> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    let root = ui.root(Container::column());
    let tree = ui.add(root, Container::column().grow(1.0));
    let (count, one) = if deep { (60, 5) } else { (1000, 137) };
    if deep {
        let mut at = tree;
        for d in 0..60 {
            ui.add(at, label(d).width(8).height(1));
            let direction = if d % 2 == 0 { Direction::Row } else { Direction::Column };
            let next = flex(direction).grow(1.0).styled(|s| s.pad_x = d as i32 % 2);
            at = ui.add(at, next);
        }
    } else {
        rows(&mut ui, tree, height);
    }
    let mut app = State { texts: (0..count).map(|i| WORDS[i % WORDS.len()]).collect() };
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut app, &mut out);
    Box::new(Frames { app, ui, out, root, extra: None, one, scale, change })
}

/// A panel of 1,040 widgets comes on even frames and goes on odd ones.
fn churn(s: &mut Frames, _frame: usize) {
    if let Some(old) = s.extra.take() {
        s.ui.remove(old);
        return;
    }
    let panel = s.ui.add(s.root, Container::column().grow(1.0));
    for r in 0..40 {
        let row = s.ui.add(panel, Container::row().height(1));
        for c in 0..25 {
            s.ui.add(row, label((r + c) % s.app.texts.len()).grow(1.0));
        }
    }
    s.extra = Some(panel);
}

type Change = fn(&mut Frames, usize);

pub fn scenes() -> Vec<(String, Build)> {
    let changes: [(&str, Change); 5] = [
        ("steady", |_, _| {}),
        ("one", |s, frame| s.app.texts[s.one] = WORDS[frame % WORDS.len()]),
        ("all", |s, frame| s.app.change_all(frame)),
        ("resize", |s, frame| {
            let (w, h) = (150 + (frame as i32 * 7 % 80), 40 + (frame as i32 * 3 % 25));
            s.ui.resize(s.scale * w, s.scale * h);
        }),
        ("churn", churn),
    ];
    let mut scenes = Vec::new();
    for (name, deep) in [("deep", true), ("wide", false)] {
        for (what, change) in changes {
            let mut add = |size, suffix: &str| {
                let build: Build = Box::new(move || build(deep, size, change));
                scenes.push((format!("app-{name}-{what}{suffix}"), build));
            };
            add((200, 60), "");
            add((600, 180), "-600x180");
            if !deep && matches!(what, "one" | "all") {
                add((1920, 540), "-1920x540");
            }
        }
    }
    for (size, suffix) in [((200, 60), ""), ((600, 180), "-600x180")] {
        for (what, drag) in [("steady", false), ("drag", true)] {
            let build: Build = Box::new(move || split(size, drag));
            scenes.push((format!("app-split-{what}{suffix}"), build));
        }
    }
    scenes
}

struct Parted {
    app: State,
    ui: Ui<State>,
    out: Vec<u8>,
    split: Id<Split>,
    drag: bool,
}

impl Scene for Parted {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        if self.drag {
            Split::set_ratio(&mut self.ui, self.split, (20 + frame % 60) as f32 / 100.0);
        }
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

/// Two panes of labels in rows, the line between them still or moving every frame.
fn split((width, height): (i32, i32), drag: bool) -> Box<dyn Scene> {
    let mut ui: Ui<State> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    let root = ui.root(Container::column());
    let split = ui.add(root, Split::new(0.5).grow(1.0));
    let (first, second) = Split::panes(&mut ui, split, Container::column(), Container::column());
    for (p, pane) in [first, second].into_iter().enumerate() {
        for i in 0..30 {
            ui.add(pane, label(p * 30 + i).height(1));
        }
    }
    let mut app = State { texts: (0..60).map(|i| WORDS[i % WORDS.len()]).collect() };
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut app, &mut out);
    Box::new(Parted { app, ui, out, split, drag })
}
