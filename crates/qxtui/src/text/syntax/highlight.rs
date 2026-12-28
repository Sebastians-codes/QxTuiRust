//! A line-at-a-time tokenizer: enough to tell code from strings and comments, members from
//! types, keys from values, tags from text; not a parser. Only a block open across lines
//! carries over, which is also all a diff hunk could tell it. Offsets are bytes.

use std::sync::{Arc, Mutex, PoisonError};

use super::TokenKind;
use super::language::{self, Language, Mode, is_control_word, is_jump_word};
use super::patterns;
use crate::text::chars::{Class, class, to_lower};
use crate::text::find;

/// A coloured run of a line, in bytes. Text between tokens stays plain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub len: usize,
    pub kind: TokenKind,
}

/// The block state a text starts in.
pub const START: i32 = -1;

/// Lines longer than this, in UTF-16 units, get no tokens from a direct call: minified files are not worth a frame.
const MAX_LINE: usize = 2000;
/// How deep holes nest: each level is a recursion. A level takes at least two characters, so a
/// line of [`MAX_LINE`] never gets here.
const MAX_HOLES: usize = 1000;

/// The tokens of a line from `start` on, written into `into` (cleared first) in order. `block`
/// carries an open multi-line construct to the next line; start it at [`START`].
pub fn tokenize(
    line: &str,
    start: usize,
    language: &Language,
    block: &mut i32,
    into: &mut Vec<Token>,
) {
    if line.len() > MAX_LINE && line.encode_utf16().count() > MAX_LINE {
        into.clear();
        return;
    }
    tokenize_any_length(line, start, language, block, into);
}

/// [`tokenize`] for a caller that has cut the line to a length of its own.
pub(super) fn tokenize_any_length(
    line: &str,
    start: usize,
    language: &Language,
    block: &mut i32,
    into: &mut Vec<Token>,
) {
    into.clear();
    match &language.scanner {
        Some(own) => own(line, start, block, into),
        None => scan(line, start, language, block, into),
    }
    apply_rules(line, start, language, into);
    annotate(line, into);
    into.sort_unstable_by_key(|t| t.start);
}

fn scan(line: &str, start: usize, language: &Language, block: &mut i32, tokens: &mut Vec<Token>) {
    match language.mode {
        Mode::Markup => markup(line, start, language, block, tokens),
        Mode::Markdown => markdown_line(line, start, language, block, tokens),
        Mode::Diff => diff_line(line, start, tokens),
        mode => {
            code(line, start, line.len(), language, block, tokens, 0);
            match mode {
                Mode::Json => json_keys(line, tokens),
                Mode::Yaml => yaml_keys(line, start, tokens),
                Mode::Toml => toml_keys(line, start, tokens),
                Mode::Css => css_line(line, start, tokens),
                _ => {}
            }
        }
    }
}

fn push(tokens: &mut Vec<Token>, start: usize, len: usize, kind: TokenKind) {
    tokens.push(Token { start, len, kind });
}

/// Every line of a text highlighted in order (a block comment open on one line carries to the
/// next). No language: no tokens.
pub fn highlight<S: AsRef<str>>(lines: &[S], language: Option<&Language>) -> Vec<Vec<Token>> {
    let mut block = START;
    lines
        .iter()
        .map(|line| {
            let mut tokens = Vec::new();
            if let Some(language) = language {
                tokenize(line.as_ref(), 0, language, &mut block, &mut tokens);
            }
            tokens
        })
        .collect()
}

/// Highlights a text given one line after the other.
pub struct Highlighter {
    language: Option<Arc<Language>>,
    block: i32,
}

impl Highlighter {
    /// No language: every line plain.
    pub fn new(language: Option<Arc<Language>>) -> Self {
        Self { language, block: START }
    }

    /// The tokens of the next line, in order.
    pub fn line(&mut self, line: &str) -> Vec<Token> {
        let mut tokens = Vec::new();
        if let Some(language) = &self.language {
            tokenize(line, 0, language, &mut self.block, &mut tokens);
        }
        tokens
    }
}

// ---- characters ------------------------------------------------------

/// A character as the UTF-16 unit the character tables take: past U+FFFF, half a pair.
pub(super) fn unit(c: char) -> u16 {
    u16::try_from(u32::from(c)).unwrap_or(0xD800)
}

pub(super) fn is_digit(c: char) -> bool {
    class(unit(c)) == Class::Digit
}

fn is_letter(c: char) -> bool {
    matches!(class(unit(c)), Class::Upper | Class::Lower | Class::Letter)
}

fn is_letter_or_digit(c: char) -> bool {
    is_letter(c) || is_digit(c)
}

// code is mostly ASCII, where the classes are ranges

fn is_word_start(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphabetic() || c == '_' } else { is_letter(c) }
}

fn is_word_char(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphanumeric() || c == '_' } else { is_letter_or_digit(c) }
}

fn char_at(line: &str, i: usize) -> Option<char> {
    line.get(i..)?.chars().next()
}

fn char_before(line: &str, i: usize) -> Option<char> {
    line[..i].chars().next_back()
}

/// Whether `text` stands at `i`. An empty text, which an application's language can give, is
/// nowhere: found everywhere it would open blocks that take nothing, over and over.
fn matches_at(line: &str, i: usize, text: &str) -> bool {
    // asked at every place of a line: the first byte turns most down before a call to compare
    line.as_bytes().get(i..).is_some_and(|rest| {
        text.as_bytes()
            .first()
            .is_some_and(|first| rest.first() == Some(first) && rest.starts_with(text.as_bytes()))
    })
}

/// Where `marker` first is in `text`; an empty one is nowhere. The standard library's substring
/// search sets itself up for long needles and texts; these are a few bytes in a line.
fn find_marker(text: &str, marker: &str) -> Option<usize> {
    let (text, marker) = (text.as_bytes(), marker.as_bytes());
    let &first = marker.first()?;
    let mut from = 0;
    while let Some(at) = find::either(&text[from..], first, first) {
        if text[from + at..].starts_with(marker) {
            return Some(from + at);
        }
        from += at + 1;
    }
    None
}

/// Whether `c` is one of `set`'s characters: nearly all are ASCII, which is a byte.
fn has(set: &str, c: char) -> bool {
    match u8::try_from(c) {
        Ok(byte @ ..0x80) => set.as_bytes().contains(&byte),
        _ => set.contains(c),
    }
}

fn word_end(line: &str, i: usize) -> usize {
    let bytes = &line.as_bytes()[i..];
    let plain = bytes.iter().position(|&b| !(b.is_ascii_alphanumeric() || b == b'_'));
    let Some(plain) = plain else { return line.len() };
    let at = i + plain;
    if bytes[plain].is_ascii() {
        return at;
    }
    line[at..].find(|c| !is_word_char(c)).map_or(line.len(), |n| at + n)
}

// ---- rules of an application's own -----------------------------------

fn apply_rules(line: &str, start: usize, language: &Language, tokens: &mut Vec<Token>) {
    let mut spans = Vec::new();
    for rule in &language.rules {
        spans.clear();
        (rule.find)(line, start, &mut spans);
        for span in &spans {
            if span.is_empty() || line.get(span.clone()).is_none() {
                continue;
            }
            if rule.inside_text || !in_text(tokens, span.start) {
                override_with(tokens, span.start, span.len(), rule.kind);
            }
        }
    }
}

/// Whether a position lies in a comment or a string.
fn in_text(tokens: &[Token], at: usize) -> bool {
    tokens.iter().find(|t| at >= t.start && at < t.start + t.len).is_some_and(|t| {
        matches!(t.kind, TokenKind::Comment | TokenKind::DocComment | TokenKind::String)
    })
}

/// Replaces whatever tokens overlap a span with one token of a kind.
fn override_with(tokens: &mut Vec<Token>, start: usize, len: usize, kind: TokenKind) {
    if len == 0 {
        return;
    }
    tokens.retain(|t| !(t.start < start + len && t.start + t.len > start));
    push(tokens, start, len, kind);
}

// ---- one language inside another -------------------------------------
//
// The state carried from line to line is one int. Inside a Markdown fence or an HTML
// <script>/<style> it holds three things: which host construct is open, which language is
// inside it, and that language's own open block. The int has a bit for the host; a language
// with more than two constructs takes a slot for each further pair of them.

const EMBED_BASE: i32 = 1 << 16;
const EMBED_SLOTS: usize = 512;

static EMBEDDED: Mutex<Vec<(Arc<Language>, usize)>> = Mutex::new(Vec::new());

fn embed(host: usize, inner: &Arc<Language>, inner_block: i32) -> i32 {
    let mut embedded = EMBEDDED.lock().unwrap_or_else(PoisonError::into_inner);
    let pair = host / 2;
    let id = match embedded.iter().position(|(l, p)| Arc::ptr_eq(l, inner) && *p == pair) {
        Some(id) => id,
        None if embedded.len() >= EMBED_SLOTS => return START,
        None => {
            embedded.push((Arc::clone(inner), pair));
            embedded.len() - 1
        }
    };
    // the bit is 0 or 1 and the id below the slots: both fit
    (EMBED_BASE + (host % 2 + 2 * id) as i32)
        .wrapping_add((2 * EMBED_SLOTS as i32).wrapping_mul(inner_block.wrapping_add(1)))
}

fn unembed(block: i32) -> Option<(usize, Arc<Language>, i32)> {
    let v = usize::try_from(block.checked_sub(EMBED_BASE)?).ok()?;
    let embedded = EMBEDDED.lock().unwrap_or_else(PoisonError::into_inner);
    let (inner, pair) = embedded.get(v / 2 % EMBED_SLOTS)?;
    Some((v % 2 + 2 * pair, Arc::clone(inner), (v / (2 * EMBED_SLOTS)) as i32 - 1))
}

/// The language a block state is inside of, when the line it applies to belongs to another
/// language than the file's (a fence in Markdown, a script in HTML).
pub fn embedded_in(block: i32) -> Option<Arc<Language>> {
    unembed(block).map(|(_, inner, _)| inner)
}

// ---- inside comments and strings -------------------------------------

/// TODO and its kin inside comments, URLs inside comments and strings: carved out of the token
/// they sit in.
fn annotate(line: &str, tokens: &mut Vec<Token>) {
    // pieces cut off are appended: not looked at again
    for t in 0..tokens.len() {
        let token = tokens[t];
        let comment = matches!(token.kind, TokenKind::Comment | TokenKind::DocComment);
        if (!comment && token.kind != TokenKind::String) || token.len < 4 {
            continue;
        }
        let Some(text) = line.get(token.start..token.start + token.len) else { continue };
        if comment {
            patterns::comment_markers(text, |m| {
                carve(tokens, token.start + m.start, m.len(), TokenKind::Marker)
            });
        }
        if find_marker(text, "://").is_some() {
            patterns::urls(text, |m| {
                carve(tokens, token.start + m.start, m.len(), TokenKind::Link)
            });
        }
    }
}

/// Cuts `[at, at + len)` out of the token it lies in as a token of its own kind; what is left on
/// either side keeps its kind.
fn carve(tokens: &mut Vec<Token>, at: usize, len: usize, kind: TokenKind) {
    let Some(i) = tokens.iter().position(|host| {
        !matches!(host.kind, TokenKind::Marker | TokenKind::Link)
            && at >= host.start
            && at + len <= host.start + host.len
    }) else {
        return;
    };
    let host = tokens[i];
    let (head, tail) = (at - host.start, host.start + host.len - (at + len));
    tokens[i] = Token { start: at, len, kind };
    if head > 0 {
        push(tokens, host.start, head, host.kind);
    }
    if tail > 0 {
        push(tokens, at + len, tail, host.kind);
    }
}

// ---- diff ------------------------------------------------------------

fn diff_line(line: &str, start: usize, tokens: &mut Vec<Token>) {
    let text = &line[start.min(line.len())..];
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| text.starts_with(p));
    let kind = if text.is_empty() {
        return;
    } else if starts(&["@@"]) {
        TokenKind::Function
    } else if starts(&[
        "+++",
        "---",
        "diff ",
        "index ",
        "new file",
        "deleted file",
        "rename ",
        "similarity ",
        "Binary ",
    ]) {
        TokenKind::Directive
    } else if text.starts_with('+') {
        TokenKind::Inserted
    } else if text.starts_with('-') {
        TokenKind::Deleted
    } else if text.starts_with('\\') {
        TokenKind::Comment
    } else {
        return;
    };
    push(tokens, start, text.len(), kind);
}

// ---- code ------------------------------------------------------------

/// The ASCII bytes, as bits, that a comment, a string, a variable or a directive of the language
/// can begin with.
fn starts(language: &Language) -> u128 {
    // one plain loop for each: chained iterators cost several times as much, on every line
    let mut bits = 0;
    let mut marker = |marker: &str| {
        if let Some(&b @ ..0x80) = marker.as_bytes().first() {
            bits |= 1 << b;
        }
    };
    for block in &language.blocks {
        marker(&block.open);
    }
    for comment in &language.line_comments {
        marker(comment);
    }
    let sets = [
        &language.string_prefixes,
        &language.quotes,
        &language.variable_prefixes,
        &language.directive_chars,
    ];
    for set in sets {
        for b in set.bytes() {
            if b.is_ascii() {
                bits |= 1 << b;
            }
        }
    }
    bits |= u128::from(language.lifetimes) << b'\'';
    bits |= u128::from(language.symbols) << b':';
    bits
}

/// Reads `line[start..end]` as code. No token passes `end`: what follows belongs to whoever
/// asked (the string around a hole, the markup around a script).
fn code(
    line: &str,
    start: usize,
    end: usize,
    language: &Language,
    block: &mut i32,
    tokens: &mut Vec<Token>,
    holes: usize,
) {
    let mut i = start;
    let mut naming = false; // the last word was a definer: the next one is a function's name
    let starts = starts(language);
    while i < end {
        if *block != START {
            i = finish_block(line, i, end, language, block, tokens, 0);
            continue;
        }
        // most places are blanks, words and marks that nothing of the language's own begins at
        let mut special = true;
        if let Some(&b @ ..0x80) = line.as_bytes().get(i)
            && starts & (1 << b) == 0
        {
            special = false;
            if b == b' ' || b == b'\t' {
                i += 1;
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                let to = word_end(&line[..end], i);
                if let Some(kind) = word_kind(line, i, to, end, language, &mut naming) {
                    push(tokens, i, to - i, kind);
                }
                i = to;
                continue;
            }
        }
        let Some(c) = char_at(line, i) else { break };
        let mut opened = special.then(|| block_at(language, line, i, None)).flatten();
        let mut skip = opened.map_or(0, |b| language.blocks[b].open.len());
        if special
            && opened.is_none()
            && has(&language.string_prefixes, c)
            && (i == start || !char_before(line, i).is_some_and(is_word_char))
        {
            // a prefixed string block: $"""…""", the prefix part of the string
            let mut p = i;
            while p < end && char_at(line, p).is_some_and(|c| has(&language.string_prefixes, c)) {
                p += char_at(line, p).map_or(1, char::len_utf8);
            }
            opened = block_at(language, line, p, Some(TokenKind::String));
            if let Some(b) = opened {
                skip = p - i + language.blocks[b].open.len();
            }
        }
        if let Some(b) = opened {
            *block = b as i32;
            i = finish_block(line, i, end, language, block, tokens, skip);
        } else if special && line_comment_at(language, line, i, start) {
            // "///" documents, "////" is a rule of slashes
            let doc = language.doc_comments.iter().any(|d| {
                matches_at(line, i, d)
                    && (i + d.len() >= end || char_at(line, i + d.len()) != d.chars().next_back())
            });
            push(tokens, i, end - i, if doc { TokenKind::DocComment } else { TokenKind::Comment });
            break;
        } else if special && let Some(quote) = string_start(line, i, start, end, language) {
            i = scan_string(line, i, quote, end, language, tokens, holes);
        } else if special && has(&language.quotes, c) {
            i = scan_string(line, i, i, end, language, tokens, holes);
        } else if special && c == '\'' && language.lifetimes {
            i = char_or_lifetime(line, i, end, language, tokens, holes);
        } else if special
            && has(&language.variable_prefixes, c)
            && let Some(to) = variable_end(line, i, end)
        {
            push(tokens, i, to - i, TokenKind::Variable);
            i = to;
        } else if special
            && language.symbols
            && c == ':'
            && i + 1 < end
            && char_at(line, i + 1).is_some_and(is_word_start)
            && (i == start || char_before(line, i).is_some_and(|p| !is_word_char(p) && p != ':'))
        {
            let to = word_end(&line[..end], i + 1);
            push(tokens, i, to - i, TokenKind::Constant);
            i = to;
        } else if special
            && has(&language.directive_chars, c)
            && (i == start || char_before(line, i).is_some_and(|p| p.is_whitespace() || p == '['))
        {
            let to = word_end(&line[..end], i + c.len_utf8());
            push(tokens, i, to - i, TokenKind::Directive);
            i = to;
        } else if c.is_ascii_digit()
            && (i == start || !char_before(line, i).is_some_and(is_word_char))
        {
            let to = number_end(line, i, end);
            push(tokens, i, to - i, TokenKind::Number);
            i = to;
        } else if is_word_start(c) {
            let to = word_end(&line[..end], i);
            if let Some(kind) = word_kind(line, i, to, end, language, &mut naming) {
                push(tokens, i, to - i, kind);
            }
            i = to; // naming carries over the spaces to the next word
        } else {
            if !c.is_whitespace() {
                naming = false; // "func (r *T)": a receiver, not a name
            }
            if matches!(language.mode, Mode::Code | Mode::Json) {
                if matches!(c, '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';') {
                    push(tokens, i, 1, TokenKind::Punctuation);
                } else if language.operators && is_operator(c) {
                    let mut to = i + 1;
                    while to < end
                        && char_at(line, to).is_some_and(is_operator)
                        && !language.line_comments.iter().any(|m| matches_at(line, to, m))
                        && block_at(language, line, to, None).is_none()
                    {
                        to += 1;
                    }
                    push(tokens, i, to - i, TokenKind::Operator);
                    i = to;
                    continue;
                }
            }
            i += c.len_utf8();
        }
    }
}

fn is_operator(c: char) -> bool {
    matches!(
        c,
        '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' | '&' | '|' | '^' | '~' | '?' | ':'
    )
}

/// The word of ASCII letters after the spaces at `from`.
fn next_word(line: &str, mut from: usize, end: usize) -> &str {
    let b = line.as_bytes();
    while from < end && b[from] == b' ' {
        from += 1;
    }
    let mut to = from;
    while to < end && b[to].is_ascii_alphabetic() {
        to += 1;
    }
    &line[from..to]
}

/// What a word is, by what it is and what is around it.
fn word_kind(
    line: &str,
    i: usize,
    end: usize,
    line_end: usize,
    language: &Language,
    naming: &mut bool,
) -> Option<TokenKind> {
    // looked up as a piece of the line, no string made: words are most of a line
    let word = &line[i..end];
    let mut short = [0; 64];
    let long;
    let key = if !language.case_insensitive {
        word
    } else if let Some(lowered) = lower_into(word, &mut short) {
        lowered
    } else {
        long = word.chars().map(lower).collect::<String>();
        &long
    };
    let next = (end < line_end).then(|| line.as_bytes()[end]);
    let call = language.has_calls && next == Some(b'(');
    if std::mem::take(naming) {
        return Some(TokenKind::Function);
    }
    if language.keywords.contains(key) {
        *naming = language.definers.contains(key);
        if language.jump.as_ref().map_or_else(|| is_jump_word(key), |set| set.contains(key)) {
            return Some(TokenKind::Jump);
        }
        if !language.control.as_ref().map_or_else(|| is_control_word(key), |set| set.contains(key))
        {
            return Some(TokenKind::Keyword);
        }
        // Scala's "case class" and "case object" declare; "case x =>" branches
        if key == "case" && matches!(next_word(line, end, line_end), "class" | "object") {
            return Some(TokenKind::Keyword);
        }
        return Some(TokenKind::Control);
    }
    if language.macros && next == Some(b'!') {
        Some(TokenKind::Function)
    } else if language.types.contains(key) {
        Some(TokenKind::Type)
    } else if language.assignments && next == Some(b'=') && is_command_start(line, i) {
        Some(TokenKind::Variable)
    } else if language.members && is_member(line, i) {
        Some(if call { TokenKind::Function } else { TokenKind::Property })
    } else if is_constant(word) {
        Some(TokenKind::Constant)
    } else if call {
        Some(TokenKind::Function)
    } else {
        is_type(word).then_some(TokenKind::Type)
    }
}

/// A word's characters are letters and digits, all in the first plane.
fn lower(c: char) -> char {
    char::from_u32(u32::from(to_lower(unit(c)))).unwrap_or(c)
}

fn lower_into<'a>(word: &str, buffer: &'a mut [u8; 64]) -> Option<&'a str> {
    let mut at = 0;
    for c in word.chars() {
        let c = lower(c);
        c.encode_utf8(buffer.get_mut(at..at + c.len_utf8())?);
        at += c.len_utf8();
    }
    std::str::from_utf8(&buffer[..at]).ok()
}

/// A word right after `.` (not `..`) or `->`: a member.
fn is_member(line: &str, i: usize) -> bool {
    match line[..i].trim_end_matches(' ').as_bytes() {
        [.., before, b'.'] => *before != b'.',
        [b'.'] | [.., b'-', b'>'] => true,
        _ => false,
    }
}

/// Shell: the word starts a command (line start, after `; | & (`), or follows `export`,
/// `local`, `readonly` or `declare`.
fn is_command_start(line: &str, i: usize) -> bool {
    let before = line[..i].trim_end();
    before.is_empty()
        || before.ends_with([';', '|', '&', '('])
        || ["export", "local", "readonly", "declare"].iter().any(|w| {
            before
                .strip_suffix(w)
                .is_some_and(|rest| !rest.chars().next_back().is_some_and(is_word_char))
        })
}

/// Where the quote stands when a string prefix (f, r, $, @…) starts at `i`.
fn string_start(
    line: &str,
    i: usize,
    start: usize,
    end: usize,
    language: &Language,
) -> Option<usize> {
    let prefix = |j: usize| char_at(line, j).filter(|&c| has(&language.string_prefixes, c));
    prefix(i)?;
    if i > start && char_before(line, i).is_some_and(is_word_char) {
        return None; // "elif" is no f-string
    }
    let mut j = i;
    for _ in 0..3 {
        match prefix(j) {
            Some(c) if j < end => j += c.len_utf8(),
            _ => break,
        }
    }
    (j > i && j < end && char_at(line, j).is_some_and(|c| has(&language.quotes, c))).then_some(j)
}

/// A string's plain stretches and what stands out in it.
struct Segments<'a> {
    tokens: &'a mut Vec<Token>,
    from: usize,
}

impl Segments<'_> {
    fn flush(&mut self, to: usize) {
        if to > self.from {
            push(self.tokens, self.from, to - self.from, TokenKind::String);
        }
    }

    fn mark(&mut self, at: usize, len: usize, kind: TokenKind) {
        self.flush(at);
        push(self.tokens, at, len, kind);
        self.from = at + len;
    }
}

/// A string from its prefix (at `from`) and quote: escapes, and code in interpolation holes,
/// get their own tokens. Returns where it ends.
fn scan_string(
    line: &str,
    from: usize,
    quote: usize,
    end: usize,
    language: &Language,
    tokens: &mut Vec<Token>,
    holes: usize,
) -> usize {
    let Some(q) = char_at(line, quote) else { return end };
    let prefix = &line[from..quote];
    let verbatim = language.verbatim && prefix.contains('@');
    let interpolation = language.interpolations.iter().find(|p| {
        holes < MAX_HOLES
            && !p.open.is_empty()
            && p.quote == q
            && (p.prefix.is_empty() || prefix.chars().any(|c| p.prefix.contains(c)))
    });
    let mut out = Segments { tokens, from };
    let mut i = quote + q.len_utf8();
    while i < end {
        let Some(c) = char_at(line, i) else { break };
        if verbatim && c == q {
            if i + 1 < end && char_at(line, i + 1) == Some(q) {
                out.mark(i, 2, TokenKind::Escape); // "" in @"…"
                i += 2;
                continue;
            }
            out.flush(i + 1);
            return i + 1;
        }
        if let Some(hole) = interpolation {
            if hole.open == "{"
                && i + 1 < end
                && (matches_at(line, i, "{{") || matches_at(line, i, "}}"))
            {
                out.mark(i, 2, TokenKind::Escape); // literal braces
                i += 2;
                continue;
            }
            if i + hole.open.len() <= end && matches_at(line, i, &hole.open) {
                let inner = i + hole.open.len();
                let close = hole_end(line, inner, end, &hole.close);
                out.mark(i, hole.open.len(), TokenKind::Escape);
                let mut ignored = START;
                code(line, inner, close, language, &mut ignored, out.tokens, holes + 1);
                i = end;
                if close < end && close + hole.close.len() <= end {
                    push(out.tokens, close, hole.close.len(), TokenKind::Escape);
                    i = close + hole.close.len();
                }
                out.from = i;
                continue;
            }
        }
        if !verbatim && c == '\\' && i + 1 < end {
            let len = escape_len(line, i, end);
            out.mark(i, len, TokenKind::Escape);
            i += len;
            continue;
        }
        if language.string_variables
            && q == '"'
            && c == '$'
            && let Some(to) = variable_end(line, i, end)
        {
            out.mark(i, to - i, TokenKind::Variable);
            i = to;
            continue;
        }
        if c == q {
            out.flush(i + c.len_utf8());
            return i + c.len_utf8();
        }
        i += c.len_utf8();
    }
    out.flush(end);
    end
}

/// Where an interpolation hole closes: its whole closer at depth zero, stepping over nested
/// brackets of the closer's kind and strings inside it. An empty closer closes at a brace.
fn hole_end(line: &str, i: usize, end: usize, closer: &str) -> usize {
    let (open, close) = match closer.as_bytes().first() {
        Some(b')') => ('(', ')'),
        Some(b']') => ('[', ']'),
        _ => ('{', '}'),
    };
    // an empty closer is found at the first closing bracket
    let first = closer.chars().next().unwrap_or(close);
    let mut depth = 0;
    let hole = line.get(i..end).unwrap_or("");
    let mut chars = hole.char_indices();
    while let Some((at, c)) = chars.next() {
        if depth == 0 && c == first && hole[at..].starts_with(closer) {
            return i + at;
        }
        if matches!(c, '"' | '\'' | '`') {
            while let Some((_, inner)) = chars.next() {
                if inner == c {
                    break;
                }
                if inner == '\\' {
                    chars.next();
                }
            }
        } else if c == open {
            depth += 1;
        } else if c == close && depth > 0 {
            depth -= 1;
        }
    }
    end
}

/// The bytes of an escape: as many UTF-16 units as its kind takes, never half a character.
fn escape_len(line: &str, i: usize, end: usize) -> usize {
    let want = match char_at(line, i + 1) {
        Some('u') => 6,
        Some('U') => 10,
        Some('x') => 4,
        _ => 2,
    };
    let (mut units, mut len) = (0, 0);
    for c in line[i..end].chars() {
        if units >= want {
            break;
        }
        units += c.len_utf16();
        len += c.len_utf8();
    }
    len
}

/// `'x'` and `'\n'` are characters, `'a` with no closing quote a lifetime.
fn char_or_lifetime(
    line: &str,
    i: usize,
    end: usize,
    language: &Language,
    tokens: &mut Vec<Token>,
    holes: usize,
) -> usize {
    let is_char = char_at(line, i + 1).is_some_and(|first| {
        let after = i + 1 + first.len_utf8();
        after < end && (first == '\\' || char_at(line, after) == Some('\''))
    });
    if is_char {
        return scan_string(line, i, i, end, language, tokens, holes);
    }
    let to = word_end(&line[..end], i + 1);
    push(tokens, i, (to - i).max(1), TokenKind::Type);
    to.max(i + 1)
}

/// `$NAME`, `${NAME}`, `$(…)` in make, `$1`, `$@`, `@ivar`: where it ends, if anything follows.
fn variable_end(line: &str, i: usize, end: usize) -> Option<usize> {
    let first = char_at(line, i)?;
    let after = i + first.len_utf8();
    if after >= end {
        return None;
    }
    let next = char_at(line, after)?;
    if matches!(next, '{' | '(') {
        let close = if next == '{' { '}' } else { ')' };
        return line[after + 1..end].find(close).map(|at| after + 1 + at + 1);
    }
    if first == '$' && (next.is_ascii_digit() || "@?#*!$".contains(next)) {
        Some(after + 1)
    } else if first == '@' && next == '@' {
        Some(word_end(&line[..end], after + 1))
    } else {
        is_word_start(next).then(|| word_end(&line[..end], after))
    }
}

/// `0x1F`, `0b101`, `1_000`, `1.5e-3`, `10u`, `2.0f`: the whole literal.
fn number_end(line: &str, i: usize, end: usize) -> usize {
    let b = line.as_bytes();
    let hex = i + 1 < end && b[i] == b'0' && matches!(b[i + 1], b'x' | b'X');
    let mut j = i;
    while j < end {
        let Some(c) = char_at(line, j) else { break };
        let carries_on = is_word_char(c)
            || (c == '.' && j + 1 < end && b[j + 1].is_ascii_digit())
            || (!hex && matches!(c, '+' | '-') && j > i && matches!(b[j - 1], b'e' | b'E'));
        if !carries_on {
            break;
        }
        j += c.len_utf8();
    }
    j
}

// ---- data: keys and sections -----------------------------------------

/// JSON: a string followed by `:` is a key.
fn json_keys(line: &str, tokens: &mut [Token]) {
    for token in tokens.iter_mut().filter(|t| t.kind == TokenKind::String) {
        if line[token.start + token.len..].trim_start_matches(' ').starts_with(':') {
            token.kind = TokenKind::Property;
        }
    }
}

/// YAML: `key:` (in a list item too), anchors and aliases.
fn yaml_keys(line: &str, start: usize, tokens: &mut Vec<Token>) {
    let text = &line[start..];
    if let Some(key) = patterns::yaml_key(text) {
        override_with(tokens, start + key.start, key.len(), TokenKind::Property);
    }
    patterns::yaml_anchors(text, |m| {
        override_with(tokens, start + m.start, m.len(), TokenKind::Variable)
    });
    let trimmed = text.trim_end();
    if trimmed == "---" || trimmed == "..." {
        override_with(tokens, start, trimmed.len(), TokenKind::Directive);
    }
}

/// TOML and INI: `[section]` and `key = value`.
fn toml_keys(line: &str, start: usize, tokens: &mut Vec<Token>) {
    let text = &line[start..];
    if let Some(s) = patterns::toml_section(text) {
        override_with(tokens, start + s.start, s.len(), TokenKind::Type);
    } else if let Some(k) = patterns::toml_key(text) {
        override_with(tokens, start + k.start, k.len(), TokenKind::Property);
    }
}

/// CSS: a selector line's classes, ids and tags; a declaration's property; `#hex` colours.
fn css_line(line: &str, start: usize, tokens: &mut Vec<Token>) {
    let text = &line[start..];
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with("/*") {
        return;
    }
    let colon = text.find(':');
    let brace = if trimmed.starts_with('@') { None } else { text.find('{') };
    let selector = |tokens: &mut Vec<Token>, at: usize, len: usize| {
        let kind = match text.as_bytes()[at] {
            b'.' => TokenKind::Function,
            b'#' => TokenKind::Constant,
            _ => TokenKind::Tag,
        };
        override_with(tokens, start + at, len, kind);
    };
    let mut from = 0; // where declarations start
    if let Some(brace) = brace {
        // "a.b { … }": a selector, then declarations on the same line
        patterns::css_selectors(text, |m| {
            if m.start < brace {
                selector(tokens, m.start, m.len());
            }
        });
        from = brace + 1;
    } else {
        let is_selector = trimmed.ends_with(['{', ','])
            || colon.is_none() && !trimmed.ends_with(';') && !trimmed.starts_with('}');
        if is_selector && !trimmed.starts_with('@') {
            patterns::css_selectors(text, |m| selector(tokens, m.start, m.len()));
            return;
        }
    }
    if colon.is_some_and(|c| c > 0) {
        patterns::css_properties(text, from, |m| {
            override_with(tokens, start + m.start, m.len(), TokenKind::Property);
        });
    }
    patterns::css_hex(text, from, |m| {
        override_with(tokens, start + m.start, m.len(), TokenKind::Number)
    });
}

// ---- markup ----------------------------------------------------------

/// The closing tag of the languages markup holds: scripts and styles.
const CLOSERS: [&str; 2] = ["</script", "</style"];

fn find_closer(line: &str, from: usize, host: usize) -> Option<usize> {
    // a state left by another language may name a host markup has not got
    let closer = CLOSERS[host % 2].as_bytes();
    line.as_bytes()[from..]
        .windows(closer.len())
        .position(|w| w.eq_ignore_ascii_case(closer))
        .map(|at| from + at)
}

/// Tags, attribute names and values, entities. A line that starts with `name=` continues a tag
/// opened on an earlier line.
fn markup(line: &str, start: usize, language: &Language, block: &mut i32, tokens: &mut Vec<Token>) {
    let mut i = start;
    let mut element = None; // the script or style tag being read
    if *block >= EMBED_BASE {
        // inside <script> or <style>: its language reads the line, up to the closing tag
        if let Some((host, inner, mut inner_block)) = unembed(*block) {
            let Some(close) = find_closer(line, start, host) else {
                scan(line, start, &inner, &mut inner_block, tokens);
                *block = embed(host, &inner, inner_block);
                return;
            };
            code(line, start, close, &inner, &mut inner_block, tokens, 0);
            i = close;
        }
        *block = START;
    }
    let mut in_tag = i == start && patterns::is_attribute_line(&line[start..]);
    let b = line.as_bytes();
    let name_end = |from: usize| {
        line[from..]
            .find(|c| !is_word_char(c) && !matches!(c, ':' | '-' | '.'))
            .map_or(line.len(), |n| from + n)
    };
    while i < line.len() {
        if *block != START {
            i = finish_block(line, i, line.len(), language, block, tokens, 0);
            continue;
        }
        let Some(c) = char_at(line, i) else { break };
        if let Some(opened) = block_at(language, line, i, None) {
            *block = opened as i32;
            let skip = language.blocks[opened].open.len();
            i = finish_block(line, i, line.len(), language, block, tokens, skip);
            continue;
        }
        if !in_tag {
            if c == '<'
                && char_at(line, i + 1).is_some_and(|n| is_word_start(n) || "/?!".contains(n))
            {
                let name = i + 1 + usize::from(matches!(b[i + 1], b'/' | b'?' | b'!'));
                let to = name_end(name);
                let kind = if matches!(b[i + 1], b'?' | b'!') {
                    TokenKind::Directive
                } else {
                    TokenKind::Tag
                };
                push(tokens, i, to - i, kind);
                let named = |tag: &str| line[name..to].chars().map(lower).eq(tag.chars());
                element = if b[i + 1] == b'/' {
                    None
                } else if named("script") {
                    Some(0)
                } else if named("style") {
                    Some(1)
                } else {
                    None
                };
                i = to;
                in_tag = true;
            } else if c == '&'
                && let Some(to) = entity_end(line, i)
            {
                push(tokens, i, to - i, TokenKind::Escape);
                i = to;
            } else {
                i += c.len_utf8();
            }
            continue;
        }
        if c == '"' || c == '\'' {
            let to = line[i + 1..].find(c).map_or(line.len(), |at| i + 1 + at + 1);
            push(tokens, i, to - i, TokenKind::String);
            i = to;
        } else if c == '>' || (matches!(c, '/' | '?') && b.get(i + 1) == Some(&b'>')) {
            let len = if c == '>' { 1 } else { 2 };
            push(tokens, i, len, TokenKind::Tag);
            i += len;
            in_tag = false;
            if c == '>'
                && let Some(host) = element
            {
                // what follows is JavaScript or CSS until the closing tag
                let inner: &Arc<Language> =
                    if host == 0 { &language::JAVASCRIPT } else { &language::CSS };
                let close = find_closer(line, i, host);
                let mut inner_block = START;
                code(line, i, close.unwrap_or(line.len()), inner, &mut inner_block, tokens, 0);
                let Some(close) = close else {
                    *block = embed(host, inner, inner_block);
                    return;
                };
                i = close;
            }
            element = None;
        } else if is_word_start(c) || matches!(c, ':' | '@') {
            let to = name_end(i + c.len_utf8());
            push(tokens, i, to - i, TokenKind::Attribute);
            i = to;
        } else {
            i += c.len_utf8();
        }
    }
}

/// `&amp;`, `&#160;`, `&#x2014;`: where an entity ends.
fn entity_end(line: &str, i: usize) -> Option<usize> {
    let semi = i + 1 + line[i + 1..].find(';')?;
    let name = &line[i + 1..semi];
    // at most ten UTF-16 units from the & to the ;
    (!name.is_empty()
        && name.encode_utf16().count() < 10
        && name.chars().all(|c| is_letter_or_digit(c) || c == '#'))
    .then_some(semi + 1)
}

// ---- markdown --------------------------------------------------------

/// Headings, quotes, rules, list markers, then inline code, emphasis and links. Fenced code
/// blocks carry over as strings, or are read in the language they name.
fn markdown_line(
    line: &str,
    start: usize,
    language: &Language,
    block: &mut i32,
    tokens: &mut Vec<Token>,
) {
    let body = &line[start..];
    let trimmed = body.trim_start();
    if *block >= EMBED_BASE
        && let Some((host, inner, mut inner_block)) = unembed(*block)
    {
        if language.blocks.get(host).is_some_and(|f| matches_at(trimmed, 0, &f.close)) {
            *block = START;
            push(tokens, start, body.len(), TokenKind::String);
            return;
        }
        scan(line, start, &inner, &mut inner_block, tokens);
        *block = embed(host, &inner, inner_block);
        return;
    }
    let open = usize::try_from(*block).ok().and_then(|b| language.blocks.get(b));
    let opening = if open.is_none() {
        language.blocks.iter().position(|f| matches_at(trimmed, 0, &f.open))
    } else {
        None
    };
    if let Some(fence) = open {
        // a fence: the whole line is code until the closing fence
        if matches_at(trimmed, 0, &fence.close) {
            *block = START;
        }
        push(tokens, start, body.len(), TokenKind::String);
        return;
    }
    if let Some(at) = opening {
        *block = at as i32;
        // ```rust, ```{.python}, ```cs title="x": the first word names the language
        let info = trimmed[language.blocks[at].open.len()..].trim().trim_start_matches(['{', '.']);
        let info = info.split([' ', ',', '}', ':']).next().unwrap_or("");
        if let Some(named) = language::for_name(info).filter(|l| l.mode != Mode::Markdown) {
            let embedded = embed(at, &named, START);
            if embedded != START {
                *block = embedded;
            }
        }
        push(tokens, start, body.len(), TokenKind::String);
        return;
    }
    *block = START;
    if patterns::is_md_heading(body) {
        push(tokens, start, body.len(), TokenKind::Heading);
        return;
    }
    if trimmed.starts_with('>') || patterns::is_md_rule(body) {
        push(tokens, start, body.len(), TokenKind::Comment);
        return;
    }
    if let Some(marker) = patterns::md_list_marker(body) {
        push(tokens, start + marker.start, marker.len(), TokenKind::Keyword);
    }
    patterns::md_inline(body, |m| {
        let v = &body[m.clone()];
        let at = start + m.start;
        let kind = match v.as_bytes() {
            [b'`', ..] => TokenKind::String,
            [b'*', b'*', ..] | [b'_', b'_', ..] => TokenKind::Constant,
            [b'*' | b'_', ..] => TokenKind::Type,
            [b'<', ..] => TokenKind::Comment,
            _ => {
                let split = v.find("](").map_or(0, |s| s + 1);
                push(tokens, at, split, TokenKind::Function); // [text]
                push(tokens, at + split, v.len() - split, TokenKind::Comment); // (url)
                return;
            }
        };
        push(tokens, at, v.len(), kind);
    });
}

// ---- shared ----------------------------------------------------------

/// Consumes an open block from `i`, past `skip` bytes of its opener: a delimiter that closes
/// itself must not match its own opening.
fn finish_block(
    line: &str,
    i: usize,
    end: usize,
    language: &Language,
    block: &mut i32,
    tokens: &mut Vec<Token>,
    skip: usize,
) -> usize {
    let Some(open) = usize::try_from(*block).ok().and_then(|b| language.blocks.get(b)) else {
        // a state from another language
        *block = START;
        return i;
    };
    let from = (i + skip).min(end);
    let close = line.get(from..end).and_then(|rest| find_marker(rest, &open.close));
    let to = close.map_or(end, |at| from + at + open.close.len());
    push(tokens, i, to - i, open.kind);
    if close.is_some() {
        *block = START;
    }
    to
}

/// The block (of a kind, when given) whose opening is at `i`.
fn block_at(language: &Language, line: &str, i: usize, kind: Option<TokenKind>) -> Option<usize> {
    language
        .blocks
        .iter()
        .position(|b| kind.is_none_or(|k| b.kind == k) && matches_at(line, i, &b.open))
}

/// `#` only comments after white space: `$#` and `${#x}` are shell.
fn line_comment_at(language: &Language, line: &str, i: usize, start: usize) -> bool {
    language.line_comments.iter().any(|marker| {
        matches_at(line, i, marker)
            && (marker != "#"
                || i == start
                || char_before(line, i).is_some_and(char::is_whitespace))
    })
}

/// SCREAMING_SNAKE or ALLCAPS, two characters or more: a constant or a macro.
fn is_constant(word: &str) -> bool {
    // most words are turned down by their first letters
    if word.bytes().take(2).any(|b| b.is_ascii_lowercase()) {
        return false;
    }
    let mut any_letter = false;
    for c in word.chars() {
        if class(unit(c)) == Class::Lower {
            return false;
        }
        any_letter |= is_letter(c);
    }
    any_letter && word.chars().nth(1).is_some()
}

/// PascalCase: an upper case head with a lower case letter after it reads as a type name.
fn is_type(word: &str) -> bool {
    word.chars().next().is_some_and(|c| class(unit(c)) == Class::Upper)
        && word.chars().any(|c| class(unit(c)) == Class::Lower)
}
