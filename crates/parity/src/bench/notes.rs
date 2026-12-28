//! Whole frames of a small app: a filter field over a tree, a page of text beside them and a
//! modal with a field of its own: parity/oracle/BenchNotes.cs.

use std::fmt::Write;

use qxtui::core::theme::Theme;
use qxtui::core::{App, Id, OverlaySettings, Styled, Ui};
use qxtui::terminal::{Key, KeyEvent};
use qxtui::widgets::{Backdrop, Container, Label, Modal, TextField, TreeItem, TreeView};

use super::{Build, Scene};

struct Nothing;

impl App for Nothing {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Frames {
    app: Nothing,
    ui: Ui<Nothing>,
    out: Vec<u8>,
    filter: Id<TextField>,
    tree: Id<TreeView<i32>>,
    name: Option<Id<TextField>>,
    change: fn(&mut Frames, i32),
}

impl Scene for Frames {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        (self.change)(self, frame);
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

fn steady(_: &mut Frames, _: i32) {}

fn paint(s: &mut Frames, _: i32) {
    s.ui.invalidate(s.filter);
    s.ui.invalidate(s.tree);
    if let Some(name) = s.name {
        s.ui.invalidate(name);
    }
}

fn walk(s: &mut Frames, frame: i32) {
    let key = KeyEvent::of(if frame % 64 < 32 { Key::Down } else { Key::Up });
    s.ui.with(&mut s.app, s.tree, |tree, cx| tree.handle_key(cx, &key));
}

fn type_into(s: &mut Frames, field: Id<TextField>, frame: i32) {
    if frame % 32 == 0
        && let Some(field) = s.ui.get_mut(field)
    {
        field.set_text("");
    }
    let key = KeyEvent::of_char(if frame % 5 == 4 { ' ' } else { 'a' });
    s.ui.with(&mut s.app, field, |field, cx| field.handle_key(cx, &key));
}

fn type_filter(s: &mut Frames, frame: i32) {
    type_into(s, s.filter, frame);
}

fn type_name(s: &mut Frames, frame: i32) {
    if let Some(name) = s.name {
        type_into(s, name, frame);
    }
}

fn notes() -> TreeItem<i32> {
    let mut root = TreeItem::new(-1, "root");
    let mut label = String::new();
    for f in 0..40 {
        label.clear();
        let _ = write!(label, "folder {f}");
        let mut folder = TreeItem::new(f * 100, label.as_str());
        for i in 0..10 {
            label.clear();
            let _ = write!(label, "note {f}.{i}");
            folder.children.push(TreeItem::new(f * 100 + i + 1, label.as_str()));
        }
        root.children.push(folder);
    }
    root
}

/// The keyboard is the modal's where `backdrop` opens one, else the filter's when `typing` and
/// the tree's when not.
fn build(
    (width, height): (i32, i32),
    backdrop: Option<Backdrop>,
    change: fn(&mut Frames, i32),
    typing: bool,
) -> Box<dyn Scene> {
    let mut ui: Ui<Nothing> = Ui::new(width, height);
    ui.set_theme(Theme::NIGHT);
    // the original's look, whose bytes these scenes are compared by
    let settings = OverlaySettings { original_look: true, ..ui.overlay_settings() };
    ui.set_overlay_settings(settings);
    let root = ui.root(Container::column());
    ui.add(root, Label::new("Notes"));
    let body = ui.add(root, Container::row().grow(1.0));
    let left = ui.add(body, Container::column().width(24));
    let filter = ui.add(left, TextField::new().placeholder("filter"));
    let tree = ui.add(left, TreeView::new(notes()).without_root().grow(1.0));
    let page = ui.add(body, Container::column().grow(1.0).styled(|s| s.pad_x = 1));
    for i in 0..20 {
        ui.add(
            page,
            Label::new(format!("line {i} of the note on the page, long enough to be read")),
        );
    }
    ui.add(root, Label::new("ready"));
    let name = if let Some(backdrop) = backdrop {
        let mut modal = Modal::new("New note").backdrop(backdrop).chip("ok").chip("cancel");
        modal.body_rows = 1;
        let modal = ui.open(modal);
        let name = ui.add(modal, TextField::new().placeholder("name"));
        ui.focus(name);
        Some(name)
    } else {
        if typing {
            ui.focus(filter);
        } else {
            ui.focus(tree);
        }
        None
    };
    let mut app = Nothing;
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut app, &mut out);
    Box::new(Frames { app, ui, out, filter, tree, name, change })
}

pub fn scenes() -> Vec<(String, Build)> {
    type Kind = (&'static str, Option<Backdrop>, fn(&mut Frames, i32));
    let kinds: [Kind; 5] = [
        ("steady", Some(Backdrop::None), steady),
        ("paint", Some(Backdrop::None), paint),
        ("move", None, walk),
        ("type", None, type_filter),
        // the screen behind a dimming modal is blank
        ("modal", Some(Backdrop::Dim), type_name),
    ];
    let mut scenes: Vec<(String, Build)> = Vec::new();
    for (w, h) in [(200, 60), (600, 180)] {
        for (what, backdrop, change) in kinds {
            let build: Build = Box::new(move || build((w, h), backdrop, change, what == "type"));
            scenes.push((format!("notes-{what}-{w}x{h}"), build));
        }
    }
    scenes
}
