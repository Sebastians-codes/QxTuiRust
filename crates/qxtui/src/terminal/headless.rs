//! A terminal that is only a size and two buffers, for tests and for painting a frame to be
//! read as text. A [`HeadlessHandle`] types into it and reads what was written.

use std::io::{self, Write};
use std::os::fd::BorrowedFd;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::wake::Wake;
use super::{Terminal, Waker, sequences};
use crate::geom::{Point, Size};

#[derive(Default)]
struct State {
    size: Size,
    resized: bool,
    input: Vec<u8>,
    output: Vec<u8>,
    shift_mouse: bool,
    pointer: bool,
    pointed: Option<Point>,
    pressed: Vec<Point>,
}

#[derive(Clone)]
pub struct HeadlessHandle {
    state: Arc<Mutex<State>>,
    waker: Waker,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl HeadlessHandle {
    /// Makes `bytes` arrive as input.
    pub fn input(&self, bytes: &[u8]) {
        lock(&self.state).input.extend_from_slice(bytes);
        self.waker.wake();
    }

    pub fn resize(&self, size: Size) {
        {
            let mut state = lock(&self.state);
            state.size = Size { w: size.w.max(1), h: size.h.max(1) };
            state.resized = true;
        }
        self.waker.wake();
    }

    /// Where the desktop is to say the pointer is.
    pub fn point_at(&self, cell: Option<Point>) {
        lock(&self.state).pointed = cell;
    }

    /// The cells the desktop was told a button went down on, since the last call.
    pub fn take_pressed(&self) -> Vec<Point> {
        std::mem::take(&mut lock(&self.state).pressed)
    }

    /// What was written since the last call.
    pub fn take_output(&self) -> Vec<u8> {
        std::mem::take(&mut lock(&self.state).output)
    }
}

pub struct HeadlessTerminal {
    state: Arc<Mutex<State>>,
    wake: Wake,
    suspended: bool,
}

impl HeadlessTerminal {
    pub fn new(size: Size) -> io::Result<Self> {
        let size = Size { w: size.w.max(1), h: size.h.max(1) };
        let state = State { size, ..State::default() };
        Ok(Self { state: Arc::new(Mutex::new(state)), wake: Wake::new()?, suspended: false })
    }

    pub fn handle(&self) -> HeadlessHandle {
        HeadlessHandle { state: self.state.clone(), waker: self.wake.waker() }
    }
}

impl Terminal for HeadlessTerminal {
    fn pointed_cell(&self, _cell: (u16, u16)) -> Option<Point> {
        lock(&self.state).pointed
    }

    fn pressed(&mut self, on: Point, _cell: (u16, u16)) {
        lock(&self.state).pressed.push(on);
    }

    fn size(&self) -> Size {
        lock(&self.state).size
    }

    fn enter(&mut self) -> io::Result<()> {
        lock(&self.state).output.extend_from_slice(sequences::ENTER);
        Ok(())
    }

    fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
        let bytes = if keep_screen { sequences::EXIT_MODES } else { sequences::EXIT };
        let mut state = lock(&self.state);
        let owed = sequences::owed(state.shift_mouse, state.pointer);
        state.output.extend_from_slice(owed);
        state.output.extend_from_slice(bytes);
        Ok(())
    }

    fn asks_shift_mouse(&mut self) {
        lock(&self.state).shift_mouse = true;
    }

    fn sets_pointer(&mut self) {
        lock(&self.state).pointer = true;
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        Box::new(Writer(self.state.clone()))
    }

    fn read(&mut self, into: &mut [u8]) -> usize {
        if self.suspended {
            return 0;
        }
        let mut state = lock(&self.state);
        let n = into.len().min(state.input.len());
        into[..n].copy_from_slice(&state.input[..n]);
        state.input.drain(..n);
        n
    }

    fn wait(&mut self, limit: Option<Duration>) {
        let waiting = !self.suspended && !lock(&self.state).input.is_empty();
        if !waiting {
            self.wake.wait([None, None], limit);
        }
    }

    fn fds(&self) -> [Option<BorrowedFd<'_>>; 3] {
        [Some(self.wake.fd()), None, None]
    }

    fn waker(&self) -> Waker {
        self.wake.waker()
    }

    fn take_resize(&mut self) -> bool {
        std::mem::take(&mut lock(&self.state).resized)
    }

    fn resize_pending(&self) -> bool {
        lock(&self.state).resized
    }

    fn suspend(&mut self) {
        self.suspended = true;
    }

    fn resume(&mut self) {
        self.suspended = false;
    }
}

struct Writer(Arc<Mutex<State>>);

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).output.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_typed_input_and_keeps_the_output() {
        let mut terminal = HeadlessTerminal::new(Size { w: 0, h: 3 }).unwrap();
        let handle = terminal.handle();
        assert_eq!(terminal.size(), Size { w: 1, h: 3 });
        terminal.enter().unwrap();
        terminal.writer().write_all(b"frame").unwrap();
        assert_eq!(handle.take_output(), [sequences::ENTER, b"frame"].concat());
        assert!(handle.take_output().is_empty());

        handle.input(b"abc");
        terminal.wait(None);
        let mut into = [0; 2];
        assert_eq!(terminal.read(&mut into), 2);
        assert_eq!(&into, b"ab");
        // what is left ends the next wait at once
        terminal.wait(None);
        assert_eq!(terminal.read(&mut into), 1);
        assert_eq!(terminal.read(&mut into), 0);

        handle.resize(Size { w: 40, h: 10 });
        terminal.wait(None);
        assert!(terminal.resize_pending() && terminal.take_resize() && !terminal.take_resize());
        assert_eq!(terminal.size(), Size { w: 40, h: 10 });
    }

    #[test]
    fn a_waker_ends_the_wait_from_another_thread() {
        let mut terminal = HeadlessTerminal::new(Size { w: 4, h: 4 }).unwrap();
        for _ in 0..2000 {
            let waker = terminal.waker();
            let other = std::thread::spawn(move || {
                waker.wake();
                waker.wake();
            });
            // without a limit: a lost wake would hang here
            terminal.wait(None);
            other.join().unwrap();
        }
    }
}
