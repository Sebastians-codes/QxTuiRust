//! Whole frames of a text field typed into and of a long tree: parity/oracle/BenchTyped.cs.

use std::fmt::Write;

use qxtui::core::theme::Theme;
use qxtui::core::{App, Id, Ui};
use qxtui::terminal::KeyEvent;
use qxtui::widgets::{TextField, TreeItem, TreeView};

use super::{Build, Scene};

const WORDS: [&str; 7] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta"];

struct Nothing;

impl App for Nothing {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Frames<W> {
    app: Nothing,
    ui: Ui<Nothing>,
    out: Vec<u8>,
    widget: Id<W>,
    /// The text a field starts over from.
    base: String,
    change: fn(&mut Frames<W>, i32),
}

impl<W> Scene for Frames<W> {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        (self.change)(self, frame);
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

/// Words from the `from`th on, as many as fit in `columns`.
fn words(from: usize, columns: i32) -> String {
    let columns = usize::try_from(columns).unwrap_or(0);
    let mut line = String::new();
    for word in WORDS.iter().cycle().skip(from % WORDS.len()) {
        if line.len() + word.len() + 1 > columns {
            break;
        }
        line.push_str(word);
        line.push(' ');
    }
    line
}

/// A key goes into the field, which starts over every 32 frames so as not to grow.
fn typed(s: &mut Frames<TextField>, frame: i32) {
    if frame % 32 == 0
        && let Some(field) = s.ui.get_mut(s.widget)
    {
        field.set_text(&s.base);
    }
    let key = KeyEvent::of_char(if frame % 5 == 4 { ' ' } else { 'a' });
    s.ui.with(&mut s.app, s.widget, |field, cx| field.handle_key(cx, &key));
}

fn field(width: i32, height: i32, multiline: bool) -> Box<dyn Scene> {
    let mut ui: Ui<Nothing> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    let (field, base) = if multiline {
        let lines: Vec<String> =
            (0..height / 2).map(|i| words(i as usize, width * 3 / 4)).collect();
        (TextField::new().multiline(), lines.join("\n"))
    } else {
        (TextField::new(), words(0, width / 2))
    };
    let widget = ui.root(field);
    if let Some(field) = ui.get_mut(widget) {
        field.set_text(&base);
    }
    ui.focus(widget);
    let out = Vec::with_capacity(1 << 20);
    let mut frames = Frames { app: Nothing, ui, out, widget, base, change: typed };
    frames.ui.frame(&mut frames.app, &mut frames.out);
    Box::new(frames)
}

/// A thousand open folders of 99 files each: 100,000 rows.
fn long_tree() -> TreeItem<i32> {
    let mut root = TreeItem::new(-1, "root");
    let mut label = String::new();
    for f in 0..1000 {
        label.clear();
        let _ = write!(label, "folder {f}");
        let mut folder = TreeItem::new(f * 100, label.as_str());
        for i in 1..100 {
            label.clear();
            let _ = write!(label, "file {f}.{i}");
            folder.children.push(TreeItem::new(f * 100 + i, label.as_str()));
        }
        root.children.push(folder);
    }
    root
}

fn scroll(s: &mut Frames<TreeView<i32>>, _frame: i32) {
    s.ui.with(&mut s.app, s.widget, |tree, cx| tree.scroll_by(cx, 3));
}

/// The first folder closes on even frames and opens on odd ones.
fn toggle(s: &mut Frames<TreeView<i32>>, frame: i32) {
    if let Some(tree) = s.ui.get_mut(s.widget) {
        tree.set_expanded(&0, frame % 2 == 1);
    }
}

fn tree(width: i32, height: i32, change: fn(&mut Frames<TreeView<i32>>, i32)) -> Box<dyn Scene> {
    let mut ui: Ui<Nothing> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    let widget = ui.root(TreeView::new(long_tree()).without_root());
    let out = Vec::with_capacity(1 << 20);
    let mut frames = Frames { app: Nothing, ui, out, widget, base: String::new(), change };
    frames.ui.frame(&mut frames.app, &mut frames.out);
    Box::new(frames)
}

pub fn scenes() -> Vec<(String, Build)> {
    let mut scenes: Vec<(String, Build)> = Vec::new();
    // the largest size only for a small change and a full repaint
    for (w, h, all) in [(200, 60, true), (600, 180, true), (1920, 540, false)] {
        let size = format!("{w}x{h}");
        scenes.push((format!("field-key-{size}"), Box::new(move || field(w, h, false))));
        scenes.push((format!("tree-scroll-{size}"), Box::new(move || tree(w, h, scroll))));
        if all {
            scenes.push((format!("field-lines-{size}"), Box::new(move || field(w, h, true))));
            scenes.push((format!("tree-toggle-{size}"), Box::new(move || tree(w, h, toggle))));
        }
    }
    scenes
}
