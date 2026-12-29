//! Where one character as it is seen ends: the extended grapheme clusters of UAX #29. An
//! accented letter, a flag or a joined emoji is several code points and must not be cut.

use super::breaks::BREAKS;

/// What a code point does at a boundary; one not in the table does nothing special.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Other,
    Cr,
    Lf,
    Control,
    Extend,
    Zwj,
    RegionalIndicator,
    Prepend,
    SpacingMark,
    L,
    V,
    T,
    Lv,
    Lvt,
    Pictographic,
}

fn class(c: char) -> Class {
    // the parts of joined emoji, and ASCII, without the search
    match u32::from(c) {
        0x20..=0x7E => Class::Other,
        0x200D => Class::Zwj,
        0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF => Class::Extend,
        0x1F1E6..=0x1F1FF => Class::RegionalIndicator,
        0x1F300..=0x1F3FA | 0x1F400..=0x1F53D | 0x1F546..=0x1F64F => Class::Pictographic,
        0x1F680..=0x1F6C5 | 0x1F90C..=0x1F93A | 0x2764 => Class::Pictographic,
        _ => searched(c),
    }
}

fn searched(c: char) -> Class {
    let cp = u32::from(c);
    let after = BREAKS.partition_point(|&(from, ..)| from <= cp);
    match BREAKS[..after].last() {
        Some(&(_, to, class)) if cp <= to => class,
        _ => Class::Other,
    }
}

/// Whether nothing joins `c` to a neighbour of which the same is true: most letters and
/// emoji. By range, as the table is searched for each character otherwise.
#[inline]
fn alone(c: char) -> bool {
    matches!(u32::from(c),
        0x20..=0x7E
        | 0xA0..=0xAC | 0xAE..=0x2FF | 0x370..=0x482 | 0x48A..=0x52F    // Latin to Cyrillic
        | 0x2010..=0x2027                                              // dashes, quotes, …
        | 0x3001..=0x3029 | 0x3041..=0x3096 | 0x30A0..=0x30FF           // CJK marks and kana
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xFF01..=0xFF60
        | 0x2600..=0x27BF                                               // symbols
        | 0x1F300..=0x1F3FA | 0x1F400..=0x1F64F | 0x1F680..=0x1F6C5     // emoji
        | 0x1F900..=0x1F9FF
    )
}

/// The bytes the first cluster of `text` takes; 0 for no text.
#[inline]
pub fn first(text: &str) -> usize {
    // two printable ASCII bytes, the commonest pair, without decoding
    if let [b' '..=b'~', b' '..=b'~', ..] = text.as_bytes() {
        return 1;
    }
    let mut chars = text.chars();
    match chars.next() {
        Some(c) if alone(c) && chars.next().is_none_or(alone) => c.len_utf8(),
        Some(_) => by_the_rules(text),
        None => 0,
    }
}

/// How many clusters `text` has.
pub fn count(mut text: &str) -> usize {
    let mut count = 0;
    while !text.is_empty() {
        text = &text[first(text)..];
        count += 1;
    }
    count
}

// apart from `first`, so that its short way stays short
#[inline(never)]
fn by_the_rules(text: &str) -> usize {
    use Class as C;
    let mut chars = text.char_indices();
    let Some((_, c)) = chars.next() else { return 0 };
    let mut before = class(c);
    // whether the cluster so far ends in a pictograph and what extends it, and in a joiner
    // after that
    let mut emoji = before == C::Pictographic;
    let mut joining = false;
    let mut indicators = usize::from(before == C::RegionalIndicator);
    for (at, c) in chars {
        let next = class(c);
        let joined = match (before, next) {
            (C::Cr, C::Lf) => true,
            (C::Cr | C::Lf | C::Control, _) | (_, C::Cr | C::Lf | C::Control) => false,
            (C::L, C::L | C::V | C::Lv | C::Lvt)
            | (C::Lv | C::V, C::V | C::T)
            | (C::Lvt | C::T, C::T)
            | (_, C::Extend | C::Zwj | C::SpacingMark)
            | (C::Prepend, _) => true,
            (C::Zwj, C::Pictographic) => joining,
            // flags are pairs
            (C::RegionalIndicator, C::RegionalIndicator) => indicators % 2 == 1,
            _ => false,
        };
        if !joined {
            return at;
        }
        joining = emoji && next == C::Zwj;
        emoji = next == C::Pictographic || (emoji && next == C::Extend);
        indicators = if next == C::RegionalIndicator { indicators + 1 } else { 0 };
        before = next;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_classes_known_without_searching_are_the_tables() {
        for c in (0..=0x10FFFF).filter_map(char::from_u32) {
            assert_eq!(class(c), searched(c), "{c:?}");
        }
    }

    #[test]
    fn a_character_alone_joins_nothing_by_the_table() {
        for c in (0..=0x10FFFF).filter_map(char::from_u32).filter(|&c| alone(c)) {
            assert!(matches!(class(c), Class::Other | Class::Pictographic), "{c:?}");
        }
    }
}
