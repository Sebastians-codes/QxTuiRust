//! The writer thread, with a mailbox of one frame.
//!
//! A terminal's output queue is small: when the emulator has not drained it, `write` blocks and
//! would drag the frame loop down to the emulator's pace. So the loop hands frames to this
//! thread and never waits; a frame still in the mailbox is replaced by the next one.
//!
//! Waking the thread costs as much as drawing a small frame. With a writer that never waits
//! ([`Presenter::with_direct`]) the loop writes such a frame itself when the thread has nothing
//! to do, and leaves it only what the terminal had no room for.

use std::io::{ErrorKind, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::Waker;
use super::sequences::CUT;

/// Frames go out in pieces this big, so that a resize can cut a stale one short.
const CHUNK: usize = 64 * 1024;

/// The largest frame the loop writes itself: a bigger one would hold it up for longer than
/// waking the thread does.
const DIRECT: usize = 64 * 1024;

#[derive(Default)]
struct State {
    /// The mailbox.
    frame: Vec<u8>,
    id: u64,
    waiting: bool,
    /// A writer that never waits, for the loop's own thread.
    direct: Option<Box<dyn Write + Send>>,
    /// The frame the loop wrote only the start of. It is under way: nothing may replace it and
    /// nothing may go out before the rest of it.
    rest: Vec<u8>,
    started_rest: Option<Started>,
    /// The newest frame the writer has taken: it will reach the terminal in full, unless a
    /// resize cuts it, so it is the only safe base for the next delta.
    claimed: u64,
    written: u64,
    /// Bytes that must arrive whole and in order, ahead of the next frame.
    control: Vec<u8>,
    /// The newest frame of each image that has one waiting, in the order they first came.
    graphics: Vec<(i32, Vec<u8>)>,
    graphics_paused: bool,
    /// The writer is writing what it took.
    writing: bool,
    stopping: bool,
    /// The writer is gone: a write failed, it panicked, or it was stopped.
    ended: bool,
    presented: u64,
    dropped: u64,
    /// How many sleep on `done`: waking nobody still costs a system call a frame.
    waiters: u32,
    longest_write: Duration,
}

/// Where the thread takes up a frame begun on the loop's thread.
#[derive(Clone, Copy)]
struct Started {
    id: u64,
    written: usize,
    at: Instant,
}

impl State {
    fn has_work(&self) -> bool {
        self.started_rest.is_some()
            || self.waiting
            || !self.control.is_empty()
            || !self.graphics.is_empty()
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// The writer sleeps on this.
    work: Condvar,
    /// Who waits for the writer sleeps on this.
    done: Condvar,
    /// The frame being written was drawn for another size.
    abort: AtomicBool,
    /// What a test has happen each time the loop's thread asks for the lock.
    #[cfg(test)]
    meanwhile: Mutex<Option<by_hand::Meanwhile>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        #[cfg(test)]
        by_hand::meanwhile(self);
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Hands images to a [`Presenter`]'s writer from any thread, for as long as it writes.
#[derive(Clone)]
pub struct GraphicsOut(Arc<Shared>);

/// What became of an image frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    Yes,
    /// In place of the one before, which was still waiting and never reaches the terminal.
    Replaced,
    /// Nothing is written now.
    No,
}

impl GraphicsOut {
    /// See [`Presenter::submit_graphics`].
    pub fn submit(&self, key: i32, bytes: Vec<u8>) -> Queued {
        let mut state = self.0.state();
        if state.stopping || state.ended || state.graphics_paused {
            return Queued::No;
        }
        let queued = match state.graphics.iter_mut().find(|(k, _)| *k == key) {
            Some(waiting) => {
                waiting.1 = bytes;
                Queued::Replaced
            }
            None => {
                state.graphics.push((key, bytes));
                Queued::Yes
            }
        };
        drop(state);
        self.0.work.notify_one();
        queued
    }

    /// See [`Presenter::submit_control`].
    pub fn control(&self, bytes: &[u8]) -> bool {
        let mut state = self.0.state();
        if state.stopping || state.ended {
            return false;
        }
        state.control.extend_from_slice(bytes);
        drop(state);
        self.0.work.notify_one();
        true
    }

    /// See [`Presenter::cancel_graphics`].
    pub fn cancel(&self, key: i32) {
        self.0.state().graphics.retain(|(k, _)| *k != key);
    }
}

pub struct Presenter {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Presenter {
    /// Starts the writer. `waker` is used when it can no longer write, so that a sleeping
    /// frame loop sees [`ended`](Self::ended).
    pub fn new(output: Box<dyn Write + Send>, waker: Option<Waker>) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let theirs = shared.clone();
        let thread = std::thread::Builder::new()
            .name("qxtui-presenter".into())
            .spawn(move || write_frames(&theirs, output, waker))?;
        Ok(Self { shared, thread: Some(thread) })
    }

    /// Lets small frames be written by the thread that submits them. `direct` writes to the
    /// same terminal as the writer thread's output, and never waits: see
    /// [`Terminal::direct_writer`](super::Terminal::direct_writer). `None` changes nothing.
    pub fn with_direct(self, direct: Option<Box<dyn Write + Send>>) -> Self {
        self.shared.state().direct = direct;
        self
    }

    /// Hands a frame to the writer and gives back an empty buffer for the next one; nothing
    /// is copied. A frame still waiting is dropped, and its id is never
    /// [`written_id`](Self::written_id). `id` is the caller's.
    pub fn submit(&self, frame: &mut Vec<u8>, id: u64) {
        let mut state = self.shared.state();
        if state.stopping || state.ended {
            frame.clear();
            return;
        }
        if !state.has_work()
            && !state.writing
            && (1..=DIRECT).contains(&frame.len())
            && self.write_now(&mut state, frame, id)
        {
            return;
        }
        state.dropped += u64::from(state.waiting);
        std::mem::swap(&mut state.frame, frame);
        state.id = id;
        state.waiting = true;
        drop(state);
        self.shared.work.notify_one();
        frame.clear();
    }

    /// Writes the frame without waiting, while the lock keeps the thread from starting
    /// anything. False when none of it went out: it then takes the mailbox like any other. A
    /// terminal that fails is left to the thread to find, which ends then.
    fn write_now(&self, state: &mut State, frame: &mut Vec<u8>, id: u64) -> bool {
        let Some(direct) = state.direct.as_mut() else { return false };
        let at = Instant::now();
        let mut written = 0;
        while written < frame.len() {
            match direct.write(&frame[written..]) {
                Ok(n @ 1..) => written += n,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                _ => break,
            }
        }
        if written == 0 {
            return false;
        }
        state.claimed = id;
        // an abort meant for an earlier frame must not cut this one
        self.shared.abort.store(false, Ordering::SeqCst);
        if written == frame.len() {
            state.written = id;
            state.presented += 1;
            state.longest_write = state.longest_write.max(at.elapsed());
        } else {
            std::mem::swap(&mut state.rest, frame);
            state.started_rest = Some(Started { id, written, at });
            self.shared.work.notify_one();
        }
        frame.clear();
        true
    }

    /// Whether a frame waits for the writer to take it.
    pub fn waiting(&self) -> bool {
        self.shared.state().waiting
    }

    /// Whether what is submitted now would have to wait.
    pub fn busy(&self) -> bool {
        let state = self.shared.state();
        state.writing || state.has_work()
    }

    /// Withdraws the frame the writer has not taken yet. Called before making a delta, it
    /// ensures that the delta replaces none.
    pub fn cancel_pending(&self) -> bool {
        let mut state = self.shared.state();
        let was = std::mem::take(&mut state.waiting);
        state.dropped += u64::from(was);
        was
    }

    /// Queues bytes that are never dropped: image data, probes, modes. False when the writer
    /// is gone: the caller writes them itself, nothing races it any more.
    pub fn submit_control(&self, bytes: &[u8]) -> bool {
        self.graphics().control(bytes)
    }

    /// Queues a frame of the image `key`, written before control bytes and the next screen
    /// frame. One still waiting for the same image is dropped.
    pub fn submit_graphics(&self, key: i32, bytes: Vec<u8>) {
        self.graphics().submit(key, bytes);
    }

    /// Withdraws the waiting frame of the image `key`: the image is about to be deleted.
    pub fn cancel_graphics(&self, key: i32) {
        self.graphics().cancel(key);
    }

    /// The same three calls for other threads.
    pub fn graphics(&self) -> GraphicsOut {
        GraphicsOut(self.shared.clone())
    }

    /// While paused, image frames are refused and the waiting ones withdrawn: another program
    /// has the terminal.
    pub fn pause_graphics(&self, paused: bool) {
        let mut state = self.shared.state();
        state.graphics_paused = paused;
        if paused {
            state.graphics.clear();
        }
    }

    /// The window was resized: the frame being written and any waiting one are dropped. The
    /// next frame must repaint the whole screen.
    pub fn abort_in_flight(&self) {
        let mut state = self.shared.state();
        state.waiting = false;
        self.shared.abort.store(true, Ordering::SeqCst);
    }

    pub fn written_id(&self) -> u64 {
        self.shared.state().written
    }

    pub fn claimed_id(&self) -> u64 {
        self.shared.state().claimed
    }

    /// Frames handed to the terminal.
    pub fn presented(&self) -> u64 {
        self.shared.state().presented
    }

    /// Frames replaced before they were written.
    pub fn dropped(&self) -> u64 {
        self.shared.state().dropped
    }

    /// The longest write of a frame since the last call.
    pub fn take_longest_write(&self) -> Duration {
        std::mem::take(&mut self.shared.state().longest_write)
    }

    /// Whether nothing is written any more: a write failed or the writer panicked.
    pub fn ended(&self) -> bool {
        self.shared.state().ended
    }

    /// Waits, at most `limit`, until all that was submitted is on the terminal.
    pub fn drain(&self, limit: Duration) {
        // none: a limit past the end of the clock
        let until = Instant::now().checked_add(limit);
        let mut state = self.shared.state();
        while (state.has_work() || state.writing) && !state.ended {
            let now = Instant::now();
            let left = until.map_or(Duration::MAX, |until| until.saturating_duration_since(now));
            if left.is_zero() {
                return;
            }
            state.waiters += 1;
            let woken = self.shared.done.wait_timeout(state, left);
            state = woken.unwrap_or_else(PoisonError::into_inner).0;
            state.waiters -= 1;
        }
    }

    /// Writes what is waiting, then ends the writer; gives up on a terminal that takes
    /// nothing for a second. What is submitted afterwards is ignored.
    pub fn stop(&mut self) {
        let Some(thread) = self.thread.take() else { return };
        self.shared.state().stopping = true;
        self.shared.work.notify_one();
        let state = self.shared.state();
        let limit = Duration::from_secs(1);
        let woken = self.shared.done.wait_timeout_while(state, limit, |state| !state.ended);
        let ended = woken.unwrap_or_else(PoisonError::into_inner).0.ended;
        if ended {
            // its panic has been reported by the hook
            let _ = thread.join();
        }
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Says that the writer is gone, however it went.
struct Ending<'a> {
    shared: &'a Shared,
    waker: Option<Waker>,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        let asked = {
            let mut state = self.shared.state();
            state.ended = true;
            state.writing = false;
            state.stopping
        };
        self.shared.done.notify_all();
        if !asked && let Some(waker) = &self.waker {
            waker.wake();
        }
    }
}

/// What the writer has taken and is writing.
struct Writing {
    output: Box<dyn Write + Send>,
    // swapped with the mailbox's, so that the buffers go round and nothing is allocated
    frame: Vec<u8>,
    control: Vec<u8>,
    graphics: Vec<(i32, Vec<u8>)>,
    /// The frame's; `None` when no frame was waiting.
    id: Option<u64>,
    /// Of the frame: what the loop's thread had written of it already, and since when.
    begun: Option<Started>,
    since: Instant,
    /// Of the frame: how much is written.
    at: usize,
    /// The most of it written between two looks for a resize.
    chunk: usize,
    cut: bool,
}

impl Writing {
    fn new(output: Box<dyn Write + Send>) -> Self {
        Self {
            output,
            frame: Vec::new(),
            control: Vec::new(),
            graphics: Vec::new(),
            id: None,
            begun: None,
            since: Instant::now(),
            at: 0,
            chunk: CHUNK,
            cut: false,
        }
    }

    /// Takes all that waits; the lock is held.
    fn take(&mut self, state: &mut State, abort: &AtomicBool) {
        (self.at, self.cut) = (0, false);
        self.begun = state.started_rest.take();
        if let Some(started) = self.begun {
            // alone: what is queued came after it
            std::mem::swap(&mut state.rest, &mut self.frame);
            self.id = Some(started.id);
        } else {
            std::mem::swap(&mut state.control, &mut self.control);
            std::mem::swap(&mut state.graphics, &mut self.graphics);
            self.id = std::mem::take(&mut state.waiting).then_some(state.id);
            if let Some(id) = self.id {
                std::mem::swap(&mut state.frame, &mut self.frame);
                state.claimed = id;
                // an abort meant for an earlier frame must not cut this one
                abort.store(false, Ordering::SeqCst);
            }
        }
        state.writing = true;
    }

    /// Writes the next piece of it, however long the terminal takes. Answers whether there
    /// is more: a resize can cut the frame between two.
    fn write(&mut self, abort: &AtomicBool) -> std::io::Result<bool> {
        if self.at == 0 {
            // image frames, then control bytes (a delete queued after a frame must land after
            // it), then the screen frame that may show them
            for (_, bytes) in self.graphics.drain(..) {
                self.output.write_all(&bytes)?;
            }
            if !self.control.is_empty() {
                self.output.write_all(&self.control)?;
            }
            self.control.clear();
            self.since = self.begun.map_or_else(Instant::now, |begun| begun.at);
            self.at = self.begun.map_or(0, |begun| begun.written);
        }
        if self.id.is_some() && self.at < self.frame.len() {
            self.cut = abort.swap(false, Ordering::SeqCst);
            if self.cut {
                self.output.write_all(CUT)?;
            } else {
                let end = self.frame.len().min(self.at + self.chunk);
                self.output.write_all(&self.frame[self.at..end])?;
                self.at = end;
                if end < self.frame.len() {
                    return Ok(true);
                }
            }
        }
        self.frame.clear();
        self.output.flush()?;
        Ok(false)
    }

    /// Says what became of the frame; the lock is held.
    fn done(&self, state: &mut State) {
        state.writing = false;
        match self.id {
            Some(_) if self.cut => state.claimed = state.written,
            Some(id) => {
                state.written = id;
                state.presented += 1;
                state.longest_write = state.longest_write.max(self.since.elapsed());
            }
            None => {}
        }
    }
}

fn write_frames(shared: &Shared, output: Box<dyn Write + Send>, waker: Option<Waker>) {
    let mut writing = Writing::new(output);
    let _ending = Ending { shared, waker };
    loop {
        {
            let mut state = shared.state();
            while !state.has_work() && !state.stopping {
                state = shared.work.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
            if !state.has_work() {
                return;
            }
            writing.take(&mut state, &shared.abort);
        }
        loop {
            match writing.write(&shared.abort) {
                Ok(true) => {}
                Ok(false) => break,
                Err(_) => return,
            }
        }
        let waited_for = {
            let mut state = shared.state();
            writing.done(&mut state);
            state.waiters > 0
        };
        if waited_for {
            shared.done.notify_all();
        }
    }
}

#[cfg(test)]
pub(crate) mod by_hand;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// A terminal that records each write and can be made to take nothing for a while.
    #[derive(Clone, Default)]
    struct Sink(Arc<SinkState>);

    #[derive(Default)]
    struct SinkState {
        writes: Mutex<Vec<Vec<u8>>>,
        blocked: Mutex<bool>,
        freed: Condvar,
        entered: AtomicBool,
    }

    impl Sink {
        fn blocked() -> Self {
            let sink = Self::default();
            sink.block(true);
            sink
        }

        fn block(&self, blocked: bool) {
            *self.0.blocked.lock().unwrap() = blocked;
            self.0.freed.notify_all();
        }

        fn writes(&self) -> Vec<Vec<u8>> {
            self.0.writes.lock().unwrap().clone()
        }

        /// Waits until the writer is inside a write.
        fn entered(&self) {
            until(|| self.0.entered.load(Ordering::SeqCst));
        }

        fn presenter(&self) -> Presenter {
            Presenter::new(Box::new(self.clone()), None).unwrap()
        }
    }

    impl Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.entered.store(true, Ordering::SeqCst);
            let blocked = self.0.blocked.lock().unwrap();
            let limit = Duration::from_secs(10);
            drop(self.0.freed.wait_timeout_while(blocked, limit, |blocked| *blocked).unwrap());
            self.0.writes.lock().unwrap().push(bytes.to_vec());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn until(mut condition: impl FnMut() -> bool) {
        let limit = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < limit, "gave up waiting");
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    fn submit(presenter: &Presenter, bytes: &[u8], id: u64) {
        presenter.submit(&mut bytes.to_vec(), id);
    }

    fn texts(sink: &Sink) -> Vec<String> {
        sink.writes().iter().map(|w| String::from_utf8_lossy(w).into_owned()).collect()
    }

    #[test]
    fn a_fast_sink_is_given_every_frame_in_order() {
        let sink = Sink::default();
        let presenter = sink.presenter();
        for i in 0..20u64 {
            submit(&presenter, format!("frame{i:02}").as_bytes(), i + 1);
            until(|| presenter.written_id() == i + 1);
        }
        assert_eq!(sink.writes().len(), 20);
        assert_eq!(texts(&sink).last().unwrap(), "frame19");
        assert_eq!((presenter.presented(), presenter.dropped()), (20, 0));
    }

    #[test]
    fn a_blocked_sink_drops_what_is_in_between_and_the_latest_wins() {
        let sink = Sink::blocked();
        let presenter = sink.presenter();
        submit(&presenter, b"first", 1);
        sink.entered();
        for (id, text) in [(2, "stale1"), (3, "stale2"), (4, "latest")] {
            submit(&presenter, text.as_bytes(), id);
        }
        sink.block(false);
        until(|| presenter.written_id() == 4);
        assert_eq!(texts(&sink), ["first", "latest"]);
        assert_eq!(presenter.dropped(), 2);
    }

    #[test]
    fn stopping_writes_the_waiting_frame_first() {
        let sink = Sink::blocked();
        let mut presenter = sink.presenter();
        submit(&presenter, b"a", 1);
        sink.entered();
        submit(&presenter, b"pending-exit-seq", 2);
        let theirs = sink.clone();
        let freed = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            theirs.block(false);
        });
        presenter.stop();
        assert_eq!(texts(&sink).last().unwrap(), "pending-exit-seq");
        presenter.stop();
        freed.join().unwrap();
    }

    #[test]
    fn what_is_submitted_after_stopping_is_ignored() {
        let sink = Sink::default();
        let mut presenter = sink.presenter();
        presenter.stop();
        let mut frame = b"nope".to_vec();
        presenter.submit(&mut frame, 1);
        presenter.submit_graphics(1, b"nope".to_vec());
        assert!(frame.is_empty());
        assert!(!presenter.submit_control(b"nope"));
        assert!(presenter.ended());
        assert!(sink.writes().is_empty());
    }

    #[test]
    fn stopping_gives_up_on_a_terminal_that_takes_nothing() {
        let sink = Sink::blocked();
        let mut presenter = sink.presenter();
        submit(&presenter, b"a", 1);
        sink.entered();
        let start = Instant::now();
        presenter.stop();
        assert!(start.elapsed() < Duration::from_secs(5));
        sink.block(false);
    }

    #[test]
    fn a_resize_cuts_the_frame_in_flight_short_and_the_next_goes_out_whole() {
        let sink = Sink::blocked();
        let presenter = sink.presenter();
        submit(&presenter, &vec![b'o'; 400 * 1024], 1);
        sink.entered();
        presenter.abort_in_flight();
        submit(&presenter, b"NEW", 2);
        sink.block(false);
        until(|| presenter.written_id() == 2);
        let writes = sink.writes();
        let stale: usize = writes.iter().filter(|w| w[0] == b'o').map(Vec::len).sum();
        assert_eq!(stale, CHUNK);
        assert_eq!(writes[1..], [CUT.to_vec(), b"NEW".to_vec()]);
        assert_eq!(presenter.presented(), 1);
    }

    #[test]
    fn a_drain_may_wait_for_as_long_as_it_takes() {
        let sink = Sink::default();
        let presenter = sink.presenter();
        submit(&presenter, b"WHOLE", 1);
        presenter.drain(Duration::MAX);
        assert_eq!(presenter.written_id(), 1);
    }

    #[test]
    fn a_cut_frame_is_no_base_for_the_next() {
        let sink = Sink::blocked();
        let presenter = sink.presenter();
        submit(&presenter, &vec![b'o'; 2 * CHUNK], 1);
        sink.entered();
        assert_eq!(presenter.claimed_id(), 1);
        presenter.abort_in_flight();
        sink.block(false);
        presenter.drain(Duration::from_secs(5));
        assert_eq!((presenter.claimed_id(), presenter.written_id()), (0, 0));
    }

    #[test]
    fn an_abort_with_nothing_in_flight_does_not_cut_the_next_frame() {
        let sink = Sink::default();
        let presenter = sink.presenter();
        presenter.abort_in_flight();
        submit(&presenter, b"WHOLE", 1);
        until(|| presenter.written_id() == 1);
        assert_eq!(texts(&sink), ["WHOLE"]);
    }

    #[test]
    fn written_ids_skip_dropped_frames() {
        let sink = Sink::default();
        let presenter = sink.presenter();
        submit(&presenter, b"frame1", 1);
        until(|| presenter.written_id() == 1);
        sink.block(true);
        submit(&presenter, b"frame2", 2);
        until(|| presenter.claimed_id() == 2);
        submit(&presenter, b"frame3", 3);
        submit(&presenter, b"frame4", 4);
        assert_eq!(presenter.written_id(), 1);
        sink.block(false);
        until(|| presenter.written_id() == 4);
        assert_eq!(texts(&sink), ["frame1", "frame2", "frame4"]);
        assert_eq!(presenter.dropped(), 1);
    }

    #[test]
    fn a_withdrawn_frame_counts_as_dropped_and_a_claimed_one_stays() {
        let sink = Sink::blocked();
        let presenter = sink.presenter();
        submit(&presenter, b"frame1", 1);
        until(|| presenter.claimed_id() == 1);
        assert_eq!(presenter.written_id(), 0, "still inside the write");
        assert!(!presenter.cancel_pending());
        submit(&presenter, b"frame2", 2);
        assert!(presenter.cancel_pending());
        assert!(!presenter.cancel_pending());
        submit(&presenter, b"frame3", 3);
        assert_eq!(presenter.dropped(), 1);
        sink.block(false);
        until(|| presenter.written_id() == 3);
        assert_eq!(texts(&sink), ["frame1", "frame3"]);
    }

    #[test]
    fn images_go_before_control_bytes_and_both_before_the_screen() {
        let sink = Sink::blocked();
        let presenter = sink.presenter();
        submit(&presenter, b"first", 1);
        sink.entered();
        submit(&presenter, b"screen", 2);
        assert!(presenter.submit_control(b"one,"));
        presenter.submit_graphics(7, b"old-7".to_vec());
        presenter.submit_graphics(3, b"img-3".to_vec());
        presenter.submit_graphics(9, b"img-9".to_vec());
        presenter.submit_graphics(7, b"img-7".to_vec());
        presenter.cancel_graphics(9);
        assert!(presenter.submit_control(b"two"));
        sink.block(false);
        presenter.drain(Duration::from_secs(5));
        assert_eq!(texts(&sink), ["first", "img-7", "img-3", "one,two", "screen"]);
    }

    #[test]
    fn paused_graphics_are_withdrawn_and_refused() {
        let sink = Sink::blocked();
        let presenter = sink.presenter();
        submit(&presenter, b"first", 1);
        sink.entered();
        presenter.submit_graphics(1, b"waiting".to_vec());
        presenter.pause_graphics(true);
        presenter.submit_graphics(2, b"refused".to_vec());
        presenter.pause_graphics(false);
        presenter.submit_graphics(3, b"after".to_vec());
        sink.block(false);
        presenter.drain(Duration::from_secs(5));
        assert_eq!(texts(&sink), ["first", "after"]);
    }

    #[test]
    fn the_buffers_go_round_without_being_copied() {
        let sink = Sink::default();
        let presenter = sink.presenter();
        let mut frame = Vec::with_capacity(1 << 20);
        let mut seen = Vec::new();
        for id in 1..=8 {
            frame.extend_from_slice(b"frame");
            seen.push(frame.as_ptr());
            presenter.submit(&mut frame, id);
            assert!(frame.is_empty());
            until(|| presenter.written_id() == id);
        }
        // three go round: the caller's, the mailbox's and the writer's
        seen.sort();
        seen.dedup();
        assert!(seen.len() <= 3, "{}", seen.len());
    }

    /// A writer that fails, or panics, on its first write.
    struct Gone(bool);

    impl Write for Gone {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            assert!(!self.0, "the writer panics");
            Err(std::io::ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_writer_that_fails_or_panics_says_so_and_holds_nobody() {
        for panics in [false, true] {
            let (woken, heard) = mpsc::channel();
            let wake = crate::terminal::wake::Wake::new().unwrap();
            let mut presenter = Presenter::new(Box::new(Gone(panics)), Some(wake.waker())).unwrap();
            std::thread::spawn(move || {
                wake.wait([None, None], None);
                woken.send(()).unwrap();
            });
            submit(&presenter, b"a", 1);
            heard.recv_timeout(Duration::from_secs(10)).expect("no wake");
            assert!(presenter.ended());
            assert!(!presenter.submit_control(b"b"));
            presenter.drain(Duration::from_secs(5));
            presenter.stop();
        }
    }

    /// The writer of the loop's thread: it takes as much as there is room for.
    #[derive(Clone, Default)]
    struct Room(Arc<RoomState>);

    #[derive(Default)]
    struct RoomState {
        room: Mutex<usize>,
        taken: Mutex<Vec<u8>>,
        dead: AtomicBool,
    }

    impl Room {
        fn of(room: usize) -> Self {
            let taker = Self::default();
            *taker.0.room.lock().unwrap() = room;
            taker
        }

        fn taken(&self) -> String {
            String::from_utf8_lossy(&self.0.taken.lock().unwrap()).into_owned()
        }
    }

    impl Write for Room {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if self.0.dead.load(Ordering::SeqCst) {
                return Err(ErrorKind::BrokenPipe.into());
            }
            let mut room = self.0.room.lock().unwrap();
            let n = bytes.len().min(*room);
            if n == 0 {
                return Err(ErrorKind::WouldBlock.into());
            }
            *room -= n;
            self.0.taken.lock().unwrap().extend_from_slice(&bytes[..n]);
            Ok(n)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn with_room(sink: &Sink, room: &Room) -> Presenter {
        sink.presenter().with_direct(Some(Box::new(room.clone())))
    }

    #[test]
    fn a_small_frame_goes_out_on_the_thread_that_submits_it() {
        let (sink, room) = (Sink::default(), Room::of(1000));
        let presenter = with_room(&sink, &room);
        let mut frame = b"small".to_vec();
        presenter.submit(&mut frame, 1);
        assert!(frame.is_empty());
        assert_eq!((presenter.written_id(), presenter.claimed_id()), (1, 1));
        assert_eq!((presenter.presented(), presenter.dropped()), (1, 0));
        assert_eq!(room.taken(), "small");
        assert!(sink.writes().is_empty());
    }

    #[test]
    fn a_big_frame_is_the_threads() {
        let (sink, room) = (Sink::default(), Room::of(1 << 20));
        let presenter = with_room(&sink, &room);
        submit(&presenter, &vec![b'x'; DIRECT + 1], 1);
        until(|| presenter.written_id() == 1);
        assert_eq!(sink.writes().concat().len(), DIRECT + 1);
        assert_eq!(room.taken(), "");
    }

    #[test]
    fn the_rest_of_a_part_written_frame_goes_first_and_cannot_be_replaced() {
        let (sink, room) = (Sink::blocked(), Room::of(3));
        let presenter = with_room(&sink, &room);
        submit(&presenter, b"onetwo", 1);
        assert_eq!((presenter.claimed_id(), presenter.written_id()), (1, 0));
        sink.entered();
        submit(&presenter, b"stale", 2);
        submit(&presenter, b"latest", 3);
        assert!(presenter.submit_control(b"mode"));
        assert_eq!(presenter.dropped(), 1);
        assert!(presenter.cancel_pending());
        submit(&presenter, b"last", 4);
        sink.block(false);
        presenter.drain(Duration::from_secs(10));
        assert_eq!(room.taken(), "one");
        assert_eq!(texts(&sink), ["two", "mode", "last"]);
        assert_eq!((presenter.written_id(), presenter.presented(), presenter.dropped()), (4, 2, 2));
    }

    #[test]
    fn a_resize_cuts_the_rest_short() {
        // the lock is held until the resize has come, so the thread has not begun the rest
        let (sink, room) = (Sink::default(), Room::of(3));
        let presenter = with_room(&sink, &room);
        {
            let mut state = presenter.shared.state();
            let mut frame = b"onetwo".to_vec();
            assert!(presenter.write_now(&mut state, &mut frame, 1));
            presenter.shared.abort.store(true, Ordering::SeqCst);
        }
        presenter.drain(Duration::from_secs(10));
        assert_eq!(sink.writes(), [CUT]);
        assert_eq!((presenter.written_id(), presenter.claimed_id()), (0, 0));
    }

    #[test]
    fn a_full_terminal_leaves_the_frame_to_the_thread() {
        let (sink, room) = (Sink::blocked(), Room::of(0));
        let presenter = with_room(&sink, &room);
        submit(&presenter, b"first", 1);
        sink.entered();
        // the thread is busy: nothing may overtake it, however much room there is now
        *room.0.room.lock().unwrap() = 100;
        submit(&presenter, b"second", 2);
        sink.block(false);
        presenter.drain(Duration::from_secs(10));
        assert_eq!(texts(&sink), ["first", "second"]);
        assert_eq!(room.taken(), "");
        submit(&presenter, b"third", 3);
        assert_eq!(room.taken(), "third");
    }

    #[test]
    fn a_dead_terminal_is_found_by_the_thread() {
        let room = Room::of(100);
        room.0.dead.store(true, Ordering::SeqCst);
        let presenter =
            Presenter::new(Box::new(Gone(false)), None).unwrap().with_direct(Some(Box::new(room)));
        submit(&presenter, b"a", 1);
        until(|| presenter.ended());
        assert_eq!(presenter.written_id(), 0);
    }

    #[test]
    fn whatever_the_room_the_bytes_arrive_whole_and_in_order() {
        // one stream for both writers, as one terminal is
        let room = Room::of(0);
        let shared = room.0.clone();
        struct Both(Arc<RoomState>);
        impl Write for Both {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.taken.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let presenter = Presenter::new(Box::new(Both(shared)), None)
            .unwrap()
            .with_direct(Some(Box::new(room.clone())));
        let mut wanted = String::new();
        for i in 0..2000usize {
            *room.0.room.lock().unwrap() = i * 7 % 13;
            let text = format!("<frame {i}>");
            submit(&presenter, text.as_bytes(), i as u64 + 1);
            wanted += &text;
            presenter.drain(Duration::from_secs(10));
        }
        assert_eq!(room.taken(), wanted);
        assert_eq!(presenter.presented(), 2000);
    }
}
