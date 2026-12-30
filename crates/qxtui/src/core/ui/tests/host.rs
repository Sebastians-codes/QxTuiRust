//! The `Ui` over a terminal: handing it on and back, and a writer that is busy.

use std::io::{self, Write};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use super::*;
use crate::core::canvas::Canvas;
use crate::core::{Styled, View, Widget};
use crate::geom::Size;
use crate::render::TextStyle;
use crate::terminal::{HeadlessTerminal, Terminal, Waker};
use crate::widgets::{Segments, Split, TextField};

const PASTE_ON: &[u8] = b"\x1b[?2004h";

#[derive(Default)]
struct Seen {
    calls: Vec<String>,
    /// Writes begun by a thread other than the one that made the terminal.
    entered: usize,
    shut: bool,
}

#[derive(Clone, Default)]
struct Shared(Arc<(Mutex<Seen>, Condvar)>);

impl Shared {
    fn with<R>(&self, f: impl FnOnce(&mut Seen) -> R) -> R {
        let answer = f(&mut self.0.0.lock().unwrap());
        self.0.1.notify_all();
        answer
    }

    fn call(&self, what: &str) {
        self.with(|seen| seen.calls.push(what.into()));
    }

    fn take(&self) -> Vec<String> {
        self.with(|seen| std::mem::take(&mut seen.calls))
    }

    /// Waits for `done` to hold, at most five seconds.
    fn until(&self, mut done: impl FnMut(&Seen) -> bool) {
        let (lock, changed) = &*self.0;
        let limit = Duration::from_secs(5);
        let seen = lock.lock().unwrap();
        let (_seen, late) = changed.wait_timeout_while(seen, limit, |seen| !done(seen)).unwrap();
        assert!(!late.timed_out(), "it did not happen");
    }
}

/// Writes down every call, and can hold the writer thread inside a write.
struct Recording {
    seen: Shared,
    local: bool,
    /// For the waiting and waking only.
    inner: HeadlessTerminal,
}

impl Terminal for Recording {
    fn size(&self) -> Size {
        Size { w: 30, h: 6 }
    }

    fn enter(&mut self) -> io::Result<()> {
        self.seen.call("enter");
        Ok(())
    }

    fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
        self.seen.call(if keep_screen { "exit keep" } else { "exit" });
        Ok(())
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        Box::new(Gated(self.seen.clone()))
    }

    fn is_local(&self) -> bool {
        self.local
    }

    fn read(&mut self, _into: &mut [u8]) -> usize {
        0
    }

    fn wait(&mut self, limit: Option<Duration>) {
        self.inner.wait(limit);
    }

    fn waker(&self) -> Waker {
        self.inner.waker()
    }

    fn take_resize(&mut self) -> bool {
        false
    }

    fn resize_pending(&self) -> bool {
        false
    }

    fn suspend(&mut self) {
        self.seen.call("suspend");
    }

    fn resume(&mut self) {
        self.seen.call("resume");
    }
}

struct Gated(Shared);

impl Write for Gated {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.with(|seen| seen.entered += 1);
        let until = Instant::now() + Duration::from_secs(5);
        while self.0.with(|seen| seen.shut) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.0.with(|seen| seen.calls.push(format!("write:{text}")));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An app showing `app.title` over a line that never changes, after its first frame.
fn connected() -> (Bench, Shared) {
    let (b, seen, _) = labelled();
    (b, seen)
}

/// [`connected`], with the label that shows the title.
fn labelled() -> (Bench, Shared, WidgetId) {
    let mut b = Bench::new(30, 6);
    b.app.title = "one".into();
    let seen = Shared::default();
    let root = b.ui.root(Container::column());
    let title = b.ui.add(root, LiveLabel::new(|app: &Mine, out| out.push_str(&app.title)));
    b.ui.add(root, Label::new("steady"));
    let inner = HeadlessTerminal::new(Size { w: 30, h: 6 }).unwrap();
    let terminal = Recording { seen: seen.clone(), local: false, inner };
    b.ui.connect(terminal).unwrap();
    b.turn();
    (b, seen, title.raw())
}

impl Bench {
    fn turn(&mut self) {
        self.ui.turn(&mut self.app);
    }

    fn say(&mut self, text: &str) {
        self.app.title = text.into();
        self.turn();
    }
}

/// The writes among `calls`, without what only marks a frame's ends.
fn written(calls: &[String]) -> String {
    calls.iter().filter_map(|c| c.strip_prefix("write:")).collect()
}

struct Tell(Shared);

impl Drop for Tell {
    fn drop(&mut self) {
        self.0.call("clipboard gone");
    }
}

#[test]
fn the_terminal_is_given_back_before_the_clipboard_is_waited_for() {
    let (mut b, seen) = connected();
    let tell = Tell(seen.clone());
    b.ui.set_clipboard(move |_| _ = &tell, || None);
    b.ui.drain();
    seen.take();
    drop(b);
    let calls = seen.take();
    let at = |what| calls.iter().position(|call| call == what).unwrap();
    assert!(at("exit") < at("clipboard gone"), "{calls:?}");
}

#[test]
fn the_systems_clipboard_is_for_a_local_terminal_and_the_hosts_word_stands() {
    let connect = |ui: &mut Ui<Mine>, local| {
        let inner = HeadlessTerminal::new(Size { w: 30, h: 6 }).unwrap();
        ui.connect(Recording { seen: Shared::default(), local, inner }).unwrap();
    };
    let mut ui: Ui<Mine> = Ui::new(30, 6);
    for local in [false, true, false] {
        connect(&mut ui, local);
        assert_eq!(ui.clipboard.system.is_some(), local);
    }
    ui.set_system_clipboard(None);
    connect(&mut ui, true);
    assert!(ui.clipboard.system.is_none());
}

#[test]
fn an_external_program_has_the_terminal_and_everything_is_repainted_after_it() {
    let (mut b, seen) = connected();
    b.ui.ask_mode(PASTE_ON);
    b.ui.drain();
    seen.take();

    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exit 3"]);
    assert_eq!(b.ui.run_external(&mut command, false), Some(3));
    b.ui.drain();
    let calls = seen.take();
    assert_eq!(calls[..4], ["exit", "suspend", "resume", "enter"]);
    assert_eq!(written(&calls), "\x1b[?2004h");

    b.turn();
    b.ui.drain();
    let out = written(&seen.take());
    assert!(out.contains("one") && out.contains("steady"), "{out:?}");
    b.turn();
    b.ui.drain();
    assert_eq!(seen.take(), Vec::<String>::new(), "idle: nothing to send");
}

#[test]
fn a_program_ended_by_a_signal_is_told_from_one_that_did_not_start() {
    let (mut b, _seen) = connected();
    let mut killed = Command::new("/bin/sh");
    killed.args(["-c", "kill -TERM $$"]);
    assert_eq!(b.ui.run_external(&mut killed, false), Some(143));
    assert_eq!(b.ui.run_external(&mut Command::new("/no/such/program"), false), None);
}

#[test]
fn a_host_that_runs_programs_itself_keeps_the_terminal() {
    let (mut b, seen) = connected();
    b.ui.drain();
    seen.take();
    let asked = Rc::new(RefCell::new(String::new()));
    let kept = asked.clone();
    b.ui.set_runner(move |command| {
        *kept.borrow_mut() = format!("{command:?}");
        Some(7)
    });
    let mut command = Command::new("/bin/editor");
    command.arg("file.txt");
    assert_eq!(b.ui.run_external(&mut command, false), Some(7));
    assert!(asked.borrow().contains("file.txt"));
    assert_eq!(seen.take(), Vec::<String>::new());
}

#[test]
fn reattaching_enters_again_and_repaints_everything() {
    let (mut b, seen) = connected();
    b.ui.ask_mode(PASTE_ON);
    b.ui.drain();
    seen.take();
    b.ui.reattach();
    b.ui.drain();
    let calls = seen.take();
    assert_eq!(calls[0], "enter");
    // the mode again, and whether the terminal there now takes shared cells
    assert_eq!(written(&calls), "\x1b[?2004h\x1bP+q7a656d6573\x1b\\");
    b.turn();
    b.ui.drain();
    let out = written(&seen.take());
    assert!(out.contains("steady"), "{out:?}");
}

#[test]
fn shift_with_the_mouse_is_asked_for_only_when_wanted_and_taken_back_on_every_leaving() {
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 4 }).unwrap();
    let handle = terminal.handle();
    let mut b = Bench::new(20, 4);
    let has = |out: &[u8], what: &[u8]| out.windows(what.len()).position(|w| w == what);
    // asked before there is a terminal
    b.ui.shift_mouse(true);
    b.ui.connect(terminal).unwrap();
    b.ui.drain();
    assert!(has(&handle.take_output(), b"\x1b[>1s").is_some());

    b.ui.run_external(&mut Command::new("true"), true);
    b.ui.drain();
    let out = handle.take_output();
    let (off, on) = (has(&out, b"\x1b[>0s").unwrap(), has(&out, b"\x1b[>1s").unwrap());
    assert!(off < on, "taken back for the other program, then asked again");

    b.ui.shift_mouse(false);
    b.ui.drain();
    assert!(has(&handle.take_output(), b"\x1b[>0s").is_some());
}

struct Linked;

impl Styled for Linked {}

impl Widget<Mine> for Linked {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        canvas.text(0, 0, "here", TextStyle::default());
        canvas.link(0, 0, 4, "https://example.org");
    }
}

#[test]
fn the_pointer_takes_the_shape_of_what_it_is_on_and_is_given_back_on_leaving() {
    let terminal = HeadlessTerminal::new(Size { w: 20, h: 7 }).unwrap();
    let handle = terminal.handle();
    let mut b = Bench::new(20, 7);
    let root = b.ui.root(Container::column());
    let split = b.ui.add(root, Split::new(0.5).grow(1.0));
    Split::panes(&mut b.ui, split, Container::column(), Container::column());
    b.ui.add(root, TextField::new().height(1));
    b.ui.add(root, Linked.height(1));
    let choice = b.ui.add(root, Segments::new(["a", "b"]));
    b.ui.connect(terminal).unwrap();
    // the split hands its panes their sizes a frame after it first has its own
    for _ in 0..2 {
        b.ui.turn(&mut b.app);
    }
    b.ui.drain();
    handle.take_output();

    let line = (0..20).find(|&x| b.ui.screen().row_text(0).chars().nth(x) == Some('│')).unwrap();
    let moved = |b: &mut Bench, x: usize, y: usize| {
        handle.input(format!("\x1b[<35;{};{}M", x + 1, y + 1).as_bytes());
        b.ui.turn(&mut b.app);
        b.ui.drain();
        let out = String::from_utf8_lossy(&handle.take_output()).into_owned();
        out.match_indices("\x1b]22;")
            .map(|(at, lead)| out[at + lead.len()..].split('\x1b').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(moved(&mut b, line, 1), ["ew-resize"]);
    assert_eq!(moved(&mut b, line, 2), [""; 0], "said only when it changes");
    assert_eq!(moved(&mut b, 0, 1), [""]);
    assert_eq!(moved(&mut b, 1, 5), ["pointer"], "a link");
    assert_eq!(moved(&mut b, 0, 1), [""]);
    assert_eq!(moved(&mut b, 1, 6), ["pointer"], "a choice");
    b.ui.get_mut(choice).unwrap().disabled = true;
    assert_eq!(moved(&mut b, 2, 6), [""], "one that can't be changed");
    assert_eq!(moved(&mut b, 3, 4), ["text"]);
    b.ui.run_external(&mut Command::new("true"), true);
    b.ui.turn(&mut b.app);
    b.ui.drain();
    let out = handle.take_output();
    let has = |what: &[u8]| out.windows(what.len()).position(|w| w == what);
    let (off, on) = (has(b"\x1b]22;\x1b\\").unwrap(), has(b"\x1b]22;text\x1b\\").unwrap());
    assert!(off < on, "reset for the other program, then set again");
}

#[test]
fn with_pointer_shapes_the_bytes_are_otherwise_the_same() {
    let written = |shapes: bool| {
        let terminal = HeadlessTerminal::new(Size { w: 20, h: 3 }).unwrap();
        let handle = terminal.handle();
        let mut b = Bench::new(20, 3);
        b.ui.set_pointer_shapes(shapes);
        let root = b.ui.root(Container::column());
        b.ui.add(root, TextField::new().height(1));
        b.ui.add(root, Linked.height(1));
        b.ui.connect(terminal).unwrap();
        b.ui.drain();
        for (x, y) in [(3, 1), (3, 2), (3, 3), (4, 1)] {
            handle.input(format!("\x1b[<35;{x};{y}M").as_bytes());
            b.ui.turn(&mut b.app);
            b.ui.drain();
        }
        String::from_utf8(handle.take_output()).unwrap()
    };
    let (with, without) = (written(true), written(false));
    let mut rest = with.as_str();
    let mut others = String::new();
    let mut shapes = 0;
    while let Some(at) = rest.find("\x1b]22;") {
        others.push_str(&rest[..at]);
        let end = at + rest[at..].find("\x1b\\").unwrap() + 2;
        rest = &rest[end..];
        shapes += 1;
    }
    others.push_str(rest);
    assert!(shapes >= 3, "{shapes}");
    assert_eq!(others, without);
}

/// Holds the writer thread inside the write of a frame showing "two".
fn held(b: &mut Bench, seen: &Shared) {
    b.ui.drain();
    let before = seen.with(|seen| {
        seen.shut = true;
        seen.entered
    });
    b.say("two");
    seen.until(|seen| seen.entered > before);
}

/// Lets the writer go and runs frames until `text` is out; the write that brought it.
fn released(b: &mut Bench, seen: &Shared, text: &str) -> String {
    seen.with(|seen| seen.shut = false);
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        b.turn();
        b.ui.drain();
        let calls = seen.with(|seen| seen.calls.clone());
        if let Some(write) = calls.iter().find(|c| c.contains(text)) {
            return write.clone();
        }
        assert!(Instant::now() < until, "{calls:?}");
    }
}

#[test]
fn a_frame_replaced_behind_a_busy_writer_leaves_no_holes() {
    let (mut b, seen) = connected();
    held(&mut b, &seen);
    b.say("wait");
    // replaces the waiting one: what it changed has to be in this one
    b.say("four");
    let frame = released(&mut b, &seen, "four");
    assert!(!frame.contains("steady"), "a repaint where a change would do: {frame:?}");
}

#[test]
fn a_repaint_owed_by_reattach_survives_its_frame_being_withdrawn() {
    let (mut b, seen) = connected();
    held(&mut b, &seen);
    b.ui.reattach();
    b.turn();
    b.say("six");
    let frame = released(&mut b, &seen, "six");
    assert!(frame.contains("steady"), "only a change: {frame:?}");
}

#[test]
fn a_repaint_owed_behind_an_older_waiting_frame_is_not_lost() {
    let (mut b, seen) = connected();
    held(&mut b, &seen);
    b.say("thr");
    b.ui.reattach();
    b.say("six");
    let frame = released(&mut b, &seen, "six");
    assert!(frame.contains("steady"), "only a change: {frame:?}");
}

/// A test reads what was written right after the drain, however late a loaded machine lets
/// the writer get to it.
#[test]
fn a_drain_on_a_virtual_clock_waits_for_a_writer_slower_than_its_limit() {
    let (mut b, seen) = connected();
    b.ui.drain();
    seen.with(|seen| {
        seen.calls.clear();
        seen.shut = true;
    });
    b.ui.ask_mode(PASTE_ON);
    let theirs = seen.clone();
    let slow = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        theirs.with(|seen| seen.shut = false);
    });
    b.ui.drain();
    assert_eq!(written(&seen.take()).as_bytes(), PASTE_ON);
    slow.join().unwrap();
}

#[test]
fn an_idle_app_sleeps_until_something_wakes_it() {
    let (mut b, _seen) = connected();
    // the label's watch is another matter
    b.ui.live_poll = false;
    b.turn();
    assert_eq!(b.ui.sleep_limit(), None);
    b.ui.after(Duration::from_millis(300), || "later".into());
    assert_eq!(b.ui.sleep_limit(), Some(Duration::from_millis(300)));
}

#[test]
fn run_ends_when_the_app_quits() {
    let (mut b, _seen) = connected();
    b.ui.set_clock(Clock::default());
    let sender = b.ui.sender();
    let poster = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        sender.run(|ui, _| ui.quit());
    });
    b.ui.run(&mut b.app);
    poster.join().unwrap();
}

#[test]
fn the_loop_wakes_for_watched_values_only_while_one_is_on_screen() {
    const POLL: Option<Duration> = Some(Duration::from_millis(250));
    let (mut b, _seen, label) = labelled();
    b.ui.drain();
    b.turn();
    assert_eq!(b.ui.sleep_limit(), POLL);
    b.ui.live_poll = false;
    assert_eq!(b.ui.sleep_limit(), None);
    b.ui.live_poll = true;

    // collapsed, its value would not be seen
    b.ui.set_collapsed(label, true);
    b.turn();
    b.turn();
    assert_eq!(b.ui.sleep_limit(), None);
}

#[test]
fn a_screen_without_watches_is_never_woken_for_them() {
    let mut b = Bench::new(30, 6);
    b.ui.root(Label::new("steady"));
    let inner = HeadlessTerminal::new(Size { w: 30, h: 6 }).unwrap();
    b.ui.connect(Recording { seen: Shared::default(), local: false, inner }).unwrap();
    b.turn();
    b.ui.drain();
    b.turn();
    assert_eq!(b.ui.sleep_limit(), None);
}
