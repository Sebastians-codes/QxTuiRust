//! The pieces of docs/START.md after the first app: a list of a folder's files, a filter
//! above it and a box that asks before it forgets one. `tests/start.rs` tries it without a
//! terminal.

use std::io;
use std::path::PathBuf;

use qxtui::core::theme::Theme;
use qxtui::core::{App, Id, Styled, Ui};
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::{
    Container, Modal, ModalEvent, TextEvent, TextField, TreeEvent, TreeItem, TreeView,
};

pub struct Files {
    folder: PathBuf,
    names: Vec<String>,
    filter: String,
    list: Id<TreeView<String>>,
    dark: bool,
}

pub enum Msg {
    Listed(Vec<String>),
    Filter(String),
    Picked(String),
    Forget(Id<Modal<Files>>, String),
    Close(Id<Modal<Files>>),
}

impl Files {
    fn show_list(&self, ui: &mut Ui<Self>) {
        let fits = self.names.iter().filter(|name| name.contains(&self.filter));
        let rows: Vec<_> = fits.map(|name| TreeItem::new(name.clone(), name)).collect();
        if let Some(list) = ui.get_mut(self.list) {
            list.set_children(&String::new(), rows);
        }
    }

    fn ask_forget(&self, ui: &mut Ui<Self>) {
        let Some(name) = ui.get(self.list).and_then(|list| list.selected().cloned()) else {
            return;
        };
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
    }
}

impl App for Files {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Listed(names) => self.names = names,
            Msg::Filter(text) => self.filter = text,
            Msg::Picked(name) => ui.toast(format!("{name} picked")),
            Msg::Forget(modal, name) => {
                ui.close(modal);
                self.names.retain(|n| *n != name);
            }
            Msg::Close(modal) => return ui.close(modal),
        }
        self.show_list(ui);
    }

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
}

pub fn build(ui: &mut Ui<Files>, folder: PathBuf) -> Files {
    let page = ui.root(Container::column());

    let field = ui.add(page, TextField::new().placeholder("filter").height(1));
    ui.on(field, |e| match e {
        TextEvent::Changed(text) => Some(Msg::Filter(text)),
        TextEvent::Submitted(_) => None,
    });

    let root = TreeItem::new(String::new(), "files");
    let list = ui.add(page, TreeView::new(root).without_root().grow(1.0));
    ui.on(list, |e| match e {
        TreeEvent::Activated(name) => Some(Msg::Picked(name)),
        _ => None,
    });
    ui.focus(list);

    let app = Files { folder, names: Vec::new(), filter: String::new(), list, dark: false };
    app.read_folder(ui);
    app
}

impl Files {
    fn read_folder(&self, ui: &mut Ui<Self>) {
        let folder = self.folder.clone();
        ui.spawn(move |_cancel| {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            let mut names: Vec<_> =
                entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            Msg::Listed(names)
        });
    }
}

fn main() -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui, PathBuf::from("."));
    ui.run(&mut app);
    Ok(())
}
