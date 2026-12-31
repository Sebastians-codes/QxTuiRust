//! A one-line question over the screen: a commit message, a new name.

use crate::Rect;
use crate::core::WidgetId;
use crate::core::canvas::{Canvas, TITLE};
use crate::core::{App, Cx, Flags, Id, Overlay, OverlayKind, View, Widget};
use crate::terminal::{Key, KeyEvent};
use crate::widgets::{TextEvent, TextField, card, extent};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptEvent {
    /// The text is now this, as it is typed.
    Changed(String),
    /// Enter, with more than blanks typed or where the prompt [may be
    /// empty](Prompt::may_be_empty); it has closed.
    Submitted(String),
    /// The prompt is gone and nothing was submitted: Esc, an empty Enter where that is no
    /// answer, or closed from outside. Whoever asked always hears back.
    Cancelled,
}

/// A text field in a box with a title, opened with [`Ui::open`](crate::core::Ui::open). Enter
/// submits, Esc cancels; both close it.
pub struct Prompt {
    pub title: String,
    /// The field until it is on screen.
    new: Option<TextField>,
    field: Option<Id<TextField>>,
    may_be_empty: bool,
    answered: bool,
}

impl Prompt {
    pub fn new(title: impl Into<String>, placeholder: impl Into<String>) -> Self {
        let field = TextField::new().placeholder(placeholder);
        Self {
            title: title.into(),
            new: Some(field),
            field: None,
            may_be_empty: false,
            answered: false,
        }
    }

    /// Typing shows as dots: a password or a passphrase.
    pub fn secret(mut self) -> Self {
        self.new = self.new.map(|field| field.mask('•'));
        self
    }

    /// The text it opens with, the cursor at its end: the name being changed, for a rename.
    pub fn text(mut self, text: &str) -> Self {
        if let Some(field) = &mut self.new {
            field.set_text(text);
        }
        self
    }

    /// Enter with nothing typed is an answer too: for a text that can be taken away, such as
    /// a name of one's own in place of the usual one.
    pub fn may_be_empty(mut self) -> Self {
        self.may_be_empty = true;
        self
    }

    /// Its field, once it is on screen.
    pub fn field(&self) -> Option<Id<TextField>> {
        self.field
    }

    fn box_in(&self, screen: Rect, at_top: bool, original: bool) -> Rect {
        let title = extent(&self.title, original);
        let w = (screen.w - 8).min(title.saturating_add(10).max(40));
        // a blank row above the field and below it, as in the other dialogs
        let h = if original { 3 } else { 5 };
        let y = if at_top { 0 } else { screen.h / 2 - if original { 2 } else { 3 } };
        Rect::new((screen.w - w) / 2, y, w, h)
    }

    /// Enter: closes, having said what was typed if that is an answer.
    fn submit<A: App>(&mut self, cx: &mut Cx<'_, A, PromptEvent>, text: String) {
        let me = cx.ui.me();
        if self.may_be_empty || !text.trim().is_empty() {
            self.answered = true;
            cx.ui.emit(PromptEvent::Submitted(text));
        }
        cx.ui.close(me);
    }
}

impl<A: App> Widget<A> for Prompt {
    type Event = PromptEvent;

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn overlay(&self) -> Overlay {
        Overlay { kind: OverlayKind::Modal, ..Overlay::default() }
    }

    fn overlay_box(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        Some(self.box_in(screen, cx.overlays_at_top(), cx.original_look()))
    }

    fn body_rect(&self, cx: &View<'_, A>, screen: Rect) -> Option<Rect> {
        let original = cx.original_look();
        let b = self.box_in(screen, cx.overlays_at_top(), original);
        Some(Rect::new(b.x + 2, b.y + if original { 1 } else { 2 }, b.w - 4, 1))
    }

    fn hit_test(&self, cx: &View<'_, A>, x: i32, y: i32) -> bool {
        self.box_in(cx.rect(), cx.overlays_at_top(), cx.original_look()).contains(x, y)
    }

    fn mounted(&mut self, cx: &mut Cx<'_, A, PromptEvent>) {
        self.answered = false;
        if let Some(mut field) = self.new.take() {
            field.keep_focus_on_submit = true;
            let me = cx.ui.me();
            self.field = Some(cx.ui.add(me, field));
        }
        if let Some(field) = self.field {
            cx.ui.focus(field);
        }
    }

    fn detached(&mut self, cx: &mut Cx<'_, A, PromptEvent>) {
        if !self.answered {
            cx.ui.emit(PromptEvent::Cancelled);
        }
    }

    fn key(&mut self, cx: &mut Cx<'_, A, PromptEvent>, key: &KeyEvent) -> bool {
        match key.key {
            Key::Escape => {
                let me = cx.ui.me();
                cx.ui.close(me);
                true
            }
            // the focus is elsewhere: the field would have taken it
            Key::Enter => {
                let field = self.field.and_then(|id| cx.ui.get(id));
                let text = field.map(|field| field.text().to_owned()).unwrap_or_default();
                self.submit(cx, text);
                true
            }
            _ => false,
        }
    }

    fn child(
        &mut self,
        cx: &mut Cx<'_, A, PromptEvent>,
        _from: WidgetId,
        event: &dyn std::any::Any,
    ) -> bool {
        match event.downcast_ref::<TextEvent>() {
            Some(TextEvent::Changed(text)) => cx.ui.emit(PromptEvent::Changed(text.clone())),
            Some(TextEvent::Submitted(text)) => self.submit(cx, text.clone()),
            None => return false,
        }
        true
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let b = self.box_in(cx.rect(), cx.overlays_at_top(), cx.original_look());
        let border = canvas.theme().border;
        // over what is typed: the field has a column of its own before that
        card(canvas, b, (&self.title, TITLE + 1), border);
    }
}
