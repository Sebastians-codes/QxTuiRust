//! Work off the frame thread: a thread each, whose answer is posted back like any message.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::post::Post;
use crate::terminal::restore;

/// Says that a job's answer is not wanted any more: a long job looks at it and gives up.
/// Clones share it.
#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }

    /// No clone of it is left anywhere else: nobody will look at it again.
    pub(crate) fn is_let_go(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }
}

type Job = Box<dyn FnOnce() + Send>;

pub struct Jobs<T> {
    answers: Post<T>,
    /// A test holds its jobs and runs them when its script says, on its own thread.
    held: Option<Vec<Job>>,
}

impl<T: Send + 'static> Jobs<T> {
    pub fn new(answers: Post<T>) -> Self {
        Self { answers, held: None }
    }

    /// Runs what `work` answers in the background. A panic in it is answered as `fault`
    /// makes of its message, and ends nothing. Nothing is posted once `cancel` is set.
    pub fn spawn(
        &mut self,
        cancel: Cancel,
        work: impl FnOnce(&Cancel) -> T + Send + 'static,
        fault: fn(String) -> T,
    ) {
        let answers = self.answers.clone();
        let job = move || {
            if cancel.is_cancelled() {
                return;
            }
            let done = restore::catching(|| catch_unwind(AssertUnwindSafe(|| work(&cancel))));
            if !cancel.is_cancelled() {
                answers.post(done.unwrap_or_else(|panic| fault(message(&*panic))));
            }
        };
        match &mut self.held {
            Some(held) => held.push(Box::new(job)),
            None => {
                if let Err(error) = std::thread::Builder::new().name("qxtui-job".into()).spawn(job)
                {
                    self.answers.post(fault(error.to_string()));
                }
            }
        }
    }
}

impl<T> Jobs<T> {
    /// From now on jobs wait for [`run_held`](Self::run_held).
    pub fn hold(&mut self) {
        self.held.get_or_insert_default();
    }

    /// Runs the held jobs, oldest first.
    pub fn run_held(&mut self) {
        let Some(held) = &mut self.held else { return };
        for job in std::mem::take(held) {
            job();
        }
    }
}

pub(crate) fn message(panic: &(dyn Any + Send)) -> String {
    match panic.downcast_ref::<&str>() {
        Some(text) => (*text).to_owned(),
        None => panic.downcast_ref::<String>().cloned().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::core::post::Inbox;

    #[derive(Debug, PartialEq)]
    enum Answer {
        Done(u32),
        Fault(String),
    }

    fn arrived(inbox: &Inbox<Answer>, count: usize) -> Vec<Answer> {
        let until = Instant::now() + Duration::from_secs(5);
        let mut all = Vec::new();
        let mut taken = Vec::new();
        while all.len() < count {
            if inbox.take(&mut taken) {
                all.append(&mut taken);
            }
            assert!(Instant::now() < until, "no answer");
            std::thread::yield_now();
        }
        all
    }

    #[test]
    fn a_job_answers_from_another_thread_and_a_panic_is_answered_too() {
        let inbox = Inbox::default();
        let mut jobs = Jobs::new(inbox.sender());
        let here = std::thread::current().id();
        jobs.spawn(
            Cancel::default(),
            move |_| Answer::Done(u32::from(std::thread::current().id() != here)),
            Answer::Fault,
        );
        assert_eq!(arrived(&inbox, 1), [Answer::Done(1)]);
        jobs.spawn(Cancel::default(), |_| panic!("boom"), Answer::Fault);
        assert_eq!(arrived(&inbox, 1), [Answer::Fault("boom".into())]);
        jobs.spawn(Cancel::default(), |_| panic!("boom {}", 2), Answer::Fault);
        assert_eq!(arrived(&inbox, 1), [Answer::Fault("boom 2".into())]);
    }

    #[test]
    fn held_jobs_run_when_told_and_a_cancelled_one_says_nothing() {
        let inbox = Inbox::default();
        let mut jobs = Jobs::new(inbox.sender());
        jobs.hold();
        let gone = Cancel::default();
        jobs.spawn(gone.clone(), |_| panic!("never run"), Answer::Fault);
        // given up while it runs: its answer is dropped
        jobs.spawn(
            Cancel::default(),
            |mine| {
                mine.cancel();
                Answer::Done(1)
            },
            Answer::Fault,
        );
        jobs.spawn(Cancel::default(), |_| Answer::Done(2), Answer::Fault);
        gone.cancel();
        let mut taken = Vec::new();
        assert!(!inbox.take(&mut taken));
        jobs.run_held();
        assert!(inbox.take(&mut taken));
        assert_eq!(taken, [Answer::Done(2)]);
    }
}
