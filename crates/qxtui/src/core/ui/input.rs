//! Keys and focus: who has the keyboard, and who is offered a key.

use super::menu::BarAsk;
use super::*;
use crate::terminal::{Key, KeyEvent, KeyKind};

pub(super) const PASTE_ON: &[u8] = b"\x1b[?2004h";
const PASTE_OFF: &[u8] = b"\x1b[?2004l";

impl<A: App> Ui<A> {
    /// The widget with the keyboard.
    pub fn focused(&self) -> Option<WidgetId> {
        self.store.focus.filter(|&id| self.store.find(id).is_some())
    }

    /// Gives `id` the keyboard. A stale id changes nothing.
    pub fn focus(&mut self, id: impl Into<WidgetId>) {
        let id = id.into();
        if self.store.find(id).is_some() {
            self.set_focus(Some(id));
        }
    }

    /// Has `id` give the keyboard up, if it has it by then, once what was said has been heard.
    pub(crate) fn let_go(&mut self, id: WidgetId) {
        self.let_go = Some(id);
    }

    /// Takes the keyboard from whoever has it.
    pub fn blur(&mut self) {
        self.set_focus(None);
    }

    /// Whether Tab and Shift+Tab move the focus; `true` from the start. Off, they reach the
    /// focused widget as any key does.
    pub fn tab_cycles_focus(&mut self, cycles: bool) {
        self.tab_cycles = cycles;
    }

    /// The keyboard goes back to where it was before an overlay or a drag, when nothing has
    /// taken it since.
    pub(super) fn give_focus_back(&mut self, before: Option<WidgetId>) {
        if let Some(before) = before
            && self.focused().is_none()
            && self.store.find(before).is_some_and(|i| self.store.slots[i].flags & MOUNTED != 0)
        {
            self.set_focus(Some(before));
        }
    }

    pub(super) fn set_focus(&mut self, to: Option<WidgetId>) {
        let from = self.focused();
        if from == to {
            return;
        }
        // the containers around both ends paint again too: their frames may show focus
        self.mark_up(from);
        self.store.focus = to;
        self.mark_up(to);
        if let Some(focused) = to {
            let mut above = self.parent(focused);
            while let Some(id) = above {
                self.tasks.push_back(Task::DescendantFocused(id, focused));
                above = self.parent(id);
            }
        }
        for end in [from, to].into_iter().flatten() {
            self.tasks.push_back(Task::FocusHeld(end));
        }
        self.tasks.push_back(Task::FocusChanged(to));
    }

    fn mark_up(&mut self, from: Option<WidgetId>) {
        let Some(mut at) = from.and_then(|id| self.store.find(id)) else { return };
        loop {
            self.mark(at);
            let parent = self.store.slots[at].parent;
            if parent == NONE {
                break;
            }
            at = parent as usize;
        }
    }

    /// The next (`back`: the one before) widget that can take the keyboard, in tree order.
    fn cycle_focus(&mut self, back: bool) {
        if self.tree_changed {
            self.rebuild_order();
        }
        let focusable: Vec<WidgetId> = self
            .order
            .iter()
            .map(|&index| self.store.id(index))
            .filter(|&id| self.flags(id).focusable && self.enabled(id))
            .collect();
        self.step_focus(&focusable, back);
    }

    /// Tab's round through the widgets under `root`, a window that keeps the keyboard to itself.
    /// Nothing while the focus is in a window in front of it, or with Tab's cycling off.
    pub(crate) fn cycle_focus_within(&mut self, root: WidgetId, back: bool) {
        let Some(slot) = self.store.find(root).map(|i| i as u32) else { return };
        let layer =
            |id: WidgetId| self.store.find(id).and_then(|i| self.overlays.layer_of(i as u32));
        // a window may have the keyboard itself, or a widget in it
        let front =
            self.focused().and_then(|id| layer(id).or_else(|| layer(self.overlay_around(id)?)));
        if !self.tab_cycles || front > layer(root) {
            return;
        }
        if self.tree_changed {
            self.rebuild_order();
        }
        let inside: Vec<WidgetId> = self
            .order
            .iter()
            .map(|&index| self.store.id(index))
            .filter(|&id| id != root && self.store.within(id, slot))
            .filter(|&id| self.flags(id).focusable && self.enabled(id))
            .collect();
        self.step_focus(&inside, back);
    }

    fn step_focus(&mut self, focusable: &[WidgetId], back: bool) {
        let count = focusable.len();
        if count == 0 {
            return;
        }
        let current = self.focused().and_then(|id| focusable.iter().position(|&f| f == id));
        let next = match (current, back) {
            (Some(at), false) => (at + 1) % count,
            (Some(at), true) => (at + count - 1) % count,
            // nothing focused: Shift+Tab starts at the last
            (None, false) => 0,
            (None, true) => count - 1,
        };
        self.set_focus(Some(focusable[next]));
    }

    /// What a widget is, as it says now. Nothing for one that is running.
    pub(super) fn flags(&self, id: WidgetId) -> Flags {
        let widget = self.store.find(id).and_then(|i| self.store.slots[i].widget.as_deref());
        widget.map_or_else(Flags::default, |w| w.flags())
    }

    /// Offers a key to the widget. A disabled one hears nothing.
    fn key_to(&mut self, app: &mut A, id: WidgetId, key: &KeyEvent) -> bool {
        if !self.enabled(id) {
            return false;
        }
        let used = self.input_to(app, id, |w, app, ui| w.key(app, ui, id, key));
        if used {
            self.invalidate(id);
        }
        used
    }

    /// A key from the terminal, offered in turn to the app's `key_preview`, Tab's focus
    /// cycling, the focused widget (not the ones above it) and the app's `on_key`. A release
    /// goes to the focused widget and then the app's `on_key_release` only.
    pub fn dispatch_key(&mut self, app: &mut A, key: &KeyEvent) {
        self.store.acts = self.store.acts.wrapping_add(1);
        self.settle(app);
        self.route_key(app, key);
        self.settle(app);
    }

    fn route_key(&mut self, app: &mut A, key: &KeyEvent) {
        if key.kind == KeyKind::Release {
            self.hand_out_release(app, key);
            return;
        }
        self.cancel_tooltip();
        self.settle(app);
        // the keys stay with the window a drag left
        if key.key == Key::Escape && self.call_off_away(app) {
            return;
        }
        if key.key == Key::Escape && self.dragging {
            self.call_off_at_home();
            self.end_cancelled(app);
            return;
        }
        let mut at = self.previews.len();
        while at > 0 {
            at -= 1;
            // one that used the key may have taken others off the screen
            let Some(&id) = self.previews.get(at) else { continue };
            if self.is_mounted(id) && self.ask(app, id, &mut BarAsk::Key(*key)) {
                return;
            }
        }
        if self.with_app(app, |app, ui| app.key_preview(ui, key)) {
            return;
        }
        // The overlays hear it first, from the front. The one the focus is inside lets the
        // focused widget have it before itself: a modal would swallow what a field types.
        let inside = self.focused().and_then(|id| Some((id, self.overlay_around(id)?)));
        let mut offered = None;
        let mut layer = self.overlays.len();
        while layer > 0 {
            layer -= 1;
            // one that took the key may have closed itself and others
            if layer >= self.overlays.len()
                || self.overlay_of(self.overlays.root(layer)).kind == OverlayKind::Hint
            {
                continue;
            }
            let root = self.store.id(self.overlays.root(layer));
            if let Some((focused, around)) = inside
                && around == root
            {
                // copying is the focused widget's too, before what would swallow the key
                if self.key_to(app, focused, key) || self.edit_key(app, focused, key) {
                    return;
                }
                offered = Some(focused);
                if layer >= self.overlays.len() || self.store.id(self.overlays.root(layer)) != root
                {
                    continue;
                }
            }
            if self.key_to(app, root, key) {
                return;
            }
        }
        if matches!(key.key, Key::Tab | Key::BackTab) && self.tab_cycles {
            self.cycle_focus(key.key == Key::BackTab);
            return;
        }
        if let Some(id) = self.focused()
            && offered != Some(id)
            && (self.key_to(app, id, key) || self.edit_key(app, id, key))
        {
            return;
        }
        self.with_app(app, |app, ui| app.on_key(ui, key));
    }

    /// Copy and select-all, as control characters or as letters with Ctrl, for what `id` left.
    fn edit_key(&mut self, app: &mut A, id: WidgetId, key: &KeyEvent) -> bool {
        if key.key != Key::Char {
            return false;
        }
        let is = |control: char, letter: char| {
            key.ch == control || key.ctrl && key.ch.eq_ignore_ascii_case(&letter)
        };
        if is('\u{3}', 'c') {
            return self.copy_selection(app, id);
        }
        if is('\u{1}', 'a') && self.call(id, |w, ui| w.select_all(app, ui, id)) == Some(true) {
            self.invalidate(id);
            return true;
        }
        false
    }

    /// The root of the overlay `id` lies in, unless it is that root itself or in none.
    fn overlay_around(&self, id: WidgetId) -> Option<WidgetId> {
        let mut at = id;
        while let Some(above) = self.parent(at) {
            at = above;
            let slot = self.store.find(at)?;
            if self.overlays.layer_of(slot as u32).is_some() {
                return Some(at);
            }
        }
        None
    }

    /// To the focused widget, disabled or not, and past it to the app.
    pub(super) fn hand_out_release(&mut self, app: &mut A, key: &KeyEvent) {
        if let Some(id) = self.focused()
            && self.call(id, |w, ui| w.key_release(app, ui, id, key)) == Some(true)
        {
            self.invalidate(id);
            return;
        }
        self.with_app(app, |app, ui| app.on_key_release(ui, key));
    }

    /// Runs one of the app's own handlers: what widgets say in it arrives after it.
    pub(super) fn with_app<R>(&mut self, app: &mut A, f: impl FnOnce(&mut A, &mut Self) -> R) -> R {
        self.running += 1;
        let answer = f(app, self);
        self.running -= 1;
        answer
    }

    /// A key for one widget, as if it had the keyboard; `true` when it used it.
    pub fn send_key(&mut self, app: &mut A, id: impl Into<WidgetId>, key: &KeyEvent) -> bool {
        let used = self.key_to(app, id.into(), key);
        self.settle(app);
        used
    }

    /// Pasted text, offered to the app's `on_paste`. `false`: nobody took it, and it is to be
    /// typed as keys.
    pub fn dispatch_paste(&mut self, app: &mut A, text: &str) -> bool {
        self.store.acts = self.store.acts.wrapping_add(1);
        self.settle(app);
        let mut taken = self.with_app(app, |app, ui| app.on_paste(ui, text));
        self.settle(app);
        if !taken && self.paste_into_inputs {
            taken = self.paste_into_focused(app, text);
        }
        taken
    }

    /// Pasted text for the focused widget; `false` when none has the keyboard or it takes no
    /// pastes, so that [`App::on_paste`] can try this first and keep what is left.
    pub fn paste_into_focused(&mut self, app: &mut A, text: &str) -> bool {
        // from the front: an overlay that searches as it is typed into, or the field focused in one
        for layer in (0..self.overlays.len()).rev() {
            let root = self.store.id(self.overlays.root(layer));
            if self.overlay_of(self.overlays.root(layer)).takes_paste {
                return self.send_paste(app, root, text);
            }
            let focused = self.focused();
            if let Some(focused) = focused.filter(|&id| self.overlay_around(id) == Some(root)) {
                return self.send_paste(app, focused, text);
            }
        }
        self.focused().is_some_and(|id| self.send_paste(app, id, text))
    }

    /// Has pastes arrive whole in the focused input, so that their line ends submit nothing.
    /// Off from the start: a paste is then typed as keys.
    pub fn paste_into_inputs(&mut self, on: bool) {
        if self.paste_into_inputs == on {
            return;
        }
        self.paste_into_inputs = on;
        // an app that asked for pastes itself keeps getting them
        if !self.modes.contains(&PASTE_ON)
            && let Some(host) = &mut self.host
        {
            host.presenter.submit_control(if on { PASTE_ON } else { PASTE_OFF });
        }
    }

    /// Pasted text for one widget; `true` when it takes pastes and used this one.
    pub fn send_paste(&mut self, app: &mut A, id: impl Into<WidgetId>, text: &str) -> bool {
        let id = id.into();
        let used =
            self.enabled(id) && self.call(id, |w, ui| w.paste(app, ui, id, text)) == Some(true);
        if used {
            self.invalidate(id);
        }
        self.settle(app);
        used
    }
}

#[cfg(test)]
mod tests;
