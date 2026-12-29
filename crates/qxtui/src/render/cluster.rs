//! The characters of more than one code point, in one table for the program: a cell has room
//! for a number. It is only ever added to, so equal cells show equal text, whichever buffers
//! they are in, and a copied cell needs nothing moved with it.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};

/// Most clusters there is room for: the numbers of a cell.
const MOST: usize = 1 << 13;
/// Most bytes of one: more is a stack of marks no terminal shows.
const LONGEST: usize = 64;

static TEXTS: [OnceLock<&'static str>; MOST] = [const { OnceLock::new() }; MOST];
static NUMBERS: LazyLock<Mutex<HashMap<&'static str, u16>>> = LazyLock::new(Mutex::default);

/// The number of `text`, which allocates only the first time it is asked; none where it is too
/// long or the table is full.
pub(super) fn number(text: &str) -> Option<u16> {
    if text.len() > LONGEST {
        return None;
    }
    let mut numbers = NUMBERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&number) = numbers.get(text) {
        return Some(number);
    }
    let next = numbers.len();
    let slot = TEXTS.get(next)?;
    let text: &'static str = Box::leak(text.into());
    let text = *slot.get_or_init(|| text);
    numbers.insert(text, next as u16);
    Some(next as u16)
}

/// `text` as it is kept in the table, where there is room for it.
pub(crate) fn whole(text: &str) -> Option<&'static str> {
    number(text).map(self::text)
}

/// The text of a number that [`number`] gave.
pub(super) fn text(number: u16) -> &'static str {
    TEXTS.get(usize::from(number)).and_then(OnceLock::get).map_or(" ", |text| text)
}
