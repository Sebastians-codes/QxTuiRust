use std::time::Duration;

use super::{AnimId, Easing, Scheduler, Transition};

/// A whole-cell size (a box's height, a pane's rows) that glides to each new target instead of
/// jumping. The first value snaps; every later change eases from wherever the glide is now, so
/// a target that moves again mid-glide turns smoothly.
#[derive(Clone, Copy, Debug)]
pub struct Eased {
    /// NaN until the first target.
    value: f32,
    target: i32,
    run: Option<AnimId>,
    pub duration: Duration,
    pub easing: Easing,
}

impl Default for Eased {
    fn default() -> Self {
        Self {
            value: f32::NAN,
            target: 0,
            run: None,
            duration: Duration::from_millis(160),
            easing: Easing::OutCubic,
        }
    }
}

impl Eased {
    /// The size to use now, heading for `target`; while not `on_screen` it snaps. The values of
    /// the glide come with `tag`: give each to [`Eased::write`].
    pub fn follow<T: Copy>(
        &mut self,
        target: i32,
        on_screen: bool,
        scheduler: &mut Scheduler<T>,
        tag: T,
    ) -> i32 {
        if !on_screen || self.value.is_nan() {
            // the glide left behind would write over what snapped
            self.stop(scheduler);
            self.value = target as f32;
            self.target = target;
            return target;
        }
        if target != self.target {
            self.target = target;
            self.stop(scheduler);
            let transition =
                Transition { duration: self.duration, easing: self.easing, ..Default::default() };
            self.run = Some(scheduler.animate(self.value, target as f32, transition, tag));
        }
        self.value.round_ties_even() as i32
    }

    /// The size [`Eased::follow`] would answer now; `None` before the first one.
    pub fn now(&self) -> Option<i32> {
        (!self.value.is_nan()).then(|| self.value.round_ties_even() as i32)
    }

    /// A step of the glide.
    pub fn write(&mut self, value: f32) {
        self.value = value;
    }

    /// Where it is heading.
    pub fn target(&self) -> i32 {
        self.target
    }

    /// Forgets the size and stops the glide: the next [`Eased::follow`] snaps.
    pub fn reset<T: Copy>(&mut self, scheduler: &mut Scheduler<T>) {
        self.stop(scheduler);
        self.value = f32::NAN;
    }

    fn stop<T: Copy>(&mut self, scheduler: &mut Scheduler<T>) {
        if let Some(run) = self.run.take() {
            scheduler.cancel(run);
        }
    }
}
