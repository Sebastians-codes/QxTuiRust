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
use qxtui::core::theme::ThemeRole;
use qxtui::core::{App, Cx, DropEffect, Id, Node, Resizable, Styled, Ui, View, Widget, WidgetId};
use qxtui::geom::Size;
use qxtui::layout::{Direction, Style};
use qxtui::terminal::{HeadlessHandle, HeadlessTerminal, KeyEvent, MouseEvent, Terminal, Waker};
use qxtui::widgets::{Container, LiveLabel, TextEvent, TextField, TreeEvent, TreeItem, TreeView};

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
    timers: HashMap<i32, AnimId>,
}

enum Msg {
    Do(String),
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

    fn key_preview(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        self.say(format_args!("preview {}", told_key(key)));
        key.ch == 'q'
    }

    fn on_key(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.say(format_args!("app key {}", told_key(key)));
    }

    fn on_key_release(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.say(format_args!("app release {}", told_key(key)));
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

/// What a script does to a tree or a field.
fn drive(ui: &mut Ui<Texts>, app: &mut Texts, verb: &str, l: &mut Line) {
    let at = id(l);
    if verb == "value" || verb == "range" {
        let field = ui.get_mut(app.typed.fields[&at]).expect("a live field");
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
            program.args(["-c", &format!("exit {code}")]);
            let code = ui.run_external(&mut program, keep).expect("it ran");
            app.log.say(format!("external {code}"));
        }
        "reattach" => ui.reattach(),
        "break" => {
            let at = widget(app, l).cast::<Probe>();
            let broken = l.bool();
            if let Some(probe) = ui.get_mut(at) {
                probe.broken = broken;
            }
        }
        "unlit" => app.typed.unlit = true,
        "clipboard" => l.text().clone_into(&mut app.clipboard.borrow_mut()),
        "field" | "tree" => add_typed(ui, app, &verb, l),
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
            "frame" => {
                ui.turn(&mut app);
                ui.drain();
                for event in std::mem::take(&mut *app.events.borrow_mut()).lines() {
                    app.log.say(event);
                }
                let next = ui.next_deadline().map_or("-".into(), |at| at.as_millis().to_string());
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
}

impl Made {
    fn new(parent: Option<usize>, kind: i32) -> Self {
        Self { parent, kind, gone: false, tree: Tree::default() }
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
    /// Timers and jobs made, so that no key is used twice.
    keys: i32,
    jobs: Vec<i32>,
}

impl Gen {
    fn pick(&mut self, want: impl Fn(&Made) -> bool) -> Option<usize> {
        let fit: Vec<usize> =
            (0..self.made.len()).filter(|&i| !self.made[i].gone && want(&self.made[i])).collect();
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
            let root_shown = u8::from(!self.rng.one_in(3));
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
                format!("external {} {}", u8::from(self.rng.one_in(2)), self.rng.below(3))
            }
            10 if self.rng.one_in(2) => "reattach".into(),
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
        homing: false,
        keys: 0,
        jobs: Vec::new(),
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
        _ = write!(lines, "\nflags {id} {}", self.rng.below(512));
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
            if self.rng.one_in(12) {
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
                    lines.push(format!("tick {}", self.rng.pick(&[0, 200, 449, 450, 600])));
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
        for _ in 0..self.rng.range(1, 4) {
            bytes.push_str(self.rng.pick(KEYS));
        }
        Self::said(&bytes)
    }

    fn input_step(&mut self) -> Option<String> {
        Some(match self.rng.below(24) {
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
            // without the timers: the original has its own for dragging and tooltips among
            // them, and releases held keys as the terminal is handed on, neither of which the
            // port does yet
            _ => self.untimed_step()?,
        })
    }
}

/// The C#'s last line of what happened says when a timer is next due: it has one while a drag
/// runs and flashes what is clicked, neither of which the port does yet.
fn untimed(mut reply: Reply) -> Reply {
    for part in reply.iter_mut().step_by(3) {
        let end = part.len().saturating_sub(1);
        let from = part[..end].iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
        part.truncate(from);
    }
    reply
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
        let mut script = Script::new("screen");
        let push = |script: &mut Script, lines: String| {
            for line in lines.split('\n') {
                script.push(line);
            }
        };
        script.push(format!("new {} {}", g.size.0, g.size.1));
        for _ in 0..g.rng.range(1, 7) {
            let lines = g.control();
            push(&mut script, lines);
        }
        script.push("frame");
        for _ in 0..24 {
            if let Some(lines) = g.input_step() {
                push(&mut script, lines);
            }
        }
        script.push("frame");
        let mut want: Reply = oracle.ask(&script);
        for bytes in want.iter_mut().skip(1).step_by(3) {
            *bytes = unparked(std::mem::take(bytes));
        }
        let (script, want) = without_refused(&script, untimed(want));
        assert_replies(&script, &want, &untimed(port(&script)));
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
        // a band left behind by the pointer goes sooner (the mouse test lights the rows)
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
        let (script, want) = without_refused(&script, untimed(want));
        assert_replies(&script, &want, &untimed(port(&script)));
    }
}
