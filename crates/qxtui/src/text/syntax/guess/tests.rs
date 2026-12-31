use super::*;

const CODE: &[(&str, &str)] = &[
    ("rust", "fn main() {\n    let mut total = 0;\n    println!(\"{total}\");\n}"),
    ("rust", "#[derive(Debug)]\npub struct Point {\n    x: i32,\n}"),
    ("rust", "impl Point {\n    pub fn len(&self) -> i32 { self.x }\n}"),
    ("python", "def greet(name):\n    print(f\"hello {name}\")\n\ngreet('you')"),
    (
        "python",
        "import os\nfrom pathlib import Path\n\nfor entry in os.listdir('.'):\n    print(entry)",
    ),
    ("python", "class Node:\n    def __init__(self, value):\n        self.value = value"),
    ("sh", "$ cargo build --release\n$ sudo cp target/release/app /usr/local/bin"),
    ("sh", "#!/usr/bin/env bash\nset -e\nfor f in *.txt; do\n  echo \"$f\"\ndone"),
    ("sh", "git clone https://example.org/thing.git\ncd thing/src\nmake"),
    ("sh", "npm install\nnpm run build"),
    ("c", "#include <stdio.h>\n\nint main(void) {\n    printf(\"hi\\n\");\n    return 0;\n}"),
    ("c", "template <typename T>\nT twice(T x) { return x + x; }"),
    (
        "cs",
        "using System;\n\nclass Program {\n    static void Main() => Console.WriteLine(\"hi\");\n}",
    ),
    ("cs", "public class Person\n{\n    public string Name { get; set; }\n}"),
    (
        "java",
        "public class Hello {\n    public static void main(String[] args) {\n        System.out.println(\"hi\");\n    }\n}",
    ),
    ("js", "const fs = require('fs');\nconsole.log(fs.readdirSync('.'));"),
    ("js", "function add(a, b) {\n  return a + b;\n}"),
    ("js", "import React from 'react';\nexport default () => <p>hi</p>;"),
    ("go", "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println(\"hi\")\n}"),
    ("go", "total := 0\nfor _, n := range numbers {\n\ttotal += n\n}"),
    ("go", "func add(a, b int) int {\n\treturn a + b\n}"),
    ("js", "if (a === b) {\n  const same = true;\n}"),
    ("sh", "sudo apt install ripgrep"),
    ("sql", "SELECT name FROM files WHERE size > 1"),
    ("ruby", "def greet(name)\n  puts \"hello #{name}\"\nend"),
    ("lua", "local count = 0\nfor i = 1, 10 do\n  count = count + i\nend"),
    ("sql", "SELECT name, size\nFROM files\nWHERE size > 100\nORDER BY size;"),
    ("sql", "insert into users (name) values ('a');"),
    ("css", ".card {\n  display: flex;\n  margin-top: 4px;\n  color: #333;\n}"),
    ("json", "{\n  \"name\": \"files\",\n  \"version\": 2,\n  \"tags\": [\"a\", \"b\"]\n}"),
    ("json", "[\n  { \"id\": 1 },\n  { \"id\": 2 }\n]"),
    ("toml", "[package]\nname = \"files\"\nversion = \"0.1.0\""),
    (
        "yaml",
        "jobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4",
    ),
    ("yaml", "services:\n  web:\n    image: nginx\n    ports:\n      - \"80:80\""),
    ("dockerfile", "FROM rust:1.80 AS build\nWORKDIR /src\nCOPY . .\nRUN cargo build --release"),
    ("html", "<!DOCTYPE html>\n<html>\n  <body><p>hi</p></body>\n</html>"),
    ("html", "<config>\n  <item name=\"a\"/>\n</config>"),
    ("diff", "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new"),
    ("php", "<?php\necho 'hi';"),
    (
        "zig",
        "pub fn parse(self: *Self) @This() {\n    const n = std.fmt.parseInt(u8, s, 10) catch |err| return err;\n}",
    ),
    ("zig", "pub fn add(a: i32, b: i32) i32 {\n    return a + b;\n}"),
    (
        "odin",
        "package main\n\nimport \"core:fmt\"\n\nmain :: proc() {\n\tx := 1\n\tfmt.println(x)\n}",
    ),
    ("odin", "Point :: struct {\n\tx, y: f32,\n}"),
    ("rust", "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}"),
    (
        "powershell",
        "$files = Get-ChildItem -Path $env:TEMP\nforeach ($f in $files) {\n    Write-Host $f.Name\n}",
    ),
    ("php", "public function name() {\n    return $this->name;\n}"),
    ("lua", "function M.setup(opts)\n  for k, v in pairs(opts) do\n    M[k] = v\n  end\nend"),
    ("c", "class Node {\npublic:\n    int value;\n    Node* next;\n};"),
    ("js", "interface User {\n  name: string;\n  id: number;\n}"),
    ("swift", "guard let url = URL(string: path) else { return }"),
    ("kotlin", "data class User(val name: String, val id: Int)"),
    ("scala", "def area(r: Double): Double =\n  3.14 * r * r"),
    ("haskell", "add :: Int -> Int -> Int\nadd a b = a + b"),
    ("elixir", "def greet(name) do\n  IO.puts(\"hi #{name}\")\nend"),
    ("dart", "import 'package:flutter/material.dart';\n\nvoid main() {\n  runApp(const App());\n}"),
    ("fsharp", "let square x = x * x\nprintfn \"%d\" (square 3)"),
    ("ocaml", "let () =\n  print_endline \"hi\""),
    (
        "nix",
        "{ pkgs ? import <nixpkgs> {} }:\npkgs.mkShell {\n  buildInputs = [ pkgs.ripgrep ];\n}",
    ),
    ("hcl", "resource \"aws_s3_bucket\" \"logs\" {\n  bucket = \"my-logs\"\n}"),
    ("proto", "syntax = \"proto3\";\n\nmessage User {\n  string name = 1;\n}"),
    ("proto", "message User {\n  string name = 1;\n  int32 id = 2;\n}"),
    ("graphql", "type User {\n  id: ID!\n  name: String!\n}"),
    ("r", "squares <- function(n) {\n  (1:n)^2\n}"),
    ("julia", "using LinearAlgebra\nx = norm(v)\nprintln(x)"),
    ("julia", "function area(r::Float64)\n    return pi * r^2\nend"),
    ("perl", "use strict;\nmy @names = (\"a\", \"b\");\nprint \"@names\\n\";"),
    ("nim", "proc greet(name: string) =\n  echo \"hi \", name"),
    (
        "kotlin",
        "package com.example.app\n\nimport android.os.Bundle\n\nclass Main : Activity() {\n    override fun onCreate(b: Bundle?) {\n        super.onCreate(b)\n    }\n}",
    ),
    ("scala", "package shapes\n\nobject Main extends App {\n  println(\"hi\")\n}"),
    ("swift", "func greet(name: String) {\n    print(\"hi \\(name)\")\n}"),
    ("powershell", "function Get-Thing {\n    param($Name)\n    Write-Host $Name\n}"),
    (
        "zig",
        "const std = @import(\"std\");\npub fn main() !void {\n    std.debug.print(\"hi\", .{});\n}",
    ),
    ("elixir", "defmodule A do\n  def add(a, b) do\n    a + b\n  end\nend"),
];

const PLAIN: &[&str] = &[
    "",
    "Hello, world!",
    "Roses are red,\nViolets are blue,\nSugar is sweet,\nAnd so are you.",
    "make sure that you save the file before you close it\nand check the result",
    "for example:\n  one thing\n  another thing",
    "Note: this is important.\nWarning: so is this one.",
    "Name: files\nSize: 4096\nOwner: someone\nMode: 0644",
    "Select the file from the menu.\nThen press delete.",
    "   Compiling files v0.1.0\n    Finished `dev` profile in 5.63s\n     Running `target/debug/files`",
    "error[E0599]: no method named `let_go`\n    --> src/usage/view.rs:1478:14\n     |\n1478 |     self.let_go(cx);",
    "Traceback (most recent call last):\n  File \"a.py\", line 3, in <module>\n    print(x)\nNameError: name 'x' is not defined",
    "test result: ok. 61 passed; 0 failed; 1 ignored",
    "[INFO] server started\n[INFO] listening on port 8080",
    "drwxr-xr-x  2 user user 4096 Jan  1 10:00 src\n-rw-r--r--  1 user user  120 Jan  1 10:00 a.rs",
    "+-------+------+\n| name  | size |\n+-------+------+",
    "  /\\_/\\\n ( o.o )\n  > ^ <",
    "src/\n  main.rs\n  lib.rs\nCargo.toml",
    "x = y + z",
    "<name> is replaced by the name you give",
    "{ the braces } group what belongs together",
    "1. first\n2. second\n3. third",
    "FROM: someone\nTO: someone else",
    "class of 1999:\n  everybody",
    // code quoted by what a compiler says
    "error: expected `;`\nfn main() {\n    let mut x = 1\n}",
    // shapes of one language that others write as well
    "CC := gcc\nCFLAGS := -O2 -Wall\n\nall: main.o\n\t$(CC) -o app main.o",
    "test: build\n\tcargo test\n\tgit status",
    "begin\n  total := 0;\n  for i := 1 to 10 do\n    total := total + i;\nend.",
    "expr := term | expr \"+\" term\nterm := factor | term \"*\" factor",
    "Input: a list A\nmax := A[0]\nfor each x in A\n  if x > max then max := x\nreturn max",
    "f := x -> x^2",
    "function backup() {\n  tar czf \"$1.tgz\" \"$1\"\n}",
    "function deploy {\n  rsync -a . host:\n}",
    "function add($a, $b) {\n    return $a === $b;\n}",
    "if ($user === null) {\n    echo 'none';\n}",
    "function max(a, b) {\n    return a > b ? a : b\n}",
    "if (x .gt. 0) then\n  y = 1\nend",
    "sudo is a program that runs others as root\nit asks for a password",
    "package insert\nkeep out of reach of children",
    "Ingredients:\n  - flour\n  - sugar\n  - two eggs",
    "SELECT the best apples,\nwash them well,\nand peel them",
    "Server:\n  Version: 24.0\n  Arch: amd64\nClient:\n  Version: 24.0",
    // prose that opens as code does
    "for example, in this case:\n  the file is kept\n  and the folder too",
    "for people in a hurry:\n  read the summary",
    "with this as the base:\n  everything else follows",
    "except on these days:\n  Monday\n  Tuesday",
    "from here you can import your own files\nand export them again",
    "package manager",
    "git add puts a change into the index\ngit commit records it",
    "sudo runs a command as another user",
    "if [name] is left out the current folder is used",
    "select one of the following;",
    "Update the settings to set the colour;",
    "create a table of contents;",
    // close to a language and none
    "Build: Success!",
    "Status: Ready!",
    "Read-Only",
    "Write-Protected - do not remove",
    "using Windows",
    "open System Settings and choose a theme",
    "using System Settings, pick a theme",
    "member of the board.",
    "import javascript files as they are",
    "module of the year where it counts",
    "import Foundation grants into the ledger",
    "Options:\n  verbose: say more\n  quiet: say nothing",
    "    >>> plt.plot(x1, y)\n    [<matplotlib.lines.Line2D object at 0x0>]",
    "function twice(x)\n    return x * 2\nend",
    "New-York is a big city",
    "Get-Rich quickly, they said",
    "object oriented design {",
    "total <- 0\nfor each x\n  total <- total + x",
    "query: what is the time\nanswer: noon",
    // weak signs only, however many: several languages write them
    "var a = 1;\nvar b = 2;\nvar c = 3;\nvar d = 4;",
    "echo one\necho two\necho three",
];

#[test]
fn each_language_is_told_from_a_snippet_of_it() {
    for &(name, code) in CODE {
        assert_eq!(name_of(code), Some(name), "{code}");
        assert!(guess(code).is_some(), "{name} is not a language");
    }
}

#[test]
fn prose_and_what_programs_print_stay_plain() {
    for &text in PLAIN {
        assert_eq!(name_of(text), None, "{text}");
    }
}

#[test]
fn names_written_another_way_are_known() {
    for (written, name) in [
        ("shell-session", "sh"),
        ("rust,no_run", "rust"),
        ("text/x-python", "python"),
        ("application/json", "json"),
        ("language-PostgreSQL", "sql"),
        ("source.shell-script", "sh"),
        ("Objective-C", "c"),
        ("jsonc", "jsonc"),
        ("docker", "dockerfile"),
        ("zig", "zig"),
        ("odin", "odin"),
        ("ps1", "powershell"),
        ("pwsh", "powershell"),
    ] {
        let found = for_written(written).expect(written);
        assert!(Arc::ptr_eq(&found, &for_name(name).unwrap()), "{written}");
    }
    for plain in ["text/plain", "output", "nonsense", ""] {
        assert!(for_written(plain).is_none(), "{plain}");
    }
}

#[test]
fn only_the_start_of_a_long_block_is_read() {
    let long = format!("{}fn main() {{}}\n", "words\n".repeat(LINES));
    assert_eq!(name_of(&long), None);
    let wide = format!("{}fn main() {{}}", "é".repeat(WIDTH));
    assert_eq!(name_of(&wide), None);
}
