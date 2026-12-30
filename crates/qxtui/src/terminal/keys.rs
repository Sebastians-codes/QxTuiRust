//! The incremental input parser: feed it the bytes from the tty, drain keys, mouse events and
//! pastes, and read what the terminal answered to probes.

use super::drops::{self, DropEvent};
use std::collections::VecDeque;
use std::io::BufRead;

use crate::Color;
use crate::terminal::pictures::NAME;
use crate::terminal::{MouseEvent, MouseKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    None,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Delete,
    PageUp,
    PageDown,
    Backspace,
    Tab,
    Enter,
    Space,
    Escape,
    /// Printable: see [`KeyEvent::ch`].
    Char,
    /// Shift+Tab (CSI Z).
    BackTab,
    // the modifier keys themselves: reported only with key releases
    Shift,
    Ctrl,
    Alt,
    Insert,
    // function keys: SS3 P..S, CSI 11..24 ~, with modifiers as CSI 1 ; m P / CSI n ; m ~
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

/// What happened to a key. Repeat and release come only from terminals that report them;
/// everywhere else every key is a press, and auto-repeat is more presses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyKind {
    #[default]
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    /// What the key types; '\0' for keys that type nothing.
    pub ch: char,
    // held with it: known only for keys a terminal reports with their modifiers
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub kind: KeyKind,
    /// The key's unshifted character on the keyboard layout ('1' for '!', 'c' for Ctrl+C),
    /// when the terminal says; '\0' otherwise. It names the physical key, so a release matches
    /// its press even when Shift went up first.
    pub base: char,
}

impl KeyEvent {
    pub const fn of(key: Key) -> Self {
        Self {
            key,
            ch: '\0',
            shift: false,
            ctrl: false,
            alt: false,
            kind: KeyKind::Press,
            base: '\0',
        }
    }

    pub const fn of_char(ch: char) -> Self {
        Self { ch, ..Self::of(Key::Char) }
    }

    /// Ctrl with `letter`, however the terminal reports it: as the control character, or as
    /// the letter with Ctrl held.
    pub fn is_ctrl(self, letter: char) -> bool {
        if self.key != Key::Char || !letter.is_ascii_alphabetic() {
            return false;
        }
        let control = char::from(letter.to_ascii_lowercase() as u8 & 0x1F);
        let same = |c: char| c.eq_ignore_ascii_case(&letter);
        self.ch == control || self.ctrl && (same(self.ch) || same(self.base))
    }

    pub fn is_release(self) -> bool {
        self.kind == KeyKind::Release
    }
}

/// How long a lone Esc waits for the rest of a sequence before it is the Esc key. A sequence
/// split across reads completes in microseconds; counting idle frames instead of time let
/// remainders leak as typed keys.
pub const ESC_SETTLE_MS: u64 = 50;

/// The id the kitty graphics support query uses.
pub const KITTY_QUERY_ID: u32 = 31;

/// The id of the query whether the terminal can read a file of this machine.
pub const KITTY_FILE_QUERY_ID: u32 = 32;

/// An answer of the terminal that is about pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// It took a command for the image `id`, or did not.
    Image { id: u32, ok: bool },
    /// It has the protocol asked for, and this is what it says about it.
    Capability(Vec<u8>),
    /// The answer every terminal gives (device attributes): whatever was asked before it and
    /// has no answer yet gets none.
    Attributes,
}

/// Replies kept for whoever reads them; when nobody does the rest are let go.
const MOST_REPLIES: usize = 256;

/// The longest name a terminal can have here.
const LONGEST_NAME: usize = 96;

const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Esc,
    Csi,
    Ss3,
    Dcs,
    DcsEsc,
    Paste,
    Osc,
    OscEsc,
    /// An OSC string of the drag protocol, longer than the others.
    Drag,
    DragEsc,
}

/// A fixed buffer that drops what doesn't fit: a reply longer than any the parser reads.
#[derive(Debug)]
struct Capped<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Default for Capped<N> {
    fn default() -> Self {
        Self { bytes: [0; N], len: 0 }
    }
}

impl<const N: usize> Capped<N> {
    fn push(&mut self, b: u8) {
        if self.len < N {
            self.bytes[self.len] = b;
            self.len += 1;
        }
    }

    fn clear(&mut self) {
        self.len = 0;
    }

    fn get(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// Handles plain characters, UTF-8, control keys, CSI and SS3 sequences, the kitty keyboard
/// protocol, SGR mouse reports, bracketed paste and the terminal's answers to probes.
///
/// A lone Esc followed by an unrelated byte yields Escape and reads that byte on its own;
/// [`KeyParser::flush`] releases an Esc nothing followed.
///
/// Times are milliseconds on any clock that only goes forward.
#[derive(Debug, Default)]
pub struct KeyParser {
    /// Read Esc followed by a printable character as one Alt+character key (and Esc+DEL as
    /// Alt+Backspace): what terminals send for Alt without the kitty keyboard protocol. Off by
    /// default: a lone Esc then a letter stays two keys.
    pub esc_as_alt: bool,

    state: State,
    esc_since: u64,
    // CSI parameter bytes
    params: Capped<48>,
    // the first numeric parameter
    param0: i32,
    param_done: bool,
    is_mouse: bool,
    intermediate: u8,
    // the body of a DCS or APC string: an answer names a socket by its path
    dcs: Capped<512>,
    apc: bool,
    osc: Capped<128>,
    drag: Vec<u8>,
    drag_parts: drops::Assembler,
    drops: VecDeque<(DropEvent, u64)>,
    paste: Vec<u8>,
    u8_seq: [u8; 4],
    u8_len: usize,
    u8_need: usize,

    keys: VecDeque<KeyEvent>,
    mouse: VecDeque<MouseEvent>,
    // each paste remembers how many mouse events came before it: it is handed out only once
    // they have been, so a pointer report and the paste behind it keep their order
    pastes: VecDeque<(String, u64)>,
    mouse_in: u64,
    mouse_out: u64,

    foreground: Option<Color>,
    background: Option<Color>,
    palette: [Option<Color>; 16],
    color_version: u32,
    keyboard_flags: Option<i32>,
    /// Focus was lost: how many of the keys waiting came before.
    focus_lost: Option<usize>,
    focus_now: Option<bool>,
    terminal_name: Option<String>,
    device_attributes_seen: bool,
    kitty_graphics_reply: Option<bool>,
    replies: VecDeque<Reply>,
    cell_pixels: (i32, i32),
    window_pixels: (i32, i32),
    pixel_mouse: Option<bool>,
    focus_reports: Option<bool>,
    // a cell's pixels, once mouse events are wanted in an app's units (`app_units`)
    app_cell: Option<(i32, i32)>,
    units: Units,
}

/// What the numbers of a mouse report are, at the place reached in the input.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Units {
    #[default]
    Cells,
    Pixels,
    /// The terminal was told to switch and has not said it did: a report could be either.
    Unsure,
    /// As [`Self::Unsure`], told to stop by one that may be another and may not know the
    /// question: its answer to the second device attributes ends it too.
    Leaving,
}

impl KeyParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads bytes that arrived at `now`.
    pub fn feed(&mut self, bytes: &[u8], now: u64) {
        let mut rest = bytes;
        while let Some((&b, tail)) = rest.split_first() {
            if self.state == State::Paste {
                self.pasted(&mut rest);
            } else if self.state == State::Csi && matches!(b, b'0'..=b';') {
                self.parameters(&mut rest);
            } else {
                rest = tail;
                self.byte(b, now);
            }
        }
    }

    /// Takes paste from the front of `rest`, up to the next byte that may end it: one search
    /// for that byte and one copy, however much was pasted.
    fn pasted(&mut self, rest: &mut &[u8]) {
        // reading a slice cannot fail
        _ = rest.read_until(b'~', &mut self.paste);
        if self.paste.ends_with(PASTE_END) {
            let body = &self.paste[..self.paste.len() - PASTE_END.len()];
            self.pastes.push_back((decoded(body), self.mouse_in));
            self.paste.clear();
            self.state = State::Ground;
        }
    }

    /// End of a frame: a lone Esc pending for [`ESC_SETTLE_MS`] is the Esc key, and ends a
    /// DCS, APC or OSC string it arrived in. Any other sequence cut in the middle keeps
    /// waiting: resetting it would leak the rest as typed keys.
    pub fn flush(&mut self, now: u64) {
        if self.has_pending() && now.saturating_sub(self.esc_since) >= ESC_SETTLE_MS {
            self.keys.push_back(KeyEvent::of(Key::Escape));
            self.state = State::Ground;
        }
    }

    /// Whether a lone Esc is waiting.
    pub fn has_pending(&self) -> bool {
        matches!(self.state, State::Esc | State::DcsEsc | State::OscEsc | State::DragEsc)
    }

    pub fn has_keys(&self) -> bool {
        !self.keys.is_empty()
    }

    pub fn read_key(&mut self) -> Option<KeyEvent> {
        let key = self.keys.pop_front()?;
        if let Some(before) = &mut self.focus_lost {
            *before = before.saturating_sub(1);
        }
        Some(key)
    }

    /// From here on a mouse event's `x` and `y` are cells whatever the terminal reports, and
    /// its `px` and `py` are pixels or -1. `cell` is a cell's pixels, 0 by 0 while unknown; a
    /// report in pixels is dropped until it is known.
    pub(crate) fn app_units(&mut self, cell: (i32, i32)) {
        self.app_cell = Some(cell);
    }

    /// Whether the terminal has said it reports pixels.
    pub(crate) fn in_pixels(&self) -> bool {
        self.units == Units::Pixels
    }

    /// Drops mouse reports until the terminal says which units it is in.
    pub(crate) fn mouse_unsure(&mut self) {
        self.units = Units::Unsure;
    }

    /// Whether mouse reports are being dropped for want of an answer.
    pub(crate) fn mouse_is_unsure(&self) -> bool {
        matches!(self.units, Units::Unsure | Units::Leaving)
    }

    /// Stops waiting for the answer and reads cells again. True where the terminal may
    /// still be reporting pixels and has to be told to stop.
    pub(crate) fn give_up_on_units(&mut self) -> bool {
        match std::mem::take(&mut self.units) {
            Units::Unsure => {
                // or it would be switched on again before it has said anything
                self.pixel_mouse = None;
                true
            }
            Units::Leaving => false,
            settled => {
                self.units = settled;
                false
            }
        }
    }

    /// Another terminal is there, which reports cells until it says otherwise. With `leaving`
    /// it was just told to, and may be the one that reported pixels until now.
    pub(crate) fn forget_pixel_mouse(&mut self, leaving: bool) {
        self.units = if leaving { Units::Leaving } else { Units::Cells };
        self.pixel_mouse = None;
        // its cells are its own: nothing is asked of it by the old terminal's
        (self.cell_pixels, self.window_pixels) = ((0, 0), (0, 0));
        if let Some(cell) = &mut self.app_cell {
            *cell = (0, 0);
        }
    }

    pub fn read_mouse(&mut self) -> Option<MouseEvent> {
        let ev = self.mouse.pop_front()?;
        self.mouse_out += 1;
        Some(ev)
    }

    /// The next bracketed paste, once every mouse event that arrived before it has been read:
    /// a drop's pointer report goes before its paste.
    pub fn read_paste(&mut self) -> Option<String> {
        let &(_, after_mouse) = self.pastes.front()?;
        if after_mouse > self.mouse_out {
            return None;
        }
        self.pastes.pop_front().map(|(text, _)| text)
    }

    /// Reads `text` as typed keys: what an unclaimed paste becomes, as if the terminal had not
    /// bracketed it.
    pub fn feed_as_keys(&mut self, text: &str) {
        for b in text.bytes() {
            if b != 0x1b {
                self.ground(b); // a paste never smuggles in escape sequences
            }
        }
    }

    /// The terminal's default foreground (its answer to OSC 10); `None` until it answered.
    pub fn foreground(&self) -> Option<Color> {
        self.foreground
    }

    /// The terminal's default background (OSC 11).
    pub fn background(&self) -> Option<Color> {
        self.background
    }

    /// Palette entries 0-15 (OSC 4), `None` where the terminal has not answered.
    pub fn palette(&self) -> &[Option<Color>; 16] {
        &self.palette
    }

    /// Bumped on every colour answer: an app compares it to see news.
    pub fn color_version(&self) -> u32 {
        self.color_version
    }

    /// The kitty keyboard flags in force (the reply to `CSI ? u`); `None` while the terminal
    /// hasn't answered, or never will: no protocol.
    pub fn keyboard_flags(&self) -> Option<i32> {
        self.keyboard_flags
    }

    /// The latest focus report since the last call, if one came: true for focused.
    pub fn take_focus_change(&mut self) -> Option<bool> {
        self.focus_now.take()
    }

    /// True once after the terminal reported losing focus: keys held then will never report
    /// their release.
    pub fn take_focus_lost(&mut self) -> bool {
        self.focus_lost.take().is_some()
    }

    /// [`Self::take_focus_lost`] once the keys that came before the loss have been read, for
    /// those are let go by it and those after it are not.
    pub fn take_focus_lost_here(&mut self) -> bool {
        self.focus_lost.take_if(|before| *before == 0).is_some()
    }

    /// The terminal's identity from its XTVERSION reply, e.g. "foot 1.14.0".
    pub fn terminal_name(&self) -> Option<&str> {
        self.terminal_name.as_deref()
    }

    /// Set by any primary device attributes reply (DA1). Every terminal answers it, and in
    /// order: sent after another query, its reply means that query has had its answer, or
    /// never will.
    pub fn device_attributes_seen(&self) -> bool {
        self.device_attributes_seen
    }

    /// The reply to the kitty graphics query: true for OK, false for an error.
    pub fn kitty_graphics_reply(&self) -> Option<bool> {
        self.kitty_graphics_reply
    }

    /// The next answer that is about pictures, in the order they came.
    pub fn take_reply(&mut self) -> Option<Reply> {
        self.replies.pop_front()
    }

    pub fn has_replies(&self) -> bool {
        !self.replies.is_empty()
    }

    /// The next thing said of a drag from another program, once every mouse event that
    /// arrived before it has been read.
    pub fn read_drop(&mut self) -> Option<DropEvent> {
        let &(_, after_mouse) = self.drops.front()?;
        if after_mouse > self.mouse_out {
            return None;
        }
        self.drops.pop_front().map(|(event, _)| event)
    }

    fn finish_drag(&mut self) {
        self.state = State::Ground;
        let event = if self.drag.len() <= drops::LONGEST {
            self.drag_parts.read(&self.drag)
        } else {
            Some(DropEvent::Lost)
        };
        if let Some(event) = event {
            drops::queue(&mut self.drops, event, self.mouse_in);
        }
    }

    fn reply(&mut self, reply: Reply) {
        if self.replies.len() < MOST_REPLIES {
            self.replies.push_back(reply);
        }
    }

    /// Forgets the answers to capability probes: the terminal behind the app is another one
    /// now (a reattached session).
    pub fn forget_probes(&mut self) {
        self.device_attributes_seen = false;
        self.kitty_graphics_reply = None;
        self.terminal_name = None;
        self.replies.clear();
    }

    /// Forgets the answer about the keyboard, for another terminal to give its own.
    pub fn forget_keyboard(&mut self) {
        self.keyboard_flags = None;
    }

    /// Cell size in pixels, width and height (reply to CSI 16 t); zeros until it answers.
    pub fn cell_pixels(&self) -> (i32, i32) {
        self.cell_pixels
    }

    /// Window size in pixels, width and height (reply to CSI 14 t). Divided by the columns and
    /// rows it gives the cell size where CSI 16 t goes unanswered (foot).
    pub fn window_pixels(&self) -> (i32, i32) {
        self.window_pixels
    }

    /// Whether the terminal supports SGR-pixels mouse reporting (mode 1016), from its answer to
    /// the mode query. Answering the cell-size query proves nothing: Windows Terminal and VTE
    /// answer it but report the mouse in cells.
    pub fn pixel_mouse_supported(&self) -> Option<bool> {
        self.pixel_mouse
    }

    /// Whether the terminal supports focus reporting (mode 1004). One that never answers stays
    /// `None` and may still send the reports.
    pub fn focus_reports_supported(&self) -> Option<bool> {
        self.focus_reports
    }

    fn byte(&mut self, b: u8, now: u64) {
        match self.state {
            // everything up to ESC [ 201 ~ is text, never keys
            State::Paste => self.pasted(&mut &[b][..]),
            State::Ground => {
                if b == 0x1b {
                    self.esc_since = now;
                }
                self.ground(b);
            }
            State::Esc => self.escaped(b, now),
            State::Csi => self.csi(b),
            State::Dcs => match b {
                0x18 | 0x1a => self.state = State::Ground, // CAN/SUB: the VT standard's abort
                0x1b => self.string_esc(State::DcsEsc, now),
                _ => self.dcs.push(b),
            },
            State::DcsEsc => match b {
                b'\\' => {
                    self.finish_dcs();
                    self.state = State::Ground;
                }
                0x18 | 0x1a => self.state = State::Ground,
                _ => self.cut_off(b, now),
            },
            State::Osc => match b {
                0x07 => {
                    self.finish_osc();
                    self.state = State::Ground;
                }
                0x1b => self.string_esc(State::OscEsc, now),
                0x18 | 0x1a => self.state = State::Ground,
                _ => {
                    self.osc.push(b);
                    if self.osc.get() == drops::PREFIX {
                        self.drag.clear();
                        self.state = State::Drag;
                    }
                }
            },
            State::Drag => match b {
                0x07 => self.finish_drag(),
                0x1b => self.string_esc(State::DragEsc, now),
                0x18 | 0x1a => self.state = State::Ground,
                // one too long to be of the protocol is read to its end and dropped
                _ if self.drag.len() <= drops::LONGEST => self.drag.push(b),
                _ => {}
            },
            State::DragEsc => {
                if b == b'\\' {
                    self.finish_drag();
                } else {
                    self.cut_off(b, now);
                }
            }
            State::OscEsc => {
                if b == b'\\' {
                    self.finish_osc();
                    self.state = State::Ground;
                } else {
                    self.cut_off(b, now);
                }
            }
            State::Ss3 => {
                self.state = State::Ground;
                if (0x40..=0x7e).contains(&b) {
                    let key = translate(b, 0);
                    if key != Key::None {
                        self.keys.push_back(KeyEvent::of(key));
                    }
                }
            }
        }
    }

    /// An ESC inside a string: its terminator, or the start of something else.
    fn string_esc(&mut self, state: State, now: u64) {
        self.state = state;
        self.esc_since = now;
    }

    /// The string was cut off: it is dropped, and the ESC before `b` starts something new.
    /// Holding on to it would swallow every key typed from then on.
    fn cut_off(&mut self, b: u8, now: u64) {
        self.state = State::Esc;
        self.byte(b, now);
    }

    /// The byte after an ESC.
    fn escaped(&mut self, b: u8, now: u64) {
        self.state = State::Ground;
        let alt = |ev: KeyEvent| KeyEvent { alt: true, ..ev };
        match b {
            b'[' => {
                self.state = State::Csi;
                self.params.clear();
                self.param0 = 0;
                self.param_done = false;
                self.is_mouse = false;
                self.intermediate = 0;
            }
            b'O' => self.state = State::Ss3,
            // DCS (XTVERSION) and APC (kitty graphics replies): strings ended by ST, never keys
            b'P' | b'_' => {
                self.dcs.clear();
                self.apc = b == b'_';
                self.state = State::Dcs;
            }
            b']' => {
                self.osc.clear();
                self.state = State::Osc; // colour answers
            }
            // how terminals send Alt+Tab and Alt+Enter without the kitty protocol
            9 => self.keys.push_back(alt(KeyEvent::of(Key::Tab))),
            13 => self.keys.push_back(alt(KeyEvent::of(Key::Enter))),
            0x7f if self.esc_as_alt => self.keys.push_back(alt(KeyEvent::of(Key::Backspace))),
            // '[', 'O', 'P', ']' and '_' never get here: they open sequences above
            0x21..=0x7e if self.esc_as_alt => {
                self.keys.push_back(alt(KeyEvent::of_char(b.into())));
            }
            _ => {
                self.keys.push_back(KeyEvent::of(Key::Escape));
                if b == 0x1b {
                    self.esc_since = now;
                }
                self.ground(b);
            }
        }
    }

    /// Takes the digits and separators at the front of `rest` in one go: most of a mouse or
    /// kitty report.
    fn parameters(&mut self, rest: &mut &[u8]) {
        while let Some((&b @ b'0'..=b';', tail)) = rest.split_first() {
            self.parameter(b);
            *rest = tail;
        }
    }

    fn parameter(&mut self, b: u8) {
        self.params.push(b);
        // the first parameter only: stop at the first ';'
        if b.is_ascii_digit() && !self.param_done {
            self.param0 = push_digit(self.param0, b);
        } else if b == b';' {
            self.param_done = true;
        }
    }

    fn csi(&mut self, b: u8) {
        if b == b'<' && self.params.len == 0 {
            self.is_mouse = true;
            return;
        }
        match b {
            0x30..=0x3f => {
                self.parameter(b);
                return;
            }
            // an intermediate byte (the '$' of a mode report): read on to the final byte, or
            // that would leak out as a typed key
            0x20..=0x2f => {
                self.intermediate = b;
                return;
            }
            _ => {}
        }
        self.state = State::Ground;
        if !(0x40..=0x7e).contains(&b) {
            return; // malformed: drop
        }
        if self.is_mouse {
            return self.mouse_report(b);
        }
        if self.intermediate != 0 {
            if self.intermediate == b'$' && b == b'y' {
                self.mode_report(); // DECRPM: CSI ? mode ; status $ y
            }
            return; // nothing else with an intermediate is a key
        }
        let (len, first) = (self.params.len, self.params.bytes[0]);
        let private = len > 0 && first == b'?';
        match (b, self.param0) {
            (b'~', 200) => {
                self.paste.clear();
                self.state = State::Paste;
            }
            (b'c', _) if private => {
                self.device_attributes_seen = true; // CSI ? 62 ; … c
                self.reply(Reply::Attributes);
            }
            (b'c', _) if len > 0 && first == b'>' => {
                if self.units == Units::Leaving {
                    self.units = Units::Cells;
                }
            }
            (b'u', _) if len > 0 && first.is_ascii_digit() => self.kitty_key(),
            (b'u', _) if private && len > 1 => {
                // the answer to CSI ? u
                if let Some(flags) = number(&self.params.bytes[1..len]) {
                    self.keyboard_flags = Some(flags);
                }
            }
            (b'I' | b'O', _) if len == 0 => {
                // focus reporting (?1004): CSI I in, CSI O out
                if b == b'O' {
                    // the later of two losses lets go of all the earlier one would
                    self.focus_lost = Some(self.keys.len());
                }
                self.focus_now = Some(b == b'I');
            }
            (b'~', 27) if len > 3 => self.modify_other_keys(),
            (b't', 16) => self.cell_size(false), // CSI 16 ; w ; h t
            // CSI 6 ; h ; w t: what xterm, kitty and ghostty answer to CSI 16 t
            (b't', 6) => self.cell_size(true),
            (b't', 4) => self.window_size(),
            _ => {
                let key = translate(b, self.param0);
                if key == Key::None {
                    return;
                }
                let mut ev = KeyEvent::of(key);
                // CSI 1 ; mods[:event] A: modifiers (xterm), and press, repeat or release
                // under the kitty protocol
                let params = self.params.get();
                if let Some(semi) = params.iter().position(|&c| c == b';') {
                    let (mods, kind) = mods_event(&params[semi + 1..]);
                    ev.shift = mods & 1 != 0;
                    ev.alt = mods & 2 != 0;
                    ev.ctrl = mods & 4 != 0;
                    ev.kind = kind;
                }
                self.keys.push_back(ev);
            }
        }
    }

    /// CSI code[:shifted[:base]] ; mods[:event] ; text u. Enter, Tab, Esc and Backspace come as
    /// their keys (Shift+Enter with shift set: the reason to ask for the protocol), Ctrl+letter
    /// as the control character it always was, a printable key as the text it types: the
    /// associated text when the terminal sends it, else the shifted key, else the key.
    fn kitty_key(&mut self) {
        let mut fields = self.params.get().split(|&c| c == b';');
        let mut codes = fields.next().unwrap_or_default().split(|&c| c == b':');
        let Some(code) = codes.next().and_then(number) else { return };
        let shifted = codes.next().and_then(number).unwrap_or(0);
        let (mods, kind) = mods_event(fields.next().unwrap_or_default());
        let (shift, alt, ctrl) = (mods & 1 != 0, mods & 2 != 0, mods & 4 != 0);
        // the text it types (flag 16): presses and repeats only, never with Ctrl
        let typed = fields
            .next()
            .and_then(|f| f.split(|&c| c == b':').next())
            .and_then(number)
            .unwrap_or(0);

        // past the BMP (an emoji, a rare CJK character) the character is all there is
        let wide = if typed > 0xFFFF {
            typed
        } else if shift && shifted > 0xFFFF {
            shifted
        } else if code > 0xFFFF {
            code
        } else {
            0
        };
        if wide > 0xFFFF
            && !ctrl
            && let Some(c) = char::from_u32(wide as u32)
        {
            self.keys.push_back(KeyEvent { shift, alt, kind, ..KeyEvent::of_char(c) });
            return;
        }

        // below the surrogates: what the protocol's own keys sit above
        let printable =
            |n: i32| (0x20..0xD800).contains(&n).then(|| char::from_u32(n as u32)).flatten();
        let letter = (i32::from(b'a')..=i32::from(b'z')).contains(&code);
        let ev = match code {
            13 => KeyEvent::of(Key::Enter),
            9 => KeyEvent::of(if shift { Key::BackTab } else { Key::Tab }),
            27 => KeyEvent::of(Key::Escape),
            127 | 8 => KeyEvent::of(Key::Backspace),
            32 if !ctrl => KeyEvent::of(Key::Space),
            57441 | 57447 => KeyEvent::of(Key::Shift), // left, right
            57442 | 57448 => KeyEvent::of(Key::Ctrl),
            57443 | 57449 => KeyEvent::of(Key::Alt),
            // the number pad: the protocol gives its keys codes of their own
            57414 => KeyEvent::of(Key::Enter),
            57417 => KeyEvent::of(Key::Left),
            57418 => KeyEvent::of(Key::Right),
            57419 => KeyEvent::of(Key::Up),
            57420 => KeyEvent::of(Key::Down),
            57421 => KeyEvent::of(Key::PageUp),
            57422 => KeyEvent::of(Key::PageDown),
            57423 => KeyEvent::of(Key::Home),
            57424 => KeyEvent::of(Key::End),
            57425 => KeyEvent::of(Key::Insert),
            57426 => KeyEvent::of(Key::Delete),
            57399..=57416 => {
                let own = number_pad_char(code);
                let ch = printable(typed).unwrap_or(own);
                KeyEvent { base: own, ..KeyEvent::of_char(ch) }
            }
            _ if letter && ctrl => KeyEvent::of_char(char::from(code as u8 - b'a' + 1)),
            _ => {
                let Some(own) = printable(code) else {
                    return; // a function key of the protocol's own: not ours
                };
                let ch = printable(typed)
                    .or_else(|| printable(shifted).filter(|_| shift))
                    .unwrap_or(if shift { own.to_ascii_uppercase() } else { own });
                KeyEvent::of_char(ch)
            }
        };
        let base = match printable(code) {
            Some(c) if ev.key == Key::Char => c,
            _ => ev.base,
        };
        self.keys.push_back(KeyEvent { shift, ctrl, alt, kind, base, ..ev });
    }

    /// xterm's way of the same: CSI 27 ; modifiers ; code ~ (Shift+Enter is CSI 27;2;13~).
    /// Read as the kitty form, code and modifiers swapped round.
    fn modify_other_keys(&mut self) {
        let mut fields = self.params.get().split(|&c| c == b';').skip(1);
        let (Some(mods), Some(code), None) = (fields.next(), fields.next(), fields.next()) else {
            return;
        };
        let mut swapped = Capped::<48>::default();
        for &b in code.iter().chain(b";").chain(mods) {
            swapped.push(b); // shorter than what it is made from: it fits
        }
        self.params = swapped;
        self.kitty_key();
    }

    fn cell_size(&mut self, height_first: bool) {
        // a size too long to hold is no size
        let [_, a, b] = fields(self.params.get()).map(Option::unwrap_or_default);
        let (w, h) = if height_first { (b, a) } else { (a, b) };
        if w > 0 && h > 0 {
            self.cell_pixels = (w, h);
            if let Some(cell) = &mut self.app_cell {
                *cell = (w, h);
            }
        }
    }

    fn window_size(&mut self) {
        let [_, h, w] = fields(self.params.get()).map(Option::unwrap_or_default);
        if w > 0 && h > 0 {
            self.window_pixels = (w, h);
        }
    }

    /// "?1016;2": a private marker, then mode ; status.
    fn mode_report(&mut self) {
        let Some((b'?', rest)) = self.params.get().split_first() else { return };
        if rest.is_empty() {
            return;
        }
        let [mode, status, _] = fields(rest).map(|n| n.unwrap_or(i32::MAX));
        // DECRPM status: 0 unknown, 1 set, 2 reset, 3 permanently set, 4 permanently reset
        let supported = matches!(status, 1..=3);
        match mode {
            1016 => {
                self.pixel_mouse = Some(supported);
                self.units = if matches!(status, 1 | 3) { Units::Pixels } else { Units::Cells };
            }
            1004 => self.focus_reports = Some(supported),
            _ => {}
        }
    }

    /// btn;x;y (SGR, 1-based coordinates).
    fn mouse_report(&mut self, last: u8) {
        // a number too long to hold says nothing about button or place
        let [Some(btn), Some(x), Some(y)] = fields(self.params.get()) else { return };
        let wheel = btn & 64 != 0 && last != b'm';
        let kind = if last == b'm' {
            MouseKind::Release
        } else if wheel {
            match btn & 3 {
                0 => MouseKind::WheelUp,
                1 => MouseKind::WheelDown,
                2 => MouseKind::WheelLeft,
                _ => MouseKind::WheelRight,
            }
        } else if btn & 32 != 0 {
            MouseKind::Motion
        } else {
            MouseKind::Press
        };
        // a wheel has no button: its low bits are the direction. +128 marks the extra buttons
        // 8-11 (8 back, 9 forward), which share their low bits with left and middle
        let button = match () {
            () if wheel => 0,
            () if btn & 128 != 0 => 8 + (btn & 3),
            () => btn & 3,
        };
        let (mut x, mut y) = (x - 1, y - 1);
        let (mut px, mut py) = (x, y);
        if let Some((w, h)) = self.app_cell {
            match self.units {
                Units::Cells => (px, py) = (-1, -1),
                Units::Pixels if w > 0 && h > 0 => (x, y) = (x.div_euclid(w), y.div_euclid(h)),
                Units::Pixels | Units::Unsure | Units::Leaving => return,
            }
        }
        self.mouse_in += 1;
        self.mouse.push_back(MouseEvent {
            x,
            y,
            button,
            kind,
            px,
            py,
            shift: btn & 4 != 0,
            alt: btn & 8 != 0,
            ctrl: btn & 16 != 0,
        });
    }

    /// A byte outside any sequence. An ESC opens one; the caller notes when.
    fn ground(&mut self, b: u8) {
        if b < 0x80 {
            (self.u8_len, self.u8_need) = (0, 0); // a UTF-8 sequence cut short is dropped
        }
        let ev = match b {
            0x1b => {
                self.state = State::Esc;
                return;
            }
            13 => KeyEvent::of(Key::Enter),
            // Enter on some terminals, but also Ctrl+J: tagged so a list can read it as that
            10 => KeyEvent { ch: '\n', ..KeyEvent::of(Key::Enter) },
            32 => KeyEvent::of(Key::Space),
            9 => KeyEvent::of(Key::Tab),
            0x7f => KeyEvent::of(Key::Backspace),
            // likewise Backspace or Ctrl+H
            8 => KeyEvent { ch: '\x08', ..KeyEvent::of(Key::Backspace) },
            0x80.. => return self.utf8(b),
            // Ctrl+C is '\x03' here, so it stays apart from a typed 'c'
            _ => KeyEvent::of_char(b.into()),
        };
        self.keys.push_back(ev);
    }

    /// Gathers a non-ASCII character from its bytes: one key, not one per byte.
    fn utf8(&mut self, b: u8) {
        if b < 0xC0 {
            if self.u8_need == 0 {
                return; // stray: no lead byte before it
            }
            self.u8_seq[self.u8_len] = b;
            self.u8_len += 1;
            if self.u8_len < self.u8_need {
                return;
            }
            let text = String::from_utf8_lossy(&self.u8_seq[..self.u8_len]);
            self.keys.extend(text.chars().map(KeyEvent::of_char));
            (self.u8_len, self.u8_need) = (0, 0);
            return;
        }
        self.u8_need = match b {
            ..0xE0 => 2,
            0xE0..0xF0 => 3,
            0xF0..0xF8 => 4,
            _ => 0,
        };
        self.u8_len = 0;
        if self.u8_need > 0 {
            self.u8_seq[0] = b;
            self.u8_len = 1;
        }
    }

    fn finish_dcs(&mut self) {
        let body = self.dcs.get();
        let short = &body[..body.len().min(LONGEST_NAME)];
        let mut reply = None;
        if self.apc {
            // "Gi=31;OK": keys in any order, comma separated, before the ';'
            if let Some(rest) = short.strip_prefix(b"G")
                && let Some(semi) = rest.iter().position(|&c| c == b';')
                && let Some(id) = rest[..semi]
                    .split(|&c| c == b',')
                    .find_map(|p| std::str::from_utf8(p.strip_prefix(b"i=")?).ok()?.parse().ok())
            {
                let ok = rest[semi + 1..].starts_with(b"OK");
                if id == KITTY_QUERY_ID {
                    self.kitty_graphics_reply = Some(ok);
                }
                reply = Some(Reply::Image { id, ok });
            }
        } else if let Some(name) = short.strip_prefix(b">|")
            && !name.is_empty()
        {
            self.terminal_name = Some(latin1(name));
        } else if let Some(told) = body.strip_prefix(b"1+r")
            && let Some(eq) = told.iter().position(|&c| c == b'=')
            && unhex(&told[..eq]).is_some_and(|name| name == NAME.as_bytes())
        {
            reply = unhex(&told[eq + 1..]).map(Reply::Capability);
        }
        if let Some(reply) = reply {
            self.reply(reply);
        }
    }

    /// "10;rgb:ffff/ffff/ffff", "11;rgb:…", "4;3;rgb:…": the terminal telling its colours.
    fn finish_osc(&mut self) {
        let text = latin1(self.osc.get());
        let mut parts = text.split(';');
        let (Some(what), Some(second)) = (parts.next(), parts.next()) else { return };
        match what {
            "10" | "11" => {
                let Some(rgb) = parse_rgb(second) else { return };
                if what == "10" {
                    self.foreground = Some(rgb);
                } else {
                    self.background = Some(rgb);
                }
            }
            "4" => {
                let Some(spec) = parts.next() else { return };
                let entry = loose_int(second)
                    .and_then(|n| usize::try_from(n).ok())
                    .and_then(|n| self.palette.get_mut(n));
                let (Some(entry), Some(rgb)) = (entry, parse_rgb(spec)) else { return };
                *entry = Some(rgb);
            }
            _ => return,
        }
        self.color_version += 1;
    }
}

/// What pairs of hexadecimal digits stand for.
fn unhex(digits: &[u8]) -> Option<Vec<u8>> {
    let digit = |d: u8| char::from(d).to_digit(16).map(|d| d as u8);
    let (pairs, []) = digits.as_chunks::<2>() else { return None };
    pairs.iter().map(|&[a, b]| Some(digit(a)? << 4 | digit(b)?)).collect()
}

/// The reply's bytes, a character each.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().copied().map(char::from).collect()
}

/// The bytes as text, U+FFFD for what is no UTF-8.
///
/// The strict check skips ASCII many bytes at a time where the lossy decoder goes byte by byte,
/// but between characters close together it is the slower one: the start says which text it is.
fn decoded(bytes: &[u8]) -> String {
    let start = &bytes[..bytes.len().min(1024)];
    let high = start.iter().filter(|&&b| b >= 0x80).count();
    if high * 16 < start.len()
        && let Ok(text) = std::str::from_utf8(bytes)
    {
        return text.to_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// A number too long to hold stays at the top: wrapped round, it would read as a small one.
fn push_digit(n: i32, digit: u8) -> i32 {
    n.saturating_mul(10).saturating_add(i32::from(digit - b'0'))
}

/// The character on a number pad key that types one (57399 to 57416 but Enter, 57414).
fn number_pad_char(code: i32) -> char {
    const CHARS: &[u8; 18] = b"0123456789./*-+\r=,";
    char::from(CHARS[(code - 57399) as usize])
}

/// The first three numbers of a parameter list, split at anything that is no digit: 0 where
/// there is none, `None` where it is too long to hold.
fn fields(params: &[u8]) -> [Option<i32>; 3] {
    let mut out = [0u64; 3];
    let mut at = 0;
    for &b in params {
        let digit = b.wrapping_sub(b'0');
        if digit < 10 {
            // held just past the largest that fits, so it cannot come round
            out[at] = (out[at] * 10 + u64::from(digit)).min(1 << 32);
        } else if at < 2 {
            at += 1;
        } else {
            break;
        }
    }
    out.map(|n| i32::try_from(n).ok())
}

/// A parameter that is digits and nothing else, and fits.
fn number(bytes: &[u8]) -> Option<i32> {
    if bytes.is_empty() {
        return None;
    }
    bytes.iter().try_fold(0i32, |n, &b| {
        let digit = b.wrapping_sub(b'0');
        if digit < 10 { n.checked_mul(10)?.checked_add(i32::from(digit)) } else { None }
    })
}

/// "mods:event": modifier bits (shift 1, alt 2, ctrl 4) and what happened.
fn mods_event(field: &[u8]) -> (i32, KeyKind) {
    let mut parts = field.split(|&c| c == b':');
    let mods = parts.next().and_then(number).map_or(0, |m| (m - 1).max(0));
    let kind = match parts.next().and_then(number) {
        Some(2) => KeyKind::Repeat,
        Some(3) => KeyKind::Release,
        _ => KeyKind::Press,
    };
    (mods, kind)
}

const SPACE: [char; 6] = [' ', '\t', '\n', '\x0b', '\x0c', '\r'];

/// A number as a terminal's colour answer may spell it: spaces around it, a sign, NULs behind.
fn loose_int(s: &str) -> Option<i32> {
    s.trim_end_matches('\0').trim_matches(SPACE).parse().ok()
}

/// X11's rgb:R/G/B with 1-4 hex digits a channel, scaled to 8 bits.
fn parse_rgb(spec: &str) -> Option<Color> {
    let mut channels = spec.strip_prefix("rgb:")?.split('/');
    let mut channel = || {
        let hex = channels.next()?;
        if !(1..=4).contains(&hex.chars().count()) {
            return None;
        }
        // the scale follows the field's whole length, padding included
        let max = (1u32 << (4 * hex.chars().count())) - 1;
        let digits = hex.trim_end_matches('\0').trim_matches(SPACE);
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let x = u32::from_str_radix(digits, 16).ok()?;
        // max is odd, so no value lies halfway
        u8::try_from((x * 255 + max / 2) / max).ok()
    };
    let (r, g, b) = (channel()?, channel()?, channel()?);
    channels.next().is_none().then(|| Color::rgb(r, g, b))
}

fn translate(last: u8, param0: i32) -> Key {
    match last {
        b'A' => Key::Up,
        b'B' => Key::Down,
        b'C' => Key::Right,
        b'D' => Key::Left,
        b'H' => Key::Home,
        b'F' => Key::End,
        b'Z' => Key::BackTab,
        b'P' => Key::F1,
        b'Q' => Key::F2,
        b'R' => Key::F3,
        b'S' => Key::F4,
        b'~' => match param0 {
            1 | 7 => Key::Home,
            2 => Key::Insert,
            3 => Key::Delete,
            4 | 8 => Key::End,
            5 => Key::PageUp,
            6 => Key::PageDown,
            11 => Key::F1,
            12 => Key::F2,
            13 => Key::F3,
            14 => Key::F4,
            15 => Key::F5,
            17 => Key::F6,
            18 => Key::F7,
            19 => Key::F8,
            20 => Key::F9,
            21 => Key::F10,
            23 => Key::F11,
            24 => Key::F12,
            _ => Key::None,
        },
        _ => Key::None,
    }
}

#[cfg(test)]
mod tests;
