//! What reaches the frame thread from outside it: messages, and jobs with their answers.

use std::any::Any;

use super::{App, Store, Ui, WidgetId};
use crate::core::jobs::{Cancel, Jobs};
use crate::core::post::{Inbox, Post};
use crate::core::widget::Tree;
use crate::terminal::Waker;

type Call<A> = Box<dyn FnOnce(&mut Ui<A>, &mut A) + Send>;

pub(super) enum Posted<A: App> {
    Message(A::Msg),
    To(WidgetId, Box<dyn Any + Send>),
    Run(Call<A>),
    Fault(String),
}

pub(super) struct Work<A: App> {
    inbox: Inbox<Posted<A>>,
    /// What the inbox is swapped with, kept for its room.
    arrived: Vec<Posted<A>>,
    /// Made with the first job: an app whose messages cannot cross threads has none.
    jobs: Option<Jobs<Posted<A>>>,
    held: bool,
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
        self.work.arrived = arrived;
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
