//! Several apps on one thread, each on a terminal of its own (a view per client), and beside
//! them the work that belongs to none of them: what other threads post, timers and jobs.

use std::collections::VecDeque;
use std::io;
use std::os::fd::BorrowedFd;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use super::{App, Ui};
use crate::anim::Clock;
use crate::core::jobs::{Cancel, Jobs, message};
use crate::core::post::{Inbox, Post};
use crate::terminal::{Terminal, Wake, restore};

/// How soon a view is looked at again whose terminal cannot be waited on.
const BLIND: Duration = Duration::from_millis(16);

/// One app in a host. No other ever has the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(u64);

/// A timer of the host's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TimerId(u64);

/// Why a view left its host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It quit.
    Quit,
    /// The far end of its terminal is gone.
    Closed,
    /// [`AppHost::remove`].
    Removed,
    /// Its frame panicked, saying this. The other views go on.
    Fault(String),
    /// [`AppHost::run`] returned.
    Stopped,
}

struct View<A: App> {
    id: ViewId,
    ui: Ui<A>,
    app: A,
    /// On the host's clock; `None` until something comes in.
    due: Option<Duration>,
    /// Its frames follow one another: what comes in waits for the next.
    paced: bool,
}

struct Timer<A: App, S> {
    id: TimerId,
    due: Duration,
    /// `None` for one that fires once.
    every: Option<Duration>,
    call: Ring<A, S>,
}

/// What a timer runs.
type Ring<A, S> = Box<dyn FnMut(&mut AppHost<A, S>)>;
type OnFault = Box<dyn FnMut(&str)>;
type Call<A, S> = Box<dyn FnOnce(&mut AppHost<A, S>) + Send>;
type OnEnd<A, S> = Box<dyn FnMut(&mut AppHost<A, S>, ViewId, A, Ended)>;

/// Any thread's way to the host's: it wakes a sleeping host.
pub struct HostSender<A: App, S = ()>(Post<Call<A, S>>);

impl<A: App, S> Clone for HostSender<A, S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A: App, S> HostSender<A, S> {
    /// `call` runs on the host's thread in its next pass.
    pub fn post(&self, call: impl FnOnce(&mut AppHost<A, S>) + Send + 'static) {
        self.0.post(Box::new(call));
    }
}

/// Runs several [`App`]s on the thread that calls it, one frame at a time, and sleeps until
/// one of their terminals has something, a view or a timer is due, or work is posted. Each
/// terminal still has a writer thread of its own, so a slow one holds up nobody.
///
/// `S` is what the views share, such as a document. The host has it, and lends it to each app
/// for the time of its frame: see [`AppHost::sharing`].
pub struct AppHost<A: App, S = ()> {
    views: Vec<View<A>>,
    state: Option<S>,
    lend: Option<fn(&mut A) -> &mut Option<S>>,
    timers: Vec<Timer<A, S>>,
    inbox: Inbox<Call<A, S>>,
    /// What the inbox is swapped with, kept for its room.
    arrived: Vec<Call<A, S>>,
    jobs: Jobs<Call<A, S>>,
    /// Given up with the host.
    cancel: Cancel,
    wake: Wake,
    clock: Clock,
    on_end: Option<OnEnd<A, S>>,
    /// Ends `on_end` has yet to hear of.
    ended: VecDeque<(ViewId, A, Ended)>,
    telling: bool,
    on_fault: Option<OnFault>,
    /// Ids given out.
    started: u64,
    passes: u64,
    stopping: bool,
}

impl<A: App + 'static> AppHost<A> {
    /// A host of views that share nothing through it.
    pub fn new() -> io::Result<Self> {
        Self::build(None, None)
    }
}

impl<A: App + 'static, S: 'static> AppHost<A, S> {
    /// A host of views that share `state`. `lend` names where an app keeps it: it is there
    /// during the app's frames, and `None` between them.
    pub fn sharing(state: S, lend: fn(&mut A) -> &mut Option<S>) -> io::Result<Self> {
        Self::build(Some(state), Some(lend))
    }

    fn build(state: Option<S>, lend: Option<fn(&mut A) -> &mut Option<S>>) -> io::Result<Self> {
        let wake = Wake::new()?;
        let inbox: Inbox<Call<A, S>> = Inbox::default();
        inbox.set_waker(wake.waker());
        Ok(Self {
            views: Vec::new(),
            state,
            lend,
            timers: Vec::new(),
            jobs: Jobs::new(inbox.sender()),
            inbox,
            arrived: Vec::new(),
            cancel: Cancel::default(),
            wake,
            clock: Clock::default(),
            on_end: None,
            ended: VecDeque::new(),
            telling: false,
            on_fault: None,
            started: 0,
            passes: 0,
            stopping: false,
        })
    }

    /// The clock timers and frames are due on: a test sets a virtual one.
    pub fn set_clock(&mut self, clock: Clock) {
        self.clock = clock;
    }

    pub fn clock_mut(&mut self) -> &mut Clock {
        &mut self.clock
    }

    /// What the views share; `None` for a host made without.
    pub fn state_mut(&mut self) -> Option<&mut S> {
        self.state.as_mut()
    }

    pub fn sender(&self) -> HostSender<A, S> {
        HostSender(self.inbox.sender())
    }

    /// `call` hears of each view that leaves, with its app, after its terminal was given
    /// back. A host that is dropped says nothing.
    pub fn on_end(&mut self, call: impl FnMut(&mut Self, ViewId, A, Ended) + 'static) {
        self.on_end = Some(Box::new(call));
    }

    /// `call` hears of what panicked outside any view: posted work, a timer, a job. Without
    /// it that goes to stderr.
    pub fn on_fault(&mut self, call: impl FnMut(&str) + 'static) {
        self.on_fault = Some(Box::new(call));
    }

    // ---- views -------------------------------------------------------------------------

    /// Connects `ui` to `terminal` and runs `app` on it from the next pass on.
    pub fn add(
        &mut self,
        mut ui: Ui<A>,
        app: A,
        terminal: impl Terminal + 'static,
    ) -> io::Result<ViewId> {
        ui.connect(terminal)?;
        self.started += 1;
        let id = ViewId(self.started);
        let due = Some(self.clock.now());
        self.views.push(View { id, ui, app, due, paced: false });
        self.wake.waker().wake();
        Ok(id)
    }

    /// Ends a view; `false` when the host has none of that id.
    pub fn remove(&mut self, id: ViewId) -> bool {
        let Some(at) = self.find(id) else { return false };
        self.end(at, Ended::Removed);
        true
    }

    /// The views, in the order they were added.
    pub fn views(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.views.iter().map(|view| view.id)
    }

    pub fn len(&self) -> usize {
        self.views.len()
    }

    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// A view to change from outside its own frames; it has its next in the next pass. What
    /// is shared is not lent to the app here.
    pub fn view_mut(&mut self, id: ViewId) -> Option<(&mut Ui<A>, &mut A)> {
        let now = self.clock.now();
        let at = self.find(id)?;
        let view = &mut self.views[at];
        view.due = Some(now);
        view.paced = false;
        self.wake.waker().wake();
        Some((&mut view.ui, &mut view.app))
    }

    fn find(&self, id: ViewId) -> Option<usize> {
        self.views.iter().position(|view| view.id == id)
    }

    fn end(&mut self, at: usize, why: Ended) {
        let View { id, ui, app, .. } = self.views.remove(at);
        // gives the terminal back
        if let Err(what) = contained(|| drop(ui)) {
            self.fault(&what);
        }
        self.ended.push_back((id, app, why));
        self.tell();
    }

    /// Tells `on_end` of the ends, one after the other: a view it ends itself is heard of
    /// when it returns.
    fn tell(&mut self) {
        if self.telling {
            return;
        }
        self.telling = true;
        while let Some((id, app, why)) = self.ended.pop_front() {
            let Some(mut call) = self.on_end.take() else { continue };
            if let Err(what) = contained(|| call(self, id, app, why)) {
                self.fault(&what);
            }
            // unless it set another
            self.on_end.get_or_insert(call);
        }
        self.telling = false;
    }

    // ---- timers and jobs ---------------------------------------------------------------

    /// Runs `call` once, `delay` from now.
    pub fn after(&mut self, delay: Duration, call: impl FnOnce(&mut Self) + 'static) -> TimerId {
        let mut call = Some(call);
        self.list(
            delay,
            None,
            Box::new(move |host| {
                if let Some(call) = call.take() {
                    call(host);
                }
            }),
        )
    }

    /// Runs `call` every `interval`. A late one runs once, and the next is due where it
    /// would have been. `None` for an interval of nothing.
    pub fn every(
        &mut self,
        interval: Duration,
        call: impl FnMut(&mut Self) + 'static,
    ) -> Option<TimerId> {
        (!interval.is_zero()).then(|| self.list(interval, Some(interval), Box::new(call)))
    }

    /// Stops a timer, also one due in the pass that is running; nothing for one that ended.
    pub fn cancel(&mut self, id: TimerId) {
        self.timers.retain(|timer| timer.id != id);
    }

    /// When the next timer is due, on the host's clock.
    pub fn next_due(&self) -> Option<Duration> {
        self.timers.iter().map(|timer| timer.due).min()
    }

    fn list(
        &mut self,
        delay: Duration,
        every: Option<Duration>,
        call: Box<dyn FnMut(&mut Self)>,
    ) -> TimerId {
        self.started += 1;
        let id = TimerId(self.started);
        let due = self.clock.now().saturating_add(delay);
        self.timers.push(Timer { id, due, every, call });
        self.wake.waker().wake();
        id
    }

    /// Runs `work` on a thread of its own, and `done` here with what it answered, or with
    /// what it panicked with. Neither runs once the host is dropped.
    pub fn spawn<R: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Cancel) -> R + Send + 'static,
        done: impl FnOnce(&mut Self, Result<R, String>) + Send + 'static,
    ) {
        let job = move |cancel: &Cancel| -> Call<A, S> {
            let answer = catch_unwind(AssertUnwindSafe(|| work(cancel)));
            Box::new(move |host| done(host, answer.map_err(|panic| message(&*panic))))
        };
        // for a thread that could not be had
        let fault = |what: String| -> Call<A, S> { Box::new(move |host| host.fault(&what)) };
        self.jobs.spawn(self.cancel.clone(), job, fault);
    }

    /// From now on jobs wait for [`AppHost::run_held_jobs`], so that a test says when they
    /// end.
    pub fn hold_jobs(&mut self) {
        self.jobs.hold();
    }

    pub fn run_held_jobs(&mut self) {
        self.jobs.run_held();
    }

    fn fault(&mut self, what: &str) {
        match &mut self.on_fault {
            // a handler that panics has nowhere left to be told of
            Some(call) => _ = contained(|| call(what)),
            None => eprintln!("qxtui: the host's work failed: {what}"),
        }
    }

    // ---- the loop ----------------------------------------------------------------------

    /// Makes [`AppHost::run`] return after the pass it is in.
    pub fn stop(&mut self) {
        self.stopping = true;
    }

    /// Runs the views and the work until [`AppHost::stop`], then ends the views. It sleeps
    /// while there is nothing to do.
    pub fn run(&mut self) {
        loop {
            self.run_once();
            if self.stopping {
                break;
            }
            self.sleep();
        }
        while !self.views.is_empty() {
            self.end(0, Ended::Stopped);
        }
        self.stopping = false;
    }

    /// One pass: what was posted and the timers that are due, then a frame for each view that
    /// has something to do. Never waits. `true` when anything ran.
    pub fn run_once(&mut self) -> bool {
        self.passes += 1;
        // before the inbox is read: a post behind it wakes again
        self.wake.wait([None, None], Some(Duration::ZERO));
        let ready = self.ready();
        // what the work changed may show in every view
        let work = self.run_work();
        let mut ran = work;
        let ids: Vec<ViewId> = self.views().collect();
        for id in ids {
            // a view may have ended with an earlier one
            let Some(at) = self.find(id) else { continue };
            if self.gone(at) {
                self.end_gone(at);
                ran = true;
                continue;
            }
            let now = self.clock.now();
            let view = &mut self.views[at];
            let came = ready.contains(&id) && !view.paced;
            if !work && !came && view.due.is_none_or(|due| now < due) {
                continue;
            }
            ran = true;
            self.frame(at, now);
        }
        ran
    }

    /// The views whose terminals have something.
    fn ready(&mut self) -> Vec<ViewId> {
        let (ids, fds): (Vec<ViewId>, Vec<BorrowedFd<'_>>) = self
            .views
            .iter()
            .flat_map(|view| {
                let fds = view.ui.terminal_fds().into_iter().flatten();
                fds.map(move |fd| (view.id, fd))
            })
            .unzip();
        let mut ready: Vec<ViewId> =
            Wake::readable(&fds, Some(Duration::ZERO)).into_iter().map(|at| ids[at]).collect();
        ready.dedup();
        // the terminal takes note of what woke it
        for view in &mut self.views {
            if ready.contains(&view.id) {
                view.ui.look_at_terminal();
            }
        }
        ready
    }

    /// The posted calls and due timers, until none are left.
    fn run_work(&mut self) -> bool {
        let mut ran = false;
        loop {
            let mut arrived = std::mem::take(&mut self.arrived);
            while self.inbox.take(&mut arrived) {
                for call in arrived.drain(..) {
                    ran = true;
                    if let Err(what) = contained(|| call(self)) {
                        self.fault(&what);
                    }
                }
            }
            self.arrived = arrived;
            if !self.run_timers() {
                return ran;
            }
            ran = true;
        }
    }

    fn run_timers(&mut self) -> bool {
        let now = self.clock.now();
        let mut due: Vec<(Duration, TimerId)> = self
            .timers
            .iter()
            .filter(|timer| timer.due <= now)
            .map(|timer| (timer.due, timer.id))
            .collect();
        // by when they were due, and as they were added where that is the same
        due.sort_unstable_by_key(|&(at, id)| (at, id.0));
        for &(_, id) in &due {
            // an earlier one may have cancelled it
            let Some(at) = self.timers.iter().position(|timer| timer.id == id) else { continue };
            let mut timer = self.timers.remove(at);
            if let Some(every) = timer.every {
                // the periods the loop was too busy for are passed over
                let missed = (now - timer.due).as_nanos() / every.as_nanos() + 1;
                let ahead = every.as_nanos() * missed;
                timer.due = timer.due.saturating_add(nanos(ahead));
                // back before it runs, so that it can cancel itself
                let mut call = std::mem::replace(&mut timer.call, Box::new(|_| {}));
                self.timers.insert(at, timer);
                if let Err(what) = contained(|| call(self)) {
                    self.fault(&what);
                }
                if let Some(timer) = self.timers.iter_mut().find(|timer| timer.id == id) {
                    timer.call = call;
                }
            } else if let Err(what) = contained(|| (timer.call)(self)) {
                self.fault(&what);
            }
        }
        !due.is_empty()
    }

    fn gone(&self, at: usize) -> bool {
        let ui = &self.views[at].ui;
        ui.quitting() || ui.terminal_gone()
    }

    fn end_gone(&mut self, at: usize) {
        let why = if self.views[at].ui.quitting() { Ended::Quit } else { Ended::Closed };
        self.end(at, why);
    }

    fn frame(&mut self, at: usize, started: Duration) {
        let view = &mut self.views[at];
        if view.ui.terminal_blind() {
            // nothing says when it has input, so it is asked before each frame
            view.ui.look_at_terminal();
        }
        let (ui, app, lend) = (&mut view.ui, &mut view.app, self.lend);
        if let Some(lend) = lend {
            std::mem::swap(lend(app), &mut self.state);
        }
        // beats of a drag's scrolling slept through off every edge are over before the input
        // that may put it back on one is read
        ui.pass_drag_beats();
        let began = ui.clock_mut().now();
        let done = contained(|| ui.turn(app));
        if let Some(lend) = lend {
            std::mem::swap(lend(app), &mut self.state);
        }
        if let Err(what) = done {
            self.end(at, Ended::Fault(what));
            return;
        }
        if self.gone(at) {
            self.end_gone(at);
            return;
        }
        let now = self.clock.now();
        let view = &mut self.views[at];
        let mut limit = view.ui.sleep_limit();
        if view.ui.terminal_blind() {
            // only a frame finds its input, so another is soon due
            limit = Some(limit.map_or(BLIND, |limit| limit.min(BLIND)));
        }
        view.paced = view.ui.frames_follow();
        let beat = view.ui.until_beat(began);
        view.due = if !view.paced {
            limit.map(|limit| now.saturating_add(limit))
        } else if let Some(left) = beat {
            Some(now.saturating_add(left))
        } else {
            Some(started.saturating_add(view.ui.frame_time()).max(now))
        };
    }

    /// Sleeps until there is something for a pass to do.
    fn sleep(&mut self) {
        let now = self.clock.now();
        let mut due = self.next_due();
        let mut fds = Vec::new();
        for view in &self.views {
            // a paced view's next frame is due soon, and hears what came in then
            if !view.paced {
                if view.ui.quitting() || view.ui.terminal_gone() {
                    return;
                }
                fds.extend(view.ui.terminal_fds().into_iter().flatten());
            }
            due = [due, view.due].into_iter().flatten().min();
        }
        let limit = due.map(|at| at.saturating_sub(now));
        if limit != Some(Duration::ZERO) {
            self.wake.sleep(&fds, limit);
        }
    }

    /// How many passes there have been.
    pub fn passes(&self) -> u64 {
        self.passes
    }
}

impl<A: App, S> Drop for AppHost<A, S> {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn nanos(n: u128) -> Duration {
    Duration::new(u64::try_from(n / 1_000_000_000).unwrap_or(u64::MAX), (n % 1_000_000_000) as u32)
}

/// `call`, with what it panicked with in place of the panic.
fn contained<T>(call: impl FnOnce() -> T) -> Result<T, String> {
    restore::catching(|| catch_unwind(AssertUnwindSafe(call))).map_err(|panic| message(&*panic))
}

#[cfg(test)]
mod tests;
