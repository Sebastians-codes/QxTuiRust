//! What the terminal says of itself, and what it is asked to do because of it: the shortcuts
//! its name is trusted with, and mouse reports in pixels.

use std::time::Duration;

use super::time::Due;
use super::{App, Ui};
use crate::anim::AnimId;
use crate::terminal::KeyParser;
use crate::terminal::caps;

/// Asks whether the terminal reports the mouse in pixels (DECRQM of mode 1016).
const ASK: &[u8] = b"\x1b[?1016$p";
const PIXELS_ON: &[u8] = b"\x1b[?1016h";
/// Switches to pixels; the question behind it marks where in the input the pixels begin.
const PIXELS: &[u8] = b"\x1b[?1016h\x1b[?1016$p";
/// Back to cells, with two questions behind it: a terminal that doesn't know the first answers
/// the second device attributes.
const CELLS: &[u8] = b"\x1b[?1016l\x1b[?1016$p\x1b[>c";
const PIXELS_OFF: &[u8] = b"\x1b[?1016l";
/// How long reports are dropped for an answer that doesn't come, the first time.
const PATIENCE: Duration = Duration::from_secs(2);
/// Asks for the size of a cell and of the window in pixels.
const SIZES: &[u8] = b"\x1b[16t\x1b[14t";

/// Asks what the terminal's own ground looks like (OSC 11).
const GROUND: &[u8] = b"\x1b]11;?\x1b\\";

/// What has been done about the terminal that is there.
#[derive(Default)]
pub(super) struct Told {
    named: bool,
    asked: bool,
    asked_ground: bool,
    /// It was told to report pixels.
    pixels: bool,
    /// The timer that ends the wait for an answer, while reports are dropped.
    pub(super) wait: Option<AnimId>,
    /// How often an answer did not come in time: each makes the next wait twice as long,
    /// so a terminal that is only slow is waited for in the end.
    gave_up: u32,
}

/// A parser whose mouse events are in an app's units.
pub(super) fn parser() -> KeyParser {
    let mut parser = KeyParser::new();
    parser.app_units((0, 0));
    parser
}

impl<A: App> Ui<A> {
    /// Acts on what has been read since the last turn.
    pub(super) fn heed_terminal(&mut self) {
        let cell = self.cell_pixels();
        let Some(host) = &mut self.host else { return };
        if !host.parser.mouse_is_unsure()
            && let Some(wait) = host.told.wait.take()
        {
            self.timers.cancel(wait);
        }
        let mut hold = false;
        // only the graphical look has a use for the answer
        if self.store.shaped && !host.told.asked_ground {
            host.told.asked_ground = true;
            host.presenter.submit_control(GROUND);
        }
        let ground = host.parser.background();
        if cell.w > 0 && cell.h > 0 {
            host.parser.app_units((cell.w, cell.h));
            if !host.told.asked {
                host.told.asked = true;
                host.presenter.submit_control(ASK);
            }
        }
        // no switch before the size of a cell is known: a report couldn't be placed
        if !host.told.pixels && host.told.asked && host.parser.pixel_mouse_supported() == Some(true)
        {
            host.told.pixels = true;
            // one that says it is in pixels already has nothing left to switch, unless
            // that may be an answer from before it was told to stop
            if host.parser.in_pixels() && host.told.gave_up == 0 {
                host.presenter.submit_control(PIXELS_ON);
            } else {
                host.parser.mouse_unsure();
                host.presenter.submit_control(PIXELS);
                hold = true;
            }
        }
        if !host.told.named
            && let Some(name) = host.parser.terminal_name()
        {
            host.told.named = true;
            self.renderer.use_rep = caps::rep_safe(Some(name));
            self.renderer.erase_with_background = caps::background_erase_safe(Some(name));
            if !self.hardware_scroll_set {
                self.renderer.hardware_scroll = caps::hardware_scroll_safe(Some(name));
            }
        }
        if hold {
            self.await_units();
        }
        if let Some(ground) = ground {
            self.set_terminal_ground(ground);
        }
    }

    /// Reports were just held back: a terminal that never says must not lose its mouse.
    fn await_units(&mut self) {
        let Some(host) = &mut self.host else { return };
        if let Some(wait) = host.told.wait.take() {
            self.timers.cancel(wait);
        }
        let patience = PATIENCE * (1 << host.told.gave_up.min(5));
        host.told.wait = Some(self.timers.every(patience, Due::Units));
    }

    /// The answer did not come in time.
    pub(super) fn give_up_on_units(&mut self) {
        let Some(host) = &mut self.host else { return };
        if let Some(wait) = host.told.wait.take() {
            self.timers.cancel(wait);
        }
        if host.parser.give_up_on_units() {
            host.told.pixels = false;
            host.told.gave_up += 1;
            host.presenter.submit_control(PIXELS_OFF);
        }
    }

    /// The window changed size, and the cells may have with it: reports wait for the answers.
    pub(super) fn ask_cell_size(&mut self) {
        // one that never gave a size has none that could be out of date
        if self.cell_pixels().w == 0 {
            return;
        }
        let Some(host) = &mut self.host else { return };
        // a window that came to the session brings its own colours, and its own size
        if host.told.asked_ground {
            host.presenter.submit_control(GROUND);
        }
        host.presenter.submit_control(SIZES);
        if host.told.pixels {
            host.parser.mouse_unsure();
            host.presenter.submit_control(ASK);
            self.await_units();
        }
    }

    /// The terminal was entered again, the `same` one as before or another.
    pub(super) fn enter_again_as_told(&mut self, same: bool) {
        let Some(host) = &mut self.host else { return };
        if same {
            // leaving turned pixels off
            if host.told.pixels {
                host.parser.mouse_unsure();
                host.presenter.submit_control(PIXELS);
                self.await_units();
            }
            return;
        }
        // the one there may still be the one that was told to report pixels
        let leaving = host.told.pixels;
        if leaving {
            host.presenter.submit_control(CELLS);
        }
        host.parser.forget_pixel_mouse(leaving);
        if let Some(wait) = host.told.wait.take() {
            self.timers.cancel(wait);
        }
        host.told = Told::default();
        self.renderer.use_rep = false;
        self.renderer.erase_with_background = false;
        if !self.hardware_scroll_set {
            self.renderer.hardware_scroll = false;
        }
        if leaving {
            self.await_units();
        }
    }
}
