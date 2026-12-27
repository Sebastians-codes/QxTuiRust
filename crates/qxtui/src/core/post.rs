//! What other threads send the frame thread: they push and wake it, it empties the inbox.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::terminal::Waker;

struct Shared<T> {
    queue: Mutex<Queue<T>>,
}

struct Queue<T> {
    posted: Vec<T>,
    /// None until a terminal is there to be woken; what arrives before waits for the first
    /// frame.
    waker: Option<Waker>,
}

impl<T> Shared<T> {
    fn queue(&self) -> MutexGuard<'_, Queue<T>> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The frame thread's end.
pub struct Inbox<T>(Arc<Shared<T>>);

/// Any thread's end.
pub struct Post<T>(Arc<Shared<T>>);

impl<T> Clone for Post<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Post<T> {
    pub fn post(&self, what: T) {
        let mut queue = self.0.queue();
        queue.posted.push(what);
        // the first since the inbox was emptied wakes: the others find it awake
        if queue.posted.len() == 1
            && let Some(waker) = &queue.waker
        {
            waker.wake();
        }
    }
}

impl<T> Default for Inbox<T> {
    fn default() -> Self {
        let queue = Queue { posted: Vec::new(), waker: None };
        Self(Arc::new(Shared { queue: Mutex::new(queue) }))
    }
}

impl<T> Inbox<T> {
    pub fn sender(&self) -> Post<T> {
        Post(self.0.clone())
    }

    pub fn set_waker(&self, waker: Waker) {
        self.0.queue().waker = Some(waker);
    }

    /// Swaps what has arrived into `into`, which must be empty: the two buffers take turns,
    /// so nothing is allocated once both have grown. False when nothing had arrived.
    pub fn take(&self, into: &mut Vec<T>) -> bool {
        debug_assert!(into.is_empty());
        let mut queue = self.0.queue();
        if queue.posted.is_empty() {
            return false;
        }
        std::mem::swap(&mut queue.posted, into);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Size;
    use crate::terminal::{HeadlessTerminal, Terminal};

    #[test]
    fn what_any_thread_posts_arrives_in_order_and_wakes_the_loop() {
        let inbox = Inbox::default();
        let mut terminal = HeadlessTerminal::new(Size { w: 10, h: 2 }).unwrap();
        let sender = inbox.sender();
        sender.post(1);
        inbox.set_waker(terminal.waker());
        let mut taken = Vec::new();
        assert!(inbox.take(&mut taken));
        assert_eq!(taken, [1]);
        taken.clear();
        assert!(!inbox.take(&mut taken));

        let thread = std::thread::spawn(move || {
            sender.post(2);
            sender.post(3);
        });
        // ends by the wake, or this never returns
        terminal.wait(None);
        thread.join().unwrap();
        assert!(inbox.take(&mut taken));
        assert_eq!(taken, [2, 3]);
    }
}
