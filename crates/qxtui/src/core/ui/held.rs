//! Held keys: asking the terminal to report releases, and letting go of keys it never will.

use super::*;
use crate::core::keyboard::KeyboardState;

/// Kitty keyboard flags: every key told apart, and with it its modifiers.
const MODIFIERS: u8 = 1;
/// Event types, alternate keys, every key as an escape code and the text it types, too.
const RELEASES: u8 = 31;

#[derive(Default)]
pub(super) struct Protocol {
    modifiers: bool,
    releases: bool,
    /// The terminal said it reports releases.
    available: bool,
}

impl<A: App> Ui<A> {
    /// The keys held now.
    pub fn keys(&self) -> &KeyboardState {
        &self.store.keys
    }

    /// Asks the terminal for modifiers on the keys that would come without them.
    pub fn kitty_keyboard(&mut self, on: bool) {
        self.keyboard.modifiers = on;
        self.ask_keyboard(false);
    }

    /// Asks the terminal to report releases, so [`Ui::keys`] knows what is held and
    /// [`App::on_key_release`] and [`Widget::key_release`](crate::core::Widget::key_release)
    /// hear keys come up. Releases never reach the handlers of presses. The modifier keys
    /// then come as keys of their own. Whether the terminal took it:
    /// [`Ui::key_releases_available`].
    pub fn key_releases(&mut self, on: bool) {
        if self.keyboard.releases == on {
            return;
        }
        self.keyboard.releases = on;
        if !on {
            self.release_keys();
        }
        self.ask_keyboard(false);
    }

    /// True once the terminal confirmed it reports releases. It stays false on terminals
    /// without the kitty keyboard protocol: there, plan for presses and auto-repeat only.
    pub fn key_releases_available(&self) -> bool {
        self.keyboard.available
    }

    /// Puts the flags wanted on the terminal; `force` pushes them again on a screen that has
    /// lost them.
    pub(super) fn ask_keyboard(&mut self, force: bool) {
        let Protocol { modifiers, releases, .. } = self.keyboard;
        let want = (u8::from(modifiers) * MODIFIERS) | (u8::from(releases) * RELEASES);
        let Some(host) = &mut self.host else { return };
        // a terminal entered again is asked only for what it had
        if !host.framed || (force && host.flags == 0) || (!force && want == host.flags) {
            return;
        }
        let fresh = host.flags == 0 || force;
        let set: &[u8] = match want {
            0 => b"\x1b[<u",
            MODIFIERS if fresh => b"\x1b[>1u",
            MODIFIERS => b"\x1b[=1;1u",
            _ if fresh => b"\x1b[>31u",
            _ => b"\x1b[=31;1u",
        };
        host.presenter.submit_control(set);
        let had = host.flags & 2 != 0;
        host.flags = want;
        if want & 2 != 0 {
            // a key held while the focus leaves never reports its release here, so losing
            // the focus lets go of everything; then ask what took effect
            host.presenter.submit_control(b"\x1b[?1004h\x1b[?u");
        } else if had {
            host.presenter.submit_control(b"\x1b[?1004l");
            self.keyboard.available = false;
        }
    }

    /// Lets go of every held key, telling the app once no handler is running.
    pub(super) fn release_keys(&mut self) {
        let tasks = &mut self.tasks;
        self.store.keys.release_all(|key| tasks.push_back(Task::KeyRelease(key)));
    }

    /// Lets go of the held keys if the focus left before the next key.
    pub(super) fn hear_focus_loss(&mut self, app: &mut A) {
        let lost = self.host.as_mut().is_some_and(|host| host.parser.take_focus_lost_here());
        if lost && self.keyboard.available {
            self.release_keys();
            self.settle(app);
        }
    }

    /// Another terminal has the screen: nothing the last one said or held down stands.
    pub(super) fn forget_keyboard(&mut self) {
        self.keyboard.available = false;
        if let Some(host) = &mut self.host {
            host.parser.forget_keyboard();
        }
        self.release_keys();
    }

    /// What comes before a frame's keys.
    pub(super) fn begin_keys(&mut self, app: &mut A) {
        let Some(host) = &mut self.host else { return };
        let confirmed = host.parser.keyboard_flags().is_some_and(|flags| flags & 2 != 0);
        self.keyboard.available |= self.keyboard.releases && confirmed;
        self.store.keys.begin_frame();
        self.hear_focus_loss(app);
        // no releases will come: a key is down only for the frame its press arrived in
        if !self.keyboard.available && self.store.keys.any_down() {
            self.store.keys.clear();
        }
    }
}
