//! The language of code that nobody named, told only where its lines leave little doubt: colours
//! of the wrong language read worse than none, and prose or a program's output has to stay plain.
//!
//! Lines give points to the languages whose shapes they have. A language is told when it shows a
//! shape hardly any other writes, or two kinds of shape that only together point at it, leads well
//! over any other, and nothing marks the block as a language that can't be named here. Weak signs
//! alone never tell one, however many there are.

mod more;

use std::sync::Arc;

use super::{Language, for_name};

/// Lines looked at, and bytes of each, so that a long block costs no more than a short one.
const LINES: usize = 64;
const WIDTH: usize = 200;
/// By how much a language must lead the next.
const LEAD: u32 = 2;

/// A shape only one language writes.
const TELLING: u32 = 3;
/// A shape it shares with others, or with prose.
const HINT: u32 = 1;

/// In the order of [`NAMES`].
#[derive(Clone, Copy)]
enum Told {
    Rust,
    Python,
    Shell,
    C,
    CSharp,
    Java,
    JavaScript,
    Go,
    Ruby,
    Lua,
    Sql,
    Css,
    Toml,
    Yaml,
    Docker,
    Php,
    Zig,
    Odin,
    PowerShell,
    Swift,
    Kotlin,
    Scala,
    Haskell,
    Elixir,
    Dart,
    FSharp,
    OCaml,
    Nix,
    Hcl,
    Proto,
    GraphQl,
    R,
    Julia,
    Perl,
    Nim,
}

const NAMES: [&str; 35] = [
    "rust",
    "python",
    "sh",
    "c",
    "cs",
    "java",
    "js",
    "go",
    "ruby",
    "lua",
    "sql",
    "css",
    "toml",
    "yaml",
    "dockerfile",
    "php",
    "zig",
    "odin",
    "powershell",
    "swift",
    "kotlin",
    "scala",
    "haskell",
    "elixir",
    "dart",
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
];

/// The language of `code`, none when it could as well be another or no code at all. Reads the
/// first few dozen lines and the last.
pub fn guess(code: &str) -> Option<Arc<Language>> {
    for_name(name_of(code)?)
}

fn name_of(code: &str) -> Option<&'static str> {
    let code = code.trim_matches(['\n', '\r']);
    let lines: Vec<&str> =
        code.lines().take(LINES).map(cut).filter(|line| !line.trim().is_empty()).collect();
    let first = lines.first()?.trim();
    if lines.iter().any(|line| is_report(line)) {
        return None;
    }
    if let Some(interpreter) = first.strip_prefix("#!") {
        return script(interpreter);
    }
    let last = cut_front(code.trim_end()).trim();
    if let Some(found) = whole(first, last, &lines) {
        return Some(found);
    }
    let sentences = lines.iter().filter(|line| is_sentence(line)).count();
    if sentences * 3 > lines.len() {
        return None;
    }
    let mut points = [0u32; NAMES.len()];
    let mut telling = [false; NAMES.len()];
    let mut give = |told: Told, much: u32| {
        points[told as usize] += much;
        telling[told as usize] |= much >= TELLING;
    };
    let mut seen = Seen::default();
    for line in &lines {
        read(line, &mut seen, &mut give);
        more::read(line, &mut seen, &mut give);
    }
    seen.close(&mut give);
    let possible = || (0..NAMES.len()).filter(|&at| seen.ruled_out & (1 << at) == 0);
    let best = possible().max_by_key(|&at| points[at])?;
    let next = possible().filter(|&at| at != best).map(|at| points[at]).max()?;
    (telling[best] && points[best] >= next + LEAD).then_some(NAMES[best])
}

fn cut(line: &str) -> &str {
    &line[..line.floor_char_boundary(WIDTH)]
}

/// The end of the last line, no more of it than [`cut`] keeps of a line.
fn cut_front(code: &str) -> &str {
    let from = code.ceil_char_boundary(code.len().saturating_sub(WIDTH));
    let end = &code[from..];
    end.rsplit('\n').next().unwrap_or(end)
}

/// What compilers and interpreters say: it quotes code and is none.
fn is_report(line: &str) -> bool {
    let line = line.trim_start();
    ["error:", "error[", "warning:", "Traceback (", "File \"", "--> ", "Exception in thread"]
        .iter()
        .any(|start| line.starts_with(start))
}

fn script(interpreter: &str) -> Option<&'static str> {
    let mut words = interpreter.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|word| !word.starts_with('-'))?;
    }
    Some(match program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.') {
        "sh" | "bash" | "zsh" | "dash" | "fish" => "sh",
        "python" => "python",
        "ruby" => "ruby",
        "node" | "deno" | "bun" => "js",
        "lua" => "lua",
        "perl" => "perl",
        _ => return None,
    })
}

/// The languages that show in how the whole block begins and ends.
fn whole(first: &str, last: &str, lines: &[&str]) -> Option<&'static str> {
    let after = |start: &str| first.strip_prefix(start);
    if first.starts_with("<?php") {
        return Some("php");
    }
    if first.starts_with("diff --git ")
        || lines.iter().any(|line| is_hunk(line))
        || lines.windows(2).any(|two| two[0].starts_with("--- ") && two[1].starts_with("+++ "))
    {
        return Some("diff");
    }
    let opens_tag = after("<").is_some_and(|rest| {
        rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '!' || c == '?')
    });
    if opens_tag && last.ends_with('>') {
        let closed = lines.iter().any(|line| line.contains("</") || line.contains("/>"));
        let declared = first.starts_with("<?xml") || first.starts_with("<!");
        return (closed || declared).then_some("html");
    }
    is_json(first, last, lines).then_some("json")
}

fn is_hunk(line: &str) -> bool {
    line.strip_prefix("@@ -").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// Braces or brackets around lines that are each a `"key":`, a value or a bracket.
fn is_json(first: &str, last: &str, lines: &[&str]) -> bool {
    let opens = first.starts_with(['{', '[']);
    if !opens || !last.ends_with(['}', ']']) {
        return false;
    }
    let value = |text: &str| {
        let text = text.trim_start_matches(['{', '[', ' ']);
        text.is_empty()
            || text.starts_with(['"', '}', ']', ',', '-', '/'])
            || text.starts_with(|c: char| c.is_ascii_digit())
            || ["true", "false", "null"].iter().any(|word| text.starts_with(word))
    };
    lines.iter().all(|line| value(line.trim()))
        && lines.iter().any(|line| line.contains("\":") || line.contains("\": "))
}

/// Prose: a capital, several words, a stop at the end.
fn is_sentence(line: &str) -> bool {
    let line = line.trim();
    line.starts_with(char::is_uppercase) && line.ends_with(['.', '?', '!']) && words_of(line) > 3
}

/// What only several lines together tell.
#[derive(Default)]
struct Seen {
    end: u32,
    ruby_open: bool,
    lua_open: bool,
    /// A `FROM` and another instruction of an image's recipe.
    from: bool,
    step: bool,
    /// A table's `[name]` and a `name = value`.
    table: bool,
    set: u32,
    /// A shape of JavaScript that others have too, and a second one beside it.
    function: bool,
    statement: bool,
    /// A `SELECT` still waiting for its `FROM`.
    select: bool,
    /// A makefile's `target:`, waiting for the tab of its recipe.
    target: bool,
    /// The languages a mark of another one speaks against, a bit for each [`Told`].
    ruled_out: u64,
    /// Shapes that only tell in pairs: a C++ class and its `public:`, a TypeScript interface and
    /// a typed field, a protocol's message and a numbered field.
    class: bool,
    access: bool,
    interface: bool,
    typed: bool,
    message: bool,
    numbered: bool,
    /// A GraphQL type and a `name: Type!`, and Julia's `using` and `println`.
    schema: bool,
    required: bool,
    using: bool,
    printed: bool,
    /// Whether the first key starts small as a setting's does: a heading or a program's report
    /// capitalises it.
    small_key: Option<bool>,
    /// The indent of a `key:` with nothing after it, and the lines found under one.
    parent: Option<usize>,
    nested: u32,
    pairs: u32,
    lines: u32,
    /// A `selector {` and properties under it.
    rule: bool,
    properties: u32,
}

impl Seen {
    fn rule_out(&mut self, told: Told) {
        self.ruled_out |= 1 << told as u32;
    }

    fn close(&self, give: &mut impl FnMut(Told, u32)) {
        if self.end > 0 && self.ruby_open {
            give(Told::Ruby, TELLING);
        }
        if self.end > 0 && self.lua_open {
            give(Told::Lua, TELLING);
        }
        if self.from && self.step {
            give(Told::Docker, 3 * TELLING);
        }
        if self.table && self.set > 0 {
            give(Told::Toml, TELLING);
        }
        if self.function && self.statement {
            give(Told::JavaScript, TELLING);
        }
        if self.class && self.access {
            give(Told::C, TELLING);
        }
        if self.interface && self.typed {
            give(Told::JavaScript, TELLING);
        }
        if self.schema && self.required {
            // twice, so that its `name: Type` lines are not read as settings
            give(Told::GraphQl, 2 * TELLING);
        }
        if self.using && (self.end > 0 || self.printed) {
            give(Told::Julia, TELLING);
        }
        if self.message && self.numbered {
            give(Told::Proto, TELLING);
        }
        // names and values alone are as often what a program printed: they have to nest
        if self.nested >= 2 && self.pairs * 4 >= self.lines * 3 && self.small_key == Some(true) {
            give(Told::Yaml, TELLING);
        }
        if self.rule && self.properties > 0 {
            give(Told::Css, 2 * TELLING);
        }
    }
}

fn read(line: &str, seen: &mut Seen, give: &mut impl FnMut(Told, u32)) {
    foreign(line, seen);
    let indent = line.len() - line.trim_start().len();
    let line = line.trim();
    seen.lines += 1;
    let mut words = line.split_whitespace();
    let (first, second) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let starts = |start: &str| line.starts_with(start);
    let ends = |end: &str| line.ends_with(end);
    let has = |part: &str| line.contains(part);
    let code_end = ends("{") || ends(";") || ends(")");

    // Rust
    let item = line.strip_prefix("pub ").or_else(|| line.strip_prefix("pub(crate) "));
    let bare = item.unwrap_or(line);
    if (bare.starts_with("fn ") || bare.starts_with("async fn ")) && has("(") {
        give(Told::Rust, TELLING);
    }
    if starts("let mut ")
        || starts("use std::")
        || starts("use crate::")
        || starts("#[derive(")
        || starts("#[cfg(")
        || starts("#[test]")
        || starts("impl ") && ends("{")
        || starts("impl<")
        || has("println!(")
        || has("vec![")
        || item.is_some_and(|rest| {
            ["struct ", "enum ", "mod ", "use ", "trait "].iter().any(|k| rest.starts_with(k))
        })
    {
        give(Told::Rust, TELLING);
    }
    if first == "match" && ends("{") || has("::new(") || has("&self") || has("&mut ") {
        give(Told::Rust, HINT);
    }

    // Python
    if (starts("def ") || starts("async def ")) && ends(":")
        || starts("class ")
            && ends(":")
            && second.starts_with(char::is_uppercase)
            && (words_of(line) == 2 || has("("))
        || first == "from" && line.split_whitespace().nth(2) == Some("import")
        || starts("if __name__ ==")
        || starts("elif ") && ends(":")
        || line == "except:"
        || first == "except" && ends(":") && second.starts_with(|c: char| c.is_uppercase() || c == '(')
        // prose ends such lines in a colon too, with more words after
        || first == "with" && ends(":") && line.rsplit_once(" as ").is_some_and(|(_, name)| !name.contains(' '))
        || first == "for" && words_in(line) && ends(":") && iterates(line)
    {
        give(Told::Python, TELLING);
    }
    if first == "import" && !second.is_empty() && !ends(";") && !has(" from ") && !has("\"") {
        give(Told::Python, HINT);
    }
    if has("self.") || starts("print(") || line == "else:" || line == "try:" {
        give(Told::Python, HINT);
    }

    // shells
    let command = line.strip_prefix("$ ").unwrap_or(line);
    // prose begins with sudo too: it takes a prompt, or a command known by itself
    let as_root = command.strip_prefix("sudo ");
    if as_root.is_some() {
        give(Told::Shell, HINT);
    }
    if is_command(as_root.unwrap_or(command)) && !is_talk(command)
        || as_root.is_some() && starts("$ ")
        || starts("if [ ")
        || starts("if [[ ")
        || starts("export ") && second.split_once('=').is_some_and(|(name, _)| !name.is_empty())
        || starts("echo \"$")
        || first == "for" && words_in(line) && ends("; do")
        || line == "set -euo pipefail"
        || line == "set -e"
    {
        give(Told::Shell, TELLING);
    }
    if line == "fi" || line == "done" || line == "esac" || starts("echo ") || has("$(") {
        give(Told::Shell, HINT);
    }

    // C and C++
    if starts("#include <")
        || starts("#include \"")
        || starts("#ifndef ")
        || starts("int main(")
        || starts("template <")
        || starts("template<")
        || starts("typedef ")
        || ["std::cout", "std::cerr", "std::endl", "std::string ", "std::vector<"]
            .iter()
            .any(|k| has(k))
    {
        // a remark that names a C++ type is no C++
        give(Told::C, if starts("# ") { HINT } else { TELLING });
    }
    if starts("#define ") || has("printf(") && ends(";") || has("sizeof(") {
        give(Told::C, HINT);
    }

    // C#
    if line == "using System;"
        || starts("using System.") && ends(";")
        || starts("namespace ") && !ends(";") && has(".")
        || has("Console.Write")
        || has("{ get; ")
        || has(" async Task")
    {
        give(Told::CSharp, TELLING);
    }

    // Java
    if starts("import java.")
        || starts("import javax.")
        || has("System.out.print")
        || has("public static void main(String")
        || starts("@Override")
    {
        give(Told::Java, TELLING);
    }
    if (starts("public class ") || starts("private ") && code_end) && !has("=>") {
        give(Told::Java, HINT);
        give(Told::CSharp, HINT);
    }

    // JavaScript and TypeScript
    if has("console.log(")
        || has("document.getElementById")
        || has("document.querySelector")
        || starts("export default ")
        || starts("export const ")
        || starts("export function ")
        || starts("import ") && (has(" from '") || has(" from \""))
        || (starts("const ") || starts("let ")) && (has("require(") || has(") => "))
        || starts("async function ")
    {
        give(Told::JavaScript, TELLING);
    }
    if (starts("const ") || starts("let ") || starts("var ")) && ends(";") || has("=> {") {
        give(Told::JavaScript, HINT);
    }
    if starts("function ") && ends("{") || has(" === ") || has(" !== ") {
        seen.function = true;
        give(Told::JavaScript, HINT);
    }
    seen.statement |= ["const ", "let ", "var "].iter().any(|k| starts(k))
        || starts("return ") && ends(";")
        || has("=> ")
        || has("this.");

    // Go
    let typed = [" int", " string", " bool", " error", " byte", " []", " float64", "*testing."];
    if line == "package main"
        || line == "import ("
        || starts("import \"") && !ends(";") && !has("./")
        || starts("func (") && ends("{")
        || starts("func ") && ends("{") && !has(":") && !has("->") && typed.iter().any(|k| has(k))
        || has(":= range ")
        || starts("if err != nil")
        // the package's own name, not the end of another's
        || line.match_indices("fmt.").any(|(at, _)| {
            !line[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')
        })
    {
        give(Told::Go, TELLING);
    } else if starts("package ") && words_of(line) == 2
        || starts("func ") && ends("{")
        || has(" := ")
    {
        give(Told::Go, HINT);
    }

    // Ruby and Lua, which also need their `end`
    if line == "end" {
        seen.end += 1;
    }
    if starts("def ") && !ends(":") || starts("require '") || has(" do |") || starts("attr_") {
        seen.ruby_open = true;
    }
    if starts("puts ") {
        give(Told::Ruby, HINT);
    }
    if starts("local ") && (has(" = ") || starts("local function "))
        || has(" ~= ")
        || has("in pairs(")
        || has("in ipairs(")
        || starts("function ") && ends(")") && (first_call(line).contains([':', '.']))
        // Fortran and Pascal bracket their conditions, Lua hardly does
        || starts("if ") && !starts("if (") && ends(" then")
    {
        seen.lua_open = true;
        if starts("local ") {
            give(Told::Lua, HINT);
        }
    }

    // SQL: in capitals, or ended as a statement
    let shouted = !first.is_empty() && first.bytes().all(|b| b.is_ascii_uppercase());
    let verb = |verb: &str| first.eq_ignore_ascii_case(verb);
    let said = |part: &str| line.to_ascii_uppercase().contains(part);
    if (shouted || ends(";"))
        && (verb("select") && (shouted && has(" FROM ") || ends(";") && said(" FROM "))
            || verb("insert") && second.eq_ignore_ascii_case("into")
            || verb("create")
                && ["table", "view", "index", "unique", "or", "temporary"]
                    .iter()
                    .any(|w| second.eq_ignore_ascii_case(w))
            || verb("delete") && second.eq_ignore_ascii_case("from")
            || verb("update")
                && line.split_whitespace().nth(2).is_some_and(|w| w.eq_ignore_ascii_case("set"))
            || verb("alter") && second.eq_ignore_ascii_case("table"))
    {
        give(Told::Sql, TELLING);
    }
    // a lone SELECT is as likely a shouted word
    if verb("select") && shouted && !has(" FROM ") {
        seen.select = true;
    } else if seen.select && shouted && first == "FROM" {
        seen.select = false;
        give(Told::Sql, TELLING);
    }
    if shouted && ["FROM", "WHERE", "GROUP", "ORDER", "JOIN", "LEFT", "VALUES"].contains(&first) {
        give(Told::Sql, HINT);
    }

    // an image's recipe
    if first == "FROM" && words_of(line) <= 4 && !second.is_empty() {
        seen.from |= !ends(";") && !ends(",");
    }
    seen.step |= ["RUN", "COPY", "WORKDIR", "CMD", "ENTRYPOINT", "EXPOSE", "ENV"].contains(&first)
        && !second.is_empty();

    // TOML
    if starts("[") && ends("]") && line.trim_matches(['[', ']']).chars().all(is_key_char) {
        seen.table = line.len() > 2;
    }
    if let Some((key, value)) = line.split_once(" = ")
        && !key.is_empty()
        && key.chars().all(is_key_char)
        && (value.starts_with(['"', '[', '{'])
            || value == "true"
            || value == "false"
            || value.parse::<f64>().is_ok())
    {
        seen.set += 1;
    }

    // YAML
    let entry = line.strip_prefix("- ").unwrap_or(line);
    let key = entry
        .split_once(':')
        .filter(|(key, rest)| {
            !key.is_empty()
                && key.chars().all(is_key_char)
                && (rest.is_empty() || rest.starts_with(' '))
        })
        .filter(|_| !ends(";") && !ends(",") && !ends("{"));
    let listed = line.starts_with("- ");
    if key.is_some() || listed {
        seen.pairs += 1;
        if seen.parent.is_some_and(|parent| indent > parent) {
            seen.nested += 1;
        }
    }
    if let Some((name, _)) = key {
        seen.small_key.get_or_insert(!name.starts_with(char::is_uppercase));
    }
    if key.is_some_and(|(_, rest)| rest.is_empty()) {
        seen.parent = Some(seen.parent.map_or(indent, |parent| parent.min(indent)));
    }

    // CSS
    if ends("{") && !has("(") && !has("=") {
        seen.rule = true;
    }
    if ends(";") && line.split_once(':').is_some_and(|(name, _)| is_property(name)) {
        seen.properties += 1;
    }
}

/// Marks of languages that can't be told here but write shapes of ones that can.
fn foreign(raw: &str, seen: &mut Seen) {
    let line = raw.trim();
    let starts = |start: &str| line.starts_with(start);
    let has = |part: &str| line.contains(part);
    // Zig's `fn`
    if has("@import(") || has("fn ") && has(") !") {
        seen.rule_out(Told::Rust);
    }
    // Elixir's blocks
    if starts("defmodule ") || starts("def ") && line.ends_with(" do") {
        seen.rule_out(Told::Ruby);
    }
    // a variable of PHP or PowerShell
    let named = |rest: &str| rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    if ["($", ", $"].iter().any(|k| line.split(k).skip(1).any(named))
        || line.strip_prefix('$').is_some_and(named) && has(" = ")
    {
        seen.rule_out(Told::JavaScript);
    }
    // Kotlin, Scala and Swift
    if starts("fun ") || starts("override ") || starts("object ") {
        seen.rule_out(Told::Go);
    }
    // a makefile's rule
    if seen.target && raw.starts_with('\t') {
        for told in [Told::Shell, Told::Go, Told::Yaml] {
            seen.rule_out(told);
        }
    }
    seen.target = !raw.starts_with(char::is_whitespace)
        && line.split_once(':').is_some_and(|(name, rest)| {
            !name.is_empty() && name.chars().all(is_key_char) && !rest.starts_with('=')
        });
}

/// What comes before a line's first `(`.
fn first_call(line: &str) -> &str {
    line.split('(').next().unwrap_or(line)
}

fn is_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn words_of(line: &str) -> usize {
    line.split_whitespace().count()
}

/// `for name in …` or `for a, b in …`.
fn words_in(line: &str) -> bool {
    let mut words = line.split_whitespace().skip(1);
    let name = |word: &str| word.chars().all(|c| c.is_alphanumeric() || "_,()".contains(c));
    for word in words.by_ref().take(3) {
        if word == "in" {
            return true;
        }
        if !name(word) {
            break;
        }
    }
    false
}

/// Whether what a `for … in` goes over is one thing, as code writes it, and not several words.
fn iterates(line: &str) -> bool {
    line.split_once(" in ")
        .is_some_and(|(_, over)| !over.contains(' ') || over.contains(['(', '[']))
}

/// Words a sentence has and a command's arguments hardly do.
fn is_talk(line: &str) -> bool {
    const SMALL: [&str; 14] = [
        "a", "an", "the", "it", "is", "to", "of", "into", "for", "you", "your", "and", "this",
        "that",
    ];
    line.split_whitespace().skip(2).any(|word| SMALL.contains(&word))
}

/// A command as it is typed. The words after the program's name keep prose out ("make sure").
fn is_command(line: &str) -> bool {
    const COMMANDS: [(&str, &[&str]); 15] = [
        ("apt", &["install", "update", "upgrade", "remove"]),
        ("apt-get", &["install", "update", "upgrade", "remove"]),
        ("dnf", &["install", "update", "upgrade", "remove"]),
        ("brew", &["install", "update", "upgrade"]),
        ("pacman", &["-S", "-Syu", "-R"]),
        ("git", &["clone", "add", "commit", "push", "pull", "checkout", "init", "status"]),
        ("cargo", &["build", "run", "test", "new", "add", "install", "check"]),
        ("npm", &["install", "run", "init", "start", "test"]),
        ("pip", &["install", "uninstall", "freeze"]),
        ("pip3", &["install", "uninstall", "freeze"]),
        ("docker", &["run", "build", "pull", "compose", "exec", "ps"]),
        ("systemctl", &["start", "stop", "enable", "restart", "status", "--user"]),
        ("mkdir", &["-p"]),
        ("chmod", &["+x", "-R", "755", "644"]),
        ("curl", &["-s", "-L", "-O", "-o", "-fsSL", "-sSL"]),
    ];
    let mut words = line.split_whitespace();
    let (Some(program), Some(argument)) = (words.next(), words.next()) else { return false };
    COMMANDS.iter().any(|&(name, takes)| program == name && takes.contains(&argument))
        || program == "cd" && (argument.contains('/') || argument == "..")
}

fn is_property(name: &str) -> bool {
    const PROPERTIES: [&str; 24] = [
        "align-items",
        "background",
        "background-color",
        "border",
        "border-radius",
        "bottom",
        "color",
        "cursor",
        "display",
        "flex",
        "font-family",
        "font-size",
        "font-weight",
        "height",
        "justify-content",
        "left",
        "line-height",
        "margin",
        "padding",
        "position",
        "text-align",
        "top",
        "width",
        "z-index",
    ];
    let name = name.trim();
    let name = ["-top", "-bottom", "-left", "-right"]
        .iter()
        .find_map(|side| name.strip_suffix(side))
        .filter(|base| *base == "margin" || *base == "padding" || *base == "border")
        .unwrap_or(name);
    PROPERTIES.contains(&name)
}

/// The language of code by what was written over it, where [`for_name`] doesn't have it: media
/// types (`text/x-python`), a documentation tool's flags (`rust,no_run`) and other spellings.
/// None for a name that says plain text, as for one that says nothing.
pub fn for_written(written: &str) -> Option<Arc<Language>> {
    let folded = written.trim().to_ascii_lowercase();
    let mut name = folded.split([',', ';']).next()?.trim();
    for start in ["language-", "lang-", "source.", "text/", "application/", "x-"] {
        name = name.strip_prefix(start).unwrap_or(name);
    }
    let name = match name {
        "shell-session" | "shellsession" | "sh-session" | "bash-session" | "shellscript"
        | "shell-script" | "shell script" | "ksh" | "ash" => "sh",
        "python3" | "py3" | "pycon" | "ipython" => "python",
        "no_run" | "ignore" | "should_panic" | "compile_fail" => "rust",
        "c-sharp" => "cs",
        "objc" | "objective-c" | "objectivec" | "h++" => "c",
        "es6" | "ecmascript" | "nodejs" => "js",
        "jsonl" | "ndjson" => "json",
        "html5" | "xhtml" | "markup" | "mathml" => "html",
        "docker" => "dockerfile",
        "make" => "makefile",
        "pwsh" | "posh" => "powershell",
        "odinlang" => "odin",
        "ziglang" => "zig",
        "mysql" | "postgres" | "postgresql" | "sqlite" | "plsql" | "tsql" => "sql",
        "udiff" => "diff",
        "sass" => "scss",
        "systemd" => "ini",
        "text" | "plain" | "plaintext" | "txt" | "output" => return None,
        name => name,
    };
    for_name(name)
}

#[cfg(test)]
mod tests;
