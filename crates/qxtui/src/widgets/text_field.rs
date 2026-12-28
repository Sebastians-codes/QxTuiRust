//! A text input, one line or several.

use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use crate::anim::AnimId;
use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Styled, View, Widget};
use crate::render::{TextStyle, grapheme};
use crate::terminal::keys::KeyEvent;
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::line_edit::{Edit, LineEdit};
use crate::{Color, Point, Rect, Size};

/// Dark text on the accent background.
const SELECTED_FG: Color = Color::palette(232);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEvent {
    /// The text is now this.
    Changed(String),
    /// Enter, with the text there was.
    Submitted(String),
}

/// A text input that edits the way a desktop field does, one line or, [`Self::multiline`],
/// several. Long content scrolls to keep the cursor in view. A column is left free on each
/// side.
#[derive(Debug)]
pub struct TextField {
    edit: LineEdit,
    placeholder: Option<String>,
    /// The mask's characters, one for each of the text's, kept for their room.
    masked: String,
    /// The rows on screen, kept for their room.
    shown_rows: Vec<Range<usize>>,
    /// The half of the blink the caret is in.
    blink_on: bool,
    /// Runs only while the field is focused, so that the others never wake the app.
    blink: Option<AnimId>,
    /// The button went down in the field and is not up again.
    dragging: bool,
    /// Enter leaves the field focused.
    pub keep_focus_on_submit: bool,
}

impl Default for TextField {
    fn default() -> Self {
        Self::new()
    }
}

impl TextField {
    pub fn new() -> Self {
        Self {
            edit: LineEdit::default(),
            placeholder: None,
            masked: String::new(),
            shown_rows: Vec::new(),
            blink_on: true,
            blink: None,
            dragging: false,
            keep_focus_on_submit: false,
        }
    }

    /// Shown dimmed while the field is empty.
    pub fn placeholder(mut self, hint: impl Into<String>) -> Self {
        self.placeholder = Some(hint.into());
        self
    }

    /// Several lines: breaks stay, long lines wrap, Up and Down move between rows.
    pub fn multiline(mut self) -> Self {
        self.edit.multiline = true;
        self
    }

    /// Shift+Enter breaks the line instead of submitting.
    pub fn newline_on_shift_enter(mut self) -> Self {
        self.edit.newline_on_shift_enter = true;
        self
    }

    /// Shows `mask` in place of every character, and never copies or cuts.
    pub fn mask(mut self, mask: char) -> Self {
        self.edit.mask = Some(mask);
        self
    }

    pub fn text(&self) -> &str {
        self.edit.text()
    }

    /// Puts `text` in, the cursor at its end; no event.
    pub fn set_text(&mut self, text: &str) {
        self.edit.set_text(text);
    }

    /// A byte offset into the text, between two characters as drawn.
    pub fn cursor(&self) -> usize {
        self.edit.cursor()
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        self.edit.selection()
    }

    /// What copying takes: the selection, nothing from a masked field.
    pub fn selected_text(&self) -> Option<&str> {
        self.edit.selected_text()
    }

    pub fn select(&mut self, start: usize, length: usize) {
        self.edit.select(start, length);
        self.blink_on = true;
    }

    pub fn clear_selection(&mut self) {
        self.edit.clear_selection();
    }

    pub fn select_all(&mut self) -> bool {
        let all = self.edit.select_all();
        self.blink_on |= all;
        all
    }

    /// Puts `text` in at the cursor as a paste does, in place of the selection.
    pub fn insert_text<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>, text: &str) {
        let edit = self.edit.insert(text);
        self.edited(cx, &edit);
    }

    /// What a key does to the focused field; `false` for a key that is not its.
    pub fn handle_key<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>, key: &KeyEvent) -> bool {
        if cx.ui.focused() != Some(cx.ui.me()) {
            return false;
        }
        let edit = self.edit.key(key, inner(cx.ui.rect().w));
        match edit {
            Edit::Ignored => return false,
            Edit::Submit => {
                cx.ui.emit(TextEvent::Submitted(self.edit.text().to_owned()));
                // Enter confirms and hands the keyboard back, as in a search box, unless
                // whoever heard of it has sent it somewhere else
                if !self.keep_focus_on_submit {
                    let me = cx.ui.me();
                    cx.ui.let_go(me);
                }
            }
            Edit::Paste => {
                if let Some(text) = cx.ui.read_clipboard() {
                    self.insert_text(cx, &text);
                }
            }
            Edit::Cut(ref text) => {
                cx.ui.copy(text);
                self.edited(cx, &edit);
            }
            _ => self.edited(cx, &edit),
        }
        true
    }

    /// The rows the text takes when the field is `width` columns wide, at least one.
    pub fn rows_for(&mut self, width: i32) -> i32 {
        let rows = self.edit.rows(inner(width)).len();
        i32::try_from(rows).unwrap_or(i32::MAX)
    }

    fn edited<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>, edit: &Edit) {
        if *edit == Edit::Ignored {
            return;
        }
        // a key that changed nothing leaves the caret in the half it is in
        self.blink_on |= *edit != Edit::Used;
        cx.ui.repaint();
        if matches!(edit, Edit::Changed | Edit::Cut(_)) {
            cx.ui.emit(TextEvent::Changed(self.edit.text().to_owned()));
        }
    }

    /// The text index under the screen cell `at`, of a field at `rect`.
    fn index_at(&mut self, at: Point, rect: Rect) -> usize {
        let column = at.x.wrapping_sub(rect.x).wrapping_sub(1);
        self.edit.index_at(column, at.y.wrapping_sub(rect.y), inner(rect.w))
    }

    fn move_to<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>, event: &MouseEvent, select: bool) {
        let index = self.index_at(Point::new(event.x, event.y), cx.ui.rect());
        self.edit.move_to(index, select);
        self.blink_on = true;
        cx.ui.repaint();
    }

    /// One row of the text, its selected part marked, and the caret if it is in this row.
    fn paint_row(&mut self, canvas: &mut Canvas<'_>, y: i32, row: Range<usize>, caret: bool) {
        let bg = canvas.color(ThemeRole::Field);
        let style = TextStyle { fg: canvas.color(ThemeRole::Text), bg, ..TextStyle::default() };
        let marked = TextStyle {
            fg: SELECTED_FG,
            bg: canvas.color(ThemeRole::Accent),
            ..TextStyle::default()
        };
        canvas.text(1, y, shown(&self.edit, row.clone(), &mut self.masked), style);

        let selection = self.edit.selection();
        if let Some(selection) = &selection {
            let from = row.start.max(selection.start);
            let to = row.end.min(selection.end);
            if to > from {
                let x = 1 + self.edit.columns(row.start..from);
                canvas.text(x, y, shown(&self.edit, from..to, &mut self.masked), marked);
            } else if to == from
                && from == row.end
                && selection.start <= row.end
                && selection.end > row.end
                && row.end < self.edit.text().len()
            {
                // a selected line break shows as one selected cell past the row's end
                canvas.text(1 + self.edit.columns(row.clone()), y, " ", marked);
            }
        }

        let cursor = self.edit.cursor();
        if !caret || cursor < row.start || cursor > row.end {
            return;
        }
        let x = 1 + self.edit.columns(row.start..cursor);
        let title = canvas.color(ThemeRole::Title);
        // an empty field's caret sits on the placeholder's first character, which stays readable
        let hint = self
            .placeholder
            .as_deref()
            .filter(|hint| self.edit.text().is_empty() && !hint.is_empty());
        let under = match hint {
            Some(hint) => &hint[..grapheme::first(hint)],
            None if cursor < row.end => {
                shown(&self.edit, cursor..self.edit.next(cursor), &mut self.masked)
            }
            None => " ",
        };
        if self.blink_on {
            let style = TextStyle { fg: SELECTED_FG, bg: title, bold: true };
            canvas.text(x, y, under, style);
        } else if selection.is_none() {
            let fg = if hint.is_some() { canvas.color(ThemeRole::Dim) } else { title };
            canvas.text(x, y, under, TextStyle { fg, bg, ..TextStyle::default() });
        }
    }
}

/// How long the caret stays in each half of its blink.
const BLINK: Duration = Duration::from_millis(500);

/// The columns the text has in a field `width` wide.
fn inner(width: i32) -> i32 {
    width.saturating_sub(2).max(1)
}

/// What a stretch of the text shows as: itself, or one mask character for each of its own.
fn shown<'a>(edit: &'a LineEdit, range: Range<usize>, masked: &'a mut String) -> &'a str {
    if range.is_empty() {
        return "";
    }
    let Some(mask) = edit.mask else { return &edit.text()[range] };
    masked.clear();
    let mut at = range.start;
    while at < range.end {
        masked.push(mask);
        at = edit.next(at);
    }
    masked
}

impl Styled for TextField {}

impl<A: App> Widget<A> for TextField {
    type Event = TextEvent;

    fn prepare(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        if cx.ui.focused() != Some(cx.ui.me()) {
            // a button still held selects no further once the focus is gone
            self.dragging = false;
        } else if self.blink.is_none() {
            self.blink = Some(cx.ui.every(0, BLINK));
        }
    }

    // the field is painted after every tick
    fn tick(&mut self, cx: &mut Cx<'_, A, TextEvent>, _key: u32, _cycle: i64) {
        if cx.ui.focused() == Some(cx.ui.me()) {
            self.blink_on = !self.blink_on;
        } else if let Some(blink) = self.blink.take() {
            cx.ui.cancel(blink);
            self.blink_on = true;
        }
    }

    fn measure(&mut self, _cx: &View<'_, A>, room: Size) -> Size {
        let rows = if self.edit.multiline { self.rows_for(room.w).max(1) } else { 1 };
        Size::new(room.w, rows)
    }

    fn flags(&self) -> Flags {
        // the mouse is held so that a drag goes on selecting once it has left the field
        Flags { focusable: true, clickable: true, captures_mouse: true, ..Flags::default() }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, TextEvent>, key: &KeyEvent) -> bool {
        self.handle_key(cx, key)
    }

    fn paste(&mut self, cx: &mut Cx<'_, A, TextEvent>, text: &str) -> bool {
        self.insert_text(cx, text);
        true
    }

    fn select_all(&mut self, _cx: &mut Cx<'_, A, TextEvent>) -> bool {
        self.select_all()
    }

    fn selected_text<'a>(&'a self, _view: &View<'a, A>) -> Option<Cow<'a, str>> {
        self.edit.selected_text().map(Cow::Borrowed)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, TextEvent>, event: &MouseEvent) -> bool {
        match event.kind {
            MouseKind::Press if event.button == 0 => {
                self.move_to(cx, event, event.shift);
                self.dragging = true;
            }
            MouseKind::Motion if self.dragging => {
                self.move_to(cx, event, true);
                return true;
            }
            MouseKind::Release => self.dragging = false,
            _ => {}
        }
        false
    }

    fn double_click(&mut self, cx: &mut Cx<'_, A, TextEvent>, at: Point) {
        let rect = cx.ui.rect();
        let index = self.index_at(Point::new(rect.x + at.x, rect.y + at.y), rect);
        if self.edit.select_word(index) {
            self.dragging = false;
            self.blink_on = true;
            cx.ui.repaint();
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let focused = cx.focused();
        let width = inner(canvas.width());
        let height = canvas.height().max(1);
        let bg = canvas.color(ThemeRole::Field);
        canvas.fill(bg);
        let mut canvas = canvas.clipped(Rect::new(1, 0, width, height));
        if self.edit.text().is_empty()
            && let Some(hint) = &self.placeholder
        {
            let fg = canvas.color(ThemeRole::Dim);
            canvas.text(1, 0, hint, TextStyle { fg, bg, ..TextStyle::default() });
        }

        if !self.edit.multiline {
            let first = self.edit.scroll_to_cursor(width);
            let end = self.edit.text().len();
            self.paint_row(&mut canvas, 0, first..end, focused);
            return;
        }
        let (rows, top, cursor) = self.edit.scroll_rows(width, height);
        let count = usize::try_from(height).unwrap_or(0);
        self.shown_rows.clear();
        self.shown_rows.extend(rows.iter().skip(top).take(count).cloned());
        for i in 0..self.shown_rows.len() {
            // the caret at a wrapped row's end belongs to the next row's start
            let caret = focused && top + i == cursor;
            let row = self.shown_rows[i].clone();
            self.paint_row(&mut canvas, i as i32, row, caret);
        }
    }
}

#[cfg(test)]
mod tests;
