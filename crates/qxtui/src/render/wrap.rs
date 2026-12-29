//! Greedy word wrap by columns: after blanks and after wide characters, inside a word only
//! when the word alone is too long. A character as it is seen (an accented letter, a flag, a
//! joined emoji) is never split, and counts the columns the buffer paints it in.

use super::{grapheme, width};

/// `text` broken into lines of at most `max_width` columns, trailing blanks cut off; newlines
/// end a line. One character wider than a whole line stands on a line by itself. A tab counts
/// as far as it reaches in a line painted from a tab stop.
pub fn wrap(text: &str, max_width: i32) -> Vec<&str> {
    let mut lines = Vec::new();
    if max_width > 0 {
        for line in text.split('\n') {
            if line.bytes().all(|b| (b' '..0x7F).contains(&b)) {
                wrap_plain(line, max_width as usize, &mut lines);
            } else {
                wrap_clusters(line, max_width, &mut lines);
            }
        }
    }
    lines
}

/// Printable ASCII: a byte is a character and a column.
fn wrap_plain<'a>(line: &'a str, max_width: usize, lines: &mut Vec<&'a str>) {
    let bytes = line.as_bytes();
    let mut start = 0_usize;
    // the first letter that no longer fits
    while let Some(over) =
        (start.saturating_add(max_width)..bytes.len()).find(|&i| bytes[i] != b' ')
    {
        let end = line[start..over].rfind(' ').map_or(over, |blank| start + blank + 1);
        lines.push(line[start..end].trim_end_matches(' '));
        start = line.len() - line[end..].trim_start_matches(' ').len();
    }
    lines.push(line[start..].trim_end_matches(' '));
}

/// How far a line is painted, going by what the buffer does with each character.
#[derive(Clone, Copy, Default)]
struct Painted {
    columns: i32,
}

impl Painted {
    /// Paints `c`, which takes `width` columns unless it is a control.
    #[inline]
    fn push(&mut self, c: char, width: i32) {
        if c == '\t' {
            self.columns = (self.columns / 8).saturating_add(1).saturating_mul(8);
        } else if c < ' ' || c == '\u{7F}' {
            self.columns = self.columns.saturating_add(1);
        } else {
            self.columns = self.columns.saturating_add(width);
        }
    }

    fn after(mut self, mut text: &str) -> Self {
        while let Some(c) = text.chars().next() {
            let (end, width) = width::unit(text);
            self.push(c, width);
            text = &text[end..];
        }
        self
    }
}

fn blank(cluster: &str) -> bool {
    cluster.chars().all(char::is_whitespace)
}

fn clusters(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        let (first, rest) = text.split_at(grapheme::first(text));
        text = rest;
        (!first.is_empty()).then_some(first)
    })
}

/// What wrapping needs to know of a cluster.
struct Step {
    /// How far the line is painted with it.
    painted: Painted,
    blank: bool,
    wide: bool,
}

impl Step {
    #[inline]
    fn of(cluster: &str, before: Painted) -> Self {
        let mut step = Self { painted: before, blank: true, wide: false };
        let mut rest = cluster;
        while let Some(c) = rest.chars().next() {
            let (end, width) = width::unit(rest);
            step.painted.push(c, width);
            step.wide |= width >= 2;
            step.blank &= rest[..end].chars().all(char::is_whitespace);
            rest = &rest[end..];
        }
        step
    }
}

fn wrap_clusters<'a>(line: &'a str, max_width: i32, lines: &mut Vec<&'a str>) {
    let (mut start, mut at, mut used) = (0, 0, Painted::default());
    // the end of the last cluster that is no blank: where the line would be cut off
    let mut shown = 0;
    // where the line may break, and `shown` as it was there
    let mut candidate = None;
    let mut after_blank = false;
    while at < line.len() {
        // a printable ASCII byte, a Latin-1 letter (lead byte 0xC3) or an ideograph (the lead
        // bytes of U+5000 to U+9FFF, two columns wide whichever it is) before another of
        // these, or at the end, is a cluster of its own, known without decoding: most of a line
        let (next, step) = match line.as_bytes()[at..] {
            [byte @ b' '..=b'~'] | [byte @ b' '..=b'~', b' '..=b'~' | 0xC3 | 0xE5..=0xE9, ..] => {
                let mut painted = used;
                painted.push(char::from(byte), 1);
                (at + 1, Step { painted, blank: byte == b' ', wide: false })
            }
            [0xE5..=0xE9, _, _] | [0xE5..=0xE9, _, _, b' '..=b'~' | 0xC3 | 0xE5..=0xE9, ..] => {
                let mut painted = used;
                painted.push('\u{5000}', 2);
                (at + 3, Step { painted, blank: false, wide: true })
            }
            [0xC3, _] | [0xC3, _, b' '..=b'~' | 0xC3 | 0xE5..=0xE9, ..] => {
                let mut painted = used;
                painted.push('\u{C0}', 1);
                (at + 2, Step { painted, blank: false, wide: false })
            }
            _ => {
                let next = at + grapheme::first(&line[at..]);
                (next, Step::of(&line[at..next], used))
            }
        };
        let Step { painted: now, blank: is_blank, wide } = step;
        // a mark that takes no column still keeps the blanks before it from being cut off
        let shows_more = now.columns > used.columns || after_blank;
        after_blank = is_blank;
        if is_blank {
            candidate = Some((next, shown));
        } else if shows_more && used.columns > 0 && now.columns > max_width {
            let (end, cut) =
                candidate.take().filter(|&(end, _)| end > start).unwrap_or((at, shown));
            lines.push(&line[start..cut.max(start)]);
            let skipped: usize =
                clusters(&line[end..]).take_while(|c| blank(c)).map(str::len).sum();
            start = end + skipped;
            at = at.max(start);
            // what is carried over has no blank in it
            shown = at;
            used = Painted::default().after(&line[start..at]);
            continue;
        } else if wide {
            candidate = Some((next, next));
        }
        if !is_blank {
            shown = next;
        }
        used = now;
        at = next;
    }
    lines.push(&line[start..shown.max(start)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_wrap_at_the_width() {
        assert_eq!(wrap("aaa bbb ccc", 7), ["aaa bbb", "ccc"]);
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
    }

    #[test]
    fn wide_characters_are_never_split() {
        assert_eq!(wrap("你好世界", 5), ["你好", "世界"]);
        assert_eq!(wrap("a你好", 3), ["a你", "好"]);
        assert_eq!(wrap("日本日本", 5), ["日本", "日本"]);
    }

    #[test]
    fn a_word_too_long_is_split() {
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
    }

    #[test]
    fn what_is_taken_for_an_ideograph_without_decoding_is_one() {
        for c in (0..=0x10FFFF).filter_map(char::from_u32) {
            if !matches!(c.encode_utf8(&mut [0; 4]).as_bytes()[0], 0xE5..=0xE9) {
                continue;
            }
            assert_eq!((width::of(c), c.is_whitespace()), (2, false), "{c:?}");
            for after in ["", " ", "~", "\u{5000}"] {
                assert_eq!(grapheme::first(&format!("{c}{after}")), 3, "{c:?} {after:?}");
            }
            for before in [' ', '~'] {
                assert_eq!(grapheme::first(&format!("{before}{c}")), 1, "{before:?} {c:?}");
            }
        }
    }

    #[test]
    fn what_is_taken_for_a_latin_letter_without_decoding_is_one() {
        for c in '\u{C0}'..='\u{FF}' {
            assert_eq!(c.encode_utf8(&mut [0; 4]).as_bytes()[0], 0xC3, "{c:?}");
            assert_eq!((width::of(c), c.is_whitespace()), (1, false), "{c:?}");
            for after in ["", " ", "~", "\u{C0}", "\u{5000}"] {
                assert_eq!(grapheme::first(&format!("{c}{after}")), 2, "{c:?} {after:?}");
            }
            for before in [' ', '~'] {
                assert_eq!(grapheme::first(&format!("{before}{c}")), 1, "{before:?} {c:?}");
            }
        }
    }

    #[test]
    fn newlines_end_lines() {
        assert_eq!(wrap("ab\ncd", 10), ["ab", "cd"]);
    }

    #[test]
    fn a_wide_space_counts_both_its_columns() {
        assert_eq!(wrap("ab\u{3000}cd", 5), ["ab", "cd"]);
    }

    #[test]
    fn a_character_as_seen_is_never_split() {
        let flags = "\u{1F1F8}\u{1F1EA}\u{1F1F2}\u{1F1E6}";
        assert_eq!(wrap(flags, 3), ["\u{1F1F8}\u{1F1EA}", "\u{1F1F2}\u{1F1E6}"]);
        let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
        assert_eq!(wrap(&format!("ab{family}cd"), 4), [format!("ab{family}"), "cd".to_owned()]);
        assert_eq!(wrap("a你\u{301}b c", 2), ["a", "你\u{301}", "b", "c"]);
        // wider than the whole line: a line to itself
        assert_eq!(wrap("a\u{1F1F8}\u{1F1EA}b", 1), ["a", "\u{1F1F8}\u{1F1EA}", "b"]);
    }

    #[test]
    fn a_tab_counts_as_far_as_it_reaches() {
        assert_eq!(wrap("a\tbc", 9), ["a", "bc"]);
        assert_eq!(wrap("a\tbc", 10), ["a\tbc"]);
    }

    #[test]
    fn a_mark_alone_does_not_keep_blanks_past_the_width() {
        assert_eq!(wrap("ab\t\u{200B}", 4), ["ab", "\u{200B}"]);
    }

    #[test]
    fn plain_text_wraps_the_same_by_either_path() {
        let texts = ["   abc def", "a  bb   ccc    ", "abcdefgh ij", "    ", "", "x yyyyyyy z"];
        for text in texts {
            for width in 1..12 {
                let mut general = Vec::new();
                wrap_clusters(text, width, &mut general);
                assert_eq!(wrap(text, width), general, "{text:?} at {width}");
            }
        }
    }
}
