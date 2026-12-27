//! Letters and numbers read as names in theme files and shortcuts are: culture-free, one
//! character for one.

use std::borrow::Cow;

/// A number as a theme file may write it: blanks around it and NULs after it are let be, and
/// in decimal it may have a sign.
pub(crate) fn number(text: &str, radix: u32) -> Option<i64> {
    let blank = |c: char| matches!(c, ' ' | '\t'..='\r');
    let digits = text.trim_end_matches('\0').trim_matches(blank);
    let (negative, digits) = match digits.strip_prefix(['+', '-']) {
        Some(rest) if radix == 10 => (digits.starts_with('-'), rest),
        _ => (false, digits),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let value = i64::from_str_radix(digits, radix).ok()?;
    Some(if negative { -value } else { value })
}

/// Lowercase letter by letter, as names are compared: no context, one for one.
pub(crate) fn lower(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .map(|c| {
            let mut low = c.to_lowercase();
            match (low.next(), low.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

/// `c` in upper case where that is one character, else as it is.
pub(crate) fn upper(c: char) -> char {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// A line of text as a painter that measures it first writes it: a tab is one blank, so the
/// columns it takes are the one counted.
pub(crate) fn one_line(text: &str) -> Cow<'_, str> {
    if text.contains('\t') { Cow::Owned(text.replace('\t', " ")) } else { Cow::Borrowed(text) }
}
