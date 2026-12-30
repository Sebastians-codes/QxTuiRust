//! A signal from outside ends an app that has a terminal. Each case is a process of its own,
//! this file run again as the app, on a pseudo terminal of its own.

use std::io::{BufRead, BufReader, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use qxtui::terminal::{PosixTerminal, Terminal, sequences};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};

const SIGNALS: [i32; 4] = [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM];
const CUT: &[u8] = b"\x18\x1b[?2026l";
const LEAVE_SCREEN: &[u8] = b"\x1b[?1049l";

const PTY: &str = "QXTUI_TEST_PTY";
const SCENE: &str = "QXTUI_TEST_SCENE";

fn given_back() -> Vec<u8> {
    [CUT, sequences::EXIT].concat()
}

// ---- the app ----

static HEARD: AtomicUsize = AtomicUsize::new(0);
static BEFORE: AtomicUsize = AtomicUsize::new(0);

extern "C" fn own(_: libc::c_int) {
    HEARD.fetch_add(1, Ordering::SeqCst);
}

extern "C" fn chaining(signal: libc::c_int) {
    let before = BEFORE.load(Ordering::SeqCst);
    // SAFETY: a handler installed without SA_SIGINFO has this shape.
    let before: extern "C" fn(libc::c_int) = unsafe { std::mem::transmute(before) };
    before(signal);
    HEARD.fetch_add(1, Ordering::SeqCst);
}

fn set(signal: i32, handler: libc::sighandler_t) -> libc::sighandler_t {
    // SAFETY: the handlers given here only touch atomics, or call the one before.
    unsafe { libc::signal(signal, handler) }
}

fn handler_of(signal: i32) -> libc::sighandler_t {
    let mut now = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: with no new action sigaction only fills in the current one.
    assert_eq!(unsafe { libc::sigaction(signal, std::ptr::null(), now.as_mut_ptr()) }, 0);
    // SAFETY: it succeeded.
    unsafe { now.assume_init() }.sa_sigaction
}

fn say(word: &str) {
    std::io::stderr().write_all(format!("{word}\n").as_bytes()).unwrap();
}

/// The app's side. Does nothing unless run by one of the tests below.
#[test]
fn app() {
    let (Ok(path), Ok(scene)) = (std::env::var(PTY), std::env::var(SCENE)) else { return };
    // SAFETY: neither touches memory of this program.
    unsafe {
        // whatever becomes of the test, this process does not stay
        libc::alarm(20);
        // SIGQUIT leaves no core behind
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
    }
    // a test run in the background may come with some of them ignored
    for signal in SIGNALS {
        set(signal, libc::SIG_DFL);
    }
    match scene.as_str() {
        "ignored" => _ = set(libc::SIGHUP, libc::SIG_IGN),
        "handled" => _ = set(libc::SIGTERM, own as extern "C" fn(i32) as libc::sighandler_t),
        _ => {}
    }
    let mut terminal = PosixTerminal::at(Path::new(&path)).unwrap();
    terminal.enter().unwrap();
    if scene.starts_with("shift") {
        terminal.asks_shift_mouse();
    }
    if scene == "pointer" {
        terminal.asks_shift_mouse();
        terminal.sets_pointer();
    }
    match scene.as_str() {
        "chained" => {
            // ours, to be called on
            BEFORE.store(handler_of(libc::SIGTERM), Ordering::SeqCst);
            set(libc::SIGTERM, chaining as extern "C" fn(i32) as libc::sighandler_t);
        }
        "blocked" => block(&terminal),
        // ready while the leaving still waits for the stuck write
        "leaving" | "keeping" => {
            block(&terminal);
            say("ready");
            let _ = terminal.exit(scene == "keeping");
        }
        "shift-panics" => {
            _ = std::thread::spawn(|| panic!("on purpose")).join();
        }
        "shift-exits" => terminal.exit(false).unwrap(),
        "panicking" => {
            block(&terminal);
            std::thread::spawn(|| panic!("on purpose"));
        }
        "editor" => {
            terminal.exit(true).unwrap();
            let tty = std::fs::File::options().read(true).write(true).open(&path).unwrap();
            let mut mode = tcgetattr(&tty).unwrap();
            mode.make_raw();
            tcsetattr(&tty, OptionalActions::Now, &mode).unwrap();
        }
        "screen" => terminal.exit(true).unwrap(),
        "handed" => terminal.exit(false).unwrap(),
        "back" => {
            terminal.exit(true).unwrap();
            terminal.enter().unwrap();
        }
        "two" => {
            // one that was left and one that is still entered
            let mut second = PosixTerminal::at(Path::new(&path)).unwrap();
            second.enter().unwrap();
            drop(second);
            terminal.enter().unwrap();
        }
        "dropped" => {
            drop(terminal);
            assert!(SIGNALS.iter().all(|&s| handler_of(s) == libc::SIG_DFL));
            say("ready");
            std::thread::sleep(Duration::from_secs(20));
            return;
        }
        _ => {}
    }
    say("ready");
    // busy for good: it never looks at its terminal again
    let mut told = 0;
    loop {
        if HEARD.load(Ordering::SeqCst) > told {
            told = HEARD.load(Ordering::SeqCst);
            say("heard");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A writer stuck in a terminal that takes nothing.
fn block(terminal: &PosixTerminal) {
    let mut writer = terminal.writer();
    std::thread::spawn(move || writer.write_all(&vec![b'x'; 1 << 20]));
    std::thread::sleep(Duration::from_millis(20));
}

// ---- the tests' side ----

struct App {
    child: Child,
    said: BufReader<ChildStderr>,
    master: Option<OwnedFd>,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    fn start(scene: &str) -> Self {
        let master =
            openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap();
        let path = PathBuf::from(name.into_string().unwrap());
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["app", "--exact", "--nocapture"])
            .env(PTY, &path)
            .env(SCENE, scene)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let said = BufReader::new(child.stderr.take().unwrap());
        let mut app = Self { child, said, master: Some(master) };
        app.hear("ready");
        app
    }

    fn hear(&mut self, word: &str) {
        let mut line = String::new();
        while line.trim_end() != word {
            line.clear();
            assert_ne!(self.said.read_line(&mut line).unwrap(), 0, "the app ended early");
        }
    }

    fn signal(&self, signal: i32) {
        // SAFETY: the child is not waited for yet, so the number is still its own.
        assert_eq!(unsafe { libc::kill(self.child.id() as libc::pid_t, signal) }, 0);
    }

    fn raw(&self) -> bool {
        let mode = tcgetattr(self.master.as_ref().unwrap()).unwrap();
        !mode.local_modes.intersects(LocalModes::ICANON)
    }

    /// Everything that is on its way to the terminal.
    fn read(&self) -> Vec<u8> {
        let master = self.master.as_ref().unwrap();
        let mut all = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let mut fds = [PollFd::new(master, PollFlags::IN)];
            let soon = Timespec { tv_sec: 0, tv_nsec: 40_000_000 };
            if poll(&mut fds, Some(&soon)).unwrap() == 0 {
                return all;
            }
            match rustix::io::read(master, &mut buffer) {
                Ok(n @ 1..) => all.extend_from_slice(&buffer[..n]),
                _ => return all,
            }
        }
    }

    /// How it ended, which must be soon.
    fn ended(&mut self) -> ExitStatus {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < until, "the app hangs");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn still_runs(&mut self) -> bool {
        std::thread::sleep(Duration::from_millis(100));
        self.child.try_wait().unwrap().is_none()
    }
}

/// Signals the app and expects it gone by that signal, with `last` on the terminal.
fn ends(scene: &str, signal: i32, last: &[u8]) {
    let mut app = App::start(scene);
    app.read();
    app.signal(signal);
    assert_eq!(app.ended().signal(), Some(signal), "{scene} {signal}");
    assert!(!app.raw(), "{scene} {signal}");
    assert_eq!(app.read(), last, "{scene} {signal}");
}

#[test]
fn each_signal_puts_the_terminal_back_and_ends_the_app_by_itself() {
    for signal in SIGNALS {
        ends("entered", signal, &given_back());
    }
}

#[test]
fn shift_with_the_mouse_is_taken_back_by_a_signal_an_exit_and_a_panic() {
    let taken_back: &[u8] = b"\x1b[>0s";
    ends("shift", libc::SIGTERM, &[CUT, taken_back, sequences::EXIT].concat());
    for (scene, last) in [
        ("shift-exits", [taken_back, sequences::EXIT].concat()),
        ("shift-panics", [CUT, taken_back, sequences::EXIT].concat()),
    ] {
        let app = App::start(scene);
        let written = app.read();
        assert!(written.ends_with(&last), "{scene}: {:?}", String::from_utf8_lossy(&written));
    }
}

#[test]
fn a_pointer_shape_is_reset_by_a_signal() {
    let reset: &[u8] = b"\x1b[>0s\x1b]22;\x1b\\";
    ends("pointer", libc::SIGTERM, &[CUT, reset, sequences::EXIT].concat());
}

#[test]
fn one_entered_again_or_beside_a_dropped_one_is_still_put_back() {
    ends("back", libc::SIGTERM, &given_back());
    ends("two", libc::SIGTERM, &given_back());
}

#[test]
fn a_screen_kept_for_another_program_is_left_and_a_handed_terminal_is_left_alone() {
    ends("screen", libc::SIGTERM, LEAVE_SCREEN);
    ends("handed", libc::SIGINT, b"");
    ends("dropped", libc::SIGTERM, b"");
}

#[test]
fn a_blocked_writer_neither_holds_up_the_end_nor_writes_behind_it() {
    let mut app = App::start("blocked");
    std::thread::sleep(Duration::from_millis(50));
    app.signal(libc::SIGTERM);
    // nobody reads
    assert_eq!(app.ended().signal(), Some(libc::SIGTERM));
    assert!(!app.raw());

    // a terminal that reads again in time gets the whole frame and the leaving behind it
    let mut app = App::start("blocked");
    std::thread::sleep(Duration::from_millis(50));
    app.signal(libc::SIGTERM);
    std::thread::sleep(Duration::from_millis(30));
    let written = app.read();
    assert_eq!(app.ended().signal(), Some(libc::SIGTERM));
    assert!(written.ends_with(&given_back()), "{} bytes", written.len());
}

#[test]
fn a_signal_during_an_exit_or_a_panic_still_puts_the_mode_back() {
    for scene in ["leaving", "keeping", "panicking"] {
        let mut app = App::start(scene);
        std::thread::sleep(Duration::from_millis(50));
        assert!(app.raw(), "{scene}: too late to tell");
        app.signal(libc::SIGTERM);
        assert_eq!(app.ended().signal(), Some(libc::SIGTERM), "{scene}");
        assert!(!app.raw(), "{scene}");
    }
}

#[test]
fn the_mode_of_a_program_on_a_kept_screen_is_left_to_it() {
    let mut app = App::start("editor");
    app.read();
    app.signal(libc::SIGTERM);
    assert_eq!(app.ended().signal(), Some(libc::SIGTERM));
    assert!(app.raw());
    assert_eq!(app.read(), LEAVE_SCREEN);
}

#[test]
fn a_second_signal_ends_it_at_once() {
    let mut app = App::start("blocked");
    std::thread::sleep(Duration::from_millis(50));
    app.signal(libc::SIGTERM);
    std::thread::sleep(Duration::from_millis(30));
    let second = Instant::now();
    app.signal(libc::SIGHUP);
    assert_eq!(app.ended().signal(), Some(libc::SIGHUP));
    // the first one alone tries a full terminal for twice 200 ms
    assert!(second.elapsed() < Duration::from_millis(200), "{:?}", second.elapsed());
    assert!(!app.raw());
}

#[test]
fn a_terminal_that_is_gone_does_not_hold_it_up() {
    let mut app = App::start("entered");
    app.master = None;
    app.signal(libc::SIGHUP);
    assert_eq!(app.ended().signal(), Some(libc::SIGHUP));
}

#[test]
fn an_ignored_signal_stays_ignored() {
    let mut app = App::start("ignored");
    app.read();
    app.signal(libc::SIGHUP);
    assert!(app.still_runs());
    assert!(app.raw());
    assert_eq!(app.read(), b"");
    app.signal(libc::SIGTERM);
    assert_eq!(app.ended().signal(), Some(libc::SIGTERM));
}

#[test]
fn a_handler_of_the_apps_own_decides_whether_it_came_first_or_chains_to_ours() {
    for scene in ["handled", "chained"] {
        let mut app = App::start(scene);
        app.read();
        for _ in 0..2 {
            app.signal(libc::SIGTERM);
            app.hear("heard");
        }
        assert!(app.still_runs(), "{scene}");
        assert!(app.raw(), "{scene}");
        assert_eq!(app.read(), b"", "{scene}");
    }
}
