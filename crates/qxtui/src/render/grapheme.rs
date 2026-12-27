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
    let cp = u32::from(c);
    let after = BREAKS.partition_point(|&(from, ..)| from <= cp);
    match BREAKS[..after].last() {
        Some(&(_, to, class)) if cp <= to => class,
        _ => Class::Other,
    }
}

/// The bytes the first cluster of `text` takes; 0 for no text.
pub fn first(text: &str) -> usize {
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
