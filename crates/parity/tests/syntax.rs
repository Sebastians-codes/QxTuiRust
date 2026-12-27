use std::fmt::Write;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use parity::{Line, Oracle, Reply, Rng, Script};
use qxtui::text::chars::{Class, class, is_regex_word};
use qxtui::text::syntax::{
    Block, Language, Precomputed, Rule, START, SyntaxLines, Token, TokenKind, embedded_in,
    for_name, for_path, for_path_or_name, name_for_path, tokenize,
};

const NAMES: [&str; 39] = [
    "cs",
    "c",
    "js",
    "go",
    "rust",
    "java",
    "python",
    "shell",
    "Dockerfile",
    "toml",
    "yaml",
    "json",
    "jsonc",
    "css",
    "xml",
    "ruby",
    "php",
    "sql",
    "lua",
    "zig",
    "swift",
    "kotlin",
    "haskell",
    "elixir",
    "dart",
    "powershell",
    "markdown",
    "diff",
    "fsharp",
    "ocaml",
    "nix",
    "hcl",
    "proto",
    "graphql",
    "r",
    "julia",
    "perl",
    "nim",
    "scala",
];

fn name(language: Option<&Arc<Language>>) -> &'static str {
    let Some(language) = language else { return "-" };
    NAMES
        .into_iter()
        .find(|n| for_name(n).is_some_and(|l| Arc::ptr_eq(&l, language)))
        .unwrap_or("?")
}

// ---- the rules of the script's own, matched by hand ------------------

fn unit(c: char) -> u16 {
    u16::try_from(u32::from(c)).unwrap_or(0xD800)
}

fn boundary(line: &str, at: usize) -> bool {
    let word = |c: char| is_regex_word(unit(c)) || matches!(c, '\u{200C}' | '\u{200D}');
    line[..at].chars().next_back().is_some_and(word) != line[at..].chars().next().is_some_and(word)
}

/// Every `head` (in any case when asked, after a `\b` when asked) followed by characters that
/// pass `tail`, the span `group` bytes in.
fn found(
    kind: TokenKind,
    inside_text: bool,
    head: &'static str,
    (any_case, bounded, group): (bool, bool, usize),
    tail: fn(char) -> bool,
) -> Rule {
    let find = move |line: &str, start: usize, spans: &mut Vec<Range<usize>>| {
        let mut i = start;
        while i < line.len() {
            let here = line.as_bytes().get(i..i + head.len());
            let matched = here.is_some_and(|h| {
                if any_case {
                    h.eq_ignore_ascii_case(head.as_bytes())
                } else {
                    h == head.as_bytes()
                }
            });
            if matched && (!bounded || boundary(line, i)) {
                let from = i + head.len();
                let end = line[from..].find(|c| !tail(c)).map_or(line.len(), |n| from + n);
                if end > from {
                    spans.push(i + group..end);
                    i = end;
                    continue;
                }
            }
            i += line[i..].chars().next().map_or(1, char::len_utf8);
        }
    };
    Rule { kind, inside_text, find: Arc::new(find) }
}

fn rules() -> Vec<Rule> {
    let word: fn(char) -> bool = |c| is_regex_word(unit(c));
    let digit: fn(char) -> bool = |c| class(unit(c)) == Class::Digit;
    vec![
        found(TokenKind::Marker, false, "Log.", (false, true, 0), word),
        found(TokenKind::Link, false, "#", (false, false, 1), digit),
        found(TokenKind::Link, true, "jira-", (true, true, 0), digit),
        found(TokenKind::Type, true, "-", (false, false, 0), digit),
    ]
}

// ---- the port's side -------------------------------------------------

/// The byte at which `units` UTF-16 units of a line have passed.
fn byte_at(line: &str, units: i32) -> usize {
    let mut seen = 0;
    for (at, c) in line.char_indices() {
        if seen >= units {
            return at;
        }
        seen += c.len_utf16() as i32;
    }
    line.len()
}

fn units(line: &str, byte: usize) -> usize {
    line[..byte].encode_utf16().count()
}

/// Appends the tokens as the oracle writes them, and fails if they are not sound.
fn write(out: &mut String, line: &str, tokens: &[Token]) {
    let mut end = 0;
    for t in tokens {
        // a token may be empty: an empty line of a fence, or one cut to no columns
        assert!(
            t.start >= end && line.get(t.start..t.start + t.len).is_some(),
            "{line:?}: {tokens:?}"
        );
        end = t.start + t.len;
        _ = write!(
            out,
            "{},{},{};",
            units(line, t.start),
            units(line, end) - units(line, t.start),
            t.kind as i32
        );
    }
}

/// The port's answers, and for each the line it read and whether its language has lifetimes.
fn port(script: &Script) -> (Reply, Vec<(String, bool)>) {
    let mut language: Option<Arc<Language>> = None;
    let mut block = START;
    let mut tokens = Vec::new();
    let mut doc: Vec<String> = Vec::new();
    let mut lines: Option<SyntaxLines> = None;
    let mut done: Option<Precomputed> = None;
    let (mut reply, mut texts) = (Reply::new(), Vec::new());
    for l in script.lines() {
        let mut l = Line::new(l);
        let mut out = String::new();
        let mut text = String::new();
        match l.verb() {
            "lang" => {
                let named = for_name(l.text()).expect("a language");
                language = Some(if l.bool() {
                    Arc::new(Language { rules: rules(), ..(*named).clone() })
                } else {
                    named
                });
                block = START;
            }
            "made" => {
                let line_comments = (0..l.int()).map(|_| l.text().to_owned()).collect();
                let blocks = (0..l.int())
                    .map(|_| {
                        let (open, close) = (l.text().to_owned(), l.text().to_owned());
                        let kind = if l.bool() { TokenKind::String } else { TokenKind::Comment };
                        Block { open, close, kind }
                    })
                    .collect();
                language =
                    Some(Arc::new(Language { line_comments, blocks, ..Language::default() }));
                block = START;
            }
            "line" => {
                let start = l.int();
                text = l.text().to_owned();
                let language = language.as_ref().expect("lang comes first");
                tokenize(&text, byte_at(&text, start), language, &mut block, &mut tokens);
                write(&mut out, &text, &tokens);
                out.push('|');
                match embedded_in(block) {
                    Some(inner) => {
                        let v = block - 65536;
                        _ = write!(out, "in {} {} {}", name(Some(&inner)), v % 2, v / 1024 - 1);
                    }
                    None => _ = write!(out, "{block}"),
                }
            }
            "path" => {
                let path = l.text();
                _ = write!(
                    out,
                    "{}|{}|{}|{}",
                    name(for_path(path).as_ref()),
                    name(for_path_or_name(path).as_ref()),
                    name(for_name(path).as_ref()),
                    name_for_path(path)
                );
            }
            "new" => {
                let named = for_name(l.text());
                let (columns, sync) = (l.int() as usize, l.int() as usize);
                doc.clear();
                while l.more() {
                    doc.push(l.text().to_owned());
                }
                let mut new = SyntaxLines::new(named.clone(), doc.len());
                new.max_columns = columns;
                new.sync_lines = sync;
                (language, lines, done) = (named, Some(new), None);
            }
            "edit" => {
                let (at, removed, added) = (l.int() as usize, l.int() as usize, l.int() as usize);
                doc.drain(at + 1..at + 1 + removed);
                doc[at] = l.text().to_owned();
                let new: Vec<String> = (0..added).map(|_| l.text().to_owned()).collect();
                doc.splice(at + 1..at + 1, new);
                lines.as_mut().expect("new comes first").edit(at, removed, added);
            }
            "ensure" => {
                lines.as_mut().expect("new comes first").ensure(l.int() as usize, |i| &doc[i])
            }
            "window" => {
                let (first, end, reach) = (l.int() as usize, l.int() as usize, l.int() as usize);
                lines
                    .as_mut()
                    .expect("new comes first")
                    .ensure_window(first, end, reach, |i| &doc[i]);
            }
            "advance" => {
                let more =
                    lines.as_mut().expect("new comes first").advance(Duration::ZERO, |i| &doc[i]);
                out.push(if more { '1' } else { '0' });
            }
            "snap" => {
                let language = language.as_ref().expect("a language");
                let never = AtomicBool::new(false);
                done =
                    SyntaxLines::precompute(language, doc.len(), l.int() as usize, &never, |i| {
                        &doc[i]
                    });
            }
            "adopt" => {
                let unchanged = l.int() as usize;
                if let Some(done) = &done {
                    lines.as_mut().expect("new comes first").adopt(done, unchanged);
                }
            }
            "get" => {
                let at = l.int() as usize;
                text = doc.get(at).cloned().unwrap_or_default();
                let kept = lines.as_mut().expect("new comes first").tokens(at, |i| &doc[i]);
                write(&mut out, &text, kept);
            }
            verb => panic!("no such verb: {verb}"),
        }
        if let Some(lines) = &lines {
            _ = write!(out, "#{},{},{}", lines.len(), lines.valid(), lines.kept_lines());
        }
        reply.push(out.into_bytes());
        texts.push((text, language.as_ref().is_some_and(|l| l.lifetimes)));
    }
    (reply, texts)
}

// ---- where the C# is wrong -------------------------------------------

/// Tokens of the C#'s that lie over each other (a block or a variable running past the end of
/// its hole or script) or cut a character past U+FFFF in two.
fn broken(part: &str, line: &str) -> bool {
    let halves: Vec<usize> = line
        .chars()
        .scan(0, |at, c| {
            let inside = (c.len_utf16() == 2).then_some(*at + 1);
            *at += c.len_utf16();
            Some(inside)
        })
        .flatten()
        .collect();
    let mut end = 0;
    part.split(['|', '#']).next().unwrap_or("").split_terminator(';').any(|token| {
        let mut n = token.split(',').map(|n| n.parse::<usize>().expect("a number"));
        let (start, len) = (n.next().expect("a start"), n.next().expect("a length"));
        let overlaps = start < end;
        end = start + len;
        overlaps || halves.contains(&start) || halves.contains(&end)
    })
}

/// A Rust character literal holding one past U+FFFF, which the C# takes for a lifetime.
fn wide_char_literal(line: &str) -> bool {
    let c: Vec<char> = line.chars().collect();
    c.windows(3).any(|w| w[0] == '\'' && w[1].len_utf16() == 2 && w[2] == '\'')
}

/// Compares the two, passing over the parts where the C# is wrong; returns how many.
#[track_caller]
fn compare(script: &Script) -> usize {
    let want = Oracle::start().ask(script);
    let (got, texts) = port(script);
    let mut passed = 0;
    for (i, (w, g)) in want.iter().zip(&got).enumerate() {
        if w == g {
            continue;
        }
        let (w, g) = (String::from_utf8_lossy(w), String::from_utf8_lossy(g));
        // what follows the tokens (the state, the counts) must agree all the same
        let after = |s: &str| s.find(['|', '#']).map(|at| s[at..].to_owned());
        let (line, lifetimes) = (&texts[i].0, texts[i].1);
        // SyntaxLines colours a line up to its cut; the C# gives one past 2000 units nothing
        let too_long = w.starts_with('#') && line.encode_utf16().count() > 2000;
        if (too_long || broken(&w, line) || (lifetimes && wide_char_literal(line)))
            && after(&w) == after(&g)
        {
            passed += 1;
            continue;
        }
        let from = script.lines()[..=i]
            .iter()
            .rposition(|l| ["lang ", "made ", "new "].iter().any(|verb| l.starts_with(verb)));
        panic!(
            "part {i} differs\n  C#:   {w}\n  Rust: {g}\nscript:\n{}",
            script.lines()[from.unwrap_or(0)..=i].join("\n")
        );
    }
    assert_eq!(
        want.len(),
        got.len(),
        "one side answered more parts: {}",
        String::from_utf8_lossy(&want[0])
    );
    passed
}

// ---- random lines ----------------------------------------------------

/// What all languages trip over.
const COMMON: &[&str] = &[
    " ",
    " ",
    " ",
    " ",
    "  ",
    "\t",
    "a",
    "x",
    "Ab",
    "AB",
    "A_B",
    "_",
    "_x",
    "1",
    "42",
    "0x1F",
    "0b1",
    "1.5e-3",
    "1_000",
    "10u",
    "2.",
    "..",
    ".",
    ",",
    ";",
    ":",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "+",
    "-",
    "*",
    "/",
    "%",
    "=",
    "<",
    ">",
    "!",
    "&",
    "|",
    "^",
    "~",
    "?",
    "->",
    "=>",
    "\"",
    "'",
    "`",
    "\\",
    "\\n",
    "\\u00e9",
    "\\x4",
    "#",
    "$",
    "@",
    "é",
    "É",
    "ß",
    "π",
    "Ω",
    "٣",
    "５",
    "Ⅻ",
    "²",
    "ǅ",
    "ʰ",
    "中",
    "\u{301}",
    "‿",
    "\u{200c}",
    "\u{200d}",
    "\u{a0}",
    "\u{2003}",
    "\u{85}",
    "😀",
    "𝒳",
    "//",
    "/*",
    "*/",
    "TODO",
    "FIXME:",
    "NOTE",
    "BUG",
    "TODOS",
    "XXX",
    "http://",
    "https://a.b/c",
    "ftp://",
    "file://",
    "www.",
    "x.y",
    "if",
    "else",
    "return",
    "case",
    "class",
    "def",
    "function",
    "fn",
    "type",
    "new",
    "var",
    "int",
    "string",
    "String",
    "true",
    "null",
    "for",
    "in",
    "object",
    "end",
];

/// What one family of languages reads in its own way.
fn pool(language: &str) -> &'static [&'static str] {
    match language {
        "cs" | "scala" | "kotlin" | "dart" | "swift" => &[
            "$\"",
            "@\"",
            "$@\"",
            "$$\"",
            "\"\"\"",
            "\"\"",
            "{{",
            "}}",
            "${",
            "\\(",
            "///",
            "////",
            "//!",
            "$x",
            "#if",
            "@A",
            "case class",
            "s\"",
            "f\"",
            "'a'",
            "'\\''",
        ],
        "js" => &["${", "`", "`a ${", "${x}", "@d", "function ", "///", "'", "</"],
        "rust" => &[
            "'a", "'c'", "'\\n'", "'", "b'", "r\"", "br\"", "!(", "println!", "fn ", "#[", "'😀'",
            "<'a>",
        ],
        "python" => &[
            "\"\"\"", "'''", "f\"", "f'", "rb\"", "F\"{", "{x}", "{{", "@app", "def ", "elif", "# ",
        ],
        "shell" | "Dockerfile" | "perl" | "powershell" => &[
            "$x", "${", "$(", "$1", "$@", "$$", "$", "@a", "export ", "local ", "PATH=", "# ",
            "$#", "<#", "#>", "=pod", "=cut", "RUN", "FROM",
        ],
        "ruby" | "elixir" | "julia" | "r" => {
            &["#{", ":sym", "::", "@@x", "@x", "$x", "=begin", "=end", "$(", "#=", "=#", "\"\"\""]
        }
        "xml" => &[
            "<",
            "</",
            "<a",
            "<p ",
            "/>",
            "?>",
            "<!--",
            "-->",
            "<!DOCTYPE",
            "<?xml",
            "&amp;",
            "&#x2014;",
            "&",
            "&abcdefghi;",
            "name=",
            "x:Name",
            "@click",
            "=\"",
            "<script>",
            "<SCRIPT ",
            "</script",
            "</script>",
            "</Script>",
            "<style>",
            "</style>",
            "const ",
            "let ",
            "`${",
            "color:",
            ".c{",
        ],
        "markdown" => &[
            "# ",
            "## ",
            "####### ",
            "> ",
            "- ",
            "* ",
            "+ ",
            "1. ",
            "12) ",
            "١. ",
            "---",
            "***",
            "___",
            "- - -",
            "```",
            "~~~",
            "```rust",
            "``` cs",
            "```{.python}",
            "```html",
            "```md",
            "```no",
            "`",
            "``",
            "**",
            "__",
            "*",
            "_",
            "[",
            "]",
            "(",
            ")",
            "](",
            "![",
            "<https://",
            "<http://",
            ">",
            "a_b",
            "*a*",
            "_é_",
            "<script>",
            "</script>",
        ],
        "json" | "jsonc" => &["\"a\":", "\"a\" :", "\"", "\\\"", "{", ": ", "true", "// "],
        "yaml" => &[
            "key:", "key :", "- ", "-", "a b:", "\"q\":", "'q' :", "&a", "*b", "&", "---", "...",
            "#", " #", ": ", "::", "[", "{", "|", ">", "!t", "a:b",
        ],
        "toml" => &[
            "[a]", "[[a.b]]", "[", "]", "]]", "[]", "key =", "a.b", " . ", ".", "a.", "\"q\"",
            "'q'", "=", "# ", "; ", "-",
        ],
        "css" => &[
            ".card",
            "#main",
            "div",
            "a:hover",
            " {",
            "{ ",
            "}",
            "color",
            ":",
            ": ",
            "--v",
            "-webkit-x",
            "#fff",
            "#aeaed1",
            "#ff00001234",
            "#12",
            "@media",
            "/*",
            "*/",
            "!important",
            ",",
        ],
        "diff" => &["+++ ", "--- ", "@@", "diff ", "index ", "new file", "Binary ", "+", "-", "\\"],
        _ => &[
            "--", "--[[", "]]", "{-", "-}", "(*", "*)", "#[", "]#", "''", "$", "$x", "##", "@t",
            "#{", "${", "\"\"\"", "select ", "SELECT ", "Select", "FROM", ":x",
        ],
    }
}

/// What the rules of the script's own look for, near misses included.
const RULES: &[&str] = &[
    "Log.", "Log.Warn", "xLog.a", "#42", "#", "#٣", "jira-7", "JIRA-", "Jira-12", "éjira-1", "-5",
];

fn random_line(rng: &mut Rng, language: &str, ruled: bool) -> String {
    let own = pool(language);
    let mut line = String::new();
    for _ in 0..*rng.pick(&[0, 1, 3, 6, 10, 10, 16, 24]) {
        let from = if ruled && rng.one_in(5) {
            RULES
        } else if rng.one_in(2) {
            own
        } else {
            COMMON
        };
        line.push_str(rng.pick(from));
    }
    line
}

fn random_language(rng: &mut Rng) -> &'static str {
    // the dedicated readers and the odd ones far more often than one more C-like
    if rng.one_in(3) {
        NAMES[rng.below(NAMES.len() as i32) as usize]
    } else {
        rng.pick(&[
            "cs", "rust", "python", "shell", "xml", "markdown", "css", "yaml", "toml", "js",
            "ruby", "diff",
        ])
    }
}

#[test]
fn lines_read_as_in_csharp() {
    let mut rng = Rng::new(31);
    let mut script = Script::new("syntax");
    for _ in 0..8_000 {
        let language = random_language(&mut rng);
        let ruled = rng.one_in(8);
        script.push(format!("lang {language} {}", i32::from(ruled)));
        for _ in 0..rng.range(1, 7) {
            let line = random_line(&mut rng, language, ruled);
            let start = if rng.one_in(10) { rng.below(byte_count(&line) + 1) } else { 0 };
            // a start in the middle of a pair is not one the port can be given
            let start = units(&line, byte_at(&line, start)) as i32;
            script.push(format!("line {start} {}", Script::quote(&line)));
        }
    }
    // the longest line read, and the first that is not
    for length in [1999, 2000, 2001] {
        script.push("lang cs 0".to_owned());
        script.push(format!(
            "line 0 {}",
            Script::quote(&"x ".repeat(length).chars().take(length).collect::<String>())
        ));
    }
    let passed = compare(&script);
    assert!(passed < script.lines().len() / 50, "{passed} lines passed over");
}

fn byte_count(line: &str) -> i32 {
    line.len() as i32
}

// the built-in languages open no block with a blank or a letter
#[test]
fn made_languages_read_as_in_csharp() {
    const OPENS: &[&str] = &["rem", "begin", "é", " <", "\t[", "--", "#"];
    const CLOSES: &[&str] = &["end", ">", ";", "]", " "];
    const COMMENTS: &[&str] = &["note", " --", "\t#", "//", "x"];
    let mut rng = Rng::new(34);
    let mut script = Script::new("syntax");
    for _ in 0..2_000 {
        let mut made = String::from("made");
        let comments = rng.below(3);
        _ = write!(made, " {comments}");
        for _ in 0..comments {
            _ = write!(made, " {}", Script::quote(rng.pick(COMMENTS)));
        }
        let blocks = rng.range(1, 3);
        _ = write!(made, " {blocks}");
        let mut markers = Vec::new();
        for _ in 0..blocks {
            let (open, close) = (*rng.pick(OPENS), *rng.pick(CLOSES));
            markers.extend([open, close]);
            let kind = i32::from(rng.one_in(2));
            _ = write!(made, " {} {} {kind}", Script::quote(open), Script::quote(close));
        }
        script.push(made);
        for _ in 0..rng.range(1, 7) {
            let mut line = String::new();
            for _ in 0..rng.below(12) {
                let from: &[&str] = match rng.below(4) {
                    0 => &markers,
                    1 => COMMENTS,
                    _ => COMMON,
                };
                line.push_str(rng.pick(from));
            }
            script.push(format!("line 0 {}", Script::quote(&line)));
        }
    }
    assert_eq!(compare(&script), 0);
}

#[test]
fn paths_name_the_same_languages() {
    let names = [
        "a",
        "App",
        "x",
        "",
        ".",
        "..",
        "/",
        " ",
        "Dockerfile",
        "dockerfile",
        "Makefile",
        "CMakeLists.txt",
        ".env",
        ".gitignore",
        ".editorconfig",
        "PKGBUILD",
        "Gemfile",
        "cs",
        "CS",
        "c#",
        "C#",
        "c++",
        "f#",
        "node",
        "golang",
        "Rust",
        "python",
        "py",
        "ts",
        "js",
        "sh",
        "console",
        "shell",
        "html",
        "xml",
        "diff",
        "patch",
        "terraform",
        "protobuf",
        "jsonc",
        "md",
        "é",
    ];
    let extensions = [
        "",
        ".",
        ".cs",
        ".CS",
        ".Rs",
        ".rs",
        ".py",
        ".md",
        ".toml",
        ".tar.gz",
        ".x",
        ".csproj",
        ".gitignore",
        ".env",
        ".json",
        ".h",
        ".SH",
        " ",
        ".cs ",
    ];
    let folders = ["", "", "src/", "/a.cs/", "./", "a b/", "x.d/"];
    let mut rng = Rng::new(32);
    let mut script = Script::new("syntax");
    for _ in 0..3_000 {
        let path = format!("{}{}{}", rng.pick(&folders), rng.pick(&names), rng.pick(&extensions));
        script.push(format!("path {}", Script::quote(&path)));
    }
    assert_eq!(compare(&script), 0);
}

/// Lines that open and close what carries over, so an edit has something to get wrong.
fn document_line(rng: &mut Rng, language: &str) -> String {
    let fixed: &[&str] = match language {
        "cs" => &[
            "int a = 1;",
            "/* open",
            "close */",
            "// note TODO",
            "s = \"x\";",
            "var r = \"\"\"",
            "\"\"\";",
            "}",
            "",
        ],
        "markdown" => {
            &["# t", "```rust", "```", "/* a", "b */", "let x;", "~~~", "```cs", "`c`", ""]
        }
        "xml" => &[
            "<a>",
            "<script>",
            "</script>",
            "/* a",
            "b */",
            "<!--",
            "-->",
            "<style>",
            "</style>",
            "x=\"1\"",
        ],
        _ => &["def f():", "\"\"\"", "'''", "x = 1", "# c", ""],
    };
    if rng.one_in(8) { random_line(rng, language, false) } else { (*rng.pick(fixed)).to_owned() }
}

#[test]
fn edited_texts_stay_as_in_csharp() {
    let mut rng = Rng::new(33);
    let mut script = Script::new("syntax");
    for _ in 0..700 {
        let language = *rng.pick(&["cs", "cs", "markdown", "xml", "python"]);
        let mut count = *rng.pick(&[1, 2, 8, 40, 90, 200, 420]);
        let mut new = format!(
            "new {language} {} {}",
            rng.pick(&[3000, 3000, 12, 1, 0]),
            rng.pick(&[300, 20, 3, 0])
        );
        for _ in 0..count {
            // now and then a line past what Tokenize takes, one that opens and closes nothing
            let line = if rng.one_in(200) {
                "1 ".repeat(*rng.pick(&[1000, 1001, 1600]))
            } else {
                document_line(&mut rng, language)
            };
            _ = write!(new, " {}", Script::quote(&line));
        }
        script.push(new);
        for _ in 0..rng.range(4, 24) {
            match rng.below(9) {
                0 | 1 => {
                    let at = rng.below(count);
                    let removed = if rng.one_in(3) { rng.below(4).min(count - 1 - at) } else { 0 };
                    let added = if rng.one_in(3) { rng.below(4) } else { 0 };
                    let mut edit = format!("edit {at} {removed} {added}");
                    for _ in 0..=added {
                        _ = write!(edit, " {}", Script::quote(&document_line(&mut rng, language)));
                    }
                    count += added - removed;
                    script.push(edit);
                }
                2 => script.push(format!("ensure {}", rng.below(count + 3))),
                3 => {
                    let first = rng.below(count);
                    script.push(format!(
                        "window {first} {} {}",
                        first + rng.below(30),
                        rng.pick(&[0, 5, 50, 5000])
                    ));
                }
                4 => script.push("advance".to_owned()),
                5 => script.push(format!("snap {}", rng.pick(&[3000, 12]))),
                6 => script.push(format!("adopt {}", rng.below(count + 3))),
                _ => script.push(format!("get {}", rng.below(count + 2))),
            }
        }
        for _ in 0..4 {
            script.push(format!("get {}", rng.below(count)));
        }
    }
    let passed = compare(&script);
    assert!(passed < script.lines().len() / 100, "{passed} parts passed over");
}
