//! The clipboard, each `Ui`'s own: OSC 52 and, on a local terminal, the system's tools, until
//! the host gives another way.

use std::borrow::Cow;

use super::*;
use crate::core::clipboard::{System, osc52};
use crate::render::grapheme;

type Write = Box<dyn FnMut(&str)>;
type Read = Box<dyn FnMut() -> Option<String>>;

#[derive(Default)]
pub(super) struct Clipboard {
    write: Option<Write>,
    read: Option<Read>,
    pub(super) system: Option<System>,
    /// The host has said which system clipboard, so connecting looks for none.
    chosen: bool,
    /// What the next frame sends the terminal ahead of its cells.
    pub(super) control: Vec<u8>,
}

impl<A: App> Ui<A> {
    /// Where copied text goes and pasted text comes from: a host with a clipboard of its own.
    pub fn set_clipboard(
        &mut self,
        write: impl FnMut(&str) + 'static,
        read: impl FnMut() -> Option<String> + 'static,
    ) {
        self.clipboard.write = Some(Box::new(write));
        self.clipboard.read = Some(Box::new(read));
    }

    /// The system clipboard to reach by its tools, beside OSC 52; `None` for OSC 52 alone.
    /// Unless this is called, [`Ui::connect`] finds it for a local terminal and drops it for any
    /// other. A host's own clipboard comes first.
    pub fn set_system_clipboard(&mut self, system: Option<System>) {
        self.clipboard.system = system;
        self.clipboard.chosen = true;
    }

    pub(super) fn find_clipboard(&mut self, local: bool) {
        if self.clipboard.chosen {
            return;
        }
        if !local {
            self.clipboard.system = None;
        } else if self.clipboard.system.is_none() {
            self.clipboard.system = Some(System::from_env());
        }
    }

    /// Puts `text` on the clipboard and says so in a toast; an empty one leaves it as it is.
    pub fn copy(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.copy_silently(text);
        // characters as a person counts them, or as the original does
        let copied = match self.store.original_look {
            true => text.encode_utf16().count(),
            false => grapheme::count(text),
        };
        self.toast(match copied {
            1 => "copied 1 character".to_owned(),
            _ => format!("copied {copied} characters"),
        });
    }

    /// [`Ui::copy`] without a word, for what shows by itself, as a cut does.
    pub fn copy_silently(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(write) = &mut self.clipboard.write {
            write(text);
            return;
        }
        osc52(&mut self.clipboard.control, text.as_bytes());
        if let Some(system) = &mut self.clipboard.system {
            system.copy(text);
        }
    }

    /// The clipboard's text, if it can be read. A system tool is waited for, so ask on a key
    /// press, not each frame.
    pub fn read_clipboard(&mut self) -> Option<String> {
        match &mut self.clipboard.read {
            Some(read) => read(),
            None => self.clipboard.system.as_ref()?.read(),
        }
    }

    /// Copies what `id` has selected; `false` when that is nothing.
    pub(super) fn copy_selection(&mut self, app: &A, id: WidgetId) -> bool {
        let Some(index) = self.store.find(id) else { return false };
        let Some(widget) = self.store.slots[index].widget.as_deref() else { return false };
        let view = self.view_of(app, index as u32, self.timers.clock.now());
        let text = widget.selected_text(&view).filter(|text| !text.is_empty());
        let Some(text) = text.map(Cow::into_owned) else { return false };
        self.copy(&text);
        true
    }
}
