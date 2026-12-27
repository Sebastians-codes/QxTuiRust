//! A whole app driven by a script, against `Screens.cs`: what happened, the bytes and the
//! cells of every frame.

use std::collections::HashMap;
use std::io::{self, Write};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use parity::dump;
use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::ThemeRole;
use qxtui::anim::{AnimId, Easing, Repeat, Transition};
use qxtui::core::{App, Cx, Node, Sender, Styled, Ui, View, Widget, WidgetId};
use qxtui::geom::Size;
use qxtui::layout::{Direction, Style};
use qxtui::terminal::{HeadlessHandle, HeadlessTerminal, Terminal, Waker};
use qxtui::widgets::{Container, LiveLabel};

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
    ids: Vec<WidgetId>,
    log: Log,
    timers: HashMap<i32, AnimId>,
}

enum Msg {
    Do(String),
    Every(i32, String),
    After(i32, String),
    Value(i32, usize, f32),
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
        let at = self.ids.iter().position(|&of| of == id).expect("one the script made");
        self.log.say(format!("widget error {at} {what}"));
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
    } else if kind == 3 {
        style.direction = Direction::Row;
        ui.add(parent, Node { widget: Probe { id: new, broken: false }, style }).raw()
    } else {
        let flex: Node<Container> = if kind == 0 { Container::row() } else { Container::column() };
        let flex = flex.styled(|s| *s = Style { direction: s.direction, ..style });
        ui.add(parent, flex).raw()
    };
    app.ids.push(added);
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
                app.ids.push(ui.root(Container::column()).raw());
                app.texts.push(String::new());
            }
            "resize" => {
                l.verb();
                let size = Size { w: l.int(), h: l.int() };
                terminal.as_ref().expect("new comes first").resize(size);
            }
            "frame" => {
                ui.turn(&mut app);
                ui.drain();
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

struct Made {
    parent: Option<usize>,
    label: bool,
    probe: bool,
    gone: bool,
}

struct Gen {
    rng: Rng,
    made: Vec<Made>,
    size: (i32, i32),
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
        self.made.push(Made { parent: Some(parent), label, probe, gone: false });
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
                format!("external {} {}", u8::from(self.rng.one_in(2)), self.rng.below(3))
            }
            10 if self.rng.one_in(2) => "reattach".into(),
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
            19 => format!("tick {}", self.rng.pick(&[1, 60, 119, 120, 500])),
            _ => "frame".into(),
        })
    }
}

#[test]
fn a_whole_app_shows_and_writes_what_the_csharp_one_does() {
    let mut oracle = Oracle::start();
    let rng = Rng::new(0x0c1b);
    let mut g = Gen { rng, made: Vec::new(), size: (0, 0), keys: 0, jobs: Vec::new() };
    for _ in 0..2500 {
        g.made = vec![Made { parent: None, label: false, probe: false, gone: false }];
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
