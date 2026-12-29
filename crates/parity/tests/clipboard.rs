//! The clipboard's choices and its sequence, and who gets Ctrl+C, Ctrl+A and pastes, against
//! the original: `Clipboards.cs`.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use parity::{Line, Oracle, Reply, Rng, Script, assert_replies};
use qxtui::core::canvas::Canvas;
use qxtui::core::clipboard::{Platform, Tool, copy_tool, osc52, read_tool};
use qxtui::core::theme::Theme;
use qxtui::core::{App, Cx, Flags, Styled, Ui, View, Widget, WidgetId};
use qxtui::geom::Size;
use qxtui::terminal::{HeadlessHandle, HeadlessTerminal, KeyEvent};
use qxtui::widgets::Container;

const PROGRAMS: [&str; 6] = ["pbcopy", "pbpaste", "wl-copy", "wl-paste", "xclip", "xsel"];

type Log = Rc<RefCell<String>>;

fn say(log: &Log, what: std::fmt::Arguments<'_>) {
    writeln!(log.borrow_mut(), "{what}").expect("writes into a string");
}

fn told(k: &KeyEvent) -> String {
    let b = |on: bool| u8::from(on);
    let (shift, ctrl, alt) = (b(k.shift), b(k.ctrl), b(k.alt));
    format!("{},{},{shift},{ctrl},{alt},{}", k.key as u8, u32::from(k.ch), k.kind as u8)
}

#[derive(Default)]
struct Desk {
    log: Log,
    takes: bool,
}

impl App for Desk {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

    fn on_key(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        say(&self.log, format_args!("app key {}", told(key)));
    }

    fn on_paste(&mut self, _ui: &mut Ui<Self>, text: &str) -> bool {
        say(&self.log, format_args!("paste {text}"));
        self.takes
    }
}

struct Probe {
    id: usize,
    bits: u32,
    selection: String,
}

impl Styled for Probe {}

impl Widget<Desk> for Probe {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Desk>, _canvas: &mut Canvas<'_>) {}

    fn flags(&self) -> Flags {
        Flags { focusable: true, ..Flags::default() }
    }

    fn key(&mut self, cx: &mut Cx<'_, Desk, ()>, key: &KeyEvent) -> bool {
        say(&cx.app.log, format_args!("key {} {}", self.id, told(key)));
        self.bits & 1 != 0
    }

    fn selected_text<'a>(&'a self, _view: &View<'a, Desk>) -> Option<Cow<'a, str>> {
        (self.bits & 2 != 0).then_some(Cow::Borrowed(self.selection.as_str()))
    }

    fn select_all(&mut self, cx: &mut Cx<'_, Desk, ()>) -> bool {
        say(&cx.app.log, format_args!("all {}", self.id));
        self.bits & 4 != 0
    }
}

/// An input as far as pastes go.
struct Field(Rc<RefCell<String>>);

impl Styled for Field {}

impl Widget<Desk> for Field {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Desk>, _canvas: &mut Canvas<'_>) {}

    fn flags(&self) -> Flags {
        Flags { focusable: true, ..Flags::default() }
    }

    fn paste(&mut self, _cx: &mut Cx<'_, Desk, ()>, text: &str) -> bool {
        self.0.borrow_mut().push_str(text);
        true
    }
}

fn id(l: &mut Line) -> usize {
    l.int() as usize
}

fn chosen(tool: Option<Tool>) -> String {
    tool.map_or("-".into(), |(name, args)| format!("{name} {}", args.join(" ")))
}

fn port(script: &Script) -> Reply {
    let mut app = Desk::default();
    let mut ui: Ui<Desk> = Ui::new(20, 10);
    ui.set_theme(Theme::NIGHT);
    let mut terminal: Option<HeadlessHandle> = None;
    let mut ids: Vec<WidgetId> = Vec::new();
    let mut fields = BTreeMap::new();
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        match l.verb() {
            "tool" => {
                let platform = if l.int() != 0 { Platform::MacOs } else { Platform::Linux };
                let (wayland, display, has) = (l.int() == 2, l.int() == 2, l.int());
                let has = |name: &str| {
                    PROGRAMS.iter().position(|&p| p == name).is_some_and(|at| has & 1 << at != 0)
                };
                reply.push(chosen(copy_tool(platform, wayland, display, has)).into_bytes());
                reply.push(chosen(read_tool(platform, wayland, display, has)).into_bytes());
            }
            "osc" => {
                let mut bytes = Vec::new();
                osc52(&mut bytes, l.text().as_bytes());
                reply.push(bytes);
            }
            "new" => {
                let headless = HeadlessTerminal::new(Size { w: 20, h: 10 }).expect("a terminal");
                terminal = Some(headless.handle());
                ui.connect(headless).expect("connects");
                let log = app.log.clone();
                ui.set_clipboard(move |text| say(&log, format_args!("copied {text}")), || None);
                ids.push(ui.root(Container::column()).raw());
            }
            "probe" => {
                let (n, bits) = (id(&mut l), l.int() as u32);
                assert_eq!(n, ids.len());
                let probe = Probe { id: n, bits, selection: format!("of {n} é") };
                let added = ui.add(ids[0], probe).raw();
                ui.style_mut(added).expect("just added").height = Some(1);
                ids.push(added);
            }
            "field" => {
                let n = id(&mut l);
                assert_eq!(n, ids.len());
                let text = Rc::new(RefCell::new(String::new()));
                fields.insert(n, text.clone());
                ids.push(ui.add(ids[0], Field(text)).raw());
            }
            "focus" => match l.int() {
                -1 => ui.blur(),
                n => ui.focus(ids[n as usize]),
            },
            "into" => ui.paste_into_inputs(l.int() != 0),
            "takes" => app.takes = l.int() != 0,
            "copy" => ui.copy_silently(l.text()),
            "input" => terminal.as_ref().expect("new comes first").input(l.text().as_bytes()),
            "frame" => {
                ui.turn(&mut app);
                ui.drain();
                for (n, text) in &fields {
                    let text = std::mem::take(&mut *text.borrow_mut());
                    if !text.is_empty() {
                        say(&app.log, format_args!("field {n} {text}"));
                    }
                }
                reply.push(std::mem::take(&mut *app.log.borrow_mut()).into_bytes());
            }
            verb => panic!("unknown verb {verb}"),
        }
    }
    reply
}

fn text(rng: &mut Rng, most: i32) -> String {
    const PIECES: &[&str] = &["a", "y", " ", "é", "世", "🙂", "Z", "9", "+", "/"];
    (0..rng.below(most + 1)).map(|_| *rng.pick(PIECES)).collect()
}

#[test]
fn tools_and_sequences_are_the_csharp_ones() {
    let mut script = Script::new("clipboard");
    for platform in 0..2 {
        for wayland in 0..3 {
            for display in 0..3 {
                for has in 0..64 {
                    script.push(format!("tool {platform} {wayland} {display} {has}"));
                }
            }
        }
    }
    let mut rng = Rng::new(0x0520);
    for _ in 0..3000 {
        let text = text(&mut rng, 12);
        script.push(format!("osc {}", Script::quote(&text)));
    }
    let want = Oracle::start().ask(&script);
    assert_replies(&script, &want, &port(&script));
}

#[test]
fn copy_select_all_and_paste_go_where_the_csharp_ones_go() {
    const KEYS: &[&str] = &[
        "\x03",
        "\x01",
        "\x1b[99;5u",
        "\x1b[97;5u",
        "\x1b[67;6u",
        "\x1b[65;6u",
        "\x1b[99;3u",
        "\x1b[99;5:3u",
        "\x1b[99u",
        "a",
        "c",
        "x",
    ];
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(0xc0b1);
    for _ in 0..1500 {
        let mut script = Script::new("clipboard");
        script.push("new");
        let count = rng.range(1, 6) as usize;
        // which of them are inputs, which only hear pastes here
        let mut field = vec![false; count + 1];
        for (n, is_field) in field.iter_mut().enumerate().skip(1) {
            *is_field = rng.one_in(3);
            if *is_field {
                script.push(format!("field {n}"));
            } else {
                script.push(format!("probe {n} {}", rng.below(8)));
            }
        }
        script.push("frame");
        let (mut focus, mut into, mut takes) = (0, false, false);
        script.push("focus -1");
        for _ in 0..30 {
            match rng.below(10) {
                0 => {
                    focus = rng.below(count as i32 + 1) as usize;
                    let at = if focus == 0 { -1 } else { focus as i32 };
                    script.push(format!("focus {at}"));
                }
                1 => {
                    into = rng.one_in(2);
                    script.push(format!("into {}", u8::from(into)));
                }
                2 => {
                    takes = rng.one_in(3);
                    script.push(format!("takes {}", u8::from(takes)));
                }
                3 => script.push(format!("copy {}", Script::quote(&text(&mut rng, 3)))),
                // refused, it would be typed into the input
                4 | 5 if !field[focus] || into || takes => {
                    // a paste nobody takes is typed, where the C# makes two keys of a
                    // character past U+FFFF (parity/DIVERGENCES.md); the C# input also trims
                    // the end of what it is given, which is its own business
                    let typed = text(&mut rng, 4).replace('🙂', "ß");
                    let typed = typed.trim_end();
                    let pasted = format!("\x1b[200~{typed}\x1b[201~");
                    script.push(format!("input {}", Script::quote(&pasted)));
                    script.push("frame");
                }
                // an input takes keys of its own, which is its business
                _ if !field[focus] => {
                    let keys: String = (0..rng.range(1, 4)).map(|_| *rng.pick(KEYS)).collect();
                    script.push(format!("input {}", Script::quote(&keys)));
                    script.push("frame");
                }
                _ => {}
            }
        }
        script.push("frame");
        let want = oracle.ask(&script);
        assert_replies(&script, &want, &port(&script));
    }
}
