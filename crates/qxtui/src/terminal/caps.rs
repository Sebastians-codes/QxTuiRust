//! Per-terminal feature gates keyed off the XTVERSION identity. Defaults stay conservative: a
//! feature whose misbehaviour corrupts the screen is off unless the terminal is on the proven
//! list. Observed evidence, not vendor claims.
//!
//! Where a silent terminal is judged by its environment, the caller reads it and passes it in.

/// How a terminal re-wraps an inline band whose rows grow into more lines than fit, when that
/// pushes the band's top into the scrollback (where nothing can erase it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandOverflow {
    /// Nothing is cleaned up: that path never touches a line above the band. Konsole crops
    /// cursor-addressed lines and answers the bottom row with the band's top right there.
    /// Alacritty re-wraps bottom-anchored and does not carry the saved cursor.
    Unknown,
    /// foot 1.28: the band's end lands on the bottom row, the cursor (on its top) clamped to it.
    EndOnBottomRow,
}

// "hyq " is hyq's own emulator ("hyq 0.1.0 (hyqx-compatible)"), not Hyqx
const REP: &[&str] = &["xterm", "kitty", "wezterm", "ghostty", "foot", "contour", "hyq "];
const BCE: &[&str] =
    &["xterm", "kitty", "wezterm", "ghostty", "foot", "alacritty", "contour", "hyq "];
const SCROLL: &[&str] = &["xterm", "kitty", "wezterm", "alacritty", "contour", "ghostty", "hyq "];
// hyqx answers the graphics query itself, OK only when the terminal it is attached to shows
// images, so its answer can be trusted
const GRAPHICS: &[&str] = &["kitty", "ghostty", "hyqx"];

/// Whether `name` holds one of `needles` (all ASCII), ignoring ASCII case.
fn names(name: Option<&str>, needles: &[&str]) -> bool {
    name.is_some_and(|name| {
        needles
            .iter()
            .any(|n| name.as_bytes().windows(n.len()).any(|w| w.eq_ignore_ascii_case(n.as_bytes())))
    })
}

/// Whether the terminal erases in the pen's background colour (BCE).
pub fn background_erase_safe(name: Option<&str>) -> bool {
    names(name, BCE)
}

/// Whether the terminal implements REP (CSI n b, repeat the last character).
pub fn rep_safe(name: Option<&str>) -> bool {
    names(name, REP)
}

/// Whether hardware scroll can be trusted.
pub fn hardware_scroll_safe(name: Option<&str>) -> bool {
    names(name, SCROLL)
}

/// Whether a terminal that answered the kitty graphics query OK also draws Unicode
/// placeholders. The query alone is not enough (Konsole and WezTerm answer it and draw them
/// poorly or not at all). By XTVERSION name or, when the terminal did not say, by the
/// TERM_PROGRAM and TERM it set.
pub fn kitty_graphics(name: Option<&str>, term_program: Option<&str>, term: Option<&str>) -> bool {
    if name.is_some() {
        return names(name, GRAPHICS); // it said who it is
    }
    matches!(term_program, Some("ghostty" | "kitty"))
        || matches!(term, Some("xterm-ghostty" | "xterm-kitty"))
}

/// Whether the terminal would print a question for one of its capabilities (XTGETTCAP) as text:
/// Terminal.app does, and the console of older kernels.
pub fn prints_questions(term_program: Option<&str>, term: Option<&str>) -> bool {
    term_program == Some("Apple_Terminal") || term == Some("linux")
}

/// See [`BandOverflow`]. By XTVERSION name or, when the terminal did not say (Alacritty does
/// not answer XTVERSION), by TERM and ALACRITTY_WINDOW_ID.
pub fn inline_band_overflow(
    name: Option<&str>,
    term: Option<&str>,
    alacritty_window: Option<&str>,
) -> BandOverflow {
    let foot = match name {
        Some(name) => name.as_bytes().get(..4).is_some_and(|p| p.eq_ignore_ascii_case(b"foot")),
        // Alacritty's own variable wins over a TERM=foot inherited from whatever started it
        None => {
            alacritty_window.is_none_or(str::is_empty)
                && term.is_some_and(|t| t.starts_with("foot"))
        }
    };
    if foot { BandOverflow::EndOnBottomRow } else { BandOverflow::Unknown }
}

#[cfg(test)]
mod tests {
    use super::BandOverflow::{EndOnBottomRow, Unknown};
    use super::*;

    #[test]
    fn band_overflow_by_name_or_environment() {
        for (name, term, alacritty, expected) in [
            (Some("foot(1.28.0)"), None, None, EndOnBottomRow),
            (Some("alacritty(0.15)"), None, None, Unknown),
            (Some("Konsole 24.12"), Some("foot"), None, Unknown),
            (None, Some("foot-extra"), None, EndOnBottomRow),
            (None, Some("foot"), Some("94371"), Unknown),
            (None, Some("xterm-256color"), None, Unknown),
        ] {
            assert_eq!(inline_band_overflow(name, term, alacritty), expected, "{name:?} {term:?}");
        }
    }

    #[test]
    fn kitty_graphics_by_name_or_environment() {
        for (name, program, term, expected) in [
            (None, Some("ghostty"), None, true),
            (None, None, Some("xterm-kitty"), true),
            (None, Some("tmux"), Some("tmux-256color"), false),
            (Some("foot 1.20"), Some("ghostty"), None, false),
            (Some("kitty(0.40)"), None, None, true),
        ] {
            assert_eq!(kitty_graphics(name, program, term), expected, "{name:?} {program:?}");
        }
    }
}
