//! One line of text.

use std::cell::RefCell;

use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Styled, View, Widget};
use crate::render::{TextStyle, width};
use crate::{Color, Size};

/// How a label looks, apart from what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelLook {
    pub fg: ThemeRole,
    /// The terminal's own background when `None`.
    pub bg: Option<ThemeRole>,
    /// Empty columns on each side of the text, so it never touches a frame; 0 inside a
    /// container that pads its children itself.
    pub inset: i32,
}

impl Default for LabelLook {
    fn default() -> Self {
        Self { fg: ThemeRole::Text, bg: None, inset: 1 }
    }
}

impl LabelLook {
    fn size(self, text: &str) -> Size {
        Size::new(width::of_text(text).saturating_add(self.inset.saturating_mul(2)), 1)
    }

    fn paint(self, text: &str, canvas: &mut Canvas<'_>) {
        let bg = self.bg.map_or(Color::DEFAULT, |role| canvas.color(role));
        let style = TextStyle { fg: canvas.color(self.fg), bg, bold: false };
        // blank the whole rect: a shorter text must not leave the end of the longer one
        canvas.fill(bg);
        let room = canvas.width().saturating_sub(self.inset.saturating_mul(2));
        canvas.text_fit(self.inset, 0, room, text, style);
    }
}

macro_rules! look_setters {
    () => {
        pub fn fg(mut self, role: ThemeRole) -> Self {
            self.look.fg = role;
            self
        }

        pub fn bg(mut self, role: ThemeRole) -> Self {
            self.look.bg = Some(role);
            self
        }

        pub fn inset(mut self, columns: i32) -> Self {
            self.look.inset = columns;
            self
        }
    };
}

/// A line of text the widget keeps; see [`LiveLabel`] for one read from the app.
#[derive(Clone, Debug, Default)]
pub struct Label {
    text: String,
    pub look: LabelLook,
}

impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), look: LabelLook::default() }
    }

    look_setters!();

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Takes a new text. The layout is not asked again: a label given its own size by its
    /// text needs [`crate::core::Ui::request_layout`] for that.
    pub fn set_text(&mut self, text: &str) {
        self.text.clear();
        self.text.push_str(text);
    }
}

impl Styled for Label {}

impl<A: App> Widget<A> for Label {
    type Event = ();

    fn measure(&mut self, _cx: &View<'_, A>, _room: Size) -> Size {
        self.look.size(&self.text)
    }

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        self.look.paint(&self.text, canvas);
    }
}

/// A line of text read from the app, painted again when it reads differently.
pub struct LiveLabel<F> {
    write: F,
    /// What was last read, and a second string to read into.
    read: RefCell<Read>,
    pub look: LabelLook,
}

#[derive(Default)]
struct Read {
    text: String,
    next: String,
    version: u64,
}

impl<F> LiveLabel<F> {
    /// `write` puts the text into the empty string it is given, so reading it takes no memory
    /// of its own.
    pub fn new<A>(write: F) -> Self
    where
        F: Fn(&A, &mut String),
    {
        Self { write, read: RefCell::default(), look: LabelLook::default() }
    }

    look_setters!();

    fn refresh<A>(&self, app: &A) -> u64
    where
        F: Fn(&A, &mut String),
    {
        let read = &mut *self.read.borrow_mut();
        read.next.clear();
        (self.write)(app, &mut read.next);
        if read.next != read.text {
            std::mem::swap(&mut read.next, &mut read.text);
            read.version += 1;
        }
        read.version
    }
}

impl<F> Styled for LiveLabel<F> {}

impl<A: App, F: Fn(&A, &mut String) + 'static> Widget<A> for LiveLabel<F> {
    type Event = ();

    fn measure(&mut self, cx: &View<'_, A>, _room: Size) -> Size {
        self.refresh(cx.app);
        self.look.size(&self.read.get_mut().text)
    }

    fn watch(&self, cx: &View<'_, A>) -> u64 {
        self.refresh(cx.app)
    }

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        self.refresh(cx.app);
        self.look.paint(&self.read.get_mut().text, canvas);
    }
}
