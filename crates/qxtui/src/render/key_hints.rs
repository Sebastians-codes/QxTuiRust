//! Shortcuts written the way people read them, whatever way they were written:
//! `ctrl+shift+l` becomes Ctrl+⇧+L, `ctrl+k ctrl+left` two steps, Ctrl+K then Ctrl+←. Steps
//! are apart by blanks, the keys in a step by `+`.

use std::borrow::Cow;

use super::chars::{lower, number, one_line, upper};
use super::{CellBuffer, TextStyle, width};
use crate::{Color, Rect};

/// How a shortcut is shown: as the app wrote it, or as key caps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyHintStyle {
    #[default]
    Text,
    Caps,
}

/// The colours a shortcut is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HintColors {
    pub fg: Color,
    /// Behind it as written.
    pub bg: Color,
    /// Behind a cap.
    pub cap_bg: Color,
}

/// The keys of each step, named for reading.
pub fn steps(hint: &str) -> Vec<Vec<String>> {
    written(hint).map(|step| keys(step).map(name).collect()).collect()
}

/// The steps as written.
fn written(hint: &str) -> impl Iterator<Item = &str> {
    hint.split(' ').filter(|step| !step.is_empty())
}

/// The keys of one step, as written.
fn keys(mut step: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if step.is_empty() {
            return None;
        }
        // a `+` right after another (or first) is the plus key itself
        match step.char_indices().find(|&(at, c)| c == '+' && at > 0) {
            // a `+` at the end joins nothing
            Some((at, _)) => {
                let key = &step[..at];
                step = &step[at + 1..];
                Some(key)
            }
            None => Some(std::mem::take(&mut step)),
        }
    })
}

/// One key's name to show: modifiers and named keys spelled the usual way, another's first
/// letter upper case.
pub fn name(key: &str) -> String {
    named(key).into_owned()
}

/// [`name`], borrowing where the name is one of ours or the key as it is.
fn named(key: &str) -> Cow<'_, str> {
    // the names to know are short, and lowered without a string of their own
    let mut short = [0; 9];
    let low = match short.get_mut(..key.len()) {
        Some(low) if key.is_ascii() => {
            low.copy_from_slice(key.as_bytes());
            low.make_ascii_lowercase();
            Cow::Borrowed(std::str::from_utf8(low).unwrap_or_default())
        }
        _ => Cow::Owned(lower(key)),
    };
    Cow::Borrowed(match &*low {
        "ctrl" | "control" => "Ctrl",
        "shift" => "⇧",
        "alt" | "meta" | "option" => "Alt",
        "super" | "cmd" | "win" => "Super",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "enter" | "return" => "↵",
        "tab" => "⇥",
        "backspace" => "⌫",
        "delete" | "del" => "Del",
        "esc" | "escape" => "Esc",
        "space" | " " => "Space",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "home" => "Home",
        "end" => "End",
        "insert" => "Ins",
        _ if is_function_key(&low) => return Cow::Owned(low.chars().map(upper).collect()),
        _ => {
            let mut chars = key.chars();
            return match chars.next() {
                Some(first) if first.len_utf16() == 1 && !chars.as_str().is_empty() => {
                    let first_up = upper(first);
                    if first_up == first {
                        Cow::Borrowed(key)
                    } else {
                        Cow::Owned(format!("{first_up}{}", chars.as_str()))
                    }
                }
                _ => Cow::Borrowed(key),
            };
        }
    })
}

fn is_function_key(low: &str) -> bool {
    low.strip_prefix('f').and_then(|n| number(n, 10)).is_some_and(|n| i32::try_from(n).is_ok())
}

/// Appends one step's keys, joined. A letter with a modifier is written upper case (Ctrl+K),
/// alone as typed (vim's g, G).
fn join(step: &str, out: &mut String) {
    let several = keys(step).nth(1).is_some();
    for (i, key) in keys(step).enumerate() {
        if i > 0 {
            out.push('+');
        }
        let key = named(key);
        let mut chars = key.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) if several && c.len_utf16() == 1 => out.push(upper(c)),
            _ => out.push_str(&key),
        }
    }
}

/// The shortcut as plain text: Ctrl+⇧+L, steps apart by a blank.
pub fn text(hint: &str) -> String {
    let mut out = String::new();
    for step in written(hint) {
        if !out.is_empty() {
            out.push(' ');
        }
        join(step, &mut out);
    }
    out
}

/// Hands `each` one cap a step, its keys joined and a blank either side, with its place.
fn caps(hint: &str, mut each: impl FnMut(usize, &str)) {
    // one string for all of them
    let mut cap = String::with_capacity(32);
    for (i, step) in written(hint).enumerate() {
        cap.clear();
        cap.push(' ');
        join(step, &mut cap);
        cap.push(' ');
        each(i, &cap);
    }
}

/// Columns the shortcut takes in a style.
pub fn columns(hint: &str, style: KeyHintStyle) -> i32 {
    match style {
        KeyHintStyle::Text => width::of_text(hint),
        KeyHintStyle::Caps => {
            let mut columns = 0;
            caps(hint, |i, cap| columns += i32::from(i > 0) + width::of_text(cap));
            columns
        }
    }
}

/// Draws the shortcut from column `x`, as written or as a cap a step (Ctrl+K, then P); answers
/// its width.
pub fn draw(
    buf: &mut CellBuffer,
    clip: Rect,
    x: i32,
    y: i32,
    hint: &str,
    style: KeyHintStyle,
    colors: HintColors,
) -> i32 {
    let look = |bg| TextStyle { fg: colors.fg, bg, bold: false };
    if style == KeyHintStyle::Text {
        buf.write_text_clipped(clip, x, y, &one_line(hint), look(colors.bg));
        return width::of_text(hint);
    }
    let mut taken = 0_i32;
    caps(hint, |i, cap| {
        taken = taken.saturating_add(i32::from(i > 0));
        buf.write_text_clipped(
            clip,
            x.saturating_add(taken),
            y,
            &one_line(cap),
            look(colors.cap_bg),
        );
        taken = taken.saturating_add(width::of_text(cap));
    });
    taken
}

/// A cap's colour: the surface lifted a little toward the text, so it reads as a key without
/// shouting; on a filled (selected) row, the fill darkened.
pub fn cap_color(text: Color, surface: Color, on_fill: bool) -> Color {
    if surface.is_rgb() && text.is_rgb() {
        if on_fill { surface.mix(Color::rgb(0, 0, 0), 0.28) } else { surface.mix(text, 0.14) }
    } else {
        Color::palette(if on_fill { 24 } else { 237 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Cell;

    #[test]
    fn shortcuts_are_named_for_reading_whatever_way_they_were_written() {
        for (hint, read) in [
            ("ctrl+shift+l", "Ctrl+⇧+L"),
            ("ctrl+k ctrl+left", "Ctrl+K Ctrl+←"),
            ("space c l", "Space c l"),
            ("g G", "g G"),
            ("ctrl++", "Ctrl++"),
            ("f12 shift+f12", "F12 ⇧+F12"),
            ("alt+enter", "Alt+↵"),
        ] {
            assert_eq!(text(hint), read, "{hint}");
        }
    }

    #[test]
    fn a_plus_at_the_end_joins_nothing() {
        assert_eq!(text("ctrl+"), "Ctrl");
        assert_eq!(text("a++ +"), "A++ +");
    }

    #[test]
    fn caps_are_measured_as_drawn() {
        assert_eq!(columns("Ctrl+P", KeyHintStyle::Text), 6);
        assert_eq!(columns("ctrl+p", KeyHintStyle::Caps), 8);
        assert_eq!(columns("ctrl+k ctrl+p", KeyHintStyle::Caps), 8 + 1 + 8);
    }

    #[test]
    fn a_tab_is_one_blank_of_a_hint() {
        for style in [KeyHintStyle::Text, KeyHintStyle::Caps] {
            let mut buf = CellBuffer::new(12, 1);
            let clip = Rect::new(0, 0, 12, 1);
            let taken = draw(&mut buf, clip, 0, 0, "a\tb", style, HintColors::default());
            assert_eq!(taken, columns("a\tb", style));
            assert!(buf.cells()[taken as usize..].iter().all(|c| *c == Cell::EMPTY), "{style:?}");
        }
    }
}
