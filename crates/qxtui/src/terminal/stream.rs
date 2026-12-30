//! A terminal that is only a pair of streams: input arrives on one, output goes to the other.
//! No raw mode: entering and leaving only write the sequences. Its size and identity come from
//! whoever is on the far end, through a [`StreamHandle`].

use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::wake::{Answer, Wake, look};
use super::{Identity, Terminal, Waker, sequences};
use crate::geom::Size;

type Output = Arc<Mutex<Box<dyn Write + Send>>>;
type OnClosed = Box<dyn FnOnce() + Send>;

/// How long leaving waits for a far end that takes nothing.
const LEAVING: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Told {
    size: Size,
    identity: Identity,
}

struct Shared {
    told: Mutex<Told>,
    resized: AtomicBool,
    /// A dead client must not take its app down, so these and the call below are all that
    /// comes of one.
    input_closed: AtomicBool,
    output_closed: AtomicBool,
    on_closed: Mutex<Option<OnClosed>>,
    waker: Waker,
}

impl Shared {
    fn told(&self) -> MutexGuard<'_, Told> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn closed(&self) -> bool {
        self.input_closed.load(Ordering::SeqCst) || self.output_closed.load(Ordering::SeqCst)
    }

    fn close(&self, side: &AtomicBool) {
        side.store(true, Ordering::SeqCst);
        // taken, so that it is called once
        let call = self.on_closed.lock().unwrap_or_else(PoisonError::into_inner).take();
        self.waker.wake();
        if let Some(call) = call {
            call();
        }
    }
}

/// What the far end has to say about its terminal. Any thread.
#[derive(Clone)]
pub struct StreamHandle(Arc<Shared>);

impl StreamHandle {
    /// The far terminal changed size: the app repaints the whole screen.
    pub fn resize(&self, size: Size) {
        self.0.told().size = at_least_one(size);
        self.0.resized.store(true, Ordering::SeqCst);
        self.0.waker.wake();
    }

    pub fn set_identity(&self, mut identity: Identity) {
        identity.cell = Size { w: identity.cell.w.max(0), h: identity.cell.h.max(0) };
        self.0.told().identity = identity;
        self.0.waker.wake();
    }

    pub fn closed(&self) -> bool {
        self.0.closed()
    }

    pub fn input_closed(&self) -> bool {
        self.0.input_closed.load(Ordering::SeqCst)
    }

    pub fn output_closed(&self) -> bool {
        self.0.output_closed.load(Ordering::SeqCst)
    }

    /// Calls `call` once, when the far end is found gone, on the thread that found it; at
    /// once if it is gone already. That thread can be the frame loop's own, holding the
    /// presenter's lock: `call` must not wait for the frame loop, nor call the presenter.
    pub fn on_closed(&self, call: impl FnOnce() + Send + 'static) {
        let mut slot = self.0.on_closed.lock().unwrap_or_else(PoisonError::into_inner);
        if self.0.closed() {
            drop(slot);
            call();
        } else {
            *slot = Some(Box::new(call));
        }
    }
}

fn at_least_one(size: Size) -> Size {
    Size { w: size.w.max(1), h: size.h.max(1) }
}

pub struct StreamTerminal {
    input: OwnedFd,
    output: Output,
    direct: Option<Output>,
    wake: Wake,
    shared: Arc<Shared>,
    suspended: bool,
    shift_mouse: bool,
    /// The last wait found input: the next read need not ask again.
    ready: bool,
}

impl StreamTerminal {
    /// `input` is anything that can be polled: a socket, a pipe.
    pub fn new(
        input: OwnedFd,
        output: impl Write + Send + 'static,
        size: Size,
    ) -> io::Result<Self> {
        let wake = Wake::new()?;
        let shared = Arc::new(Shared {
            told: Mutex::new(Told { size: at_least_one(size), identity: Identity::default() }),
            resized: AtomicBool::new(false),
            input_closed: AtomicBool::new(false),
            output_closed: AtomicBool::new(false),
            on_closed: Mutex::new(None),
            waker: wake.waker(),
        });
        let output: Output = Arc::new(Mutex::new(Box::new(output)));
        Ok(Self {
            input,
            output,
            direct: None,
            wake,
            shared,
            suspended: false,
            shift_mouse: false,
            ready: false,
        })
    }

    /// Gives the terminal a second way to the far end that never waits, for small frames: it
    /// takes what there is room for and says `WouldBlock` for the rest, without changing how
    /// the output itself behaves (a socket's `send` that does not wait).
    pub fn set_direct(&mut self, direct: impl Write + Send + 'static) {
        self.direct = Some(Arc::new(Mutex::new(Box::new(direct))));
    }

    pub fn handle(&self) -> StreamHandle {
        StreamHandle(self.shared.clone())
    }

    /// Writes `bytes`, or closes the terminal when the far end does not take them in time.
    fn send_or_leave(&self, bytes: &'static [u8]) -> io::Result<()> {
        // a write to a stream cannot be given up on, only left behind on a thread of its own
        let mut writer = self.writer();
        let (done, written) = mpsc::channel();
        std::thread::Builder::new().name("qxtui-send".into()).spawn(move || {
            let _ = writer.write_all(bytes);
            drop(writer);
            let _ = done.send(());
        })?;
        if written.recv_timeout(LEAVING).is_err() {
            // as good as gone: the host, told so, can shut the stream and free the thread
            self.shared.close(&self.shared.output_closed);
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

impl Terminal for StreamTerminal {
    fn size(&self) -> Size {
        self.shared.told().size
    }

    fn enter(&mut self) -> io::Result<()> {
        self.send_or_leave(sequences::ENTER)
    }

    fn exit(&mut self, keep_screen: bool) -> io::Result<()> {
        let bytes = if keep_screen { sequences::EXIT_MODES } else { sequences::EXIT };
        if self.shift_mouse {
            self.send_or_leave(sequences::SHIFT_MOUSE_OFF)?;
        }
        self.send_or_leave(bytes)
    }

    fn asks_shift_mouse(&mut self) {
        self.shift_mouse = true;
    }

    fn direct_writer(&self) -> Option<Box<dyn Write + Send>> {
        let output = self.direct.clone()?;
        Some(Box::new(Direct(Writer { output, shared: self.shared.clone() })))
    }

    fn writer(&self) -> Box<dyn Write + Send> {
        Box::new(Writer { output: self.output.clone(), shared: self.shared.clone() })
    }

    fn read(&mut self, into: &mut [u8]) -> usize {
        // an output that failed leaves what has arrived to be read
        if self.suspended || into.is_empty() || self.shared.input_closed.load(Ordering::SeqCst) {
            return 0;
        }
        let answer = match std::mem::take(&mut self.ready) {
            true => Answer::Input,
            false => look(self.input.as_fd()),
        };
        match answer {
            Answer::Nothing => return 0,
            Answer::Broken => {
                self.shared.close(&self.shared.input_closed);
                return 0;
            }
            Answer::Input => {}
        }
        match rustix::io::read(&self.input, into) {
            Ok(n @ 1..) => n,
            Err(rustix::io::Errno::INTR | rustix::io::Errno::AGAIN) => 0,
            _ => {
                self.shared.close(&self.shared.input_closed);
                0
            }
        }
    }

    fn wait(&mut self, limit: Option<Duration>) {
        // an ended input is always readable: waiting on it would spin
        let input = (!self.suspended && !self.shared.input_closed.load(Ordering::SeqCst))
            .then(|| self.input.as_fd());
        let [input, _] = self.wake.wait([input, None], limit);
        self.ready = input == Answer::Input;
        if input == Answer::Broken {
            self.shared.close(&self.shared.input_closed);
        }
    }

    fn fds(&self) -> [Option<BorrowedFd<'_>>; 3] {
        let open = !self.suspended && !self.shared.input_closed.load(Ordering::SeqCst);
        [Some(self.wake.fd()), open.then(|| self.input.as_fd()), None]
    }

    fn waker(&self) -> Waker {
        self.wake.waker()
    }

    fn take_resize(&mut self) -> bool {
        self.shared.resized.swap(false, Ordering::SeqCst)
    }

    fn resize_pending(&self) -> bool {
        self.shared.resized.load(Ordering::SeqCst)
    }

    fn suspend(&mut self) {
        self.suspended = true;
        // another reader may take what was there
        self.ready = false;
    }

    fn resume(&mut self) {
        self.suspended = false;
    }

    fn identity(&self) -> Option<Identity> {
        Some(self.shared.told().identity.clone())
    }

    fn closed(&self) -> bool {
        self.shared.closed()
    }
}

/// Writes to the output; after a failure it takes everything and writes nothing.
struct Writer {
    output: Output,
    shared: Arc<Shared>,
}

impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !self.shared.output_closed.load(Ordering::SeqCst) {
            let mut output = self.output.lock().unwrap_or_else(PoisonError::into_inner);
            if output.write_all(bytes).and_then(|()| output.flush()).is_err() {
                self.shared.close(&self.shared.output_closed);
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Writes what there is room for; a failure closes the terminal, as with [`Writer`].
struct Direct(Writer);

impl Write for Direct {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Writer { output, shared } = &self.0;
        if shared.output_closed.load(Ordering::SeqCst) {
            return Ok(bytes.len());
        }
        let written = output.lock().unwrap_or_else(PoisonError::into_inner).write(bytes);
        match written {
            Ok(n) => Ok(n),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Err(error)
            }
            Err(_) => {
                shared.close(&shared.output_closed);
                Ok(bytes.len())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::AtomicUsize;

    /// A terminal on one end of a socket pair, and the far end.
    fn pair() -> (StreamTerminal, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let input = ours.try_clone().unwrap().into();
        let terminal = StreamTerminal::new(input, ours, Size { w: 20, h: 5 }).unwrap();
        (terminal, theirs)
    }

    fn counting(handle: &StreamHandle) -> Arc<AtomicUsize> {
        let count = Arc::new(AtomicUsize::new(0));
        let theirs = count.clone();
        handle.on_closed(move || {
            theirs.fetch_add(1, Ordering::SeqCst);
        });
        count
    }

    fn read(terminal: &mut StreamTerminal) -> Vec<u8> {
        let mut into = [0; 64];
        let n = terminal.read(&mut into);
        into[..n].to_vec()
    }

    #[test]
    fn enter_exit_suspend_and_resume_write_only_the_sequences() {
        let (mut terminal, mut far) = pair();
        terminal.suspend();
        terminal.resume();
        terminal.enter().unwrap();
        terminal.exit(false).unwrap();
        terminal.exit(true).unwrap();
        drop(terminal);
        let mut all = Vec::new();
        far.read_to_end(&mut all).unwrap();
        let expected = [sequences::ENTER, sequences::EXIT, sequences::EXIT_MODES].concat();
        assert_eq!(all, expected);
    }

    #[test]
    fn suspended_it_reads_nothing_until_resumed() {
        let (mut terminal, mut far) = pair();
        terminal.suspend();
        far.write_all(b"x").unwrap();
        assert_eq!(read(&mut terminal), b"");
        terminal.wait(Some(Duration::from_millis(1)));
        terminal.resume();
        terminal.wait(None);
        assert_eq!(read(&mut terminal), b"x");
        assert_eq!(read(&mut terminal), b"", "reading never waits");
    }

    #[test]
    fn size_and_identity_are_what_the_far_end_says() {
        let (mut terminal, _far) = pair();
        let handle = terminal.handle();
        assert_eq!(terminal.identity(), Some(Identity::default()));
        assert!(!terminal.take_resize());
        let identity = Identity {
            term: Some("xterm-256color".into()),
            term_program: Some("ghostty".into()),
            color_term: Some("truecolor".into()),
            cell: Size { w: 9, h: 18 },
        };
        handle.set_identity(identity.clone());
        assert_eq!(terminal.identity(), Some(identity));
        handle.resize(Size { w: 30, h: 0 });
        terminal.wait(None);
        assert!(terminal.resize_pending());
        assert!(terminal.take_resize());
        assert!(!terminal.resize_pending() && !terminal.take_resize());
        assert_eq!(terminal.size(), Size { w: 30, h: 1 });
    }

    #[test]
    fn the_end_of_input_closes_once() {
        let (mut terminal, far) = pair();
        let handle = terminal.handle();
        let calls = counting(&handle);
        assert!(!terminal.closed());
        drop(far);
        terminal.wait(None);
        assert_eq!(read(&mut terminal), b"");
        assert_eq!(read(&mut terminal), b"");
        assert!(terminal.closed() && handle.input_closed() && !handle.output_closed());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        // the input stays readable for ever: waiting must not spin on it
        terminal.wait(Some(Duration::from_millis(1)));
        terminal.wait(Some(Duration::from_millis(20)));
        assert_eq!(counting(&handle).load(Ordering::SeqCst), 1, "gone already: called at once");
    }

    struct Failing;

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_write_that_fails_closes_and_is_never_an_error() {
        let (ours, _far) = UnixStream::pair().unwrap();
        let size = Size { w: 20, h: 5 };
        let mut terminal = StreamTerminal::new(ours.into(), Failing, size).unwrap();
        let handle = terminal.handle();
        let calls = counting(&handle);
        terminal.writer().write_all(b"hello").unwrap();
        assert!(terminal.closed() && handle.output_closed() && !handle.input_closed());
        terminal.writer().write_all(b"again").unwrap();
        terminal.enter().unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn what_has_arrived_is_read_though_the_output_failed() {
        let (ours, mut far) = UnixStream::pair().unwrap();
        let size = Size { w: 20, h: 5 };
        let mut terminal = StreamTerminal::new(ours.into(), Failing, size).unwrap();
        far.write_all(b"\x13").unwrap();
        terminal.writer().write_all(b"frame").unwrap();
        assert!(terminal.closed());
        terminal.wait(None);
        let mut into = [0; 8];
        assert_eq!(terminal.read(&mut into), 1);
        assert_eq!(into[0], 0x13);
    }

    #[test]
    fn writing_nothing_says_nothing_about_the_output() {
        let (ours, _far) = UnixStream::pair().unwrap();
        let size = Size { w: 20, h: 5 };
        let terminal = StreamTerminal::new(ours.into(), Failing, size).unwrap();
        terminal.writer().write_all(b"").unwrap();
        assert!(!terminal.closed());
    }

    #[test]
    fn an_input_that_only_errs_is_closed_and_waited_on_no_more() {
        for waited in [true, false] {
            let (read_end, write_end) = rustix::pipe::pipe().unwrap();
            drop(read_end);
            let size = Size { w: 20, h: 5 };
            let mut terminal = StreamTerminal::new(write_end, io::sink(), size).unwrap();
            let handle = terminal.handle();
            let calls = counting(&handle);
            if waited {
                terminal.wait(None);
            } else {
                assert_eq!(read(&mut terminal), b"");
            }
            assert!(handle.input_closed(), "waited: {waited}");
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            // the closing's own wake ends one wait
            terminal.wait(Some(Duration::from_millis(1)));
            let before = std::time::Instant::now();
            terminal.wait(Some(Duration::from_millis(20)));
            assert!(before.elapsed() >= Duration::from_millis(20));
        }
    }

    /// Answers each write from a script, keeping what it took.
    struct Scripted {
        answers: std::vec::IntoIter<io::Result<usize>>,
        taken: Arc<Mutex<Vec<u8>>>,
    }

    impl Write for Scripted {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let n = self.answers.next().expect("one write too many")?;
            self.taken.lock().unwrap().extend_from_slice(&bytes[..n]);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_direct_way_takes_what_there_is_room_for_and_a_failure_closes() {
        let (mut terminal, _far) = pair();
        assert!(terminal.direct_writer().is_none(), "none until one is given");
        let taken = Arc::new(Mutex::new(Vec::new()));
        let answers = vec![
            Ok(2),
            Err(io::ErrorKind::WouldBlock.into()),
            Err(io::ErrorKind::Interrupted.into()),
            Err(io::ErrorKind::BrokenPipe.into()),
        ];
        terminal.set_direct(Scripted { answers: answers.into_iter(), taken: taken.clone() });
        let handle = terminal.handle();
        let calls = counting(&handle);
        let mut direct = terminal.direct_writer().unwrap();
        assert_eq!(direct.write(b"frame").unwrap(), 2);
        assert_eq!(direct.write(b"ame").unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(direct.write(b"ame").unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert!(!terminal.closed());
        // then it closes, and takes everything and writes nothing
        assert_eq!(direct.write(b"ame").unwrap(), 3);
        assert!(handle.output_closed() && !handle.input_closed());
        assert_eq!(terminal.direct_writer().unwrap().write(b"more").unwrap(), 4);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(*taken.lock().unwrap(), b"fr");
    }

    /// A far end that reads nothing: every write waits until the test lets go.
    struct Stuck(mpsc::Receiver<()>);

    impl Write for Stuck {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let _ = self.0.recv();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn leaving_a_far_end_that_reads_nothing_ends_and_closes() {
        let (ours, _far) = UnixStream::pair().unwrap();
        let (let_go, held) = mpsc::channel();
        let size = Size { w: 20, h: 5 };
        let mut terminal = StreamTerminal::new(ours.into(), Stuck(held), size).unwrap();
        let handle = terminal.handle();
        let calls = counting(&handle);
        // a frame under way holds the output
        let mut writer = terminal.writer();
        let frame = std::thread::spawn(move || writer.write_all(b"frame"));
        std::thread::sleep(Duration::from_millis(20));
        for stuck_already in [false, true] {
            let (done, left) = mpsc::channel();
            std::thread::spawn(move || {
                let result = terminal.exit(false);
                let _ = done.send((terminal, result));
            });
            let (back, result) = left.recv_timeout(Duration::from_secs(5)).expect("never left");
            terminal = back;
            if stuck_already {
                assert!(result.is_ok(), "gone already: nothing to wait for");
                break;
            }
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert!(handle.output_closed());
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }
        drop(let_go);
        frame.join().unwrap().unwrap();
    }

    #[test]
    fn entering_a_far_end_that_reads_nothing_ends_and_closes() {
        let (ours, _far) = UnixStream::pair().unwrap();
        let (let_go, held) = mpsc::channel();
        let size = Size { w: 20, h: 5 };
        let mut terminal = StreamTerminal::new(ours.into(), Stuck(held), size).unwrap();
        let handle = terminal.handle();
        let calls = counting(&handle);
        let (done, entered) = mpsc::channel();
        std::thread::spawn(move || {
            let result = terminal.enter();
            let _ = done.send(result);
        });
        let result = entered.recv_timeout(Duration::from_secs(5)).expect("never entered");
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(handle.output_closed());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        drop(let_go);
    }
}
