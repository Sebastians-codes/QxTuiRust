# Start an app on QxTui

## The dependency

```toml
[dependencies]
qxtui = { git = "file:///home/pmp/source/projects/QxTuiRust", branch = "hyq/qxtui/team" }
```

`cargo update -p qxtui` takes what is new on the branch.

## A first app

Your state is a struct of your own. It implements `App`; widgets live in the `Ui` and you keep
their ids.

```rust
use std::io;

use qxtui::core::{App, Id, Styled, Ui};
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::{Container, Label};

pub struct Counter {
    count: u32,
    shown: Id<Label>,
}

impl App for Counter {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: ()) {}

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        if key.key == Key::Space {
            self.count += 1;
            if let Some(label) = ui.get_mut(self.shown) {
                label.set_text(&format!("pressed {} times", self.count));
            }
        }
        if key.ch == 'q' || key.is_ctrl('c') {
            ui.quit();
        }
    }
}

pub fn build(ui: &mut Ui<Counter>) -> Counter {
    let page = ui.root(Container::column());
    ui.add(page, Label::new("Space counts, q leaves").height(1));
    let shown = ui.add(page, Label::new("pressed 0 times").height(1));
    Counter { count: 0, shown }
}

fn main() -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui);
    ui.run(&mut app);
    Ok(())
}
```

Nothing quits by itself, not even Ctrl+C: it is a key like the others. A key that types has
`Key::Char` and the character in `ch`; Space, Enter and Tab are keys of their own.

## What comes next

The pieces below are from one small app, `crates/qxtui/examples/start_more.rs`: a list of a
folder's files, a filter above it and a box that asks before it forgets one.

A widget says what happened as an event. `ui.on` turns it into your `Msg`, and `update` is the
one place messages arrive.

### A list

A `TreeView` without its root is a list. Its rows have keys of your own type.

```rust
let root = TreeItem::new(String::new(), "files");
let list = ui.add(page, TreeView::new(root).without_root().grow(1.0));
ui.on(list, |e| match e {
    TreeEvent::Activated(name) => Some(Msg::Picked(name)),
    _ => None,
});
ui.focus(list);
```

Rows are set under a key, here the root's:

```rust
let rows: Vec<_> = fits.map(|name| TreeItem::new(name.clone(), name)).collect();
if let Some(list) = ui.get_mut(self.list) {
    list.set_children(&String::new(), rows);
}
```

### A text field

```rust
let field = ui.add(page, TextField::new().placeholder("filter").height(1));
ui.on(field, |e| match e {
    TextEvent::Changed(text) => Some(Msg::Filter(text)),
    TextEvent::Submitted(_) => None,
});
```

### A modal

A modal is opened over the page. Its chips don't close it, your `update` does. What the
connection captures (here `name`) goes into the message.

```rust
let modal = ui.open(
    Modal::new("Forget file")
        .line(format!("Take {name} off the list?"))
        .chip("yes")
        .chip("no"),
);
ui.on(modal, move |e| match e {
    ModalEvent::Chip(0) => Some(Msg::Forget(modal, name.clone())),
    _ => Some(Msg::Close(modal)),
});
```

For one line of text to ask for, `Prompt` is ready made.

### A key

`on_key` hears what no widget wanted; `key_preview` hears every key first.

```rust
fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
    match key.key {
        Key::Delete => self.ask_forget(ui),
        Key::F4 => {
            self.dark = !self.dark;
            ui.set_theme(if self.dark { Theme::NIGHT } else { Theme::very_vague() });
        }
        Key::Char if key.ch == 'q' || key.is_ctrl('c') => ui.quit(),
        _ => {}
    }
}
```

### Work off the main thread

The closure runs on a thread of its own, and what it returns arrives in `update`.

```rust
let folder = self.folder.clone();
ui.spawn(move |_cancel| {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> =
        entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    Msg::Listed(names)
});
```

`ui.sender()` is for threads of your own.

### A theme

```rust
ui.set_theme(if self.dark { Theme::NIGHT } else { Theme::very_vague() });
```

The others are `Theme::NIGHT_RGB` and `Theme::MONO`. `qxtui::core::theme::file` also reads theme
files.

### A test of a screen, without a terminal

Build the app on a `Ui` that has no terminal, hand it keys, make a frame and read the cells.
`hold_jobs` keeps what `spawn` starts until `run_held_jobs`, so the order never varies.

```rust
let mut ui = Ui::new(40, 12);
ui.hold_jobs();
let mut files = app::build(&mut ui, folder.clone());
assert!(!screen(&mut ui, &mut files).contains("apple.txt"));
ui.run_held_jobs();
assert!(screen(&mut ui, &mut files).contains("apple.txt"));

ui.dispatch_key(&mut files, &KeyEvent::of(Key::Delete));
assert!(screen(&mut ui, &mut files).contains("Take apple.txt off the list?"));
```

```rust
fn screen(ui: &mut Ui<app::Files>, files: &mut app::Files) -> String {
    ui.frame(files, &mut Vec::new());
    let cells = ui.screen();
    (0..cells.height()).map(|y| cells.row_text(y) + "\n").collect()
}
```

## Further

- [APP.md](APP.md): how widgets, messages, focus, overlays, layout and repaint work, and how to
  write a widget of your own. It is the design, written before the code: where a name differs,
  the code and the examples are right.
- `crates/qxtui/examples/widgets.rs`: every widget on one page, among them the menu bar, tabs,
  finder, picker, split and toasts.
- A right-click menu is `ui.set_menu(id, …)`. On a tree the click leaves the cursor where it is:
  take the row from `tree.node_at(at.y)`.
- `crates/qxtui/examples/demo.rs`: a whole notes app, with a settings page.
