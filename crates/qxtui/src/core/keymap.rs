//! An app's commands and the keys that run them, which its user may change.
//!
//! Keys are written "Ctrl+Shift+N", "F2", "G"; two pressed one after the other with a space
//! between them ("g g"); several that do the same with a comma and a space ("j, Down").

use std::fmt;

use crate::terminal::{Key, KeyEvent};

/// One key with what is held with it, as far as terminals tell keys apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    pub key: Key,
    /// For [`Key::Char`]; '\0' otherwise.
    pub ch: char,
    pub ctrl: bool,
    pub alt: bool,
    /// Never set for a character alone, whose case or symbol says it.
    pub shift: bool,
}

/// The keys with names, the first name being the one shown.
const NAMES: &[(Key, &[&str])] = &[
    (Key::Up, &["Up"]),
    (Key::Down, &["Down"]),
    (Key::Left, &["Left"]),
    (Key::Right, &["Right"]),
    (Key::Home, &["Home"]),
    (Key::End, &["End"]),
    (Key::PageUp, &["PgUp", "PageUp"]),
    (Key::PageDown, &["PgDn", "PageDown"]),
    (Key::Delete, &["Del", "Delete"]),
    (Key::Insert, &["Ins", "Insert"]),
    (Key::Backspace, &["Backspace"]),
    (Key::Tab, &["Tab"]),
    (Key::Enter, &["Enter"]),
    (Key::Space, &["Space"]),
    (Key::Escape, &["Esc", "Escape"]),
    (Key::F1, &["F1"]),
    (Key::F2, &["F2"]),
    (Key::F3, &["F3"]),
    (Key::F4, &["F4"]),
    (Key::F5, &["F5"]),
    (Key::F6, &["F6"]),
    (Key::F7, &["F7"]),
    (Key::F8, &["F8"]),
    (Key::F9, &["F9"]),
    (Key::F10, &["F10"]),
    (Key::F11, &["F11"]),
    (Key::F12, &["F12"]),
];

impl Chord {
    /// A named key alone.
    pub const fn key(key: Key) -> Self {
        Self { key, ch: '\0', ctrl: false, alt: false, shift: false }
    }

    /// The chord `event` is, whichever way its terminal reports it; `None` for a modifier's
    /// own key.
    pub fn of(event: &KeyEvent) -> Option<Self> {
        let KeyEvent { key, ch, ctrl, alt, shift, base, .. } = *event;
        let held = Self { key, ch: '\0', ctrl, alt, shift };
        let letter = |ch| Self { key: Key::Char, ch, ..held };
        Some(match key {
            Key::None | Key::Shift | Key::Ctrl | Key::Alt => return None,
            Key::BackTab => Self { key: Key::Tab, shift: true, ..held },
            // the newline some terminals send for Enter is also what Ctrl+J sends
            Key::Enter if ch == '\n' => Self { ctrl: true, ..letter('j') },
            // the byte 0, for Ctrl+Space
            Key::Char if ch == '\0' || ch == ' ' => Self { key: Key::Space, ctrl: true, ..held },
            Key::Char if ch < ' ' => {
                // the control characters past the letters are named by their signs
                let up = if ch <= '\x1a' { 0x60 } else { 0x40 };
                Self { ctrl: true, ..letter(char::from(ch as u8 | up)) }
            }
            Key::Char if ctrl || alt => {
                let own = if base == '\0' { ch } else { base };
                letter(own.to_lowercase().next().unwrap_or(own))
            }
            Key::Char => Self { shift: false, ..letter(ch) },
            _ => held,
        })
    }

    /// Reads one chord as [`Chord`]'s `Display` writes it; names in any case.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text;
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        // a "+" that ends the text is the key
        while let Some((word, tail)) = rest.split_once('+').filter(|(_, tail)| !tail.is_empty()) {
            match word.to_ascii_lowercase().as_str() {
                "ctrl" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                _ => return None,
            }
            rest = tail;
        }
        let named = NAMES
            .iter()
            .find(|(_, names)| names.iter().any(|name| name.eq_ignore_ascii_case(rest)));
        if let Some(&(key, _)) = named {
            return Some(Self { key, ch: '\0', ctrl, alt, shift });
        }
        let mut chars = rest.chars();
        let ch = chars.next().filter(|c| !c.is_control() && *c != ' ')?;
        if chars.next().is_some() {
            return None;
        }
        let ch = match (ctrl || alt, shift) {
            (true, _) => ch.to_lowercase().next().unwrap_or(ch),
            (false, true) => ch.to_uppercase().next().unwrap_or(ch),
            (false, false) => ch,
        };
        let shift = shift && (ctrl || alt);
        Some(Self { key: Key::Char, ch, ctrl, alt, shift })
    }

    /// Whether a terminal without the kitty keyboard protocol can tell it from every other
    /// key: there Ctrl+3 arrives as Escape, Ctrl+I as Tab, and Alt with a letter as two keys.
    pub fn plain_sends(self) -> bool {
        let Self { key, ch, ctrl, alt, shift } = self;
        match key {
            Key::Char if ctrl => {
                ch.is_ascii_lowercase() && !matches!(ch, 'h' | 'i' | 'm') && !alt && !shift
            }
            Key::Char => !alt,
            Key::Enter => !ctrl && !shift,
            Key::Tab => !ctrl && !(alt && shift),
            Key::Space => !alt && !shift,
            Key::Escape | Key::Backspace => !ctrl && !alt && !shift,
            _ => true,
        }
    }

    /// An event this chord would arrive as.
    pub fn event(self) -> KeyEvent {
        let Self { key, ch, ctrl, alt, shift } = self;
        let key = if key == Key::Tab && shift { Key::BackTab } else { key };
        let ch = match ch {
            'a'..='z' if key == Key::Char && ctrl => char::from(ch as u8 & 0x1f),
            ch => ch,
        };
        KeyEvent { ch, ctrl, alt, shift, ..KeyEvent::of(key) }
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, word) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if held {
                out.write_str(word)?;
            }
        }
        match NAMES.iter().find(|(key, _)| *key == self.key) {
            Some((_, names)) => out.write_str(names[0]),
            // a letter held with Ctrl or Alt is named as the keyboard is printed
            None if self.ctrl || self.alt => write!(out, "{}", self.ch.to_uppercase()),
            None => write!(out, "{}", self.ch),
        }
    }
}

/// What runs a command: a chord, or one and then another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub first: Chord,
    pub then: Option<Chord>,
}

impl Stroke {
    pub fn parse(text: &str) -> Option<Self> {
        let mut chords = text.split_whitespace().map(Chord::parse);
        let first = chords.next()??;
        let then = match chords.next() {
            Some(chord) => Some(chord?),
            None => None,
        };
        chords.next().is_none().then_some(Self { first, then })
    }

    pub fn plain_sends(self) -> bool {
        self.first.plain_sends() && self.then.is_none_or(Chord::plain_sends)
    }
}

impl fmt::Display for Stroke {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.first.fmt(out)?;
        match self.then {
            Some(then) => write!(out, " {then}"),
            None => Ok(()),
        }
    }
}

/// Reads "j, Down"; nothing for no key at all. The error names what can't be read.
pub fn parse_keys(text: &str) -> Result<Vec<Stroke>, String> {
    let parts = text.trim().split(", ").map(str::trim).filter(|part| !part.is_empty());
    parts.map(|part| Stroke::parse(part).ok_or_else(|| format!("“{part}” is no key"))).collect()
}

/// As [`parse_keys`] reads them.
pub fn keys_text(keys: &[Stroke]) -> String {
    keys.iter().map(Stroke::to_string).collect::<Vec<_>>().join(", ")
}

#[derive(Clone, Debug)]
pub struct Command {
    /// What a config file calls it.
    pub name: String,
    pub title: String,
    /// A bit for each place it works in; the same key may run another command elsewhere.
    pub places: u32,
    usual: Vec<Stroke>,
    keys: Vec<Stroke>,
}

impl Command {
    pub fn keys(&self) -> &[Stroke] {
        &self.keys
    }

    pub fn usual_keys(&self) -> &[Stroke] {
        &self.usual
    }

    pub fn is_changed(&self) -> bool {
        self.keys != self.usual
    }
}

/// What a key means where it was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The command at this index.
    Run(usize),
    /// The first of two: hand it to the next [`Keymap::hit`].
    Wait,
    Nothing,
}

/// The commands of an app, in the order added.
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    commands: Vec<Command>,
}

impl Keymap {
    /// Adds a command with its usual `keys`, and says its index. Nothing is added when they
    /// can't be read.
    pub fn add(
        &mut self,
        name: impl Into<String>,
        title: impl Into<String>,
        places: u32,
        keys: &str,
    ) -> Result<usize, String> {
        let usual = parse_keys(keys)?;
        let (name, title, keys) = (name.into(), title.into(), usual.clone());
        self.commands.push(Command { name, title, places, usual, keys });
        Ok(self.commands.len() - 1)
    }

    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.commands.iter().position(|command| command.name == name)
    }

    /// The user's own keys for the command at `at`.
    pub fn bind(&mut self, at: usize, keys: Vec<Stroke>) {
        if let Some(command) = self.commands.get_mut(at) {
            command.keys = keys;
        }
    }

    pub fn reset(&mut self, at: usize) {
        if let Some(command) = self.commands.get_mut(at) {
            command.keys.clone_from(&command.usual);
        }
    }

    /// The command that `keys` runs in `place`. A key the user chose wins over the same one
    /// that a command has from the start.
    fn taken(&self, place: u32, keys: Stroke) -> Option<usize> {
        let has = |command: &Command| command.places & place != 0 && command.keys.contains(&keys);
        let chosen = |command: &Command| has(command) && !command.usual.contains(&keys);
        self.commands.iter().position(chosen).or_else(|| self.commands.iter().position(has))
    }

    /// What `chord` does in `place`, after `waiting` if a first key is waiting for its second.
    pub fn hit(&self, place: u32, waiting: Option<Chord>, chord: Chord) -> Hit {
        let found = |first, then| self.taken(place, Stroke { first, then });
        if let Some(at) = waiting.and_then(|first| found(first, Some(chord))) {
            return Hit::Run(at);
        }
        if let Some(at) = found(chord, None) {
            return Hit::Run(at);
        }
        let begins = self.commands.iter().any(|command| {
            command.places & place != 0
                && command.keys.iter().any(|key| key.first == chord && key.then.is_some())
        });
        if begins { Hit::Wait } else { Hit::Nothing }
    }

    /// The other commands that a key of the one at `at` also means where it works: the same
    /// keys, or a key alone that another begins with.
    pub fn clashes(&self, at: usize) -> impl Iterator<Item = usize> {
        let own = self.commands.get(at);
        self.commands.iter().enumerate().filter_map(move |(other, command)| {
            let own = own?;
            let clash = |a: &Stroke, b: &Stroke| {
                a.first == b.first && (a.then == b.then || a.then.is_none() || b.then.is_none())
            };
            (other != at
                && command.places & own.places != 0
                && own.keys.iter().any(|a| command.keys.iter().any(|b| clash(a, b))))
            .then_some(other)
        })
    }

    /// For a widget whose keys are built in, with the commands of `place` standing for them by
    /// their usual keys: the event to hand it instead of `event`. A user's key comes as the
    /// usual one, and a usual key that was taken away as no key.
    pub fn translate(&self, place: u32, event: &KeyEvent) -> KeyEvent {
        let Some(chord) = Chord::of(event) else { return *event };
        let alone = Stroke { first: chord, then: None };
        let here = || self.commands.iter().filter(|command| command.places & place != 0);
        let meant = match self.taken(place, alone).map(|at| &self.commands[at]) {
            // one of its usual keys arrives as it is
            Some(command) if command.usual.contains(&alone) => return *event,
            Some(command) => command.usual.first().map(|usual| usual.first),
            None if here().any(|command| command.usual.contains(&alone)) => None,
            None => return *event,
        };
        let meant = meant.map_or_else(|| KeyEvent::of(Key::None), Chord::event);
        KeyEvent { kind: event.kind, ..meant }
    }
}

#[cfg(test)]
mod tests;
