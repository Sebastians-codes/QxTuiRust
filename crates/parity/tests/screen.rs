//! A whole app driven by a script, against `Screens.cs`: what happened, the bytes and the
//! cells of every frame.

#[path = "screen/controls.rs"]
mod controls;

use std::collections::HashMap;
use std::fmt::Write as _;
use std::time::Duration;

use parity::dump;
use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::ThemeRole;
use qxtui::core::{App, Id, Node, Resizable, Styled, Ui, View, Widget, WidgetId};
use qxtui::layout::{Direction, Style};
use qxtui::terminal::{KeyEvent, KeyParser, MouseEvent};
use qxtui::widgets::{Container, LiveLabel};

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

#[derive(Default)]
struct Texts {
    texts: Vec<String>,
    /// What happened since the last frame.
    log: String,
    numbers: HashMap<WidgetId, usize>,
}

impl Texts {
    fn say(&mut self, what: std::fmt::Arguments<'_>) {
        // writing to a String cannot fail
        _ = writeln!(self.log, "{what}");
    }
}

/// Paints nothing; the widget the script's messages and timers are about.
struct Probe;

impl Widget<Texts> for Probe {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Texts>, _canvas: &mut Canvas<'_>) {}
}

impl App for Texts {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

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

fn add(
    ui: &mut Ui<Texts>,
    app: &mut Texts,
    ids: &mut Vec<WidgetId>,
    controls: &mut HashMap<usize, Id<Control>>,
    l: &mut Line,
) {
    let (new, parent, kind) = (id(l), id(l), l.int());
    let mut style = Style::default();
    size(&mut style, l);
    style.pad_x = l.int();
    let fg = ROLES[id(l)];
    let bg = l.int();
    let inset = l.int();
    assert_eq!((new, app.texts.len()), (ids.len(), ids.len()));
    app.texts.push(l.text().to_owned());
    let parent = ids[parent];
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
        controls.insert(new, control);
        control.raw()
    } else if kind == 3 {
        style.direction = Direction::Row;
        ui.add(parent, Node { widget: Probe, style }).raw()
    } else {
        let flex: Node<Container> = if kind == 0 { Container::row() } else { Container::column() };
        let flex = flex.styled(|s| *s = Style { direction: s.direction, ..style });
        ui.add(parent, flex).raw()
    };
    ids.push(added);
    app.numbers.insert(added, new);
}

/// The pastes that are due, typed as keys when the app leaves them.
fn pastes(ui: &mut Ui<Texts>, app: &mut Texts, parser: &mut KeyParser) {
    while let Some(text) = parser.read_paste() {
        if !ui.dispatch_paste(app, &text) {
            parser.feed_as_keys(&text);
        }
    }
}

/// What the terminal sent, in the order the original's frame hands it out.
fn input(ui: &mut Ui<Texts>, app: &mut Texts, parser: &mut KeyParser) {
    pastes(ui, app, parser);
    while let Some(key) = parser.read_key() {
        ui.dispatch_key(app, &key);
    }
    loop {
        pastes(ui, app, parser);
        let Some(event) = parser.read_mouse() else { break };
        ui.dispatch_mouse(app, &event);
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
    let mut ids: Vec<WidgetId> = Vec::new();
    let mut controls = HashMap::new();
    let mut parser = KeyParser::new();
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        let verb = l.verb().to_owned();
        match verb.as_str() {
            "new" => {
                ui = Ui::new(l.int(), l.int());
                ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
                ids.push(ui.root(Container::column()).raw());
                app.numbers.insert(ids[0], 0);
                app.texts.push(String::new());
            }
            "add" => add(&mut ui, &mut app, &mut ids, &mut controls, &mut l),
            "flags" => {
                let control = controls[&id(&mut l)];
                ui.get_mut(control).expect("a live control").set(l.int());
                ui.invalidate(control);
            }
            "resizable" => {
                let at = ids[id(&mut l)];
                let how = [Resizable::No, Resizable::Width, Resizable::Height, Resizable::Both];
                ui.set_resizable(at, how[id(&mut l)]);
            }
            "focus" => ui.focus(ids[id(&mut l)]),
            "blur" => ui.blur(),
            "tabs" => ui.tab_cycles_focus(l.bool()),
            "input" => parser.feed(l.text().as_bytes(), 0),
            "remove" => ui.remove(ids[id(&mut l)]),
            "detach" => ui.detach(ids[id(&mut l)]),
            "attach" => {
                let parent = ids[id(&mut l)];
                ui.attach(parent, ids[id(&mut l)]);
            }
            "text" => {
                let at = id(&mut l);
                l.text().clone_into(&mut app.texts[at]);
            }
            "style" => {
                let at = ids[id(&mut l)];
                size(ui.style_mut(at).expect("a live widget"), &mut l);
            }
            "collapse" => {
                let at = ids[id(&mut l)];
                ui.set_collapsed(at, l.bool());
            }
            "enable" => {
                let at = ids[id(&mut l)];
                ui.set_enabled(at, l.bool());
            }
            "resize" => ui.resize(l.int(), l.int()),
            "tick" => ui.clock_mut().advance(Duration::from_millis(l.int() as u64)),
            "frame" => {
                let mut out = Vec::new();
                input(&mut ui, &mut app, &mut parser);
                ui.frame(&mut app, &mut out);
                // nothing to report yet: no timers, nothing animating
                app.log.push_str("next - animating 0\n");
                reply.push(std::mem::take(&mut app.log).into_bytes());
                reply.push(unparked(out));
                reply.push(dump(ui.screen()).into_bytes());
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

struct Made {
    parent: Option<usize>,
    label: bool,
    gone: bool,
}

struct Gen {
    rng: Rng,
    made: Vec<Made>,
    size: (i32, i32),
    ctrl_wheel: bool,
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
        self.made.push(Made { parent: Some(parent), label: kind == 2, gone: false });
        format!("add {id} {parent} {kind} {size} {pad} {fg} {bg} {inset} {}", Script::quote(&text))
    }

    fn step(&mut self) -> Option<String> {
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
    let mut g = Gen { rng: Rng::new(0x0c1b), made: Vec::new(), size: (0, 0), ctrl_wheel: false };
    for _ in 0..2500 {
        g.made = vec![Made { parent: None, label: false, gone: false }];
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
        self.made.push(Made { parent: Some(parent), label: false, gone: false });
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
            _ => self.step()?,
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
    let mut g = Gen { rng: Rng::new(0x0a2), made: Vec::new(), size: (0, 0), ctrl_wheel: false };
    for _ in 0..2500 {
        g.made = vec![Made { parent: None, label: false, gone: false }];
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
