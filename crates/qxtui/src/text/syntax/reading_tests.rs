use std::sync::Arc;

use super::TokenKind::*;
use super::highlight::tokenize_any_length;
use super::{
    Block, Highlighter, Interpolation, Language, Mode, Rule, START, TokenKind, c_like, embedded_in,
    for_name, for_path, for_path_or_name, name_for_path, register, registered, tokenize,
    unregister,
};

fn language(path: &str) -> Arc<Language> {
    for_path(path).or_else(|| for_name(path)).unwrap()
}

fn lex_with<'a>(language: &Language, lines: &[&'a str]) -> Vec<(&'a str, TokenKind)> {
    let mut block = START;
    let mut tokens = Vec::new();
    let mut all = Vec::new();
    for &line in lines {
        tokenize(line, 0, language, &mut block, &mut tokens);
        all.extend(tokens.iter().map(|t| (&line[t.start..t.start + t.len], t.kind)));
    }
    all
}

fn lex<'a>(path: &str, lines: &[&'a str]) -> Vec<(&'a str, TokenKind)> {
    lex_with(&language(path), lines)
}

#[track_caller]
fn has(tokens: &[(&str, TokenKind)], text: &str, kind: TokenKind) {
    assert!(tokens.contains(&(text, kind)), "no {kind:?} {text:?} in {tokens:?}");
}

#[track_caller]
fn lacks(tokens: &[(&str, TokenKind)], text: &str, kind: TokenKind) {
    assert!(!tokens.contains(&(text, kind)), "a {kind:?} {text:?} in {tokens:?}");
}

#[test]
fn words_read_by_their_shape() {
    let t = lex("a.cs", &["Widget x; IOException err;"]);
    has(&t, "Widget", Type);
    has(&t, "IOException", Type);
    has(&lex("a.cs", &["const int MAX_SIZE = 10;"]), "MAX_SIZE", Constant);
    has(&lex("a.cs", &["#region Helpers"]), "#region", Directive);
    has(&lex("a.py", &["@app.route('/')"]), "@app", Directive);
    let t = lex("a.cs", &["Parse(x);"]);
    has(&t, "Parse", Function);
    assert!(t.iter().all(|x| x.1 != Type));
}

#[test]
fn newer_languages_recognise_keywords() {
    let cases = [
        ("a.rb", "def"),
        ("a.php", "function"),
        ("a.sql", "select"),
        ("a.lua", "local"),
        ("a.zig", "comptime"),
        ("a.swift", "guard"),
        ("a.kt", "fun"),
        ("a.hs", "where"),
        ("a.ex", "defmodule"),
        ("a.dart", "late"),
        ("a.ps1", "foreach"),
    ];
    for (path, keyword) in cases {
        let line = format!("{keyword} x");
        let t = lex(path, &[&line]);
        assert!(
            t.iter().any(|x| x.0 == keyword && matches!(x.1, Keyword | Control | Jump)),
            "{path}: {t:?}"
        );
    }
    for name in ["Dockerfile", "Makefile", "Gemfile", ".gitignore"] {
        assert!(for_path(name).is_some(), "{name}");
    }
}

#[test]
fn a_block_comment_carries_across_lines() {
    let cs = language("a.cs");
    let (mut block, mut t) = (START, Vec::new());
    tokenize("/* start", 0, &cs, &mut block, &mut t);
    assert!(t.iter().any(|x| x.kind == Comment));
    assert_ne!(block, START);
    tokenize("still comment */ code", 0, &cs, &mut block, &mut t);
    assert!(t.iter().any(|x| x.kind == Comment));
    assert_eq!(block, START);
}

#[test]
fn a_language_added_can_be_looked_up_and_taken_away() {
    let zork = Arc::new(c_like("zork"));
    assert!(registered(".zrk").is_none());
    register(".zrk", Arc::clone(&zork));
    assert!(Arc::ptr_eq(&registered(".ZRK").unwrap(), &zork));
    assert!(Arc::ptr_eq(&for_path_or_name("a.zrk").unwrap(), &zork));
    assert!(unregister(".zrk"));
    assert!(registered(".zrk").is_none());
    assert!(for_path_or_name("a.zrk").is_none());
    assert!(!unregister(".zrk"));
    let built_in = registered(".cs").unwrap();
    assert!(Arc::ptr_eq(&built_in, &for_path_or_name("x.cs").unwrap()));
}

#[test]
fn interpolation_holes_read_as_code() {
    let line = "var s = $\"the files {commit.ShortHash} changed {{x}}\";";
    let t = lex("a.cs", &[line]);
    has(&t, "{", Escape);
    has(&t, "ShortHash", Property);
    has(&t, "{{", Escape);
    has(&t, "$\"the files ", String);
    let cases = [
        ("a.ts", "const s = `hi ${user.name}!`;", "name", Property),
        ("a.py", "s = f\"hi {name.upper()}\"", "upper", Function),
        ("a.kt", "val s = \"hi ${user.name}\"", "name", Property),
        ("a.swift", "let s = \"hi \\(user)\"", "\\(", Escape),
        ("a.rb", "s = \"hi #{name}\"", "#{", Escape),
        ("a.sh", "echo \"home is $HOME and ${USER}\"", "$HOME", Variable),
    ];
    for (path, line, text, kind) in cases {
        has(&lex(path, &[line]), text, kind);
    }
}

#[test]
fn verbatim_strings_have_no_backslash_escapes() {
    let t = lex("a.cs", &["var p = @\"C:\\temp\\\"\"x\"\"\";"]);
    assert!(t.iter().all(|x| x.0 != "\\t"));
    has(&t, "\"\"", Escape);
    has(&lex("a.go", &["fmt.Println(\"a\\nb\\u00e9\")"]), "\\n", Escape);
}

#[test]
fn members_types_and_definitions() {
    let t = lex("a.cs", &["var n = state.Status.Count(s => s.HasStaged);"]);
    has(&t, "Status", Property);
    has(&t, "Count", Function);
    has(&t, "HasStaged", Property);
    let types = [
        ("a.rs", "let x: u32 = 1;", "u32"),
        ("a.go", "var e error", "error"),
        ("a.ts", "let n: number = 1;", "number"),
        ("a.py", "def f(x: int) -> str:", "str"),
    ];
    for (path, line, name) in types {
        has(&lex(path, &[line]), name, Type);
    }
    let defined = [
        ("a.rs", "pub fn parse_args() {", "parse_args"),
        ("a.py", "def run_all(self):", "run_all"),
        ("a.go", "func main() {", "main"),
        ("a.js", "function boot () {}", "boot"),
    ];
    for (path, line, name) in defined {
        has(&lex(path, &[line]), name, Function);
    }
    let t = lex("a.go", &["func (r *Repo) Open() error {"]);
    lacks(&t, "r", Function);
    has(&t, "Open", Function);
}

#[test]
fn rust_lifetimes_macros_and_characters() {
    let t = lex("a.rs", &["fn f<'a>(x: &'a str) { println!(\"{}\", 'c'); }"]);
    has(&t, "'a", Type);
    has(&t, "println", Function);
    has(&t, "'c'", String);
}

#[test]
fn numbers_words_and_variables() {
    for number in ["0x1F_FF", "1_000_000", "1.5e-3", "2.0f"] {
        let line = format!("var x = {number};");
        has(&lex("a.cs", &[&line]), number, Number);
    }
    has(&lex("a.sql", &["SELECT id FROM users WHERE x"]), "SELECT", Keyword);
    has(&lex("a.sql", &["select id from users"]), "select", Keyword);
    let t = lex("a.sh", &["export PATH=$HOME/bin:$PATH"]);
    has(&t, "PATH", Variable);
    has(&t, "$HOME", Variable);
    has(&lex("a.sh", &["echo ${1:-none} $@"]), "$@", Variable);
    has(&lex("a.py", &["elif x == 'a':"]), "elif", Control);
}

#[test]
fn markup_tags_attributes_values_entities() {
    let t = lex("a.csproj", &["<PackageReference Include=\"QxTui\" Version=\"[0.1.30]\" /> &amp;"]);
    has(&t, "<PackageReference", Tag);
    has(&t, "Include", Attribute);
    has(&t, "\"QxTui\"", String);
    has(&t, "/>", Tag);
    has(&t, "&amp;", Escape);
    has(&lex("a.html", &["<!DOCTYPE html>"]), "<!DOCTYPE", Directive);
    has(&lex("a.xaml", &["    Width=\"100\""]), "Width", Attribute);
}

#[test]
fn data_keys_and_sections() {
    let t = lex("a.json", &["  \"name\": \"qxgit\", \"n\": 3"]);
    has(&t, "\"name\"", Property);
    has(&t, "\"qxgit\"", String);
    has(&t, "3", Number);
    has(&lex("a.yml", &["  name: build # ci"]), "name", Property);
    has(&lex("a.yml", &["  - run: make test"]), "run", Property);
    has(&lex("a.yml", &["base: &defaults"]), "&defaults", Variable);
    has(&lex("a.yml", &["  enabled: true"]), "true", Keyword);
    has(&lex("a.toml", &["[tool.qxgit]"]), "[tool.qxgit]", Type);
    has(&lex("a.toml", &["theme = \"vague\""]), "theme", Property);
    has(&lex("a.ini", &["; a comment"]), "; a comment", Comment);
    has(&lex("Dockerfile", &["FROM alpine AS build"]), "FROM", Keyword);
    has(&lex("Dockerfile", &["ENV PATH=$PATH:/x"]), "$PATH", Variable);
}

#[test]
fn css_selectors_properties_colours() {
    has(&lex("a.css", &[".panel > a:hover {"]), ".panel", Function);
    let t = lex("a.css", &["  color: #aeaed1;"]);
    has(&t, "color", Property);
    has(&t, "#aeaed1", Number);
    let t =
        lex("a.css", &[".card, #main { color: #ff0000; margin-top: 2px }", "  padding: 0;", "}"]);
    has(&t, ".card", Function);
    has(&t, "#main", Constant);
    has(&t, "color", Property);
    has(&t, "margin-top", Property);
    has(&t, "#ff0000", Number);
    has(&t, "padding", Property);
}

#[test]
fn markdown_headings_lists_code_emphasis_links() {
    has(&lex("a.md", &["## Keys"]), "## Keys", Heading);
    let t = lex("a.md", &["- press `i` to **rebase**"]);
    has(&t, "-", Keyword);
    has(&t, "`i`", String);
    has(&t, "**rebase**", Constant);
    has(&lex("a.md", &["see [docs](https://x.y)"]), "[docs]", Function);
}

#[test]
fn a_fence_with_no_language_is_text() {
    let md = language("a.md");
    let (mut block, mut t) = (START, Vec::new());
    tokenize("```", 0, &md, &mut block, &mut t);
    assert_ne!(block, START);
    tokenize("var x = 1;", 0, &md, &mut block, &mut t);
    assert!(t.iter().any(|x| x.kind == String));
    tokenize("```", 0, &md, &mut block, &mut t);
    assert_eq!(block, START);
}

#[test]
fn operators_and_brackets_never_swallow_a_comment() {
    let t = lex(
        "a.cs",
        &[
            "if (a >= b && !done) { x += f(y)[0]; } // end",
            "int z = a /* mid */ - 1;",
            "var f = x => x*2;//tight",
        ],
    );
    for op in [">=", "&&", "!", "+=", "=>", "-"] {
        has(&t, op, Operator);
    }
    for p in ["(", "]", ";"] {
        has(&t, p, Punctuation);
    }
    for c in ["// end", "/* mid */", "//tight"] {
        has(&t, c, Comment);
    }
    let t = lex("a.sh", &["if [ -f x ]; then ls -la --color | grep y > out; fi"]);
    assert!(t.iter().all(|x| x.1 != Operator));
    has(&t, "[", Punctuation);
}

#[test]
fn tokens_never_overlap_and_stay_in_order() {
    let lines = [
        "/// See https://example.com/a?b=1, TODO: tidy (NOTE this) FIXME",
        "var s = $\"at {x.Y:N2} https://x.y/z\\n\"; // FIXME: http://a.b/c.",
        "x = \"TODO is no marker in a string\"; /* BUG: but here */ y = 2;",
    ];
    let cs = language("cs");
    let (mut block, mut tokens) = (START, Vec::new());
    for line in lines {
        tokenize(line, 0, &cs, &mut block, &mut tokens);
        let mut end = 0;
        for t in &tokens {
            assert!(t.start >= end && t.len > 0, "overlap at {} in {line}", t.start);
            end = t.start + t.len;
        }
        assert!(end <= line.len());
    }
}

#[test]
fn comments_pick_out_markers_and_links() {
    let t = lex(
        "a.cs",
        &[
            "/// Reads a file. See https://example.com/docs.",
            "// TODO: handle FIXME later, not TODOS",
            "//// a rule of slashes",
            "var url = \"https://api.example.com/v1\"; // NOTE fine",
        ],
    );
    has(&t, "/// Reads a file. See ", DocComment);
    has(&t, "https://example.com/docs", Link);
    has(&t, "TODO", Marker);
    has(&t, "FIXME", Marker);
    lacks(&t, "TODOS", Marker);
    has(&t, "//// a rule of slashes", Comment);
    has(&t, "https://api.example.com/v1", Link);
    has(&t, "NOTE", Marker);
    let marks = t.iter().filter(|x| x.1 == Marker && x.0 == "TODO").count()
        + t.iter().filter(|x| x.0 == "FIXME").count();
    assert_eq!(marks, 2);
}

#[test]
fn a_fence_that_names_a_language_is_read_by_it() {
    let t = lex(
        "a.md",
        &[
            "# Title",
            "```rust",
            "fn main() { /* open",
            "still */ let x = 1; }",
            "```",
            "plain `code` again",
            "```python title=\"x\"",
            "def run(): return None",
            "```",
        ],
    );
    has(&t, "# Title", Heading);
    has(&t, "fn", Keyword);
    has(&t, "main", Function);
    has(&t, "/* open", Comment);
    has(&t, "still */", Comment);
    has(&t, "let", Keyword);
    has(&t, "`code`", String);
    has(&t, "def", Keyword);
    has(&t, "run", Function);
    assert!(t.iter().all(|x| x.0 != "let x = 1; }"));
}

#[test]
fn the_state_inside_a_fence_says_which_language_it_is() {
    let md = language("markdown");
    let (mut block, mut t) = (START, Vec::new());
    assert!(embedded_in(block).is_none());
    tokenize("```json", 0, &md, &mut block, &mut t);
    assert!(Arc::ptr_eq(&embedded_in(block).unwrap(), &language("json")));
    tokenize("{ \"a\": 1 }", 0, &md, &mut block, &mut t);
    tokenize("```", 0, &md, &mut block, &mut t);
    assert_eq!(block, START);
}

#[test]
fn html_reads_scripts_and_styles_in_their_own_language() {
    let t = lex(
        "a.html",
        &[
            "<script type=\"module\">",
            "  const total = items.map(x => x * 2); // sum",
            "</script><p class=\"x\">text</p>",
            "<style>",
            "  .card { color: #ff0000; }",
            "</style>",
            "<script>let inline = `a${b}`;</script><b>",
        ],
    );
    has(&t, "<script", Tag);
    has(&t, "type", Attribute);
    has(&t, "const", Keyword);
    has(&t, "map", Function);
    has(&t, "// sum", Comment);
    has(&t, "</script", Tag);
    has(&t, "<p", Tag);
    has(&t, "color", Property);
    has(&t, "let", Keyword);
    has(&t, "<b", Tag);
}

#[test]
fn a_diff_marks_its_lines() {
    let lines = [
        "diff --git a/x.cs b/x.cs",
        "--- a/x.cs",
        "+++ b/x.cs",
        "@@ -1,3 +1,3 @@ class X",
        " same",
        "-old line",
        "+new line",
    ];
    let t = lex("fix.patch", &lines);
    has(&t, lines[0], Directive);
    has(&t, lines[1], Directive);
    has(&t, lines[3], Function);
    has(&t, "-old line", Deleted);
    has(&t, "+new line", Inserted);
    assert!(t.iter().all(|x| !x.0.contains("same")));
}

#[test]
fn newer_languages_know_their_keywords_and_shapes() {
    let cases: [(&str, &str, &[&str]); 11] = [
        ("a.fs", "let rec fib n = if n < 2 then n else fib (n - 1)", &["let", "rec"]),
        ("a.nix", "let pkgs = import <nixpkgs> {}; in pkgs.hello", &["let", "import"]),
        ("main.tf", "resource \"aws_s3_bucket\" \"b\" { count = 2 }", &["resource", "count"]),
        ("a.proto", "message Person { repeated string name = 1; }", &["message", "repeated"]),
        ("a.graphql", "query Hero($id: ID!) { hero(id: $id) { name } }", &["query"]),
        ("a.jl", "function area(r) return pi * r^2 end", &["function", "return"]),
        ("a.pl", "my $x = shift; print \"$x\\n\" if defined $x;", &["my", "print"]),
        ("a.nim", "proc add(a, b: int): int = return a + b", &["proc", "return"]),
        ("a.scala", "case class P(x: Int) extends Q", &["case", "extends"]),
        ("a.ml", "let rec go x = match x with | [] -> 0", &["match", "with"]),
        ("a.r", "f <- function(x) if (x > 1) TRUE else FALSE", &["function", "else"]),
    ];
    for (path, line, words) in cases {
        let t = lex(path, &[line]);
        for &word in words {
            assert!(
                t.iter().any(|x| x.0 == word && matches!(x.1, Keyword | Control | Jump)),
                "{path} {word}: {t:?}"
            );
        }
    }
    has(&lex("a.graphql", &["query Hero($id: ID!) { hero }"]), "$id", Variable);
    has(&lex("a.pl", &["my @list = (1, 2);"]), "@list", Variable);
    has(&lex("a.nim", &["## documents the proc"]), "## documents the proc", DocComment);
    has(&lex("a.fs", &["(* a comment *) let x = 1"]), "(* a comment *)", Comment);
    has(&lex("a.proto", &["int32 id = 1;"]), "int32", Type);
    has(&lex("a.jl", &["@time run()"]), "@time", Directive);
}

#[test]
fn branches_and_jumps_are_kinds_of_their_own() {
    let t = lex(
        "a.cs",
        &[
            "try { if (x) return; else throw new E(); } catch (E e) { await f(); } finally { }",
            "public class C { void M() { foreach (var i in s) { switch (i) { case 1: break; default: continue; } } } }",
        ],
    );
    for w in ["if", "else", "foreach", "switch", "case", "default"] {
        has(&t, w, Control);
    }
    for w in ["try", "return", "throw", "catch", "await", "finally", "break", "continue"] {
        has(&t, w, Jump);
    }
    for w in ["new", "public", "class", "void", "var", "in"] {
        has(&t, w, Keyword);
    }
    let py = lex("a.py", &["for x in y:", "    raise E from e", "    yield x"]);
    has(&py, "for", Control);
    has(&py, "raise", Jump);
    has(&py, "yield", Jump);
    has(&py, "in", Keyword);
    has(&lex("a.scala", &["case class P(x: Int)"]), "case", Keyword);
    has(&lex("a.scala", &["  case P(x) => x"]), "case", Control);
    assert!(
        lex("a.json", &["{\"if\": 1, \"return\": 2}"])
            .iter()
            .all(|x| !matches!(x.1, Control | Jump))
    );
}

/// A rule that colours every `prefix` and the characters of `tail` after it, from `group` bytes in.
fn after(
    prefix: &'static str,
    tail: fn(char) -> bool,
    group: usize,
    kind: TokenKind,
    inside_text: bool,
) -> Rule {
    Rule {
        kind,
        inside_text,
        find: Arc::new(move |line: &str, start, spans| {
            let lowered = line.to_ascii_lowercase();
            for (at, _) in lowered[start..].match_indices(&prefix.to_ascii_lowercase()) {
                let at = start + at;
                let from = at + prefix.len();
                let end = line[from..].find(|c| !tail(c)).map_or(line.len(), |n| from + n);
                if end > from {
                    spans.push(at + group..end);
                }
            }
        }),
    }
}

#[test]
fn rules_of_your_own_replace_what_the_language_saw_and_leave_text_alone() {
    let digit: fn(char) -> bool = |c| c.is_ascii_digit();
    let mine = Language {
        rules: vec![
            after("Log.", char::is_alphanumeric, 0, Marker, false),
            after("#", digit, 1, Link, false),
            after("jira-", digit, 0, Link, true),
        ],
        ..(*language("cs")).clone()
    };
    let t = lex_with(
        &mine,
        &["Log.Warn(x); // Log.Info here, see JIRA-12", "var s = \"Log.Error #7\"; fix(#42);"],
    );
    has(&t, "Log.Warn", Marker);
    lacks(&t, "Log.Info", Marker);
    lacks(&t, "Log.Error", Marker);
    has(&t, "JIRA-12", Link);
    has(&t, "42", Link);
    lacks(&t, "7", Link);
    has(&t, "var", Keyword);
    lacks(&lex("cs", &["Log.Warn(x);"]), "Log.Warn", Marker);
}

#[test]
fn a_rule_with_empty_or_broken_spans_is_passed_over() {
    let odd = Rule {
        kind: Marker,
        inside_text: true,
        // one of them backwards: an app's function may hand back anything
        #[allow(clippy::reversed_empty_ranges)]
        find: Arc::new(|_, _, spans| spans.extend([0..0, 1..2, 3..99, 2..1])),
    };
    let mine = Language { rules: vec![odd], ..(*language("cs")).clone() };
    assert_eq!(lex_with(&mine, &["é int"]), lex("cs", &["é int"]));
}

#[test]
fn a_scanner_of_your_own_keeps_its_state_and_takes_rules() {
    let logs = Language {
        scanner: Some(Arc::new(
            |line: &str, start, state: &mut i32, tokens: &mut Vec<super::Token>| {
                if *state == 1 {
                    tokens.push(super::Token { start, len: line.len() - start, kind: String });
                    if line.contains("END") {
                        *state = START;
                    }
                    return;
                }
                if line.contains("BEGIN") {
                    *state = 1;
                }
                if line[start..].starts_with('[')
                    && let Some(close) = line.find(']')
                {
                    let kind = if line.contains("error") { Deleted } else { Keyword };
                    tokens.push(super::Token { start, len: close + 1 - start, kind });
                }
            },
        )),
        rules: vec![Rule {
            kind: Number,
            inside_text: false,
            find: Arc::new(|line: &str, _, spans| {
                spans.extend(line.match_indices("12ms").map(|(at, m)| at..at + m.len()));
            }),
        }],
        ..Language::default()
    };
    register(".mylog", Arc::new(logs));
    let t = lex_with(
        &language("run.mylog"),
        &["[info] started in 12ms", "[error] BEGIN", "stack line", "END", "[info] done"],
    );
    has(&t, "[info]", Keyword);
    has(&t, "12ms", Number);
    has(&t, "[error]", Deleted);
    has(&t, "stack line", String);
    has(&t, "END", String);
    assert_eq!(t.iter().filter(|x| x.0 == "[info]").count(), 2);
    unregister(".mylog");
}

#[test]
fn a_raw_string_opens_with_or_without_dollars_and_closes_again() {
    let cs = language("cs");
    for opener in
        ["var s = \"\"\"", "var s = $\"\"\"", "var s = $$\"\"\"", "string W() => $$\"\"\""]
    {
        let (mut state, mut t) = (START, Vec::new());
        tokenize(opener, 0, &cs, &mut state, &mut t);
        assert_ne!(state, START, "{opener}");
        tokenize("  if (x) { \"y\": 1 }", 0, &cs, &mut state, &mut t);
        assert_eq!(t.iter().map(|x| x.kind).collect::<Vec<_>>(), [String], "{opener}");
        tokenize("  \"\"\";", 0, &cs, &mut state, &mut t);
        assert_eq!(state, START, "{opener}");
        tokenize("int z = 1;", 0, &cs, &mut state, &mut t);
        assert_eq!(t[0].kind, Keyword);
    }
    let (mut state, mut t) = (START, Vec::new());
    tokenize("var s = $\"a{b}c\"; int x;", 0, &cs, &mut state, &mut t);
    assert_eq!(state, START);
    assert!(t.iter().any(|x| x.kind == Keyword && x.start > 15));
}

// ---- what the port does better ---------------------------------------

/// The tokens of one line: in order, none over another, on character boundaries.
#[track_caller]
fn sound(path: &str, line: &str) {
    let (mut block, mut tokens) = (START, Vec::new());
    tokenize(line, 0, &language(path), &mut block, &mut tokens);
    let mut end = 0;
    for t in &tokens {
        assert!(t.start >= end && t.len > 0, "overlap at {} in {line:?}: {tokens:?}", t.start);
        end = t.start + t.len;
        assert!(line.get(t.start..end).is_some(), "half a character in {line:?}: {tokens:?}");
    }
}

#[test]
fn nothing_in_a_hole_or_a_script_passes_its_end() {
    // the hole closes inside what would be a comment block, and before a `${` with no brace
    sound("a.cs", "$\"{/*}*/\" x");
    sound("a.ts", "`${a ${b}`");
    sound("a.sh", "\"$(\" )");
    sound("a.rb", "\"#{$}{x\" }");
    sound("a.html", "<script>/* open </script> */ <b>");
    sound("a.html", "<style>\"</style>\"");
    let t = lex("a.html", &["<script>/* open</script><b>"]);
    has(&t, "/* open", Comment);
    has(&t, "</script", Tag);
    has(&t, "<b", Tag);
}

#[test]
fn no_word_passes_the_end_of_a_hole_closed_by_a_letter() {
    let language = Language {
        interpolations: vec![Interpolation::new('"', "", "{", "a")],
        variable_prefixes: "$@".into(),
        symbols: true,
        lifetimes: true,
        directive_chars: "#".into(),
        ..c_like("a")
    };
    // an identifier, a lifetime, a variable of each kind, a symbol, a directive
    for word in ["Xa", "''xa", "$xa", "@@xa", ":xa", " #xa", "éXa"] {
        let line = format!("\"{{{word}}}\" y");
        let tokens = lex_with(&language, &[&line]);
        let mut end = 0;
        for (text, _) in &tokens {
            let at = text.as_ptr() as usize - line.as_ptr() as usize;
            assert!(at >= end, "overlap in {line:?}: {tokens:?}");
            end = at + text.len();
        }
        has(&tokens, "a", TokenKind::Escape);
    }
}

#[test]
fn a_character_past_the_first_plane_is_never_cut_in_half() {
    let t = lex("a.cs", &["\"\\😀\" x"]);
    has(&t, "\\😀", Escape);
    sound("a.cs", "\"\\u12😀😀\"");
    has(&lex("a.rs", &["let c = '😀';"]), "'😀'", String);
}

#[test]
fn the_highlighter_carries_blocks_across_lines_and_languages_have_names() {
    let mut h = Highlighter::new(for_name("cs"));
    assert_eq!(h.line("/* open")[0].kind, Comment);
    assert_eq!(h.line("still */ int x = 1;")[0].kind, Comment);
    assert_eq!(name_for_path("a/b/Table.cs"), "cs");
    assert_eq!(name_for_path("docker/Dockerfile"), "Dockerfile");
    assert_eq!(name_for_path("notes.txt"), "");
    assert!(Highlighter::new(for_name("nope")).line("int x;").is_empty());
    assert!(for_name("python").is_some());
    assert!(Arc::ptr_eq(&for_name("rs").unwrap(), &for_name("rust").unwrap()));
}

#[test]
fn a_path_or_a_name_finds_a_language() {
    let same = |a: &str, b: &str| Arc::ptr_eq(&for_path_or_name(a).unwrap(), &for_name(b).unwrap());
    assert!(same("src/App.cs", "cs"));
    assert!(same("cs", "cs"));
    assert!(same("python", "python"));
    assert!(for_path_or_name("docker/Dockerfile").is_some());
    assert!(for_path_or_name("notes.txt").is_none());
    assert!(for_path_or_name("").is_none());
}

#[test]
fn holes_nested_too_deep_stay_string_instead_of_overflowing_the_stack() {
    let line = "`${".repeat(20_000);
    let js = language("js");
    // the stack a spawned thread gets
    let tokens = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let mut tokens = Vec::new();
            tokenize_any_length(&line, 0, &js, &mut START.clone(), &mut tokens);
            tokens
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(tokens.iter().filter(|t| t.kind == Escape).count(), 1000);
}

// plain blanks and words are stepped over, so a marker that begins with one must still be found
#[test]
fn a_marker_may_begin_with_a_blank_or_a_letter() {
    let comments =
        Language { line_comments: vec![" --".into(), "note".into()], ..Language::default() };
    // each in a language of its own, or a line comment would answer for the block's first byte
    let block = |open: &str| Language {
        blocks: vec![Block::new(open, ";", TokenKind::Comment)],
        ..Language::default()
    };
    for (language, line, at) in [
        (&comments, "a -- b", 1),
        (&comments, "a note b", 2),
        (&block("rem"), "a rem b", 2),
        (&block(" <"), "a < b", 1),
    ] {
        let mut tokens = Vec::new();
        tokenize(line, 0, language, &mut { START }, &mut tokens);
        assert_eq!(
            tokens.iter().map(|t| (t.start, t.kind)).collect::<Vec<_>>(),
            [(at, TokenKind::Comment)],
            "{line:?}"
        );
    }
}

#[test]
fn an_empty_text_of_a_language_matches_nowhere() {
    let line = "a = \"${e}\" <f> b // c /* d */";
    let modes = [
        Mode::Code,
        Mode::Markup,
        Mode::Json,
        Mode::Yaml,
        Mode::Toml,
        Mode::Markdown,
        Mode::Css,
        Mode::Diff,
    ];
    for mode in modes {
        let plain = Language { mode, operators: true, ..c_like("a") };
        let read = |language: &Language| lex_with(language, &[line, "```", line]);
        let with = |change: &dyn Fn(&mut Language)| {
            let mut language = plain.clone();
            change(&mut language);
            read(&language)
        };
        // as if it were not there
        let empty_opener = with(&|l| l.blocks.insert(0, Block::new("", "", Comment)));
        assert_eq!(empty_opener, read(&plain), "{mode:?}");
        let empty_opener = with(&|l| l.blocks.insert(0, Block::new("", "*/", Comment)));
        assert_eq!(empty_opener, read(&plain), "{mode:?}");
        let comment = with(&|l| l.line_comments.insert(0, "".into()));
        assert_eq!(comment, read(&plain), "{mode:?}");
        let doc = with(&|l| l.doc_comments.insert(0, "".into()));
        assert_eq!(doc, read(&plain), "{mode:?}");
        let hole = with(&|l| l.interpolations = vec![Interpolation::new('"', "", "", "")]);
        assert_eq!(hole, read(&plain), "{mode:?}");
        // nor does it stand in the way of one after it
        let good = Interpolation::new('"', "", "${", "}");
        let alone = with(&|l| l.interpolations = vec![good.clone()]);
        let empty = Interpolation::new('"', "", "", "}");
        let behind = with(&|l| l.interpolations = vec![empty.clone(), good.clone()]);
        assert_eq!(behind, alone, "{mode:?}");
        // these only have to come to an end
        with(&|l| l.interpolations = vec![Interpolation::new('"', "", "${", "")]);
        with(&|l| l.blocks = vec![Block::new("/*", "", Comment)]);
        with(&|l| l.blocks = vec![Block::new("```", "", Text)]);
        with(&|l| (l.quotes, l.string_prefixes, l.directive_chars) = Default::default());
    }
}

#[test]
fn a_block_with_an_empty_closer_stays_open() {
    let language = Language { blocks: vec![Block::new("/*", "", Comment)], ..c_like("a") };
    let tokens = lex_with(&language, &["x /* y", "a */ z"]);
    assert_eq!(tokens, [("/* y", Comment), ("a */ z", Comment)]);
}

#[test]
fn a_hole_ends_only_at_its_whole_closer() {
    let holes = |close: &str| Language {
        interpolations: vec![Interpolation::new('"', "", "${", close)],
        ..c_like("a")
    };
    let double = holes("}}");
    // a lone brace is not the closer: the hole runs on, and no token ends inside a character
    for line in ["\"${a}é\"", "\"${a}\"", "\"${a}", "\"${é}中}\""] {
        let mut tokens = Vec::new();
        tokenize(line, 0, &double, &mut { START }, &mut tokens);
        for t in &tokens {
            assert!(line.get(t.start..t.start + t.len).is_some(), "{line:?} {tokens:?}");
        }
        assert!(tokens.iter().all(|t| &line[t.start..t.start + t.len] != "}}"), "{line:?}");
    }
    let tokens = lex_with(&double, &["\"${ {1} }}é\""]);
    has(&tokens, "}}", TokenKind::Escape);
    has(&tokens, "1", TokenKind::Number);
    has(&tokens, "é\"", TokenKind::String);
    let tokens = lex_with(&holes("]"), &["\"${ a[1] ] 2\""]);
    has(&tokens, "]", TokenKind::Escape);
    has(&tokens, " 2\"", TokenKind::String);
}

#[test]
fn a_fence_after_two_others_reads_the_language_it_names() {
    let built_in = language("a.md");
    let mut own = (*built_in).clone();
    own.blocks.insert(0, Block::new("%%%", "%%%", TokenKind::Comment));
    let lines = ["~~~rs", "let a", "~~~", "a *b*"];
    assert_eq!(lex_with(&own, &lines), lex_with(&built_in, &lines));
}

#[test]
fn a_fence_with_an_empty_closer_stays_open() {
    let mut own = (*language("a.md")).clone();
    own.blocks = vec![Block::new("~~~", "", TokenKind::String)];
    // as it is, and with a language of its own to read the lines, as strings for the fence
    for opener in ["~~~", "~~~cs"] {
        let tokens = lex_with(&own, &[opener, "\"x\"", "\"b\""]);
        assert_eq!(
            tokens.iter().map(|(text, _)| *text).collect::<Vec<_>>(),
            [opener, "\"x\"", "\"b\""]
        );
        assert!(tokens.iter().all(|&(_, kind)| kind == TokenKind::String), "{tokens:?}");
    }
}

#[test]
fn odin_has_colours() {
    let odin = for_path("a.odin").unwrap();
    assert!(Arc::ptr_eq(&odin, &for_name("odin").unwrap()));
    let mut h = Highlighter::new(Some(odin));
    assert!(!h.line("main :: proc() {").is_empty());
}
