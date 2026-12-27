//! A whole app driven by a script, against `Screens.cs`: what happened, the bytes and the
//! cells of every frame.

use std::time::Duration;

use parity::dump;
use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::ThemeRole;
use qxtui::core::{App, Node, Styled, Ui, View, Widget, WidgetId};
use qxtui::layout::{Direction, Style};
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

#[derive(Default)]
struct Texts(Vec<String>);

/// Paints nothing; the widget the script's messages and timers are about.
struct Probe;

impl Widget<Texts> for Probe {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Texts>, _canvas: &mut Canvas<'_>) {}
}

impl App for Texts {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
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

fn add(ui: &mut Ui<Texts>, app: &mut Texts, ids: &mut Vec<WidgetId>, l: &mut Line) {
    let (new, parent, kind) = (id(l), id(l), l.int());
    let mut style = Style::default();
    size(&mut style, l);
    style.pad_x = l.int();
    let fg = ROLES[id(l)];
    let bg = l.int();
    let inset = l.int();
    assert_eq!((new, app.0.len()), (ids.len(), ids.len()));
    app.0.push(l.text().to_owned());
    let parent = ids[parent];
    let added = if kind == 2 {
        let mut label =
            LiveLabel::new(move |app: &Texts, out: &mut qxtui::widgets::LabelText<'_>| {
                out.push_str(&app.0[new]);
            })
            .fg(fg)
            .inset(inset);
        if bg >= 0 {
            label = label.bg(ROLES[bg as usize]);
        }
        ui.add(parent, label.styled(|s| *s = style)).raw()
    } else if kind == 3 {
        style.direction = Direction::Row;
        ui.add(parent, Node { widget: Probe, style }).raw()
    } else {
        let flex: Node<Container> = if kind == 0 { Container::row() } else { Container::column() };
        let flex = flex.styled(|s| *s = Style { direction: s.direction, ..style });
        ui.add(parent, flex).raw()
    };
    ids.push(added);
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
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        let verb = l.verb().to_owned();
        match verb.as_str() {
            "new" => {
                ui = Ui::new(l.int(), l.int());
                ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
                ids.push(ui.root(Container::column()).raw());
                app.0.push(String::new());
            }
            "add" => add(&mut ui, &mut app, &mut ids, &mut l),
            "remove" => ui.remove(ids[id(&mut l)]),
            "detach" => ui.detach(ids[id(&mut l)]),
            "attach" => {
                let parent = ids[id(&mut l)];
                ui.attach(parent, ids[id(&mut l)]);
            }
            "text" => {
                let at = id(&mut l);
                l.text().clone_into(&mut app.0[at]);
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
                ui.frame(&mut app, &mut out);
                // nothing to report yet: no timers, nothing animating
                reply.push("next - animating 0\n".into());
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
    let mut g = Gen { rng: Rng::new(0x0c1b), made: Vec::new(), size: (0, 0) };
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
