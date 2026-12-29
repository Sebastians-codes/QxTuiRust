//! One line of text.

use std::cell::RefCell;
use std::fmt;

use crate::core::canvas::Canvas;
use crate::core::theme::ThemeRole;
use crate::core::{App, Flags, Styled, View, Widget};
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

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn measure(&mut self, _cx: &View<'_, A>, _room: Size) -> Size {
        self.look.size(&self.text)
    }

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        self.look.paint(&self.text, canvas);
    }
}

/// `starts_with` without the call for the few bytes of a usual label.
#[inline]
fn starts(all: &[u8], head: &[u8]) -> bool {
    let n = head.len();
    if n > all.len() {
        return false;
    }
    let all = &all[..n];
    let word = |s: &[u8], at: usize| u32::from_le_bytes(s[at..at + 4].try_into().unwrap());
    match n {
        0 => true,
        1..4 => all[0] == head[0] && all[n / 2] == head[n / 2] && all[n - 1] == head[n - 1],
        4..=8 => word(all, 0) == word(head, 0) && word(all, n - 4) == word(head, n - 4),
        _ => all == head,
    }
}

/// Where a [`LiveLabel`] has its text written; `write!` works on it too.
///
/// It holds the text of last time and compares what comes against it, which costs far less
/// than writing a second copy and reading that back.
pub struct LabelText<'a> {
    text: &'a mut String,
    /// How much of the old text has come again.
    same: usize,
    changed: bool,
}

impl LabelText<'_> {
    // out of line it is most of what a steady label costs
    #[inline]
    pub fn push_str(&mut self, more: &str) {
        if !self.changed {
            if starts(&self.text.as_bytes()[self.same..], more.as_bytes()) {
                self.same += more.len();
                return;
            }
            // what matched so far was whole strings, so this is between two chars
            self.text.truncate(self.same);
            self.changed = true;
        }
        self.text.push_str(more);
    }

    pub fn push(&mut self, c: char) {
        self.push_str(c.encode_utf8(&mut [0; 4]));
    }

    /// Whether it now reads differently.
    fn finish(self) -> bool {
        if !self.changed && self.same < self.text.len() {
            self.text.truncate(self.same);
            return true;
        }
        self.changed
    }
}

impl fmt::Write for LabelText<'_> {
    fn write_str(&mut self, more: &str) -> fmt::Result {
        self.push_str(more);
        Ok(())
    }
}

/// A line of text read from the app, painted again when it reads differently.
pub struct LiveLabel<F> {
    write: F,
    read: RefCell<Read>,
    pub look: LabelLook,
}

/// What was last read.
#[derive(Default)]
pub(super) struct Read {
    text: String,
    version: u64,
}

impl Read {
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Has `write` say what it reads now; answers a number that changes when that does.
    pub(super) fn refresh(&mut self, write: impl FnOnce(&mut LabelText<'_>)) -> u64 {
        let mut out = LabelText { text: &mut self.text, same: 0, changed: false };
        write(&mut out);
        if out.finish() {
            self.version += 1;
        }
        self.version
    }
}

impl<F> LiveLabel<F> {
    /// `write` says what the label reads now, piece by piece; reading it takes no memory of
    /// its own.
    pub fn new<A>(write: F) -> Self
    where
        F: Fn(&A, &mut LabelText<'_>),
    {
        Self { write, read: RefCell::default(), look: LabelLook::default() }
    }

    look_setters!();

    fn refresh<A>(&self, app: &A) -> u64
    where
        F: Fn(&A, &mut LabelText<'_>),
    {
        self.read.borrow_mut().refresh(|out| (self.write)(app, out))
    }
}

impl<F> Styled for LiveLabel<F> {}

impl<A: App, F: Fn(&A, &mut LabelText<'_>) + 'static> Widget<A> for LiveLabel<F> {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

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

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::{LiveLabel, starts};

    #[test]
    fn a_live_label_counts_a_version_only_when_it_reads_differently() {
        let label = LiveLabel::new(|parts: &Vec<&'static str>, out| {
            for part in parts {
                out.push_str(part);
            }
        });
        // the text, and whether it is news
        let read = |parts: &[&'static str]| {
            let before = label.read.borrow().version;
            let after = label.refresh(&parts.to_vec());
            (label.read.borrow().text.clone(), after != before)
        };
        let check = |parts: &[&'static str], text: &str, news| {
            assert_eq!(read(parts), (text.to_string(), news), "{parts:?}");
        };
        check(&[], "", false);
        check(&["ab", "cd"], "abcd", true);
        check(&["ab", "cd"], "abcd", false);
        // the same text in other pieces
        check(&["abcd"], "abcd", false);
        // shorter, longer, other in the middle, other from the start
        check(&["ab"], "ab", true);
        check(&["ab", "é"], "abé", true);
        check(&["ab", "è", "f"], "abèf", true);
        check(&["x"], "x", true);
        check(&[], "", true);
    }

    #[test]
    fn a_live_label_can_be_written_with_write() {
        let label = LiveLabel::new(|n: &i32, out| {
            let _ = write!(out, "{n} items");
            out.push('.');
        });
        assert_eq!(label.refresh(&3), 1);
        assert_eq!(label.refresh(&3), 1);
        assert_eq!(label.refresh(&12), 2);
        assert_eq!(label.read.borrow().text, "12 items.");
    }

    #[test]
    fn the_short_compare_answers_as_starts_with_does() {
        let all: Vec<u8> = (1..=20).collect();
        for n in 0..=all.len() {
            for head in 0..=all.len() {
                // the text itself, and with each byte in turn changed
                for wrong in 0..=head {
                    let mut part = all[..head].to_vec();
                    if wrong < head {
                        part[wrong] ^= 0x80;
                    }
                    let all = &all[..n];
                    assert_eq!(starts(all, &part), all.starts_with(&part), "{n} {head} {wrong}");
                }
            }
        }
    }
}
