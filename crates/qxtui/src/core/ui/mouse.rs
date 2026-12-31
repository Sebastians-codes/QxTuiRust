//! The pointer: what it is over, what it holds, and what a press, a release, a turn of the
//! wheel and a second click do.

use super::menu::MenuAsk;
use super::*;
use crate::Point;
use crate::terminal::{MouseEvent, MouseKind, PointerShape};

const DOUBLE_CLICK: Duration = Duration::from_millis(450);

/// A flick of the wheel that began with Ctrl stays one while its turns come no further apart.
const CTRL_WHEEL_GAP: Duration = Duration::from_millis(400);

/// A button from here up (back, forward, …) presses, clicks and focuses nothing.
const EXTRA_BUTTONS: i32 = 8;

/// What the pointer is in the middle of.
pub(super) struct Mouse {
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
    /// The last press was used up, and so is the release that goes with it: a menu chooses
    /// on the release.
    used_up: bool,
}

/// What the right button went down on: it resizes once the pointer leaves that cell, and
/// opens a menu when let go there.
struct RightPress {
    at: Point,
    target: WidgetId,
    resize: Option<WidgetId>,
    moved: bool,
}

impl Default for Mouse {
    fn default() -> Self {
        Self {
            pressed_button: 0,
            last_click: None,
            double_click: DOUBLE_CLICK,
            right_taken: false,
            right: None,
            resizing: None,
            ctrl_wheel_until: Duration::ZERO,
            used_up: false,
        }
    }
}

impl<A: App> Ui<A> {
    /// Where the pointer last was, in cells.
    pub fn pointer(&self) -> Option<Point> {
        self.store.pointer
    }

    /// How close together two clicks on the same thing are one double click; 450 ms from the
    /// start.
    pub fn set_double_click_window(&mut self, window: Duration) {
        self.mouse.double_click = window;
    }

    /// The widget on screen at this cell, whoever holds the mouse.
    pub fn widget_at(&mut self, app: &A, x: i32, y: i32) -> Option<WidgetId> {
        if self.tree_changed {
            self.rebuild_order();
        }
        for layer in (0..self.overlays.len()).rev() {
            // an overlay whose own widget isn't there has nothing in it either
            if self.overlays.seen(layer) && self.hit_test(app, self.overlays.root(layer), x, y) {
                return self.topmost(app, self.overlays.range(layer), x, y);
            }
            if self.overlay_of(self.overlays.root(layer)).kind == OverlayKind::Modal {
                return None;
            }
        }
        let base = match self.overlays.len() {
            0 => self.order.len(),
            _ => self.overlays.range(0).start,
        };
        self.topmost(app, 0..base, x, y)
    }

    /// The widget a mouse event at this cell is for: the one that holds the mouse, else the
    /// one there.
    pub(super) fn target_at(&mut self, app: &A, x: i32, y: i32) -> Option<WidgetId> {
        if let Some(held) = self.store.pressed
            && self.flags(held).captures_mouse
        {
            return Some(held);
        }
        self.widget_at(app, x, y)
    }

    /// The shape the pointer should have where it is: what the widget holding the mouse
    /// says, else a hand on a link, else what the nearest widget there says.
    pub(super) fn wanted_shape(&mut self, app: &A) -> Option<PointerShape> {
        let at = self.store.pointer?;
        if self.dragging || self.mouse.resizing.is_some() {
            return None;
        }
        let held = self.store.pressed.filter(|&id| self.flags(id).captures_mouse);
        if held.is_none() && self.screen().link(at.x, at.y).is_some() {
            return Some(PointerShape::Hand);
        }
        let mut next = held.or_else(|| self.widget_at(app, at.x, at.y));
        let now = self.timers.clock.now();
        while let Some(id) = next {
            let index = self.store.find(id)?;
            let slot = &self.store.slots[index];
            let widget = slot.widget.as_deref();
            let view = self.view_of(app, index as u32, now);
            if let Some(shape) = widget.and_then(|w| w.pointer_shape(&view, at)) {
                return Some(shape);
            }
            let parent = slot.parent;
            next = (parent != NONE).then(|| self.store.id(parent));
        }
        None
    }

    /// The last painted of these widgets that can be seen and hit at the cell.
    fn topmost(&self, app: &A, range: std::ops::Range<usize>, x: i32, y: i32) -> Option<WidgetId> {
        let hit = self.order[range].iter().rev().find(|&&index| {
            let slot = &self.store.slots[index as usize];
            slot.rect.contains(x, y) && self.shown(index, x, y) && self.hit_test(app, index, x, y)
        });
        hit.map(|&index| self.store.id(index))
    }

    pub(super) fn hit_test(&self, app: &A, index: u32, x: i32, y: i32) -> bool {
        let widget = self.store.slots[index as usize].widget.as_deref();
        let now = self.timers.clock.now();
        widget.is_some_and(|w| w.hit_test(&self.view_of(app, index, now), x, y))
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
        if event.kind != MouseKind::Motion {
            self.store.acts = self.store.acts.wrapping_add(1);
        }
        self.settle(app);
        self.end_lost_drop(app, event);
        if event.kind == MouseKind::Press {
            self.learn_cells(Point::new(event.x, event.y));
        }
        if !self.with_app(app, |app, ui| app.mouse_preview(ui, event)) {
            self.route_mouse(app, event);
        }
        self.settle(app);
    }

    /// Paints the widget under the pointer again when that is on another of its buttons now than it
    /// was at `from`: which one it lights says no widget that names none.
    fn crossed(&mut self, from: Option<Point>) {
        let (Some(from), Some(to), Some(id)) = (from, self.store.pointer, self.store.hovered)
        else {
            return;
        };
        let Some(index) = self.store.find(id) else { return };
        let slot = &self.store.slots[index];
        let own =
            |at: Point| Point::new(at.x.wrapping_sub(slot.rect.x), at.y.wrapping_sub(slot.rect.y));
        if slot.memory.as_ref().is_some_and(|memory| memory.parts(own(from), own(to))) {
            self.invalidate(id);
        }
    }

    fn route_mouse(&mut self, app: &mut A, event: &MouseEvent) {
        use MouseKind::{Motion, Press, Release, WheelDown, WheelLeft, WheelRight, WheelUp};
        let kind = event.kind;
        let from = self.store.pointer.replace(Point::new(event.x, event.y));
        self.crossed(from);
        match kind {
            Press if event.button < EXTRA_BUTTONS => self.store.held_from = self.store.pointer,
            Release if event.button < EXTRA_BUTTONS => self.store.held_from = None,
            // no button is held: its release was lost
            Motion if event.button == 3 => self.store.held_from = None,
            _ => {}
        }
        if matches!(kind, WheelUp | WheelDown) && self.ctrl_wheel(app, event) {
            return;
        }
        if kind == Press {
            self.cancel_tooltip();
            self.settle(app);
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
        if kind == Press && event.button < EXTRA_BUTTONS {
            self.mouse.used_up = false;
        }
        // a press beside a menu closes it and does nothing else, and one that came before a
        // pop-up was on screen does nothing at all
        if kind == Press && self.press_outside(app, Point::new(event.x, event.y)) {
            return;
        }
        if kind == Release
            && event.button < EXTRA_BUTTONS
            && std::mem::take(&mut self.mouse.used_up)
        {
            return;
        }
        if kind == Motion {
            self.tell_overlays_elsewhere(app, Point::new(event.x, event.y));
        }
        let target = self.target_at(app, event.x, event.y);
        // the content slides out from under a hint
        if matches!(kind, WheelUp | WheelDown | WheelLeft | WheelRight)
            && self.climb(target, |ui, id| ui.scrollable(app, id))
        {
            self.cancel_tooltip();
            self.settle(app);
        }
        if event.button == 2 && kind == Press {
            self.mouse.right_taken = self.climb(target, |ui, id| ui.flags(id).takes_right_button);
        }
        // a resize owns every motion and release, whatever button they name: terminals
        // differ in how they report a drag
        if let Some(mut resize) = self.mouse.resizing.take() {
            match kind {
                Motion => {
                    self.apply_resize(app, &mut resize, Point::new(event.x, event.y));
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
            self.right_button(app, target, event);
            return;
        }

        let extra = event.button >= EXTRA_BUTTONS && matches!(kind, Press | Release);
        // a press in a floating window brings it to the front
        if !extra
            && kind == Press
            && let Some(id) = target
            && self.raises_on_press(app, id, event.x, event.y)
        {
            self.raise(id, true);
        }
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
            self.rest_motion(app, target, Point::new(event.x, event.y));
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

    fn right_button(&mut self, app: &mut A, target: Option<WidgetId>, event: &MouseEvent) {
        let at = Point::new(event.x, event.y);
        match event.kind {
            MouseKind::Press => {
                self.mouse.right = target.map(|target| {
                    let resize = self.resize_owner(app, target, at);
                    RightPress { at, target, resize, moved: false }
                });
                if let Some(id) = target
                    && self.raises_on_press(app, id, event.x, event.y)
                {
                    self.raise(id, true);
                }
            }
            MouseKind::Motion => {
                let Some(press) = &mut self.mouse.right else { return };
                if press.moved || press.at == at {
                    return;
                }
                press.moved = true;
                let (from, owner) = (press.at, press.resize);
                if let Some(mut resize) = owner.and_then(|id| self.begin_resize(app, id, from)) {
                    self.apply_resize(app, &mut resize, at);
                    self.mouse.resizing = Some(resize);
                }
            }
            MouseKind::Release => {
                if let Some(press) = self.mouse.right.take()
                    && !press.moved
                {
                    self.open_context_menu(app, press.target, at);
                }
            }
            _ => {}
        }
    }

    /// An overlay that cares where the pointer goes outside it hears of it (a menu the pointer
    /// opened closes when it leaves); the motion still goes to what is under it.
    fn tell_overlays_elsewhere(&mut self, app: &mut A, at: Point) {
        let mut layer = self.overlays.len();
        while layer > 0 {
            layer -= 1;
            // one that heard may have closed itself
            if layer < self.overlays.len() && !self.owns(app, layer, at) {
                let id = self.store.id(self.overlays.root(layer));
                self.ask(app, id, &mut MenuAsk::Elsewhere(at));
            }
        }
    }

    /// Whether the press closed an overlay it was beside; the topmost that owns the cell
    /// shields those below.
    fn press_outside(&mut self, app: &mut A, at: Point) -> bool {
        for layer in (0..self.overlays.len()).rev() {
            // nobody can have aimed at one that was never on screen
            if let Some(used_up) = self.press_on_unseen(app, layer, at) {
                if used_up {
                    self.mouse.used_up = true;
                    return true;
                }
                continue;
            }
            let mut owns = self.owns(app, layer, at);
            let root = self.overlays.root(layer);
            let id = self.store.id(root);
            owns = owns || self.ask(app, id, &mut MenuAsk::Owns(at));
            if !owns && self.overlay_of(root).closes_outside() {
                self.remove(id);
                return true;
            }
            if owns || self.overlay_of(root).kind == OverlayKind::Modal {
                break;
            }
        }
        false
    }

    /// For a layer no frame has shown yet: whether the press is used up by it. A suggestion
    /// list never takes one, which leaves a double click to the field it lies over.
    fn press_on_unseen(&self, app: &A, layer: usize, at: Point) -> Option<bool> {
        if self.overlays.seen(layer) {
            return None;
        }
        let root = self.overlays.root(layer);
        let what = self.overlay_of(root);
        Some(match what.kind {
            OverlayKind::Hint | OverlayKind::Suggestions => false,
            kind => {
                kind == OverlayKind::Modal
                    || what.closes_outside()
                    || self.box_of(app, root).is_none_or(|boxed| boxed.contains(at.x, at.y))
            }
        })
    }

    fn raises_on_press(&self, app: &A, id: WidgetId, x: i32, y: i32) -> bool {
        // nothing to raise without two overlays
        if self.overlays.len() < 2 {
            return false;
        }
        let Some(index) = self.store.find(id) else { return false };
        let widget = self.store.slots[index].widget.as_deref();
        let view = self.view_of(app, index as u32, self.timers.clock.now());
        widget.is_some_and(|w| w.raises_on_press(&view, x, y))
    }

    fn scrollable(&self, app: &A, id: WidgetId) -> bool {
        let Some(index) = self.store.find(id) else { return false };
        let widget = self.store.slots[index].widget.as_deref();
        let view = self.view_of(app, index as u32, self.timers.clock.now());
        widget.is_some_and(|w| w.scrollable(&view))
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
                px: MouseEvent::LOST,
                py: MouseEvent::LOST,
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
        self.flash_pressed(id);
        // the first click did its own work; two on the same thing add a double click
        // a click that took its widget away was still the last one
        let Some(index) = self.store.find(id) else {
            self.mouse.last_click = None;
            return;
        };
        let now = self.timers.clock.now();
        let widget = self.store.slots[index].widget.as_ref();
        let element =
            widget.map_or(0, |w| w.click_element(&self.view_of(app, index as u32, now), at));
        if self.pair_click(id, element) {
            self.call(id, |w, ui| w.double_click(app, ui, id, at));
        }
    }

    /// Notes a click on `element` of the widget: whether it is the second of a double click.
    pub(crate) fn pair_click(&mut self, id: WidgetId, element: u64) -> bool {
        let now = self.timers.clock.now();
        let window = self.mouse.double_click;
        let double = self.mouse.last_click.is_some_and(|(last, what, when)| {
            last == id && what == element && now.saturating_sub(when) <= window
        });
        // a third click starts a new pair
        self.mouse.last_click = (!double).then_some((id, element, now));
        double
    }

    /// The next click starts a new pair: something came between.
    pub(crate) fn forget_click(&mut self) {
        self.mouse.last_click = None;
    }
}

#[cfg(test)]
mod tests;
