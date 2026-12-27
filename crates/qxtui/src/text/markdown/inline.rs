//! What stands inside a block: emphasis, code spans, links, HTML entities and tags.

use std::borrow::Cow;

use super::super::chars::is_regex_word;
use super::{Attr, Run, is_letter_or_digit};

/// Marks a hard break in a block's joined text.
pub(super) const BREAK: char = '\u{2028}';

/// How deep emphasis and links nest before what is inside is left as written, so a text made
/// to nest cannot overflow the stack.
const MAX_DEPTH: u32 = 32;

/// The runs of a piece of inline Markdown.
pub(super) fn inline(text: &str, attr: Attr) -> Vec<Run> {
    let mut runs = Vec::new();
    into(text, attr, &mut runs, 0);
    merge(runs)
}

fn into(s: &str, attr: Attr, runs: &mut Vec<Run>, depth: u32) {
    if depth >= MAX_DEPTH {
        flush(&mut s.to_owned(), attr, runs);
        return;
    }
    let bytes = s.as_bytes();
    let mut plain = String::new();
    let mut i = 0;
    while let Some(c) = s[i..].chars().next() {
        let next = bytes.get(i + 1).copied();
        match c {
            '\\' if next.is_some_and(is_punct) => {
                plain.push(char::from(bytes[i + 1]));
                i += 2;
                continue;
            }
            '`' => {
                let ticks = s.len() - i - s[i..].trim_start_matches('`').len();
                if let Some(end) = find(s, i + ticks, &s[i..i + ticks]) {
                    flush(&mut plain, attr, runs);
                    let mut code = &s[i + ticks..end];
                    if code.len() >= 2
                        && code.starts_with(' ')
                        && code.ends_with(' ')
                        && !code.trim().is_empty()
                    {
                        code = &code[1..code.len() - 1];
                    }
                    runs.push(Run::new(code, attr | Attr::CODE));
                    i = end + ticks;
                    continue;
                }
            }
            '*' | '_' | '~' => {
                let doubled = next == Some(bytes[i]);
                let marked = [
                    (doubled, 2, if c == '~' { Attr::STRIKE } else { Attr::BOLD }),
                    (c != '~', 1, Attr::ITALIC),
                ]
                .into_iter()
                .filter(|&(open, ..)| open)
                .find_map(|(_, len, add)| Some((emphasis(s, i, len)?, len, add)));
                if let Some((end, len, add)) = marked {
                    flush(&mut plain, attr, runs);
                    into(&s[i + len..end], attr | add, runs, depth + 1);
                    i = end + len;
                    continue;
                }
            }
            '!' if next == Some(b'[') => {
                if let Some(link) = link_at(s, i + 1) {
                    // a picture cannot be shown: its description, as a link to it
                    flush(&mut plain, attr, runs);
                    let alt = if link.text.is_empty() { "image" } else { link.text };
                    let url = Some(link.url.to_owned());
                    runs.push(Run { url, ..Run::new(format!("🖼 {alt}"), attr | Attr::LINK) });
                    i = link.end;
                    continue;
                }
            }
            '[' => {
                if let Some(link) = link_at(s, i) {
                    flush(&mut plain, attr, runs);
                    let before = runs.len();
                    into(link.text, attr | Attr::LINK, runs, depth + 1);
                    for run in &mut runs[before..] {
                        run.url = Some(link.url.to_owned());
                    }
                    i = link.end;
                    continue;
                }
            }
            '<' => {
                if let Some(len) = s[i + 1..].find('>') {
                    let inside = &s[i + 1..i + 1 + len];
                    if ["http://", "https://", "mailto:"].iter().any(|p| inside.starts_with(p)) {
                        flush(&mut plain, attr, runs);
                        let url = Some(inside.to_owned());
                        runs.push(Run { url, ..Run::new(inside, attr | Attr::LINK) });
                        i += len + 2;
                        continue;
                    }
                }
            }
            _ => {}
        }
        plain.push(c);
        i += c.len_utf8();
    }
    flush(&mut plain, attr, runs);
}

/// Turns the plain text gathered so far into runs, a URL written out in it being a link too.
fn flush(plain: &mut String, attr: Attr, runs: &mut Vec<Run>) {
    if plain.is_empty() {
        return;
    }
    let text = decode_html(plain);
    let mut at = 0;
    if !attr.has(Attr::LINK) && text.contains("://") {
        let mut from = 0;
        while from < text.len() {
            let Some(len) = bare_url(&text[from..]) else {
                from += text[from..].chars().next().map_or(1, char::len_utf8);
                continue;
            };
            if from > at {
                runs.push(Run::new(&text[at..from], attr));
            }
            let url = &text[from..from + len];
            runs.push(Run { url: Some(url.to_owned()), ..Run::new(url, attr | Attr::LINK) });
            from += len;
            at = from;
        }
    }
    if at < text.len() {
        runs.push(Run::new(&text[at..], attr));
    }
    plain.clear();
}

/// The length of the URL `s` starts with: it may hold dots and commas but not end in one.
fn bare_url(s: &str) -> Option<usize> {
    let scheme = ["https://", "http://", "ftp://"].iter().find(|p| s.starts_with(**p))?.len();
    let rest = &s[scheme..];
    let stop = |c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']');
    let body = &rest[..rest.find(stop).unwrap_or(rest.len())];
    let body = body.trim_end_matches(['.', ',', ';', ':', '!', '?']);
    (!body.is_empty()).then_some(scheme + body.len())
}

fn is_punct(b: u8) -> bool {
    b"\\`*_{}[]()#+-.!|<>~\"'".contains(&b)
}

fn find(s: &str, from: usize, what: &str) -> Option<usize> {
    s.get(from..)?.find(what).map(|at| from + at)
}

/// Where an emphasis whose mark is `len` bytes long, opened at `i`, closes: the opener must be
/// followed by non-space, the closer preceded by it, and an underscore must not sit inside a
/// word.
fn emphasis(s: &str, i: usize, len: usize) -> Option<usize> {
    let mark = &s[i..i + len];
    let underscore = mark.starts_with('_');
    let from = i + len;
    if s[from..].chars().next().is_none_or(char::is_whitespace)
        || underscore && s[..i].chars().next_back().is_some_and(is_letter_or_digit)
    {
        return None;
    }
    let mut at = from;
    loop {
        let end = find(s, at, mark)?;
        let spaced = s[..end].chars().next_back().is_some_and(char::is_whitespace);
        let in_word = underscore && s[end + len..].chars().next().is_some_and(is_letter_or_digit);
        // "**a**" must not close a single "*" at its first star
        let longer = len == 1 && s.as_bytes().get(end + 1) == Some(&mark.as_bytes()[0]);
        if end > from && !spaced && !in_word && !longer {
            return Some(end);
        }
        at = if longer { end + 2 } else { end + 1 };
    }
}

struct Link<'a> {
    text: &'a str,
    url: &'a str,
    end: usize,
}

/// `[text](url)` at `i`.
fn link_at(s: &str, i: usize) -> Option<Link<'_>> {
    let (mut depth, mut close) = (0, None);
    let mut chars = s[i..].char_indices();
    while let Some((k, c)) = chars.next() {
        match c {
            '\\' => _ = chars.next(),
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(i + k);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let inside = s[close + 1..].strip_prefix('(')?;
    let len = inside.find(')')?;
    let mut url = inside[..len].trim();
    // [a](url "title")
    if let Some(space) = url.find(' ') {
        url = &url[..space];
    }
    Some(Link { text: &s[i + 1..close], url: url.trim_matches(['<', '>']), end: close + len + 3 })
}

// ---- HTML -------------------------------------------------------------------

/// HTML entities to their characters, `<br>` to a line break, simple tags dropped.
fn decode_html(s: &str) -> Cow<'_, str> {
    let mut text = Cow::Borrowed(s);
    if text.contains('<') {
        text = Cow::Owned(replace(&text, '<', break_tag));
        text = Cow::Owned(replace(&text, '<', simple_tag));
    }
    if text.contains('&') {
        text = Cow::Owned(replace(&text, '&', entity));
    }
    text
}

/// Replaces what `read` recognises at each `first`: it is given the text after it and answers
/// how much of that it took and writes what stands for both.
fn replace(s: &str, first: char, read: fn(&str, &mut String) -> Option<usize>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find(first) {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        match read(rest, &mut out) {
            Some(taken) => rest = &rest[taken..],
            None => out.push(first),
        }
    }
    out.push_str(rest);
    out
}

/// `br\s*/?>`, any case.
fn break_tag(s: &str, out: &mut String) -> Option<usize> {
    let after = s.get(..2).filter(|name| name.eq_ignore_ascii_case("br")).map(|_| &s[2..])?;
    let after = after.trim_start();
    let after = after.strip_prefix('/').unwrap_or(after).strip_prefix('>')?;
    out.push(BREAK);
    Some(s.len() - after.len())
}

fn simple_tag(s: &str, _: &mut String) -> Option<usize> {
    const TAGS: [&str; 17] = [
        "span", "div", "p", "pre", "code", "b", "i", "strong", "em", "u", "small", "sup", "sub",
        "font", "a", "details", "summary",
    ];
    let after = s.strip_prefix('/').unwrap_or(s);
    // what a word boundary does not part: word characters and the two zero-width joiners
    let end = after
        .find(|c: char| {
            !u16::try_from(u32::from(c))
                .is_ok_and(|u| is_regex_word(u) || matches!(u, 0x200C | 0x200D))
        })
        .unwrap_or(after.len());
    if !TAGS.iter().any(|tag| after[..end].eq_ignore_ascii_case(tag)) {
        return None;
    }
    let close = after[end..].find('>')?;
    Some(s.len() - after.len() + end + close + 1)
}

/// `#x1F600;`, `#233;` or `amp;`. One that names nothing stays as written.
fn entity(s: &str, out: &mut String) -> Option<usize> {
    let name = &s[..s.bytes().take(10).position(|b| b == b';')?];
    let number = |digits: &str, radix: u32, most: usize| {
        let fits = (1..=most).contains(&digits.len()) && digits.chars().all(|c| c.is_digit(radix));
        fits.then(|| u32::from_str_radix(digits, radix).ok()).flatten()
    };
    let c = if let Some(hex) = name.strip_prefix("#x") {
        number(hex, 16, 6)
    } else if let Some(decimal) = name.strip_prefix('#') {
        number(decimal, 10, 7)
    } else {
        named(name).map(u32::from)
    };
    out.push(c.filter(|&c| c != 0).and_then(char::from_u32)?);
    Some(name.len() + 1)
}

fn named(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "larr" => '←',
        "rarr" => '→',
        "uarr" => '↑',
        "darr" => '↓',
        "times" => '×',
        "middot" => '·',
        "bull" => '•',
        "laquo" => '«',
        "raquo" => '»',
        "deg" => '°',
        "plusmn" => '±',
        "ne" => '≠',
        "le" => '≤',
        "ge" => '≥',
        _ => return None,
    })
}

/// Joins neighbouring runs that look the same, and splits hard breaks into runs of their own.
fn merge(runs: Vec<Run>) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::with_capacity(runs.len());
    let add = |merged: &mut Vec<Run>, run: &Run, text: &str| {
        if text.is_empty() {
            return;
        }
        match merged.last_mut() {
            Some(last)
                if last.attr == run.attr
                    && last.token == run.token
                    && last.url == run.url
                    && !last.attr.has(Attr::BREAK) =>
            {
                last.text.push_str(text);
            }
            _ => merged.push(Run { text: text.to_owned(), url: run.url.clone(), ..*run }),
        }
    };
    for run in &runs {
        for (i, part) in run.text.split(BREAK).enumerate() {
            if i > 0 {
                merged.push(Run::new("", Attr::BREAK));
            }
            add(&mut merged, run, part);
        }
    }
    merged
}
