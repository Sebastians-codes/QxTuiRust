//! The clipboard, each `Ui`'s own: OSC 52 and, on a local terminal, the system's tools, until
//! the host gives another way.

use super::*;
use crate::core::clipboard::{System, osc52};

type Write = Box<dyn FnMut(&str)>;
type Read = Box<dyn FnMut() -> Option<String>>;

#[derive(Default)]
pub(super) struct Clipboard {
    write: Option<Write>,
    read: Option<Read>,
    system: Option<System>,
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
    /// [`Ui::connect`] sets it for a local terminal. A host's own clipboard comes first.
    pub fn set_system_clipboard(&mut self, system: Option<System>) {
        self.clipboard.system = system;
    }

    pub(super) fn find_clipboard(&mut self, local: bool) {
        if local && self.clipboard.system.is_none() {
            self.clipboard.system = Some(System::from_env());
        }
    }

    /// Puts `text` on the clipboard; an empty one leaves it as it is.
    pub fn copy(&mut self, text: &str) {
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
    pub(super) fn copy_selection(&mut self, id: WidgetId) -> bool {
        let widget = self.store.find(id).and_then(|i| self.store.slots[i].widget.as_deref());
        let text = widget.and_then(|w| w.selected_text()).filter(|text| !text.is_empty());
        let Some(text) = text.map(str::to_owned) else { return false };
        self.copy(&text);
        true
    }
}
