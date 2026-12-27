//! Drag and drop between widgets: one gesture at a time, asked of what lies under the
//! pointer at every step.

use super::*;
use crate::Point;
use crate::terminal::MouseEvent;

/// What a drop would do, as the target decides it, usually from the modifiers held.
/// [`DropEffect::None`]: not here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DropEffect {
    #[default]
    None,
    Copy,
    Move,
    Link,
}

/// What a source hands to [`Ui::begin_drag`].
pub struct DragData {
    pub payload: Box<dyn Any>,
    /// Short text for what is dragged ("3 items", "notes.txt").
    pub label: String,
    /// How many things are dragged.
    pub count: usize,
}

/// A drag in progress.
pub struct Drag {
    source: WidgetId,
    data: DragData,
    at: Point,
    shift: bool,
    ctrl: bool,
    alt: bool,
    target: Option<WidgetId>,
    effect: DropEffect,
    /// Words a target adds while it accepts ("into Downloads"); empty again before every
    /// [`Widget::drag_over`] round.
    pub hint: Option<String>,
}

impl Drag {
    pub fn source(&self) -> WidgetId {
        self.source
    }

    pub fn payload(&self) -> &dyn Any {
        &*self.data.payload
    }

    pub fn label(&self) -> &str {
        &self.data.label
    }

    pub fn count(&self) -> usize {
        self.data.count.max(1)
    }

    /// The pointer's cell. It may lie off the screen: terminals go on reporting a held
    /// button beyond their window.
    pub fn at(&self) -> Point {
        self.at
    }

    /// The modifiers of the latest mouse event.
    pub fn shift(&self) -> bool {
        self.shift
    }

    pub fn ctrl(&self) -> bool {
        self.ctrl
    }

    pub fn alt(&self) -> bool {
        self.alt
    }

    /// The widget that accepts the pointer's place, if any.
    pub fn target(&self) -> Option<WidgetId> {
        self.target
    }

    /// What dropping here would do.
    pub fn effect(&self) -> DropEffect {
        self.effect
    }

    fn follow(&mut self, event: &MouseEvent) {
        self.at = Point::new(event.x, event.y);
        (self.shift, self.ctrl, self.alt) = (event.shift, event.ctrl, event.alt);
    }

    pub(super) fn forget(&mut self, leaving: WidgetId) {
        if self.target == Some(leaving) {
            (self.target, self.effect) = (None, DropEffect::None);
        }
    }
}

impl<A: App> Ui<A> {
    /// Starts dragging `data` from `source`, at the pointer's cell; the press is a drag from
    /// here on and no click. What lies under the pointer is asked once the handler that
    /// called this has returned. `false`: a drag is running already.
    pub fn begin_drag(&mut self, source: impl Into<WidgetId>, data: DragData, at: Point) -> bool {
        let source = source.into();
        if self.dragging || self.store.find(source).is_none() {
            return false;
        }
        self.release_pressed();
        self.forget_right_press();
        self.dragging = true;
        self.store.drag = Some(Drag {
            source,
            data,
            at,
            shift: false,
            ctrl: false,
            alt: false,
            target: None,
            effect: DropEffect::None,
            hint: None,
        });
        self.invalidate(source);
        // the pointer is the drag's now: what it was over is no longer under it
        if let Some(left) = self.store.hovered.take() {
            self.invalidate(left);
        }
        self.tasks.push_back(Task::DragStarted);
        true
    }

    /// The drag in progress. `None` inside the handlers that are handed it.
    pub fn drag(&self) -> Option<&Drag> {
        self.store.drag.as_ref()
    }

    /// Ends the drag without a drop, once the handler that called this has returned.
    pub fn cancel_drag(&mut self) {
        if self.dragging {
            self.tasks.push_back(Task::DragCancel);
        }
    }

    pub(super) fn end_cancelled(&mut self, app: &mut A) {
        if let Some(drag) = self.store.drag.take() {
            self.end_drag(app, drag, DropEffect::None);
        }
    }

    /// Asks the widget under the pointer, then those around it, what a drop would do; the
    /// first that accepts is the target.
    pub(super) fn resolve_drag(&mut self, app: &mut A) {
        let Some(mut drag) = self.store.drag.take() else { return };
        let mut at = self.widget_at(app, drag.at.x, drag.at.y);
        let (mut target, mut effect, mut hint) = (None, DropEffect::None, None);
        while let Some(id) = at {
            drag.hint = None;
            let local = self.local(id, drag.at);
            let answer = self.call(id, |w, ui| w.drag_over(app, ui, id, &mut drag, local));
            if let Some(answer) = answer
                && answer != DropEffect::None
            {
                (target, effect, hint) = (Some(id), answer, drag.hint.take());
                break;
            }
            at = self.parent(id);
        }
        if let Some(old) = drag.target
            && target != Some(old)
        {
            self.call(old, |w, ui| w.drag_leave(app, ui, old, &drag));
        }
        (drag.target, drag.effect, drag.hint) = (target, effect, hint);
        self.store.drag = Some(drag);
    }

    pub(super) fn drag_motion(&mut self, app: &mut A, event: &MouseEvent) {
        let Some(drag) = &mut self.store.drag else { return };
        drag.follow(event);
        self.resolve_drag(app);
        if let Some(drag) = self.store.drag.take() {
            let source = drag.source;
            self.call(source, |w, ui| w.drag_moved(app, ui, source, &drag));
            self.store.drag = Some(drag);
        }
    }

    pub(super) fn drag_release(&mut self, app: &mut A, event: &MouseEvent) {
        let Some(drag) = &mut self.store.drag else { return };
        drag.follow(event);
        // the modifiers at the release decide: Ctrl pressed just before letting go copies
        self.resolve_drag(app);
        let Some(mut drag) = self.store.drag.take() else { return };
        let effect = drag.effect;
        let Some(target) = drag.target.take() else {
            return self.end_drag(app, drag, DropEffect::None);
        };
        let local = self.local(target, drag.at);
        // the highlight goes before the drop changes what is shown
        self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        self.call(target, |w, ui| w.dropped(app, ui, target, &drag, local, effect));
        self.end_drag(app, drag, effect);
    }

    fn end_drag(&mut self, app: &mut A, mut drag: Drag, result: DropEffect) {
        let source = drag.source;
        self.invalidate(source);
        if let Some(target) = drag.target.take() {
            self.call(target, |w, ui| w.drag_leave(app, ui, target, &drag));
        }
        self.dragging = false;
        self.call(source, |w, ui| w.drag_ended(app, ui, source, &drag, result));
    }

    fn local(&self, id: WidgetId, at: Point) -> Point {
        let rect = self.rect(id);
        Point::new(at.x.wrapping_sub(rect.x), at.y.wrapping_sub(rect.y))
    }
}

#[cfg(test)]
mod tests;
