//! Timers and transitions: the widgets' and the app's, all on the one scheduler.

use std::time::Duration;

use super::{App, Ui, WidgetId};
use crate::anim::{AnimId, Eased, Step, Transition};
use crate::core::widget::Tree;

/// What a step of the scheduler is for.
#[derive(Clone, Copy)]
pub(super) enum Due {
    Tick(WidgetId, u32),
    Animation(WidgetId, u32),
    /// A place in [`Ui::listed`].
    Listed(u32),
    /// The pushed-down look after a click.
    Flash(WidgetId),
    /// The end of the wait for the terminal to say what its mouse reports count.
    Units,
}

pub(super) struct Timer<A: App> {
    id: AnimId,
    once: bool,
    to: To<A>,
}

enum To<A: App> {
    Widget(WidgetId, u32),
    App(Box<dyn FnMut() -> A::Msg>),
    Value(Box<dyn FnMut(f32) -> A::Msg>),
}

impl<A: App> Ui<A> {
    /// Hands `update` what `message` makes, every `interval`.
    pub fn every(
        &mut self,
        interval: Duration,
        message: impl FnMut() -> A::Msg + 'static,
    ) -> AnimId {
        self.list(interval, false, To::App(Box::new(message)))
    }

    /// Hands `update` what `message` makes, once, `delay` from now.
    pub fn after(&mut self, delay: Duration, message: impl FnMut() -> A::Msg + 'static) -> AnimId {
        self.list(delay, true, To::App(Box::new(message)))
    }

    /// Takes a value from `from` to `to`, handing `update` what `message` makes of each step.
    pub fn animate(
        &mut self,
        from: f32,
        to: f32,
        transition: Transition,
        message: impl FnMut(f32) -> A::Msg + 'static,
    ) -> AnimId {
        let place = self.free_place();
        let id = self.timers.animate(from, to, transition, Due::Listed(place as u32));
        self.put(place, Timer { id, once: false, to: To::Value(Box::new(message)) });
        id
    }

    /// Stops a timer or a transition; nothing for one that has ended.
    pub fn cancel(&mut self, id: AnimId) {
        self.timers.cancel(id);
        for place in &mut self.listed {
            if place.as_ref().is_some_and(|t| t.id == id) {
                *place = None;
            }
        }
    }

    /// When [`Ui::turn`] next has something to do by time alone, on the `Ui`'s clock: a
    /// timer, the pointer's rest, a drag held at an edge, a resize that has settled, or a
    /// terminal that has had its time to say how it shows pictures.
    pub fn next_deadline(&self) -> Option<Duration> {
        let due = [
            self.timers.next_deadline(),
            self.rest_deadline(),
            self.drag_scroll_deadline(),
            self.settle_at,
            self.gallery.deadline(),
            self.patience_ends(),
        ];
        due.into_iter().flatten().min()
    }

    /// Whether a transition runs, or an overlay is growing open or folding shut: every frame
    /// has something to do.
    pub fn animating(&self) -> bool {
        self.timers.has_continuous() || self.overlays.animating()
    }

    fn list(&mut self, interval: Duration, once: bool, to: To<A>) -> AnimId {
        let place = self.free_place();
        let id = self.timers.every(interval, Due::Listed(place as u32));
        self.put(place, Timer { id, once, to });
        id
    }

    fn free_place(&self) -> usize {
        self.listed.iter().position(Option::is_none).unwrap_or(self.listed.len())
    }

    fn put(&mut self, place: usize, timer: Timer<A>) {
        match self.listed.get_mut(place) {
            Some(free) => *free = Some(timer),
            None => self.listed.push(Some(timer)),
        }
    }

    /// Ends what belongs to widgets that are gone.
    pub(super) fn forget_timers(&mut self) {
        let mut flashing = std::mem::take(&mut self.store.flashing);
        flashing.retain(|&id| self.store.find(id).is_some());
        self.store.flashing = flashing;
        let (store, listed) = (&self.store, &mut self.listed);
        let gone = |id: WidgetId| store.find(id).is_none();
        self.timers.cancel_if(|due| match due {
            Due::Tick(id, _) | Due::Animation(id, _) | Due::Flash(id) => gone(id),
            Due::Units => false,
            Due::Listed(place) => {
                let place = &mut listed[place as usize];
                let ends = matches!(place, Some(Timer { to: To::Widget(id, _), .. }) if gone(*id));
                if ends {
                    *place = None;
                }
                ends
            }
        });
    }

    /// Steps what is due. What it calls may start and stop timers and transitions.
    pub(super) fn tick_timers(&mut self, app: &mut A) {
        let Some(spare) = self.spare.take() else { return };
        let mut running = std::mem::replace(&mut self.timers, spare);
        running.tick(|running, due, step| {
            // for the call the scheduler is where a widget looks for it
            std::mem::swap(running, &mut self.timers);
            self.fire(app, due, step);
            std::mem::swap(running, &mut self.timers);
        });
        self.spare = Some(std::mem::replace(&mut self.timers, running));
    }

    fn fire(&mut self, app: &mut A, due: Due, step: Step) {
        match (due, step) {
            (Due::Tick(id, key), Step::Cycle(cycle)) => self.fire_tick(app, id, key, cycle),
            (Due::Animation(id, key), Step::Value(value)) => {
                if self.store.find(id).is_some() {
                    self.invalidate(id);
                    self.call(id, |w, ui| w.animate(app, ui, id, key, value));
                }
            }
            (Due::Units, Step::Cycle(_)) => self.give_up_on_units(),
            (Due::Flash(id), Step::Value(_)) => {
                if self.store.find(id).is_some() {
                    self.invalidate(id);
                }
                if self.timers.ending() {
                    self.store.flashing.retain(|&held| held != id);
                }
            }
            (Due::Listed(place), Step::Cycle(cycle)) => {
                let Some(timer) = self.listed[place as usize].take() else { return };
                let (id, once) = (timer.id, timer.once);
                if once {
                    self.timers.cancel(id);
                }
                match timer.to {
                    To::Widget(widget, key) => self.fire_tick(app, widget, key, cycle),
                    To::App(mut message) => {
                        let msg = message();
                        // back before `update`, which may cancel it
                        if !once {
                            self.put(place as usize, Timer { id, once, to: To::App(message) });
                        }
                        self.update(app, msg);
                    }
                    To::Value(_) => {}
                }
            }
            (Due::Listed(place), Step::Value(value)) => {
                let ending = self.timers.ending();
                let Some(mut timer) = self.listed[place as usize].take() else { return };
                let To::Value(message) = &mut timer.to else { return };
                let msg = message(value);
                if !ending {
                    self.put(place as usize, timer);
                }
                self.update(app, msg);
            }
            _ => {}
        }
        self.settle(app);
    }

    fn fire_tick(&mut self, app: &mut A, id: WidgetId, key: u32, cycle: i64) {
        if self.store.find(id).is_none() {
            return;
        }
        self.invalidate(id);
        self.call(id, |w, ui| w.tick(app, ui, id, key, cycle));
    }
}

impl<A: App> Ui<A> {
    /// Shows `id` pushed down for a moment, so that a click too quick to be seen is not. A
    /// click does this itself; it is for what a key presses.
    pub fn flash_pressed(&mut self, id: impl Into<WidgetId>) {
        const FLASH: Duration = Duration::from_millis(120);
        let id = id.into();
        // nothing to show, so no frames to draw
        if self.store.find(id).is_none() {
            return;
        }
        if self.store.flashing.contains(&id) {
            // only the latest click's end lets go
            self.timers.cancel_if(|due| matches!(due, Due::Flash(held) if held == id));
        } else {
            self.store.flashing.push(id);
        }
        self.invalidate(id);
        let transition = Transition { duration: FLASH, ..Transition::default() };
        self.timers.animate(0.0, 1.0, transition, Due::Flash(id));
    }
}

impl<A: App, E: 'static> Tree<'_, A, E> {
    /// Calls [`Widget::tick`](crate::core::widget::Widget::tick) with `key` every `interval`,
    /// until cancelled or the widget is removed.
    pub fn every(&mut self, key: u32, interval: Duration) -> AnimId {
        let due = Due::Tick(self.me(), key);
        self.timers.every(interval, due)
    }

    /// The same once, `delay` from now.
    pub fn after(&mut self, key: u32, delay: Duration) -> AnimId {
        let me = self.me();
        self.list(delay, true, To::Widget(me, key))
    }

    /// Takes a value from `from` to `to`, handing each step to
    /// [`Widget::animate`](crate::core::widget::Widget::animate) with `key`.
    pub fn animate(&mut self, key: u32, from: f32, to: f32, transition: Transition) -> AnimId {
        let due = Due::Animation(self.me(), key);
        self.timers.animate(from, to, transition, due)
    }

    /// [`Eased::follow`], with the glide's steps given to
    /// [`Widget::animate`](crate::core::widget::Widget::animate) under `key`.
    pub fn follow(&mut self, key: u32, eased: &mut Eased, target: i32) -> i32 {
        let due = Due::Animation(self.me(), key);
        eased.follow(target, true, &mut self.timers, due)
    }
}
