//! The editing behind a text field, one line or several: the text, the cursor, the selection
//! and undo, as a desktop field has them. A widget holds one, hands it keys and draws it.
//!
//! The cursor moves by what is drawn as one character. Positions are byte offsets into the
//! text; columns are the screen's.

use std::collections::VecDeque;
use std::ops::Range;

use crate::render::{grapheme, width};
use crate::terminal::keys::{Key, KeyEvent};
use crate::text::chars::{self, Class};

const UNDO_DEPTH: usize = 200;

/// What a key came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Not this field's: it goes on to whoever is next.
    Ignored,
    /// Taken, with nothing to show for it.
    Used,
    /// The cursor or the selection may have moved.
    Moved,
    /// The text changed.
    Changed,
    /// Enter.
    Submit,
    /// The paste key: the clipboard's text is wanted, through [`LineEdit::insert`].
    Paste,
    /// This was cut out of the text, to be put on the clipboard; the text changed.
    Cut(String),
}

/// See the module.
#[derive(Clone, Debug, Default)]
pub struct LineEdit {
    text: String,
    cursor: usize,
    /// The other end of the selection.
    anchor: Option<usize>,
    /// The column Up and Down keep to across short rows.
    goal: Option<i32>,
    /// The states before each edit; a run of typed characters is one step.
    undo: VecDeque<(String, usize)>,
    redo: Vec<(String, usize)>,
    typing_run: bool,
    /// The first column shown, on one line.
    scroll: i32,
    /// The first row shown, of several.
    top: usize,
    /// The rows of the last layout, kept for their room.
    rows: Vec<Range<usize>>,
    /// Several lines: breaks stay, long lines wrap, Up and Down move between rows.
    pub multiline: bool,
    /// Shift+Enter breaks the line instead of submitting.
    pub newline_on_shift_enter: bool,
    /// Shown in place of every character; a masked field never copies or cuts.
    pub mask: Option<char>,
}

fn is_word(c: char) -> bool {
    // past U+FFFF, all of it counts
    u16::try_from(u32::from(c)).map_or(true, |unit| {
        c == '_'
            || matches!(
                chars::class(unit),
                Class::Upper | Class::Lower | Class::Letter | Class::Digit
            )
    })
}

impl LineEdit {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        Self { cursor: text.len(), text, ..Self::default() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The first column shown, as [`Self::scroll_to_cursor`] left it.
    pub fn scroll(&self) -> i32 {
        self.scroll
    }

    /// The selected bytes, if any are.
    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.cursor)?;
        Some(anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    /// What copying takes: the selection, nothing from a masked field.
    pub fn selected_text(&self) -> Option<&str> {
        let selection = self.selection().filter(|_| self.mask.is_none())?;
        self.text.get(selection)
    }

    /// Selects `length` bytes from `start`, the cursor at the end of them, both held inside
    /// the text and on character boundaries.
    pub fn select(&mut self, start: usize, length: usize) {
        let from = self.snap(start);
        let to = self.snap(start.saturating_add(length));
        self.anchor = (from != to).then_some(from);
        self.cursor = to;
        self.moved();
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
    }

    /// False for an empty text.
    pub fn select_all(&mut self) -> bool {
        if self.text.is_empty() {
            return false;
        }
        self.anchor = Some(0);
        self.cursor = self.text.len();
        self.moved();
        true
    }

    /// Replaces the whole text, the cursor at its end. Not an edit the user made.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
        self.cursor = self.text.len();
        self.anchor = None;
        self.scroll = 0;
    }

    /// Replaces the whole text as an edit of the user's, one that undo takes back: a
    /// completion accepted.
    pub fn replace_all(&mut self, text: &str) -> Edit {
        self.remember(false);
        self.set_text(text);
        self.changed()
    }

    /// Takes the selection out, for the clipboard; [`Edit::Ignored`] when there is nothing to
    /// copy.
    pub fn cut(&mut self) -> Edit {
        let Some(text) = self.selected_text().map(str::to_owned) else {
            return Edit::Ignored;
        };
        self.put("", false);
        Edit::Cut(text)
    }

    /// Puts `text` in at the cursor as a paste does, in place of the selection: line ends
    /// become newlines, kept in several lines and blanks in one; tabs become blanks; other
    /// control characters are dropped.
    pub fn insert(&mut self, text: &str) -> Edit {
        let line_end = if self.multiline { '\n' } else { ' ' };
        let mut clean = String::with_capacity(text.len());
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\r' => {
                    chars.next_if_eq(&'\n');
                    clean.push(line_end);
                }
                '\n' => clean.push(line_end),
                '\t' => clean.push(' '),
                c if c >= ' ' => clean.push(c),
                _ => {}
            }
        }
        if !self.multiline {
            clean.truncate(clean.trim_end().len());
        }
        if clean.is_empty() {
            return Edit::Used;
        }
        self.put(&clean, false)
    }

    pub fn undo(&mut self) -> Edit {
        let Some((text, cursor)) = self.undo.pop_back() else {
            return Edit::Used;
        };
        let now = std::mem::replace(&mut self.text, text);
        self.redo.push((now, self.cursor));
        self.restored(cursor)
    }

    pub fn redo(&mut self) -> Edit {
        let Some((text, cursor)) = self.redo.pop() else {
            return Edit::Used;
        };
        let now = std::mem::replace(&mut self.text, text);
        self.undo.push_back((now, self.cursor));
        self.restored(cursor)
    }

    fn restored(&mut self, cursor: usize) -> Edit {
        self.cursor = cursor;
        self.anchor = None;
        self.typing_run = false;
        self.changed()
    }

    /// Takes a key. `width` is the columns the text has, which rows are wrapped at.
    pub fn key(&mut self, key: &KeyEvent, width: i32) -> Edit {
        let by_word = key.ctrl || key.alt;
        match key.key {
            Key::Backspace => {
                let from =
                    if by_word { self.word_left(self.cursor) } else { self.previous(self.cursor) };
                self.delete(from, self.cursor)
            }
            Key::Delete => {
                let to =
                    if by_word { self.word_right(self.cursor) } else { self.next(self.cursor) };
                self.delete(self.cursor, to)
            }
            Key::Left => {
                let to = match self.selection() {
                    Some(selection) if !key.shift && !key.ctrl => selection.start,
                    _ if key.ctrl => self.word_left(self.cursor),
                    _ => self.previous(self.cursor),
                };
                self.move_to(to, key.shift)
            }
            Key::Right => {
                let to = match self.selection() {
                    Some(selection) if !key.shift && !key.ctrl => selection.end,
                    _ if key.ctrl => self.word_right(self.cursor),
                    _ => self.next(self.cursor),
                };
                self.move_to(to, key.shift)
            }
            Key::Up if self.multiline => self.move_row(false, key.shift, width),
            Key::Down if self.multiline => self.move_row(true, key.shift, width),
            Key::Home if self.multiline && !key.ctrl => {
                let row = self.cursor_row(width);
                self.move_to(self.rows[row].start, key.shift)
            }
            Key::Home => self.move_to(0, key.shift),
            Key::End if self.multiline && !key.ctrl => {
                let row = self.cursor_row(width);
                self.move_to(self.rows[row].end, key.shift)
            }
            Key::End => self.move_to(self.text.len(), key.shift),
            Key::Enter if key.shift && self.newline_on_shift_enter => self.put("\n", false),
            Key::Enter => Edit::Submit,
            // a blank ends the undo step: words come back one by one
            Key::Space => self.put(" ", false),
            Key::Char => self.char_key(key),
            _ => Edit::Ignored,
        }
    }

    fn char_key(&mut self, key: &KeyEvent) -> Edit {
        // the control character, or the letter with Ctrl as the kitty protocol has it
        let is = |control: char, letter: char| {
            key.ch == control || (key.ctrl && key.ch.eq_ignore_ascii_case(&letter))
        };
        if is('\x16', 'v') {
            Edit::Paste
        } else if is('\x18', 'x') {
            self.cut()
        } else if is('\x1a', 'z') {
            self.undo()
        } else if is('\x19', 'y') {
            self.redo()
        } else if key.ch == '\x17' {
            // Ctrl+W, as a shell deletes a word
            self.delete(self.word_left(self.cursor), self.cursor)
        } else if key.ch >= ' ' && !key.ctrl {
            self.put(key.ch.encode_utf8(&mut [0; 4]), true)
        } else {
            Edit::Ignored
        }
    }

    /// Moves the cursor; with `select` the selection follows it, without it goes.
    pub fn move_to(&mut self, index: usize, select: bool) -> Edit {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = self.text.floor_char_boundary(index);
        if self.anchor == Some(self.cursor) {
            self.anchor = None;
        }
        self.moved();
        Edit::Moved
    }

    /// The index under a cell, as a click finds it: `column` from the text's left edge,
    /// `row` from the field's top.
    pub fn index_at(&mut self, column: i32, row: i32, width: i32) -> usize {
        if !self.multiline {
            let column = column.saturating_add(self.scroll).max(0);
            return self.index_at_column(0..self.text.len(), column);
        }
        self.lay_rows(width);
        let row = i32::try_from(self.top).unwrap_or(i32::MAX).saturating_add(row);
        let row = usize::try_from(row).unwrap_or(0).min(self.rows.len() - 1);
        self.index_at_column(self.rows[row].clone(), column.max(0))
    }

    /// Selects the word at `at`, as a double click does; false if there is none.
    pub fn select_word(&mut self, at: usize) -> bool {
        let at = self.text.floor_char_boundary(at);
        let (mut from, mut to) = (at, at);
        if self.text[at..].chars().next().is_some_and(is_word) {
            to = self.word_right(at);
        }
        if self.text[..from].chars().next_back().is_some_and(is_word) {
            from = self.word_left(from);
        }
        if to == from {
            return false;
        }
        self.anchor = Some(from);
        self.cursor = to;
        self.moved();
        true
    }

    /// Scrolls one line so that the cursor's cell is in view, and says where the text shown
    /// starts: never inside a wide character.
    pub fn scroll_to_cursor(&mut self, width: i32) -> usize {
        let width = width.max(1);
        // no further than the text's end and a cell for the cursor: room that came back, or
        // text that went, would else stay empty beside text out of view
        if self.scroll > 0 {
            let end = self.columns(0..self.text.len()).saturating_add(1);
            self.scroll = self.scroll.min(end.saturating_sub(width).max(0));
        }
        let column = self.columns(0..self.cursor);
        if column < self.scroll {
            self.scroll = column;
        } else if column >= self.scroll.saturating_add(width) {
            self.scroll = column - width + 1;
        }
        let mut first = self.index_at_column(0..self.text.len(), self.scroll);
        if self.columns(0..first) < self.scroll {
            first = self.next(first);
        }
        self.scroll = self.columns(0..first);
        first
    }

    /// Scrolls several lines so that the cursor's row is in view: the rows, the first of
    /// them to show, and the cursor's.
    pub fn scroll_rows(&mut self, width: i32, height: i32) -> (&[Range<usize>], usize, usize) {
        let cursor = self.cursor_row(width);
        let height = usize::try_from(height).unwrap_or(0).max(1);
        if cursor < self.top {
            self.top = cursor;
        } else if cursor >= self.top + height {
            self.top = cursor + 1 - height;
        }
        self.top = self.top.min(self.rows.len().saturating_sub(height));
        (&self.rows, self.top, cursor)
    }

    /// The rows the text takes at `width` columns, at least one: broken at line breaks (the
    /// break in no row) and between words once a row is full, inside a word only when it
    /// alone is longer. A row keeps the blank it was wrapped at.
    pub fn rows(&mut self, width: i32) -> &[Range<usize>] {
        self.lay_rows(width);
        &self.rows
    }

    /// The columns a stretch of the text takes on screen.
    pub fn columns(&self, range: Range<usize>) -> i32 {
        if range.is_empty() {
            0
        } else if self.mask.is_none() {
            width::of_text(&self.text[range])
        } else {
            self.characters(range) as i32
        }
    }

    /// The end of the character (as drawn) that starts at `at`.
    pub fn next(&self, at: usize) -> usize {
        at + grapheme::first(&self.text[at..])
    }

    fn characters(&self, range: Range<usize>) -> usize {
        let mut at = range.start;
        let mut count = 0;
        while at < range.end {
            at = self.next(at);
            count += 1;
        }
        count
    }

    /// The start of the character that ends at `at`.
    fn previous(&self, at: usize) -> usize {
        if at == 0 {
            return 0;
        }
        // a line break is always a boundary: only the cursor's own line is walked
        let before = &self.text.as_bytes()[..at];
        let mut start = before.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        if start >= at {
            return at - 1;
        }
        loop {
            let next = self.next(start);
            if next >= at {
                return start;
            }
            start = next;
        }
    }

    /// The character boundary at or before `at`.
    fn snap(&self, at: usize) -> usize {
        if at == 0 {
            return 0;
        }
        if at >= self.text.len() {
            return self.text.len();
        }
        let at = self.text.floor_char_boundary(at);
        let start = self.previous(at);
        if self.next(start) == at { at } else { start }
    }

    /// The start of the word before `from`, blanks before it skipped; a line's start is
    /// stopped at before it is crossed.
    fn word_left(&self, from: usize) -> usize {
        let mut at = from;
        for c in self.text[..from].chars().rev() {
            if is_word(c) || c == '\n' {
                break;
            }
            at -= c.len_utf8();
        }
        if self.text[..at].ends_with('\n') {
            return if at == from { at - 1 } else { at };
        }
        for c in self.text[..at].chars().rev() {
            if !is_word(c) {
                break;
            }
            at -= c.len_utf8();
        }
        self.snap(at)
    }

    /// The end of the word after `from`, blanks before it skipped.
    fn word_right(&self, from: usize) -> usize {
        let rest = &self.text[from..];
        if rest.starts_with('\n') {
            return from + 1;
        }
        let word = rest.trim_start_matches(|c| !is_word(c) && c != '\n');
        let at = self.text.len() - word.trim_start_matches(is_word).len();
        let snapped = self.snap(at);
        if snapped < at { self.next(snapped) } else { snapped }
    }

    /// The character boundary nearest `column` of a stretch of the text.
    fn index_at_column(&self, range: Range<usize>, column: i32) -> usize {
        let mut at = range.start;
        let mut x = 0;
        while at < range.end {
            let next = self.next(at);
            let w = self.columns(at..next);
            if x + w > column {
                return if column - x >= (w + 1) / 2 && w > 1 { next } else { at };
            }
            x += w;
            at = next;
        }
        range.end
    }

    fn lay_rows(&mut self, width: i32) {
        let width = width.max(1);
        let mut rows = std::mem::take(&mut self.rows);
        rows.clear();
        let mut start = 0;
        let mut columns = 0;
        // just past the last blank of this row: where a word wrap would cut
        let mut blank = None;
        let mut at = 0;
        while let Some(&byte) = self.text.as_bytes().get(at) {
            if byte == b'\n' {
                rows.push(start..at);
                at += 1;
                (start, columns, blank) = (at, 0, None);
                continue;
            }
            // most text is long runs of printable ASCII: taken a block at a time, which the
            // compiler checks in one vector
            if columns + BLOCK as i32 <= width
                && let Some(block) = self.text.as_bytes()[at..].first_chunk::<{ BLOCK + 1 }>()
                && block[..BLOCK].iter().fold(true, |all, &b| all & plain(b))
                && block[BLOCK].is_ascii()
            {
                if let Some(space) = block[..BLOCK].iter().rposition(|&b| b == b' ') {
                    blank = Some(at + space + 1);
                }
                at += BLOCK;
                columns += BLOCK as i32;
                continue;
            }
            // printable ASCII with ASCII behind it is a column of its own: nothing to ask
            let (next, w) =
                if plain(byte) && self.text.as_bytes().get(at + 1).is_none_or(u8::is_ascii) {
                    (at + 1, 1)
                } else {
                    let next = self.next(at);
                    (next, self.columns(at..next))
                };
            if columns + w > width && at > start {
                // wrap before the word that ran over; a longer word is cut where the row ends
                let cut = match blank {
                    Some(blank) if blank > start && byte != b' ' => blank,
                    _ => at,
                };
                rows.push(start..cut);
                start = cut;
                columns = self.columns(cut..at);
                blank = None;
            }
            columns += w;
            at = next;
            if self.text.as_bytes()[at - 1] == b' ' {
                blank = Some(at);
            }
        }
        rows.push(start..self.text.len());
        self.rows = rows;
    }

    /// Lays the rows out and finds the cursor's.
    fn cursor_row(&mut self, width: i32) -> usize {
        self.lay_rows(width);
        let after = self.rows.partition_point(|row| row.start <= self.cursor);
        after.saturating_sub(1)
    }

    fn move_row(&mut self, down: bool, select: bool, width: i32) -> Edit {
        let row = self.cursor_row(width);
        let to = if down {
            Some(row + 1).filter(|&to| to < self.rows.len())
        } else {
            row.checked_sub(1)
        };
        // past the first or last row the key goes on
        let Some(to) = to else { return Edit::Ignored };
        let start = self.rows[row].start;
        let goal = self.goal.unwrap_or_else(|| self.columns(start..self.cursor));
        let index = self.index_at_column(self.rows[to].clone(), goal);
        self.move_to(index, select);
        self.goal = Some(goal);
        Edit::Moved
    }

    fn moved(&mut self) {
        self.goal = None;
        self.typing_run = false;
    }

    fn changed(&mut self) -> Edit {
        self.goal = None;
        Edit::Changed
    }

    /// Keeps the state before an edit for undo.
    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing_run) {
            self.undo.push_back((self.text.clone(), self.cursor));
            if self.undo.len() > UNDO_DEPTH {
                self.undo.pop_front();
            }
        }
        self.typing_run = typing;
        self.redo.clear();
    }

    /// Puts `text` in place of the selection, or at the cursor.
    fn put(&mut self, text: &str, typing: bool) -> Edit {
        let selection = self.selection();
        if text.is_empty() && selection.is_none() {
            return Edit::Used;
        }
        self.remember(typing && selection.is_none());
        let range = selection.unwrap_or(self.cursor..self.cursor);
        self.cursor = range.start + text.len();
        self.text.replace_range(range, text);
        self.anchor = None;
        self.changed()
    }

    /// Deletes from `from` to `to`, or the selection when there is one.
    fn delete(&mut self, from: usize, to: usize) -> Edit {
        if self.selection().is_some() {
            return self.put("", false);
        }
        if to <= from {
            return Edit::Used;
        }
        self.remember(false);
        self.text.replace_range(from..to, "");
        self.cursor = from;
        self.changed()
    }
}

const BLOCK: usize = 16;

fn plain(byte: u8) -> bool {
    byte.wrapping_sub(b' ') < 95
}

#[cfg(test)]
mod tests;
