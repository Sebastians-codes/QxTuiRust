//! A whole app driven by a script, against `Screens.cs`: what happened, the bytes and the
//! cells of every frame.

#[path = "screen/controls.rs"]
mod controls;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use parity::dump;
use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::anim::{AnimId, Easing, Repeat, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::{ShadowStyle, ThemeRole};
use qxtui::core::{
    App, ContextMenu, Cx, DropEffect, Flags, Id, MenuItem, Node, OverlaySettings, Resizable,
    Styled, Ui, View, Widget, WidgetId,
};
use qxtui::geom::Size;
use qxtui::layout::{Direction, Style};
use qxtui::terminal::{
    HeadlessHandle, HeadlessTerminal, Key, KeyEvent, MouseEvent, Terminal, Waker,
};
use qxtui::widgets::{
    Backdrop, CollapseDirection, Container, Divider, LiveLabel, Modal, ModalEvent, Panel,
    PanelEvent, PanelFrame, Split, TextEvent, TextField, TreeEvent, TreeItem, TreeView,
};

use controls::{Control, told_key, told_mouse};

const ROLES: [ThemeRole; 11] = [
    ThemeRole::Border,
    ThemeRole::Title,
    ThemeRole::Text,
    ThemeRole::Dim,
    ThemeRole::Faint,
    ThemeRole::Accent,
    ThemeRole::Success,
    ThemeRole::Warning,
    ThemeRole::Danger,
    ThemeRole::PanelBg,
    ThemeRole::Field,
];

/// What happened since the last frame, from the app and its terminal.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<String>>);

impl Log {
    fn say(&self, what: impl AsRef<str>) {
        let mut log = self.0.lock().unwrap();
        log.push_str(what.as_ref());
        log.push('\n');
    }
}

#[derive(Default)]
struct Texts {
    /// Each widget's, by its number.
    texts: Vec<String>,
    /// Each tree node's, by its key.
    details: HashMap<i32, String>,
    log: Log,
    /// What fields and trees said since the last frame, and what was copied.
    events: Rc<RefCell<String>>,
    /// What a paste reads.
    clipboard: Rc<RefCell<String>>,
    typed: Typed,
    ids: Vec<WidgetId>,
    numbers: HashMap<WidgetId, usize>,
    controls: HashMap<usize, Id<Control>>,
    splits: HashMap<usize, Id<Split>>,
    panels: HashMap<usize, Id<Panel>>,
    dividers: HashMap<usize, Id<Divider>>,
    timers: HashMap<i32, AnimId>,
}

enum Msg {
    Do(String),
    /// Logged and nothing more: what a picked row or a clicked chip says.
    Say(String),
    Every(i32, String),
    After(i32, String),
    Value(i32, usize, f32),
}

impl Texts {
    fn say(&mut self, what: std::fmt::Arguments<'_>) {
        self.log.say(what.to_string());
    }

    fn event(&self, what: std::fmt::Arguments<'_>) {
        // writing to a String cannot fail
        _ = writeln!(self.events.borrow_mut(), "{what}");
    }
}

fn hex(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

/// The widgets a script reaches into.
#[derive(Default)]
struct Typed {
    /// Trees light no row under the pointer.
    unlit: bool,
    trees: HashMap<usize, Id<TreeView<i32>>>,
    fields: HashMap<usize, Id<TextField>>,
}

/// Opens a menu where it is clicked, as an app's own widget would.
struct Opener {
    number: usize,
}

impl Widget<Texts> for Opener {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn click(&mut self, cx: &mut Cx<'_, Texts, ()>, local: qxtui::Point) {
        let rect = cx.ui.rect();
        let at = qxtui::Point::new(rect.x + local.x, rect.y + local.y);
        let rows = menu_items(&cx.app.texts[self.number]);
        cx.ui.open(ContextMenu::new(rows, at));
    }

    fn paint(&mut self, _cx: &View<'_, Texts>, _canvas: &mut Canvas<'_>) {}
}

/// Paints nothing; the widget the script's messages and timers are about.
struct Probe {
    id: usize,
    broken: bool,
}

impl Widget<Texts> for Probe {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Texts>, _canvas: &mut Canvas<'_>) {
        assert!(!self.broken, "broken");
    }

    fn tick(&mut self, cx: &mut Cx<'_, Texts, ()>, key: u32, cycle: i64) {
        cx.app.log.say(format!("own {} {key} {cycle}", self.id));
    }

    fn received(&mut self, cx: &mut Cx<'_, Texts, ()>, what: Box<dyn std::any::Any + Send>) {
        let text = what.downcast::<String>().expect("a text");
        cx.app.log.say(format!("received {} {text}", self.id));
    }
}

impl App for Texts {
    type Msg = Msg;

    const CATCHES_WIDGET_ERRORS: bool = true;

    fn update(&mut self, ui: &mut Ui<Self>, msg: Msg) {
        let line = match msg {
            Msg::Say(what) => {
                self.log.say(what);
                return;
            }
            Msg::Do(line) => {
                self.log.say(format!("update {line}"));
                line
            }
            Msg::Every(key, line) => {
                self.log.say(format!("every {key}"));
                line
            }
            Msg::After(key, line) => {
                self.log.say(format!("after {key}"));
                line
            }
            Msg::Value(key, at, value) => {
                self.texts[at] = (value.to_bits() as i32).to_string();
                self.log.say(format!("animate {key} {}", self.texts[at]));
                return;
            }
        };
        run(self, ui, &mut Line::new(&line));
    }

    fn fault(&mut self, _ui: &mut Ui<Self>, what: String) {
        self.log.say(format!("fault {what}"));
    }

    fn widget_error(&mut self, _ui: &mut Ui<Self>, id: WidgetId, what: &str) {
        let at = self.numbers[&id];
        self.say(format_args!("widget error {at} {what}"));
    }

    fn key_preview(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let held = held(ui);
        self.say(format_args!("preview {} {held}", told_key(key)));
        key.ch == 'q'
    }

    fn on_key(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.say(format_args!("app key {}", told_key(key)));
    }

    fn on_key_release(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        let held = held(ui);
        self.say(format_args!("app release {} {held}", told_key(key)));
    }

    fn on_paste(&mut self, _ui: &mut Ui<Self>, text: &str) -> bool {
        self.say(format_args!("paste {text}"));
        text.starts_with('y')
    }

    fn mouse_preview(&mut self, _ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        self.say(format_args!("mouse preview {}", told_mouse(event)));
        event.button == 1
    }

    fn on_ctrl_wheel(&mut self, _ui: &mut Ui<Self>, turn: i32) -> bool {
        self.say(format_args!("ctrl wheel {turn}"));
        true
    }

    fn focus_changed(&mut self, _ui: &mut Ui<Self>, to: Option<WidgetId>) {
        match to {
            Some(to) => {
                let to = self.numbers[&to];
                self.say(format_args!("focus {to}"));
            }
            None => self.say(format_args!("focus -")),
        }
    }
}

/// A headless terminal that says when the app takes and leaves it, and keeps what is written
/// to frames only, as the script's one on the other side does.
struct Scripted(HeadlessTerminal, Log);

impl Terminal for Scripted {
    fn size(&self) -> Size {
        self.0.size()
    }

    fn enter(&mut self) -> io::Result<()> {
        self.1.say("enter");
        Ok(())
    }

    fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
        self.1.say(if keep_screen { "exit keep" } else { "exit" });
        Ok(())
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        self.0.writer()
    }

    fn read(&mut self, into: &mut [u8]) -> usize {
        self.0.read(into)
    }

    fn wait(&mut self, limit: Option<Duration>) {
        self.0.wait(limit);
    }

    fn waker(&self) -> Waker {
        self.0.waker()
    }

    fn take_resize(&mut self) -> bool {
        self.0.take_resize()
    }

    fn resize_pending(&self) -> bool {
        self.0.resize_pending()
    }

    fn suspend(&mut self) {
        self.1.say("suspend");
    }

    fn resume(&mut self) {
        self.1.say("resume");
    }
}

fn held(ui: &Ui<Texts>) -> String {
    let k = ui.keys();
    let down = |key| k.is_down(key);
    let char_down = |c| k.is_char_down(c);
    let bits = [
        k.shift(),
        k.ctrl(),
        k.alt(),
        k.any_down(),
        down(Key::Enter),
        down(Key::Tab),
        down(Key::BackTab),
        down(Key::Space),
        down(Key::Up),
        down(Key::Shift),
        down(Key::Char),
        char_down(' '),
        char_down('a'),
        char_down('A'),
        char_down('b'),
        char_down('é'),
        char_down('É'),
        char_down('1'),
        char_down('q'),
    ];
    let bits: String = bits.iter().map(|&b| if b { '1' } else { '0' }).collect();
    format!("held {} {bits}", k.count())
}

fn id(l: &mut Line) -> usize {
    l.int() as usize
}

fn size(style: &mut Style, l: &mut Line) {
    let given = |v: i32| (v >= 0).then_some(v);
    style.width = given(l.int());
    style.height = given(l.int());
    style.grow = l.int() as f32;
    style.gap = l.int();
}

fn add(ui: &mut Ui<Texts>, app: &mut Texts, l: &mut Line) {
    let (new, parent, kind) = (id(l), id(l), l.int());
    let mut style = Style::default();
    size(&mut style, l);
    style.pad_x = l.int();
    let fg = ROLES[id(l)];
    let bg = l.int();
    let inset = l.int();
    assert_eq!((new, app.texts.len()), (app.ids.len(), app.ids.len()));
    app.texts.push(l.text().to_owned());
    let parent = app.ids[parent];
    let added = if kind == 2 {
        let mut label =
            LiveLabel::new(move |app: &Texts, out: &mut qxtui::widgets::LabelText<'_>| {
                out.push_str(&app.texts[new]);
            })
            .fg(fg)
            .inset(inset);
        if bg >= 0 {
            label = label.bg(ROLES[bg as usize]);
        }
        ui.add(parent, label.styled(|s| *s = style)).raw()
    } else if kind == 4 {
        style.direction = Direction::Row;
        let control = ui.add(parent, Node { widget: Control::new(new), style });
        app.controls.insert(new, control);
        control.raw()
    } else if kind == 5 {
        style.direction = Direction::Row;
        ui.add(parent, Node { widget: Opener { number: new }, style }).raw()
    } else if kind == 3 {
        style.direction = Direction::Row;
        ui.add(parent, Node { widget: Probe { id: new, broken: false }, style }).raw()
    } else {
        let flex: Node<Container> = if kind == 0 { Container::row() } else { Container::column() };
        let flex = flex.styled(|s| *s = Style { direction: s.direction, ..style });
        ui.add(parent, flex).raw()
    };
    app.ids.push(added);
    app.numbers.insert(added, new);
}

/// The next node of a script and how deep it is.
fn node(app: &mut Texts, l: &mut Line) -> (usize, TreeItem<i32>) {
    let depth = id(l);
    let key = l.int();
    let open = l.bool();
    let role = l.int();
    let glyph = l.text().to_owned();
    let glyph_role = l.int();
    let mut item = TreeItem::new(key, l.text());
    let detail = l.text();
    if !detail.is_empty() {
        app.details.insert(key, detail.to_owned());
    }
    item.expanded = open;
    item.role = (role >= 0).then(|| ROLES[role as usize]);
    item.glyph = (!glyph.is_empty()).then_some(glyph);
    item.glyph_role = (glyph_role >= 0).then(|| ROLES[glyph_role as usize]);
    (depth, item)
}

/// The items of `count` nodes in preorder, those at depth 1 and what is under them.
fn items(app: &mut Texts, l: &mut Line, count: usize) -> Vec<TreeItem<i32>> {
    // the open ancestors, the outermost first, under one that holds the answer
    let mut path = vec![TreeItem::new(0, "")];
    let close = |path: &mut Vec<TreeItem<i32>>, depth: usize| {
        while path.len() > depth {
            let done = path.pop().expect("deeper than the holder");
            path.last_mut().expect("the holder stays").children.push(done);
        }
    };
    for _ in 0..count {
        let (depth, item) = node(app, l);
        close(&mut path, depth);
        path.push(item);
    }
    close(&mut path, 1);
    path.pop().expect("the holder").children
}

/// A `field` or `tree` line.
fn add_typed(ui: &mut Ui<Texts>, app: &mut Texts, verb: &str, l: &mut Line) {
    let (new, parent) = (id(l), id(l));
    let mut style = Style::default();
    let given = |v: i32| (v >= 0).then_some(v);
    style.width = given(l.int());
    style.height = given(l.int());
    style.grow = l.int() as f32;
    assert_eq!((new, app.texts.len()), (app.ids.len(), app.ids.len()));
    app.texts.push(String::new());
    let parent = app.ids[parent];
    if verb == "field" {
        let multiline = l.bool();
        let mask = l.text().chars().next();
        let hint = l.text();
        let mut field = TextField::new();
        if multiline {
            field = field.multiline();
        }
        if let Some(mask) = mask {
            field = field.mask(mask);
        }
        if !hint.is_empty() {
            field = field.placeholder(hint);
        }
        let added = ui.add(parent, field.styled(|s| *s = style));
        let events = app.events.clone();
        ui.on(added, move |said| {
            let (what, text) = match said {
                TextEvent::Changed(text) => ("changed", text),
                TextEvent::Submitted(text) => ("submitted", text),
            };
            // writing to a String cannot fail
            _ = writeln!(events.borrow_mut(), "{what} {new} {}", hex(&text));
            None
        });
        app.typed.fields.insert(new, added);
        app.ids.push(added.raw());
        app.numbers.insert(added.raw(), new);
        return;
    }
    let (root_shown, descend, bar, unfocused) = (l.bool(), l.bool(), l.bool(), l.bool());
    let scroll_off = l.int();
    let empty = l.text().to_owned();
    let count = id(l);
    let (_, mut root) = node(app, l);
    root.children = items(app, l, count - 1);
    let mut tree = TreeView::new(root)
        .detail(|app: &Texts, key, out| {
            if let Some(detail) = app.details.get(key) {
                out.push_str(detail);
            }
        })
        .accept_drop(|_: &Texts, _, onto: Option<&i32>| match onto {
            Some(key) if key % 2 == 0 => DropEffect::Move,
            _ => DropEffect::None,
        })
        .on_drop(move |app: &mut Texts, _, onto, effect| {
            let onto = onto.copied().unwrap_or(-1);
            app.event(format_args!("dropped {new} {onto} {}", effect as i32));
        });
    if !root_shown {
        tree = tree.without_root();
    }
    tree.mark_descendants = descend;
    tree.highlight_hover_row = !app.typed.unlit;
    tree.show_scrollbar = bar;
    tree.cursor_visible_unfocused = unfocused;
    tree.scroll_off = scroll_off;
    tree.empty_text = (!empty.is_empty()).then_some(empty);
    let added = ui.add(parent, tree.styled(|s| *s = style));
    let events = app.events.clone();
    ui.on(added, move |said| {
        let (what, key) = match said {
            TreeEvent::Activated(key) => ("activated", key),
            TreeEvent::DoubleClicked(key) => ("double clicked", key),
            TreeEvent::Toggled(key) => ("toggled", key),
            TreeEvent::SelectionChanged(key) => ("selection", key),
            // no tree of a script is a drag source, and `on_drop` takes the others
            TreeEvent::Dropped { .. } => return None,
        };
        // writing to a String cannot fail
        _ = writeln!(events.borrow_mut(), "{what} {new} {key}");
        None
    });
    app.typed.trees.insert(new, added);
    app.ids.push(added.raw());
    app.numbers.insert(added.raw(), new);
}

fn add_split(ui: &mut Ui<Texts>, app: &mut Texts, l: &mut Line) {
    let (new, parent) = (id(l), id(l));
    let mut style = Style::default();
    let given = |v: i32| (v >= 0).then_some(v);
    style.width = given(l.int());
    style.height = given(l.int());
    style.grow = l.int() as f32;
    let (stacked, ratio) = (l.bool(), l.int() as f32 / 100.0);
    let (min_first, min_second, focusable) = (l.int(), l.int(), l.bool());
    let mut pane = |app: &mut Texts| {
        let number = id(l);
        let column = l.bool();
        app.texts.push(String::new());
        (number, if column { Container::column() } else { Container::row() })
    };
    assert_eq!(new, app.texts.len());
    app.texts.push(String::new());
    let (first, first_box) = pane(app);
    let (second, second_box) = pane(app);
    let mut split = if stacked { Split::stacked(ratio) } else { Split::new(ratio) };
    split.widget.min_first = min_first;
    split.widget.min_second = min_second;
    split.widget.focusable = focusable;
    let parent = app.ids[parent];
    let added = ui.add(
        parent,
        split.styled(|s| {
            (s.width, s.height, s.grow) = (style.width, style.height, style.grow);
        }),
    );
    app.splits.insert(new, added);
    app.ids.push(added.raw());
    app.numbers.insert(added.raw(), new);
    let (a, b) = Split::panes(ui, added, first_box, second_box);
    for (number, pane) in [(first, a.raw()), (second, b.raw())] {
        app.ids.push(pane);
        app.numbers.insert(pane, number);
    }
}

/// An `at` line as the bytes the terminal would send.
fn at_line(ui: &Ui<Texts>, app: &Texts, l: &mut Line) -> String {
    let split = app.splits[&id(l)];
    let (along, off, code) = (l.int(), l.int(), l.int());
    let first = ui.children(split).next().expect("a first pane");
    let (rect, first) = (ui.rect(split), ui.rect(first));
    let stacked = ui.style(split).is_some_and(|s| s.direction == Direction::Column);
    let x = if stacked { rect.x + along } else { first.right() + off };
    let y = if stacked { first.bottom() + off } else { rect.y + along };
    format!("\x1b[<{code};{};{}M", x.max(0) + 1, y.max(0) + 1)
}

fn add_panel(ui: &mut Ui<Texts>, app: &mut Texts, l: &mut Line) {
    let (new, parent) = (id(l), id(l));
    let given = |v: i32| (v >= 0).then_some(v);
    let (width, height, grow, min) =
        (given(l.int()), given(l.int()), l.int() as f32, given(l.int()));
    let frame = if l.bool() { PanelFrame::Header } else { PanelFrame::Box };
    let direction = [
        CollapseDirection::Left,
        CollapseDirection::Right,
        CollapseDirection::Up,
        CollapseDirection::Down,
    ][id(l)];
    let (collapsible, chip_when_open, highlight_focus) = (l.bool(), l.bool(), l.bool());
    let lead = l.text().to_owned();
    assert_eq!((new, app.texts.len()), (app.ids.len(), app.ids.len()));
    app.texts.push(l.text().to_owned());
    let mut node = Panel::live(move |app: &Texts, out| out.push_str(&app.texts[new]));
    node.widget.frame = frame;
    node.widget.direction = direction;
    node.widget.chip_when_open = chip_when_open;
    node.widget.highlight_focus = highlight_focus;
    // a script's lead chips are a handful
    node.widget.lead_chip = (!lead.is_empty()).then(|| &*Box::leak(lead.into_boxed_str()));
    if collapsible {
        node = Panel::collapsible(node);
    }
    let style = &mut node.style;
    (style.width, style.height, style.grow) = (width, height, grow);
    style.direction = Direction::Column;
    if matches!(direction, CollapseDirection::Up | CollapseDirection::Down) {
        style.min_height = min;
    } else {
        style.min_width = min;
    }
    let parent = app.ids[parent];
    let added = ui.add(parent, node);
    ui.on(added, move |event| {
        Some(Msg::Say(match event {
            PanelEvent::Folded(folded) => format!("folded {new} {}", u8::from(folded)),
            PanelEvent::LeadChip => format!("lead {new}"),
        }))
    });
    app.panels.insert(new, added);
    app.ids.push(added.raw());
    app.numbers.insert(added.raw(), new);
}

fn add_divider(ui: &mut Ui<Texts>, app: &mut Texts, l: &mut Line) {
    let (new, parent) = (id(l), id(l));
    let (stacked, after) = (l.bool(), l.bool());
    let (size, min, max, focusable, back) = (l.int(), l.int(), l.int(), l.bool(), l.int());
    let pane = if l.bool() { Container::column() } else { Container::row() };
    assert_eq!((new, app.texts.len()), (app.ids.len(), app.ids.len()));
    app.texts.extend([String::new(), String::new()]);
    let mut line = if stacked { Divider::stacked(size) } else { Divider::new(size) };
    if after {
        line = Divider::after(line);
    }
    if min >= 0 {
        line.widget.min = min;
    }
    if max >= 0 {
        line.widget.max = max;
    }
    line.widget.focusable = focusable;
    line.widget.background = (back >= 0).then(|| ROLES[back as usize]);
    let parent = app.ids[parent];
    let (line, pane) = if after {
        let line = ui.add(parent, line);
        (line, ui.add(parent, pane))
    } else {
        let pane = ui.add(parent, pane);
        (ui.add(parent, line), pane)
    };
    app.dividers.insert(new, line);
    for (number, id) in [(new, line.raw()), (new + 1, pane.raw())] {
        app.ids.push(id);
        app.numbers.insert(id, number);
    }
}

/// An `on` line as the bytes the terminal would send.
fn on_widget(ui: &Ui<Texts>, app: &Texts, l: &mut Line) -> String {
    let rect = ui.rect(app.ids[id(l)]);
    let (dx, dy, code, up) = (l.int(), l.int(), l.int(), l.bool());
    let x = if dx < 0 { rect.right() } else { rect.x } + dx;
    let y = rect.y + dy;
    let end = if up { 'm' } else { 'M' };
    format!("\x1b[<{code};{};{}{end}", x.max(0) + 1, y.max(0) + 1)
}

/// What a script does to a tree or a field.
fn drive(ui: &mut Ui<Texts>, app: &mut Texts, verb: &str, l: &mut Line) {
    let at = id(l);
    if verb == "value" || verb == "range" {
        // the script still drives one that went with a parent it was never attached away from:
        // the C# refuses some attaches, which the script's maker cannot tell
        let Some(field) = ui.get_mut(app.typed.fields[&at]) else { return };
        if verb == "value" {
            field.set_text(l.text());
        } else {
            let (start, length) = (id(l), id(l));
            let byte = |text: &str, chars: usize| {
                text.char_indices().nth(chars).map_or(text.len(), |(at, _)| at)
            };
            let from = byte(field.text(), start);
            let to = byte(field.text(), start + length);
            field.select(from, to - from);
        }
        return;
    }
    let tree = app.typed.trees[&at];
    if ui.get(tree).is_none() {
        return;
    }
    match verb {
        "kids" => {
            let key = l.int();
            let count = id(l);
            let items = items(app, l, count);
            ui.get_mut(tree).expect("a live tree").set_children(&key, items);
        }
        "open" => {
            let key = l.int();
            ui.get_mut(tree).expect("a live tree").set_expanded(&key, l.bool());
        }
        "label" => {
            let key = l.int();
            ui.get_mut(tree).expect("a live tree").set_label(&key, l.text());
        }
        "top" => ui
            .with(app, tree, |view, cx| {
                let first = view.visible().next().copied();
                match first {
                    Some(first) => view.select_nodes([&first]),
                    None => view.clear_selection(),
                }
                view.scroll_to(cx, 0);
            })
            .expect("a live tree"),
        "pick" => {
            let keys: Vec<i32> = (0..l.int()).map(|_| l.int()).collect();
            ui.get_mut(tree).expect("a live tree").select_nodes(&keys);
        }
        "mark" => {
            let key = l.int();
            ui.get_mut(tree).expect("a live tree").set_marked(&key, l.bool());
        }
        "clear" => ui.get_mut(tree).expect("a live tree").clear_selection(),
        "goto" => {
            let key = l.int();
            ui.with(app, tree, |view, cx| view.scroll_to_node(cx, &key)).expect("a live tree");
        }
        "scroll" => {
            let rows = l.int();
            ui.with(app, tree, |view, cx| view.scroll_by(cx, rows)).expect("a live tree");
        }
        "move" => {
            let rows = l.int();
            ui.with(app, tree, |view, cx| view.move_cursor_by(cx, rows)).expect("a live tree");
        }
        verb => panic!("no verb {verb}"),
    }
}

/// One row of a script's menu, as `Screens.cs` reads it.
fn item(spec: &str) -> MenuItem<Msg> {
    if spec == "-" {
        return MenuItem::separator();
    }
    let (spec, key) = match spec.split_once('*') {
        Some((spec, key)) => (spec, key.chars().next()),
        None => (spec, None),
    };
    let (spec, hint) = match spec.split_once(';') {
        Some((spec, hint)) => (spec, Some(hint.to_owned())),
        None => (spec, None),
    };
    let (spec, enabled) = match spec.strip_prefix('!') {
        Some(rest) => (rest, false),
        None => (spec, true),
    };
    let mut row = match spec.strip_suffix('>') {
        Some(label) => MenuItem::sub(
            label,
            vec![item(&format!("{label}a")), item(&format!("{label}b longer"))],
        ),
        None => MenuItem::new(spec, Msg::Say(format!("picked {spec}"))),
    };
    (row.key, row.hint, row.enabled) = (key, hint, enabled);
    row
}

fn menu_items(spec: &str) -> Vec<MenuItem<Msg>> {
    spec.split('|').map(item).collect()
}

fn modal(ui: &mut Ui<Texts>, app: &mut Texts, l: &mut Line) {
    let number = id(l);
    let backdrop = [Backdrop::None, Backdrop::Clear, Backdrop::Dim][id(l)];
    let mut modal = Modal::<Texts>::new("").backdrop(backdrop);
    modal.body_rows = l.int();
    modal.outside_closes = l.bool();
    modal.pass_keys = l.bool();
    modal.maximized = l.bool();
    modal.offset = qxtui::Point::new(l.int(), l.int());
    let given = |v: i32| (v >= 0).then_some(v);
    modal.force_width = given(l.int());
    modal.force_height = given(l.int());
    let (fit_w, fit_h) = (l.int(), l.int());
    if fit_w >= 0 {
        modal.fit_body = Some(Box::new(move |_| qxtui::Size::new(fit_w, fit_h)));
    }
    l.text().clone_into(&mut modal.title);
    let text = l.text();
    if !text.is_empty() {
        modal.lines = text.split('\n').map(str::to_owned).collect();
    }
    let chips = l.text();
    if !chips.is_empty() {
        modal.chips = chips.split('|').map(str::to_owned).collect();
    }
    assert_eq!((number, app.texts.len()), (app.ids.len(), app.ids.len()));
    let open = ui.open(modal);
    ui.on(open, move |event| match event {
        ModalEvent::Chip(i) => Some(Msg::Say(format!("chip {number} {i}"))),
        ModalEvent::Moved => Some(Msg::Say(format!("modal moved {number}"))),
        ModalEvent::Dismissed => None,
    });
    app.texts.push(String::new());
    app.ids.push(open.raw());
    app.numbers.insert(open.raw(), number);
}

/// Tells the app what a call without it owes: the original calls back inside the call, the
/// port once it has the app and no handler runs.
fn deliver(app: &mut Texts, ui: &mut Ui<Texts>) {
    let root = app.ids[0].cast::<Container>();
    ui.with(app, root, |_, _| {});
}

/// One line of a script, from the test or from inside the app.
fn run(app: &mut Texts, ui: &mut Ui<Texts>, l: &mut Line) {
    let verb = l.verb().to_owned();
    let widget = |app: &Texts, l: &mut Line| app.ids[id(l)];
    let ms = |l: &mut Line| Duration::from_millis(l.int() as u64);
    match verb.as_str() {
        "add" => add(ui, app, l),
        "remove" => ui.remove(widget(app, l)),
        "detach" => ui.detach(widget(app, l)),
        "attach" => {
            let parent = widget(app, l);
            ui.attach(parent, widget(app, l));
        }
        "text" => {
            let at = id(l);
            l.text().clone_into(&mut app.texts[at]);
        }
        "style" => {
            let at = widget(app, l);
            if let Some(style) = ui.style_mut(at) {
                size(style, l);
            }
        }
        "collapse" => {
            let at = widget(app, l);
            ui.set_collapsed(at, l.bool());
        }
        "enable" => {
            let at = widget(app, l);
            ui.set_enabled(at, l.bool());
        }
        "flags" => {
            let control = app.controls[&id(l)];
            ui.get_mut(control).expect("a live control").set(l.int());
            ui.invalidate(control);
        }
        "resizable" => {
            let at = widget(app, l);
            let how = [Resizable::No, Resizable::Width, Resizable::Height, Resizable::Both];
            ui.set_resizable(at, how[id(l)]);
        }
        "focus" => ui.focus(widget(app, l)),
        "blur" => ui.blur(),
        "tabs" => ui.tab_cycles_focus(l.bool()),
        "tick" => ui.clock_mut().advance(ms(l)),
        "post" => ui.sender().post(Msg::Do(l.text().to_owned())),
        "every" => {
            let (key, interval, line) = (l.int(), ms(l), l.text().to_owned());
            let timer = ui.every(interval, move || Msg::Every(key, line.clone()));
            app.timers.insert(key, timer);
        }
        "after" => {
            let (key, interval, line) = (l.int(), ms(l), l.text().to_owned());
            let timer = ui.after(interval, move || Msg::After(key, line.clone()));
            app.timers.insert(key, timer);
        }
        "cancel" => {
            if let Some(timer) = app.timers.remove(&l.int()) {
                ui.cancel(timer);
            }
        }
        "own" => {
            let at = widget(app, l).cast::<Probe>();
            let (key, interval) = (l.int() as u32, ms(l));
            ui.with(app, at, |_, cx| cx.ui.every(key, interval));
        }
        "animate" => {
            let (key, at) = (l.int(), id(l));
            let (from, to) = (l.int() as f32, l.int() as f32);
            let duration = ms(l);
            let easing = [
                Easing::Linear,
                Easing::InQuad,
                Easing::OutQuad,
                Easing::InOutQuad,
                Easing::OutCubic,
                Easing::InOutCubic,
                Easing::OutBack,
            ][id(l)];
            let repeat = [Repeat::None, Repeat::Loop, Repeat::Reverse][id(l)];
            let transition = Transition { duration, easing, repeat, delay: ms(l) };
            ui.animate(from, to, transition, move |value| Msg::Value(key, at, value));
        }
        "to" => {
            let at = widget(app, l);
            ui.sender().to(at, l.text().to_owned());
        }
        // the work of a job is done when the script ends it
        "job" => {}
        "finish" => {
            let _key = l.int();
            let line = l.text().to_owned();
            ui.spawn(move |_| Msg::Do(line));
            ui.run_held_jobs();
        }
        "fail" => {
            let _key = l.int();
            let why = l.text().to_owned();
            ui.spawn(move |_| panic!("{why}"));
            ui.run_held_jobs();
        }
        "external" => {
            let (keep, code) = (l.bool(), l.int());
            let mut program = Command::new("/bin/sh");
            // below zero: the signal that ends it
            let end = if code < 0 { format!("kill {code} $$") } else { format!("exit {code}") };
            program.args(["-c", &end]);
            deliver(app, ui);
            let code = ui.run_external(&mut program, keep).expect("it ran");
            deliver(app, ui);
            app.log.say(format!("external {code}"));
        }
        "reattach" => {
            deliver(app, ui);
            ui.reattach();
            deliver(app, ui);
        }
        "releases" => {
            deliver(app, ui);
            ui.key_releases(l.bool());
            deliver(app, ui);
        }
        "kitty" => ui.kitty_keyboard(l.bool()),
        "held" => {
            deliver(app, ui);
            let available = u8::from(ui.key_releases_available());
            app.log.say(format!("{} available {available}", held(ui)));
        }
        "break" => {
            let at = widget(app, l).cast::<Probe>();
            let broken = l.bool();
            if let Some(probe) = ui.get_mut(at) {
                probe.broken = broken;
            }
        }
        "modal" => modal(ui, app, l),
        "menu" => {
            let at = qxtui::Point::new(l.int(), l.int());
            let title = l.text().to_owned();
            let (most, centered, selectable) = (l.int(), l.bool(), l.bool());
            let mut menu = ContextMenu::new(menu_items(l.text()), at);
            menu.title = title;
            menu.max_rows = usize::try_from(most).ok();
            (menu.centered, menu.selectable) = (centered, selectable);
            ui.open(menu);
        }
        "menuof" => {
            let at = widget(app, l);
            let spec = l.text().to_owned();
            ui.set_menu(at, move |_, at| {
                let here = Msg::Say("picked at".to_owned());
                let mut rows = vec![MenuItem::new(format!("{},{}", at.x, at.y), here)];
                rows.extend(menu_items(&spec));
                rows
            });
        }
        "tooltip" => {
            let at = widget(app, l);
            ui.set_tooltip(at, l.text());
        }
        "tipdelay" => ui.set_default_tooltip_delay(ms(l)),
        "close" => ui.close(widget(app, l)),
        "hide" => ui.hide(widget(app, l)),
        "show" => _ = ui.show(widget(app, l)),
        "front" => ui.bring_to_front(widget(app, l)),
        "overlays" => ui.set_overlay_settings(OverlaySettings {
            animate: l.bool(),
            shadows: l.bool(),
            at_top: l.bool(),
            ..ui.overlay_settings()
        }),
        "shading" => {
            let (soft, tinted) = (l.bool(), l.bool());
            let mut theme = ui.theme().clone();
            theme.shadow_style = if soft { ShadowStyle::Soft } else { ShadowStyle::Block };
            theme.shadow = tinted.then_some(theme.border);
            ui.set_theme(theme);
        }
        "unlit" => app.typed.unlit = true,
        "clipboard" => l.text().clone_into(&mut app.clipboard.borrow_mut()),
        "field" | "tree" => add_typed(ui, app, &verb, l),
        "split" => add_split(ui, app, l),
        "panel" => add_panel(ui, app, l),
        "divider" => add_divider(ui, app, l),
        "fold" => {
            let at = app.panels[&id(l)];
            Panel::fold(ui, at, l.bool());
        }
        "collapsible" => {
            let at = app.panels[&id(l)];
            Panel::set_collapsible(ui, at, l.bool());
        }
        "line" => {
            let at = app.dividers[&id(l)];
            Divider::set_size(ui, at, l.int());
        }
        "sized" => {
            let at = id(l);
            let size = ui.get(app.dividers[&at]).expect("a live divider").size();
            app.say(format_args!("sized {at} {size}"));
        }
        "ratio" => {
            let at = app.splits[&id(l)];
            Split::set_ratio(ui, at, l.int() as f32 / 100.0);
        }
        "mins" => {
            let split = ui.get_mut(app.splits[&id(l)]).expect("a live split");
            (split.min_first, split.min_second) = (l.int(), l.int());
        }
        "dirty" => ui.invalidate(app.ids[id(l)]),
        "share" => {
            let at = id(l);
            let ratio = ui.get(app.splits[&at]).expect("a live split").ratio();
            app.say(format_args!("share {at} {}", ratio.to_bits() as i32));
        }
        verb => drive(ui, app, verb, l),
    }
}

/// The C# parks the cursor a different number of times (parity/DIVERGENCES.md).
fn unparked(mut bytes: Vec<u8>) -> Vec<u8> {
    let (park, end) = (b"\x1b[1;1H", b"\x1b[?2026l");
    if bytes.ends_with(end) && bytes[..bytes.len() - end.len()].ends_with(park) {
        let at = bytes.len() - end.len() - park.len();
        bytes.drain(at..at + park.len());
    }
    bytes
}

fn port(script: &Script) -> Reply {
    let mut app = Texts::default();
    let mut ui: Ui<Texts> = Ui::new(1, 1);
    let mut terminal: Option<HeadlessHandle> = None;
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        match Line::new(line).verb() {
            "new" => {
                l.verb();
                let size = Size { w: l.int(), h: l.int() };
                ui = Ui::new(size.w, size.h);
                ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
                app = Texts { log: app.log.clone(), ..Texts::default() };
                let (events, clipboard) = (app.events.clone(), app.clipboard.clone());
                ui.set_clipboard(
                    move |text| {
                        // writing to a String cannot fail
                        _ = writeln!(events.borrow_mut(), "copy {}", hex(text));
                    },
                    move || Some(clipboard.borrow().clone()),
                );
                let headless = HeadlessTerminal::new(size).expect("a terminal");
                terminal = Some(headless.handle());
                ui.connect(Scripted(headless, app.log.clone())).expect("connects");
                ui.hold_jobs();
                // the other side's terminal is entered by its run, which a script has none of
                app.log.0.lock().unwrap().clear();
                // as the other side does for an app that takes pastes
                ui.ask_mode(b"\x1b[?2004h");
                ui.drain();
                terminal.as_ref().expect("new comes first").take_output();
                app.ids.push(ui.root(Container::column()).raw());
                app.numbers.insert(app.ids[0], 0);
                app.texts.push(String::new());
            }
            "resize" => {
                l.verb();
                let size = Size { w: l.int(), h: l.int() };
                terminal.as_ref().expect("new comes first").resize(size);
            }
            "input" => {
                l.verb();
                terminal.as_ref().expect("new comes first").input(l.text().as_bytes());
            }
            "at" => {
                l.verb();
                let bytes = at_line(&ui, &app, &mut l);
                terminal.as_ref().expect("new comes first").input(bytes.as_bytes());
            }
            "on" => {
                l.verb();
                let bytes = on_widget(&ui, &app, &mut l);
                terminal.as_ref().expect("new comes first").input(bytes.as_bytes());
            }
            "frame" => {
                ui.turn(&mut app);
                ui.drain();
                for event in std::mem::take(&mut *app.events.borrow_mut()).lines() {
                    app.log.say(event);
                }
                // a drag of the original's has its timer all along, the port's only at an edge
                let next = match ui.next_deadline() {
                    _ if ui.drag().is_some() => "drag".into(),
                    Some(at) => at.as_millis().to_string(),
                    None => "-".into(),
                };
                app.log.say(format!("next {next} animating {}", u8::from(ui.animating())));
                reply.push(std::mem::take(&mut *app.log.0.lock().unwrap()).into_bytes());
                let handle = terminal.as_ref().expect("new comes first");
                reply.push(unparked(handle.take_output()));
                reply.push(dump(ui.screen()).into_bytes());
            }
            _ => run(&mut app, &mut ui, &mut l),
        }
    }
    reply
}

/// The kinds of `add`, and the two that have verbs of their own.
const LABEL: i32 = 2;
/// A `Control` of the input steps: what `add` calls it.
const CONTROL: i32 = 4;
const PROBE: i32 = 3;
// made by verbs of their own, these two only have to differ from what `add` makes
const FIELD: i32 = 5;
const TREE: i32 = 6;

struct Made {
    parent: Option<usize>,
    kind: i32,
    gone: bool,
    tree: Tree,
    /// An overlay or a part of one: only the overlay's own steps are about it.
    overlay: bool,
}

impl Made {
    fn new(parent: Option<usize>, kind: i32) -> Self {
        Self { parent, kind, gone: false, overlay: false, tree: Tree::default() }
    }

    /// A widget of an overlay: only the overlay's own steps are about it.
    fn in_overlay(mut self) -> Self {
        self.overlay = true;
        self
    }

    fn holds(&self) -> bool {
        !matches!(self.kind, LABEL | FIELD | TREE)
    }
}

/// What the generator knows of a tree: the nodes it has, in preorder.
#[derive(Default)]
struct Tree {
    nodes: Vec<Seen>,
    /// Selected folders mark their rows, which the C# gets wrong once the folder is above the
    /// view or inside another selected one: such a tree has one node selected, in view
    /// (parity/DIVERGENCES.md).
    descend: bool,
}

#[derive(Clone, Copy)]
struct Seen {
    key: i32,
    depth: usize,
}

struct Gen {
    rng: Rng,
    made: Vec<Made>,
    size: (i32, i32),
    /// The last key given to a tree's node.
    node_keys: i32,
    ctrl_wheel: bool,
    /// Trees without folders, so that a gesture may come up anywhere. A click opens or closes
    /// the folder under the release, and were that above the cursor, the original's selection,
    /// a row number, would move to another node (parity/DIVERGENCES.md).
    flat: bool,
    /// A gesture comes up where it went down, and no more than one node is ever selected: a
    /// folder closed over all of a selection is itself selected in the port
    /// (parity/DIVERGENCES.md). Flat trees are where several are.
    homing: bool,
    /// The input script sends the mouse and no key.
    keyless: bool,
    /// Overlays fold in and out in this script.
    animate: bool,
    /// Timers and jobs made, so that no key is used twice.
    keys: i32,
    jobs: Vec<i32>,
}

impl Gen {
    fn pick(&mut self, want: impl Fn(&Made) -> bool) -> Option<usize> {
        let fit: Vec<usize> = (0..self.made.len())
            .filter(|&i| !self.made[i].gone && !self.made[i].overlay && want(&self.made[i]))
            .collect();
        (!fit.is_empty()).then(|| *self.rng.pick(&fit))
    }

    /// Whether `at` is in the tree. Nothing is added to, removed from, detached from or
    /// attached under a subtree off it: there the C# differs (parity/DIVERGENCES.md).
    fn shown(&self, at: usize) -> bool {
        !self.made[at].gone && self.under(at, 0)
    }

    fn under(&self, mut at: usize, top: usize) -> bool {
        loop {
            if at == top {
                return true;
            }
            let Some(up) = self.made[at].parent else { return false };
            at = up;
        }
    }

    fn text(&mut self) -> String {
        const CHARS: &[char] = &['a', 'b', 'c', ' ', ' ', 'é', '…', '你', '好', '-'];
        let most = *self.rng.pick(&[1, 4, 8, 20]);
        (0..self.rng.below(most)).map(|_| *self.rng.pick(CHARS)).collect()
    }

    fn size(&mut self) -> String {
        let width = if self.rng.one_in(3) { self.rng.below(14) } else { -1 };
        let height = if self.rng.one_in(3) { self.rng.below(4) } else { -1 };
        let grow = self.rng.pick(&[0, 0, 1, 1, 2]);
        let gap = if self.rng.one_in(5) { self.rng.below(3) } else { 0 };
        format!("{width} {height} {grow} {gap}")
    }

    /// A widget of the tree that `want` takes.
    fn pick_shown(&mut self, want: impl Fn(&Made) -> bool) -> Option<usize> {
        let fit: Vec<usize> =
            (0..self.made.len()).filter(|&i| self.shown(i) && want(&self.made[i])).collect();
        (!fit.is_empty()).then(|| *self.rng.pick(&fit))
    }

    /// The fields of one node of a tree at `depth`.
    fn node(&mut self, depth: usize, nodes: &mut Vec<Seen>) -> String {
        self.node_keys += 1;
        let key = self.node_keys;
        nodes.push(Seen { key, depth });
        let open = u8::from(!self.rng.one_in(4));
        let roles = ROLES.len() as i32;
        let role = if self.rng.one_in(5) { self.rng.below(roles) } else { -1 };
        let glyph = if self.rng.one_in(6) { *self.rng.pick(&["*", "M", "好"]) } else { "" };
        let glyph_role = if self.rng.one_in(6) { self.rng.below(roles) } else { -1 };
        let label = self.text();
        let detail = if self.rng.one_in(5) { self.text() } else { String::new() };
        format!(
            "{depth} {key} {open} {role} {} {glyph_role} {} {}",
            Script::quote(glyph),
            Script::quote(&label),
            Script::quote(&detail)
        )
    }

    /// `count` nodes in preorder, none above depth `top`.
    fn nodes(&mut self, top: usize, count: i32, nodes: &mut Vec<Seen>) -> String {
        let mut line = String::new();
        let mut depth = top;
        for i in 0..count {
            if i > 0 && !self.flat {
                depth = match self.rng.below(5) {
                    0 | 1 => depth + 1,
                    2 | 3 => depth,
                    _ => top + self.rng.below((depth - top) as i32 + 1) as usize,
                };
            }
            line.push(' ');
            line.push_str(&self.node(depth, nodes));
        }
        line
    }

    fn value(&mut self) -> String {
        const CHARS: &[char] = &['a', 'b', 'c', ' ', ' ', 'é', '…', '你', '好', '-', '\n'];
        let most = *self.rng.pick(&[1, 4, 12, 40]);
        (0..self.rng.below(most)).map(|_| *self.rng.pick(CHARS)).collect()
    }

    /// A new field or tree.
    fn add_typed(&mut self, kind: i32) -> String {
        let parent = self.pick_shown(Made::holds).expect("the root stays");
        let width = if self.rng.one_in(3) { self.rng.below(20) } else { -1 };
        let height = if self.rng.one_in(3) { self.rng.below(7) } else { -1 };
        let grow = *self.rng.pick(&[0, 1, 1, 2]);
        let id = self.made.len();
        let mut made = Made::new(Some(parent), kind);
        let line = if kind == FIELD {
            let multiline = u8::from(self.rng.one_in(2));
            let mask = if self.rng.one_in(6) { "•" } else { "" };
            let hint = if self.rng.one_in(2) { self.text() } else { String::new() };
            format!(
                "field {id} {parent} {width} {height} {grow} {multiline} {} {}",
                Script::quote(mask),
                Script::quote(&hint)
            )
        } else {
            // a flat tree has no folder to close over a selection, not even a shown root
            let root_shown = u8::from(!self.rng.one_in(3) && !self.flat);
            // nor do the input scripts, whose wheel and clicks go where they please
            made.tree.descend = self.rng.one_in(2) && !(self.flat || self.homing);
            let bar = u8::from(!self.rng.one_in(4));
            let unfocused = u8::from(self.rng.one_in(2));
            let scroll_off = if self.rng.one_in(4) { self.rng.below(4) } else { 0 };
            let empty = if self.rng.one_in(2) { "nothing" } else { "" };
            let most = *self.rng.pick(&[1, 4, 12, 30]);
            let below = self.rng.below(most);
            let mut nodes = Vec::new();
            let root = self.node(0, &mut nodes);
            let rest = self.nodes(1, below, &mut nodes);
            made.tree.nodes = nodes;
            format!(
                "tree {id} {parent} {width} {height} {grow} {root_shown} {} {bar} {unfocused} \
                 {scroll_off} {} {} {root}{rest}",
                u8::from(made.tree.descend),
                Script::quote(empty),
                below + 1
            )
        };
        self.made.push(made);
        line
    }

    fn drive_field(&mut self) -> Option<String> {
        let at = self.pick(|m| m.kind == FIELD)?;
        Some(if self.rng.one_in(3) {
            format!("range {at} {} {}", self.rng.below(30), self.rng.below(20))
        } else {
            format!("value {at} {}", Script::quote(&self.value()))
        })
    }

    /// A node of the tree `at`, the near ones more often.
    fn node_of(&mut self, at: usize) -> i32 {
        let count = self.made[at].tree.nodes.len() as i32;
        let near = if self.rng.one_in(2) { count.min(5) } else { count };
        let i = self.rng.below(near) as usize;
        self.made[at].tree.nodes[i].key
    }

    fn drive_tree(&mut self) -> Option<String> {
        let at = self.pick(|m| m.kind == TREE)?;
        let descend = self.made[at].tree.descend;
        Some(match self.rng.below(if descend { 6 } else { 11 }) {
            // rows change only under the first row, the one selected
            0 => {
                format!("top {at}\nopen {at} {} {}\ntop {at}", self.node_of(at), self.rng.below(2))
            }
            1 => {
                let key = self.node_of(at);
                let nodes = &self.made[at].tree.nodes;
                let i = nodes.iter().position(|n| n.key == key).expect("a node of the tree");
                let depth = nodes[i].depth;
                let under = nodes[i + 1..].iter().take_while(|n| n.depth > depth).count();
                let count = self.rng.below(7);
                let mut new = Vec::new();
                // their depths are counted from the node
                let line = self.nodes(1, count, &mut new);
                for seen in &mut new {
                    seen.depth += depth;
                }
                self.made[at].tree.nodes.splice(i + 1..i + 1 + under, new);
                format!("top {at}\nkids {at} {key} {count}{line}\ntop {at}")
            }
            2 => format!("label {at} {} {}", self.node_of(at), Script::quote(&self.text())),
            3 => format!("top {at}"),
            4 => format!("clear {at}"),
            5 => format!("goto {at} {}", self.node_of(at)),
            6 => {
                let count = self.rng.below(if self.homing { 2 } else { 4 });
                let keys: String = (0..count).map(|_| format!(" {}", self.node_of(at))).collect();
                format!("pick {at} {count}{keys}")
            }
            7 => {
                let on = self.rng.below(2) * i32::from(!self.homing);
                format!("mark {at} {} {on}", self.node_of(at))
            }
            8 | 9 => format!("scroll {at} {}", self.rng.range(-8, 8)),
            // a move that leaves the selection where it is, so that the two part
            _ => {
                let verb = if self.homing { "scroll" } else { "move" };
                format!("{verb} {at} {}", self.rng.range(-8, 8))
            }
        })
    }

    fn add(&mut self) -> String {
        if self.rng.one_in(4) {
            let kind = if self.rng.one_in(2) { FIELD } else { TREE };
            return self.add_typed(kind);
        }
        let parent = self.pick_shown(Made::holds).expect("the root stays");
        let kind = self.rng.pick(&[0, 1, 2, 2, 2, 3]);
        let kind = *kind;
        let size = self.size();
        let pad = if self.rng.one_in(6) { self.rng.below(3) } else { 0 };
        let fg = self.rng.below(ROLES.len() as i32);
        let bg = if self.rng.one_in(3) { self.rng.below(ROLES.len() as i32) } else { -1 };
        let inset = self.rng.pick(&[0, 1, 1, 2]);
        let inset = *inset;
        let text = self.text();
        let id = self.made.len();
        self.made.push(Made::new(Some(parent), kind));
        format!("add {id} {parent} {kind} {size} {pad} {fg} {bg} {inset} {}", Script::quote(&text))
    }

    /// A line for the app to run when something of its own comes due: none that would change
    /// which widgets there are, as the script cannot know when.
    fn later(&mut self) -> String {
        match self.rng.below(6) {
            0 => {
                let at = self.pick(|_| true).expect("the root stays");
                format!("collapse {at} {}", u8::from(self.rng.one_in(2)))
            }
            1 => format!("cancel {}", self.rng.below(self.keys.max(1))),
            2 => format!("post {}", Script::quote("cancel 0")),
            _ => match self.pick(|m| m.kind == LABEL) {
                Some(at) => format!("text {at} {}", Script::quote(&self.text())),
                None => "cancel 0".into(),
            },
        }
    }

    fn key(&mut self) -> i32 {
        self.keys += 1;
        self.keys - 1
    }

    fn interval(&mut self) -> i32 {
        *self.rng.pick(&[1, 16, 50, 100, 120, 500])
    }

    fn timed(&mut self) -> Option<String> {
        Some(match self.rng.below(13) {
            0 => format!("post {}", Script::quote(&self.later())),
            1 | 2 => {
                let verb = if self.rng.one_in(2) { "every" } else { "after" };
                let (key, interval) = (self.key(), self.interval());
                format!("{verb} {key} {interval} {}", Script::quote(&self.later()))
            }
            3 => format!("cancel {}", self.rng.below(self.keys.max(1))),
            4 => {
                let at = self.pick_shown(|m| m.kind == PROBE)?;
                format!("own {at} {} {}", self.key(), self.interval())
            }
            5 => {
                let at = self.pick(|m| m.kind == LABEL)?;
                let (from, to) = (self.rng.range(-9, 9), self.rng.range(-9, 90));
                let duration = *self.rng.pick(&[0, 16, 100, 500]);
                let easing = self.rng.below(7);
                // one of no length that repeats gives the C# no number (parity/DIVERGENCES.md)
                let repeat = if duration == 0 { 0 } else { self.rng.below(3) };
                let delay = *self.rng.pick(&[0, 0, 0, 60]);
                format!(
                    "animate {} {at} {from} {to} {duration} {easing} {repeat} {delay}",
                    self.key()
                )
            }
            6 => {
                // to one that is gone too
                let probes: Vec<usize> =
                    (0..self.made.len()).filter(|&i| self.made[i].kind == PROBE).collect();
                if probes.is_empty() {
                    return None;
                }
                let at = *self.rng.pick(&probes);
                format!("to {at} {}", Script::quote(&self.text()))
            }
            7 => {
                let key = self.key();
                self.jobs.push(key);
                format!("job {key}")
            }
            8 => {
                let key = self.jobs.pop()?;
                if self.rng.one_in(3) {
                    format!("fail {key} {}", Script::quote(&self.text()))
                } else {
                    format!("finish {key} {}", Script::quote(&self.later()))
                }
            }
            // each starts a program, so they are few
            9 if self.rng.one_in(8) => {
                format!(
                    "external {} {}",
                    u8::from(self.rng.one_in(2)),
                    self.rng.pick(&[0, 1, 2, -9])
                )
            }
            10 if self.rng.one_in(2) => Self::reattach(),
            11 | 12 => {
                let at = self.pick(|m| m.kind == PROBE)?;
                format!("break {at} {}", u8::from(self.rng.one_in(2)))
            }
            _ => "frame".into(),
        })
    }

    fn step(&mut self) -> Option<String> {
        if self.rng.one_in(3) {
            return self.timed();
        }
        self.untimed_step()
    }

    /// A change to the tree or the screen.
    fn untimed_step(&mut self) -> Option<String> {
        Some(match self.rng.below(32) {
            24..=28 => return self.drive_tree(),
            29..=31 => return self.drive_field(),
            0..=4 => self.add(),
            5 => {
                let at = self.pick_shown(|m| m.parent.is_some())?;
                for i in 0..self.made.len() {
                    if self.under(i, at) {
                        self.made[i].gone = true;
                    }
                }
                format!("remove {at}")
            }
            6 => {
                let at = self.pick_shown(|m| m.parent.is_some())?;
                self.made[at].parent = None;
                format!("detach {at}")
            }
            7 | 8 => {
                let at = self.pick(|_| true).filter(|&at| at != 0)?;
                let to = self.pick_shown(Made::holds)?;
                // on screen, or all of what was taken off
                if self.under(to, at) || !self.shown(at) && self.made[at].parent.is_some() {
                    return None;
                }
                self.made[at].parent = Some(to);
                format!("attach {to} {at}")
            }
            9..=13 => {
                let at = self.pick(|m| m.kind == LABEL)?;
                format!("text {at} {}", Script::quote(&self.text()))
            }
            14 => {
                let at = self.pick(|_| true)?;
                format!("style {at} {}", self.size())
            }
            15 => {
                let at = self.pick(|_| true)?;
                format!("collapse {at} {}", u8::from(self.rng.one_in(2)))
            }
            16 | 17 => {
                let at = self.pick(|_| true)?;
                format!("enable {at} {}", u8::from(self.rng.one_in(2)))
            }
            18 => {
                let size = (self.rng.range(1, 40), self.rng.range(1, 12));
                // back to the size before, and the size it has, are resizes too
                let before = self.size;
                match self.rng.below(4) {
                    0 => format!("resize {} {}\nresize {} {}", size.0, size.1, before.0, before.1),
                    1 => format!("resize {} {}", before.0, before.1),
                    _ => {
                        self.size = size;
                        format!("resize {} {}\nframe", size.0, size.1)
                    }
                }
            }
            19 => format!("tick {}", self.rng.pick(&[1, 60, 119, 120, 500])),
            _ => "frame".into(),
        })
    }
}

fn generator(seed: u64) -> Gen {
    let rng = Rng::new(seed);
    Gen {
        rng,
        made: Vec::new(),
        size: (0, 0),
        node_keys: 0,
        ctrl_wheel: false,
        flat: false,
        keyless: false,
        homing: false,
        keys: 0,
        jobs: Vec::new(),
        animate: false,
    }
}

#[test]
fn a_whole_app_shows_and_writes_what_the_csharp_one_does() {
    let mut oracle = Oracle::start();
    let mut g = generator(0x0c1b);
    for _ in 0..2500 {
        g.made = vec![Made::new(None, 1)];
        (g.keys, g.jobs) = (0, Vec::new());
        g.size = (g.rng.range(1, 40), g.rng.range(1, 12));
        let mut script = Script::new("screen");
        script.push(format!("new {} {}", g.size.0, g.size.1));
        for _ in 0..g.rng.range(1, 8) {
            let line = g.add();
            script.push(line);
        }
        script.push("frame");
        for _ in 0..30 {
            if let Some(lines) = g.step() {
                for line in lines.split('\n') {
                    script.push(line);
                }
            }
        }
        script.push("frame");
        // the middle one of each frame's three parts is its bytes
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        assert_replies(&script, &want, &port(&script));
    }
}

/// The script's words for input, on top of [`Gen`]'s.
impl Gen {
    fn control(&mut self) -> String {
        let parent = self.pick_shown(Made::holds).expect("the root stays");
        let id = self.made.len();
        self.made.push(Made::new(Some(parent), CONTROL));
        let size = self.size();
        let mut lines = format!("add {id} {parent} 4 {size} 0 0 -1 0 \"\"");
        _ = write!(lines, "\nflags {id} {}", self.rng.below(1024));
        if self.rng.one_in(3) {
            _ = write!(lines, "\nresizable {id} {}", self.rng.below(4));
        }
        lines
    }

    fn cell(&mut self) -> (i32, i32) {
        // now and then off the screen: terminals report a held button beyond their window
        let beyond = i32::from(self.rng.one_in(8)) * 5;
        (self.rng.below(self.size.0 + beyond) + 1, self.rng.below(self.size.1 + beyond) + 1)
    }

    fn near(&mut self, (x, y): (i32, i32)) -> (i32, i32) {
        ((x + self.rng.range(-3, 4)).max(1), (y + self.rng.range(-2, 3)).max(1))
    }

    fn report((x, y): (i32, i32), button: i32, up: bool) -> String {
        let end = if up { 'm' } else { 'M' };
        format!("\x1b[<{button};{x};{y}{end}")
    }

    fn said(bytes: &str) -> String {
        format!("input {}", Script::quote(bytes))
    }

    /// A button going down, moving and coming up, with frames here and there.
    fn gesture(&mut self) -> String {
        let button = *self.rng.pick(&[0, 0, 0, 0, 2, 2, 2, 1, 128]);
        // flat trees are where a run of rows is selected from an anchor
        let mut held = if self.rng.one_in(if self.flat { 2 } else { 6 }) {
            *self.rng.pick(if self.flat { &[4, 4, 8, 16][..] } else { &[4, 8, 16] })
        } else {
            0
        };
        // Shift and Ctrl select several
        if self.homing && held != 8 {
            held = 0;
        }
        let mut at = self.cell();
        let down = at;
        let mut lines = vec![Self::said(&Self::report(at, button + held, false))];
        for _ in 0..self.rng.below(4) {
            at = if self.rng.one_in(3) { self.cell() } else { self.near(at) };
            let mods = if self.rng.one_in(6) { 16 } else { held };
            lines.push(Self::said(&Self::report(at, button + 32 + mods, false)));
            if self.rng.one_in(3) {
                lines.push("frame".into());
            }
            // held still for some beats of the scrolling under a drag
            if self.rng.one_in(3) {
                for _ in 0..self.rng.range(1, 4) {
                    let ms = self.rng.pick(&[30, 69, 70, 71, 120, 200]);
                    lines.push(format!("tick {ms}\nframe"));
                }
            }
            if self.rng.one_in(12) && !self.keyless {
                lines.push(Self::said(self.rng.pick(&["\x1b[27u", "\t", "a"])));
            }
        }
        match self.rng.below(10) {
            // the release is lost
            0 => lines.push(Self::said(&Self::report(at, 35, false))),
            1 => {}
            _ => {
                let mods = if self.rng.one_in(6) { 16 } else { held };
                if self.homing {
                    at = down;
                }
                lines.push(Self::said(&Self::report(at, button + mods, true)));
                // a second click in the same place
                if self.rng.one_in(4) {
                    lines.push(format!("tick {}", self.rng.pick(&[0, 100, 200, 449, 450, 600])));
                    lines.push(Self::said(&Self::report(at, button, false)));
                    lines.push(Self::said(&Self::report(at, button, true)));
                }
            }
        }
        lines.push("frame".into());
        lines.join("\n")
    }

    fn typed(&mut self) -> String {
        const KEYS: &[&str] = &[
            "a",
            "b",
            "q",
            "A",
            "é",
            "\r",
            "\t",
            "\t",
            "\x1b[Z",
            "\x1b[27u",
            "\x1b[A",
            "\x1b[1;5C",
            "\x01",
            "\x7f",
            " ",
            "\x1b[97u\x1b[97;1:3u",
            "\x1b[9u\x1b[9;1:3u",
            "\x1b[200~yes\x1b[201~",
            "\x1b[200~no\ta\x1b[201~",
        ];
        let mut bytes = String::new();
        // one that opens or closes an overlay is drawn before the next (see `overlay_keys`)
        let most = if self.animate { 1 } else { 3 };
        for _ in 0..self.rng.range(1, most + 1) {
            bytes.push_str(self.rng.pick(KEYS));
        }
        Self::said(&bytes)
    }

    /// Keys as a terminal that reports releases sends them: going down, repeating, coming
    /// up, many at once, and now and then the focus leaving with them held.
    fn held_keys(&mut self) -> String {
        const CODES: &[&str] = &[
            "97", "97", "98", "233", "49", "113", "32", "13", "9", "57441", "57442", "57443",
            "1089::99", "65",
        ];
        // the focus leaves only ahead of a batch's keys: the original lets go of those that
        // came before it in the same batch too late (parity/DIVERGENCES.md)
        let left = if self.rng.one_in(6) {
            format!("frame\n{}\n", Self::said("\x1b[O"))
        } else {
            String::new()
        };
        let mut bytes = String::new();
        let most = if self.animate { 1 } else { 5 };
        for _ in 0..self.rng.range(1, most + 1) {
            let mods = *self.rng.pick(&[1, 1, 1, 2, 3, 5]);
            let kind = *self.rng.pick(&[1, 1, 1, 2, 3, 3, 3]);
            match self.rng.below(16) {
                0 => _ = write!(bytes, "\x1b[1;{mods}:{kind}A"),
                1 => bytes.push_str(self.rng.pick(&["a", "\x1b[I"])),
                // more than there is room for at first
                2 => {
                    for code in 100..100 + self.rng.range(8, 30) {
                        _ = write!(bytes, "\x1b[{code};1:{kind}u");
                    }
                }
                _ => {
                    let code = self.rng.pick(CODES);
                    _ = write!(bytes, "\x1b[{code};{mods}:{kind}u");
                }
            }
        }
        let frame = if self.rng.one_in(4) { "" } else { "\nframe" };
        format!("{left}{}{frame}\nheld", Self::said(&bytes))
    }

    /// The terminal behind the app is swapped, and answers as one that reports releases:
    /// the original goes on trusting the old one until it does (parity/DIVERGENCES.md).
    fn reattach() -> String {
        format!("reattach\n{}\nframe", Self::said("\x1b[?31u"))
    }

    /// Releases asked for, and most of the time the terminal saying it will.
    fn releases(&mut self) -> String {
        if self.rng.one_in(6) {
            return format!("releases 0\nkitty {}", u8::from(self.rng.one_in(2)));
        }
        let flags = *self.rng.pick(&[31, 31, 31, 31, 1]);
        let reply = if self.rng.one_in(8) { "a".into() } else { format!("\x1b[?{flags}u") };
        format!("releases 1\n{}\nframe", Self::said(&reply))
    }

    fn input_step(&mut self) -> Option<String> {
        Some(match self.rng.below(34) {
            7..=10 | 24..=30 if self.keyless => {
                let at = self.cell();
                Self::said(&Self::report(at, 35, false)) + "\nframe"
            }
            24..=29 => self.held_keys(),
            30 => self.releases(),
            31 => format!("kitty {}", u8::from(self.rng.one_in(2))),
            32 if self.rng.one_in(2) => Self::reattach() + "\nheld",
            // each starts a program
            33 if self.rng.one_in(8) => {
                format!("external {} 0\nheld", u8::from(self.rng.one_in(2)))
            }
            0..=6 => self.gesture(),
            7..=10 => self.typed() + "\nframe",
            11 => {
                let at = self.cell();
                // a script turns either with Ctrl or without: the original times a Ctrl
                // flick's trailing turns with the real clock, which no `tick` moves
                let ctrl = self.ctrl_wheel;
                let turns: &[i32] = if ctrl { &[80, 81, 66] } else { &[64, 65, 66] };
                let turn = *self.rng.pick(turns);
                Self::said(&Self::report(at, turn, false))
            }
            12 => {
                let at = self.cell();
                Self::said(&Self::report(at, 35, false)) + "\nframe"
            }
            13 => format!("focus {}", self.pick_shown(|_| true)?),
            14 => "blur".into(),
            15 => format!("tabs {}", u8::from(self.rng.one_in(2))),
            16 => self.control(),
            17 => {
                let at = self.pick_shown(|_| true)?;
                format!("resizable {at} {}", self.rng.below(4))
            }
            // timers and jobs are for the scripts of whole screens
            _ => self.untimed_step()?,
        })
    }
}

/// The script and the replies without the `attach` steps the oracle says it left out.
fn without_refused(script: &Script, mut reply: Reply) -> (Script, Reply) {
    let mut refused = Vec::new();
    for part in reply.iter_mut().step_by(3) {
        let mut kept = Vec::new();
        for line in part.split_inclusive(|&b| b == b'\n') {
            match line.strip_prefix(b"not attached ") {
                Some(n) => refused.push(
                    std::str::from_utf8(n.trim_ascii())
                        .ok()
                        .and_then(|n| n.parse::<usize>().ok())
                        .expect("a count"),
                ),
                None => kept.extend_from_slice(line),
            }
        }
        *part = kept;
    }
    let mut attaches = 0..;
    let mut run = Script::new("screen");
    for line in script.lines() {
        if !line.starts_with("attach ") || !refused.contains(&attaches.next().expect("endless")) {
            run.push(line.clone());
        }
    }
    (run, reply)
}

#[test]
fn keys_mouse_and_paste_reach_the_widgets_the_csharp_one_gives_them_to() {
    let mut oracle = Oracle::start();
    let mut g = generator(0x0a2);
    for _ in 0..2500 {
        g.made = vec![Made::new(None, 1)];
        (g.keys, g.jobs) = (0, Vec::new());
        g.size = (g.rng.range(4, 40), g.rng.range(2, 12));
        g.ctrl_wheel = g.rng.one_in(2);
        g.keyless = g.rng.one_in(3);
        // no folders: a mouse here goes anywhere, and would close one over the selection
        // (parity/DIVERGENCES.md, "Tree view")
        g.flat = true;
        let mut script = Script::new("screen");
        let push = |script: &mut Script, lines: String| {
            for line in lines.split('\n') {
                script.push(line);
            }
        };
        script.push(format!("new {} {}", g.size.0, g.size.1));
        // the port paints a tree again for a key it used, so with keys a row lit under the
        // pointer can differ on purpose (parity/DIVERGENCES.md, "Tree view")
        if !g.keyless {
            script.push("unlit");
        }
        for _ in 0..g.rng.range(1, 7) {
            let lines = g.control();
            push(&mut script, lines);
        }
        script.push("frame");
        if g.rng.one_in(2) && !g.keyless {
            let lines = g.releases();
            push(&mut script, lines);
        }
        for _ in 0..30 {
            if let Some(lines) = g.input_step() {
                push(&mut script, lines);
            }
        }
        script.push("frame");
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        let (script, want) = without_refused(&script, want);
        assert_replies(&script, &want, &port(&script));
    }
}

/// Words for the fields and trees to take.
impl Gen {
    fn editing(&mut self) -> String {
        const KEYS: &[&str] = &[
            "a",
            "b",
            "x y",
            " ",
            "中",
            "é",
            "\r",
            "\r",
            "\t",
            "\x1b[Z",
            "\x1b[27u",
            "\x1b[13;2u",
            "\x1b[A",
            "\x1b[B",
            "\x1b[C",
            "\x1b[D",
            "\x1b[H",
            "\x1b[F",
            "\x1b[5~",
            "\x1b[6~",
            "\x1b[1;2D",
            "\x1b[1;2C",
            "\x1b[1;2A",
            "\x1b[1;2B",
            "\x1b[1;5D",
            "\x1b[1;6C",
            "\x7f",
            "\x1b[3~",
            "\x01",
            "\x16",
            "\x18",
            "\x1a",
            "\x19",
            "\x17",
            "\x15",
            "\x1b[200~two\nlines\x1b[201~",
        ];
        let mut bytes = String::new();
        for _ in 0..self.rng.range(1, 5) {
            bytes.push_str(self.rng.pick(KEYS));
        }
        Self::said(&bytes)
    }

    fn editing_step(&mut self) -> Option<String> {
        Some(match self.rng.below(20) {
            0..=5 => self.gesture(),
            6..=10 => self.editing() + "\nframe",
            11 => {
                let at = self.cell();
                let turn = *self.rng.pick(&[64, 65, 65]);
                Self::said(&Self::report(at, turn, false))
            }
            12 => {
                let at = self.cell();
                Self::said(&Self::report(at, 35, false)) + "\nframe"
            }
            13 => format!("focus {}", self.pick_shown(|m| m.kind == FIELD || m.kind == TREE)?),
            14 => format!("clipboard {}", Script::quote(&self.value())),
            15 | 16 => self.drive_tree()?,
            17 => self.drive_field()?,
            _ => self.untimed_step()?,
        })
    }
}

/// The script's words for overlays, on top of the input ones.
impl Gen {
    fn words(&mut self, of: &[&str], most: i32) -> String {
        let count = self.rng.range(1, most + 1);
        (0..count).map(|_| *self.rng.pick(of)).collect::<Vec<_>>().join("|")
    }

    fn items(&mut self) -> String {
        const ITEMS: &[&str] = &[
            "a",
            "bb",
            "open file",
            "-",
            "!off",
            "more>",
            "copy;yy",
            "paste;pp · ^v",
            "quit*q",
            "kill*k",
            "你好",
        ];
        let rows = if self.rng.one_in(10) { 20 } else { 6 };
        self.words(ITEMS, rows)
    }

    /// A box's title, with no wide character: whether it fits is counted differently there
    /// (DIVERGENCES, "A wide title on a box").
    fn title(&mut self) -> String {
        self.text().chars().filter(|&c| c != '你' && c != '好').collect()
    }

    fn modal(&mut self) -> String {
        let id = self.made.len();
        self.made.push(Made::new(None, LABEL).in_overlay());
        let backdrop = self.rng.pick(&[0, 0, 1, 2, 2]);
        let body = *self.rng.pick(&[0, 0, 1, 3, 9]);
        let flag = |g: &mut Self, one: i32| u8::from(g.rng.one_in(one));
        let (outside, pass, max) = (flag(self, 3), flag(self, 6), flag(self, 12));
        let (ox, oy) = if self.rng.one_in(3) {
            (self.rng.range(-30, 30), self.rng.range(-10, 10))
        } else {
            (0, 0)
        };
        let forced = |g: &mut Self, most: i32| if g.rng.one_in(8) { g.rng.below(most) } else { -1 };
        let (fw, fh) = (forced(self, 50), forced(self, 16));
        let fit = if self.rng.one_in(5) {
            format!("{} {}", self.rng.below(40), self.rng.below(10))
        } else {
            "-1 -1".into()
        };
        let title = self.title();
        let lines: Vec<String> = (0..*self.rng.pick(&[0, 0, 1, 3])).map(|_| self.text()).collect();
        let chips = if self.rng.one_in(2) {
            self.words(&["ok", "cancel", "yes, all of them", "é"], 4)
        } else {
            String::new()
        };
        let mut script = format!(
            "modal {id} {backdrop} {body} {outside} {pass} {max} {ox} {oy} {fw} {fh} {fit} {} {} {}",
            Script::quote(&title),
            Script::quote(&lines.join("\n")),
            Script::quote(&chips)
        );
        if (body > 0 || fit != "-1 -1") && self.rng.one_in(2) {
            let child = self.made.len();
            self.made.push(Made::new(Some(id), CONTROL).in_overlay());
            if self.rng.one_in(3) {
                let rows = Script::quote(&self.items()).to_string();
                _ = write!(script, "\nadd {child} {id} 5 -1 -1 1 0 0 0 -1 0 {rows}");
            } else {
                _ = write!(script, "\nadd {child} {id} 4 -1 -1 0 0 0 0 -1 0 \"\"");
                _ = write!(script, "\nflags {child} {}", self.rng.below(1024));
            }
            if self.rng.one_in(2) {
                _ = write!(script, "\nfocus {child}");
            }
        }
        if self.rng.one_in(4) {
            _ = write!(script, "\nresizable {id} {}", self.rng.below(4));
        }
        script
    }

    fn overlay_keys(&mut self) -> String {
        const KEYS: &[&str] = &[
            "\x1b[A", "\x1b[B", "\x1b[B", "\x1b[C", "\x1b[D", "\r", "\x1b[27u", "1", "2", "q", "k",
            "z",
        ];
        let mut bytes = String::new();
        let most = if self.animate { 1 } else { 3 };
        for _ in 0..self.rng.range(1, most + 1) {
            bytes.push_str(self.rng.pick(KEYS));
        }
        Self::said(&bytes)
    }

    fn overlay_step(&mut self) -> Option<String> {
        let opened: Vec<usize> = (0..self.made.len())
            .filter(|&i| self.made[i].overlay && self.made[i].parent.is_none())
            .collect();
        Some(match self.rng.below(26) {
            24 => {
                let id = self.made.len();
                self.made.push(Made::new(Some(0), LABEL));
                let rows = Script::quote(&self.items()).to_string();
                format!("add {id} 0 5 -1 -1 1 0 0 0 -1 0 {rows}\nframe")
            }
            25 => {
                let at = self.cell();
                let press = Self::said(&Self::report(at, 0, false));
                format!("{press}\n{}\nframe", Self::said(&Self::report(at, 0, true)))
            }
            0 => self.modal() + "\nframe",
            1 => {
                let at = self.cell();
                let title = if self.rng.one_in(3) { self.title() } else { String::new() };
                let most = if self.rng.one_in(3) { self.rng.below(5) } else { -1 };
                let (centered, selectable) = (self.rng.one_in(6), !self.rng.one_in(6));
                format!(
                    "menu {} {} {} {most} {} {} {}\nframe",
                    at.0 - 1,
                    at.1 - 1,
                    Script::quote(&title),
                    u8::from(centered),
                    u8::from(selectable),
                    Script::quote(&self.items())
                )
            }
            2 => {
                let at = self.pick_shown(|_| true)?;
                format!("menuof {at} {}", Script::quote(&self.items()))
            }
            3 => {
                let at = self.pick_shown(|_| true)?;
                let text = self.text();
                format!("tooltip {at} {}", Script::quote(&text))
            }
            4 if !opened.is_empty() => {
                let at = *self.rng.pick(&opened);
                format!("{} {at}", self.rng.pick(&["close", "hide", "show", "show", "front"]))
            }
            5 => format!("tick {}", self.rng.pick(&[30, 90, 140, 180, 699, 700, 701])),
            6..=9 => self.overlay_keys() + "\nframe",
            10 | 11 => {
                // a right click, or the pointer coming to rest
                let at = self.cell();
                if self.rng.one_in(2) {
                    let press = Self::said(&Self::report(at, 2, false));
                    format!("{press}\n{}\nframe", Self::said(&Self::report(at, 2, true)))
                } else {
                    let motion = Self::said(&Self::report(at, 35, false));
                    format!("{motion}\nframe\ntick {}\nframe", self.rng.pick(&[699, 700, 900]))
                }
            }
            _ => self.input_step()?,
        })
    }
}

#[test]
fn fields_and_trees_take_keys_and_mouse_as_the_csharp_ones_do() {
    let mut oracle = Oracle::start();
    let mut g = generator(0x0c2);
    for _ in 0..2500 {
        g.made = vec![Made::new(None, 1)];
        g.size = (g.rng.range(4, 40), g.rng.range(2, 12));
        // something to drag onto the trees, which then have no folders
        g.flat = g.rng.one_in(3);
        g.homing = !g.flat;
        let mut script = Script::new("screen");
        let push = |script: &mut Script, lines: String| {
            for line in lines.split('\n') {
                script.push(line);
            }
        };
        script.push(format!("new {} {}", g.size.0, g.size.1));
        // the port paints a tree again for any key it used, the original only when it changed:
        // a band left behind by the pointer goes sooner (the mouse test's scripts without keys
        // light the rows)
        script.push("unlit");
        for _ in 0..g.rng.range(1, 4) {
            let kind = if g.rng.one_in(2) { FIELD } else { TREE };
            let lines = g.add_typed(kind);
            push(&mut script, lines);
        }
        if g.flat {
            let lines = g.control();
            push(&mut script, lines);
            // a source of drags that keeps the pointer
            script.push(format!("flags {} {}", g.made.len() - 1, 64 + 4 + 2));
        }
        script.push("frame");
        for _ in 0..24 {
            if let Some(lines) = g.editing_step() {
                push(&mut script, lines);
            }
        }
        script.push("frame");
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        let (script, want) = without_refused(&script, want);
        assert_replies(&script, &want, &port(&script));
    }
}

#[test]
fn modals_menus_and_tooltips_look_and_answer_as_the_csharp_ones_do() {
    let mut oracle = Oracle::start();
    let mut g = generator(0x0a3);
    for _ in 0..1500 {
        g.made = vec![Made::new(None, 1)];
        (g.keys, g.jobs) = (0, Vec::new());
        g.size = (g.rng.range(10, 60), g.rng.range(4, 18));
        g.ctrl_wheel = g.rng.one_in(2);
        let mut script = Script::new("screen");
        let push = |script: &mut Script, lines: String| {
            for line in lines.split('\n') {
                script.push(line);
            }
        };
        script.push(format!("new {} {}", g.size.0, g.size.1));
        // closed before its first frame, an overlay of the C#'s still folds shut: from a
        // box of one cell in the top left corner (DIVERGENCES, "Closed before it was drawn")
        g.animate = false;
        if g.rng.one_in(3) {
            let flag = |g: &mut Gen| u8::from(g.rng.one_in(2));
            let (animate, shadows, at_top) =
                (flag(&mut g), flag(&mut g), u8::from(g.rng.one_in(5)));
            script.push(format!("overlays {animate} {shadows} {at_top}"));
            if shadows == 1 {
                let (soft, tinted) = (flag(&mut g), flag(&mut g));
                script.push(format!("shading {soft} {tinted}"));
            }
            g.animate = animate == 1;
        }
        for _ in 0..g.rng.range(1, 5) {
            let lines = g.control();
            push(&mut script, lines);
        }
        script.push("frame");
        // the script's clock, and when each widget was last opened by it
        let (mut now, mut opened) = (0, Vec::new());
        for _ in 0..24 {
            if let Some(lines) = g.overlay_step() {
                opened.resize(g.made.len(), now);
                for line in lines.split('\n') {
                    if let Some(ms) = line.strip_prefix("tick ") {
                        now += ms.parse::<u64>().expect("milliseconds");
                    }
                    if let Some(at) = line.strip_prefix("show ") {
                        let at: usize = at.parse().expect("a widget");
                        // shown again before its first entrance would have ended, one of the
                        // C#'s comes back part open (DIVERGENCES, "Hidden while opening")
                        if g.animate && now - opened[at] < 140 {
                            script.push("tick 200");
                            script.push("frame");
                            now += 200;
                        }
                        opened[at] = now;
                    }
                    script.push(line);
                    // one input to a frame: the C#'s overlays are nowhere until drawn once
                    // (DIVERGENCES, "Not there until it is drawn")
                    if line.starts_with("input ") {
                        script.push("frame");
                    }
                }
                if g.animate {
                    script.push("frame");
                }
            }
        }
        script.push("frame");
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        let (script, want) = without_refused(&script, want);
        assert_replies(&script, &want, &port(&script));
    }
}

/// A split of a script being made.
struct Cut {
    id: usize,
    /// The splits it lies in, and itself: removing any takes it along.
    under: Vec<usize>,
}

struct Cuts {
    g: Gen,
    /// Widgets so far.
    count: usize,
    splits: Vec<Cut>,
    /// Panes and labels, each with the splits it lies in.
    panes: Vec<(usize, Vec<usize>)>,
    labels: Vec<(usize, Vec<usize>)>,
}

impl Cuts {
    fn label(&mut self, script: &mut Script, parent: usize, under: Vec<usize>) {
        let id = self.count;
        self.count += 1;
        let (width, grow) =
            (if self.g.rng.one_in(3) { self.g.rng.below(12) } else { -1 }, self.g.rng.below(2));
        let height = if self.g.rng.one_in(4) { self.g.rng.below(4) } else { -1 };
        let fg = self.g.rng.below(ROLES.len() as i32);
        let bg = if self.g.rng.one_in(2) { self.g.rng.below(ROLES.len() as i32) } else { -1 };
        let text = self.g.text();
        script.push(format!(
            "add {id} {parent} {LABEL} {width} {height} {grow} 0 0 {fg} {bg} 0 {}",
            Script::quote(&text)
        ));
        self.labels.push((id, under));
    }

    fn split(&mut self, script: &mut Script, parent: usize, mut under: Vec<usize>) {
        let id = self.count;
        self.count += 3;
        under.push(id);
        let width = if self.g.rng.one_in(4) { self.g.rng.below(30) } else { -1 };
        let height = if self.g.rng.one_in(4) { self.g.rng.below(9) } else { -1 };
        let grow = self.g.rng.pick(&[0, 1, 1, 1]);
        let grow = *grow;
        let stacked = u8::from(self.g.rng.one_in(2));
        let ratio = self.ratio();
        let (min_first, min_second) = (self.least(), self.least());
        let focusable = u8::from(!self.g.rng.one_in(4));
        let (a, b) = (u8::from(self.g.rng.one_in(2)), u8::from(self.g.rng.one_in(2)));
        script.push(format!(
            "split {id} {parent} {width} {height} {grow} {stacked} {ratio} {min_first} \
             {min_second} {focusable} {} {a} {} {b}",
            id + 1,
            id + 2
        ));
        self.splits.push(Cut { id, under: under.clone() });
        for pane in [id + 1, id + 2] {
            self.panes.push((pane, under.clone()));
            if under.len() < 3 && self.g.rng.one_in(4) {
                self.split(script, pane, under.clone());
            } else {
                for _ in 0..self.g.rng.below(3) {
                    self.label(script, pane, under.clone());
                }
            }
        }
    }

    fn ratio(&mut self) -> i32 {
        let any = self.g.rng.below(101);
        *self.g.rng.pick(&[0, 25, 50, 50, 100, any, any])
    }

    fn least(&mut self) -> i32 {
        let any = self.g.rng.below(8);
        *self.g.rng.pick(&[0, 1, 4, 4, any, 40])
    }

    fn anywhere(&mut self, code: i32, end: char) -> String {
        let x = self.g.rng.below(self.g.size.0 + 2) + 1;
        let y = self.g.rng.below(self.g.size.1 + 2) + 1;
        format!("input {}", Script::quote(&format!("\x1b[<{code};{x};{y}{end}")))
    }

    fn dirty(&self, script: &mut Script) {
        for split in &self.splits {
            script.push(format!("dirty {}", split.id));
        }
    }

    /// A release a split uses paints it again in the port, as a used key does.
    fn release(&mut self, script: &mut Script) {
        self.dirty(script);
        let line = self.anywhere(0, 'm');
        script.push(line);
    }

    fn step(&mut self, script: &mut Script) {
        let Some(at) =
            (!self.splits.is_empty()).then(|| self.g.rng.below(self.splits.len() as i32))
        else {
            self.split(script, 0, Vec::new());
            return;
        };
        let at = self.splits[at as usize].id;
        let along = self.g.rng.below(8);
        let off = *self.g.rng.pick(&[0, 0, 0, 0, -1, 1]);
        match self.g.rng.below(22) {
            // taking the line, and dragging it
            0..=3 => {
                press(script, format!("at {at} {along} {off} 0"));
                script.push("frame");
                for _ in 0..self.g.rng.below(4) {
                    let line = self.anywhere(32, 'M');
                    script.push(line);
                    if !self.g.rng.one_in(3) {
                        script.push("frame");
                    }
                }
                if !self.g.rng.one_in(4) {
                    self.release(script);
                }
            }
            // two clicks on or beside it
            4 => {
                for _ in 0..2 {
                    press(script, format!("at {at} {along} {off} 0"));
                    self.release(script);
                }
            }
            5 | 6 => script.push(format!("at {at} {along} {off} 35")),
            7 => {
                let line = self.anywhere(35, 'M');
                script.push(line);
            }
            8..=11 => {
                if !self.g.rng.one_in(3) {
                    script.push(format!("focus {at}"));
                }
                for _ in 0..self.g.rng.range(1, 5) {
                    // the port paints a split again for any key it used, the C# only when the
                    // line moved (DIVERGENCES, "A used key paints the tree again"): a line that
                    // was painted over comes back on both
                    self.dirty(script);
                    let key = self.g.rng.pick(&["\x1b[D", "\x1b[C", "\x1b[A", "\x1b[B", "\x1b[H"]);
                    let key = *key;
                    script.push(format!("input {}", Script::quote(key)));
                    if self.g.rng.one_in(2) {
                        script.push("frame");
                    }
                }
            }
            12 => script.push("blur"),
            13 => {
                let ratio = self.ratio();
                script.push(format!("ratio {at} {ratio}"));
            }
            14 => {
                let (first, second) = (self.least(), self.least());
                script.push(format!("mins {at} {first} {second}"));
            }
            15 => {
                self.g.size = (self.g.rng.range(1, 34), self.g.rng.range(1, 12));
                script.push(format!("resize {} {}", self.g.size.0, self.g.size.1));
            }
            16 => {
                let size = self.g.size();
                script.push(format!("style {at} {size}"));
            }
            17 => {
                // the second pane or the whole split: a collapsed first pane leaves the line
                // under the second, where the port's used keys bring it out and the C# does
                // not paint (DIVERGENCES, "A used key paints the tree again")
                let fold = u8::from(self.g.rng.one_in(2));
                let which = *self.g.rng.pick(&[at, at + 2]);
                script.push(format!("collapse {which} {fold}"));
            }
            18 if !self.labels.is_empty() => {
                let label = self.g.rng.pick(&self.labels);
                let label = label.0;
                let text = self.g.text();
                script.push(format!("text {label} {}", Script::quote(&text)));
            }
            19 if self.g.rng.one_in(3) => {
                script.push(format!("remove {at}"));
                self.splits.retain(|s| !s.under.contains(&at));
                self.panes.retain(|p| !p.1.contains(&at));
                self.labels.retain(|l| !l.1.contains(&at));
            }
            19 | 20 if !self.labels.is_empty() => {
                let index = self.g.rng.below(self.labels.len() as i32) as usize;
                let (label, _) = self.labels.swap_remove(index);
                script.push(format!("remove {label}"));
            }
            _ => script.push(format!("share {at}")),
        }
    }
}

/// A press longer after the one before than a double click takes: two on the line reset the
/// port's split, and nothing in the C#'s (DIVERGENCES, "A double click resets a split").
fn press(script: &mut Script, line: String) {
    script.push("tick 500");
    script.push(line);
}

#[test]
fn splits_size_their_panes_and_are_dragged_as_the_csharp_ones_are() {
    let mut oracle = Oracle::start();
    let mut cuts = Cuts {
        g: generator(0x5b1),
        count: 1,
        splits: Vec::new(),
        panes: Vec::new(),
        labels: Vec::new(),
    };
    for _ in 0..2500 {
        cuts.count = 1;
        cuts.splits.clear();
        cuts.panes.clear();
        cuts.labels.clear();
        cuts.g.size = (cuts.g.rng.range(4, 34), cuts.g.rng.range(2, 12));
        let mut script = Script::new("screen");
        script.push(format!("new {} {}", cuts.g.size.0, cuts.g.size.1));
        if cuts.g.rng.one_in(4) {
            cuts.label(&mut script, 0, Vec::new());
        }
        cuts.split(&mut script, 0, Vec::new());
        script.push("frame");
        for _ in 0..16 {
            cuts.step(&mut script);
            script.push("frame");
        }
        script.push("frame");
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        let (script, want) = without_refused(&script, want);
        assert_replies(&script, &want, &port(&script));
    }
}

/// A panel or a divider of a script being made.
struct Part {
    id: usize,
    /// The panels it lies in, and itself: removing any takes it along.
    under: Vec<usize>,
}

struct Bars {
    g: Gen,
    /// Widgets so far.
    count: usize,
    panels: Vec<Part>,
    dividers: Vec<Part>,
    labels: Vec<Part>,
    /// Panels in a box, whose titles have no wide characters: one that covers the corner is
    /// the C#'s alone (DIVERGENCES, "A wide title on a box").
    boxed: Vec<usize>,
    /// Panels with a lead chip, which keep their fold: taking it away drops the chip's click in
    /// the C# (DIVERGENCES, "A lead chip stays clickable").
    leads: Vec<usize>,
}

impl Bars {
    fn title(&mut self, boxed: bool) -> String {
        let text = self.g.text();
        if boxed { text.replace(['你', '好'], "o") } else { text }
    }

    /// A row or column of panels, dividers with their panes, and labels.
    fn fill(&mut self, script: &mut Script, parent: usize, under: &[usize]) {
        for _ in 0..self.g.rng.range(1, 4) {
            match self.g.rng.below(6) {
                0..=2 if under.len() < 3 => self.panel(script, parent, under),
                3 | 4 if under.len() < 3 => self.divider(script, parent, under),
                _ => self.label(script, parent, under),
            }
        }
    }

    fn label(&mut self, script: &mut Script, parent: usize, under: &[usize]) {
        let id = self.count;
        self.count += 1;
        let width = if self.g.rng.one_in(3) { self.g.rng.below(12) } else { -1 };
        let height = if self.g.rng.one_in(3) { self.g.rng.below(4) } else { -1 };
        let grow = self.g.rng.below(2);
        let fg = self.g.rng.below(ROLES.len() as i32);
        let text = self.g.text();
        script.push(format!(
            "add {id} {parent} {LABEL} {width} {height} {grow} 0 0 {fg} -1 0 {}",
            Script::quote(&text)
        ));
        self.labels.push(Part { id, under: under.to_vec() });
    }

    /// The size along the way it folds is always given: a panel folded before it has one
    /// opens wide again in the port only (DIVERGENCES, "A panel folded before it was laid
    /// out opens again").
    fn panel_size(&mut self, direction: i32) -> (i32, i32) {
        let given = self.g.rng.range(2, 18);
        let other = if self.g.rng.one_in(2) { self.g.rng.below(14) } else { -1 };
        if direction < 2 { (given, other) } else { (other, self.g.rng.range(2, 8)) }
    }

    fn panel(&mut self, script: &mut Script, parent: usize, under: &[usize]) {
        let id = self.count;
        self.count += 1;
        let mut under = under.to_vec();
        under.push(id);
        let direction = self.g.rng.below(4);
        let (width, height) = self.panel_size(direction);
        let grow = *self.g.rng.pick(&[0, 0, 1]);
        let min = if self.g.rng.one_in(5) { self.g.rng.below(6) } else { -1 };
        let header = u8::from(self.g.rng.one_in(2));
        let collapsible = u8::from(!self.g.rng.one_in(4));
        let chip = u8::from(!self.g.rng.one_in(5));
        let highlight = u8::from(self.g.rng.one_in(2));
        let lead = *self.g.rng.pick(&["", "", "", "<", "<>", "好"]);
        let title = self.title(header == 0);
        if header == 0 {
            self.boxed.push(id);
        }
        if !lead.is_empty() {
            self.leads.push(id);
        }
        script.push(format!(
            "panel {id} {parent} {width} {height} {grow} {min} {header} {direction} \
             {collapsible} {chip} {highlight} {} {}",
            Script::quote(lead),
            Script::quote(&title)
        ));
        self.panels.push(Part { id, under: under.clone() });
        if self.g.rng.one_in(2) {
            self.fill(script, id, &under);
        }
    }

    fn divider(&mut self, script: &mut Script, parent: usize, under: &[usize]) {
        let id = self.count;
        self.count += 2;
        let stacked = u8::from(self.g.rng.one_in(2));
        let after = u8::from(self.g.rng.one_in(2));
        let size = self.g.rng.range(0, 16);
        let min = if self.g.rng.one_in(2) { self.g.rng.below(8) } else { -1 };
        let max = if self.g.rng.one_in(2) { self.g.rng.below(20) } else { -1 };
        let focusable = u8::from(!self.g.rng.one_in(3));
        let back = if self.g.rng.one_in(5) { self.g.rng.below(ROLES.len() as i32) } else { -1 };
        let column = u8::from(self.g.rng.one_in(2));
        script.push(format!(
            "divider {id} {parent} {stacked} {after} {size} {min} {max} {focusable} {back} \
             {column}"
        ));
        self.dividers.push(Part { id, under: under.to_vec() });
        for _ in 0..self.g.rng.below(3) {
            if under.len() < 3 && self.g.rng.one_in(4) {
                self.panel(script, id + 1, under);
            } else {
                self.label(script, id + 1, under);
            }
        }
    }

    fn anywhere(&mut self, code: i32, end: char) -> String {
        let x = self.g.rng.below(self.g.size.0 + 2) + 1;
        let y = self.g.rng.below(self.g.size.1 + 2) + 1;
        format!("input {}", Script::quote(&format!("\x1b[<{code};{x};{y}{end}")))
    }

    fn pick(&mut self, of: fn(&Self) -> &[Part]) -> Option<usize> {
        let many = of(self).len();
        (many > 0).then(|| {
            let at = self.g.rng.below(many as i32) as usize;
            of(self)[at].id
        })
    }

    /// A cell of a panel's top row where a chip may be, or any near it.
    fn chip(&mut self) -> (i32, i32) {
        let dx = *self.g.rng.pick(&[0, 1, 1, 2, -2, -2, -1, 3]);
        let dy = if self.g.rng.one_in(6) { self.g.rng.below(3) } else { 0 };
        (dx, dy)
    }

    /// A drag with `button`, from a press at `on` to wherever.
    fn drag(&mut self, script: &mut Script, on: String, button: i32) {
        press(script, format!("{on} {button} 0"));
        script.push("frame");
        for _ in 0..self.g.rng.below(4) {
            let line = self.anywhere(32 + button, 'M');
            script.push(line);
            if !self.g.rng.one_in(3) {
                script.push("frame");
            }
        }
        if !self.g.rng.one_in(4) {
            let line = self.anywhere(button, 'm');
            script.push(line);
        }
    }

    fn click(script: &mut Script, on: &str) {
        script.push(format!("{on} 0 0"));
        script.push(format!("{on} 0 1"));
    }

    fn step(&mut self, script: &mut Script) {
        let panel = self.pick(|b| &b.panels);
        let divider = self.pick(|b| &b.dividers);
        match (self.g.rng.below(22), panel, divider) {
            (0..=2, Some(at), _) => {
                let (dx, dy) = self.chip();
                script.push("tick 500");
                Self::click(script, &format!("on {at} {dx} {dy}"));
            }
            (3, Some(at), _) => {
                let (dx, dy) = self.chip();
                script.push(format!("on {at} {dx} {dy} 35 0"));
            }
            (4 | 5, Some(at), _) => {
                let fold = u8::from(self.g.rng.one_in(2));
                script.push(format!("fold {at} {fold}"));
            }
            (6, Some(at), _) => {
                let on = u8::from(self.g.rng.one_in(2) || self.leads.contains(&at));
                script.push(format!("collapsible {at} {on}"));
            }
            (7, Some(at), _) => {
                let text = self.title(self.boxed.contains(&at));
                script.push(format!("text {at} {}", Script::quote(&text)));
            }
            (8, Some(at), _) => {
                // a panel or a pane made resizable, and dragged by its edge with the right button
                let axes = self.g.rng.below(4);
                script.push(format!("resizable {at} {axes}"));
                let (dx, dy) = self.chip();
                self.drag(script, format!("on {at} {dx} {}", dy + 1), 2);
            }
            (9..=11, _, Some(at)) => {
                let along = self.g.rng.below(6);
                let (x, y) = if self.g.rng.one_in(2) { (0, along) } else { (along, 0) };
                self.drag(script, format!("on {at} {x} {y}"), 0);
            }
            (12, _, Some(at)) => {
                // two clicks, soon after each other
                script.push("tick 500");
                Self::click(script, &format!("on {at} 0 0"));
                script.push("frame");
                Self::click(script, &format!("on {at} 0 0"));
            }
            (13, _, Some(at)) => script.push(format!("on {at} 0 0 35 0")),
            (14 | 15, _, Some(at)) => {
                if !self.g.rng.one_in(3) {
                    script.push(format!("focus {at}"));
                }
                for _ in 0..self.g.rng.range(1, 5) {
                    // the port paints a line again for any key it used (DIVERGENCES, "A used
                    // key paints the tree again")
                    for line in &self.dividers {
                        script.push(format!("dirty {}", line.id));
                    }
                    let key = self.g.rng.pick(&["\x1b[D", "\x1b[C", "\x1b[A", "\x1b[B", "\x1b[H"]);
                    let key = *key;
                    script.push(format!("input {}", Script::quote(key)));
                    if self.g.rng.one_in(2) {
                        script.push("frame");
                    }
                }
            }
            (16, _, Some(at)) => {
                let size = self.g.rng.range(-2, 24);
                script.push(format!("line {at} {size}"));
            }
            (17, _, _) => {
                self.g.size = (self.g.rng.range(1, 48), self.g.rng.range(1, 16));
                script.push(format!("resize {} {}", self.g.size.0, self.g.size.1));
            }
            (18, Some(at), _) => {
                let fold = u8::from(self.g.rng.one_in(2));
                script.push(format!("collapse {at} {fold}"));
            }
            (19, Some(at), _) if self.g.rng.one_in(2) => {
                script.push(format!("remove {at}"));
                for parts in [&mut self.panels, &mut self.dividers, &mut self.labels] {
                    parts.retain(|p| !p.under.contains(&at));
                }
            }
            (20, _, Some(at)) => script.push(format!("sized {at}")),
            _ => script.push("blur"),
        }
    }
}

#[test]
fn panels_fold_and_dividers_size_their_panes_as_the_csharp_ones_do() {
    let mut oracle = Oracle::start();
    let mut bars = Bars {
        g: generator(0x9a1),
        count: 1,
        panels: Vec::new(),
        dividers: Vec::new(),
        labels: Vec::new(),
        boxed: Vec::new(),
        leads: Vec::new(),
    };
    for _ in 0..1800 {
        bars.boxed.clear();
        bars.leads.clear();
        bars.count = 1;
        bars.panels.clear();
        bars.dividers.clear();
        bars.labels.clear();
        bars.g.size = (bars.g.rng.range(4, 48), bars.g.rng.range(2, 16));
        let mut script = Script::new("screen");
        script.push(format!("new {} {}", bars.g.size.0, bars.g.size.1));
        bars.fill(&mut script, 0, &[]);
        script.push("frame");
        for _ in 0..16 {
            bars.step(&mut script);
            script.push("frame");
        }
        script.push("frame");
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        let (script, want) = without_refused(&script, want);
        assert_replies(&script, &want, &port(&script));
    }
}
