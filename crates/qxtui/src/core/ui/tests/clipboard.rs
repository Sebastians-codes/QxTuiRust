//! Copying a widget's selection, reading the clipboard, and pastes into the focused input.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::geom::Size;
use crate::terminal::{HeadlessHandle, HeadlessTerminal, KeyEvent};

#[derive(Default)]
struct Board {
    /// Keys nothing took.
    unhandled: Vec<char>,
    /// Pastes the app kept.
    kept: Vec<String>,
    /// Pastes the app offers the focused input first.
    offers: bool,
    seen: Vec<String>,
}

impl App for Board {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

    fn on_key(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.unhandled.push(key.ch);
    }

    fn on_paste(&mut self, ui: &mut Ui<Self>, text: &str) -> bool {
        self.seen.push(format!("paste {text}"));
        if self.offers && !ui.paste_into_focused(self, text) {
            self.kept.push(text.into());
        }
        self.offers
    }

    fn mouse_preview(&mut self, _ui: &mut Ui<Self>, event: &MouseEvent) -> bool {
        self.seen.push(format!("pointer {},{}", event.x, event.y));
        true
    }
}

#[derive(Default)]
struct Selectable {
    selection: Option<String>,
    selected_all: usize,
    handles_ctrl_c: bool,
    /// What was pasted into it, when it takes pastes.
    field: Option<String>,
}

impl Styled for Selectable {}

impl Widget<Board> for Selectable {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Board>, _canvas: &mut Canvas<'_>) {}

    fn flags(&self) -> Flags {
        Flags { focusable: true, ..Flags::default() }
    }

    fn key(&mut self, _cx: &mut Cx<'_, Board, ()>, key: &KeyEvent) -> bool {
        self.handles_ctrl_c && key.ch == '\u{3}'
    }

    fn selected_text<'a>(&'a self, _view: &View<'a, Board>) -> Option<Cow<'a, str>> {
        self.selection.as_deref().map(Cow::Borrowed)
    }

    fn select_all(&mut self, _cx: &mut Cx<'_, Board, ()>) -> bool {
        self.selected_all += 1;
        self.selection = Some("everything".into());
        true
    }

    fn paste(&mut self, _cx: &mut Cx<'_, Board, ()>, text: &str) -> bool {
        self.field.as_mut().map(|field| field.push_str(text)).is_some()
    }
}

struct Rig {
    ui: Ui<Board>,
    app: Board,
    probe: Id<Selectable>,
    copied: Rc<RefCell<Vec<String>>>,
    terminal: HeadlessHandle,
}

impl Rig {
    fn new(probe: Selectable) -> Self {
        let mut rig = Self::bare(probe);
        let into = rig.copied.clone();
        rig.ui.set_clipboard(
            move |text| into.borrow_mut().push(text.into()),
            || Some("from host".into()),
        );
        rig
    }

    /// One whose clipboard is the terminal's alone.
    fn bare(probe: Selectable) -> Self {
        let mut ui = Ui::new(40, 10);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let probe = ui.root(probe);
        ui.focus(probe);
        let headless = HeadlessTerminal::new(Size { w: 40, h: 10 }).unwrap();
        let terminal = headless.handle();
        ui.connect(headless).unwrap();
        let mut rig = Self { ui, app: Board::default(), probe, copied: Rc::default(), terminal };
        rig.turn(b"");
        rig.output();
        rig
    }

    fn turn(&mut self, input: &[u8]) {
        self.terminal.input(input);
        self.ui.turn(&mut self.app);
    }

    fn output(&mut self) -> String {
        self.ui.drain();
        String::from_utf8(self.terminal.take_output()).unwrap()
    }

    fn probe(&mut self) -> &mut Selectable {
        self.ui.get_mut(self.probe).unwrap()
    }
}

fn selecting(text: &str) -> Selectable {
    Selectable { selection: Some(text.into()), ..Selectable::default() }
}

#[test]
fn ctrl_c_copies_the_focused_widgets_selection_and_is_consumed() {
    let mut rig = Rig::new(selecting("selected text"));
    rig.turn(b"\x03");
    assert_eq!(*rig.copied.borrow(), ["selected text"]);
    assert_eq!(rig.app.unhandled, []);
}

#[test]
fn ctrl_c_as_the_kitty_protocol_sends_it_copies_too() {
    for key in [b"\x1b[99;5u", b"\x1b[99;6u"] {
        let mut rig = Rig::new(selecting("beta"));
        rig.turn(key);
        assert_eq!(*rig.copied.borrow(), ["beta"]);
    }
}

#[test]
fn ctrl_c_with_nothing_selected_reaches_the_app() {
    // apps read Ctrl+C as "interrupt": it must survive when there is nothing to copy
    for probe in [Selectable::default(), selecting("")] {
        let mut rig = Rig::new(probe);
        rig.turn(b"\x03");
        assert_eq!(*rig.copied.borrow(), Vec::<String>::new());
        assert_eq!(rig.app.unhandled, ['\u{3}']);
    }
}

#[test]
fn a_widget_that_handles_ctrl_c_itself_wins() {
    let mut rig = Rig::new(Selectable { handles_ctrl_c: true, ..selecting("x") });
    rig.turn(b"\x03");
    assert_eq!(*rig.copied.borrow(), Vec::<String>::new());
    assert_eq!(rig.app.unhandled, []);
}

#[test]
fn ctrl_a_asks_the_focused_widget_to_select_all() {
    let mut rig = Rig::new(Selectable::default());
    rig.turn(b"\x01");
    assert_eq!(rig.probe().selected_all, 1);
    assert_eq!(rig.app.unhandled, []);

    rig.ui.blur();
    rig.turn(b"\x01");
    assert_eq!(rig.probe().selected_all, 1);
    assert_eq!(rig.app.unhandled, ['\u{1}']);
}

#[test]
fn copying_and_reading_go_to_the_hosts_clipboard() {
    let mut rig = Rig::new(Selectable::default());
    rig.ui.copy("abc");
    rig.ui.copy("");
    assert_eq!(*rig.copied.borrow(), ["abc"]);
    assert_eq!(rig.ui.read_clipboard().as_deref(), Some("from host"));
    rig.turn(b"");
    assert!(!rig.output().contains("\x1b]52"), "the host's clipboard is not the terminal's");
}

#[test]
fn without_a_host_a_copy_goes_to_the_terminal_between_frames() {
    let mut rig = Rig::bare(selecting("hi"));
    rig.turn(b"\x03");
    // the frame after it shows the toast that says so
    assert!(rig.output().starts_with("\x1b]52;c;aGk=\x07"));
    assert_eq!(rig.ui.read_clipboard(), None);
    rig.turn(b"");
    assert!(!rig.output().contains("\x1b]52"));

    // and ahead of the cells, for a host that takes frames itself
    let mut ui: Ui<Board> = Ui::new(4, 1);
    let mut out = Vec::new();
    ui.copy("hi");
    ui.frame(&mut Board::default(), &mut out);
    assert!(out.starts_with(b"\x1b]52;c;aGk=\x07"));
}

fn field() -> Selectable {
    Selectable { field: Some(String::new()), ..Selectable::default() }
}

#[test]
fn a_bracketed_paste_goes_whole_into_the_focused_input() {
    let mut rig = Rig::new(field());
    rig.ui.paste_into_inputs(true);
    assert_eq!(rig.output(), "\x1b[?2004h");
    rig.turn(b"\x1b[200~https://example.com/r.git\n\x1b[201~");
    assert_eq!(rig.probe().field.as_deref(), Some("https://example.com/r.git\n"));
    assert_eq!(rig.app.unhandled, [], "the newline pressed nothing");

    rig.ui.paste_into_inputs(false);
    assert_eq!(rig.output(), "\x1b[?2004l");
    rig.turn(b"\x1b[200~ab\x1b[201~");
    assert_eq!(rig.app.unhandled, ['a', 'b'], "a paste nobody takes is typed");
}

#[test]
fn an_app_that_asked_for_pastes_keeps_them_when_inputs_no_longer_do() {
    let mut rig = Rig::new(field());
    rig.ui.paste_into_inputs(false);
    assert_eq!(rig.output(), "");
    rig.ui.ask_mode(b"\x1b[?2004h");
    rig.ui.paste_into_inputs(true);
    rig.ui.paste_into_inputs(false);
    assert_eq!(rig.output(), "\x1b[?2004h");
}

#[test]
fn a_paste_no_input_takes_is_typed() {
    let mut rig = Rig::new(Selectable::default());
    rig.ui.paste_into_inputs(true);
    rig.turn(b"\x1b[200~ab\x1b[201~");
    assert_eq!(rig.app.unhandled, ['a', 'b']);
}

#[test]
fn an_apps_own_paste_handler_can_send_pastes_to_the_input_first() {
    let mut rig = Rig::new(Selectable::default());
    rig.app.offers = true;
    rig.turn(b"\x1b[200~to the app\x1b[201~");
    assert_eq!(rig.app.kept, ["to the app"]);

    rig.probe().field = Some(String::new());
    rig.turn(b"\x1b[200~into the field\x1b[201~");
    assert_eq!(rig.probe().field.as_deref(), Some("into the field"));
    assert_eq!(rig.app.kept, ["to the app"]);
}

#[test]
fn a_paste_and_the_pointer_reports_around_it_arrive_in_their_order() {
    // a drop: the pointer report says where, then the paste says what; read in one go
    let mut rig = Rig::new(Selectable::default());
    rig.app.offers = true;
    rig.turn(b"\x1b[200~first\x1b[201~\x1b[<35;5;3M\x1b[200~/tmp/a.png\x1b[201~\x1b[<35;9;4M");
    assert_eq!(rig.app.seen, ["paste first", "pointer 4,2", "paste /tmp/a.png", "pointer 8,3"]);
}

#[test]
fn a_mode_asked_for_before_the_terminal_is_there_is_asked_for_then() {
    let mut ui: Ui<Board> = Ui::new(4, 1);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.paste_into_inputs(true);
    let headless = HeadlessTerminal::new(Size { w: 4, h: 1 }).unwrap();
    let terminal = headless.handle();
    ui.connect(headless).unwrap();
    ui.drain();
    let written = terminal.take_output();
    assert!(written.windows(8).any(|w| w == b"\x1b[?2004h"));
}
