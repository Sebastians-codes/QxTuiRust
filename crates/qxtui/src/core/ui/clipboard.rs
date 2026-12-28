//! The clipboard, each `Ui`'s own: copied to with OSC 52 until the host gives another way.

use super::*;

type Write = Box<dyn FnMut(&str)>;
type Read = Box<dyn FnMut() -> Option<String>>;

#[derive(Default)]
pub(super) struct Clipboard {
    write: Option<Write>,
    read: Option<Read>,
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

    /// Puts `text` on the clipboard; an empty one leaves it as it is.
    pub fn copy(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match &mut self.clipboard.write {
            Some(write) => write(text),
            None => osc52(&mut self.clipboard.control, text.as_bytes()),
        }
    }

    /// The clipboard's text, if it can be read.
    pub fn read_clipboard(&mut self) -> Option<String> {
        self.clipboard.read.as_mut().and_then(|read| read())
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

/// The "set clipboard" sequence, `bytes` in base64.
fn osc52(out: &mut Vec<u8>, bytes: &[u8]) {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.extend_from_slice(b"\x1b]52;c;");
    for chunk in bytes.chunks(3) {
        let mut three = [0; 3];
        three[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        // n bytes make n + 1 digits, the rest of the four is padding
        for digit in 0..4 {
            out.push(if digit <= chunk.len() {
                DIGITS[(bits >> (18 - 6 * digit)) as usize & 63]
            } else {
                b'='
            });
        }
    }
    out.push(0x07);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_text_goes_out_in_base64() {
        for (text, coded) in [("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj"), ("é>?", "w6k+Pw==")]
        {
            let mut out = Vec::new();
            osc52(&mut out, text.as_bytes());
            assert_eq!(out, format!("\x1b]52;c;{coded}\x07").as_bytes());
        }
    }
}
