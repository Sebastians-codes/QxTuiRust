//! What the terminal says of itself, and what it is asked to do because of it: the shortcuts
//! its name is trusted with, and mouse reports in pixels.

use super::{App, Ui};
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
/// Asks for the size of a cell and of the window in pixels.
const SIZES: &[u8] = b"\x1b[16t\x1b[14t";

/// What has been done about the terminal that is there.
#[derive(Default)]
pub(super) struct Told {
    named: bool,
    asked: bool,
    /// It was told to report pixels.
    pixels: bool,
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
            // one that says it is in pixels already has nothing left to switch
            if host.parser.in_pixels() {
                host.presenter.submit_control(PIXELS_ON);
            } else {
                host.parser.mouse_unsure();
                host.presenter.submit_control(PIXELS);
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
    }

    /// The window changed size, and the cells may have with it: reports wait for the answers.
    pub(super) fn ask_cell_size(&mut self) {
        // one that never gave a size has none that could be out of date
        if self.cell_pixels().w == 0 {
            return;
        }
        let Some(host) = &mut self.host else { return };
        host.presenter.submit_control(SIZES);
        if host.told.pixels {
            host.parser.mouse_unsure();
            host.presenter.submit_control(ASK);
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
            }
            return;
        }
        // the one there may still be the one that was told to report pixels
        let leaving = host.told.pixels;
        if leaving {
            host.presenter.submit_control(CELLS);
        }
        host.parser.forget_pixel_mouse(leaving);
        host.told = Told::default();
        self.renderer.use_rep = false;
        self.renderer.erase_with_background = false;
        if !self.hardware_scroll_set {
            self.renderer.hardware_scroll = false;
        }
    }
}
