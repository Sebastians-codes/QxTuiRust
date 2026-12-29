//! The completions a text field offers, and the list of them under it.

use std::any::Any;
use std::fmt;

use super::TextField;
use crate::core::canvas::{Canvas, Part, PartState};
use crate::core::{App, Cx, Flags, Overlay, OverlayKind, View, Widget, WidgetId};
use crate::render::text::ellipsized;
use crate::render::{Cell, TextStyle, width};
use crate::terminal::{Key, KeyEvent};
use crate::{Color, Point, Rect};

/// One completion a text field offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// What it puts in the field.
    pub text: String,
    /// How it reads in the list, when not as `text`: a path's completion shown as the folder
    /// name alone.
    pub label: Option<String>,
}

impl Suggestion {
    pub fn labeled(text: impl Into<String>, label: impl Into<String>) -> Self {
        Self { text: text.into(), label: Some(label.into()) }
    }

    fn shown(&self) -> &str {
        self.label.as_deref().unwrap_or(&self.text)
    }
}

impl<T: Into<String>> From<T> for Suggestion {
    fn from(text: T) -> Self {
        Self { text: text.into(), label: None }
    }
}

type Source = Box<dyn FnMut(&dyn Any, &str) -> Vec<Suggestion>>;

/// A field's completions, as they stand.
#[derive(Default)]
pub(super) struct Suggest {
    pub ask: Option<Source>,
    pub items: Vec<Suggestion>,
    pub highlight: Option<usize>,
}

impl Suggest {
    /// Asks for those of `text`, or has none; whether that changed what is shown.
    pub fn refresh(&mut self, app: &dyn Any, text: Option<&str>) -> bool {
        let had = !self.items.is_empty();
        self.items = match (&mut self.ask, text) {
            (Some(ask), Some(text)) => ask(app, text),
            _ => Vec::new(),
        };
        self.highlight = None;
        had || !self.items.is_empty()
    }

    /// The highlight one down (1) or up (-1), round at the ends.
    pub fn move_highlight(&mut self, by: i32) {
        let count = self.items.len();
        if count == 0 {
            return;
        }
        self.highlight = Some(match self.highlight {
            None if by > 0 => 0,
            None => count - 1,
            Some(at) if by > 0 => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
        });
    }
}

impl fmt::Debug for Suggest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { items, highlight, ask: _ } = self;
        f.debug_struct("Suggest").field("items", items).field("highlight", highlight).finish()
    }
}

/// What the list asks of its field.
pub(super) enum Ask {
    Move(i32),
    Accept { index: usize, submit: bool },
    Close,
}

/// The most suggestions shown at once.
const MAX_ROWS: usize = 8;

/// The list under a field, open while the field has the keyboard and something to offer; as an
/// overlay it has keys before Tab moves the focus, so Tab completes.
#[derive(Debug)]
pub(super) struct SuggestionPopup {
    field: WidgetId,
    /// The first suggestion shown.
    top: usize,
}

impl SuggestionPopup {
    pub fn new(field: WidgetId, top: usize) -> Self {
        Self { field, top }
    }

    pub fn top(&self) -> usize {
        self.top
    }

    /// The field, while it has a list to show.
    fn shown<'a, A: App>(&self, view: &View<'a, A>) -> Option<&'a TextField> {
        let field = view.get(self.field.cast::<TextField>())?;
        let shown = view.has_focus(self.field) && !field.suggestions().is_empty();
        shown.then_some(field)
    }

    /// Under the field, or above it when the screen ends first.
    fn boxed<A: App>(&self, view: &View<'_, A>, field: &TextField, screen: Rect) -> Rect {
        let f = view.rect_of(self.field);
        let items = field.suggestions();
        let rows = items.len().min(MAX_ROWS) as i32;
        let longest = items.iter().map(|item| width::of_text(item.shown()).saturating_add(2));
        let w = longest.fold(f.w, i32::max).min((screen.w - f.x).max(1));
        let y = if f.bottom() + rows <= screen.h { f.bottom() } else { (f.y - rows).max(0) };
        Rect::new(f.x, y, w, rows)
    }

    fn ask<A: App>(&self, cx: &mut Cx<'_, A, ()>, mut ask: Ask) {
        cx.ui.ask(cx.app, self.field, &mut ask);
    }
}

impl<A: App> Widget<A> for SuggestionPopup {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay { kind: OverlayKind::Suggestions, ..Overlay::default() }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.shown(cx).map_or_else(Rect::default, |field| self.boxed(cx, field, screen)))
    }

    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        // its rect is the whole screen
        self.shown(cx).is_some_and(|field| self.boxed(cx, field, cx.rect()).contains(x, y))
    }

    fn key(&mut self, cx: &mut Cx<'_, A, ()>, key: &KeyEvent) -> bool {
        let field = self.field.cast::<TextField>();
        let focused = cx.ui.focused() == Some(self.field);
        let Some(field) = cx.ui.get(field).filter(|f| focused && !f.suggestions().is_empty())
        else {
            return false;
        };
        let highlight = field.highlight();
        match key.key {
            Key::Down => self.ask(cx, Ask::Move(1)),
            Key::Up => self.ask(cx, Ask::Move(-1)),
            Key::Tab => {
                self.ask(cx, Ask::Accept { index: highlight.unwrap_or(0), submit: false });
            }
            Key::Escape => self.ask(cx, Ask::Close),
            // typing, Enter and editing keys are the field's
            _ => return false,
        }
        true
    }

    fn click(&mut self, cx: &mut Cx<'_, A, ()>, at: Point) {
        let screen = cx.ui.rect();
        let me = cx.ui.me();
        let boxed = cx
            .ui
            .view(cx.app, me, |view| self.shown(view).map(|field| self.boxed(view, field, screen)));
        let Some(boxed) = boxed else { return };
        let row = at.y - (boxed.y - screen.y);
        if let Ok(index) = usize::try_from(self.top as i64 + i64::from(row)) {
            self.ask(cx, Ask::Accept { index, submit: true });
        }
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let Some(field) = self.shown(cx) else { return };
        let b = self.boxed(cx, field, cx.rect());
        let items = field.suggestions();
        let rows = b.h.max(0) as usize;
        if let Some(at) = field.highlight() {
            if at < self.top {
                self.top = at;
            } else if at >= self.top + rows {
                self.top = at + 1 - rows;
            }
        }
        self.top = self.top.min(items.len().saturating_sub(rows));
        canvas.scrolls(b, self.top as i32);
        let theme = canvas.theme();
        let (text, accent, panel) = (theme.text, theme.accent, theme.panel_bg);
        for (row, (i, item)) in items.iter().enumerate().skip(self.top).take(rows).enumerate() {
            let y = b.y + row as i32;
            let on = field.highlight() == Some(i);
            // in the graphical look as the rows of every other list
            let colors = canvas.row_colors(on, text);
            let shaped = canvas.has_shapes();
            let bg = match () {
                () if shaped => colors.bg,
                () if on => accent,
                () => panel,
            };
            let state = PartState { current: on, focus: true, ..PartState::default() };
            canvas.part(Part::Row(bg), Rect::new(b.x, y, b.w, 1), state);
            for x in b.x..b.right() {
                if let Some(cell) = canvas.cell(x, y) {
                    *cell = Cell::new(' ', Color::DEFAULT, bg);
                }
            }
            let fg = match () {
                () if !on => text,
                () if shaped => colors.fg,
                () => canvas.ink_on(bg),
            };
            let style = TextStyle { fg, bg, bold: false };
            let (head, tail) = ellipsized(item.shown(), b.w - 2);
            let x = b.x + 1;
            let drawn = canvas.text(x, y, head, style);
            canvas.text(x + drawn, y, tail, style);
        }
    }
}
