//! Held keys and their releases, over a terminal that is typed into.

use super::*;
use crate::terminal::{HeadlessHandle, HeadlessTerminal, Key, KeyEvent, KeyKind};

#[derive(Default)]
struct Heard {
    pressed: Vec<KeyEvent>,
    released: Vec<KeyEvent>,
    passed_on: Vec<KeyEvent>,
}

impl App for Heard {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: ()) {}

    fn on_key_release(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.passed_on.push(*key);
    }
}

/// Uses every press and passes every release on.
struct Sink;

impl Widget<Heard> for Sink {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, ..Flags::default() }
    }

    fn paint(&mut self, _view: &View<'_, Heard>, _canvas: &mut Canvas<'_>) {}

    fn key(&mut self, cx: &mut Cx<'_, Heard, ()>, key: &KeyEvent) -> bool {
        cx.app.pressed.push(*key);
        true
    }

    fn key_release(&mut self, cx: &mut Cx<'_, Heard, ()>, key: &KeyEvent) -> bool {
        cx.app.released.push(*key);
        false
    }
}

struct Typed {
    ui: Ui<Heard>,
    app: Heard,
    term: HeadlessHandle,
    sink: WidgetId,
    written: String,
}

impl Typed {
    fn new() -> Typed {
        let mut ui = Ui::new(20, 5);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let terminal = HeadlessTerminal::new(Size { w: 20, h: 5 }).unwrap();
        let term = terminal.handle();
        let sink = ui.root(Sink).into();
        ui.focus(sink);
        ui.connect(terminal).unwrap();
        Typed { ui, app: Heard::default(), term, sink, written: String::new() }
    }

    /// One whose terminal was asked for releases and said yes.
    fn holding() -> Typed {
        let mut t = Typed::new();
        t.ui.key_releases(true);
        t.typed("\x1b[?31u");
        t
    }

    fn frame(&mut self) {
        self.ui.turn(&mut self.app);
    }

    fn typed(&mut self, bytes: &str) {
        self.term.input(bytes.as_bytes());
        self.frame();
    }

    /// All written so far.
    fn output(&mut self) -> &str {
        self.ui.drain();
        self.written += &String::from_utf8_lossy(&self.term.take_output());
        &self.written
    }

    fn keys(&self) -> &crate::core::keyboard::KeyboardState {
        self.ui.keys()
    }
}

#[test]
fn key_releases_push_the_flags_and_turn_on_focus_reports() {
    let mut t = Typed::new();
    t.ui.key_releases(true);
    // nothing before the first frame: the terminal keeps the flags of each screen apart
    assert!(!t.output().contains("\x1b[>31u"));
    t.frame();
    for sequence in ["\x1b[>31u", "\x1b[?1004h", "\x1b[?u"] {
        assert!(t.output().contains(sequence), "{sequence:?}");
    }
    t.ui.kitty_keyboard(true); // covered already
    assert!(!t.output().contains("\x1b[="));
    t.ui.key_releases(false); // back to modifiers, in place
    assert!(t.output().contains("\x1b[=1;1u\x1b[?1004l"));
}

#[test]
fn a_terminal_entered_again_is_asked_again_and_lets_go_of_what_was_held() {
    let mut t = Typed::holding();
    t.typed("\x1b[119u");
    let before = t.output().len();
    t.ui.reattach();
    assert!(!t.keys().any_down());
    t.frame();
    assert!(t.output()[before..].contains("\x1b[>31u\x1b[?1004h\x1b[?u"));
    assert_eq!(t.app.released.len(), 1);
    assert_eq!((t.app.released[0].ch, t.app.released[0].kind), ('w', KeyKind::Release));
    assert_eq!(t.app.passed_on, t.app.released);
}

#[test]
fn an_external_program_lets_go_of_what_was_held() {
    let mut t = Typed::holding();
    t.typed("\x1b[119u\x1b[100u");
    t.ui.run_external(&mut std::process::Command::new("true"), false);
    assert!(!t.keys().any_down());
    t.frame();
    assert_eq!(t.app.released.iter().map(|k| k.ch).collect::<String>(), "wd");
}

#[test]
fn held_keys_follow_press_and_release() {
    let mut t = Typed::holding();
    t.typed("\x1b[119u\x1b[100u");
    assert!(t.ui.key_releases_available());
    assert!(t.keys().is_char_down('w') && t.keys().is_char_down('D'));
    t.frame(); // nothing new: still held
    assert!(t.keys().is_char_down('w'));
    t.typed("\x1b[119;1:3u");
    assert!(!t.keys().is_char_down('w') && t.keys().is_char_down('d'));
    assert_eq!(t.app.pressed.len(), 2); // releases never reach the handler of presses
    assert_eq!(t.app.released.len(), 1);
    assert_eq!(t.app.passed_on.len(), 1);
}

#[test]
fn a_release_of_a_key_not_held_is_heard_by_nobody() {
    let mut t = Typed::holding();
    t.typed("\x1b[119;1:3u");
    assert!(t.app.released.is_empty() && t.app.passed_on.is_empty());
}

#[test]
fn a_disabled_widget_still_hears_releases() {
    let mut t = Typed::holding();
    t.typed("\x1b[119u");
    t.ui.set_enabled(t.sink, false); // takes the keyboard, which can be given back
    t.ui.focus(t.sink);
    t.typed("\x1b[119;1:3u");
    assert_eq!(t.app.released.len(), 1);
}

#[test]
fn shift_up_first_still_releases_the_letter() {
    let mut t = Typed::holding();
    t.typed("\x1b[57441;2u\x1b[97:65;2;65u");
    assert!(t.keys().is_char_down('a') && t.keys().shift());
    t.typed("\x1b[57441;2:3u\x1b[97;1:3u");
    assert!(!t.keys().any_down() && !t.keys().shift());
}

#[test]
fn ctrl_space_and_shift_space_are_the_space_key() {
    for (down, up) in [
        ("\x1b[57442;5u\x1b[32;5u", "\x1b[57442;5:3u\x1b[32;1:3u"),
        ("\x1b[57441;2u\x1b[32;2u", "\x1b[57441;2:3u\x1b[32;1:3u"),
    ] {
        let mut t = Typed::holding();
        t.typed(down);
        assert!(t.keys().is_down(Key::Space) && t.keys().is_char_down(' '));
        assert!(t.keys().ctrl() || t.keys().shift());
        t.typed(up);
        assert!(!t.keys().any_down());
    }
}

#[test]
fn losing_the_focus_releases_everything() {
    let mut t = Typed::holding();
    t.typed("\x1b[1;1A\x1b[32u");
    assert_eq!(t.keys().count(), 2);
    t.typed("\x1b[O");
    assert!(!t.keys().any_down());
    assert_eq!(t.app.released.len(), 2);
}

#[test]
fn without_the_protocol_keys_are_down_for_one_frame() {
    let mut t = Typed::new();
    t.ui.key_releases(true); // asked, never answered
    t.typed("w");
    assert!(!t.ui.key_releases_available());
    assert!(t.keys().is_char_down('w'));
    t.frame();
    assert!(!t.keys().is_char_down('w'));
}

#[test]
fn repeats_arrive_as_keys() {
    let mut t = Typed::holding();
    t.typed("\x1b[106u\x1b[106;1:2u\x1b[106;1:2u");
    let kinds: Vec<_> = t.app.pressed.iter().map(|k| k.kind).collect();
    assert_eq!(kinds, [KeyKind::Press, KeyKind::Repeat, KeyKind::Repeat]);
    assert_eq!(t.keys().count(), 1);
}

#[test]
fn a_tap_within_one_frame_is_down_for_that_frame() {
    let mut t = Typed::holding();
    t.typed("\x1b[104u\x1b[104;1:3u\x1b[106u");
    assert!(t.keys().is_char_down('h')); // whatever asks this frame sees the tap
    assert_eq!(t.app.released.len(), 1);
    t.frame();
    assert!(!t.keys().is_char_down('h'));
    assert!(t.keys().is_char_down('j'));
}

#[test]
fn a_tap_and_a_press_in_one_batch_stay_held() {
    let mut t = Typed::holding();
    t.typed("\x1b[104u\x1b[104;1:3u\x1b[104u");
    t.frame();
    assert!(t.keys().is_char_down('h'));
}

#[test]
fn focus_lost_lets_go_of_the_keys_before_it_and_keeps_those_after() {
    let mut t = Typed::holding();
    t.typed("\x1b[119u\x1b[O");
    assert!(!t.keys().any_down());
    assert_eq!(t.app.released.len(), 1);

    t.typed("\x1b[119u\x1b[O\x1b[100u");
    assert!(!t.keys().is_char_down('w') && t.keys().is_char_down('d'));
    assert_eq!(t.app.released.len(), 2);
    t.frame();
    assert!(t.keys().is_char_down('d'));

    // twice in one batch: all before the second loss goes with it
    t.typed("\x1b[97u\x1b[O\x1b[98u\x1b[O\x1b[99u");
    assert_eq!(t.keys().count(), 1);
    assert!(t.keys().is_char_down('c'));
}

#[test]
fn another_terminal_has_to_confirm_releases_again() {
    let silent = |t: &mut Typed| {
        t.frame();
        assert!(!t.ui.key_releases_available());
        t.typed("w");
        t.frame();
        assert!(!t.keys().any_down(), "held for one frame only");
    };
    let mut t = Typed::holding();
    t.ui.reattach();
    silent(&mut t);
    t.typed("\x1b[?31u");
    assert!(t.ui.key_releases_available());

    // one that says it reports none
    let mut t = Typed::holding();
    t.ui.reattach();
    t.typed("\x1b[?0u");
    silent(&mut t);

    let mut t = Typed::holding();
    t.typed("\x1b[119u");
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 5 }).unwrap();
    t.term = terminal.handle();
    t.ui.connect(terminal).unwrap();
    assert!(!t.keys().any_down());
    silent(&mut t);
    assert_eq!(t.app.released.first().map(|key| key.ch), Some('w'));
}
