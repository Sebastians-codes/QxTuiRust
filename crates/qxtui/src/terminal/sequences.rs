//! The escape sequences that open and close a TUI session.

/// Pixel mode (?1016) is enabled later, only once the CSI 16 t reply proves the terminal can
/// answer it: pixel coordinates misread as cells would break all input.
pub const ENTER: &[u8] = concat!(
    "\x1b[?1049h", // alternate screen
    "\x1b[?25l",   // hide cursor
    "\x1b[?1003h", // mouse press/release + any-motion (hover)
    "\x1b[?1006h", // SGR encoding (unlimited coordinates)
    "\x1b[16t",    // cell size in px
    "\x1b[14t",    // window size in px (fallback cell probe)
    "\x1b[>q",     // XTVERSION: who are we talking to?
    // no auto-wrap: a frame drawn for a wider window, still in flight when it shrinks, clips at
    // the edge instead of wrapping (and scrolling the screen)
    "\x1b[?7l",
    // default pen: a program killed mid-frame leaves its colours set, and terminals erase with
    // the current background
    "\x1b[0m",
    "\x1b[2J", // clear
)
.as_bytes();

/// XTSHIFTESCAPE: asks for Shift with the mouse, which a terminal otherwise keeps for selecting
/// its own text. Only an app that wants it sends it, and then leaving takes it back.
pub(crate) const SHIFT_MOUSE_ON: &[u8] = b"\x1b[>1s";
pub(crate) const SHIFT_MOUSE_OFF: &[u8] = b"\x1b[>0s";

/// OSC 22 with no name: the pointer is the terminal's own again.
pub(crate) const POINTER_RESET: &[u8] = b"\x1b]22;\x1b\\";
/// Both of the above, for leaving in one piece.
pub(crate) const SHIFT_MOUSE_OFF_POINTER_RESET: &[u8] = b"\x1b[>0s\x1b]22;\x1b\\";

/// What leaving writes ahead of the usual sequences, for what was asked of the terminal.
pub(crate) const fn owed(shift_mouse: bool, pointer: bool) -> &'static [u8] {
    match (shift_mouse, pointer) {
        (true, true) => SHIFT_MOUSE_OFF_POINTER_RESET,
        (true, false) => SHIFT_MOUSE_OFF,
        (false, true) => POINTER_RESET,
        (false, false) => b"",
    }
}

/// Ends an escape sequence cut in half, then the synchronized update a frame opened.
pub(super) const CUT: &[u8] = b"\x18\x1b[?2026l";

pub(super) const LEAVE_SCREEN: &[u8] = b"\x1b[?1049l";

/// Every mode [`ENTER`] turned on, off again; the screen stays.
pub const EXIT_MODES: &[u8] = concat!(
    "\x1b[<u",     // kitty keyboard flags popped (if an app pushed them)
    "\x1b[?1004l", // focus reporting off (key releases turn it on)
    "\x1b[?2004l", // bracketed paste off (if an app turned it on)
    "\x1b[?1003l", // mouse off
    "\x1b[?1016l",
    "\x1b[?1006l",
    "\x1b[?7h",  // auto-wrap back on
    "\x1b[0 q",  // the cursor's shape back to the user's own
    "\x1b[?25h", // show cursor
)
.as_bytes();

/// [`EXIT_MODES`], then off the alternate screen.
pub const EXIT: &[u8] = concat!(
    "\x1b[<u",
    "\x1b[?1004l",
    "\x1b[?2004l",
    "\x1b[?1003l",
    "\x1b[?1016l",
    "\x1b[?1006l",
    "\x1b[?7h",
    "\x1b[0 q",
    "\x1b[?25h",
    "\x1b[?1049l", // leave alternate screen
)
.as_bytes();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_is_the_modes_off_then_the_screen_left() {
        assert_eq!(EXIT, [EXIT_MODES, b"\x1b[?1049l"].concat());
        assert!(!EXIT_MODES.windows(8).any(|w| w == b"\x1b[?1049l"));
    }
}
