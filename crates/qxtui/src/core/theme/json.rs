//! Just enough JSON to read a theme file: strict, but for comments and trailing commas.

use std::borrow::Cow;

/// How deep arrays and objects may nest.
const MAX_DEPTH: u32 = 64;

/// A value and the text it was read from.
pub(super) struct Json<'a> {
    pub raw: &'a str,
    pub value: Value<'a>,
    items: Vec<Json<'a>>,
    keys: Vec<Cow<'a, str>>,
}

pub(super) enum Value<'a> {
    Null,
    Bool(bool),
    Number,
    String(Cow<'a, str>),
    Array,
    Object,
}

impl<'a> Json<'a> {
    /// The elements of an array.
    pub fn items(&self) -> &[Json<'a>] {
        &self.items
    }

    /// The members of an object, in the order written, repeats and all.
    pub fn members(&self) -> impl Iterator<Item = (&str, &Json<'a>)> {
        self.keys.iter().map(|k| &**k).zip(&self.items)
    }

    /// The last member of this name.
    pub fn get(&self, name: &str) -> Option<&Json<'a>> {
        let at = self.keys.iter().rposition(|k| k == name)?;
        Some(&self.items[at])
    }

    pub fn str(&self) -> Option<&str> {
        match &self.value {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// How a message shows a value: a string bare, anything else as written.
    pub fn shown(&self) -> &str {
        match &self.value {
            Value::Null => "",
            Value::Bool(true) => "True",
            Value::Bool(false) => "False",
            Value::String(s) => s,
            Value::Number | Value::Array | Value::Object => self.raw,
        }
    }
}

/// Reads one value and nothing after it. The error says what is wrong and at which byte.
pub(super) fn parse(text: &str) -> Result<Json<'_>, String> {
    let mut reader = Reader { text, at: 0 };
    reader.space()?;
    let value = reader.value(0)?;
    reader.space()?;
    if reader.at < text.len() {
        return Err(reader.wrong("text after the value"));
    }
    Ok(value)
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn wrong(&self, what: &str) -> String {
        format!("{what} at byte {}", self.at)
    }

    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn take(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    /// Skips blanks and comments.
    fn space(&mut self) -> Result<(), String> {
        loop {
            match self.peek() {
                Some(b' ' | b'\t' | b'\n' | b'\r') => self.at += 1,
                Some(b'/') => self.comment()?,
                _ => return Ok(()),
            }
        }
    }

    fn comment(&mut self) -> Result<(), String> {
        let rest = &self.text[self.at..];
        if let Some(body) = rest.strip_prefix("/*") {
            let end = body.find("*/").ok_or_else(|| self.wrong("a comment without an end"))?;
            self.at += end + 4;
        } else if let Some(body) = rest.strip_prefix("//") {
            let end = body.find(['\n', '\r', '\u{2028}', '\u{2029}']).unwrap_or(body.len());
            self.at += end + 2;
            // the two separators are line ends to some readers and not to others
            if body[end..].starts_with(['\u{2028}', '\u{2029}']) {
                return Err(self.wrong("a line separator in a comment"));
            }
        } else {
            return Err(self.wrong("a stray /"));
        }
        Ok(())
    }

    fn value(&mut self, depth: u32) -> Result<Json<'a>, String> {
        let from = self.at;
        let mut items = Vec::new();
        let mut keys = Vec::new();
        let value = match self.peek() {
            Some(open @ (b'{' | b'[')) => {
                if depth == MAX_DEPTH {
                    return Err(self.wrong("too deeply nested"));
                }
                self.at += 1;
                let object = open == b'{';
                let close = if object { b'}' } else { b']' };
                loop {
                    self.space()?;
                    if self.take(close) {
                        break;
                    }
                    if object {
                        if self.peek() != Some(b'"') {
                            return Err(self.wrong("a name was expected"));
                        }
                        keys.push(self.string()?);
                        self.space()?;
                        if !self.take(b':') {
                            return Err(self.wrong("a colon was expected"));
                        }
                        self.space()?;
                    }
                    items.push(self.value(depth + 1)?);
                    self.space()?;
                    if !self.take(b',') {
                        if self.take(close) {
                            break;
                        }
                        return Err(self.wrong("a comma was expected"));
                    }
                }
                if object { Value::Object } else { Value::Array }
            }
            Some(b'"') => Value::String(self.string()?),
            Some(b'-' | b'0'..=b'9') => {
                self.number()?;
                Value::Number
            }
            _ => {
                let words = [
                    ("true", Value::Bool(true)),
                    ("false", Value::Bool(false)),
                    ("null", Value::Null),
                ];
                let rest = &self.text[self.at..];
                let (word, value) = words
                    .into_iter()
                    .find(|(word, _)| rest.starts_with(word))
                    .ok_or_else(|| self.wrong("a value was expected"))?;
                self.at += word.len();
                value
            }
        };
        Ok(Json { raw: &self.text[from..self.at], value, items, keys })
    }

    fn digits(&mut self) -> Result<(), String> {
        let from = self.at;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        if self.at == from { Err(self.wrong("a digit was expected")) } else { Ok(()) }
    }

    fn number(&mut self) -> Result<(), String> {
        self.take(b'-');
        if !self.take(b'0') {
            self.digits()?;
        }
        if self.take(b'.') {
            self.digits()?;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            self.digits()?;
        }
        // a number ends where a value may: not in "01" or "1x"
        match self.peek() {
            None | Some(b' ' | b'\t' | b'\n' | b'\r' | b',' | b'}' | b']' | b'/') => Ok(()),
            _ => Err(self.wrong("a number runs on")),
        }
    }

    /// A string, from its opening quote. Half a surrogate pair reads as U+FFFD. One without
    /// an escape is the text's own and is not copied.
    fn string(&mut self) -> Result<Cow<'a, str>, String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let text = self.text;
            let rest = &text[self.at..];
            let plain = rest
                .bytes()
                .position(|b| matches!(b, b'"' | b'\\' | ..b' '))
                .ok_or_else(|| self.wrong("a string without an end"))?;
            self.at += plain;
            if self.take(b'"') {
                // nothing yet means no escape so far: every one adds a character
                if out.is_empty() {
                    return Ok(Cow::Borrowed(&rest[..plain]));
                }
                out.push_str(&rest[..plain]);
                return Ok(Cow::Owned(out));
            }
            out.push_str(&rest[..plain]);
            if !self.take(b'\\') {
                return Err(self.wrong("a control character in a string"));
            }
            let escape = self.peek();
            self.at += 1;
            out.push(match escape {
                Some(c @ (b'"' | b'\\' | b'/')) => char::from(c),
                Some(b'b') => '\u{8}',
                Some(b'f') => '\u{c}',
                Some(b'n') => '\n',
                Some(b'r') => '\r',
                Some(b't') => '\t',
                Some(b'u') => self.unicode()?,
                _ => return Err(self.wrong("an unknown escape")),
            });
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let hex = self.text.get(self.at..self.at + 4);
        let hex = hex.filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
        let unit = hex.and_then(|h| u32::from_str_radix(h, 16).ok());
        let unit = unit.ok_or_else(|| self.wrong("four hex digits were expected"))?;
        self.at += 4;
        Ok(unit)
    }

    fn unicode(&mut self) -> Result<char, String> {
        let unit = self.hex4()?;
        if (0xD800..0xDC00).contains(&unit) && self.text[self.at..].starts_with("\\u") {
            let back = self.at;
            self.at += 2;
            let low = self.hex4()?;
            if (0xDC00..0xE000).contains(&low) {
                let pair = 0x1_0000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                return Ok(char::from_u32(pair).unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            self.at = back;
        }
        Ok(char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER))
    }
}
