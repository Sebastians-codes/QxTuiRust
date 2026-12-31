//! A floating list to pick one line of, with a search if wanted.

use std::cell::Cell as Kept;

use crate::Point;
use crate::Rect;
use crate::anim::Eased;
use crate::core::canvas::{Canvas, Part, PartState, TITLE};
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{App, Cx, Flags, Overlay, OverlayKind, View, Widget};
use crate::render::{TextStyle, grapheme, text, width};
use crate::terminal::PointerShape;
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::line_edit::{Edit, LineEdit};
use crate::widgets::{card, extent};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerEvent {
    /// Enter, or a click, on a line: its row among the lines shown, its index in the items,
    /// and the query then.
    Picked { row: usize, item: usize, query: String },
    /// Enter with no line to pick, on a [`Picker::creates`] one: the query, without the
    /// blanks around it.
    Created(String),
    /// A key a [`Picker::commands`] one has no use for itself: any letter where there is no
    /// search, a control character where there is one. With the row the cursor is on.
    Key { ch: char, row: usize, query: String },
}

/// Which items a query shows, in the order shown: their indices, pushed to the empty `Vec`.
type Search = Box<dyn FnMut(&str, &[String], &mut Vec<u32>)>;

/// A list opened with [`Ui::open`](crate::core::Ui::open). The arrows, Ctrl+J and Ctrl+K or
/// the pointer move the cursor, Enter and a click pick, Esc or a press beside it closes. It
/// takes every key while open. A pick closes it, unless [`Picker::stays_open`].
///
/// With [`Picker::search`] a query line stands above the list and typing edits it.
pub struct Picker {
    pub title: String,
    /// Enter with no line to pick says [`PickerEvent::Created`].
    pub creates: bool,
    /// Says [`PickerEvent::Key`].
    pub commands: bool,
    /// A pick leaves the list up, for the app to close when it likes.
    pub stays_open: bool,
    items: Vec<String>,
    /// What stands at the right of each item's line, by index in `items`; may be shorter.
    hints: Vec<String>,
    search: Option<Search>,
    /// Indices into `items`, the lines there are now.
    shown: Vec<u32>,
    query: LineEdit,
    /// The query's line as last painted, from the widget's top left.
    field: Rect,
    cursor: usize,
    /// The first line in sight.
    top: usize,
    /// The original look, as of the last frame.
    original: bool,
    /// The widest line shown, for the screen's width it was measured for.
    widest: Kept<Option<(i32, i32)>>,
    /// The box glides to its new size as lines come and go.
    width: Eased,
    height: Eased,
}

/// The keys of [`Widget::animate`].
const WIDTH: u32 = 0;
const HEIGHT: u32 = 1;

impl Picker {
    pub fn new(title: impl Into<String>, items: Vec<String>) -> Self {
        let mut picker = Self {
            title: title.into(),
            creates: false,
            commands: false,
            stays_open: false,
            items,
            hints: Vec::new(),
            search: None,
            shown: Vec::new(),
            query: LineEdit::default(),
            field: Rect::default(),
            cursor: 0,
            top: 0,
            original: false,
            widest: Kept::new(None),
            width: Eased::default(),
            height: Eased::default(),
        };
        picker.refilter();
        picker
    }

    /// Has a query line: `search` says which items a query shows. It is asked when the query
    /// or the items change, for the empty query too.
    pub fn search(mut self, search: impl FnMut(&str, &[String], &mut Vec<u32>) + 'static) -> Self {
        self.search = Some(Box::new(search));
        self.refilter();
        self
    }

    pub fn creates(mut self) -> Self {
        self.creates = true;
        self
    }

    pub fn commands(mut self) -> Self {
        self.commands = true;
        self
    }

    pub fn stays_open(mut self) -> Self {
        self.stays_open = true;
        self
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// What stands at the right of each item's line, in the dim colour: the key that does the
    /// same, say. Of `items`, in their order; a search does not look through them.
    pub fn hints(mut self, hints: Vec<String>) -> Self {
        self.set_hints(hints);
        self
    }

    /// As [`Picker::hints`], for an open one, like [`Picker::set_items`].
    pub fn set_hints(&mut self, hints: Vec<String>) {
        self.hints = hints;
        self.widest.set(None);
    }

    /// The columns a hint takes beside its line, with the gap before it.
    fn hinted(&self, item: usize) -> i32 {
        match self.hints.get(item) {
            Some(hint) if !hint.is_empty() => width::of_text(hint).saturating_add(2),
            _ => 0,
        }
    }

    /// Replaces the items of an open picker, as a refresh in the background does. Reach it
    /// with [`Ui::with`](crate::core::Ui::with) or `get_mut`, which paint it again.
    pub fn set_items(&mut self, items: Vec<String>) {
        self.items = items;
        self.refilter();
    }

    pub fn query(&self) -> &str {
        self.query.text()
    }

    /// Puts the cursor on a line of those shown: a pick by the pointer leaves it where it was,
    /// which a list that stays open may not want.
    pub fn set_cursor(&mut self, row: usize) {
        self.cursor = row.min(self.shown.len().saturating_sub(1));
    }

    /// The row the cursor is on among the lines shown.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The indices of the items shown.
    pub fn shown(&self) -> &[u32] {
        &self.shown
    }

    fn refilter(&mut self) {
        self.shown.clear();
        match &mut self.search {
            Some(search) => {
                search(self.query.text(), &self.items, &mut self.shown);
                let items = self.items.len();
                self.shown.retain(|&i| (i as usize) < items);
            }
            None => self.shown.extend(0..u32::try_from(self.items.len()).unwrap_or(u32::MAX)),
        }
        // fewer lines than before: the original leaves the cursor past the last one
        if !self.original {
            self.cursor = self.cursor.min(self.shown.len().saturating_sub(1));
        }
        self.widest.set(None);
    }

    fn line(&self, row: usize) -> &str {
        &self.items[self.shown[row] as usize]
    }

    /// The rows of the box that are not lines: its border, the query, and the blank rows
    /// around them.
    fn chrome(&self, original: bool) -> i32 {
        let search = i32::from(self.search.is_some());
        if original { 2 + search } else { 4 + 2 * search }
    }

    /// From the box's top to its first line.
    fn head(&self, original: bool) -> i32 {
        let search = i32::from(self.search.is_some());
        if original { 1 + search } else { 2 + 2 * search }
    }

    /// The size its lines ask for.
    fn wanted(&self, screen: Rect, at_top: bool, original: bool) -> (i32, i32) {
        let widest = match self.widest.get() {
            Some((cap, widest)) if cap == screen.w => widest,
            _ => {
                let mut widest = 0;
                for &i in &self.shown {
                    let line = extent(&self.items[i as usize], original);
                    widest = widest.max(line.saturating_add(self.hinted(i as usize)));
                    // the box gets no wider than the screen
                    if widest >= screen.w {
                        break;
                    }
                }
                self.widest.set(Some((screen.w, widest)));
                widest
            }
        };
        let w = extent(&self.title, original)
            .saturating_add(6)
            .max(widest.saturating_add(4))
            .max(12)
            .min(screen.w - 4);
        let lines = i32::try_from(self.shown.len()).unwrap_or(i32::MAX);
        let chrome = self.chrome(original);
        let mut room = if at_top { screen.h.max(5) } else { (screen.h - 6).max(5) };
        // the blank rows must not leave a low screen without lines: there the box comes nearer
        // its edges
        if !at_top && !original {
            room = room.max((screen.h - 2).min(chrome + 5));
        }
        let h = lines.saturating_add(chrome).min(room);
        (w, h)
    }

    /// The box as it is now, on its way to the size wanted. A host that sizes itself to the
    /// box, with the overlays at the top, gets that size at once.
    fn box_in(&self, screen: Rect, at_top: bool, original: bool) -> Rect {
        let (mut w, mut h) = self.wanted(screen, at_top, original);
        if !at_top {
            w = self.width.now().unwrap_or(w);
            h = self.height.now().unwrap_or(h);
        }
        let y = if at_top { 0 } else { (screen.h - h) / 2 };
        Rect::new((screen.w - w) / 2, y, w, h)
    }

    /// The box, from a handler.
    fn boxed<A: App>(&self, cx: &Cx<'_, A, PickerEvent>) -> Rect {
        let (size, settings) = (cx.ui.size(), cx.ui.overlay_settings());
        let screen = Rect::new(0, 0, size.w, size.h);
        self.box_in(screen, settings.at_top, settings.original_look)
    }

    fn step<A: App>(&mut self, cx: &mut Cx<'_, A, PickerEvent>, down: bool) {
        let n = self.shown.len();
        if n > 0 {
            self.cursor = (self.cursor + if down { 1 } else { n - 1 }) % n;
        }
        cx.ui.repaint();
    }

    fn pick<A: App>(&self, cx: &mut Cx<'_, A, PickerEvent>, row: usize) {
        let item = self.shown[row] as usize;
        let query = self.query.text().to_owned();
        self.answer(cx, PickerEvent::Picked { row, item, query });
    }

    /// Says a pick. Whoever hears it finds the list gone and the focus back.
    fn answer<A: App>(&self, cx: &mut Cx<'_, A, PickerEvent>, event: PickerEvent) {
        let me = cx.ui.me();
        cx.ui.emit(event);
        if !self.stays_open {
            cx.ui.close(me);
        }
    }

    /// The query is not what it was.
    fn searched<A: App>(&mut self, cx: &mut Cx<'_, A, PickerEvent>) {
        self.cursor = 0;
        self.refilter();
        cx.ui.repaint();
    }

    /// One key's character. Not `insert`, which drops a blank at the end: the space between
    /// two words is typed before the second.
    fn typed<A: App>(&mut self, cx: &mut Cx<'_, A, PickerEvent>, key: KeyEvent) {
        self.query.key(&key, i32::MAX);
        self.searched(cx);
    }

    /// Pasted text joins the query on one line; `false` without a search to paste into.
    fn paste_in<A: App>(&mut self, cx: &mut Cx<'_, A, PickerEvent>, pasted: &str) -> bool {
        if self.search.is_none() {
            return false;
        }
        let mut line = String::new();
        for part in pasted.split(['\r', '\n', '\t']).filter(|part| !part.is_empty()) {
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(part);
        }
        let line = line.trim();
        if !line.is_empty() {
            self.query.insert(line);
            self.searched(cx);
        }
        true
    }

    /// What the query's editing does with a key the list has no use for. Not in the original,
    /// whose query can only be typed at its end.
    fn edit<A: App>(&mut self, cx: &mut Cx<'_, A, PickerEvent>, key: &KeyEvent) {
        match self.query.key(key, i32::MAX) {
            Edit::Changed => self.searched(cx),
            Edit::Cut(text) => {
                cx.ui.copy_silently(&text);
                self.searched(cx);
            }
            Edit::Moved => cx.ui.repaint(),
            _ => {}
        }
    }

    fn paint_query(&mut self, canvas: &mut Canvas<'_>, b: Rect, original: bool) {
        let accent = canvas.color(ThemeRole::Accent);
        if original {
            let y = b.y + 1;
            let panel = canvas.color(ThemeRole::PanelBg);
            let style = TextStyle { fg: accent, bg: panel, bold: false };
            canvas.text(b.x + 1, y, "> ", style);
            let (kept, tail) = text::ellipsized(self.query.text(), b.w - 5);
            canvas.text(b.x + 3, y, kept, style);
            let x = b.x + 3 + width::of_text(kept);
            if !tail.is_empty() {
                canvas.text(x, y, tail, style);
            }
            let typed = extent(self.query.text(), true).min(b.w - 5);
            let caret = TextStyle { fg: canvas.ink_on(accent), bg: accent, bold: false };
            canvas.text(b.x + 3 + typed, y, " ", caret);
            return;
        }
        let y = b.y + 2;
        self.field = Rect::new(b.x + 1, y, b.w - 2, 1);
        let (bg, fg) = (canvas.color(ThemeRole::Field), canvas.color(ThemeRole::Text));
        let title = canvas.color(ThemeRole::Title);
        let state = PartState { focus: true, ..PartState::default() };
        canvas.part(Part::Field(bg), Rect::new(b.x + 1, y, b.w - 2, 1), state);
        canvas.fill_rect(Rect::new(b.x + 1, y, b.w - 2, 1), bg);
        let room = (b.w - 4).max(1);
        let first = self.query.scroll_to_cursor(room);
        let mut canvas = canvas.clipped(Rect::new(b.x + 2, y, room, 1));
        let all = self.query.text();
        canvas.text(b.x + 2, y, &all[first..], TextStyle { fg, bg, bold: false });
        let cursor = self.query.cursor();
        let under = match &all[cursor..] {
            "" => " ",
            rest => &rest[..grapheme::first(rest)],
        };
        let x = b.x + 2 + self.query.columns(first..cursor);
        canvas.text(x, y, under, TextStyle { fg: canvas.ink_on(title), bg: title, bold: true });
    }
}

impl<A: App> Widget<A> for Picker {
    type Event = PickerEvent;

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay {
            kind: OverlayKind::List,
            takes_paste: self.search.is_some(),
            ..Overlay::default()
        }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.box_in(screen, cx.overlays_at_top(), cx.original_look()))
    }

    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        self.box_in(cx.rect(), cx.overlays_at_top(), cx.original_look()).contains(x, y)
    }

    fn prepare(&mut self, cx: &mut Cx<'_, A, PickerEvent>) {
        let (size, settings) = (cx.ui.size(), cx.ui.overlay_settings());
        let screen = Rect::new(0, 0, size.w, size.h);
        let original = settings.original_look;
        self.original = original;
        let (w, mut h) = self.wanted(screen, settings.at_top, original);
        if !settings.at_top {
            cx.ui.follow(WIDTH, &mut self.width, w);
            h = cx.ui.follow(HEIGHT, &mut self.height, h);
        }
        let rows = usize::try_from(h - self.chrome(original)).unwrap_or(0);
        let last = self.shown.len().saturating_sub(rows);
        let lowest = (self.cursor + 1).saturating_sub(rows);
        // the original holds the cursor on the last row in sight; here the list stays put
        // until the cursor leaves it, or a pointer going up the list would scroll it
        self.top = if original { lowest } else { self.top.clamp(lowest, self.cursor.max(lowest)) };
        self.top = self.top.min(last);
    }

    fn animate(&mut self, _cx: &mut Cx<'_, A, PickerEvent>, key: u32, value: f32) {
        let eased = if key == WIDTH { &mut self.width } else { &mut self.height };
        eased.write(value);
    }

    fn key(&mut self, cx: &mut Cx<'_, A, PickerEvent>, key: &KeyEvent) -> bool {
        let n = self.shown.len();
        let original = cx.ui.overlay_settings().original_look;
        let searching = self.search.is_some();
        match key.key {
            Key::Escape => {
                let me = cx.ui.me();
                cx.ui.close(me);
            }
            // Ctrl+K and Ctrl+J move as Up and Down do: letters type into the query, so these
            // keep the hands on the home row
            Key::Up => self.step(cx, false),
            Key::Char if key.ch == '\x0b' => self.step(cx, false),
            Key::Down => self.step(cx, true),
            Key::Enter if key.ch == '\n' => self.step(cx, true),
            Key::Backspace if searching => {
                if !original {
                    self.edit(cx, key);
                } else if !self.query.text().is_empty() {
                    let mut shorter = self.query.text().to_owned();
                    shorter.pop();
                    self.query.set_text(&shorter);
                    self.searched(cx);
                }
            }
            Key::Enter => {
                let typed = self.query.text().trim();
                if n > 0 {
                    self.pick(cx, self.cursor.min(n - 1));
                } else if searching && self.creates && !typed.is_empty() {
                    self.answer(cx, PickerEvent::Created(typed.to_owned()));
                }
            }
            // control characters are commands even while searching
            Key::Char if self.commands && (!searching || key.ch < ' ') => {
                let row = self.cursor.min(n.saturating_sub(1));
                let query = self.query.text().to_owned();
                cx.ui.emit(PickerEvent::Key { ch: key.ch, row, query });
            }
            Key::Space if searching => self.typed(cx, KeyEvent::of(Key::Space)),
            Key::Char
                if searching
                    && (key.ch == '\x16' || key.ctrl && key.ch.eq_ignore_ascii_case(&'v')) =>
            {
                if let Some(pasted) = cx.ui.read_clipboard() {
                    self.paste_in(cx, &pasted);
                }
            }
            Key::Char if searching && key.ch >= ' ' && !key.ctrl => {
                self.typed(cx, KeyEvent::of_char(key.ch));
            }
            _ if searching && !original => self.edit(cx, key),
            _ => {}
        }
        true
    }

    fn paste(&mut self, cx: &mut Cx<'_, A, PickerEvent>, text: &str) -> bool {
        self.paste_in(cx, text)
    }

    fn pointer_shape(&self, cx: &View<'_, A>, at: Point) -> Option<PointerShape> {
        let rect = cx.rect();
        self.field.contains(at.x - rect.x, at.y - rect.y).then_some(PointerShape::Text)
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, PickerEvent>, event: &MouseEvent) -> bool {
        let original = cx.ui.overlay_settings().original_look;
        let b = self.boxed(cx);
        let n = self.shown.len();
        let down = i64::from(event.y) - i64::from(b.y) - i64::from(self.head(original));
        let row = usize::try_from(down).ok().and_then(|down| {
            if original {
                // the original counts rows from the first line, also when scrolled past it
                return (down < n).then_some(down);
            }
            let rows = usize::try_from(b.h - self.chrome(original)).unwrap_or(0);
            let row = self.top + down;
            (b.contains(event.x, event.y) && down < rows && row < n).then_some(row)
        });
        // only a press beside the box is left to what lies there, and closes the picker
        let ours = event.kind != MouseKind::Press || b.contains(event.x, event.y);
        let Some(row) = row else { return ours };
        match event.kind {
            MouseKind::Motion if row != self.cursor => {
                self.cursor = row;
                cx.ui.repaint();
                true
            }
            MouseKind::Release => {
                self.pick(cx, row);
                true
            }
            _ => ours,
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let original = cx.original_look();
        let b = self.box_in(cx.rect(), cx.overlays_at_top(), original);
        let border = canvas.theme().border;
        card(canvas, b, (&self.title, TITLE), border);
        if self.search.is_some() {
            self.paint_query(canvas, b, original);
        }
        let first_line = b.y + self.head(original);
        let rows = usize::try_from(b.h - self.chrome(original)).unwrap_or(0);
        let end = self.shown.len().min(self.top.saturating_add(rows));
        canvas.scrolls(Rect::new(b.x + 1, first_line, b.w - 2, rows as i32), self.top as i32);
        for row in self.top..end {
            let y = first_line + (row - self.top) as i32;
            let current = row == self.cursor;
            let theme = canvas.theme();
            let mut colors = canvas.row_colors(current, theme.text);
            if current && !colors.bar {
                colors.fg = canvas.ink_on(colors.bg);
            }
            // all of them, so that the current one fades into the next
            let state = PartState { current, focus: true, ..PartState::default() };
            canvas.part(Part::Row(colors.bg), Rect::new(b.x + 1, y, b.w - 2, 1), state);
            let style = TextStyle { fg: colors.fg, bg: colors.bg, bold: current };
            let lead = if colors.bar { Theme::ROW_BAR_GLYPH } else { " " };
            // by the widths: what is left of a box off screen is cut from each piece
            canvas.text(b.x + 1, y, lead, style);
            let mut x = b.x + 2;
            let room = b.w - if original { 3 } else { 4 };
            // a box too narrow for both keeps the line
            let item = self.shown[row] as usize;
            let hinted = Some(self.hinted(item)).filter(|&w| w < room).unwrap_or(0);
            let (kept, tail) = text::ellipsized(self.line(row), room - hinted);
            canvas.text(x, y, kept, style);
            x += width::of_text(kept);
            if !tail.is_empty() {
                canvas.text(x, y, tail, style);
                x += 1;
            }
            // the original marks the line's text, here the whole row is the line's
            let until = if original && hinted == 0 { x + 1 } else { b.right() - 1 };
            while x < until {
                canvas.text(x, y, " ", style);
                x += 1;
            }
            if hinted > 0 {
                let hint = &self.hints[item];
                let dim = TextStyle { fg: canvas.color(ThemeRole::Dim), bold: false, ..style };
                let fg = if current { style.fg } else { dim.fg };
                // a blank before the border
                canvas.text(until - 1 - width::of_text(hint), y, hint, TextStyle { fg, ..dim });
            }
        }
    }
}

#[cfg(test)]
mod tests;
