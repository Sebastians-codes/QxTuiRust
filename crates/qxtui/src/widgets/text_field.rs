//! A text input, one line or several.

mod suggestions;

use crate::core::canvas::{Part, PartState};
use crate::terminal::PointerShape;
pub use suggestions::Suggestion;
use suggestions::{Ask, Suggest, SuggestionPopup};

use std::any::Any;
use std::borrow::Cow;
use std::ops::Range;
use std::time::Duration;

use crate::anim::AnimId;
use crate::core::FocusHeld;
use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Cx, Flags, Id, MenuItem, MenuPicked, Styled, View, Widget};
use crate::render::{TextStyle, grapheme};
use crate::terminal::keys::KeyEvent;
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::line_edit::{Edit, LineEdit};
use crate::{Point, Rect, Size};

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
    /// What to offer under the field.
    suggest: Suggest,
    popup: Option<Id<SuggestionPopup>>,
    /// The first suggestion the list showed when it last closed, where it opens again.
    listed_from: usize,
    /// It has had a list before: only the first takes the hover off what it may cover.
    listed: bool,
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
            suggest: Suggest::default(),
            popup: None,
            listed_from: 0,
            listed: false,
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

    /// Offers completions under the focused field, asking `suggest` for those of the text
    /// after every change to it and after a click. Up and Down pick one, Tab puts it in (and
    /// asks again, so a path can be completed folder by folder), a click or Enter submits it,
    /// Esc closes the list.
    pub fn suggest<A: 'static>(
        mut self,
        mut suggest: impl FnMut(&A, &str) -> Vec<Suggestion> + 'static,
    ) -> Self {
        self.suggest.ask = Some(Box::new(move |app: &dyn Any, text: &str| {
            debug_assert!(app.is::<A>(), "suggest was given a closure for another app");
            app.downcast_ref::<A>().map_or_else(Vec::new, |app| suggest(app, text))
        }));
        self
    }

    /// What is offered; the list shows them while the field is focused.
    pub fn suggestions(&self) -> &[Suggestion] {
        &self.suggest.items
    }

    /// The suggestion Enter would submit.
    pub fn highlight(&self) -> Option<usize> {
        self.suggest.highlight
    }

    /// Asks again for the current text.
    pub fn refresh_suggestions<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        let focused = cx.ui.focused() == Some(cx.ui.me());
        let text = self.edit.text();
        if !self.suggest.refresh(cx.app, focused.then_some(text)) {
            return;
        }
        self.sync_suggestions(cx);
    }

    /// The list is open just while there is one to see: opened, closed or painted again.
    fn sync_suggestions<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        let me = cx.ui.me();
        let wanted = cx.ui.focused() == Some(me) && !self.suggest.items.is_empty();
        match self.popup.filter(|&popup| cx.ui.is_open(popup)) {
            Some(popup) if wanted => _ = cx.ui.get_mut(popup),
            Some(popup) => {
                self.popup = None;
                self.listed_from = cx.ui.get(popup).map_or(0, SuggestionPopup::top);
                cx.ui.close(popup);
            }
            None if wanted => {
                if !self.listed {
                    self.listed = true;
                    cx.ui.reset_hover();
                }
                self.popup = Some(cx.ui.open(SuggestionPopup::new(me, self.listed_from)));
            }
            None => {}
        }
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
            Edit::Submit => match self.suggest.highlight {
                Some(index) => self.accept(cx, index, true),
                None => self.submit(cx),
            },
            Edit::Paste => self.paste_clipboard(cx),
            Edit::Cut(ref text) => {
                cx.ui.copy_silently(text);
                self.edited(cx, &edit);
            }
            _ => self.edited(cx, &edit),
        }
        true
    }

    fn submit<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        self.close_suggestions(cx);
        cx.ui.emit(TextEvent::Submitted(self.edit.text().to_owned()));
        // Enter confirms and hands the keyboard back, as in a search box, unless whoever
        // heard of it has sent it somewhere else
        if !self.keep_focus_on_submit {
            let me = cx.ui.me();
            cx.ui.let_go(me);
        }
    }

    fn close_suggestions<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        if self.suggest.refresh(cx.app, None) {
            self.sync_suggestions(cx);
        }
    }

    /// Puts suggestion `index` in the field.
    fn accept<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>, index: usize, submit: bool) {
        let Some(suggestion) = self.suggest.items.get(index) else { return };
        let edit = self.edit.replace_all(&suggestion.text);
        cx.ui.repaint();
        debug_assert_eq!(edit, Edit::Changed);
        cx.ui.emit(TextEvent::Changed(self.edit.text().to_owned()));
        if submit {
            self.submit(cx);
        } else {
            self.refresh_suggestions(cx);
        }
    }

    fn paste_clipboard<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        if let Some(text) = cx.ui.read_clipboard() {
            self.insert_text(cx, &text);
        }
    }

    /// What a row of the right-click menu does.
    fn edit_menu_picked<A: App>(&mut self, cx: &mut Cx<'_, A, TextEvent>, row: u32) {
        match row {
            CUT => {
                let edit = self.edit.cut();
                if let Edit::Cut(text) = &edit {
                    cx.ui.copy_silently(text);
                }
                self.edited(cx, &edit);
            }
            COPY => {
                if let Some(text) = self.edit.selected_text() {
                    cx.ui.copy(text);
                }
            }
            PASTE => self.paste_clipboard(cx),
            SELECT_ALL if self.select_all() => cx.ui.repaint(),
            _ => {}
        }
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
            if self.suggest.ask.is_some() {
                self.refresh_suggestions(cx);
            }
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
        let accent = canvas.color(ThemeRole::Accent);
        let marked = TextStyle { fg: canvas.ink_on(accent), bg: accent, ..TextStyle::default() };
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
            let style = TextStyle { fg: canvas.ink_on(title), bg: title, bold: true };
            canvas.text(x, y, under, style);
        } else if selection.is_none() {
            let fg = if hint.is_some() { canvas.color(ThemeRole::Dim) } else { title };
            canvas.text(x, y, under, TextStyle { fg, bg, ..TextStyle::default() });
        }
    }
}

/// The rows of the right-click menu.
const CUT: u32 = 0;
const COPY: u32 = 1;
const PASTE: u32 = 2;
const SELECT_ALL: u32 = 3;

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

    fn mounted(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        // the list closed when the field left the screen, and what it offered still stands:
        // Enter would submit a row nobody sees
        self.sync_suggestions(cx);
    }

    // a field moved several times between two frames hears of each leaving and return only
    // afterwards, in turn: one that ends up gone must not keep the list a return opened
    fn detached(&mut self, cx: &mut Cx<'_, A, TextEvent>) {
        if let Some(popup) = self.popup.take() {
            cx.ui.close(popup);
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
        Flags {
            focusable: true,
            clickable: true,
            captures_mouse: true,
            as_painted: true,
            ..Flags::default()
        }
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

    fn pointer_shape(&self, _cx: &View<'_, A>, _at: Point) -> Option<PointerShape> {
        Some(PointerShape::Text)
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

    fn click(&mut self, cx: &mut Cx<'_, A, TextEvent>, _at: Point) {
        if self.suggest.ask.is_some() {
            self.refresh_suggestions(cx);
        }
    }

    fn menu(&self, _cx: &View<'_, A>, _at: Point) -> Vec<MenuItem<A::Msg>> {
        let row = |label, number, hint: &str, enabled| {
            let hint = Some(hint.to_owned());
            MenuItem { hint, enabled, ..MenuItem::own(label, number) }
        };
        let selected = self.edit.selected_text().is_some();
        vec![
            row("cut", CUT, "ctrl+x", selected),
            row("copy", COPY, "ctrl+c", selected),
            row("paste", PASTE, "ctrl+v", true),
            row("select all", SELECT_ALL, "ctrl+a", !self.edit.text().is_empty()),
        ]
    }

    fn asked(&mut self, cx: &mut Cx<'_, A, TextEvent>, question: &mut dyn Any) -> bool {
        if let Some(&MenuPicked(row)) = question.downcast_ref() {
            self.edit_menu_picked(cx, row);
            return true;
        }
        if question.is::<FocusHeld>() {
            self.sync_suggestions(cx);
            return true;
        }
        match question.downcast_ref::<Ask>() {
            Some(&Ask::Move(by)) => {
                self.suggest.move_highlight(by);
                self.sync_suggestions(cx);
            }
            Some(&Ask::Accept { index, submit }) => self.accept(cx, index, submit),
            Some(Ask::Close) => self.close_suggestions(cx),
            None => return false,
        }
        true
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
        let state = PartState { focus: focused, hover: cx.hovered(), ..Default::default() };
        canvas.part(Part::Field(bg), canvas.bounds(), state);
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
        canvas.scrolls(Rect::new(1, 0, width, height), top as i32);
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
