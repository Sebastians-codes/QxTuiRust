//! Corners of the frame loop: what is left over, what is late, and what is done with.

use std::time::Instant;

use super::*;
use crate::terminal::{HeadlessHandle, HeadlessTerminal, KeyEvent, MouseEvent};

#[derive(Default)]
struct Typist {
    keys: String,
    said: u32,
    title: String,
    /// Types the next key as soon as the last one has been heard, this many times.
    more: Option<(HeadlessHandle, u32)>,
}

impl App for Typist {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {
        self.said += 1;
        self.title = format!("said {}", self.said);
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        self.keys.push(key.ch);
        match &mut self.more {
            Some((_, 0)) => ui.quit(),
            Some((term, left)) => {
                *left -= 1;
                term.input(b"a");
            }
            None if key.ch == 'q' => ui.quit(),
            None => {}
        }
    }
}

/// Speaks up each time its size changes.
struct Sayer;

impl Widget<Typist> for Sayer {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, captures_mouse: true, ..Flags::default() }
    }

    fn mouse(&mut self, _cx: &mut Cx<'_, Typist, ()>, _event: &MouseEvent) -> bool {
        true
    }

    fn paint(&mut self, _view: &View<'_, Typist>, _canvas: &mut Canvas<'_>) {}

    fn resized(&mut self, cx: &mut Cx<'_, Typist, ()>, _from: Rect, _to: Rect) {
        cx.ui.emit(());
    }
}

fn terminal() -> (HeadlessTerminal, HeadlessHandle) {
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 4 }).unwrap();
    let handle = terminal.handle();
    (terminal, handle)
}

fn written(ui: &Ui<Typist>, term: &HeadlessHandle) -> String {
    ui.drain();
    String::from_utf8_lossy(&term.take_output()).into_owned()
}

#[test]
fn input_that_follows_at_once_is_not_held_back_by_the_frame_rate() {
    let (mut ui, mut app) = (Ui::new(20, 4), Typist::default());
    ui.root(Label::new("x"));
    let (terminal, term) = terminal();
    ui.connect(terminal).unwrap();
    term.input(b"a");
    app.more = Some((term, 60));
    let started = Instant::now();
    ui.run(&mut app);
    assert_eq!(app.keys.len(), 61);
    // sixty frames at sixty a second would be a second
    assert!(started.elapsed() < Duration::from_millis(500), "{:?}", started.elapsed());
}

#[test]
fn keys_left_behind_a_mouse_event_do_not_wait_for_more_input() {
    let (mut ui, mut app) = (Ui::new(20, 4), Typist::default());
    ui.root(Label::new("x"));
    let (terminal, term) = terminal();
    ui.connect(terminal).unwrap();
    ui.turn(&mut app);
    term.input(b"\x1b[<0;1;1M\x1b[200~ab\x1b[201~");
    ui.turn(&mut app);
    assert_eq!(app.keys, "");
    assert_eq!(ui.sleep_limit(), Some(Duration::ZERO));
    ui.turn(&mut app);
    assert_eq!(app.keys, "ab");
}

#[test]
fn nothing_behind_a_quit_is_handed_out() {
    let (mut ui, mut app) = (Ui::new(20, 4), Typist::default());
    ui.root(Label::new("x"));
    let (terminal, term) = terminal();
    ui.connect(terminal).unwrap();
    term.input(b"aqbc\x1b[<0;1;1M");
    ui.turn(&mut app);
    assert_eq!(app.keys, "aq");
    assert_eq!(ui.store.pressed, None);
}

#[test]
fn a_terminal_taken_over_after_a_frame_gets_the_screen() {
    let (mut ui, mut app) = (Ui::new(20, 4), Typist::default());
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.root(Label::new("hello"));
    ui.frame(&mut app, &mut Vec::new());
    let (terminal, term) = terminal();
    ui.connect(terminal).unwrap();
    ui.turn(&mut app);
    assert!(written(&ui, &term).contains("hello"));
}

#[test]
fn what_the_last_update_of_a_frame_changes_is_shown_without_a_poll() {
    let (mut ui, mut app) = (Ui::new(20, 4), Typist::default());
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.live_poll = false;
    let root = ui.root(Container::column());
    ui.add(root, LiveLabel::new(|a: &Typist, out| out.push_str(&a.title)));
    let sayer = ui.add(root, Sayer);
    ui.on(sayer, |()| Some(()));
    let (terminal, term) = terminal();
    ui.connect(terminal).unwrap();
    while ui.sleep_limit() == Some(Duration::ZERO) {
        ui.turn(&mut app);
    }
    let _ = written(&ui, &term);
    ui.style_mut(sayer).unwrap().height = Some(2);
    let said = app.said;
    ui.turn(&mut app);
    assert!(app.said > said);
    assert_eq!(ui.sleep_limit(), Some(Duration::ZERO));
    ui.turn(&mut app);
    // only the digit is new on the screen
    assert!(written(&ui, &term).contains(&app.said.to_string()));
}

#[test]
fn a_terminal_entered_again_holds_no_widget_down_or_under_the_pointer() {
    let (mut ui, mut app) = (Ui::new(20, 4), Typist::default());
    ui.root(Sayer);
    let (terminal, term) = terminal();
    ui.connect(terminal).unwrap();
    ui.turn(&mut app);
    term.input(b"\x1b[<35;1;1M\x1b[<0;1;1M");
    ui.turn(&mut app);
    assert!(ui.store.pressed.is_some() && ui.store.hovered.is_some());
    ui.reattach();
    assert!(ui.store.pressed.is_none() && ui.store.hovered.is_none());
}
