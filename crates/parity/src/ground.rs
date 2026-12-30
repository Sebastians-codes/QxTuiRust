//! What the port sends before a scroll and the C# doesn't (parity/DIVERGENCES.md).

use std::ops::Range;

const DEFAULT: &[u8] = b"\x1b[49m";

/// The background of the terminal's pen, read from the port's own frames.
#[derive(Default)]
pub struct Ground {
    /// The pen may have one of its own.
    own: bool,
}

impl Ground {
    /// Nobody knows what the pen has: frames were dropped.
    pub fn unknown(&mut self) {
        self.own = true;
    }

    /// Follows the next frame; answers where it sets the default background for its scroll.
    /// Without a scroll, or with the default in the pen, it doesn't.
    pub fn before_scroll(&mut self, frame: &[u8]) -> Option<Range<usize>> {
        let text = String::from_utf8_lossy(frame);
        let own = self.own;
        self.own = is_own_after(&text, own);
        // only a scroll sets the region
        let region = text.match_indices("\x1b[").map(|(at, _)| at).find(|&at| {
            let rest = text[at + 2..].trim_start_matches(|c: char| c.is_ascii_digit() || c == ';');
            rest.starts_with('r')
        });
        let at = region.filter(|_| own)?;
        assert!(frame[..at].ends_with(DEFAULT), "a scroll with a background of the pen's");
        Some(at - DEFAULT.len()..at)
    }

    /// Takes that out of `frame`; answers whether it was there.
    pub fn take(&mut self, frame: &mut Vec<u8>) -> bool {
        let set = self.before_scroll(frame);
        set.map(|set| frame.drain(set)).is_some()
    }
}

/// Whether the pen has a background of its own after `frame`.
fn is_own_after(frame: &str, before: bool) -> bool {
    let mut own = before;
    for part in frame.split("\x1b[").skip(1) {
        let end = part.find(|c: char| !matches!(c, '0'..=':' | ';' | '?'));
        let Some((codes, "m")) = end.map(|end| (&part[..end], &part[end..=end])) else { continue };
        let mut codes = codes.split(';');
        while let Some(code) = codes.next() {
            match code {
                "" | "0" | "49" => own = false,
                "38" | "48" | "58" => {
                    own |= code == "48";
                    let more = if codes.next() == Some("2") { 3 } else { 1 };
                    codes.by_ref().take(more).for_each(drop);
                }
                _ => {}
            }
        }
    }
    own
}
