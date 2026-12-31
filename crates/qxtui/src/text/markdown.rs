//! Markdown for the terminal: headings, paragraphs that wrap at words, bold, italic,
//! strikethrough, code spans, links, block quotes, nested and numbered lists with task boxes,
//! rules, pipe tables, and fenced code highlighted in its own language. HTML entities are
//! decoded and simple tags dropped.
//!
//! [`parse`] reads a text once, [`Document::layout`] wraps it to a width, and the layout is
//! painted in a theme's colours.

mod inline;
mod layout;
#[cfg(test)]
mod tests;

use std::ops::{BitOr, BitOrAssign};
use std::sync::OnceLock;

pub use layout::{Follows, Layout, Line, Piece};

use super::chars::{Class, class};
use super::syntax::{
    Language, START, Token, TokenKind, for_path_or_name, for_written, guess, tokenize,
};
use inline::inline;

/// What a stretch of text is, which decides how it looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Attr(u16);

impl Attr {
    pub const NONE: Attr = Attr(0);
    pub const BOLD: Attr = Attr(1);
    pub const ITALIC: Attr = Attr(1 << 1);
    pub const STRIKE: Attr = Attr(1 << 2);
    pub const CODE: Attr = Attr(1 << 3);
    pub const LINK: Attr = Attr(1 << 4);
    pub const HEADING: Attr = Attr(1 << 5);
    /// Bullets and quote bars.
    pub const MUTED: Attr = Attr(1 << 6);
    pub const QUOTE: Attr = Attr(1 << 7);
    /// Rules and table lines.
    pub const RULE: Attr = Attr(1 << 8);
    pub const CODE_BLOCK: Attr = Attr(1 << 9);
    /// A hard line break inside a paragraph.
    const BREAK: Attr = Attr(1 << 10);

    pub const fn bits(self) -> u16 {
        self.0
    }

    pub const fn has(self, other: Attr) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for Attr {
    type Output = Attr;
    fn bitor(self, other: Attr) -> Attr {
        Attr(self.0 | other.0)
    }
}

impl BitOrAssign for Attr {
    fn bitor_assign(&mut self, other: Attr) {
        self.0 |= other.0;
    }
}

#[derive(Clone, Debug)]
struct Run {
    text: String,
    attr: Attr,
    token: TokenKind,
    url: Option<String>,
}

impl Run {
    fn new(text: impl Into<String>, attr: Attr) -> Self {
        Self { text: text.into(), attr, token: TokenKind::Text, url: None }
    }
}

#[derive(Clone, Copy, Debug)]
enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug)]
enum Block {
    Paragraph(Vec<Run>),
    Heading {
        level: i32,
        runs: Vec<Run>,
    },
    Item {
        depth: usize,
        marker: String,
        runs: Vec<Run>,
    },
    Quote(Vec<Run>),
    Code(Vec<Vec<Run>>),
    Rule,
    /// Rows of cells of runs; the first is the header.
    Table {
        rows: Vec<Vec<Vec<Run>>>,
        align: Vec<Align>,
    },
}

/// A read Markdown text, ready to be laid out at a width.
#[derive(Debug)]
pub struct Document {
    blocks: Vec<Block>,
    /// The code blocks left plain for want of a language: where, and the word after the fence.
    unread: Vec<(usize, String)>,
    natural: OnceLock<i32>,
}

impl Document {
    /// Whether there is nothing to show.
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// Colours the code blocks [`parse`] left plain: a language written another way is looked up
    /// ([`for_written`]), and where none is written it is guessed from the code ([`guess`]).
    /// For an app to ask: reading alone takes a block at its word.
    pub fn guess_code(&mut self) {
        let mut tokens = Vec::new();
        for (at, written) in self.unread.drain(..) {
            let Some(Block::Code(lines)) = self.blocks.get_mut(at) else { continue };
            // without a language a line is one run, or none when empty
            let text = |line: &[Run]| line.first().map_or(String::new(), |run| run.text.clone());
            let language = if written.is_empty() {
                guess(&lines.iter().map(|line| text(line)).collect::<Vec<_>>().join("\n"))
            } else {
                for_written(&written)
            };
            let Some(language) = language else { continue };
            let mut state = START;
            for line in lines {
                *line = code_runs(&text(line), Some(&language), &mut state, &mut tokens);
            }
        }
    }

    /// The columns its longest line takes when nothing is wrapped: what a popup sizes itself
    /// to before it caps the width.
    pub fn natural_width(&self) -> i32 {
        *self.natural.get_or_init(|| {
            self.layout(100_000).lines().iter().map(|line| line.width).max().unwrap_or(0)
        })
    }
}

/// Reads a Markdown text.
pub fn parse(text: &str) -> Document {
    let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut blocks = Vec::new();
    let mut unread = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if blank(line) {
            i += 1;
        } else if let Some(fence) = fence_open(line) {
            i = code(&lines, i, fence, &mut blocks, &mut unread);
        } else if let Some((level, content)) = heading(line) {
            blocks.push(Block::Heading { level, runs: inline(content, Attr::HEADING) });
            i += 1;
        } else if is_rule(line) {
            blocks.push(Block::Rule);
            i += 1;
        } else if quote_line(line).is_some() {
            i = quote(&lines, i, &mut blocks);
        } else if let Some(first) = list_item(line) {
            i = item(&lines, i, first, &mut blocks);
        } else if line.contains('|')
            && lines.get(i + 1).is_some_and(|next| is_table_separator(next) && next.contains('-'))
        {
            i = table(&lines, i, &mut blocks);
        } else {
            i = paragraph(&lines, i, &mut blocks);
        }
    }
    Document { blocks, unread, natural: OnceLock::new() }
}

// ---- the kinds of lines ---------------------------------------------------

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// The line without the up to three spaces a block may be indented by.
fn unindented(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    (line.len() - rest.len() <= 3).then_some(rest)
}

/// A fence and the word after it.
fn fence_open(line: &str) -> Option<(&str, &str)> {
    let rest = unindented(line)?;
    let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let after = rest.trim_start_matches(mark);
    let fence = &rest[..rest.len() - after.len()];
    if fence.len() < 3 {
        return None;
    }
    let info = after.trim_start();
    let end = info.find(|c: char| c == '`' || c.is_whitespace()).unwrap_or(info.len());
    Some((fence, &info[..end]))
}

/// `## Title ##`: the level and the title. Closing hashes count only after a space, so a
/// title ending in one (`C#`) keeps it.
fn heading(line: &str) -> Option<(i32, &str)> {
    let rest = unindented(line)?;
    let after = rest.trim_start_matches('#');
    let hashes = rest.len() - after.len();
    let spaced = after.starts_with(char::is_whitespace);
    match hashes {
        0 => None,
        1..=6 if after.is_empty() => Some((hashes as i32, "")),
        1..=6 if spaced => {
            let title = after.trim();
            let bare = title.trim_end_matches('#');
            let closed = bare.is_empty() || bare.ends_with(char::is_whitespace);
            Some((hashes as i32, if closed { bare.trim_end() } else { title }))
        }
        1..=6 => None,
        _ => blank(after).then_some((6, "")),
    }
}

fn is_rule(line: &str) -> bool {
    let Some(rest) = unindented(line) else { return false };
    let Some(mark) = rest.chars().next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    rest.chars().all(|c| c == mark || c.is_whitespace())
        && rest.chars().filter(|&c| c == mark).count() >= 3
}

/// The line under a setext heading: its level.
fn setext(line: &str) -> Option<i32> {
    let rest = unindented(line)?.trim_end();
    let mark = rest.chars().next().filter(|c| matches!(c, '=' | '-'))?;
    rest.chars().all(|c| c == mark).then_some(if mark == '=' { 1 } else { 2 })
}

struct ListItem<'a> {
    /// Characters of white space before the mark.
    indent: usize,
    mark: &'a str,
    body: &'a str,
}

fn list_item(line: &str) -> Option<ListItem<'_>> {
    let rest = line.trim_start();
    let indent = line[..line.len() - rest.len()].chars().count();
    let first = rest.chars().next()?;
    let len = if matches!(first, '-' | '*' | '+' | '•') {
        first.len_utf8()
    } else {
        let (mut digits, mut len) = (0, 0);
        for c in rest.chars().take_while(|&c| is_digit(c)) {
            digits += 1;
            len += c.len_utf8();
        }
        if !(1..=9).contains(&digits) || !rest[len..].starts_with(['.', ')']) {
            return None;
        }
        len + 1
    };
    let (mark, after) = rest.split_at(len);
    let body = after.trim_start();
    (body.len() < after.len()).then_some(ListItem { indent, mark, body })
}

fn is_table_separator(line: &str) -> bool {
    let s = line.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = s.strip_suffix('|').unwrap_or(s);
    s.split('|').all(|cell| {
        let cell = cell.trim();
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.bytes().all(|b| b == b'-')
    })
}

fn quote_line(line: &str) -> Option<&str> {
    let rest = unindented(line)?.strip_prefix('>')?;
    Some(rest.strip_prefix(char::is_whitespace).unwrap_or(rest))
}

fn is_digit(c: char) -> bool {
    u16::try_from(u32::from(c)).is_ok_and(|unit| class(unit) == Class::Digit)
}

/// A letter or digit below U+10000.
fn is_letter_or_digit(c: char) -> bool {
    u16::try_from(u32::from(c)).is_ok_and(|unit| {
        matches!(class(unit), Class::Upper | Class::Lower | Class::Letter | Class::Digit)
    })
}

// ---- the blocks -----------------------------------------------------------

fn starts_block(line: &str) -> bool {
    blank(line)
        || fence_open(line).is_some()
        || heading(line).is_some()
        || quote_line(line).is_some()
        || list_item(line).is_some()
        || is_rule(line)
}

/// Joins a line onto a paragraph: a space between, or a hard break when the line ended in two
/// spaces or a backslash.
fn append_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        let backslash = text.ends_with('\\');
        let hard = backslash || text.ends_with("  ");
        if backslash {
            text.pop();
        }
        text.truncate(text.trim_end_matches(' ').len());
        text.push(if hard { inline::BREAK } else { ' ' });
    }
    text.push_str(line.trim_start());
}

fn paragraph(lines: &[&str], mut i: usize, blocks: &mut Vec<Block>) -> usize {
    let mut text = String::new();
    while let Some(&line) = lines.get(i) {
        if text.is_empty() {
            if blank(line) {
                break;
            }
        } else if let Some(level) = setext(line) {
            // "Title\n=====": a heading after all
            blocks.push(Block::Heading { level, runs: inline(text.trim(), Attr::HEADING) });
            return i + 1;
        } else if starts_block(line) {
            break;
        }
        append_line(&mut text, line);
        i += 1;
    }
    if !text.is_empty() {
        blocks.push(Block::Paragraph(inline(text.trim_end(), Attr::NONE)));
    }
    i
}

fn code(
    lines: &[&str],
    mut i: usize,
    open: (&str, &str),
    blocks: &mut Vec<Block>,
    unread: &mut Vec<(usize, String)>,
) -> usize {
    let (fence, info) = open;
    let info = info.trim_matches(['{', '}', '.']);
    let language = if info.is_empty() { None } else { for_path_or_name(info) };
    let indent = lines[i].chars().take_while(|c| c.is_whitespace()).count();
    let mark = fence.chars().next().unwrap_or('`');
    let mut code = Vec::new();
    let mut state = START;
    let mut tokens = Vec::new();
    if language.is_none() {
        unread.push((blocks.len(), info.to_owned()));
    }
    i += 1;
    while let Some(&line) = lines.get(i) {
        i += 1;
        let trimmed = line.trim_start();
        if trimmed.starts_with(fence) && trimmed.trim_end().trim_matches(mark).is_empty() {
            break;
        }
        // the fence's own indent is not part of the code
        let cut = line.bytes().take(indent).take_while(|&b| b == b' ').count();
        code.push(code_runs(line[cut..].trim_end(), language.as_deref(), &mut state, &mut tokens));
    }
    blocks.push(Block::Code(code));
    i
}

fn code_runs(
    line: &str,
    language: Option<&Language>,
    state: &mut i32,
    tokens: &mut Vec<Token>,
) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut push = |text: &str, token| {
        if !text.is_empty() {
            runs.push(Run { token, ..Run::new(text, Attr::CODE_BLOCK) });
        }
    };
    let mut at = 0;
    if let Some(language) = language {
        tokenize(line, 0, language, state, tokens);
        for t in tokens.iter() {
            if t.start > at {
                push(&line[at..t.start], TokenKind::Text);
            }
            push(&line[t.start..t.start + t.len], t.kind);
            at = t.start + t.len;
        }
    }
    push(&line[at..], TokenKind::Text);
    runs
}

fn quote(lines: &[&str], mut i: usize, blocks: &mut Vec<Block>) -> usize {
    let mut text = String::new();
    while let Some(inner) = lines.get(i).and_then(|line| quote_line(line)) {
        if !blank(inner) {
            append_line(&mut text, inner);
        } else if !text.is_empty() && !text.ends_with(inline::BREAK) {
            text.push(inline::BREAK);
        }
        i += 1;
    }
    let text = text.trim_matches([inline::BREAK, ' ']);
    blocks.push(Block::Quote(inline(text, Attr::QUOTE | Attr::ITALIC)));
    i
}

fn item(lines: &[&str], mut i: usize, first: ListItem<'_>, blocks: &mut Vec<Block>) -> usize {
    let ListItem { indent, mark, mut body } = first;
    let mut marker = match mark.chars().next() {
        Some(c) if is_digit(c) => format!("{mark} "),
        _ => "• ".to_owned(),
    };
    if let Some(rest) = body.strip_prefix("[ ] ") {
        (marker, body) = ("☐ ".to_owned(), rest);
    } else if let Some(rest) = body.strip_prefix("[x] ").or_else(|| body.strip_prefix("[X] ")) {
        (marker, body) = ("☑ ".to_owned(), rest);
    }
    let mut text = body.to_owned();
    i += 1;
    // lines that carry on the item: indented, and not a new item or another block
    while let Some(&line) = lines.get(i) {
        if blank(line)
            || list_item(line).is_some()
            || fence_open(line).is_some()
            || heading(line).is_some()
            || quote_line(line).is_some()
        {
            break;
        }
        let rest = line.trim_start();
        let lead = line[..line.len() - rest.len()].chars().count();
        let plain = rest.chars().next().is_some_and(|c| is_letter_or_digit(c) || c == '`');
        if lead <= indent && !plain {
            break;
        }
        append_line(&mut text, line);
        i += 1;
    }
    let runs = inline(text.trim_end(), Attr::NONE);
    blocks.push(Block::Item { depth: (indent / 2).min(6), marker, runs });
    i
}

fn table(lines: &[&str], mut i: usize, blocks: &mut Vec<Block>) -> usize {
    let row =
        |line, attr| -> Vec<Vec<Run>> { cells(line).iter().map(|c| inline(c, attr)).collect() };
    let mut rows = vec![row(lines[i], Attr::BOLD)];
    let align = cells(lines[i + 1])
        .iter()
        .map(|spec| match (spec.starts_with(':'), spec.ends_with(':')) {
            (true, true) => Align::Center,
            (_, true) => Align::Right,
            _ => Align::Left,
        })
        .collect();
    i += 2;
    while let Some(&line) = lines.get(i).filter(|l| l.contains('|') && !blank(l)) {
        rows.push(row(line, Attr::NONE));
        i += 1;
    }
    blocks.push(Block::Table { rows, align });
    i
}

/// The cells of a table row: split at `|`, but not at `\|` or inside a code span.
fn cells(row: &str) -> Vec<String> {
    let s = row.trim();
    let s = s.strip_prefix('|').unwrap_or(s);
    let s = if s.ends_with("\\|") { s } else { s.strip_suffix('|').unwrap_or(s) };
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut code = false;
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.next_if_eq(&'|').is_some() {
            cell.push('|');
            continue;
        }
        if c == '`' {
            code = !code;
        }
        if c == '|' && !code {
            cells.push(cell.trim().to_owned());
            cell.clear();
            continue;
        }
        cell.push(c);
    }
    cells.push(cell.trim().to_owned());
    cells
}
