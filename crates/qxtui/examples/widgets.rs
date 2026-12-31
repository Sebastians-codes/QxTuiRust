//! Every widget the library brings that the notes demo has no use for, on one page.
//!
//! `cargo run --release -p qxtui --example widgets`
//!
//! The digits and letters of [`KEYS`] open what lies over the page, F4 goes on to the next
//! theme (dark, light, and two of the palette's colours), F5 turns motion off and on. `-- --plain` keeps the text look.

use std::io;
use std::time::Duration;

use qxtui::Color;
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::{ShadowStyle, Theme, ThemeRole};
use qxtui::core::{
    App, DragData, DropEffect, Id, MenuItem, OverlaySettings, Styled, Toast, ToastKind,
    ToastPlacement, Ui, View, Widget,
};
use qxtui::render::RingHistory;
use qxtui::render::TextStyle;
use qxtui::render::bar::Bar;
use qxtui::render::key_hints::KeyHintStyle;
use qxtui::render::sparkline::Sparkline;
use qxtui::render::status_line::{StatusItem, StatusLine};
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::{
    BarButton, Container, Divider, Finder, FinderItem, FinderPreview, KeyEntry, KeyGuide, Label,
    Menu, MenuBar, Panel, Picker, Prompt, Spinner, TabStrip, TextField, TreeItem, TreeView,
};

/// What each key opens.
const KEYS: [(char, &str); 9] = [
    ('p', "picker"),
    ('l', "picker without a search"),
    ('f', "finder"),
    ('r', "prompt"),
    ('g', "key guide"),
    ('i', "toast: info"),
    ('s', "toast: success"),
    ('w', "toast: warning"),
    ('e', "toast: error"),
];

const NAMES: [&str; 12] = [
    "Seed order",
    "Compost",
    "Watering plan",
    "Pruning",
    "Pests",
    "Harvest log",
    "Sourdough",
    "Stock",
    "Shopping",
    "Spice shelf",
    "Pickles",
    "Knife care",
];

struct Gallery {
    /// Which of [`themes`].
    theme: usize,
    settings: OverlaySettings,
    guide: Option<Id<KeyGuide>>,
}

/// Paper's colours, as the notes demo has them.
fn paper() -> Theme {
    let rgb = |c: u32| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    let colors = [
        0xc4c7cc, 0x202124, 0x2b2d31, 0x62666d, 0xd6d8dc, 0x0b63ce, 0x1a7f37, 0x9a6700, 0xc5221f,
        0xfbfbfc,
    ];
    let mut theme = Theme::new(colors.map(rgb), None);
    // a block of shadow is a grey slab on a light ground, and so is one that darkens to black
    theme.shadow_style = ShadowStyle::Soft;
    theme.shadow = Some(Color::rgb(0x9a, 0x9c, 0xa0));
    theme
}

fn themes() -> [Theme; 4] {
    [Theme::very_vague(), paper(), Theme::NIGHT, Theme::MONO]
}

impl Gallery {
    fn apply(&self, ui: &mut Ui<Self>) {
        let mut theme = themes()[self.theme].clone();
        theme.key_hints = KeyHintStyle::Caps;
        ui.set_theme(theme);
        ui.set_overlay_settings(self.settings);
    }

    fn open(&mut self, ui: &mut Ui<Self>, key: char) {
        let names = || NAMES.map(str::to_owned).to_vec();
        let toast = |kind, text: &str| Toast {
            kind,
            text: text.to_owned(),
            lasts: Duration::from_secs(6),
            ..Toast::default()
        };
        match key {
            'p' => {
                let picker = Picker::new("Open a note", names()).search(|query, items, shown| {
                    let query = query.to_lowercase();
                    let hits = items.iter().enumerate();
                    let hits = hits.filter(|(_, item)| item.to_lowercase().contains(&query));
                    shown.extend(hits.map(|(at, _)| at as u32));
                });
                ui.open(picker);
            }
            'l' => {
                ui.open(Picker::new("Move to", names()[..5].to_vec()));
            }
            'f' => {
                let finder = Finder::new("Find a note").preview(|item, _| {
                    let text = format!("{}\n\nwater early\nfeed weekly\ncheck leaves", item.text);
                    let mut preview = FinderPreview::new(text);
                    preview.line = Some(2);
                    Some(preview)
                });
                let id = ui.open(finder);
                if let Some(finder) = ui.get_mut(id) {
                    let rows = NAMES.map(|name| FinderItem {
                        detail: Some("Garden".to_owned()),
                        icon: Some("·".to_owned()),
                        ..FinderItem::new(name)
                    });
                    finder.set_items(rows.to_vec());
                    finder.set_loading(true);
                }
            }
            'r' => {
                ui.open(Prompt::new("New note", "its name"));
            }
            'g' => {
                if let Some(open) = self.guide.take() {
                    ui.close(open);
                    return;
                }
                let entries = KEYS.map(|(key, label)| KeyEntry {
                    key: key.to_string(),
                    label: label.to_owned(),
                    group: key == 'f',
                });
                self.guide = Some(ui.open(KeyGuide::new("space", entries.to_vec())));
            }
            'i' => ui.toast(toast(ToastKind::Info, "Twelve notes are kept in memory only.")),
            's' => ui.toast(toast(ToastKind::Success, "Saved Seed order")),
            'w' => ui.toast(toast(ToastKind::Warning, "The disk is nearly full.\n2 GB left")),
            'e' => ui.toast(toast(ToastKind::Error, "Could not reach the server")),
            _ => {}
        }
    }
}

impl App for Gallery {
    type Msg = char;

    fn update(&mut self, ui: &mut Ui<Self>, msg: char) {
        self.open(ui, msg);
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let interrupt = key.ch == '\u{3}' || key.ctrl && (key.ch == 'c' || key.base == 'c');
        if interrupt {
            ui.quit();
        }
        interrupt
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        match key.key {
            Key::F4 => {
                self.theme = (self.theme + 1) % themes().len();
                self.apply(ui);
            }
            Key::F5 => {
                self.settings.animate = !self.settings.animate;
                self.apply(ui);
            }
            Key::Char if key.ch == 'q' => ui.quit(),
            Key::Char => self.open(ui, key.ch),
            _ => {}
        }
    }
}

/// The painters of `render`, on a widget.
struct Meters;

impl Styled for Meters {}

impl Widget<Gallery> for Meters {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Gallery>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        let dim = TextStyle { fg: theme.dim, ..TextStyle::default() };
        canvas.fill(Color::DEFAULT);
        canvas.text(1, 0, "disk", dim);
        let bar = Bar { fg: theme.accent, empty_fg: theme.faint, ..Bar::default() };
        canvas.bar(&bar, 7, 0, 30, 0.63);
        canvas.text(1, 1, "load", dim);
        let mut load = RingHistory::new(30);
        (0..30).for_each(|i| load.push(50.0 + 45.0 * (i as f32 * 0.45).sin()));
        let line = Sparkline { fg: theme.success, scale_max: 100.0, ..Sparkline::default() };
        canvas.sparkline(&line, 7, 1, 30, &load);
        let piece = |text: &str, bg, fg| StatusItem { bg, fg, ..StatusItem::new(text) };
        let ink = canvas.ink_on(theme.accent);
        let left = [piece(" NORMAL ", theme.accent, ink), StatusItem::new(" notes.md")];
        let right = [StatusItem::new("Ln 4, Col 2 "), piece(" 3 ", theme.faint, theme.text)];
        let status =
            StatusLine { left: &left, right: &right, fg: theme.text, ..StatusLine::default() };
        canvas.status_line(&status, 0, 2, canvas.width());
    }
}

/// What the keys do.
struct Help;

impl Styled for Help {}

impl Widget<Gallery> for Help {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Gallery>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        let ink = |fg, bold| TextStyle { fg, bold, ..TextStyle::default() };
        let more = [("F4", "the next theme"), ("F5", "motion off or on"), ("q", "leaves")];
        let mut keys = [0; 4];
        for (y, (key, what)) in (0..).zip(KEYS) {
            canvas.text(1, y, key.encode_utf8(&mut keys), ink(theme.accent, true));
            canvas.text(5, y, what, ink(theme.text, false));
        }
        for (y, (key, what)) in (KEYS.len() as i32..).zip(more) {
            canvas.text(1, y, key, ink(theme.accent, true));
            canvas.text(5, y, what, ink(theme.text, false));
        }
    }
}

fn menus() -> Vec<Menu<Gallery>> {
    let row = |label: &str, key: char, hint: &str| MenuItem {
        hint: Some(hint.to_owned()),
        ..MenuItem::new(label, key)
    };
    let mut notes = Menu::new("Garden", |_: &Gallery| vec![MenuItem::new("Kitchen", 'i')]);
    notes.tag = true;
    let file = Menu::new("File", move |_: &Gallery| {
        vec![
            row("New note", 'r', "ctrl+n"),
            row("Open", 'p', "ctrl+o"),
            MenuItem::separator(),
            MenuItem::sub("Export", vec![MenuItem::new("As text", 's')]),
            MenuItem { enabled: false, ..row("Save", 's', "ctrl+k ctrl+s") },
        ]
    });
    let edit = Menu::new("Edit", move |_: &Gallery| vec![row("Find", 'f', "ctrl+shift+f")]);
    vec![notes, file, edit, Menu::new("View", |_: &Gallery| vec![MenuItem::new("Keys", 'g')])]
}

fn build(ui: &mut Ui<Gallery>) -> Gallery {
    ui.set_ground(Some(ThemeRole::PanelBg));
    ui.set_toast_placement(ToastPlacement::BottomRight);
    let root = ui.root(Container::column());

    let mut bar = MenuBar::new(menus());
    bar.search = Some("Search notes".to_owned());
    let back = |icon: &str, enabled| BarButton { enabled, ..BarButton::new(icon) };
    bar.leading = vec![back("‹", true), back("›", false)];
    let toggle = |icon: &str, on| BarButton {
        on: Some(on),
        tooltip: Some("Shows or hides the side pane".to_owned()),
        ..BarButton::new(icon)
    };
    bar.trailing = vec![toggle("◧", true), toggle("◨", false)];
    ui.add(root, bar);

    let mut tabs = TabStrip::new(["Seed order", "Compost", "Watering plan", "Pruning"]);
    (tabs.closable, tabs.addable, tabs.movable, tabs.focusable) = (true, true, true, true);
    tabs.tooltips = NAMES.map(|name| format!("{name}\nin Garden")).to_vec();
    ui.add(root, tabs);

    let body = ui.add(root, Container::row().grow(1.0));
    let folder = |at: u32, name: &str| {
        let notes = NAMES.iter().enumerate().map(|(i, name)| TreeItem::new(at + i as u32, *name));
        notes.fold(TreeItem::new(at + 50, name), TreeItem::child)
    };
    let all = ["Garden", "Kitchen", "Workshop", "Travel"];
    let all = (0..).zip(all).map(|(i, name)| folder(i * 100 + 100, name));
    let mut tree = TreeView::new(all.fold(TreeItem::new(0, "Notes"), TreeItem::child))
        .without_root()
        .detail(|_: &Gallery, key: &u32, out: &mut String| {
            if key % 100 == 50 {
                out.push_str("12");
            }
        })
        .drag_source(|_: &Gallery, keys: &[u32]| {
            let label = NAMES.get(*keys.first()? as usize % 100)?;
            Some(DragData {
                label: (*label).to_owned(),
                count: keys.len(),
                payload: Box::new(keys.to_vec()),
                ..DragData::default()
            })
        })
        .accept_drop(|_: &Gallery, _, _| DropEffect::Move);
    tree.select_nodes(&[102, 103, 250]);
    let tree = ui.add(body, tree.width(26));
    ui.add(body, Divider::new(26));

    let page = ui.add(body, Container::column().grow(1.0));
    let field = TextField::new().placeholder("a note's name, with suggestions");
    let field = field.suggest(|_: &Gallery, text| {
        let text = text.to_lowercase();
        let hits =
            NAMES.iter().filter(|name| !text.is_empty() && name.to_lowercase().contains(&text));
        hits.map(|&name| name.into()).collect()
    });
    let field = ui.add(page, field.height(1));
    let busy = ui.add(page, Container::row().height(1).gap(1));
    ui.add(busy, Spinner::new(12));
    ui.add(busy, Label::new("reading the notes").fg(ThemeRole::Dim));
    ui.add(page, Meters.height(3));
    let panel = ui.add(page, Panel::new("Keys").grow(1.0));
    ui.add(panel, Help.grow(1.0));
    let label = Label::new(" rest on the field for a tooltip").fg(ThemeRole::Dim);
    ui.add(root, label);
    ui.set_tooltip(field, "Type a letter to see what is there\nTab completes it");

    let settings = OverlaySettings { animate: true, shadows: true, ..OverlaySettings::default() };
    let app = Gallery { theme: 0, settings, guide: None };
    app.apply(ui);
    ui.focus(tree);
    app
}

fn main() -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    ui.allow_shapes(!std::env::args().any(|arg| arg == "--plain"));
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui);
    ui.run(&mut app);
    Ok(())
}
