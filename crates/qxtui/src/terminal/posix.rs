//! The terminal of this process on Linux and macOS: raw mode, the alternate screen, and the
//! tty that the frame loop polls itself, so that a key reaches it with no thread between.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rustix::fs::OFlags;
use rustix::io::Errno;
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcgetwinsize, tcsetattr};

use super::fatal::{self, Guard};
use super::restore::Gate;
use super::wake::{Answer, Wake, look};
use super::winch::Resizes;
use super::{Terminal, Waker, restore, sequences};
use crate::geom::{Point, Size};

pub struct PosixTerminal {
    path: PathBuf,
    tty: File,
    /// Another open of the tty, for leaving it: its writes never wait, and it is there when
    /// nothing more can be opened.
    spare: Arc<File>,
    wake: Wake,
    /// The mode found, put back on exit.
    mode: Termios,
    size: Size,
    /// What the desktop has taught of where the cells lie in the terminal's window.
    grid_at: qxdrag::Grid,
    resizes: Resizes,
    /// Another program has the terminal: every byte stays for it.
    paused: bool,
    /// The last wait found input: the next read need not ask again.
    ready: bool,
    /// The far end is gone or the descriptor is of no use: there is nothing more to read, and
    /// polling it would never sleep.
    hung: bool,
    /// The entry for the panic hook, while entered.
    entered: Option<u64>,
    gate: Arc<Gate>,
    /// While a signal that ends the process has something here to put back.
    signalled: Option<Guard>,
}

impl PosixTerminal {
    /// The controlling terminal.
    pub fn new() -> io::Result<Self> {
        Self::at(Path::new("/dev/tty"))
    }

    pub fn at(path: &Path) -> io::Result<Self> {
        let mut how = OpenOptions::new();
        how.read(true).write(true).custom_flags(OFlags::NOCTTY.bits() as i32);
        let tty = how.open(path)?;
        let mode = tcgetattr(&tty)?;
        // listening before the size is asked: a resize between the two would otherwise be
        // lost, as to a pane still being laid out while it opens
        let resizes = Resizes::listen()?;
        let spare = Arc::new(reopen(path)?);
        let mut terminal = Self {
            path: path.to_owned(),
            tty,
            spare,
            wake: Wake::new()?,
            mode,
            size: Size { w: 80, h: 24 },
            grid_at: qxdrag::Grid::default(),
            resizes,
            paused: false,
            ready: false,
            hung: false,
            entered: None,
            gate: Arc::default(),
            signalled: None,
        };
        terminal.query_size();
        Ok(terminal)
    }

    fn query_size(&mut self) {
        if let Ok(size) = tcgetwinsize(&self.tty)
            && size.ws_col > 0
            && size.ws_row > 0
        {
            self.size = Size { w: size.ws_col.into(), h: size.ws_row.into() };
        }
    }

    fn forget(&mut self) {
        if let Some(id) = self.entered.take() {
            restore::remove(id);
        }
    }
}

/// Another open of the tty, whose writes never wait. Opened anew: the flag sits on the open
/// file, which a duplicate would share with the shell.
fn reopen(path: &Path) -> io::Result<File> {
    let mut how = OpenOptions::new();
    how.write(true).custom_flags((OFlags::NOCTTY | OFlags::NONBLOCK).bits() as i32);
    how.open(path)
}

impl PosixTerminal {
    fn grid(&self) -> Option<(u16, u16)> {
        u16::try_from(self.size.w).ok().zip(u16::try_from(self.size.h).ok())
    }
}

impl Terminal for PosixTerminal {
    fn size(&self) -> Size {
        self.size
    }

    fn pointed_cell(&self, cell: (u16, u16)) -> Option<Point> {
        let (x, y) = qxdrag::pointed_cell(self.grid()?, cell, &self.grid_at)?;
        Some(Point::new(x.into(), y.into()))
    }

    fn pressed(&mut self, on: Point, cell: (u16, u16)) {
        let on = u16::try_from(on.x).ok().zip(u16::try_from(on.y).ok());
        if let Some((on, grid)) = on.zip(self.grid()) {
            qxdrag::pressed(on, grid, cell, &mut self.grid_at);
        }
    }

    fn is_local(&self) -> bool {
        true
    }

    fn enter(&mut self) -> io::Result<()> {
        fatal::hold();
        self.forget();
        self.gate.open();
        // the old guard goes after the new one is there, so that the handlers stay
        self.signalled = fatal::guard(self.spare.clone(), self.mode.clone(), self.gate.clone());
        self.entered = Some(restore::add(self.spare.clone(), self.mode.clone(), self.gate.clone()));
        let mut raw = self.mode.clone();
        raw.make_raw();
        tcsetattr(&self.tty, OptionalActions::Drain, &raw)?;
        self.tty.write_all(sequences::ENTER)
    }

    fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
        fatal::hold();
        let bytes = if keep_screen { sequences::EXIT_MODES } else { sequences::EXIT };
        // never the waiting descriptor: a full or stopped terminal must not hold up an exit
        let written = self.gate.leave(&self.spare, bytes);
        // the mode is put back also when the sequences could not be written, and without
        // waiting for output that may never drain
        tcsetattr(&self.tty, OptionalActions::Now, &self.mode)?;
        self.forget();
        match &self.signalled {
            Some(guard) if keep_screen => guard.screen_only(),
            _ => self.signalled = None,
        }
        written
    }

    fn asks_shift_mouse(&mut self) {
        self.gate.asked_shift_mouse();
    }

    fn sets_pointer(&mut self) {
        self.gate.set_pointer();
    }

    fn direct_writer(&self) -> Option<Box<dyn Write + Send>> {
        let tty = reopen(&self.path).ok()?;
        Some(Box::new(Writer { tty: Ok(tty), gate: self.gate.clone() }))
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        Box::new(Writer { tty: self.tty.try_clone(), gate: self.gate.clone() })
    }

    fn read(&mut self, into: &mut [u8]) -> usize {
        if self.paused || self.hung || into.is_empty() {
            return 0;
        }
        let answer = match std::mem::take(&mut self.ready) {
            true => Answer::Input,
            false => look(self.tty.as_fd()),
        };
        match answer {
            Answer::Nothing => return 0,
            Answer::Broken => {
                self.hung = true;
                return 0;
            }
            Answer::Input => {}
        }
        match rustix::io::read(&self.tty, into) {
            Ok(n @ 1..) => n,
            Err(Errno::INTR | Errno::AGAIN) => 0,
            _ => {
                self.hung = true;
                0
            }
        }
    }

    fn wait(&mut self, limit: Option<Duration>) {
        let input = (!self.paused && !self.hung).then(|| self.tty.as_fd());
        let [input, _] = self.wake.wait([input, Some(self.resizes.fd())], limit);
        self.ready = input == Answer::Input;
        self.hung |= input == Answer::Broken;
    }

    fn fds(&self) -> [Option<BorrowedFd<'_>>; 3] {
        let input = (!self.paused && !self.hung).then(|| self.tty.as_fd());
        [Some(self.wake.fd()), input, Some(self.resizes.fd())]
    }

    fn waker(&self) -> Waker {
        self.wake.waker()
    }

    fn take_resize(&mut self) -> bool {
        let resized = self.resizes.take();
        if resized {
            self.query_size();
        }
        resized
    }

    fn resize_pending(&self) -> bool {
        self.resizes.pending()
    }

    fn suspend(&mut self) {
        self.paused = true;
        // another program may take what was there
        self.ready = false;
    }

    fn resume(&mut self) {
        self.paused = false;
    }

    /// True once the terminal has hung up, or after a panic elsewhere gave it back: either way
    /// the loop has nothing to draw on.
    fn closed(&self) -> bool {
        self.hung || self.gate.given_back()
    }
}

impl Drop for PosixTerminal {
    fn drop(&mut self) {
        if self.entered.is_some() {
            // nothing can be told of a failure here
            let _ = self.exit(false);
        }
    }
}

/// The writer thread's handle on the tty.
struct Writer {
    tty: io::Result<File>,
    gate: Arc<Gate>,
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // out of descriptors: whoever writes is told so
        let tty = self.tty.as_mut().map_err(|error| io::Error::from(error.kind()))?;
        let written = self.gate.write(|| tty.write(bytes));
        // refused for a signal: the app must not take it for its terminal's end and go
        fatal::hold();
        written.unwrap_or(Err(io::ErrorKind::BrokenPipe.into()))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rustix::fs::{OFlags, fcntl_getfl};
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

    use super::*;

    #[test]
    fn the_direct_writer_says_full_and_leaves_the_other_descriptions_waiting() {
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap().into_string().unwrap();
        let terminal = PosixTerminal::at(Path::new(&name)).unwrap();
        let mut direct = terminal.direct_writer().unwrap();
        // nobody reads the master: it fills
        let full = (0..1 << 16).find_map(|_| direct.write(&[b'x'; 4096]).err());
        assert_eq!(full.map(|error| error.kind()), Some(io::ErrorKind::WouldBlock));
        assert!(!fcntl_getfl(&terminal.tty).unwrap().contains(OFlags::NONBLOCK));
    }
}
