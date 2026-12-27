//! A document wrapped to a width: its lines, as pieces that each look one way.

use super::{Align, Attr, Block, Document, Run};
use crate::render::{grapheme, text, width};
use crate::text::syntax::TokenKind;

/// A stretch of one line that looks one way.
#[derive(Clone, Debug)]
pub struct Piece {
    pub text: String,
    pub attr: Attr,
    pub token: TokenKind,
    pub url: Option<String>,
    /// The level of the heading it belongs to, else 0.
    pub level: i32,
}

impl Piece {
    fn new(text: impl Into<String>, attr: Attr) -> Self {
        Self { text: text.into(), attr, token: TokenKind::Text, url: None, level: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    pub pieces: Vec<Piece>,
    /// Its columns.
    pub width: i32,
    /// The columns of the marker or bar it starts with.
    prefix: i32,
    /// A line of a fenced block, painted on the block's background.
    pub code_block: bool,
}

impl Line {
    fn push(&mut self, piece: Piece) {
        self.width += width::of_text(&piece.text);
        self.pieces.push(piece);
    }

    /// Adds text that looks like `run`, to the last piece if that looks the same.
    fn add(&mut self, text: &str, run: &Run, level: i32) {
        if text.is_empty() {
            return;
        }
        self.width += width::of_text(text);
        match self.pieces.last_mut() {
            Some(last)
                if last.attr == run.attr
                    && last.token == run.token
                    && last.url == run.url
                    && last.level == level =>
            {
                last.text.push_str(text);
            }
            _ => self.pieces.push(Piece {
                text: text.to_owned(),
                attr: run.attr,
                token: run.token,
                url: run.url.clone(),
                level,
            }),
        }
    }

    /// The plain text, as it is shown.
    pub fn text(&self) -> String {
        self.pieces.iter().map(|p| p.text.as_str()).collect()
    }
}

/// A [`Document`] laid out at one width.
#[derive(Debug)]
pub struct Layout {
    width: i32,
    lines: Vec<Line>,
}

impl Document {
    /// The document in lines at most `width` columns wide (at least 4).
    pub fn layout(&self, width: i32) -> Layout {
        let width = width.max(4);
        let mut out = Layout { width, lines: Vec::new() };
        let mut previous_item = None;
        for block in &self.blocks {
            // a blank line between blocks; none between items of one list
            let item = matches!(block, Block::Item { .. });
            if previous_item.is_some_and(|was_item| !(was_item && item)) {
                out.lines.push(Line::default());
            }
            previous_item = Some(item);
            match block {
                Block::Paragraph(runs) => out.wrap(runs, None, None, 0),
                Block::Heading { level, runs } => out.wrap(runs, None, None, *level),
                Block::Quote(runs) => {
                    let bar = Piece::new("│ ", Attr::MUTED);
                    out.wrap(runs, Some(&bar), Some(&bar), 0);
                }
                Block::Item { depth, marker, runs } => {
                    let marker = format!("{}{marker}", " ".repeat(depth * 2));
                    let hang = Piece::new(" ".repeat(width::of_text(&marker) as usize), Attr::NONE);
                    out.wrap(runs, Some(&Piece::new(marker, Attr::MUTED)), Some(&hang), 0);
                }
                Block::Rule => {
                    let mut line = Line::default();
                    line.push(Piece::new("─".repeat(width as usize), Attr::RULE));
                    out.lines.push(line);
                }
                Block::Code(lines) => out.code_block(lines),
                Block::Table { rows, align } => out.table(rows, align),
            }
        }
        out
    }
}

fn start(prefix: Option<&Piece>) -> Line {
    let mut line = Line::default();
    if let Some(prefix) = prefix {
        line.push(prefix.clone());
    }
    line.prefix = line.width;
    line
}

/// The longest start of a text, in whole characters as they are seen, that fits `columns`.
fn cut(text: &str, columns: i32) -> &str {
    let (mut used, mut end) = (0, 0);
    while end < text.len() {
        let len = grapheme::first(&text[end..]);
        used += width::of_text(&text[end..end + len]);
        if used > columns {
            break;
        }
        end += len;
    }
    &text[..end]
}

fn run_width(runs: &[Run]) -> i32 {
    runs.iter().map(|run| width::of_text(&run.text)).sum()
}

const CODE_INDENT: i32 = 2;

fn code_line() -> Line {
    let mut line = Line { code_block: true, ..Line::default() };
    line.push(Piece::new(" ".repeat(CODE_INDENT as usize), Attr::CODE_BLOCK));
    line
}

impl Layout {
    /// The width it was laid out at.
    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The link under a column of a line.
    pub fn link_at(&self, line: usize, column: i32) -> Option<&str> {
        let mut x = 0;
        for piece in &self.lines.get(line)?.pieces {
            let w = width::of_text(&piece.text);
            if column >= x && column < x + w {
                return piece.url.as_deref();
            }
            x += w;
        }
        None
    }

    /// Ends a line, without the spaces it trails.
    fn finish(&mut self, mut line: Line) {
        while let Some(last) = line.pieces.last_mut() {
            let kept = last.text.trim_end_matches(' ').len();
            if kept == last.text.len() {
                break;
            }
            line.width -= (last.text.len() - kept) as i32;
            if kept > 0 {
                last.text.truncate(kept);
                break;
            }
            line.pieces.pop();
        }
        self.lines.push(line);
    }

    /// Word-wraps runs into lines: `first` starts the first line, `rest` every line after it.
    fn wrap(&mut self, runs: &[Run], first: Option<&Piece>, rest: Option<&Piece>, level: i32) {
        let width = self.width;
        let mut line = start(first);
        for run in runs {
            if run.attr.has(Attr::BREAK) {
                self.finish(std::mem::replace(&mut line, start(rest)));
                continue;
            }
            // words and the spaces between them, each kept with its run's look
            let mut t = run.text.as_str();
            while !t.is_empty() {
                let space = t.starts_with(' ');
                let end = t.find(|c| (c == ' ') != space).unwrap_or(t.len());
                let (mut part, after) = t.split_at(end);
                t = after;
                if space {
                    // no space at a line's start
                    if line.width == line.prefix {
                    } else if line.width + 1 > width {
                        self.finish(std::mem::replace(&mut line, start(rest)));
                    } else {
                        line.add(" ", run, level);
                    }
                    continue;
                }
                let mut columns = width::of_text(part);
                if line.width + columns > width && line.width > line.prefix {
                    self.finish(std::mem::replace(&mut line, start(rest)));
                }
                // a word longer than a whole line: cut it
                while line.width + columns > width && width - line.width > 0 {
                    let head = cut(part, width - line.width);
                    if head.is_empty() {
                        break;
                    }
                    line.add(head, run, level);
                    part = &part[head.len()..];
                    columns = width::of_text(part);
                    self.finish(std::mem::replace(&mut line, start(rest)));
                }
                line.add(part, run, level);
            }
        }
        self.finish(line);
    }

    fn code_block(&mut self, code: &[Vec<Run>]) {
        // two columns in from the left; a long line carries on, cut, on the next
        let room = (self.width - CODE_INDENT).max(1);
        for runs in code {
            let mut line = code_line();
            for run in runs {
                let mut part = run.text.as_str();
                while !part.is_empty() {
                    let used = line.width - CODE_INDENT;
                    let free = room - used;
                    if free <= 0 {
                        self.lines.push(std::mem::replace(&mut line, code_line()));
                        continue;
                    }
                    let mut head =
                        if width::of_text(part) <= free { part } else { cut(part, free) };
                    if head.is_empty() {
                        if used > 0 {
                            self.lines.push(std::mem::replace(&mut line, code_line()));
                            continue;
                        }
                        // a character wider than the whole line goes on it all the same
                        head = &part[..grapheme::first(part)];
                    }
                    line.push(Piece { token: run.token, ..Piece::new(head, Attr::CODE_BLOCK) });
                    part = &part[head.len()..];
                }
            }
            self.lines.push(line);
        }
        if code.is_empty() {
            self.lines.push(code_line());
        }
    }

    fn table(&mut self, rows: &[Vec<Vec<Run>>], align: &[Align]) {
        let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0; columns];
        for row in rows {
            for (widest, cell) in widths.iter_mut().zip(row) {
                *widest = run_width(cell).max(1).max(*widest);
            }
        }
        // " │ " between columns; the widest column gives way until it all fits
        let mut total = widths.iter().sum::<i32>() + 3 * (columns as i32 - 1);
        while total > self.width {
            let mut widest = 0;
            for (c, &w) in widths.iter().enumerate() {
                if w > widths[widest] {
                    widest = c;
                }
            }
            if widths[widest] <= 3 {
                break;
            }
            widths[widest] -= 1;
            total -= 1;
        }
        for (r, row) in rows.iter().enumerate() {
            let mut line = Line::default();
            for (c, &column) in widths.iter().enumerate() {
                if c > 0 {
                    line.push(Piece::new(" │ ", Attr::RULE));
                }
                let cell = row.get(c).map_or(&[][..], Vec::as_slice);
                let pad = (column - run_width(cell)).max(0);
                let left = match align.get(c) {
                    Some(Align::Right) => pad,
                    Some(Align::Center) => pad / 2,
                    _ => 0,
                };
                if left > 0 {
                    line.push(Piece::new(" ".repeat(left as usize), Attr::NONE));
                }
                let mut used = 0;
                for run in cell {
                    let room = column - used;
                    if room <= 0 {
                        break;
                    }
                    let shown = if width::of_text(&run.text) <= room {
                        run.text.clone()
                    } else {
                        text::ellipsize(&run.text, room).into_owned()
                    };
                    used += width::of_text(&shown);
                    line.push(Piece {
                        text: shown,
                        attr: run.attr,
                        token: run.token,
                        url: run.url.clone(),
                        level: 0,
                    });
                }
                if c + 1 < columns && column - used - left > 0 {
                    let after = (column - used - left) as usize;
                    line.push(Piece::new(" ".repeat(after), Attr::NONE));
                }
            }
            self.lines.push(line);
            if r == 0 {
                let mut rule = Line::default();
                for (c, &column) in widths.iter().enumerate() {
                    if c > 0 {
                        rule.push(Piece::new("─┼─", Attr::RULE));
                    }
                    rule.push(Piece::new("─".repeat(column as usize), Attr::RULE));
                }
                self.lines.push(rule);
            }
        }
    }
}
