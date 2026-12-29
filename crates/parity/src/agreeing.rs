//! Text that both sides show alike: the port keeps a character of several code points whole,
//! where the C# counts and shows its parts (parity/DIVERGENCES.md).

use qxtui::render::width;

/// `text` without the characters that would make the two differ, for a script whose answers
/// tell: a selector or skin tone behind a narrow character, the second letter of a flag, and a
/// character with a width behind a joiner unless both sides of it are wide emoji.
///
/// Its rules are its own, and ask the port nothing but the width of one code point (which the
/// width script checks for every one): a filter that asked how the port joins would hide a
/// break there.
pub fn agreeing(text: &str) -> String {
    let regional = |c| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let emoji = |c| ('\u{1F300}'..'\u{20000}').contains(&c) && width::of(c) == 2;
    let widening = |c| matches!(c, '\u{FE0F}' | '\u{1F3FB}'..='\u{1F3FF}');
    let mut kept = String::new();
    // the last character with a width, and whether a joiner stands behind it
    let mut base = None;
    let mut joined = false;
    for c in text.chars() {
        if width::of(c) > 0 {
            let flag = regional(c) && base.is_some_and(regional);
            // an emoji joins behind one joiner, a selector or skin tone before it at most
            let between = kept.rfind(|c| width::of(c) > 0).map_or("", |at| &kept[at..]);
            let mut between = between.chars().skip(1).skip_while(|&c| widening(c));
            let joins = between.next() == Some('\u{200D}') && between.next().is_none();
            if flag || (joined && !(joins && emoji(c) && base.is_some_and(emoji))) {
                continue;
            }
            base = Some(c);
            joined = false;
        } else if widening(c) {
            if base.is_some_and(|base| width::of(base) == 1) {
                continue;
            }
        } else if c == '\u{200D}' {
            joined = true;
        }
        kept.push(c);
    }
    // a joiner at the end loses the C# the first character of what is put behind
    if joined {
        let from = kept.rfind(|c| width::of(c) > 0).unwrap_or(0);
        let tail: String = kept[from..].chars().filter(|&c| c != '\u{200D}').collect();
        kept.replace_range(from.., &tail);
    }
    kept
}
