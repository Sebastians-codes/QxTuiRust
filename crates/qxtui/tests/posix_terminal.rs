//! `PosixTerminal` on a pseudo terminal. A file of its own: its panic hook belongs to the
//! whole process, and a test elsewhere that panics on purpose would restore these terminals.

use std::io::Write;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use qxtui::geom::Size;
use qxtui::terminal::{PosixTerminal, Presenter, Terminal, restore, sequences};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Action, LocalModes, Winsize, tcflow, tcgetattr, tcsetwinsize};

fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The emulator's side of a pseudo terminal.
struct Emulator {
    master: OwnedFd,
    path: PathBuf,
}

impl Emulator {
    fn new(size: Size) -> Self {
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap();
        let path = PathBuf::from(name.into_string().unwrap());
        let emulator = Self { master, path };
        emulator.set_size(size);
        emulator
    }

    fn set_size(&self, size: Size) {
        let size =
            Winsize { ws_col: size.w as u16, ws_row: size.h as u16, ws_xpixel: 0, ws_ypixel: 0 };
        tcsetwinsize(&self.master, size).unwrap();
    }

    fn raw(&self) -> bool {
        !tcgetattr(&self.master)
            .unwrap()
            .local_modes
            .intersects(LocalModes::ICANON | LocalModes::ECHO)
    }

    fn typed(&self, bytes: &[u8]) {
        assert_eq!(rustix::io::write(&self.master, bytes).unwrap(), bytes.len());
    }

    /// Everything that was written to the terminal.
    fn read(&self) -> Vec<u8> {
        let mut all = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
            let soon = Timespec { tv_sec: 0, tv_nsec: 20_000_000 };
            if poll(&mut fds, Some(&soon)).unwrap() == 0 {
                return all;
            }
            match rustix::io::read(&self.master, &mut buffer) {
                Ok(n @ 1..) => all.extend_from_slice(&buffer[..n]),
                _ => return all,
            }
        }
    }
}

fn read(terminal: &mut PosixTerminal) -> Vec<u8> {
    let mut into = [0; 64];
    let n = terminal.read(&mut into);
    into[..n].to_vec()
}

const SIZE: Size = Size { w: 100, h: 30 };

#[test]
fn entering_makes_it_raw_and_leaving_puts_it_back() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    assert_eq!(terminal.size(), SIZE);
    assert!(!emulator.raw());
    terminal.enter().unwrap();
    assert!(emulator.raw());
    assert_eq!(emulator.read(), sequences::ENTER);

    // raw: a key arrives without a line end, byte for byte
    emulator.typed(b"\x03q\r");
    terminal.wait(None);
    assert_eq!(read(&mut terminal), b"\x03q\r");
    assert_eq!(read(&mut terminal), b"", "reading never waits");

    terminal.writer().write_all(b"frame\n").unwrap();
    assert_eq!(emulator.read(), b"frame\n", "no line end translation");

    terminal.exit(true).unwrap();
    assert!(!emulator.raw());
    assert_eq!(emulator.read(), sequences::EXIT_MODES);
    terminal.enter().unwrap();
    emulator.read();
    drop(terminal);
    assert!(!emulator.raw());
    assert_eq!(emulator.read(), sequences::EXIT);
}

#[test]
fn suspended_it_leaves_every_byte_for_the_other_program() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    terminal.suspend();
    emulator.typed(b"x");
    assert_eq!(read(&mut terminal), b"");
    terminal.wait(Some(Duration::from_millis(5)));
    terminal.resume();
    terminal.wait(None);
    assert_eq!(read(&mut terminal), b"x");
}

#[test]
fn a_resize_signal_ends_the_wait_and_every_terminal_asks_its_size() {
    let _alone = alone();
    let (one, two) = (Emulator::new(SIZE), Emulator::new(SIZE));
    let mut first = PosixTerminal::at(&one.path).unwrap();
    let mut second = PosixTerminal::at(&two.path).unwrap();
    assert!(!first.take_resize() && !first.resize_pending());

    let new = Size { w: 120, h: 40 };
    one.set_size(new);
    let me = rustix::process::getpid();
    rustix::process::kill_process(me, rustix::process::Signal::WINCH).unwrap();
    first.wait(None);
    second.wait(None);
    assert!(first.resize_pending() && second.resize_pending());
    assert!(first.take_resize() && second.take_resize());
    assert!(!first.take_resize());
    assert_eq!((first.size(), second.size()), (new, SIZE));
}

/// What the panic hook leaves behind.
fn given_back() -> Vec<u8> {
    [&b"\x18\x1b[?2026l"[..], sequences::EXIT].concat()
}

#[test]
fn a_panic_on_any_thread_gives_the_terminal_back_at_once() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    let mut writer = terminal.writer();
    emulator.read();
    assert!(std::thread::spawn(|| panic!("elsewhere")).join().is_err());
    assert!(!emulator.raw());
    assert_eq!(emulator.read(), given_back());
    assert!(terminal.closed());
    // nothing may follow the restoring bytes
    assert!(writer.write_all(b"late frame").is_err());
    terminal.exit(false).unwrap();
    assert_eq!(emulator.read(), b"");
    // and it can be taken over again
    terminal.enter().unwrap();
    assert!(!terminal.closed());
    writer.write_all(b"again").unwrap();
    assert_eq!(emulator.read(), [sequences::ENTER, b"again"].concat());
}

struct Panicking;

impl Write for Panicking {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        panic!("in the writer")
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_panic_of_the_writer_thread_gives_the_terminal_back() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    emulator.read();
    let presenter = Presenter::new(Box::new(Panicking), Some(terminal.waker())).unwrap();
    presenter.submit(&mut b"frame".to_vec(), 1);
    terminal.wait(None);
    presenter.drain(Duration::from_secs(5));
    assert!(presenter.ended() && terminal.closed() && !emulator.raw());
    assert_eq!(emulator.read(), given_back());
}

#[test]
fn a_panic_that_is_caught_leaves_the_terminal_alone() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    emulator.read();
    let caught = restore::catching(|| std::panic::catch_unwind(|| panic!("caught")));
    assert!(caught.is_err());
    assert!(emulator.raw() && !terminal.closed());
    assert_eq!(emulator.read(), b"");
}

#[test]
fn a_terminal_that_hangs_up_is_closed_and_waited_on_no_more() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    drop(emulator);
    terminal.wait(None);
    assert_eq!(read(&mut terminal), b"");
    assert!(terminal.closed());
    let before = Instant::now();
    terminal.wait(Some(Duration::from_millis(50)));
    assert!(before.elapsed() >= Duration::from_millis(50));
}

#[test]
fn a_panic_puts_the_mode_back_though_the_terminal_takes_nothing() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    // nobody reads: the terminal fills, and a writer blocks in the middle of a frame
    let mut direct = terminal.direct_writer().unwrap();
    while direct.write(&[b'x'; 4096]).is_ok() {}
    let mut writer = terminal.writer();
    let stuck = std::thread::spawn(move || writer.write_all(&[b'y'; 1 << 16]));
    std::thread::sleep(Duration::from_millis(50));
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(std::thread::spawn(|| panic!("elsewhere")).join().is_err());
    });
    let ended = ended.recv_timeout(Duration::from_secs(3));
    if ended.is_err() {
        // dropping it would write to the full terminal, and the test would hang, not fail
        std::mem::forget(terminal);
        panic!("the hook never finished");
    }
    assert_eq!(ended, Ok(true));
    assert!(!emulator.raw());
    // reading lets the writer go
    while !stuck.is_finished() {
        emulator.read();
    }
}

/// Runs `leave` on another thread: a terminal that takes nothing must not hold it up.
fn left_in_time<T: Send + 'static>(leave: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, left) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(leave());
    });
    left.recv_timeout(Duration::from_secs(3)).expect("leaving never finished")
}

#[test]
fn an_exit_puts_the_mode_back_though_a_write_is_stuck_in_a_full_terminal() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    let mut direct = terminal.direct_writer().unwrap();
    while direct.write(&[b'x'; 4096]).is_ok() {}
    let mut writer = terminal.writer();
    let stuck = std::thread::spawn(move || {
        let _ = writer.write_all(&[b'y'; 1 << 16]);
        writer
    });
    std::thread::sleep(Duration::from_millis(50));
    let (mut terminal, left) = left_in_time(move || {
        let left = terminal.exit(false);
        (terminal, left)
    });
    assert_eq!(left.unwrap_err().kind(), std::io::ErrorKind::TimedOut);
    assert!(!emulator.raw());
    // reading lets the writer go, and nothing more of its may follow
    while !stuck.is_finished() {
        emulator.read();
    }
    assert!(stuck.join().unwrap().write_all(b"late frame").is_err());
    emulator.read();
    // and it can be taken over again
    terminal.enter().unwrap();
    assert!(!terminal.closed());
    assert_eq!(emulator.read(), sequences::ENTER);
}

#[test]
fn a_drop_puts_the_mode_back_though_the_terminal_is_stopped() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    // as after ^S: nothing more goes out, and a write that waits never returns
    let same = std::fs::File::options().read(true).write(true).open(&emulator.path).unwrap();
    tcflow(&same, Action::OOff).unwrap();
    left_in_time(move || drop(terminal));
    assert!(!emulator.raw());
    tcflow(&same, Action::OOn).unwrap();
}

/// Frames the loop writes itself, too big for the terminal to take at once.
#[test]
fn a_full_terminal_never_holds_the_loop_and_gets_whole_frames_in_order() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    let mut terminal = PosixTerminal::at(&emulator.path).unwrap();
    terminal.enter().unwrap();
    emulator.read();
    let mut presenter =
        Presenter::new(terminal.writer(), None).unwrap().with_direct(terminal.direct_writer());
    let same = std::fs::File::options().read(true).write(true).open(&emulator.path).unwrap();

    // stopped, it takes nothing; running but unread, only the start of a frame
    for (stopped, id, first, second) in [(true, 1, b'a', b'b'), (false, 3, b'c', b'd')] {
        if stopped {
            tcflow(&same, Action::OOff).unwrap();
        }
        let (one, two) = (vec![first; 60 << 10], vec![second; 20 << 10]);
        let wanted = [&one[..], &two[..]].concat();
        presenter = left_in_time(move || {
            presenter.submit(&mut one.clone(), id);
            // once it is the writer's, the next cannot replace it
            while presenter.claimed_id() < id {
                std::thread::yield_now();
            }
            presenter.submit(&mut two.clone(), id + 1);
            presenter
        });
        tcflow(&same, Action::OOn).unwrap();
        let mut got = Vec::new();
        let limit = Instant::now() + Duration::from_secs(5);
        while got.len() < wanted.len() && Instant::now() < limit {
            got.extend(emulator.read());
        }
        assert!(got == wanted, "{} of {} bytes", got.len(), wanted.len());
        presenter.drain(Duration::from_secs(1));
    }
}

#[test]
fn leaving_opens_nothing() {
    let _alone = alone();
    let emulator = Emulator::new(SIZE);
    // a name that can be taken away, as a process out of descriptors can open none
    let name = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("qxtui-tty-{}", std::process::id()));
    let _ = std::fs::remove_file(&name);
    std::os::unix::fs::symlink(&emulator.path, &name).unwrap();
    let mut terminal = PosixTerminal::at(&name).unwrap();
    std::fs::remove_file(&name).unwrap();
    terminal.enter().unwrap();
    emulator.read();
    terminal.exit(false).unwrap();
    assert!(!emulator.raw());
    assert_eq!(emulator.read(), sequences::EXIT);
}
