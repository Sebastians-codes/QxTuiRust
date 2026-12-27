//! What a character is, by its Unicode general category. Std's `is_uppercase`,
//! `is_alphabetic` and `is_numeric` go by wider properties, which would class marks and
//! number signs differently in scores and highlighting.
//!
//! The units are UTF-16's, so half of a character past U+FFFF is `Other` and has no case.

mod table;

/// Ordered so that letters and digits come before [`Class::Space`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Upper,
    Lower,
    /// A letter without case, or in title case.
    Letter,
    /// A decimal digit.
    Digit,
    Space,
    Other,
}

#[inline]
pub fn class(unit: u16) -> Class {
    // Han is most of Chinese and Japanese text: not worth a search each time
    if IDEOGRAPHS.contains(&unit) {
        return Class::Letter;
    }
    match u8::try_from(unit) {
        Ok(b @ ..0x80) => match b {
            b'a'..=b'z' => Class::Lower,
            b'A'..=b'Z' => Class::Upper,
            b'0'..=b'9' => Class::Digit,
            b'\t'..=b'\r' | b' ' => Class::Space,
            _ => Class::Other,
        },
        // the accented letters of Latin-1, without the two signs among them
        Ok(0xc0..=0xde) if unit != 0xd7 => Class::Upper,
        Ok(0xdf..) if unit != 0xf7 => Class::Lower,
        // the runs start at U+0080, so every unit from there falls in one
        _ => table::RUNS[table::RUNS.partition_point(|&(start, _)| start <= unit) - 1].1,
    }
}

/// Whether a .NET regular expression's `\w` takes the unit: letters, nonspacing marks,
/// decimal digits and connector punctuation.
pub fn is_regex_word(unit: u16) -> bool {
    if unit < 0x80 {
        return (unit as u8).is_ascii_alphanumeric() || unit == u16::from(b'_');
    }
    let at = table::WORDS.partition_point(|&(start, _)| start <= unit);
    at > 0 && unit <= table::WORDS[at - 1].1
}

const IDEOGRAPHS: std::ops::Range<u16> = 0x4e00..0xa000;

/// From the CJK radicals to Vai, no script has case.
const UNCASED: std::ops::Range<u16> = 0x2e80..0xa640;

/// The unit in lower case, itself where it has none.
#[inline]
pub fn to_lower(unit: u16) -> u16 {
    if unit < 0x80 {
        return u16::from((unit as u8).to_ascii_lowercase());
    }
    // Latin-1 and CJK by range: std searches its tables for each
    if unit < 0x100 {
        let capital = (0xc0..=0xde).contains(&unit) && unit != 0xd7;
        return if capital { unit + 0x20 } else { unit };
    }
    if UNCASED.contains(&unit) {
        return unit;
    }
    let Some(c) = char::from_u32(u32::from(unit)) else { return unit };
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => u16::try_from(u32::from(l)).unwrap_or(unit),
        _ => unit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shortcuts_by_range_answer_as_the_tables_do() {
        for unit in 0x80..=u16::MAX {
            let at = table::RUNS.partition_point(|&(start, _)| start <= unit);
            assert_eq!(class(unit), table::RUNS[at - 1].1, "{unit:#x}");
            let lower =
                char::from_u32(u32::from(unit)).map(|c| c.to_lowercase().collect::<Vec<_>>());
            let want = match lower.as_deref() {
                Some(&[l]) => u16::try_from(u32::from(l)).unwrap_or(unit),
                _ => unit,
            };
            assert_eq!(to_lower(unit), want, "{unit:#x}");
        }
    }
}
