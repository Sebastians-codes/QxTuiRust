//! A whole app driven by a script, against `Screens.cs`: what happened, the bytes and the
//! cells of every frame.

#[path = "screen/controls.rs"]
mod controls;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use parity::dump;
use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::anim::{AnimId, Easing, Repeat, Transition};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::{ShadowStyle, ThemeRole};
use qxtui::core::{
    App, ContextMenu, Cx, Flags, Id, MenuItem, Node, OverlaySettings, Resizable, Styled, Ui, View,
    Widget, WidgetId,
};
use qxtui::geom::Size;
use qxtui::layout::{Direction, Style};
use qxtui::terminal::{
    HeadlessHandle, HeadlessTerminal, Key, KeyEvent, MouseEvent, Terminal, Waker,
};
use qxtui::widgets::{Backdrop, Container, LiveLabel, Modal, ModalEvent};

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
    texts: Vec<String>,
    log: Log,
    ids: Vec<WidgetId>,
    numbers: HashMap<WidgetId, usize>,
    controls: HashMap<usize, Id<Control>>,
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
        let rows = items(&cx.app.texts[self.number]);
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

fn items(spec: &str) -> Vec<MenuItem<Msg>> {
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
            let mut menu = ContextMenu::new(items(l.text()), at);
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
                rows.extend(items(&spec));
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
        verb => panic!("no verb {verb}"),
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
                app.numbers.clear();
                app.ids.clear();
                app.texts.clear();
                app.controls.clear();
                app.timers.clear();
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
                // a drag of the original's has its timer all along, the port's only at an edge
                // and the port keeps the pointer's rest apart from its other timers
                let due = [ui.next_deadline(), ui.rest_deadline()].into_iter().flatten().min();
                let next = match due {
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

struct Made {
    parent: Option<usize>,
    label: bool,
    probe: bool,
    gone: bool,
    /// An overlay or a part of one: only the overlay's own steps are about it.
    overlay: bool,
}

struct Gen {
    rng: Rng,
    made: Vec<Made>,
    size: (i32, i32),
    ctrl_wheel: bool,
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

    fn add(&mut self) -> String {
        let parent = self.pick_shown(|m| !m.label).expect("the root stays");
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
        let (label, probe) = (kind == 2, kind == 3);
        self.made.push(Made { parent: Some(parent), label, probe, gone: false, overlay: false });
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
            _ => match self.pick(|m| m.label) {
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
                let at = self.pick_shown(|m| m.probe)?;
                format!("own {at} {} {}", self.key(), self.interval())
            }
            5 => {
                let at = self.pick(|m| m.label)?;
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
                    (0..self.made.len()).filter(|&i| self.made[i].probe).collect();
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
                let at = self.pick(|m| m.probe)?;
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
        Some(match self.rng.below(24) {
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
                let to = self.pick_shown(|m| !m.label)?;
                // on screen, or all of what was taken off
                if self.under(to, at) || !self.shown(at) && self.made[at].parent.is_some() {
                    return None;
                }
                self.made[at].parent = Some(to);
                format!("attach {to} {at}")
            }
            9..=13 => {
                let at = self.pick(|m| m.label)?;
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
            19 => format!("tick {}\nframe", self.rng.pick(&[1, 60, 119, 120, 500])),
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
        ctrl_wheel: false,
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
        g.made =
            vec![Made { parent: None, label: false, probe: false, gone: false, overlay: false }];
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
        let parent = self.pick_shown(|m| !m.label).expect("the root stays");
        let id = self.made.len();
        self.made.push(Made {
            parent: Some(parent),
            label: false,
            probe: false,
            gone: false,
            overlay: false,
        });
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
        let held = if self.rng.one_in(6) { *self.rng.pick(&[4, 8, 16]) } else { 0 };
        let mut at = self.cell();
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
                lines.push(Self::said(&Self::report(at, button + mods, true)));
                // a second click in the same place
                if self.rng.one_in(4) {
                    let ms = self.rng.pick(&[0, 100, 200, 449, 450, 600]);
                    lines.push(format!("tick {ms}\nframe"));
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
            // without the timers: the original has its own for dragging and tooltips among
            // them, which the port does not yet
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
        g.made =
            vec![Made { parent: None, label: false, probe: false, gone: false, overlay: false }];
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
        if g.rng.one_in(2) {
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
        self.made.push(Made {
            parent: None,
            label: true,
            probe: false,
            gone: false,
            overlay: true,
        });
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
            self.made.push(Made {
                parent: Some(id),
                label: false,
                probe: false,
                gone: false,
                overlay: true,
            });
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
                self.made.push(Made {
                    parent: Some(0),
                    label: true,
                    probe: false,
                    gone: false,
                    overlay: false,
                });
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
fn modals_menus_and_tooltips_look_and_answer_as_the_csharp_ones_do() {
    let mut oracle = Oracle::start();
    let mut g = generator(0x0a3);
    for _ in 0..1500 {
        g.made =
            vec![Made { parent: None, label: false, probe: false, gone: false, overlay: false }];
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
