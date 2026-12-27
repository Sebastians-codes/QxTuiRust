//! A versioned value. Writing an equal one neither bumps the version nor tells anybody: that is
//! what keeps a clean UI clean.

use std::any::Any;

/// Names a subscription of one [`Signal`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subscription(u64);

type Subscriber<T> = (Subscription, Box<dyn FnMut(&T)>);

pub struct Signal<T> {
    value: T,
    version: u64,
    subscribed: u64,
    subscribers: Vec<Subscriber<T>>,
}

impl<T: PartialEq + 'static> Signal<T> {
    pub fn new(value: T) -> Self {
        Self { value, version: 0, subscribed: 0, subscribers: Vec::new() }
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    /// Bumped on every real change.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn set(&mut self, value: T) {
        if same(&self.value, &value) {
            return;
        }
        self.value = value;
        self.version += 1;
        for (_, told) in &mut self.subscribers {
            told(&self.value);
        }
    }

    /// Calls `told` after each change, in the order of subscribing.
    pub fn subscribe(&mut self, told: impl FnMut(&T) + 'static) -> Subscription {
        self.subscribed += 1;
        let id = Subscription(self.subscribed);
        self.subscribers.push((id, Box::new(told)));
        id
    }

    pub fn unsubscribe(&mut self, id: Subscription) {
        self.subscribers.retain(|(s, _)| *s != id);
    }
}

/// Equal, or both a float's NaN, which equals nothing. A NaN inside a larger value makes it
/// differ from itself: that tells once too often, never once too few.
fn same<T: PartialEq + 'static>(a: &T, b: &T) -> bool {
    let nan = |v: &dyn Any| {
        v.downcast_ref::<f32>().is_some_and(|f| f.is_nan())
            || v.downcast_ref::<f64>().is_some_and(|f| f.is_nan())
    };
    a == b || (nan(a) && nan(b))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::Signal;

    fn record<T: PartialEq + Clone + 'static>(
        signal: &mut Signal<T>,
    ) -> (Rc<RefCell<Vec<T>>>, super::Subscription) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&seen);
        let id = signal.subscribe(move |v: &T| into.borrow_mut().push(v.clone()));
        (seen, id)
    }

    #[test]
    fn equal_write_does_not_bump_version_or_notify() {
        let mut signal = Signal::new(0.5_f32);
        let (seen, _) = record(&mut signal);
        signal.set(0.5);
        assert_eq!(signal.version(), 0);
        assert!(seen.borrow().is_empty());
    }

    #[test]
    fn real_write_bumps_version_and_notifies() {
        let mut signal = Signal::new(1);
        let (seen, _) = record(&mut signal);
        signal.set(2);
        signal.set(3);
        assert_eq!(signal.version(), 2);
        assert_eq!(*seen.borrow(), [2, 3]);
        assert_eq!(*signal.get(), 3);
    }

    #[test]
    fn unsubscribing_stops_the_calls() {
        let mut signal = Signal::new(0);
        let (seen, id) = record(&mut signal);
        signal.set(1);
        signal.unsubscribe(id);
        signal.set(2);
        assert_eq!(seen.borrow().len(), 1);
        assert_eq!(signal.version(), 2);
    }

    #[test]
    fn unsubscribing_twice_is_safe() {
        let mut signal = Signal::new(0);
        let id = signal.subscribe(|_| {});
        signal.unsubscribe(id);
        signal.unsubscribe(id);
        signal.set(1);
        assert_eq!(signal.version(), 1);
    }

    #[test]
    fn a_change_beside_a_nan_is_told() {
        let mut signal = Signal::new((f32::NAN, 1));
        signal.set((f32::NAN, 2));
        assert_eq!((signal.get().1, signal.version()), (2, 1));
    }

    #[test]
    fn a_larger_value_holding_a_nan_is_told_again_when_set_to_itself() {
        let mut signal = Signal::new((f32::NAN, 1));
        let (seen, _) = record(&mut signal);
        signal.set((f32::NAN, 1));
        assert_eq!((seen.borrow().len(), signal.version()), (1, 1));
    }
}
