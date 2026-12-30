//! How many columns text takes on a terminal. Layout, wrapping and the cursor all go by this:
//! one wrong width shifts everything after it on the row.

use super::grapheme;
use super::marks::MARKS;

/// The columns `c` takes: 0 (a mark, a joiner, a selector), 1 or 2 (East Asian wide, most
/// emoji).
#[inline]
pub fn of(c: char) -> i32 {
    let cp = u32::from(c);
    // nothing below the first combining diacritic is anything but one column
    if cp < 0x300 {
        return 1;
    }
    // ideographs and kana, the commonest of the wide
    if matches!(cp, 0x3041..=0x3096 | 0x30A0..=0x30FF | 0x4E00..=0x9FFF) {
        return 2;
    }
    of_other(c)
}

/// The rest of [`of`], out of line: what comes before is answered in the caller's loop.
fn of_other(c: char) -> i32 {
    let cp = u32::from(c);
    // the fixed ranges miss most marks (Hebrew points, Arabic harakat, Devanagari signs,
    // kitty's placeholder diacritics…), which then took a column instead of sitting on the
    // letter before
    // no marks among the emoji and symbols of the second plane's blocks
    if is_zero_width(cp)
        || ((0x483..0x1F000).contains(&cp) && is_combining(c))
        || (cp >= 0x20000 && is_combining(c))
    {
        return 0;
    }
    if cp >= 0x1F000 {
        let wide = match cp {
            0x1F300..=0x1F64F | 0x1F680..=0x1F6FF => !is_text_style_symbol(cp),
            0x1F004 | 0x1F0CF | 0x1F18E | 0x1F191..=0x1F19A => true,
            // enclosed ideographs
            0x1F200..=0x1F202 | 0x1F210..=0x1F23B | 0x1F240..=0x1F248 => true,
            0x1F250..=0x1F251 | 0x1F260..=0x1F265 => true,
            // coloured circles and squares, supplemental and extended-A symbols
            0x1F7E0..=0x1F7EB | 0x1F7F0 | 0x1F900..=0x1F9FF | 0x1FA70..=0x1FAFF => true,
            // CJK extensions B to F
            0x20000..=0x3FFFD => true,
            _ => false,
        };
        return 1 + i32::from(wide);
    }
    let wide = matches!(cp,
        0x1100..=0x115F     // Hangul jamo
        | 0x2E80..=0x303E   // CJK radicals, kangxi, symbols
        | 0x3041..=0x33FF   // kana, hangul compat, CJK compat
        | 0x3400..=0x4DBF   // CJK extension A
        | 0x4E00..=0x9FFF   // CJK unified
        | 0xA000..=0xA4CF   // Yi
        | 0xAC00..=0xD7A3   // Hangul syllables
        | 0xF900..=0xFAFF   // CJK compat ideographs
        | 0xFE30..=0xFE4F   // CJK compat forms
        | 0xFF00..=0xFF60   // fullwidth forms
        | 0xFFE0..=0xFFE6   // fullwidth signs
    ) || is_wide_bmp_emoji(cp);
    1 + i32::from(wide)
}

/// Emoji below U+10000 that are drawn as emoji by default: ⭐ ⚡ ✅ ❌ ☕ ⌛ …
fn is_wide_bmp_emoji(cp: u32) -> bool {
    matches!(
        cp,
        0x231A..=0x231B | 0x2329..=0x232A | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE
        | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB
        | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA | 0x26F2..=0x26F3
        | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E
        | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C
        | 0x2B50 | 0x2B55
    )
}

/// Symbols inside the emoji blocks that are text style by default (🖼 🖥 🗑 🌡 🕹 …):
/// terminals draw them one column wide, and counting two shifts the rest of the line.
const TEXT_STYLE: [(u32, u32); 24] = [
    (0x1F321, 0x1F32C),
    (0x1F336, 0x1F336),
    (0x1F37D, 0x1F37D),
    (0x1F394, 0x1F39F),
    (0x1F3CB, 0x1F3CE),
    (0x1F3D4, 0x1F3DF),
    (0x1F3F1, 0x1F3F3),
    (0x1F3F5, 0x1F3F7),
    (0x1F43F, 0x1F43F),
    (0x1F441, 0x1F441),
    (0x1F4FD, 0x1F4FE),
    (0x1F53E, 0x1F54A),
    (0x1F54F, 0x1F54F),
    (0x1F568, 0x1F579),
    (0x1F57B, 0x1F594),
    (0x1F597, 0x1F5A3),
    (0x1F5A5, 0x1F5FA),
    (0x1F6C6, 0x1F6CB),
    (0x1F6CD, 0x1F6CF),
    (0x1F6D3, 0x1F6D4),
    (0x1F6D8, 0x1F6DB),
    (0x1F6E0, 0x1F6EA),
    (0x1F6ED, 0x1F6F3),
    (0x1F6FD, 0x1F6FF),
];

/// [`TEXT_STYLE`] as a bit for each of U+1F300 to U+1F6FF, as nearly every emoji asks.
const TEXT_STYLE_BITS: [u64; 16] = {
    let mut bits = [0; 16];
    let mut range = 0;
    while range < TEXT_STYLE.len() {
        let (mut at, to) = TEXT_STYLE[range];
        while at <= to {
            let bit = (at - 0x1F300) as usize;
            bits[bit / 64] |= 1 << (bit % 64);
            at += 1;
        }
        range += 1;
    }
    bits
};

/// `cp` is in U+1F300 to U+1F6FF.
fn is_text_style_symbol(cp: u32) -> bool {
    let bit = (cp - 0x1F300) as usize;
    TEXT_STYLE_BITS[bit / 64] & 1 << (bit % 64) != 0
}

fn is_zero_width(cp: u32) -> bool {
    matches!(
        cp,
        0x0300..=0x036F         // combining diacriticals
        | 0x20D0..=0x20FF       // combining marks for symbols
        | 0x200B..=0x200D       // zero-width space and joiners
        | 0xFE00..=0xFE0F       // variation selectors (❤️'s FE0F)
        | 0x1F3FB..=0x1F3FF     // skin tones: they fold into the emoji before
        | 0xE0020..=0xE007F     // tags: a region's flag spells its name with them
        | 0xE0100..=0xE01EF     // more variation selectors
        | 0xFEFF                // zero-width no-break
    )
}

/// Whether `c` is a nonspacing or enclosing mark (from U+0483; the ones below are in the
/// fixed ranges).
fn is_combining(c: char) -> bool {
    let cp = u32::from(c);
    let after = MARKS.partition_point(|&(from, _)| from <= cp);
    after > 0 && cp <= MARKS[after - 1].1
}

/// `false` only for characters that are never two columns wide, told without the tables: all
/// below the Hangul jamo, the punctuation and symbols up to the first emoji (the particles of
/// a moving picture are `•`), and the lines, blocks and braille frames are made of.
pub(super) const fn may_be_wide(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{115F}' | '\u{231A}'..)
        && !matches!(c, '\u{2500}'..='\u{259F}' | '\u{2800}'..='\u{28FF}')
}

/// Where the first cell's worth of `text` ends, and the columns it takes: a code point with
/// what has no column of its own behind it (marks, selectors, tags), and an emoji that is
/// written with several (👨‍👩‍👧, 👍🏽, a flag). A mark with nothing before it takes none and is
/// shown nowhere. What [`of_text`], wrapping, cutting and drawing all go by. `text` must not be
/// empty.
#[inline(always)]
pub(crate) fn unit(text: &str) -> (usize, i32) {
    let Some(c) = text.chars().next() else { return (0, 0) };
    let length = c.len_utf8();
    if begins_anew(&text.as_bytes()[length..]) { (length, of(c)) } else { looked_at(text, c) }
}

/// [`unit`] of `c` and the `rest` behind it, for a caller that has decoded `c` already: `text`
/// makes the two of them, and is asked for only where what follows needs a look.
#[inline(always)]
pub(super) fn unit_of<'a>(c: char, rest: &str, text: impl FnOnce() -> &'a str) -> (usize, i32) {
    if begins_anew(rest.as_bytes()) { (c.len_utf8(), of(c)) } else { looked_at(text(), c) }
}

/// [`unit`] where what comes after `c` has to be decoded.
#[inline(never)]
fn looked_at(text: &str, c: char) -> (usize, i32) {
    let columns = of(c);
    let alone = text[c.len_utf8()..]
        .chars()
        .next()
        .is_some_and(|next| of(next) > 0 && !(is_regional(c) && is_regional(next)));
    if alone || columns == 0 { (c.len_utf8(), columns) } else { with_the_rest(text, c, columns) }
}

/// Whether `rest` surely doesn't go on the character before it, told by its first bytes: below
/// U+0300, an ideograph, a Hangul syllable, or the punctuation that stands among ideographs.
/// Nearly all text, and no width to look up.
#[inline(always)]
pub(super) fn begins_anew(rest: &[u8]) -> bool {
    matches!(
        rest,
        [] | [..0xCC | 0xE4..=0xE9 | 0xEB | 0xEC, ..]
            | [0xE3, 0x80, ..0xAA, ..]
            | [0xE2, 0x80, 0x90..=0xA7, ..]
            | [0xE2, 0x84..=0xA3, ..]
            | [0xEF, 0xBC..=0xBD, ..]
    )
}

#[inline(never)]
fn with_the_rest(text: &str, first: char, columns: i32) -> (usize, i32) {
    let cluster = &text[..grapheme::first(text)];
    let mut end = first.len_utf8();
    let (mut after_joiner, mut selected, mut toned, mut pair) = (false, false, false, false);
    let mut joined = false;
    for c in cluster[end..].chars() {
        // these break a cluster, but are marks to the tables
        if matches!(c, '\u{200B}' | '\u{FEFF}') {
            break;
        }
        let second = is_regional(first) && is_regional(c) && !pair;
        if of(c) > 0 && !second {
            if !after_joiner {
                break;
            }
            joined = true;
        }
        pair |= second;
        after_joiner = c == '\u{200D}';
        selected |= c == '\u{FE0F}';
        toned |= matches!(c, '\u{1F3FB}'..='\u{1F3FF}');
        end += c.len_utf8();
    }
    let wide = pair
        || joined
        || (selected || toned && first >= '\u{2000}') && takes_emoji_presentation(first);
    (end, if wide { 2 } else { columns })
}

/// One of the letters two of which make a flag.
pub(crate) fn is_regional(c: char) -> bool {
    matches!(c, '\u{1F1E6}'..='\u{1F1FF}')
}

/// Whether `c` can be drawn as an emoji, two columns wide, by a selector or a skin tone.
fn takes_emoji_presentation(c: char) -> bool {
    matches!(
        u32::from(c),
        0x23 | 0x2A | 0x30..=0x39 | 0xA9 | 0xAE | 0x203C | 0x2049 | 0x2122 | 0x2139
        | 0x2194..=0x21AA | 0x2328 | 0x23CF | 0x23ED..=0x23EF | 0x23F1..=0x23F2
        | 0x23F8..=0x23FA | 0x24C2 | 0x25AA..=0x25AB | 0x25B6 | 0x25C0 | 0x25FB..=0x25FC
        | 0x2600..=0x27BF | 0x2934..=0x2935 | 0x2B05..=0x2B07 | 0x3030 | 0x303D | 0x3297
        | 0x3299 | 0x1F170..=0x1F171 | 0x1F17E..=0x1F17F | 0x1F202 | 0x1F237
        | 0x1F300..=0x1FAFF
    )
}

/// The columns a terminal that joins nothing gives the code points of a cluster: a skin tone
/// and each letter of a flag are emoji of their own to it.
pub(crate) fn of_parts(text: &str) -> i32 {
    text.chars()
        .map(|c| if is_regional(c) || matches!(c, '\u{1F3FB}'..='\u{1F3FF}') { 2 } else { of(c) })
        .sum()
}

/// The columns a run of text takes: what its [`unit`]s take.
pub fn of_text(text: &str) -> i32 {
    if text.is_ascii() {
        return text.len() as i32;
    }
    // all below U+0300, where each character has its column: a test of the bytes says so
    if text.bytes().all(|byte| byte < 0xCC) {
        return text.chars().count() as i32;
    }
    let mut total = 0;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        let rest = chars.as_str();
        let (length, columns) =
            unit_of(c, rest, || &text[text.len() - rest.len() - c.len_utf8()..]);
        if length > c.len_utf8() {
            chars = rest[length - c.len_utf8()..].chars();
        }
        total += columns;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::super::{
        buffer::{CellBuffer, TextStyle},
        grapheme, text, wrap,
    };
    use super::*;

    #[test]
    fn what_is_taken_to_begin_anew_has_columns_of_its_own_and_is_no_half_of_a_flag() {
        let mut bytes = [0; 4];
        for c in (0..=0x10FFFF).filter_map(char::from_u32) {
            if begins_anew(c.encode_utf8(&mut bytes).as_bytes()) {
                assert!(of(c) > 0 && !is_regional(c), "{:X}", u32::from(c));
            }
        }
    }

    #[test]
    fn every_narrow_sign_that_can_be_an_emoji_is_two_columns_with_a_skin_tone() {
        let mut signs = 0;
        let narrow = |c: &char| of(*c) == 1 && !is_regional(*c) && !c.is_control();
        for c in (' '..=char::MAX).filter(narrow) {
            // below U+2000 are digits and ©, which a tone doesn't make an emoji of
            let sign = c >= '\u{2000}' && takes_emoji_presentation(c);
            let tones = if sign { '\u{1F3FB}'..='\u{1F3FF}' } else { '\u{1F3FB}'..='\u{1F3FB}' };
            for tone in tones {
                let text: String = [c, tone].into_iter().collect();
                assert_eq!(of_text(&text), if sign { 2 } else { 1 }, "{text:?}");
                if sign {
                    assert_eq!(unit(&text), (text.len(), 2), "{text:?}");
                }
            }
            signs += i32::from(sign);
        }
        // hyq's count: a sign more or less and the two drift apart
        assert_eq!(signs, 1359);
    }

    #[test]
    fn combining_marks_outside_the_basic_block_are_zero_width() {
        for c in ['\u{0592}', '\u{064E}', '\u{0483}', '\u{0951}', '\u{1D185}'] {
            assert_eq!(of(c), 0, "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn every_wide_character_may_be_wide() {
        for c in ('\0'..=char::MAX).filter(|&c| of(c) == 2) {
            assert!(may_be_wide(c), "U+{:04X}", u32::from(c));
        }
    }

    #[test]
    fn of_text_measures_columns() {
        for (text, columns) in [
            ("abc", 3),
            ("你好", 4),
            ("ｱｲ", 2),
            ("a\u{301}", 1),
            ("👍", 2),
            ("👨\u{200D}👩\u{200D}👧", 2),
            ("", 0),
        ] {
            assert_eq!(of_text(text), columns, "{text:?}");
        }
    }

    #[test]
    fn a_flag_spelled_with_tags_is_as_wide_as_its_black_flag() {
        let scotland = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}";
        assert_eq!(of_text(scotland), 2);
        assert!(('\u{E0020}'..='\u{E007F}').all(|tag| of(tag) == 0));
        assert_eq!((grapheme::first(scotland), grapheme::count(scotland)), (scotland.len(), 1));

        // painted, wrapped and cut as the two columns it is
        let mut buffer = CellBuffer::new(8, 1);
        assert_eq!(buffer.write_text(0, 0, &format!("{scotland}|"), TextStyle::default()), 3);
        assert_eq!(buffer.get(2, 0).map(|cell| cell.ch()), Some('|'));
        assert_eq!(
            wrap::wrap(&format!("ab{scotland}cd"), 4),
            [format!("ab{scotland}"), "cd".into()]
        );
        assert_eq!(text::ellipsize(&format!("{scotland}abc"), 4), format!("{scotland}a…"));
        assert_eq!(text::ellipsize(&format!("ab{scotland}c"), 4), "ab…");
    }

    #[test]
    fn the_bits_are_the_text_style_ranges() {
        for cp in 0x1F300..0x1F700 {
            let listed = TEXT_STYLE.iter().any(|&(from, to)| (from..=to).contains(&cp));
            assert_eq!(is_text_style_symbol(cp), listed, "U+{cp:04X}");
        }
    }

    #[test]
    fn text_style_symbols_are_narrow_and_emoji_style_wide() {
        for (text, columns) in [
            ("🖼", 1),
            ("🖥", 1),
            ("🗑", 1),
            ("🌡", 1),
            ("🕹", 1),
            ("🌺", 2),
            ("📎", 2),
            ("🚀", 2),
            ("😀", 2),
            ("⭐", 2),
            ("✅", 2),
            ("☕", 2),
            ("🟢", 2),
            ("☀", 1),
            ("✓", 1),
            ("🙌🏾", 2),
            ("❤\u{FE0F}", 2),
        ] {
            assert_eq!(of_text(text), columns, "{text:?}");
        }
    }

    #[test]
    fn character_widths() {
        assert_eq!((of('你'), of('a'), of('\u{301}')), (2, 1, 0));
    }
}
