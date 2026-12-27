//! Scripts: a module's name, then lines of words. Words in double quotes are texts. The C# side
//! reads the same (parity/oracle/Script.cs).

use std::fmt::{Display, Write};

pub struct Script {
    module: &'static str,
    lines: Vec<String>,
}

impl Script {
    pub fn new(module: &'static str) -> Self {
        Self { module, lines: Vec::new() }
    }

    /// Adds a line: what it does, then its words (texts through [`Script::quote`]).
    pub fn push(&mut self, line: impl Into<String>) {
        let line = line.into();
        debug_assert!(!line.contains('\n'), "a script line holds no newline: quote the text");
        self.lines.push(line);
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub(crate) fn request(&self) -> Vec<u8> {
        let mut out = self.module.to_owned();
        for l in &self.lines {
            out.push('\n');
            out.push_str(l);
        }
        out.into_bytes()
    }

    pub(crate) fn tail(&self, n: usize) -> String {
        self.lines[self.lines.len().saturating_sub(n)..].join("\n")
    }

    /// A text as a script word.
    pub fn quote(text: &str) -> impl Display {
        let mut out = String::from("\"");
        for c in text.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if c.is_control() || !c.is_ascii() => {
                    _ = write!(out, "\\u{{{:x}}}", c as u32);
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
}

/// One line, read word by word.
pub struct Line {
    words: Vec<String>,
    at: usize,
}

impl Line {
    pub fn new(s: &str) -> Self {
        let mut words = Vec::new();
        let mut chars = s.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c == ' ' {
                chars.next();
                continue;
            }
            let mut word = String::new();
            if c == '"' {
                chars.next();
                while let Some(c) = chars.next().filter(|&c| c != '"') {
                    if c != '\\' {
                        word.push(c);
                        continue;
                    }
                    match chars.next() {
                        Some('u') => {
                            let hex: String =
                                chars.by_ref().skip(1).take_while(|&c| c != '}').collect();
                            let cp = u32::from_str_radix(&hex, 16).expect("a hex code point");
                            word.push(char::from_u32(cp).expect("a character"));
                        }
                        Some(c) => word.push(c),
                        None => panic!("an escape cut short: {s}"),
                    }
                }
            } else {
                while let Some(c) = chars.next_if(|&c| c != ' ') {
                    word.push(c);
                }
            }
            words.push(word);
        }
        Self { words, at: 1 }
    }

    /// What the line does: its first word.
    pub fn verb(&self) -> &str {
        &self.words[0]
    }

    pub fn more(&self) -> bool {
        self.at < self.words.len()
    }

    pub fn text(&mut self) -> &str {
        self.at += 1;
        &self.words[self.at - 1]
    }

    pub fn int(&mut self) -> i32 {
        self.text().parse().expect("a whole number")
    }

    pub fn float(&mut self) -> f32 {
        self.text().parse().expect("a number")
    }

    pub fn bool(&mut self) -> bool {
        self.int() != 0
    }
}
