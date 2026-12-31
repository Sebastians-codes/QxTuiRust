//! A small notes app to try by hand what the library does so far. Everything lives in memory.
//!
//! `cargo run --release -p qxtui --example demo`
//!
//! In a terminal that draws shapes it has the graphical look; `-- --plain` keeps the text look.

use std::collections::HashSet;
use std::io;
use std::time::Duration;

use qxtui::core::canvas::{Canvas, Part, PartState};
use qxtui::core::theme::{ShadowStyle, Theme, ThemeRole};
use qxtui::core::{
    App, ContextMenu, Cx, DragData, DropEffect, Flags, Id, MenuItem, OverlaySettings, Resizable,
    Styled, Ui, View, Widget, WidgetId,
};
use qxtui::render::TextStyle;
use qxtui::render::frame::BoxStyle;
use qxtui::terminal::{Key, KeyEvent, MouseEvent, MouseKind, PosixTerminal};
use qxtui::widgets::{
    Container, Label, LiveLabel, Modal, ModalEvent, Setting, SettingsSection, SettingsView, Split,
    TextEvent, TextField, TreeEvent, TreeItem, TreeView,
};
use qxtui::{Color, Point, Size};

#[path = "demo/own.rs"]
mod own;

const ROOT: u32 = 0;
const DELAYS: [u64; 3] = [700, 200, 1500];
/// Where Paper stands in [`THEMES`]: the light one F4 turns to.
const PAPER: usize = 4;
const THEMES: [(&str, &str); 10] = [
    ("VeryVague", "dark"),
    ("Night", "dark"),
    ("Night RGB", "dark"),
    ("Mono", "dark"),
    ("Paper", "light"),
    ("Harbour", "dark"),
    ("Moss", "dark"),
    ("Ember", "dark"),
    ("Chalk", "light"),
    ("Sand", "light"),
];

/// Ten colours in the order [`Theme::new`] takes them.
fn hues(colors: [u32; 10]) -> Theme {
    let rgb = |c: u32| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    Theme::new(colors.map(rgb), None)
}

fn theme(at: usize) -> Theme {
    // border, title, text, dim, faint, accent, success, warning, danger, panel
    let light = |accent: u32, panel: u32| {
        let ink = [0x202124, 0x2b2d31, 0x62666d, 0xd6d8dc, accent];
        let [title, text, dim, faint, accent] = ink;
        let colors =
            [0xc4c7cc, title, text, dim, faint, accent, 0x1a7f37, 0x9a6700, 0xc5221f, panel];
        let mut theme = hues(colors);
        // a block of shadow is a grey slab on a light ground
        theme.shadow_style = ShadowStyle::Soft;
        // and so is a soft one that darkens toward black
        theme.shadow = Some(Color::rgb(0x9a, 0x9c, 0xa0));
        theme
    };
    let dark = |accent: u32, panel: u32| {
        hues([
            0x454a55, 0xf0f2f5, 0xd5d8de, 0x8b919c, 0x333844, accent, 0x7fd88f, 0xe5c07b, 0xe06c75,
            panel,
        ])
    };
    match at {
        0 => Theme::very_vague(),
        1 => Theme::NIGHT,
        2 => Theme::NIGHT_RGB,
        3 => Theme::MONO,
        PAPER => light(0x0b63ce, 0xfbfbfc),
        5 => dark(0x5cc8c2, 0x0f1b24),
        6 => dark(0x9ccc65, 0x141b14),
        7 => dark(0xff9e64, 0x1c1512),
        8 => light(0x6a3fb5, 0xf4f5f7),
        _ => light(0xa04a00, 0xf6f0e4),
    }
}

/// What the settings page changes.
#[derive(Clone, Copy)]
struct Prefs {
    theme: usize,
    settings: OverlaySettings,
    delay: usize,
}

fn settings_page() -> SettingsView<Demo> {
    let look =
        Setting::list("Theme", THEMES.map(|t| t.0), |app: &Demo| app.prefs.theme, Msg::Theme)
            .marks(THEMES.map(|t| t.1))
            .description("Each one shows as you move to it.");
    let delay = Setting::choice(
        "Tooltip delay",
        ["Short", "Medium", "Long"],
        |app: &Demo| [1, 0, 2].iter().position(|&d| d == app.prefs.delay).unwrap_or(1),
        |at| Msg::Delay([1, 0, 2][at.min(2)]),
    )
    .description("How long the pointer rests before a hint shows.");
    let exit = Setting::number(
        "Fade out",
        0..=1200,
        |app: &Demo| app.prefs.settings.exit.as_millis() as i32,
        Msg::Exit,
    )
    .step(20)
    .unit("ms")
    .description("How long a closed pop-up takes to go.");
    SettingsView::new(
        "Settings",
        vec![
            SettingsSection::new("Appearance", vec![look]),
            SettingsSection::new(
                "Motion",
                vec![
                    Setting::toggle(
                        "Animations",
                        |app: &Demo| app.prefs.settings.animate,
                        Msg::Animate,
                    )
                    .description("Pop-ups fade in and out."),
                    Setting::toggle(
                        "Shadows",
                        |app: &Demo| app.prefs.settings.shadows,
                        Msg::Shadows,
                    )
                    .description("A shade under whatever lies over the page."),
                    exit,
                    delay,
                ],
            ),
            SettingsSection::new(
                "Data",
                vec![
                    Setting::action("Sample notes", "Restore", || Msg::Restore)
                        .description("Brings back the notes the demo starts with."),
                ],
            ),
        ],
    )
    .draft(|| Msg::SettingsDone(true), || Msg::SettingsDone(false))
}

struct Note {
    id: u32,
    name: String,
    body: String,
}

struct Folder {
    id: u32,
    name: String,
    notes: Vec<Note>,
}

fn sample() -> Vec<Folder> {
    let areas: [(&str, &[&str]); 5] = [
        ("Garden", &["Seed order", "Compost", "Watering plan", "Pruning", "Pests", "Harvest log"]),
        ("Kitchen", &["Sourdough", "Stock", "Shopping", "Spice shelf", "Pickles", "Knife care"]),
        ("Workshop", &["Cut list", "Glue times", "Sharpening", "Wood store", "Finishes"]),
        ("Travel", &["Night trains", "Packing", "Ferries", "Passports", "Museum days"]),
        ("Reading", &["To read", "Lent out", "Quotes", "Library dues", "Book club"]),
    ];
    let mut next = 100;
    areas
        .iter()
        .enumerate()
        .map(|(i, &(area, names))| Folder {
            id: i as u32 + 1,
            name: area.to_string(),
            notes: names
                .iter()
                .map(|&name| {
                    next += 1;
                    let body = format!(
                        "{name}\n\nA note in {area}. Drag it to another folder, rename it, \
                         or delete it: nothing is written to disk."
                    );
                    Note { id: next, name: name.to_string(), body }
                })
                .collect(),
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Naming {
    New,
    Rename(u32),
}

#[derive(Clone)]
enum Msg {
    Filter(String),
    Searched,
    Select(u32),
    Toggled(u32),
    Open(u32),
    MoveNotes(Vec<u32>, u32),
    NewNote,
    Rename(u32),
    /// The name in the field of a modal is wanted.
    Named(Id<Modal<Demo>>, Id<TextField>, Naming),
    AskDelete,
    Delete(Id<Modal<Demo>>, Vec<u32>),
    Close(Id<Modal<Demo>>),
    MenuAtCursor,
    MenuAtCorner,
    Settings,
    Theme(usize),
    Animate(bool),
    Shadows(bool),
    Exit(i32),
    Delay(usize),
    Restore,
    SettingsDone(bool),
}

struct Demo {
    folders: Vec<Folder>,
    closed: HashSet<u32>,
    filter: String,
    selected: u32,
    next: u32,
    said: String,
    prefs: Prefs,
    /// What they were when the settings page opened, to put back on cancel.
    before: Prefs,
    corner: usize,
    tree: Id<TreeView<u32>>,
    field: Id<TextField>,
    page: Id<Page>,
    /// The page of widgets written by hand, which `o` puts in the note's place.
    own: Id<Container>,
    /// What divides the note from the guide, and the note's share while `own` has more.
    middle: Id<Split>,
    share: f32,
}

impl Demo {
    fn note(&self, id: u32) -> Option<&Note> {
        self.folders.iter().flat_map(|f| &f.notes).find(|n| n.id == id)
    }

    /// The folder a node is, or lies in.
    fn folder_of(&self, id: u32) -> Option<u32> {
        let holds = |f: &&Folder| f.id == id || f.notes.iter().any(|n| n.id == id);
        self.folders.iter().find(holds).map(|f| f.id)
    }

    fn items(&self) -> Vec<TreeItem<u32>> {
        let wanted = self.filter.to_lowercase();
        let mut items = Vec::new();
        for folder in &self.folders {
            let mut item = TreeItem::new(folder.id, folder.name.clone());
            let mut any = false;
            for note in &folder.notes {
                if note.name.to_lowercase().contains(&wanted) {
                    item = item.child(TreeItem::new(note.id, note.name.clone()));
                    any = true;
                }
            }
            if !any && !wanted.is_empty() {
                continue;
            }
            if wanted.is_empty() && self.closed.contains(&folder.id) {
                item = item.collapsed();
            }
            items.push(item);
        }
        items
    }

    /// Gives the tree the notes to show. The page stays on the note the tree has selected, so
    /// one that is gone from view gives way to the first match, or to where the cursor landed.
    fn rebuild(&mut self, ui: &mut Ui<Self>) {
        let items = self.items();
        let selected = self.selected;
        let first = (!self.filter.is_empty())
            .then(|| items.iter().find_map(|folder| folder.children.first()))
            .flatten()
            .map(|note| note.key);
        let mut now = None;
        ui.with(self, self.tree, |tree, cx| {
            tree.set_children(&ROOT, items);
            let kept = tree.visible().any(|&id| id == selected).then_some(selected);
            now = kept.or(first).or_else(|| tree.selected().copied());
            if let Some(id) = now {
                tree.select_nodes([&id]);
                // before the first layout there is no view to bring it into
                if cx.ui.rect().h > 0 {
                    tree.scroll_to_node(cx, &id);
                }
            }
        });
        self.selected = now.unwrap_or(ROOT);
        ui.invalidate(self.page);
    }

    /// What the context menu offers for the selected node.
    fn menu(&self) -> Vec<MenuItem<Msg>> {
        let note = self.note(self.selected).map(|n| n.id);
        let mut new = MenuItem::new("New note…", Msg::NewNote);
        new.key = Some('n');
        let mut items = vec![new];
        if let Some(id) = note {
            let mut rename = MenuItem::new("Rename…", Msg::Rename(id));
            rename.key = Some('r');
            let from = self.folder_of(id);
            let folders = self
                .folders
                .iter()
                .map(|f| {
                    let mut item = MenuItem::new(f.name.clone(), Msg::MoveNotes(vec![id], f.id));
                    item.enabled = Some(f.id) != from;
                    item
                })
                .collect();
            let mut delete = MenuItem::new("Delete…", Msg::AskDelete);
            delete.key = Some('d');
            items.extend([
                rename,
                MenuItem::sub("Move to", folders),
                MenuItem::separator(),
                delete,
            ]);
        }
        items
    }

    fn ask_name(&mut self, ui: &mut Ui<Self>, title: &str, name: &str, naming: Naming) {
        let mut modal = Modal::new(title).chip("ok").chip("cancel");
        modal.body_rows = 1;
        let modal = ui.open(modal);
        ui.set_resizable(modal, Resizable::Both);
        let mut field = TextField::new().placeholder("name");
        field.set_text(name);
        field.select_all();
        let field = ui.add(modal, field);
        ui.on(field, move |e| match e {
            TextEvent::Submitted(_) => Some(Msg::Named(modal, field, naming)),
            TextEvent::Changed(_) => None,
        });
        ui.on(modal, move |e| match e {
            ModalEvent::Chip(0) => Some(Msg::Named(modal, field, naming)),
            ModalEvent::Chip(_) | ModalEvent::Dismissed => Some(Msg::Close(modal)),
            ModalEvent::Moved => None,
        });
        ui.focus(field);
    }

    fn create(&mut self, name: &str) {
        let at = self.folder_of(self.selected).unwrap_or(1);
        self.next += 1;
        let id = self.next;
        if let Some(folder) = self.folders.iter_mut().find(|f| f.id == at) {
            let body = format!("{name}\n\nA new note.");
            folder.notes.push(Note { id, name: name.to_string(), body });
            self.closed.remove(&at);
            self.selected = id;
        }
        self.say(format!("created {name}"));
    }

    fn open_menu(&mut self, ui: &mut Ui<Self>, at: Point) {
        let items = self.menu();
        ui.open(ContextMenu::new(items, at));
    }

    fn say(&mut self, what: impl Into<String>) {
        self.said = what.into();
    }

    fn apply_settings(&mut self, ui: &mut Ui<Self>) {
        ui.set_theme(theme(self.prefs.theme));
        ui.set_overlay_settings(self.prefs.settings);
        ui.set_default_tooltip_delay(Duration::from_millis(DELAYS[self.prefs.delay]));
    }
}

impl App for Demo {
    type Msg = Msg;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Settings => {
                self.before = self.prefs;
                ui.open(settings_page());
            }
            Msg::Theme(at) => {
                self.prefs.theme = at.min(THEMES.len() - 1);
                self.apply_settings(ui);
            }
            Msg::Animate(on) => {
                self.prefs.settings.animate = on;
                self.apply_settings(ui);
            }
            Msg::Shadows(on) => {
                self.prefs.settings.shadows = on;
                self.apply_settings(ui);
            }
            Msg::Exit(ms) => {
                self.prefs.settings.exit = Duration::from_millis(ms.max(0) as u64);
                self.apply_settings(ui);
            }
            Msg::Delay(at) => {
                self.prefs.delay = at.min(DELAYS.len() - 1);
                self.apply_settings(ui);
            }
            Msg::Restore => {
                self.folders = sample();
                self.rebuild(ui);
                self.say("notes restored");
            }
            Msg::SettingsDone(keep) => {
                if keep {
                    self.say("settings saved");
                } else {
                    self.prefs = self.before;
                    self.apply_settings(ui);
                }
            }
            Msg::Filter(text) => {
                self.filter = text;
                self.rebuild(ui);
            }
            Msg::Searched => ui.focus(self.tree),
            Msg::Select(id) => {
                self.selected = id;
                ui.invalidate(self.page);
            }
            Msg::Toggled(id) => {
                let Some(tree) = ui.get(self.tree) else { return };
                // a filter opens every folder, so what is folded under it is not to be kept
                if self.filter.is_empty() {
                    if tree.is_expanded(&id) == Some(false) {
                        self.closed.insert(id);
                    } else {
                        self.closed.remove(&id);
                    }
                }
                // folding over the cursor moves it
                if let Some(&at) = tree.selected() {
                    self.selected = at;
                    ui.invalidate(self.page);
                }
            }
            Msg::Open(id) => {
                let name = self.note(id).map(|n| n.name.clone()).unwrap_or_default();
                self.say(format!("opened {name}"));
            }
            Msg::MoveNotes(ids, onto) => {
                let Some(to) = self.folder_of(onto) else { return };
                let mut moved = Vec::new();
                for folder in &mut self.folders {
                    if folder.id != to {
                        let (go, stay) = std::mem::take(&mut folder.notes)
                            .into_iter()
                            .partition(|n| ids.contains(&n.id));
                        folder.notes = stay;
                        let go: Vec<Note> = go;
                        moved.extend(go);
                    }
                }
                let count = moved.len();
                if let Some(folder) = self.folders.iter_mut().find(|f| f.id == to) {
                    folder.notes.extend(moved);
                    self.closed.remove(&to);
                    let name = folder.name.clone();
                    self.say(format!("moved {count} to {name}"));
                }
                self.rebuild(ui);
            }
            Msg::NewNote => self.ask_name(ui, "New note", "", Naming::New),
            Msg::Rename(id) => {
                let name = self.note(id).map(|n| n.name.clone()).unwrap_or_default();
                self.ask_name(ui, "Rename", &name, Naming::Rename(id));
            }
            Msg::Named(modal, field, naming) => {
                let name = ui.get(field).map(|f| f.text().trim().to_string()).unwrap_or_default();
                ui.close(modal);
                if name.is_empty() {
                    return;
                }
                match naming {
                    Naming::New => self.create(&name),
                    Naming::Rename(id) => {
                        let notes = self.folders.iter_mut().flat_map(|f| &mut f.notes);
                        for note in notes.filter(|n| n.id == id) {
                            note.name = name.clone();
                            // the body opens with the name
                            if let Some((_, rest)) = note.body.split_once('\n') {
                                note.body = format!("{name}\n{rest}");
                            }
                        }
                    }
                }
                // a filter that hides the note just named would leave the page on another
                if !name.to_lowercase().contains(&self.filter.to_lowercase()) {
                    if let Some(field) = ui.get_mut(self.field) {
                        field.set_text("");
                    }
                    self.filter.clear();
                }
                self.rebuild(ui);
            }
            Msg::AskDelete => {
                let Some(tree) = ui.get(self.tree) else { return };
                let ids: Vec<u32> = tree
                    .selected_roots()
                    .into_iter()
                    .filter(|&id| self.note(id).is_some())
                    .collect();
                if ids.is_empty() {
                    self.say("select a note to delete");
                    return;
                }
                self.said.clear();
                let what = match ids.as_slice() {
                    &[one] => self.note(one).map(|n| n.name.clone()).unwrap_or_default(),
                    many => format!("{} notes", many.len()),
                };
                let mut modal = Modal::new("Delete")
                    .line(format!("Delete {what}?"))
                    .chip("delete")
                    .chip("keep");
                // Enter must not destroy by habit
                modal.main = 1;
                let modal = ui.open(modal);
                ui.set_resizable(modal, Resizable::Both);
                ui.on(modal, move |e| match e {
                    ModalEvent::Chip(0) => Some(Msg::Delete(modal, ids.clone())),
                    ModalEvent::Chip(_) | ModalEvent::Dismissed => Some(Msg::Close(modal)),
                    ModalEvent::Moved => None,
                });
                ui.focus(modal);
            }
            Msg::Delete(modal, ids) => {
                ui.close(modal);
                for folder in &mut self.folders {
                    folder.notes.retain(|n| !ids.contains(&n.id));
                }
                self.say(format!("deleted {}", ids.len()));
                self.rebuild(ui);
            }
            Msg::Close(modal) => ui.close(modal),
            Msg::MenuAtCursor => {
                let Some(tree) = ui.get(self.tree) else { return };
                let row = tree.visible().position(|&id| id == self.selected).unwrap_or(0);
                let row = row as i32 - tree.offset();
                let rect = ui.rect(self.tree);
                self.open_menu(ui, Point::new(rect.x + 8, rect.y + row + 1));
            }
            Msg::MenuAtCorner => {
                let size = ui.size();
                let corners = [(size.w - 1, size.h - 1), (0, size.h - 1), (size.w - 1, 0), (0, 0)];
                let (x, y) = corners[self.corner % 4];
                self.corner += 1;
                self.open_menu(ui, Point::new(x, y));
            }
        }
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let interrupt = key.ch == '\u{3}' || key.ctrl && (key.ch == 'c' || key.base == 'c');
        if interrupt {
            ui.quit();
            return true;
        }
        false
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        match key.key {
            // the filter goes on being typed into while these move the list under it
            Key::Up | Key::Down | Key::PageUp | Key::PageDown
                if ui.focused() == Some(self.field.into()) =>
            {
                let page = (ui.rect(self.tree).h - 1).max(1);
                let rows = match key.key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -page,
                    _ => page,
                };
                ui.with(self, self.tree, |tree, cx| {
                    tree.move_cursor_by(cx, rows);
                    // that leaves the selection behind, and the selection is what shows
                    if let Some(&id) = tree.selected() {
                        tree.scroll_to_node(cx, &id);
                    }
                });
            }
            Key::F4 => {
                self.prefs.theme = if self.prefs.theme == PAPER { 0 } else { PAPER };
                self.apply_settings(ui);
            }
            Key::F5 => {
                self.prefs.settings.animate = !self.prefs.settings.animate;
                self.apply_settings(ui);
            }
            Key::F6 => {
                self.prefs.settings.shadows = !self.prefs.settings.shadows;
                self.apply_settings(ui);
            }
            Key::F7 => {
                let slow = self.prefs.settings.entrance < Duration::from_millis(500);
                let (entrance, exit) = if slow { (1500, 1200) } else { (180, 140) };
                self.prefs.settings.entrance = Duration::from_millis(entrance);
                self.prefs.settings.exit = Duration::from_millis(exit);
                self.apply_settings(ui);
            }
            Key::F8 => {
                self.prefs.delay = (self.prefs.delay + 1) % DELAYS.len();
                self.apply_settings(ui);
            }
            Key::F9 => panic!("a panic asked for with F9: the terminal must be as it was"),
            Key::Escape => {
                if let Some(field) = ui.get_mut(self.field) {
                    field.set_text("");
                }
                self.filter.clear();
                self.rebuild(ui);
                ui.focus(self.tree);
            }
            Key::Char => match key.ch {
                'q' => ui.quit(),
                'n' => self.update(ui, Msg::NewNote),
                'd' => self.update(ui, Msg::AskDelete),
                'm' => self.update(ui, Msg::MenuAtCursor),
                'c' => self.update(ui, Msg::MenuAtCorner),
                ',' => self.update(ui, Msg::Settings),
                '/' => ui.focus(self.field),
                'o' => {
                    let shown = ui.style(self.own).is_some_and(|style| !style.collapsed);
                    ui.set_collapsed(self.own, shown);
                    ui.set_collapsed(self.page, !shown);
                    let ratio = ui.get(self.middle).map_or(0.5, Split::ratio);
                    let share = if shown { self.share } else { ratio.max(0.75) };
                    self.share = ratio;
                    Split::set_ratio(ui, self.middle, share);
                    // what had the keyboard may be gone from view
                    ui.focus(self.tree);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn mouse_preview(&mut self, ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        // a right click selects the row under it first, so the menu is about that one
        if event.kind == MouseKind::Press && event.button == 2 && ui.overlay_count() == 0 {
            let rect = ui.rect(self.tree);
            if rect.contains(event.x, event.y)
                && let Some(tree) = ui.get(self.tree)
                && let Some(&id) = tree.node_at(event.y - rect.y)
            {
                if let Some(tree) = ui.get_mut(self.tree) {
                    tree.select_nodes([&id]);
                }
                self.selected = id;
                ui.invalidate(self.page);
            }
        }
        false
    }
}

/// A button that looks pushed for a moment after a click.
struct Button(&'static str);

impl Styled for Button {}

impl Widget<Demo> for Button {
    type Event = ();

    fn measure(&mut self, _cx: &View<'_, Demo>, _room: Size) -> Size {
        Size::new(self.0.chars().count() as i32 + 2, 1)
    }

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Demo>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (mut fg, mut bg) = (theme.text, theme.panel_bg);
        // dark on a lit button, also where the panel is the terminal's own ground, which as a
        // text's colour would be the light one
        let ink = if theme.panel_bg.is_default() { theme.overlay_ground() } else { theme.panel_bg };
        if cx.pressed() {
            (fg, bg) = (ink, theme.warning);
        } else if cx.focused() {
            (fg, bg) = (ink, theme.accent);
        } else if cx.hovered() {
            (fg, bg) = (ink, theme.title);
        }
        let state = PartState {
            hover: cx.hovered(),
            focus: cx.focused(),
            pressed: cx.pressed(),
            ..PartState::default()
        };
        canvas.part(Part::Button { ground: bg, main: false }, canvas.bounds(), state);
        canvas.fill(bg);
        let fg = canvas.button_ink(false, fg);
        canvas.text(1, 0, self.0, TextStyle { fg, bg, bold: true });
    }

    fn key(&mut self, cx: &mut Cx<'_, Demo, ()>, key: &KeyEvent) -> bool {
        let pressed = matches!(key.key, Key::Enter | Key::Space);
        if pressed {
            cx.ui.emit(());
        }
        pressed
    }

    fn click(&mut self, cx: &mut Cx<'_, Demo, ()>, _at: Point) {
        cx.ui.emit(());
    }
}

/// The selected note.
struct Page;

impl Styled for Page {}

impl Widget<Demo> for Page {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Demo>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, border, title) = (theme.text, theme.border, theme.title);
        let whole = canvas.bounds();
        let note = cx.app.note(cx.app.selected);
        // a shorter note must not leave the end of a longer one
        canvas.fill(Color::DEFAULT);
        let name = note.map_or("No note selected", |n| n.name.as_str());
        canvas.frame(whole, &BoxStyle::ROUNDED, Some(border), Some(name), Some(title));
        if let Some(note) = note {
            let style = TextStyle { fg: text, ..TextStyle::default() };
            canvas.wrapped(2, 1, whole.w - 4, &note.body, style, whole.h - 2);
        }
    }
}

/// What to try, and how.
struct Guide;

/// Short enough to fit whole in 80 by 24.
const GUIDE: &[(&str, &str)] = &[
    ("Tree", "arrows, Enter, Space"),
    ("", "click, wheel, ctrl+click"),
    ("Filter", "/ type, ↑↓ Enter Esc"),
    ("", "click, drag to select"),
    ("Modal", "n new, Enter, Esc"),
    ("", "d delete, ← → Enter"),
    ("", "x, title drag, right size"),
    ("Size", "drag a line, 2x resets"),
    ("Menu", "m, arrows, → ← Enter"),
    ("", "right-click, hover Move to"),
    ("Edges", "c corners, right-click"),
    ("Tip", "rest on a button, F8 delay"),
    ("Drag", "a note onto a folder"),
    ("", "hold at tree's top/bottom"),
    ("Flash", "click a button quickly"),
    ("Look", ", settings, F4 theme"),
    ("", "o widgets made by hand"),
    ("", "F5 F6 motion, F7 slow"),
    ("Leave", "q or Ctrl+C, F9 panics"),
];

impl Styled for Guide {}

impl Widget<Demo> for Guide {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Demo>, canvas: &mut Canvas<'_>) {
        let theme = canvas.theme();
        let (text, accent, border, title) = (theme.text, theme.accent, theme.border, theme.title);
        let whole = canvas.bounds();
        canvas.frame(whole, &BoxStyle::ROUNDED, Some(border), Some("Try"), Some(title));
        let head = TextStyle { fg: accent, bold: true, ..TextStyle::default() };
        let body = TextStyle { fg: text, ..TextStyle::default() };
        for (y, &(what, how)) in (1..whole.h - 1).zip(GUIDE) {
            canvas.text(2, y, what, head);
            canvas.text(9, y, how, body);
        }
    }
}

fn build(ui: &mut Ui<Demo>) -> Demo {
    ui.set_ground(Some(ThemeRole::PanelBg));
    let root = ui.root(Container::column());
    let header = ui.add(root, Label::new(" Notes: a QxTui demo").fg(ThemeRole::Title));
    // a split keeps shares, so these give the side panes their widths on the screen they open on
    let width = ui.size().w;
    let (side, right) = (24, 36);
    let outer = side as f32 / (width - 1).max(1) as f32;
    let rest = (width - side - 2).max(1);
    let inner = (rest - right).max(0) as f32 / rest as f32;
    let body = ui.add(root, Split::new(outer).grow(1.0));
    let (left, middle) = Split::panes(ui, body, Container::column(), Split::new(inner));
    let (pages, _) = Split::panes(ui, middle, Container::column(), Guide);
    let page = ui.add(pages, Page.grow(1.0));
    let own = own::page(ui, pages);
    ui.set_collapsed(own, true);
    for split in [body, middle] {
        if let Some(split) = ui.get_mut(split) {
            (split.min_first, split.min_second) = (12, 12);
        }
    }
    let field = ui.add(left, TextField::new().placeholder("filter  ( / )").height(1));
    let tree = ui.add(
        left,
        TreeView::new(TreeItem::new(ROOT, "Notes"))
            .without_root()
            .detail(|app: &Demo, id: &u32, out: &mut String| {
                if let Some(folder) = app.folders.iter().find(|f| f.id == *id) {
                    out.push_str(&folder.notes.len().to_string());
                }
            })
            .drag_source(|app: &Demo, ids: &[u32]| {
                let notes: Vec<u32> =
                    ids.iter().copied().filter(|&id| app.note(id).is_some()).collect();
                let first = app.note(*notes.first()?)?;
                Some(DragData {
                    label: first.name.clone(),
                    count: notes.len(),
                    payload: Box::new(notes),
                    ..DragData::default()
                })
            })
            .accept_drop(|app: &Demo, _drag, onto: Option<&u32>| {
                match onto.and_then(|&id| app.folder_of(id)) {
                    Some(_) => DropEffect::Move,
                    None => DropEffect::None,
                }
            })
            .grow(1.0),
    );
    let bar = ui.add(root, Container::row().height(1).gap(1));
    let new = ui.add(bar, Button("New (n)"));
    let delete = ui.add(bar, Button("Delete (d)"));
    let menu = ui.add(bar, Button("Menu (m)"));
    let status = ui.add(
        root,
        LiveLabel::new::<Demo>(|app, out| {
            use std::fmt::Write;
            let on = |on| if on { "on" } else { "off" };
            let _ = write!(
                out,
                " motion {}  shadows {}  exit {} ms  tooltip {} ms  {}",
                on(app.prefs.settings.animate),
                on(app.prefs.settings.shadows),
                app.prefs.settings.exit.as_millis(),
                DELAYS[app.prefs.delay],
                app.said,
            );
        })
        .fg(ThemeRole::Dim),
    );

    ui.set_tooltip(header, "A rest on anything with a hint shows it");
    ui.set_tooltip(field, "Type to keep only the notes that match");
    ui.set_tooltip(new, "A modal with a text field (n)");
    ui.set_tooltip(delete, "Deletes the selected notes, after asking (d)");
    ui.set_tooltip(menu, "The menu a right click opens (m)");
    ui.set_tooltip(status, "F5 to F8 change these");
    ui.on(field, |e| match e {
        TextEvent::Changed(text) => Some(Msg::Filter(text)),
        TextEvent::Submitted(_) => Some(Msg::Searched),
    });
    ui.on(tree, |e| match e {
        TreeEvent::SelectionChanged(id) => Some(Msg::Select(id)),
        TreeEvent::Toggled(id) => Some(Msg::Toggled(id)),
        TreeEvent::Activated(id) => Some(Msg::Open(id)),
        TreeEvent::Dropped { keys, onto: Some(onto), .. } => Some(Msg::MoveNotes(keys, onto)),
        TreeEvent::Dropped { onto: None, .. } | TreeEvent::DoubleClicked(_) => None,
    });
    ui.on(new, |()| Some(Msg::NewNote));
    ui.on(delete, |()| Some(Msg::AskDelete));
    ui.on(menu, |()| Some(Msg::MenuAtCursor));
    for id in [WidgetId::from(root), tree.into(), page.into()] {
        ui.set_menu(id, |app: &Demo, _| app.menu());
    }

    let mut app = Demo {
        folders: sample(),
        closed: HashSet::new(),
        filter: String::new(),
        selected: 101,
        next: 1000,
        said: String::new(),
        prefs: Prefs {
            theme: 0,
            settings: OverlaySettings { animate: true, shadows: true, ..Default::default() },
            delay: 0,
        },
        before: Prefs { theme: 0, settings: OverlaySettings::default(), delay: 0 },
        corner: 0,
        tree,
        field,
        page,
        own,
        middle,
        share: inner,
    };
    app.apply_settings(ui);
    app.rebuild(ui);
    ui.focus(tree);
    app
}

fn main() -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    // the text look, to hold beside the graphical one
    ui.allow_shapes(!std::env::args().any(|arg| arg == "--plain"));
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui);
    ui.run(&mut app);
    Ok(())
}
