//! The frame loop over a terminal, and handing the terminal to another program and back.

use std::io;
use std::os::fd::BorrowedFd;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus};
use std::time::Duration;

use super::beat::Timing;
use super::told::{self, Told};
use super::{App, Ui, next_bit};
use crate::anim::Clock;
use crate::geom::Size;
use crate::render::drawing::area;
use crate::render::shapes::Named;
use crate::render::{CellBuffer, FramePacer, RenderResult, Renderer};
use crate::terminal::pictures::cells::{Pace, Screen, Way};
use crate::terminal::pictures::monotonic;
use crate::terminal::sequences::{SHIFT_MOUSE_OFF, SHIFT_MOUSE_ON};
use crate::terminal::{KeyParser, PointerShape, Presenter, Terminal};

/// How long a frame of the old screen may take before the terminal is handed on or entered
/// again.
const DRAIN: Duration = Duration::from_secs(1);
/// How often a lone Esc is looked at again.
const ESC_WAIT: Duration = Duration::from_millis(16);
/// How often watched values are asked for while nothing else wakes the loop.
const LIVE_POLL: Duration = Duration::from_millis(250);
/// The least time between two frames of a screen nobody sees. It may still be read, by a search
/// or by another program.
const UNSEEN: Duration = Duration::from_millis(250);

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

pub(super) type Runner = Box<dyn FnMut(&mut Command) -> Option<i32>>;

pub(super) struct Host {
    pub(super) terminal: Box<dyn Terminal>,
    pub(super) presenter: Presenter,
    pub(super) parser: KeyParser,
    pub(super) told: Told,
    pub(super) pacer: Option<FramePacer>,
    /// What the terminal said of the next frame's time when the last turn ended.
    pub(super) pace: Pace,
    timing: Timing,
    /// What the clock that doesn't jump showed when the `Ui`'s stood at 0, in nanoseconds.
    pub(super) zero: u64,
    /// No frame of a screen nobody sees goes out before this.
    unseen_until: Duration,
    out: Vec<u8>,
    frames: u64,
    /// The screen where the terminal takes it without escape codes.
    screen: Screen,
    /// The keyboard protocol flags pushed on the terminal; 0 for none.
    pub(super) flags: u8,
    /// Set by the first frame: the protocol keeps its flags per screen, so none are pushed
    /// before the app is on the one it runs on.
    pub(super) framed: bool,
    /// It was told that drops are taken.
    pub(super) takes_drops: bool,
    /// The same for drags the terminal may be asked to start.
    pub(super) offers_drags: bool,
}

impl Host {
    /// Gets `cells` to the terminal at `now`, over memory it shares or with what is appended to
    /// `out`; `None` when that has to be tried again.
    pub(super) fn show(
        &mut self,
        renderer: &mut Renderer,
        cells: &mut CellBuffer,
        named: &Named,
        out: &mut Vec<u8>,
        now: Duration,
    ) -> Option<RenderResult> {
        let drawn = area::needed(cells.shapes(), &named.drawings);
        match self.screen.way(Size::new(cells.width(), cells.height()), drawn) {
            Way::Wait => Some(RenderResult::default()),
            Way::Share(place) => {
                let moved = renderer.take_moved();
                let before = self.screen.frame();
                let shown = (&mut *cells, named);
                let result =
                    self.screen.share(place, shown, renderer.caret, moved, &self.presenter);
                // one nobody took counts too: it is tried again
                if self.screen.frame() != before && self.screen.unseen() {
                    self.unseen_until = now.saturating_add(UNSEEN);
                }
                result
            }
            Way::Print { anew } => {
                if anew {
                    renderer.forget();
                }
                if !self.make_way(renderer) {
                    return None;
                }
                let result = renderer.render(cells, out, false);
                self.screen.printed(self.frames + 1);
                Some(result)
            }
        }
    }

    pub(super) fn draws_shapes(&self) -> bool {
        self.screen.draws_shapes()
    }

    pub(super) fn draws_drawings(&self) -> bool {
        self.screen.draws_drawings()
    }

    pub(super) fn drawing_room(&self) -> usize {
        self.screen.drawing_room()
    }

    pub(super) fn draws_texts(&self) -> bool {
        self.screen.draws_texts()
    }

    pub(super) fn cell_size(&self) -> Option<(u16, u16)> {
        self.screen.cell_size()
    }

    pub(super) fn mask_size(&self) -> Option<(u16, u16)> {
        self.screen.mask_size()
    }

    pub(super) fn over_size(&self) -> Option<(u16, u16)> {
        self.screen.over_size()
    }

    pub(super) fn shows_among(&self) -> bool {
        self.screen.shows_among()
    }

    pub(super) fn glides(&self) -> bool {
        self.screen.glides()
    }

    /// Whether [`Host::show`] has something to do though nothing changed.
    pub(super) fn due(&self) -> bool {
        self.screen.due()
    }

    /// Whether a frame waits, for nobody sees the screen and the last one was a moment ago.
    pub(super) fn holds_back(&self, now: Duration) -> bool {
        // nothing is held back that the terminal waits for
        now < self.unseen_until && self.screen.unseen() && !self.due()
    }

    /// The `Ui`'s clock is `clock` from now on.
    pub(super) fn set_clock(&mut self, clock: Clock) {
        self.zero = monotonic().saturating_sub(nanos(clock.now()));
    }

    /// Before a frame is made: false when it has to wait, for the writer holds one that
    /// cannot be taken back.
    fn make_way(&self, renderer: &mut Renderer) -> bool {
        renderer.make_room_to_hold();
        if self.presenter.waiting() {
            if !renderer.can_undo() {
                return false;
            }
            // false when the writer has just taken it
            if self.presenter.cancel_pending() {
                renderer.undo();
            }
        }
        if self.presenter.busy() {
            renderer.hold();
        }
        true
    }

    /// Or a terminal would go on telling a shell of drags.
    fn refuse_drops(&mut self) {
        if self.takes_drops {
            self.presenter.submit_control(crate::terminal::drops::REFUSE_ALL);
            self.presenter.drain(DRAIN);
        }
        if self.offers_drags {
            self.presenter.submit_control(crate::terminal::drops::OFFER_OFF);
            self.presenter.drain(DRAIN);
        }
    }

    /// Gives the terminal back, after all that was made for it.
    fn leave(&mut self) {
        self.screen.close();
        self.refuse_drops();
        self.presenter.stop();
        _ = self.terminal.exit(false);
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.leave();
    }
}

impl<A: App> Ui<A> {
    /// Takes `terminal` over: from here on [`Ui::turn`] reads it and writes to it. It is
    /// given back when the `Ui` is dropped.
    pub fn connect(&mut self, terminal: impl Terminal + 'static) -> io::Result<()> {
        let mut terminal: Box<dyn Terminal> = Box::new(terminal);
        terminal.enter()?;
        let local = terminal.is_local();
        let waker = terminal.waker();
        self.work.set_waker(waker.clone());
        let presenter =
            Presenter::new(terminal.writer(), Some(waker))?.with_direct(terminal.direct_writer());
        // the size it starts at is no resize, with a repaint to follow
        let size = terminal.size();
        if size != self.size {
            self.size = size;
            self.take_size();
        } else if !self.order.is_empty() {
            // a frame made before there was a terminal is on no screen
            self.renderer.resync();
            self.needs_layout = true;
            self.invalidate_all();
        }
        self.forget_keyboard();
        self.host = Some(Box::new(Host {
            terminal,
            presenter,
            parser: told::parser(),
            told: Told::default(),
            pacer: FramePacer::new(self.frame_rate),
            pace: Pace::Own,
            timing: Timing::default(),
            zero: monotonic().saturating_sub(nanos(self.timers.clock.now())),
            unseen_until: Duration::ZERO,
            out: Vec::new(),
            frames: 0,
            screen: self.gallery.screen(),
            flags: 0,
            framed: false,
            takes_drops: self.accepts_drops(),
            offers_drags: self.offers_file_drags(),
        }));
        self.submit_modes();
        self.find_clipboard(local);
        self.connect_pictures();
        Ok(())
    }

    pub(in crate::core) fn connect_pictures(&mut self) {
        if let Some(host) = &mut self.host {
            let now = self.timers.clock.now();
            self.gallery.connect(&host.presenter, &*host.terminal, now);
        }
    }

    /// The size of a cell in the pixels of the display, where the terminal that shares the
    /// screen's cells says it: what a picture shown one pixel to a pixel is made for.
    pub fn device_cell(&self) -> Option<Size> {
        let (width, height) = self.host.as_ref()?.cell_size()?;
        Some(Size::new(width.into(), height.into()))
    }

    /// The same where that terminal paints masks too: what [`Mask`](crate::render::Mask)s
    /// have to be made for to be painted.
    pub fn mask_cell(&self) -> Option<Size> {
        let (width, height) = self.host.as_ref()?.mask_size()?;
        Some(Size::new(width.into(), height.into()))
    }

    /// The size of a cell in pixels, 0 by 0 where the terminal doesn't say.
    pub fn cell_pixels(&self) -> Size {
        let none = Size::new(0, 0);
        let Some(host) = &self.host else { return none };
        let (w, h) = host.parser.cell_pixels();
        if w > 0 && h > 0 {
            return Size::new(w, h);
        }
        let told = host.terminal.identity().map_or(none, |its| its.cell);
        if told.w > 0 && told.h > 0 {
            return told;
        }
        // foot answers for the window only; a cell under 4 pixels is not one
        let ((w, h), size) = (host.parser.window_pixels(), self.size);
        let cell = Size::new(w / size.w.max(1), h / size.h.max(1));
        if cell.w >= 4 && cell.h >= 4 { cell } else { none }
    }

    /// Runs the app until [`Ui::quit`] or the terminal's end. It sleeps while there is
    /// nothing to do.
    pub fn run(&mut self, app: &mut A) {
        self.quitting = false;
        while !self.quitting {
            let started = self.timers.clock.now();
            self.turn(app);
            let work = self.timers.clock.now().saturating_sub(started);
            let (busy, limit) = (self.frames_follow(), self.sleep_limit());
            let beat = self.until_beat(started);
            let Some(host) = &mut self.host else { return };
            if self.quitting || host.terminal.closed() || host.presenter.ended() {
                return;
            }
            // only frames that follow one another are paced: input ends a sleep at once
            if busy && let Some(pacer) = &mut host.pacer {
                let (work, resized) =
                    (work.as_secs_f64() * 1000.0, || host.terminal.resize_pending());
                match beat {
                    Some(left) => pacer.rest(work, left, resized),
                    None => pacer.pace(work, resized),
                }
            }
            if limit != Some(Duration::ZERO) {
                host.terminal.wait(limit);
                self.pass_drag_beats();
            }
        }
    }

    /// Makes [`Ui::run`] return after the frame it is in.
    pub fn quit(&mut self) {
        self.quitting = true;
    }

    /// One frame over the terminal: reads what is there, runs the frame and sends it. Never
    /// waits.
    pub fn turn(&mut self, app: &mut A) {
        let now = self.timers.clock.now().as_millis() as u64;
        if let Some(host) = &mut self.host
            && !host.framed
        {
            host.framed = true;
            self.ask_keyboard(false);
        }
        let Some(host) = &mut self.host else { return };
        let mut read = [0; 4096];
        loop {
            let n = host.terminal.read(&mut read);
            if n == 0 {
                break;
            }
            host.parser.feed(&read[..n], now);
        }
        self.gallery.hear(&mut host.parser, &*host.terminal);
        self.heed_terminal();
        let Some(host) = &mut self.host else { return };
        if host.terminal.take_resize() {
            self.ask_cell_size();
            let Some(host) = &mut self.host else { return };
            host.presenter.abort_in_flight();
            host.screen.cut();
            let Size { w, h } = host.terminal.size();
            self.resize(w, h);
        }
        self.settle(app);
        self.deliver_posted(app);
        self.hand_out_input(app, now);

        let Some(host) = &mut self.host else { return };
        host.screen.go_on_leaving(&host.presenter);
        let mut out = std::mem::take(&mut host.out);
        self.compose(app, &mut out);
        self.shape_pointer(app);
        self.answer_drop();
        self.show_drag_picture();
        let Some(host) = &mut self.host else { return };
        // ahead of the frame, as the clipboard's sequence is what a handler asked for
        if !self.clipboard.control.is_empty() {
            host.presenter.submit_control(&self.clipboard.control);
            self.clipboard.control.clear();
        }
        if !out.is_empty() {
            host.frames += 1;
            host.presenter.submit(&mut out, host.frames);
        }
        host.out = out;
        let waits = self.pending() || self.ask_again || self.animating();
        if let Some(host) = &mut self.host {
            host.pace = host.screen.pace(waits);
        }
    }

    /// How long the frame waits that follows the one begun at `began`, which has just ended,
    /// where the screen's own beat is known and followed. For each frame, also the last.
    pub(super) fn until_beat(&mut self, began: Duration) -> Option<Duration> {
        let follows = self.follows_screen && self.frames_follow();
        let now = self.timers.clock.now();
        let host = self.host.as_mut()?;
        let (true, Pace::Screen(beat)) = (follows, host.pace) else {
            host.timing.stop();
            return None;
        };
        let on_its_clock = |time| host.zero.saturating_add(nanos(time));
        let now = on_its_clock(now);
        let next = host.timing.next(beat, on_its_clock(began), now);
        Some(Duration::from_nanos(next.saturating_sub(now)))
    }

    /// The time from frame to frame at the app's own rate.
    pub(super) fn frame_time(&self) -> Duration {
        Duration::from_nanos((1e9 / self.frame_rate) as u64)
    }

    /// Nobody sees the screen: nothing moves on it, and what changes gets there now and then.
    fn unseen(&self) -> bool {
        self.host.as_ref().is_some_and(|host| host.pace == Pace::Hidden)
    }

    fn hand_out_input(&mut self, app: &mut A, now: u64) {
        let Some(host) = &mut self.host else { return };
        host.parser.flush(now);
        self.hand_out_between(app);
        self.begin_keys(app);
        while !self.quitting {
            self.hear_focus_loss(app);
            let Some(key) = self.host.as_mut().and_then(|host| host.parser.read_key()) else {
                break;
            };
            // a release of a key not held is heard by nobody
            if self.store.keys.apply(&key) || !key.is_release() {
                self.dispatch_key(app, &key);
            }
        }
        while !self.quitting {
            self.hand_out_between(app);
            let Some(event) = self.host.as_mut().and_then(|host| host.parser.read_mouse()) else {
                break;
            };
            self.dispatch_mouse(app, &event);
        }
    }

    /// What was said of drags, and pasted, since the last mouse event handed out.
    fn hand_out_between(&mut self, app: &mut A) {
        while !self.quitting {
            let Some(event) = self.host.as_mut().and_then(|host| host.parser.read_drop()) else {
                break;
            };
            self.dispatch_drop(app, event);
        }
        self.hand_out_pastes(app);
    }

    /// Pastes nobody takes are typed as keys.
    fn hand_out_pastes(&mut self, app: &mut A) {
        while let Some(text) = self.host.as_mut().and_then(|host| host.parser.read_paste()) {
            if !self.drop_pasted(app, &text)
                && !self.dispatch_paste(app, &text)
                && let Some(host) = &mut self.host
            {
                host.parser.feed_as_keys(&text);
            }
        }
    }

    /// How long the loop may sleep; `None` until something wakes it.
    pub(in crate::core) fn sleep_limit(&self) -> Option<Duration> {
        // keys can be left over: a paste nobody took behind the last mouse event
        let keys = self.host.as_ref().is_some_and(|host| host.parser.has_keys());
        let unseen = self.unseen();
        if self.frames_follow() || self.ask_again && !unseen || keys {
            return Some(Duration::ZERO);
        }
        let mut due = self.next_deadline();
        if unseen && let Some(host) = &self.host {
            let waits = self.pending() || self.ask_again;
            // where a transition ends is a change like any other
            let ends = [self.timers.next_end(), self.overlays.next_end()];
            let held = waits.then_some(host.unseen_until);
            due = ends.into_iter().chain([held, due]).flatten().min();
        }
        let now = self.timers.clock.now();
        let mut due = due.map(|at| at.saturating_sub(now).max(Duration::from_millis(1)));
        if self.live_poll && self.watching() {
            due = Some(due.map_or(LIVE_POLL, |due| due.min(LIVE_POLL)));
        }
        if self.host.as_ref().is_some_and(|host| host.parser.has_pending()) {
            return Some(due.map_or(ESC_WAIT, |due| due.min(ESC_WAIT)));
        }
        due
    }

    /// What a host of several `Ui`s sleeps on for this one.
    pub(super) fn terminal_fds(&self) -> [Option<BorrowedFd<'_>>; 3] {
        self.host.as_ref().map_or([None; 3], |host| host.terminal.fds())
    }

    /// Its terminal does not tell what to sleep on.
    pub(super) fn terminal_blind(&self) -> bool {
        self.terminal_fds().iter().all(Option::is_none)
    }

    /// Lets the terminal take note of what woke it, without waiting.
    pub(super) fn look_at_terminal(&mut self) {
        if let Some(host) = &mut self.host {
            host.terminal.wait(Some(Duration::ZERO));
        }
    }

    /// The far end is gone, or nothing can be written to it any more.
    pub(super) fn terminal_gone(&self) -> bool {
        self.host.as_ref().is_some_and(|h| h.terminal.closed() || h.presenter.ended())
    }

    pub(super) fn quitting(&self) -> bool {
        self.quitting
    }

    /// Whether the next frame has something to do without anything coming in.
    pub(super) fn frames_follow(&self) -> bool {
        let leaving = self.host.as_ref().is_some_and(|host| host.screen.leaving());
        leaving || !self.unseen() && (self.pending() || self.animating())
    }

    /// Whether something changed that is not on the screen yet.
    fn pending(&self) -> bool {
        // marks under an overlay that hides them wait for it to close, and are no work until then
        let marked = next_bit(&self.dirty, self.first_painted()).is_some();
        let changed = self.needs_layout || self.tree_changed || self.resized;
        marked || changed || self.overlays.changed || self.unsent
    }

    /// Waits until all that was sent is on the terminal: at most a second, and without a limit
    /// on a virtual clock, which stands still meanwhile.
    pub fn drain(&self) {
        let limit = match self.timers.clock {
            Clock::Real(_) => DRAIN,
            // a test reads the output next, however late a loaded machine lets the writer be
            Clock::Virtual(_) => Duration::MAX,
        };
        if let Some(host) = &self.host {
            host.presenter.drain(limit);
        }
    }

    /// Asks the terminal for a mode by its sequence, now and each time it is entered again.
    pub fn ask_mode(&mut self, on: &'static [u8]) {
        if !self.modes.contains(&on) {
            self.modes.push(on);
            if let Some(host) = &mut self.host {
                host.presenter.submit_control(on);
            }
        }
    }

    /// Has the mouse come with Shift too (Shift+click, Shift+wheel), where the terminal knows
    /// XTSHIFTESCAPE; others go on keeping it for selecting their own text, and lose nothing.
    /// Off from the start.
    pub fn shift_mouse(&mut self, on: bool) {
        if self.shift_mouse == on {
            return;
        }
        self.shift_mouse = on;
        if let Some(host) = &mut self.host {
            if on {
                host.terminal.asks_shift_mouse();
            }
            let bytes = if on { SHIFT_MOUSE_ON } else { SHIFT_MOUSE_OFF };
            host.presenter.submit_control(bytes);
        }
    }

    /// Tells the terminal the pointer's shape when it is another than it was told.
    fn shape_pointer(&mut self, app: &A) {
        let shape = if self.pointer_shapes { self.wanted_shape(app) } else { None };
        if shape == self.pointer_shape {
            return;
        }
        let Some(host) = &mut self.host else { return };
        self.pointer_shape = shape;
        host.terminal.sets_pointer();
        host.presenter.submit_control(PointerShape::sequence(shape));
    }

    fn submit_modes(&mut self) {
        // a terminal entered again has its own pointer
        self.pointer_shape = None;
        let offer = self.offers_file_drags().then(|| self.file_drag_offer());
        if let Some(host) = &mut self.host {
            for on in &self.modes {
                host.presenter.submit_control(on);
            }
            if self.paste_into_inputs && !self.modes.contains(&super::input::PASTE_ON) {
                host.presenter.submit_control(super::input::PASTE_ON);
            }
            // an app may have asked before there was a terminal
            if let Some(offer) = offer {
                host.presenter.submit_control(&offer);
            }
            if self.shift_mouse {
                host.terminal.asks_shift_mouse();
                host.presenter.submit_control(SHIFT_MOUSE_ON);
            }
        }
    }

    /// Lets the host run external programs itself; the terminal is left alone then.
    pub fn set_runner(&mut self, run: impl FnMut(&mut Command) -> Option<i32> + 'static) {
        self.runner = Some(Box::new(run));
    }

    /// Hands the terminal to `command`, waits for it and takes the terminal back. Answers
    /// its exit code, 128 and the signal's number for one a signal ended, `None` when it did
    /// not start. With `keep_screen` the last frame stays up while it starts.
    pub fn run_external(&mut self, command: &mut Command, keep_screen: bool) -> Option<i32> {
        self.cancel_tooltip();
        if let Some(run) = &mut self.runner {
            return run(command);
        }
        self.gallery.suspend();
        if let Some(host) = &mut self.host {
            host.refuse_drops();
            host.presenter.drain(DRAIN);
            host.presenter.pause_graphics(true);
            _ = host.terminal.exit(keep_screen);
            host.terminal.suspend();
        }
        let status = command.status();
        if let Some(host) = &mut self.host {
            host.terminal.resume();
        }
        self.enter_again(true);
        let code = |status: ExitStatus| status.code().or(status.signal().map(|n| 128 + n));
        status.ok().and_then(code)
    }

    /// The terminal was swapped or came back, as a detached session's does: every mode is
    /// asked for again and the next frame sends everything.
    pub fn reattach(&mut self) {
        self.cancel_tooltip();
        if let Some(host) = &mut self.host {
            // the old screen's frame must not land after entering clears
            host.presenter.drain(DRAIN);
            host.parser.forget_probes();
        }
        self.forget_drops();
        self.forget_keyboard();
        self.enter_again(false);
    }

    /// The terminal is the `same` as before, or nothing it said holds any more.
    fn enter_again(&mut self, same: bool) {
        if let Some(host) = &mut self.host {
            _ = host.terminal.enter();
            host.presenter.pause_graphics(false);
        }
        self.submit_modes();
        let terminal = self.host.as_ref().map(|host| &*host.terminal);
        self.gallery.entered(same, terminal, self.timers.clock.now());
        self.ask_keyboard(true);
        // behind the other questions: an answer of its own must not end theirs
        self.enter_again_as_told(same);
        // keys went up while the terminal was away
        self.release_keys();
        self.renderer.resync();
        self.needs_layout = true;
        self.invalidate_all();
        // a release may have gone to whoever had the terminal
        self.release_pressed();
        if let Some(left) = self.store.hovered.take() {
            self.invalidate(left);
        }
    }
}
