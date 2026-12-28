//! One line of text in a number of columns.

use std::borrow::Cow;

use super::{grapheme, width};

/// `text` in at most `max_width` columns: a longer one ends in `…`. A character as it is seen
/// is never cut, neither a wide one nor a flag's half nor a joined emoji: a terminal draws the
/// lone half wider than it counts here, and everything after it shifts.
pub fn ellipsize(text: &str, max_width: i32) -> Cow<'_, str> {
    match ellipsized(text, max_width) {
        (head, "") => Cow::Borrowed(head),
        ("", tail) => Cow::Borrowed(tail),
        (head, tail) => {
            // sized once, without the formatting machinery
            let mut cut = String::with_capacity(head.len() + tail.len());
            cut.push_str(head);
            cut.push_str(tail);
            Cow::Owned(cut)
        }
    }
}

/// [`ellipsize`] in two pieces, to be written one after the other: for a frame that must not
/// allocate.
pub(crate) fn ellipsized(text: &str, max_width: i32) -> (&str, &'static str) {
    if max_width <= 0 {
        return ("", "");
    }
    if width::of_text(text) <= max_width {
        return (text, "");
    }
    // not even a mark of no width is kept beside it
    if max_width == 1 {
        return ("", "…");
    }
    let (mut used, mut end) = (0, 0);
    while end < text.len() {
        let next = end + grapheme::first(&text[end..]);
        // one column is the ellipsis's
        used += width::of_text(&text[end..next]);
        if used > max_width - 1 {
            break;
        }
        end = next;
    }
    (&text[..end], "…")
}

/// Exactly `width` columns: ellipsized when longer, padded with blanks when shorter, on the
/// left when `right`.
pub fn fit(text: &str, width: i32, right: bool) -> String {
    if width <= 0 {
        return String::new();
    }
    let cut = ellipsize(text, width);
    let pad = " ".repeat(usize::try_from(width - width::of_text(&cut)).unwrap_or(0));
    if right { pad + &cut } else { cut.into_owned() + &pad }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_unchanged() {
        assert_eq!(ellipsize("hello", 10), "hello");
    }

    #[test]
    fn long_text_gets_an_ellipsis() {
        let cut = ellipsize("hello world", 8);
        assert_eq!(cut, "hello w…");
        assert_eq!(width::of_text(&cut), 8);
    }

    #[test]
    fn wide_characters_are_never_split() {
        let cut = ellipsize("你好世界", 5);
        assert_eq!(cut, "你好…");
        assert_eq!(width::of_text(&cut), 5);
    }

    #[test]
    fn tiny_widths() {
        assert_eq!(ellipsize("abc", 0), "");
        assert_eq!(ellipsize("abc", 1), "…");
    }

    #[test]
    fn a_flag_is_never_cut_in_half() {
        let name = "BoNzAi_mUFFiN\u{1F1F8}\u{1F1EA}\u{1F1F2}\u{1F1E6}";
        for w in 2..=18 {
            let cut = ellipsize(name, w);
            let halves = cut.chars().filter(|c| ('\u{1F1E6}'..='\u{1F1FF}').contains(c)).count();
            assert_eq!(halves % 2, 0, "width {w}: {cut:?} has half a flag");
            assert!(width::of_text(&cut) <= w, "width {w}: {cut:?} is too wide");
        }
    }

    #[test]
    fn a_joined_emoji_stays_whole() {
        let family = "ab\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}cd";
        assert_eq!(ellipsize(family, 4), "ab…");
    }

    #[test]
    fn text_is_measured_and_fitted_in_screen_columns() {
        assert_eq!(width::of_text("hello"), 5);
        assert_eq!(width::of_text("日本"), 4);
        assert_eq!(width::of_text("👍"), 2);
        assert_eq!(fit("ab", 5, false), "ab   ");
        assert_eq!(fit("ab", 5, true), "   ab");
        assert_eq!(fit("abcdefgh", 5, false), "abcd…");
        assert_eq!(width::of_text(&fit("日本日本", 5, false)), 5);
    }
}
