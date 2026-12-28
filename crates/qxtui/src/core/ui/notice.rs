//! Desktop notices, each `Ui`'s own: the system's tool, until the host gives another way.

use super::*;
use crate::core::notify::Notifier;

pub(super) type Notify = Box<dyn FnMut(&str, &str)>;

impl<A: App> Ui<A> {
    /// Shows a notice on the desktop, for what ends while the person looks elsewhere. Without
    /// a tool or a session for it nothing happens.
    pub fn notify_desktop(&mut self, title: &str, body: &str) {
        let notify = self.notifier.get_or_insert_with(|| {
            let mut system = Notifier::from_env();
            Box::new(move |title, body| system.send(title, body))
        });
        notify(title, body);
    }

    /// Where notices go: a host with a way of its own, or a test.
    pub fn set_notifier(&mut self, notify: impl FnMut(&str, &str) + 'static) {
        self.notifier = Some(Box::new(notify));
    }
}
