//! Reads the JSON a compositor answers with.

use std::iter::Peekable;
use std::str::Chars;

#[derive(Debug, PartialEq)]
pub enum Json {
    /// `null`
    Word,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Option<Json> {
        value(&mut text.chars().peekable(), 0)
    }

    pub fn get(&self, name: &str) -> Option<&Json> {
        match self {
            Json::Object(members) => members.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Json::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Json::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn is_true(&self) -> bool {
        matches!(self, Json::Bool(true))
    }

    pub fn list(&self) -> &[Json] {
        match self {
            Json::List(values) => values,
            _ => &[],
        }
    }
}

fn blanks(chars: &mut Peekable<Chars<'_>>) {
    while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
}

fn value(chars: &mut Peekable<Chars<'_>>, depth: u32) -> Option<Json> {
    // far deeper than any answer goes: a broken one must not overflow the stack
    if depth > 64 {
        return None;
    }
    blanks(chars);
    match *chars.peek()? {
        '{' | '[' => {
            let object = chars.next() == Some('{');
            let (mut members, mut values) = (Vec::new(), Vec::new());
            loop {
                blanks(chars);
                if chars.next_if_eq(&if object { '}' } else { ']' }).is_some() {
                    break;
                }
                if object {
                    let Json::Text(name) = value(chars, depth + 1)? else { return None };
                    blanks(chars);
                    chars.next_if_eq(&':')?;
                    members.push((name, value(chars, depth + 1)?));
                } else {
                    values.push(value(chars, depth + 1)?);
                }
                blanks(chars);
                chars.next_if_eq(&',');
            }
            Some(if object { Json::Object(members) } else { Json::List(values) })
        }
        '"' => {
            chars.next();
            let mut text = String::new();
            loop {
                match chars.next()? {
                    '"' => return Some(Json::Text(text)),
                    // window titles are the only strings with escapes, and nothing reads them
                    '\\' => text.push(chars.next()?),
                    c => text.push(c),
                }
            }
        }
        _ => {
            let mut word = String::new();
            while let Some(c) = chars.next_if(|c| c.is_ascii_alphanumeric() || "+-.".contains(*c)) {
                word.push(c);
            }
            match word.as_str() {
                "null" => Some(Json::Word),
                "true" | "false" => Some(Json::Bool(word == "true")),
                _ => word.parse().ok().map(Json::Number),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_and_a_broken_one_is_none() {
        let text = r#"[{"pid": 12, "at": [3, -4.5], "title": "a \"b\" }", "x": null, "y": {}}]"#;
        let json = Json::parse(text).unwrap();
        let first = &json.list()[0];
        assert_eq!(first.get("pid").and_then(Json::number), Some(12.0));
        assert_eq!(first.get("at").unwrap().list()[1].number(), Some(-4.5));
        assert_eq!(first.get("title"), Some(&Json::Text("a \"b\" }".into())));
        assert_eq!(first.get("absent"), None);
        for broken in ["", "{", "[1,", "{\"a\" 1}", "nope", &"[".repeat(100_000)] {
            assert_eq!(Json::parse(broken), None);
        }
    }
}
