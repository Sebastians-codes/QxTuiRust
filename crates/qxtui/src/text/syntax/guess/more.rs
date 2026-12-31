//! The shapes of the languages fewer people write: each is one hardly another writes, and one
//! that says which of its neighbours the block then can't be.

use super::{HINT, Seen, TELLING, Told, words_in, words_of};

pub(super) fn read(raw: &str, seen: &mut Seen, give: &mut impl FnMut(Told, u32)) {
    let line = raw.trim();
    let starts = |start: &str| line.starts_with(start);
    let ends = |end: &str| line.ends_with(end);
    let has = |part: &str| line.contains(part);
    let mut words = line.split_whitespace();
    let (first, second) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let bare = unmodified(line);
    let mut tell = |told: Told, rivals: &[Told], seen: &mut Seen| {
        give(told, TELLING);
        for &rival in rivals {
            seen.rule_out(rival);
        }
    };

    if has("@import(\"")
        || has("std.debug.print(")
        || starts("errdefer ")
        || starts("comptime ")
        || has("catch |")
        || has("@This()")
        || has("@intCast(")
        || has("return .{")
        || starts("test \"") && ends("{")
        || bare.starts_with("fn ") && returns_bare(line)
    {
        tell(Told::Zig, &[Told::Rust], seen);
    }

    if [":: proc", ":: struct", ":: enum", ":: union", ":: distinct "].iter().any(|k| has(k))
        || starts("import ") && (has("\"core:") || has("\"vendor:"))
    {
        tell(Told::Odin, &[Told::Go, Told::Haskell], seen);
    }

    let assigned = line.split_once(" = ").filter(|(name, _)| name.starts_with('$'));
    if starts_cmdlet(assigned.map_or(line, |(_, value)| value))
        || first == "function" && is_cmdlet(second)
        || has("| Where-Object")
        || has("| ForEach-Object")
        || starts("[CmdletBinding")
        || has("$env:") && !starts("//")
    {
        tell(Told::PowerShell, &[Told::Shell, Told::JavaScript, Told::Php], seen);
    }

    // Perl's objects write `$this->{name}`
    if line.split("$this->").skip(1).any(|after| after.starts_with(char::is_alphabetic)) {
        tell(Told::Php, &[Told::JavaScript], seen);
    }

    if ["import UIKit", "import SwiftUI", "import Foundation"].contains(&line)
        || ["guard let ", "@State ", "@IBOutlet "].iter().any(|k| starts(k))
        || has("var body: some View")
        || bare.starts_with("func ") && has(": ") && (has("->") || has(": String") || has(": Int"))
        || has("\"") && interpolates(line)
    {
        tell(Told::Swift, &[Told::Go, Told::Kotlin], seen);
    }

    if bare.starts_with("fun ") && has("(") && !has(" -> ") || starts("data class ") && has("(va") {
        tell(Told::Kotlin, &[Told::Go, Told::Swift], seen);
    }

    if starts("import scala.")
        || starts("case class ") && has("(")
        || starts("object ") && has(" extends ")
        || bare.starts_with("def ")
            && !ends(":")
            && line
                .split_once("): ")
                .is_some_and(|(_, typed)| typed.starts_with(char::is_uppercase))
    {
        tell(Told::Scala, &[Told::Go, Told::Ruby, Told::Kotlin], seen);
    }

    if raw.starts_with(char::is_lowercase)
        && line.split_once(" :: ").is_some_and(|(name, kind)| {
            !name.contains(' ')
                && !kind.starts_with("proc")
                && (kind.contains(" -> ") || kind.starts_with("IO "))
        })
        || starts("module ") && ends(" where") && words_of(line) == 3
        || starts("import qualified ")
        || line == "main = do"
    {
        tell(Told::Haskell, &[], seen);
    }

    if (starts("defmodule ") || starts("def ")) && ends(" do") || starts("defp ") {
        tell(Told::Elixir, &[Told::Ruby, Told::Scala], seen);
    }

    if starts("import 'dart:")
        || starts("import 'package:")
        || has("BuildContext ")
        || has(" extends StatelessWidget")
        || has(" extends StatefulWidget")
    {
        tell(Told::Dart, &[Told::Java], seen);
    }

    if starts("printfn ")
        || line == "open System"
        || starts("open System.") && words_of(line) == 2
        // an attribute, not the `[<object at 0x…>]` a program prints
        || line.strip_prefix("[<").is_some_and(|rest| rest.starts_with(char::is_uppercase))
            && ends(">]")
        || starts("let mutable ")
        || first == "member" && second.contains('.')
    {
        tell(Told::FSharp, &[Told::OCaml], seen);
    }

    if starts("let () =") || has("Printf.") || has("print_endline ") || starts("let ") && ends(";;")
    {
        tell(Told::OCaml, &[Told::FSharp], seen);
    }

    if has("mkDerivation")
        || has("with pkgs;")
        || has("import <nixpkgs>")
        || ends("}:") && has("...")
    {
        tell(Told::Nix, &[], seen);
    }

    if ["resource", "variable", "provider", "module", "output", "data"].contains(&first)
        && second.starts_with('"')
        && ends("{")
        || line == "terraform {"
    {
        tell(Told::Hcl, &[], seen);
    }

    if starts("syntax = \"proto")
        || starts("rpc ") && has(" returns (")
        || (first == "repeated" || first == "optional") && is_numbered(line)
    {
        tell(Told::Proto, &[], seen);
    }
    seen.message |= first == "message" && ends("{") && words_of(line) == 3;
    seen.numbered |= words_of(line) == 4 && is_numbered(line);

    if starts("fragment ") && has(" on ") && ends("{")
        || ["query", "mutation", "subscription"].contains(&first) && ends("{") && words_of(line) > 2
        || (starts("type Query") || starts("type Mutation")) && ends("{")
    {
        tell(Told::GraphQl, &[Told::Yaml], seen);
    }

    seen.schema |= ["type", "input", "interface"].contains(&first) && ends("{");
    seen.required |= is_required_field(line);

    if has("<- function(") || has("<- c(") || starts("library(") && ends(")") {
        tell(Told::R, &[], seen);
    }

    if starts("function ") && has("::") && ends(")")
        || first == "for" && words_in(line) && has(" in 1:") && !ends(":")
        || starts("mutable struct ") && !ends("{")
        || has("push!(")
    {
        tell(Told::Julia, &[Told::Lua], seen);
    }

    // `using Windows` is prose too: it takes an `end` or a call of Julia's beside it
    seen.using |= first == "using"
        && second.starts_with(char::is_uppercase)
        && (words_of(line) == 2 || second.ends_with([',', ':']));
    seen.printed |= starts("println(");

    if line == "use strict;"
        || line == "use warnings;"
        || ["my $", "my @", "my %", "my ($"].iter().any(|k| starts(k))
        // Go calls a subscription `sub`
        || first == "sub" && ends("{") && words_of(line) == 3
    {
        tell(Told::Perl, &[Told::JavaScript, Told::Php, Told::Shell], seen);
    }

    if starts("proc ") && has("(") && ends("=") || line == "when isMainModule:" {
        tell(Told::Nim, &[Told::Python, Told::Shell], seen);
    }

    // C++ and TypeScript, told as C and JavaScript are
    seen.class |= (first == "class" || first == "struct") && ends("{");
    seen.access |= ["public:", "private:", "protected:"].contains(&line);
    if first == "interface" && ends("{") {
        seen.interface = true;
    }
    if [": string;", ": number;", ": boolean;"].iter().any(|k| ends(k)) {
        seen.typed = true;
        // an interface's `width: number;` is no stylesheet's
        seen.rule_out(Told::Css);
    }
    if starts("object ") && ends("{") {
        give(Told::Scala, HINT);
        give(Told::Kotlin, HINT);
    }
}

/// Swift's `\(name)` in a string. A pattern's escaped bracket holds more than a name.
fn interpolates(line: &str) -> bool {
    line.split("\\(").skip(1).any(|after| {
        let name = after.len()
            - after
                .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                .len();
        name > 1 && after.starts_with(char::is_alphabetic) && after[name..].starts_with(')')
    })
}

/// A declaration without the words that may stand before it.
fn unmodified(mut line: &str) -> &str {
    const MODIFIERS: [&str; 9] = [
        "pub ",
        "export ",
        "public ",
        "private ",
        "internal ",
        "override ",
        "suspend ",
        "static ",
        "mutating ",
    ];
    while let Some(rest) = MODIFIERS.iter().find_map(|word| line.strip_prefix(word)) {
        line = rest;
    }
    line
}

/// A return type written straight after the parameters, as in `fn f() void {`: Rust writes an
/// arrow before one.
fn returns_bare(line: &str) -> bool {
    let head = line.strip_suffix('{').map(str::trim_end);
    head.and_then(|head| head.rsplit_once(") ")).is_some_and(|(_, rest)| {
        let kind = rest.trim();
        !kind.is_empty()
            && !kind.starts_with("->")
            && !kind.starts_with("where")
            && !line.contains("->")
    })
}

/// `Verb-Noun`, as PowerShell names its commands.
fn is_cmdlet(word: &str) -> bool {
    const VERBS: [&str; 20] = [
        "Get",
        "Set",
        "New",
        "Remove",
        "Write",
        "Invoke",
        "Import",
        "Export",
        "Start",
        "Stop",
        "Add",
        "Test",
        "Install",
        "Select",
        "Out",
        "Read",
        "Restart",
        "Copy",
        "Move",
        "ConvertTo",
    ];
    word.split_once('-').is_some_and(|(verb, noun)| {
        VERBS.contains(&verb)
            && noun.starts_with(|c: char| c.is_ascii_uppercase())
            && noun.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

/// A cmdlet and what follows it as arguments do, not as words.
fn starts_cmdlet(line: &str) -> bool {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let parameter =
        rest.strip_prefix('-').is_some_and(|name| name.starts_with(char::is_alphabetic));
    is_cmdlet(word) && (parameter || rest.starts_with(['$', '"', '\'', '|', '.']))
}

/// `… name = 3;`
fn is_numbered(line: &str) -> bool {
    line.strip_suffix(';')
        .and_then(|line| line.rsplit_once(" = "))
        .is_some_and(|(_, number)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

/// GraphQL's `name: Type!`.
fn is_required_field(line: &str) -> bool {
    line.split_once(": ").is_some_and(|(name, kind)| {
        !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && kind.ends_with('!')
            && kind.starts_with(|c: char| c.is_ascii_uppercase() || c == '[')
            && kind.chars().all(|c| c.is_ascii_alphanumeric() || "[]!".contains(c))
    })
}
