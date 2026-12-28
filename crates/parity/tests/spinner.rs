use std::fmt::Write;
use std::time::Duration;

use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::theme::{Theme, ThemeRole};
use qxtui::core::{App, Ui, WidgetId};
use qxtui::widgets::{Container, Label, Spinner};

/// In the order of the original's enum, which the script names them by.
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

struct Mine;

impl App for Mine {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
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

fn id(l: &mut Line) -> usize {
    l.int() as usize
}

fn port(script: &Script) -> Reply {
    let mut ui: Ui<Mine> = Ui::new(1, 1);
    let mut size = (1, 1);
    let mut ids: Vec<WidgetId> = Vec::new();
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        let verb = l.verb().to_owned();
        match verb.as_str() {
            "new" => {
                size = (l.int(), l.int());
                ui = Ui::new(size.0, size.1);
                ui.set_theme(Theme::NIGHT);
                ui.set_clock(qxtui::anim::Clock::Virtual(Duration::ZERO));
                ids.push(ui.root(Container::column()).raw());
            }
            "add" => {
                let (new, parent, kind, hz) = (id(&mut l), id(&mut l), l.int(), l.int());
                let role = ROLES[id(&mut l)];
                let text = l.text().to_owned();
                assert_eq!(new, ids.len());
                let parent = ids[parent];
                ids.push(match kind {
                    0 => {
                        let mut spinner = Spinner::new(hz as u32);
                        spinner.widget.role = role;
                        ui.add(parent, spinner).raw()
                    }
                    1 => ui.add(parent, Label::new(text).fg(role)).raw(),
                    _ => ui.add(parent, Container::row()).raw(),
                });
            }
            "remove" => ui.remove(ids[id(&mut l)]),
            "detach" => ui.detach(ids[id(&mut l)]),
            "attach" => {
                let parent = ids[id(&mut l)];
                ui.attach(parent, ids[id(&mut l)]);
            }
            "collapse" => {
                let at = ids[id(&mut l)];
                ui.set_collapsed(at, l.bool());
            }
            "enable" => {
                let at = ids[id(&mut l)];
                ui.set_enabled(at, l.bool());
            }
            "resize" => {
                size = (l.int(), l.int());
                ui.resize(size.0, size.1);
            }
            "tick" => ui.clock_mut().advance(Duration::from_millis(l.int() as u64)),
            "frame" => {
                let mut out = Vec::new();
                ui.frame(&mut Mine, &mut out);
                reply.push(unparked(out));
                let mut cells = String::new();
                for y in 0..size.1 {
                    for x in 0..size.0 {
                        let c = ui.screen().get(x, y).expect("on the screen");
                        // the original's pad after a wide character holds no character
                        let ch = if c.is_pad() { 0 } else { u32::from(c.ch()) };
                        _ = write!(cells, "{ch},{};", c.fg.raw());
                    }
                }
                reply.push(cells.into_bytes());
            }
            verb => panic!("no verb {verb}"),
        }
    }
    reply
}

#[derive(Clone, Copy)]
struct Made {
    parent: usize,
    kind: i32,
    gone: bool,
}

struct Gen {
    rng: Rng,
    made: Vec<Made>,
}

impl Gen {
    fn pick(&mut self, want: impl Fn(usize, &Made) -> bool) -> Option<usize> {
        let fit: Vec<usize> = (1..self.made.len())
            .filter(|&i| !self.made[i].gone && want(i, &self.made[i]))
            .collect();
        (!fit.is_empty()).then(|| *self.rng.pick(&fit))
    }

    /// At most eight, so that a screen of 40x10 holds them all.
    fn add(&mut self) -> Option<String> {
        if self.made.iter().skip(1).filter(|m| !m.gone).count() >= 8 {
            return None;
        }
        let kind = *self.rng.pick(&[0, 0, 0, 1, 2]);
        // rows hold no rows
        let parent = match self.pick(|_, m| m.kind == 2) {
            Some(row) if kind != 2 && self.rng.one_in(2) => row,
            _ => 0,
        };
        let hz = *self.rng.pick(&[1, 3, 6, 12, 12, 12, 24, 60, 100, 999]);
        let role = self.rng.below(ROLES.len() as i32);
        let text = *self.rng.pick(&["", "a", "work", "你", "é…"]);
        let new = self.made.len();
        self.made.push(Made { parent, kind, gone: false });
        // the port's spinner starts its clock at its first frame, the original's when added
        Some(format!("add {new} {parent} {kind} {hz} {role} {}\nframe", Script::quote(text)))
    }

    fn tick(&mut self) -> String {
        format!("tick {}", self.rng.pick(&[1, 16, 41, 42, 83, 84, 100, 166, 167, 500, 1000, 5000]))
    }

    /// A step that leaves every spinner where it is seen.
    fn seen(&mut self) -> Option<String> {
        Some(match self.rng.below(12) {
            0 | 1 => return self.add(),
            2 => {
                let at = self.pick(|_, _| true)?;
                self.made[at].gone = true;
                for i in 0..self.made.len() {
                    if self.made[i].parent == at {
                        self.made[i].gone = true;
                    }
                }
                format!("remove {at}")
            }
            3 => {
                let at = self.pick(|_, _| true)?;
                format!("enable {at} {}", u8::from(self.rng.one_in(2)))
            }
            4..=7 => self.tick(),
            _ => "frame".into(),
        })
    }

    /// Any step, those that take a spinner off the screen and bring it back among them.
    fn any(&mut self) -> Option<String> {
        Some(match self.rng.below(10) {
            0 => {
                let at = self.pick(|_, _| true)?;
                format!("detach {at}")
            }
            1 => {
                let at = self.pick(|_, m| m.kind != 2)?;
                let to = self.pick(|_, m| m.kind == 2).unwrap_or(0);
                self.made[at].parent = to;
                format!("attach {to} {at}\nframe")
            }
            2 => {
                let at = self.pick(|_, _| true)?;
                format!("collapse {at} {}", u8::from(self.rng.one_in(2)))
            }
            3 => format!("resize {} {}\nframe", self.rng.range(1, 40), self.rng.range(1, 10)),
            _ => return self.seen(),
        })
    }
}

/// Every spinner's glyph as one: one that was off the screen goes on where it was, while the
/// original's turned on meanwhile (parity/DIVERGENCES.md).
fn unturned(reply: Reply) -> Reply {
    let frames: Vec<u32> = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏".chars().map(u32::from).collect();
    let cells = reply.into_iter().skip(1).step_by(2);
    cells
        .map(|part| {
            let mut text = String::from_utf8(part).expect("cells");
            for frame in &frames {
                text = text.replace(&format!(";{frame},"), ";*,");
                if let Some(rest) = text.strip_prefix(&format!("{frame},")) {
                    text = format!("*,{rest}");
                }
            }
            text.into_bytes()
        })
        .collect()
}

fn run(seed: u64, scenarios: u32, moving: bool) {
    let mut oracle = Oracle::start();
    let mut g = Gen { rng: Rng::new(seed), made: Vec::new() };
    for _ in 0..scenarios {
        g.made = vec![Made { parent: 0, kind: 3, gone: false }];
        let mut script = Script::new("spinner");
        script.push("new 40 10");
        for _ in 0..g.rng.range(1, 6) {
            let lines = g.add().expect("room");
            lines.split('\n').for_each(|line| script.push(line));
        }
        script.push("frame");
        for _ in 0..30 {
            let step = if moving { g.any() } else { g.seen() };
            for line in step.iter().flat_map(|lines| lines.split('\n')) {
                script.push(line);
            }
        }
        script.push("frame");
        let (mut want, mut got) = (oracle.ask(&script), port(&script));
        if moving {
            (want, got) = (unturned(want), unturned(got));
        } else {
            want = want.into_iter().map(unparked).collect();
        }
        assert_replies(&script, &want, &got);
    }
}

#[test]
fn spinners_turn_as_the_csharp_ones_do() {
    run(0x5b14, 2500, false);
}

#[test]
fn spinners_that_leave_the_screen_and_come_back_stand_where_the_csharp_ones_stand() {
    run(0x5b15, 1500, true);
}
