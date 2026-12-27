//! The pointer: what it is over, what it holds, and what a press, a release, a turn of the
//! wheel and a second click do.

use super::*;
use crate::Point;
use crate::terminal::{MouseEvent, MouseKind};

const DOUBLE_CLICK: Duration = Duration::from_millis(450);

/// A flick of the wheel that began with Ctrl stays one while its turns come no further apart.
const CTRL_WHEEL_GAP: Duration = Duration::from_millis(400);

/// A button from here up (back, forward, …) presses, clicks and focuses nothing.
const EXTRA_BUTTONS: i32 = 8;

/// What the pointer is in the middle of.
pub(super) struct Mouse {
    at: Option<Point>,
    pressed_button: i32,
    /// The widget, what in it was clicked, and when.
    last_click: Option<(WidgetId, u64, Duration)>,
    pub(super) double_click: Duration,
    /// Set by a right press on a widget that takes the button, until the next right press.
    right_taken: bool,
    /// A right press of the library's own, waiting for its release.
    right: Option<RightPress>,
    pub(super) resizing: Option<resize::Resize>,
    ctrl_wheel_until: Duration,
}

/// What the right button went down on: it resizes once the pointer leaves that cell.
struct RightPress {
    at: Point,
    resize: Option<WidgetId>,
    moved: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            at: None,
            pressed_button: 0,
            last_click: None,
            double_click: DOUBLE_CLICK,
            right_taken: false,
            right: None,
            resizing: None,
            ctrl_wheel_until: Duration::ZERO,
        }
    }
}

impl<A: App> Ui<A> {
    /// Where the pointer last was, in cells.
    pub fn pointer(&self) -> Option<Point> {
        self.mouse.at
    }

    /// How close together two clicks on the same thing are one double click; 450 ms from the
    /// start.
    pub fn set_double_click_window(&mut self, window: Duration) {
        self.mouse.double_click = window;
    }

    /// The widget a press at this cell is for: the one that holds the mouse, else the topmost
    /// one there.
    pub fn widget_at(&mut self, app: &A, x: i32, y: i32) -> Option<WidgetId> {
        if let Some(held) = self.store.pressed
            && self.flags(held).captures_mouse
        {
            return Some(held);
        }
        if self.tree_changed {
            self.rebuild_order();
        }
        let now = self.timers.clock.now();
        let hit = self.order.iter().rev().find(|&&index| {
            let slot = &self.store.slots[index as usize];
            slot.rect.contains(x, y)
                && self.shown(index, x, y)
                && slot
                    .widget
                    .as_ref()
                    .is_some_and(|w| w.hit_test(&self.view_of(app, index, now), x, y))
        });
        hit.map(|&index| self.store.id(index))
    }

    /// Whether none of those around the widget clips the cell away from it.
    fn shown(&self, index: u32, x: i32, y: i32) -> bool {
        let mut at = self.store.slots[index as usize].parent;
        while at != NONE {
            let slot = &self.store.slots[at as usize];
            let clip = slot.widget.as_ref().and_then(|w| w.child_clip(slot.rect));
            if clip.is_some_and(|clip| !clip.contains(x, y)) {
                return false;
            }
            at = slot.parent;
        }
        true
    }

    pub(super) fn view_of<'a>(&'a self, app: &'a A, index: u32, now: Duration) -> View<'a, A> {
        View { app, store: &self.store, slot: index, now, intact: false, watches: true.into() }
    }

    /// An event from the terminal, after the app's `mouse_preview`.
    pub fn dispatch_mouse(&mut self, app: &mut A, event: &MouseEvent) {
        self.settle(app);
        if !self.with_app(app, |app, ui| app.mouse_preview(ui, event)) {
            self.route_mouse(app, event);
        }
        self.settle(app);
    }

    fn route_mouse(&mut self, app: &mut A, event: &MouseEvent) {
        use MouseKind::{Motion, Press, Release, WheelDown, WheelLeft, WheelRight, WheelUp};
        let kind = event.kind;
        self.mouse.at = Some(Point::new(event.x, event.y));
        if matches!(kind, WheelUp | WheelDown) && self.ctrl_wheel(app, event) {
            return;
        }
        // a release lost outside the window would leave a press holding the pointer; a new
        // press, or a motion with no button held, proves the button is up (an extra button's
        // press proves nothing)
        if kind == Press && event.button < EXTRA_BUTTONS || kind == Motion && event.button == 3 {
            self.drop_stale(app, event);
        }
        // a drag owns the pointer's motion and its release (an extra button's release drops
        // nothing); the wheel still scrolls what is under it
        if self.dragging {
            match kind {
                Motion => return self.drag_motion(app, event),
                Release if event.button < EXTRA_BUTTONS => return self.drag_release(app, event),
                _ => {}
            }
        }
        let target = self.widget_at(app, event.x, event.y);
        if event.button == 2 && kind == Press {
            self.mouse.right_taken = self.climb(target, |ui, id| ui.flags(id).takes_right_button);
        }
        // a resize owns every motion and release, whatever button they name: terminals
        // differ in how they report a drag
        if let Some(mut resize) = self.mouse.resizing.take() {
            match kind {
                Motion => {
                    self.apply_resize(&mut resize, Point::new(event.x, event.y));
                    self.mouse.resizing = Some(resize);
                    return;
                }
                Release if event.button < EXTRA_BUTTONS => {
                    self.end_resize(resize);
                    self.mouse.right = None;
                    return;
                }
                _ => self.mouse.resizing = Some(resize),
            }
        }
        // the right button is the library's own unless a widget under it takes it
        if event.button == 2 && !self.mouse.right_taken {
            self.right_button(target, event);
            return;
        }

        let extra = event.button >= EXTRA_BUTTONS && matches!(kind, Press | Release);
        let mut clicked = None;
        if !extra {
            if kind == Press
                && let Some(id) = target
            {
                let flags = self.flags(id);
                if flags.clickable {
                    self.mouse.right = None;
                    self.release_pressed();
                    self.store.pressed = Some(id);
                    self.mouse.pressed_button = event.button;
                    self.invalidate(id);
                }
                if flags.focusable {
                    self.set_focus(Some(id));
                    // who hears of the focus hears of it before the press arrives
                    self.settle(app);
                }
            } else if kind == Release {
                clicked = self.release_pressed();
            }
        }
        let Some(target) = target else { return };
        if kind == Motion {
            self.hover(app, target);
        }
        if self.mouse_to(app, target, event) {
            return;
        }
        // a wheel nobody under the pointer wants goes to what is around it
        if matches!(kind, WheelUp | WheelDown | WheelLeft | WheelRight) {
            let mut above = self.parent(target);
            while let Some(id) = above {
                if self.mouse_to(app, id, event) {
                    return;
                }
                above = self.parent(id);
            }
        }
        if kind == Release
            && event.button != 2
            && clicked == Some(target)
            && self.flags(target).clickable
        {
            self.click(app, target, event);
        }
    }

    fn right_button(&mut self, target: Option<WidgetId>, event: &MouseEvent) {
        let at = Point::new(event.x, event.y);
        match event.kind {
            MouseKind::Press => {
                let resize = target.and_then(|id| self.resize_owner(id, at));
                self.mouse.right = target.map(|_| RightPress { at, resize, moved: false });
            }
            MouseKind::Motion => {
                let Some(press) = &mut self.mouse.right else { return };
                if press.moved || press.at == at {
                    return;
                }
                press.moved = true;
                let (from, owner) = (press.at, press.resize);
                if let Some(mut resize) = owner.and_then(|id| self.begin_resize(id, from)) {
                    self.apply_resize(&mut resize, at);
                    self.mouse.resizing = Some(resize);
                }
            }
            MouseKind::Release => self.mouse.right = None,
            _ => {}
        }
    }

    fn climb(&mut self, from: Option<WidgetId>, f: impl Fn(&Self, WidgetId) -> bool) -> bool {
        let mut at = from;
        while let Some(id) = at {
            if f(self, id) {
                return true;
            }
            at = self.parent(id);
        }
        false
    }

    fn ctrl_wheel(&mut self, app: &mut A, event: &MouseEvent) -> bool {
        // a terminal can lose the Ctrl in the middle of a flick
        let now = self.timers.clock.now();
        if !event.ctrl && now >= self.mouse.ctrl_wheel_until {
            return false;
        }
        let turn = if event.kind == MouseKind::WheelUp { 1 } else { -1 };
        let taken = self.with_app(app, |app, ui| app.on_ctrl_wheel(ui, turn));
        if taken {
            self.mouse.ctrl_wheel_until = now + CTRL_WHEEL_GAP;
        }
        taken
    }

    pub(super) fn forget_right_press(&mut self) {
        self.mouse.right = None;
    }

    /// The button is up but its release never came: a held widget is told so, without a
    /// click, and a drag is called off, since where it was let go is unknown.
    fn drop_stale(&mut self, app: &mut A, event: &MouseEvent) {
        self.mouse.right = None;
        self.end_cancelled(app);
        if let Some(resize) = self.mouse.resizing.take() {
            self.end_resize(resize);
        }
        if let Some(held) = self.release_pressed() {
            let release = MouseEvent {
                kind: MouseKind::Release,
                button: self.mouse.pressed_button,
                ..*event
            };
            // past `mouse_to`: a widget holding the press hears of its end even when it
            // has been disabled meanwhile
            if self.call(held, |w, ui| w.mouse(app, ui, held, &release)) == Some(true) {
                self.invalidate(held);
            }
        }
    }

    pub(super) fn release_pressed(&mut self) -> Option<WidgetId> {
        let held = self.store.pressed.take()?;
        self.invalidate(held);
        Some(held)
    }

    fn hover(&mut self, app: &mut A, target: WidgetId) {
        if self.store.hovered == Some(target) {
            return;
        }
        let left = self.store.hovered.replace(target);
        if let Some(left) = left {
            self.invalidate(left);
            self.call(left, |w, ui| w.pointer_left(app, ui, left, target));
        }
        self.invalidate(target);
    }

    /// Offers an event to the widget. A disabled one hears nothing, and a press or release on
    /// it goes nowhere else either.
    fn mouse_to(&mut self, app: &mut A, id: WidgetId, event: &MouseEvent) -> bool {
        if !self.enabled(id) {
            return matches!(event.kind, MouseKind::Press | MouseKind::Release);
        }
        let used = self.input_to(app, id, |w, app, ui| w.mouse(app, ui, id, event));
        if used {
            self.invalidate(id);
        }
        used
    }

    fn click(&mut self, app: &mut A, id: WidgetId, event: &MouseEvent) {
        let rect = self.rect(id);
        let at = Point::new(event.x.wrapping_sub(rect.x), event.y.wrapping_sub(rect.y));
        self.call(id, |w, ui| w.click(app, ui, id, at));
        self.invalidate(id);
        // the first click did its own work; two on the same thing add a double click
        let Some(index) = self.store.find(id) else { return };
        let now = self.timers.clock.now();
        let widget = self.store.slots[index].widget.as_ref();
        let element =
            widget.map_or(0, |w| w.click_element(&self.view_of(app, index as u32, now), at));
        let window = self.mouse.double_click;
        let double = self.mouse.last_click.is_some_and(|(last, what, when)| {
            last == id && what == element && now.saturating_sub(when) <= window
        });
        if double {
            self.mouse.last_click = None;
            self.call(id, |w, ui| w.double_click(app, ui, id, at));
        } else {
            self.mouse.last_click = Some((id, element, now));
        }
    }
}

#[cfg(test)]
mod tests;
