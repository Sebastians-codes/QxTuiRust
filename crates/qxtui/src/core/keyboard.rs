//! Which keys are held: what a game asks each frame instead of reacting to presses.

use crate::terminal::{Key, KeyEvent, KeyKind};
use crate::text::chars::to_lower;

/// The keys held now, by [`Ui::keys`](crate::core::Ui::keys), a `View` or a `Cx`.
///
/// Exact only where the terminal reports releases ([`Ui::key_releases`] on and
/// [`Ui::key_releases_available`] true). Everywhere else a key counts as down for the one
/// frame its press or auto-repeat arrived in, since no release will ever come.
///
/// Letters are matched by physical key, whatever their case: `is_char_down('a')` stays true
/// while Shift goes down and up around it. A shifted symbol is its unshifted key
/// (`is_char_down('1')` for '!').
///
/// A tap shorter than a frame counts as down until the frame ends: input is read before
/// anything asks, so the key would otherwise be up again when the game looks.
///
/// [`Ui::key_releases`]: crate::core::Ui::key_releases
/// [`Ui::key_releases_available`]: crate::core::Ui::key_releases_available
pub struct KeyboardState {
    down: Places<Held>,
    /// Released in the frame they were pressed in: they come up when the next one starts.
    taps: Places<Id>,
    shift: bool,
    ctrl: bool,
    alt: bool,
}

/// The physical key behind an event.
type Id = (Key, char);

#[derive(Clone, Copy)]
struct Held {
    id: Id,
    event: KeyEvent,
    this_frame: bool,
}

/// Values that stay where they were put, a new one taking the place freed last. Held keys
/// are released in the order of their places.
struct Places<T> {
    places: Vec<Option<T>>,
    free: Vec<usize>,
}

impl<T: Copy> Places<T> {
    fn with_capacity(n: usize) -> Self {
        Places { places: Vec::with_capacity(n), free: Vec::with_capacity(n) }
    }

    fn iter(&self) -> impl Iterator<Item = &T> {
        self.places.iter().flatten()
    }

    fn len(&self) -> usize {
        self.places.len() - self.free.len()
    }

    fn find(&self, is: impl Fn(&T) -> bool) -> Option<usize> {
        self.places.iter().position(|place| place.as_ref().is_some_and(&is))
    }

    fn put(&mut self, value: T) {
        match self.free.pop() {
            Some(at) => self.places[at] = Some(value),
            None => self.places.push(Some(value)),
        }
    }

    fn take(&mut self, at: usize) {
        self.places[at] = None;
        self.free.push(at);
    }

    fn clear(&mut self) {
        self.places.clear();
        self.free.clear();
    }
}

fn id_of(event: &KeyEvent) -> Id {
    match event.key {
        Key::Char => {
            let c = if event.base != '\0' { event.base } else { event.ch };
            // Ctrl+Space comes as the character ' ', plain Space as Key::Space: one key, which
            // stays held when Ctrl goes down and whose release matches either way
            if c == ' ' { (Key::Space, '\0') } else { (Key::Char, lower(c)) }
        }
        // Shift may come up before Tab does
        Key::BackTab => (Key::Tab, '\0'),
        key => (key, '\0'),
    }
}

fn lower(c: char) -> char {
    let lower = |unit| char::from_u32(u32::from(to_lower(unit)));
    u16::try_from(u32::from(c)).ok().and_then(lower).unwrap_or(c)
}

impl KeyboardState {
    pub(crate) fn new() -> Self {
        KeyboardState {
            down: Places::with_capacity(16),
            taps: Places::with_capacity(16),
            shift: false,
            ctrl: false,
            alt: false,
        }
    }

    fn has(&self, id: Id) -> bool {
        self.down.iter().any(|held| held.id == id)
    }

    /// Whether `key` is down. A character is asked for with [`KeyboardState::is_char_down`].
    pub fn is_down(&self, key: Key) -> bool {
        match key {
            Key::Char => false,
            Key::BackTab => self.has((Key::Tab, '\0')),
            key => self.has((key, '\0')),
        }
    }

    pub fn is_char_down(&self, c: char) -> bool {
        match c {
            ' ' => self.has((Key::Space, '\0')),
            c => self.has((Key::Char, lower(c))),
        }
    }

    /// Shift held, as a key of its own or as a modifier of the latest key event.
    pub fn shift(&self) -> bool {
        self.shift || self.is_down(Key::Shift)
    }

    pub fn ctrl(&self) -> bool {
        self.ctrl || self.is_down(Key::Ctrl)
    }

    pub fn alt(&self) -> bool {
        self.alt || self.is_down(Key::Alt)
    }

    pub fn any_down(&self) -> bool {
        self.down.len() > 0
    }

    /// How many keys are down.
    pub fn count(&self) -> usize {
        self.down.len()
    }

    /// Records an event. `false` for the release of a key not held: nothing changed.
    pub(crate) fn apply(&mut self, event: &KeyEvent) -> bool {
        (self.shift, self.ctrl, self.alt) = (event.shift, event.ctrl, event.alt);
        let id = id_of(event);
        let at = self.down.find(|held| held.id == id);
        if event.kind == KeyKind::Release {
            // a modifier's own release still carries its modifier bit: it is up now
            match event.key {
                Key::Shift => self.shift = false,
                Key::Ctrl => self.ctrl = false,
                Key::Alt => self.alt = false,
                _ => {}
            }
            let Some(at) = at else { return false };
            if self.down.places[at].is_some_and(|held| held.this_frame) {
                if self.taps.find(|&tap| tap == id).is_none() {
                    self.taps.put(id);
                }
            } else {
                self.down.take(at);
            }
            return true;
        }
        let held = Held { id, event: *event, this_frame: true };
        match at {
            Some(at) => self.down.places[at] = Some(held),
            None => self.down.put(held),
        }
        // pressed again after a tap in the same batch: held after all
        if let Some(at) = self.taps.find(|&tap| tap == id) {
            self.taps.take(at);
        }
        true
    }

    /// The start of a frame's input: taps of the last frame come up now.
    pub(crate) fn begin_frame(&mut self) {
        for &id in self.taps.places.iter().flatten() {
            if let Some(at) = self.down.find(|held| held.id == id) {
                self.down.take(at);
            }
        }
        self.taps.clear();
        for held in self.down.places.iter_mut().flatten() {
            held.this_frame = false;
        }
    }

    /// Everything up at once; `release` hears what each held key's release would have been.
    pub(crate) fn release_all(&mut self, mut release: impl FnMut(KeyEvent)) {
        for held in self.down.iter() {
            release(KeyEvent { kind: KeyKind::Release, ..held.event });
        }
        self.clear();
    }

    /// Everything up, telling nobody.
    pub(crate) fn clear(&mut self) {
        self.down.clear();
        self.taps.clear();
        (self.shift, self.ctrl, self.alt) = (false, false, false);
    }
}
