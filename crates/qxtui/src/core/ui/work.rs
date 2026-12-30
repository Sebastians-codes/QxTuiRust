//! What reaches the frame thread from outside it: messages, jobs with their answers, and pictures
//! that have got to the terminal.

use std::any::Any;
use std::time::Duration;

use super::{App, Store, Ui, WidgetId};
use crate::Size;
use crate::core::jobs::{Cancel, Jobs};
use crate::core::pictures::Picture;
use crate::core::post::{Inbox, Post};
use crate::core::widget::Tree;
use crate::terminal::Waker;
use crate::terminal::pictures::Still;

type Call<A> = Box<dyn FnOnce(&mut Ui<A>, &mut A) + Send>;

pub(super) enum Posted<A: App> {
    Message(A::Msg),
    To(WidgetId, Box<dyn Any + Send>),
    Run(Call<A>),
    Fault(String),
}

/// How long the terminal has to take a picture somebody waits for.
const PATIENCE: Duration = Duration::from_secs(5);

/// A picture on its way to the terminal.
struct Coming<A: App> {
    picture: Picture,
    until: Duration,
    then: Box<dyn FnOnce(Picture) -> Posted<A>>,
}

pub(super) struct Work<A: App> {
    inbox: Inbox<Posted<A>>,
    /// What the inbox is swapped with, kept for its room.
    arrived: Vec<Posted<A>>,
    /// Made with the first job: an app whose messages cannot cross threads has none.
    jobs: Option<Jobs<Posted<A>>>,
    held: bool,
    /// The one asked for first is first.
    coming: Vec<Coming<A>>,
    /// The jobs a widget started, which are given up with it.
    owned: Vec<(WidgetId, Cancel)>,
}

impl<A: App> Default for Work<A> {
    fn default() -> Self {
        Self {
            inbox: Inbox::default(),
            arrived: Vec::new(),
            jobs: None,
            held: false,
            coming: Vec::new(),
            owned: Vec::new(),
        }
    }
}

impl<A: App> Work<A> {
    pub(super) fn set_waker(&self, waker: Waker) {
        self.inbox.set_waker(waker);
    }

    pub(super) fn forget(&mut self, store: &Store<A>) {
        self.owned.retain(|(id, cancel)| {
            let stays = store.find(*id).is_some();
            if !stays {
                cancel.cancel();
            }
            stays
        });
    }
}

/// Any thread's way to the frame thread; it wakes a sleeping loop. A clone sends to the same
/// `Ui`.
pub struct Sender<A: App>(Post<Posted<A>>);

impl<A: App> Clone for Sender<A> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A: App> Sender<A> {
    /// `message` arrives in `update` in the next frame.
    pub fn post(&self, message: A::Msg) {
        self.0.post(Posted::Message(message));
    }

    /// `what` arrives in [`Widget::received`](crate::core::widget::Widget::received) of the
    /// widget `id`, and is dropped if that is gone.
    pub fn to(&self, id: impl Into<WidgetId>, what: impl Any + Send) {
        self.0.post(Posted::To(id.into(), Box::new(what)));
    }

    /// `call` runs on the frame thread at the start of the next frame.
    pub fn run(&self, call: impl FnOnce(&mut Ui<A>, &mut A) + Send + 'static) {
        self.0.post(Posted::Run(Box::new(call)));
    }
}

impl<A: App> Ui<A> {
    pub fn sender(&self) -> Sender<A> {
        Sender(self.work.inbox.sender())
    }

    /// From now on jobs wait for [`Ui::run_held_jobs`], so that a test says when they end.
    pub fn hold_jobs(&mut self) {
        self.work.held = true;
        if let Some(jobs) = &mut self.work.jobs {
            jobs.hold();
        }
    }

    /// Runs the held jobs on this thread, oldest first.
    pub fn run_held_jobs(&mut self) {
        if let Some(jobs) = &mut self.work.jobs {
            jobs.run_held();
        }
    }

    pub(super) fn update(&mut self, app: &mut A, message: A::Msg) {
        self.running += 1;
        app.update(self, message);
        self.running -= 1;
        self.updates = self.updates.wrapping_add(1);
    }

    /// Hands out what has arrived, and what arrives while it does.
    pub(super) fn deliver_posted(&mut self, app: &mut A) {
        let mut arrived = std::mem::take(&mut self.work.arrived);
        while self.work.inbox.take(&mut arrived) {
            for posted in arrived.drain(..) {
                self.hand_out(app, posted);
            }
        }
        self.work.arrived = arrived;
    }

    fn hand_out(&mut self, app: &mut A, posted: Posted<A>) {
        match posted {
            Posted::Message(message) => self.update(app, message),
            Posted::To(id, what) => {
                if self.store.find(id).is_some() {
                    self.invalidate(id);
                    self.call(id, |w, ui| w.received(app, ui, id, what));
                }
            }
            Posted::Run(call) => call(self, app),
            Posted::Fault(what) => {
                self.running += 1;
                app.fault(self, what);
                self.running -= 1;
            }
        }
        self.settle(app);
    }
}

/// Pictures that take the place of something.
impl<A: App> Ui<A> {
    /// [`picture`](Self::picture) for one that takes the place of something: `then` makes a
    /// message of it once painting it shows it, for it takes a moment to get to the terminal.
    /// What was there can stay until then, and changes in a single frame.
    ///
    /// `cells` is how many it is going to cover, for a terminal has to know that too before it
    /// can show it. Where another number is painted it may be missing for a frame.
    ///
    /// The message comes after five seconds at the latest, also where the terminal says nothing.
    pub fn picture_then(
        &mut self,
        still: Still,
        cells: Size,
        then: impl FnOnce(Picture) -> A::Msg + 'static,
    ) {
        self.bring(still, cells, move |picture| Posted::Message(then(picture)));
    }

    /// [`picture_then`](Self::picture_then) for a picture there is already, as a video is once
    /// its first frame has been put: `then` gets it back once painting it shows it.
    pub fn when_there(
        &mut self,
        picture: Picture,
        cells: Size,
        then: impl FnOnce(Picture) -> A::Msg + 'static,
    ) {
        self.await_picture(picture, cells, move |picture| Posted::Message(then(picture)));
    }

    fn bring(
        &mut self,
        still: Still,
        cells: Size,
        then: impl FnOnce(Picture) -> Posted<A> + 'static,
    ) {
        let picture = self.picture(still);
        self.await_picture(picture, cells, then);
    }

    fn await_picture(
        &mut self,
        picture: Picture,
        cells: Size,
        then: impl FnOnce(Picture) -> Posted<A> + 'static,
    ) {
        picture.tell_when_there(cells);
        let until = self.now() + PATIENCE;
        self.work.coming.push(Coming { picture, until, then: Box::new(then) });
    }

    /// When the first of them is no longer waited for.
    pub(super) fn patience_ends(&self) -> Option<Duration> {
        self.work.coming.first().map(|one| one.until)
    }

    /// Hands out the pictures the terminal has by now.
    pub(super) fn deliver_pictures(&mut self, app: &mut A) {
        if self.work.coming.is_empty() {
            return;
        }
        let (now, there) = (self.now(), self.gallery.take_arrived());
        let ready = |one: &mut Coming<A>| there.contains(&one.picture.id().0) || one.until <= now;
        let ready: Vec<_> = self.work.coming.extract_if(.., ready).collect();
        for Coming { picture, then, .. } in ready {
            self.hand_out(app, then(picture));
        }
    }
}

impl<A: App> Ui<A>
where
    A::Msg: Send,
{
    /// Runs `work` on a thread of its own; what it answers arrives in `update`. A panic in it
    /// arrives in [`App::fault`].
    pub fn spawn(&mut self, work: impl FnOnce(&Cancel) -> A::Msg + Send + 'static) -> Cancel {
        let cancel = Cancel::default();
        self.start(cancel.clone(), move |cancel| Posted::Message(work(cancel)));
        cancel
    }

    fn start(&mut self, cancel: Cancel, work: impl FnOnce(&Cancel) -> Posted<A> + Send + 'static) {
        let (inbox, held) = (&self.work.inbox, self.work.held);
        let jobs = self.work.jobs.get_or_insert_with(|| {
            let mut jobs = Jobs::new(inbox.sender());
            if held {
                jobs.hold();
            }
            jobs
        });
        jobs.spawn(cancel, work, Posted::Fault);
    }
}

impl<A: App, E: 'static> Tree<'_, A, E>
where
    A::Msg: Send,
{
    /// [`Ui::spawn`] for the widget's own: the answer arrives in its
    /// [`Widget::received`](crate::core::widget::Widget::received), and the job is given up
    /// when it is removed.
    pub fn spawn(
        &mut self,
        work: impl FnOnce(&Cancel) -> Box<dyn Any + Send> + Send + 'static,
    ) -> Cancel {
        let me = self.me();
        let cancel = Cancel::default();
        self.work.owned.retain(|(_, c)| !c.is_let_go());
        self.work.owned.push((me, cancel.clone()));
        self.start(cancel.clone(), move |cancel| Posted::To(me, work(cancel)));
        cancel
    }
}

impl<A: App, E: 'static> Tree<'_, A, E> {
    /// [`Ui::picture_then`] for the widget's own: what `then` makes of the picture arrives in its
    /// [`Widget::received`](crate::core::widget::Widget::received), or goes with the widget.
    pub fn picture_then(
        &mut self,
        still: Still,
        cells: Size,
        then: impl FnOnce(Picture) -> Box<dyn Any + Send> + 'static,
    ) {
        let me = self.me();
        self.bring(still, cells, move |picture| Posted::To(me, then(picture)));
    }

    /// [`Ui::when_there`] for the widget's own.
    pub fn when_there(
        &mut self,
        picture: Picture,
        cells: Size,
        then: impl FnOnce(Picture) -> Box<dyn Any + Send> + 'static,
    ) {
        let me = self.me();
        self.await_picture(picture, cells, move |picture| Posted::To(me, then(picture)));
    }
}
