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
    /// After a joiner: the next character with a width is not drawn.
    joined: bool,
}

impl Painted {
    fn after(mut self, text: &str) -> Self {
        for c in text.chars() {
            if c == '\t' {
                self.columns = (self.columns / 8).saturating_add(1).saturating_mul(8);
            } else if c < ' ' || c == '\u{7F}' {
                self.columns = self.columns.saturating_add(1);
            } else if c == '\u{200D}' {
                self.joined = true;
            } else if width::of(c) > 0 && !std::mem::take(&mut self.joined) {
                self.columns = self.columns.saturating_add(width::of(c));
            }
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

/// `text` without the blanks at its end.
fn trimmed(text: &str) -> &str {
    let (mut at, mut end) = (0, 0);
    for cluster in clusters(text) {
        at += cluster.len();
        if !blank(cluster) {
            end = at;
        }
    }
    &text[..end]
}

fn wrap_clusters<'a>(line: &'a str, max_width: i32, lines: &mut Vec<&'a str>) {
    let (mut start, mut at, mut used) = (0, 0, Painted::default());
    // where the line may break
    let mut candidate = None;
    let mut after_blank = false;
    while at < line.len() {
        let cluster = &line[at..at + grapheme::first(&line[at..])];
        let next = at + cluster.len();
        let now = used.after(cluster);
        // a mark that takes no column still keeps the blanks before it from being cut off
        let shows_more = now.columns > used.columns || after_blank;
        after_blank = blank(cluster);
        if after_blank {
            candidate = Some(next);
        } else if shows_more && used.columns > 0 && now.columns > max_width {
            let end = candidate.take().filter(|&end| end > start).unwrap_or(at);
            lines.push(trimmed(&line[start..end]));
            let skipped: usize =
                clusters(&line[end..]).take_while(|c| blank(c)).map(str::len).sum();
            start = end + skipped;
            at = at.max(start);
            used = Painted::default().after(&line[start..at]);
            continue;
        } else if cluster.chars().any(|c| width::of(c) >= 2) {
            candidate = Some(next);
        }
        used = now;
        at = next;
    }
    lines.push(trimmed(&line[start..]));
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
