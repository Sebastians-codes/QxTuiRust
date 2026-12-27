//! The line patterns the readers use, written out by hand. They take what a .NET regular
//! expression takes: `\w`, `\s`, `\d` and `\b` over all of Unicode, with lookarounds and
//! backtracking where a pattern needs them. Offsets are bytes.

use std::ops::Range;

use super::highlight::{is_digit, unit};
use crate::text::chars::is_regex_word;

fn is_word(c: char) -> bool {
    is_regex_word(unit(c))
}

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

fn char_at(s: &str, i: usize) -> Option<char> {
    s[i..].chars().next()
}

fn char_before(s: &str, i: usize) -> Option<char> {
    s[..i].chars().next_back()
}

/// Where the run of characters that pass `keep`, starting at `i`, ends.
fn run(s: &str, i: usize, keep: impl Fn(char) -> bool) -> usize {
    s[i..].find(|c| !keep(c)).map_or(s.len(), |n| i + n)
}

fn skip_space(s: &str, i: usize) -> usize {
    run(s, i, is_space)
}

/// `\b` at `i`: the zero-width joiners count as word characters there, and only there.
fn boundary(s: &str, i: usize) -> bool {
    let word = |c: char| is_word(c) || matches!(c, '\u{200C}' | '\u{200D}');
    char_before(s, i).is_some_and(word) != char_at(s, i).is_some_and(word)
}

/// `\b(?:TODO|FIXME|HACK|XXX|BUG|NOTE|WARNING)\b`, every match.
pub(super) fn comment_markers(s: &str, mut found: impl FnMut(Range<usize>)) {
    const WORDS: [&str; 7] = ["TODO", "FIXME", "HACK", "XXX", "BUG", "NOTE", "WARNING"];
    let mut i = 0;
    // every word is three capitals or more, so one that starts at `i` or in the two places after
    // has a capital at `i + 2`: most text is passed three bytes at a time
    while let Some(third) = s.as_bytes().get(i + 2) {
        if !third.is_ascii_uppercase() {
            i += 3;
            continue;
        }
        let rest = &s.as_bytes()[i..];
        if matches!(rest[0], b'T' | b'F' | b'H' | b'X' | b'B' | b'N' | b'W')
            && let Some(w) = WORDS.iter().find(|w| rest.starts_with(w.as_bytes()))
            && boundary(s, i)
            && boundary(s, i + w.len())
        {
            found(i..i + w.len());
            i += w.len();
        } else {
            i += 1;
        }
    }
}

/// `\b(?:https?|ftp|file)://[^\s"'<>`\\]*[^\s"'<>`\\.,;:!?)\]}]`, every match.
pub(super) fn urls(s: &str, mut found: impl FnMut(Range<usize>)) {
    const STARTS: [&str; 4] = ["https://", "http://", "ftp://", "file://"];
    let mut i = 0;
    while i < s.len() {
        let rest = &s.as_bytes()[i..];
        if matches!(rest[0], b'h' | b'f')
            && let Some(start) = STARTS.iter().find(|p| rest.starts_with(p.as_bytes()))
            && boundary(s, i)
        {
            let from = i + start.len();
            let end = run(s, from, |c| !is_space(c) && !"\"'<>`\\".contains(c));
            let kept = s[from..end].trim_end_matches(|c| ".,;:!?)]}".contains(c)).len();
            if kept > 0 {
                found(i..from + kept);
                i = from + kept;
                continue;
            }
        }
        i += 1;
    }
}

/// `\s*:(\s|$)` at `i`.
fn ends_key(s: &str, i: usize) -> bool {
    let i = skip_space(s, i);
    s.as_bytes().get(i) == Some(&b':') && char_at(s, i + 1).is_none_or(is_space)
}

/// The key of `^(\s*(?:-\s+)?)([^\s#:'"\[\]{}&*!|>][^#:]*?|"[^"]*"|'[^']*')\s*:(\s|$)`.
pub(super) fn yaml_key(s: &str) -> Option<Range<usize>> {
    let key_at = |q: usize| -> Option<Range<usize>> {
        let first = char_at(s, q)?;
        if first == '"' || first == '\'' {
            let close = q + 1 + s[q + 1..].find(first)?;
            return ends_key(s, close + 1).then(|| q..close + 1);
        }
        if is_space(first) || "#:[]{}&*!|>".contains(first) {
            return None;
        }
        // the shortest key is what stands before the first `#` or `:`, less the blanks at its end
        let least = q + first.len_utf8();
        let stop = least + s[least..].find(['#', ':'])?;
        let end = least + s[least..stop].trim_end().len();
        ends_key(s, end).then_some(q..end)
    };
    let start = skip_space(s, 0);
    let after_dash = (s.as_bytes().get(start) == Some(&b'-'))
        .then(|| skip_space(s, start + 1))
        .filter(|&q| q > start + 1);
    after_dash.and_then(key_at).or_else(|| key_at(start))
}

/// `(?<=\s|^)[&*][\w-]+`, every match.
pub(super) fn yaml_anchors(s: &str, mut found: impl FnMut(Range<usize>)) {
    for (i, _) in s.match_indices(['&', '*']) {
        if char_before(s, i).is_none_or(is_space) {
            let end = run(s, i + 1, |c| is_word(c) || c == '-');
            if end > i + 1 {
                found(i..end);
            }
        }
    }
}

/// The section of `^\s*(\[\[?[^\]]+\]\]?)\s*(?:[#;].*)?$`.
pub(super) fn toml_section(s: &str) -> Option<Range<usize>> {
    let start = skip_space(s, 0);
    if s.as_bytes().get(start) != Some(&b'[') {
        return None;
    }
    let close = start + 1 + s[start + 1..].find(']')?;
    if close == start + 1 {
        return None;
    }
    let end = if s.as_bytes().get(close + 1) == Some(&b']') { close + 2 } else { close + 1 };
    let rest = skip_space(s, end);
    matches!(s.as_bytes().get(rest), None | Some(b'#' | b';')).then_some(start..end)
}

/// The key of `^\s*([\w."'-]+(?:\s*\.\s*[\w"'-]+)*)\s*=`.
pub(super) fn toml_key(s: &str) -> Option<Range<usize>> {
    let part = |c: char| is_word(c) || "\"'-".contains(c);
    let start = skip_space(s, 0);
    let mut end = run(s, start, |c| part(c) || c == '.');
    if end == start {
        return None;
    }
    // a dot that ends the first run may be the one before a part that stands apart
    if end > start + 1 && s[..end].ends_with('.') {
        let from = skip_space(s, end);
        let to = run(s, from, part);
        if to > from {
            end = to;
        }
    }
    loop {
        let dot = skip_space(s, end);
        if s.as_bytes().get(dot) != Some(&b'.') {
            break;
        }
        let from = skip_space(s, dot + 1);
        let to = run(s, from, part);
        if to == from {
            break;
        }
        end = to;
    }
    (s.as_bytes().get(skip_space(s, end)) == Some(&b'=')).then_some(start..end)
}

/// `[.#]?-?[A-Za-z_][\w-]*`, every match.
pub(super) fn css_selectors(s: &str, mut found: impl FnMut(Range<usize>)) {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let mut j = i + usize::from(matches!(b[i], b'.' | b'#'));
        j += usize::from(b.get(j) == Some(&b'-'));
        if b.get(j).is_some_and(|&c| c.is_ascii_alphabetic() || c == b'_') {
            let end = run(s, j + 1, |c| is_word(c) || c == '-');
            found(i..end);
            i = end;
        } else {
            i += 1;
        }
    }
}

/// The names of `(?<=^|[;{])\s*(--?[\w-]+|[A-Za-z][\w-]*)\s*:`, every match from `from` on.
pub(super) fn css_properties(s: &str, from: usize, mut found: impl FnMut(Range<usize>)) {
    let b = s.as_bytes();
    let name = |c: char| is_word(c) || c == '-';
    let mut i = from;
    while i < b.len() {
        if i == 0 || matches!(b[i - 1], b';' | b'{') {
            let start = skip_space(s, i);
            let end = match b.get(start) {
                Some(b'-') => Some(run(s, start + 1, name)).filter(|&e| e > start + 1),
                Some(c) if c.is_ascii_alphabetic() => Some(run(s, start + 1, name)),
                _ => None,
            };
            if let Some(end) = end {
                let colon = skip_space(s, end);
                if b.get(colon) == Some(&b':') {
                    found(start..end);
                    i = colon + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
}

/// `#[0-9a-fA-F]{3,8}\b`, every match from `from` on.
pub(super) fn css_hex(s: &str, from: usize, mut found: impl FnMut(Range<usize>)) {
    for (at, _) in s[from..].match_indices('#') {
        let i = from + at;
        let digits = s.as_bytes()[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        if (3..=8).contains(&digits) && boundary(s, i + 1 + digits) {
            found(i..i + 1 + digits);
        }
    }
}

/// `^\s*[\w:.@-]+\s*=`
pub(super) fn is_attribute_line(s: &str) -> bool {
    let start = skip_space(s, 0);
    let end = run(s, start, |c| is_word(c) || ":.@-".contains(c));
    end > start && s.as_bytes().get(skip_space(s, end)) == Some(&b'=')
}

/// `^\s*#{1,6}\s`
pub(super) fn is_md_heading(s: &str) -> bool {
    let start = skip_space(s, 0);
    let end = run(s, start, |c| c == '#');
    (1..=6).contains(&(end - start)) && char_at(s, end).is_some_and(is_space)
}

/// The marker of `^(\s*)([-*+]|\d+[.)])\s`.
pub(super) fn md_list_marker(s: &str) -> Option<Range<usize>> {
    let start = skip_space(s, 0);
    let end = if matches!(s.as_bytes().get(start), Some(b'-' | b'*' | b'+')) {
        start + 1
    } else {
        let digits = run(s, start, is_digit);
        if digits == start || !matches!(s.as_bytes().get(digits), Some(b'.' | b')')) {
            return None;
        }
        digits + 1
    };
    char_at(s, end).is_some_and(is_space).then_some(start..end)
}

/// `^\s*([-*_])(\s*\1){2,}\s*$`
pub(super) fn is_md_rule(s: &str) -> bool {
    let s = s.trim();
    let Some(mark @ ('-' | '*' | '_')) = s.chars().next() else { return false };
    s.chars().all(|c| c == mark || is_space(c)) && s.matches(mark).count() >= 3
}

/// Where a byte next stands, asked for places that only move on: a line of openers with no
/// closer is read once, not once per opener.
struct Next {
    byte: u8,
    found: usize,
}

impl Next {
    fn new(byte: u8) -> Self {
        Self { byte, found: 0 }
    }

    fn from(&mut self, s: &str, i: usize) -> Option<usize> {
        if self.found < i || (self.found < s.len() && s.as_bytes()[self.found] != self.byte) {
            self.found = s.as_bytes()[i.min(s.len())..]
                .iter()
                .position(|&c| c == self.byte)
                .map_or(s.len(), |n| i + n);
        }
        (self.found < s.len()).then_some(self.found)
    }
}

/// Code spans, strong and emphasised text, links and pictures, addresses in angle brackets:
/// `` `[^`]+` ``, `\*\*[^*]+\*\*`, `__[^_]+__`, `(?<![\w*])\*[^*\s][^*]*\*(?![\w*])`,
/// `(?<![\w_])_[^_\s][^_]*_(?![\w_])`, `!?\[[^\]]*\]\([^)]*\)` and `<https?://[^>]+>`, every match.
pub(super) fn md_inline(s: &str, mut found: impl FnMut(Range<usize>)) {
    let b = s.as_bytes();
    let [mut tick, mut star, mut low, mut bracket, mut paren, mut angle] =
        (*b"`*_])>").map(Next::new);
    let mut i = 0;
    while i < b.len() {
        let end = match b[i] {
            b'`' => tick.from(s, i + 1).filter(|&j| j > i + 1).map(|j| j + 1),
            mark @ (b'*' | b'_') => {
                let next = if mark == b'*' { &mut star } else { &mut low };
                let same = |c: char| c == char::from(mark);
                let outside = |c: Option<char>| c.is_none_or(|c| !is_word(c) && !same(c));
                let doubled = (b.get(i + 1) == Some(&mark))
                    .then(|| next.from(s, i + 2))
                    .flatten()
                    .filter(|&j| j > i + 2 && b.get(j + 1) == Some(&mark))
                    .map(|j| j + 2);
                doubled.or_else(|| {
                    let first = char_at(s, i + 1).filter(|&c| !same(c) && !is_space(c))?;
                    if !outside(char_before(s, i)) {
                        return None;
                    }
                    let j = next.from(s, i + 1 + first.len_utf8())?;
                    outside(char_at(s, j + 1)).then_some(j + 1)
                })
            }
            b'!' | b'[' => {
                let open = i + usize::from(b[i] == b'!');
                (b.get(open) == Some(&b'['))
                    .then(|| bracket.from(s, open + 1))
                    .flatten()
                    .filter(|&j| b.get(j + 1) == Some(&b'('))
                    .and_then(|j| paren.from(s, j + 2))
                    .map(|k| k + 1)
            }
            b'<' => ["<https://", "<http://"]
                .iter()
                .find(|p| s[i..].starts_with(**p))
                .and_then(|p| angle.from(s, i + p.len()).filter(|&j| j > i + p.len()))
                .map(|j| j + 1),
            _ => None,
        };
        match end {
            Some(end) => {
                found(i..end);
                i = end;
            }
            None => i += 1,
        }
    }
}
