//! The text tools' scenes: parity/oracle/BenchText.cs. A step does one piece of work and
//! writes what came of it.

use std::sync::Arc;

use qxtui::core::markdown::paint;
use qxtui::core::theme::Theme;
use qxtui::render::text::{ellipsize, fit};
use qxtui::render::wrap::wrap;
use qxtui::render::{CellBuffer, Renderer};
use qxtui::text::diff::{MAX_COST, diff};
use qxtui::text::fuzzy;
use qxtui::text::markdown::parse;
use qxtui::text::syntax::{START, SyntaxLines, Token, for_name, tokenize};
use qxtui::{Color, Rect};

use super::{Build, Scene};
use crate::Rng;

type Step = Box<dyn FnMut(&mut Vec<u8>, i32)>;
type Make = fn() -> Box<dyn Scene>;

struct Work {
    out: Vec<u8>,
    step: Step,
}

impl Scene for Work {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        (self.step)(&mut self.out, frame);
        &self.out
    }
}

fn work(step: impl FnMut(&mut Vec<u8>, i32) + 'static) -> Box<dyn Scene> {
    Box::new(Work { out: Vec::with_capacity(1 << 20), step: Box::new(step) })
}

const TEXTS: [(&str, [&str; 10]); 4] = [
    (
        "ascii",
        ["the", "renderer", "writes", "only", "what", "changed", "since", "the", "last", "frame"],
    ),
    (
        "swedish",
        ["räksmörgås", "på", "en", "ö", "är", "något", "för", "sjuttiosju", "sköterskor", "och"],
    ),
    (
        "chinese",
        ["终端", "只写入", "改变了", "的单元格", "，", "然后", "移动光标", "。", "颜色", "保留"],
    ),
    ("emoji", ["👨‍👩‍👧", "family", "👩‍💻", "at", "work", "🏳️‍🌈", "flag", "👨‍🍳", "ok", "🧑‍🚀"]),
];

pub(super) fn scenes() -> Vec<(String, Build)> {
    let fixed: [(&str, Make); 13] = [
        ("fuzzy-paths", fuzzy_paths),
        ("fuzzy-swedish", fuzzy_swedish),
        ("diff-edits", || diffs(6)),
        ("diff-scattered", || diffs(200)),
        ("diff-different", rewritten),
        ("syntax-file-cs", || syntax_file("cs", &CS_LINES)),
        ("syntax-file-rust", || syntax_file("rust", &RUST_LINES)),
        ("syntax-file-markdown", || syntax_file("markdown", &MARKDOWN_LINES)),
        ("syntax-edit", || {
            syntax_edit(
                "    var total = count + 1; // TODO ",
                "    var total = count + 12; // TODO ",
            )
        }),
        ("syntax-comment", || syntax_edit("    var x = 1; /* open", "    var x = 1;")),
        ("syntax-near-misses", near_misses),
        ("markdown-layout", markdown_layout),
        ("markdown-scroll-200x60", markdown_scroll),
    ];
    let mut scenes: Vec<(String, Build)> =
        fixed.into_iter().map(|(name, make)| (name.to_owned(), Box::new(make) as Build)).collect();
    for (name, words) in TEXTS {
        let fits = name == "emoji";
        scenes.push((format!("wrap-{name}"), Box::new(move || wrapped(words, fits))));
        scenes.push((format!("ellipsize-{name}"), Box::new(move || ellipsized(words))));
    }
    scenes
}

fn put(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(text.as_bytes());
    out.push(b'\n');
}

fn made(count: usize, from: &[&str], most: i32, between: &str, seed: u64) -> Vec<String> {
    let mut rng = Rng::new(seed);
    (0..count)
        .map(|_| {
            let mut line = String::new();
            for _ in 0..1 + rng.below(most) {
                if !line.is_empty() {
                    line.push_str(between);
                }
                line.push_str(rng.pick(from));
            }
            line
        })
        .collect()
}

const PARTS: [&str; 13] = [
    "src", "render", "text", "cell", "buffer", "Markdown", "layout", "widgets", "main", "tests",
    "diff", "rs", "cs",
];

fn fuzzy_paths() -> Box<dyn Scene> {
    let paths = made(2000, &PARTS, 6, "/", 11);
    let queries = ["rend", "cellbuf", "MD", "xyzq", "tx", "srcmain"];
    let mut at = [0; 64];
    work(move |out, frame| {
        let query = queries[frame as usize % queries.len()];
        for path in &paths {
            let Some((score, n)) = fuzzy::score_into(path, query, &mut at) else { continue };
            put(out, score);
            for &i in &at[..n] {
                put(out, i as i32);
            }
        }
    })
}

fn fuzzy_swedish() -> Box<dyn Scene> {
    let names = made(2000, &TEXTS[1].1, 5, " ", 12);
    let queries = ["rsg", "öar", "sjutt sk", "xyzq", "på", "Å"];
    work(move |out, frame| {
        let query = queries[frame as usize % queries.len()];
        for name in &names {
            put(out, fuzzy::score(name, query).unwrap_or(-1));
        }
    })
}

fn diffs(edits: i32) -> Box<dyn Scene> {
    let mut rng = Rng::new(13);
    let old: Vec<i32> = (0..5000).map(|_| rng.below(3000)).collect();
    let versions: Vec<Vec<i32>> = (0..4)
        .map(|_| {
            let mut now = old.clone();
            for e in 0..edits {
                let at = 200 + rng.below(4000) as usize;
                match rng.below(3) {
                    0 => now[at] = 5000 + e,
                    1 => now.insert(at, 5000 + e),
                    _ => _ = now.remove(at),
                }
            }
            now
        })
        .collect();
    diffed(old, versions)
}

/// No line in common: as far as the search goes before giving up.
fn rewritten() -> Box<dyn Scene> {
    diffed((0..2000).collect(), vec![(10000..12000).collect()])
}

fn diffed(old: Vec<i32>, versions: Vec<Vec<i32>>) -> Box<dyn Scene> {
    work(move |out, frame| {
        for h in diff(&old, &versions[frame as usize % versions.len()], MAX_COST) {
            put(out, h.old_start as i32);
            put(out, h.old_count as i32);
            put(out, h.new_start as i32);
            put(out, h.new_count as i32);
        }
    })
}

const CS_LINES: [&str; 13] = [
    "namespace Demo;",
    "",
    "/// <summary>Counts the frames.</summary>",
    "public sealed class Counter<T> where T : struct",
    "{",
    "    private readonly Dictionary<string, List<T>> _seen = [];",
    "    public int Count { get; private set; }",
    "    var total = count + 0x1F + 2.5e-3; // TODO: see https://example.com/x",
    "    if (total is > 3 and < 10) return $\"{total,4:N2} of {Count}\";",
    "    /* a block",
    "       over lines */",
    "    foreach (var item in _seen.Values) Console.WriteLine(@\"C:\\path\" + 'x');",
    "}",
];

const RUST_LINES: [&str; 14] = [
    "use std::fmt;",
    "",
    "/// Counts the frames.",
    "#[derive(Clone, Debug)]",
    "pub struct Counter<'a> {",
    "    seen: HashMap<&'a str, Vec<u32>>,",
    "}",
    "impl<'a> Counter<'a> {",
    "    pub fn count(&self) -> usize { self.seen.len() } // TODO: cache",
    "    let total = 0x1F_u32 + 2.5e-3 as u32; println!(\"{total:>4} of {}\", self.count());",
    "    /* a block",
    "       over lines */",
    "    match x { Some(v) if v > 0 => r#\"raw \"text\"\"#, _ => b'x' }",
    "}",
];

const MARKDOWN_LINES: [&str; 13] = [
    "# A title",
    "",
    "Some *emphasis*, **strong**, `code` and a [link](https://example.com).",
    "- an item",
    "1. first",
    "> quoted ~~gone~~",
    "```rust",
    "fn main() { let x = 1; }",
    "```",
    "| a | b |",
    "|---|---|",
    "---",
    "Plain words that go on for a while without any mark in them at all.",
];

fn tokens(out: &mut Vec<u8>, line: &str, tokens: &[Token]) {
    // the C# counts UTF-16 units: the same as bytes, these lines being ASCII
    debug_assert!(line.is_ascii());
    for t in tokens {
        put(out, t.start as i32);
        put(out, t.len as i32);
        put(out, t.kind as i32);
    }
}

fn syntax_file(name: &str, from: &[&str]) -> Box<dyn Scene> {
    let doc = made(400, from, 1, "", 14);
    let language = for_name(name).expect("a language");
    work(move |out, _| {
        let mut lines = SyntaxLines::new(Some(Arc::clone(&language)), doc.len());
        lines.ensure(doc.len(), |i| doc[i].as_str());
        for (i, line) in doc.iter().enumerate() {
            tokens(out, line, lines.tokens(i, |i| doc[i].as_str()));
        }
    })
}

fn syntax_edit(one: &str, other: &str) -> Box<dyn Scene> {
    const AT: usize = 1000;
    let doc = made(3000, &CS_LINES, 1, "", 15);
    let both = [one.to_owned(), other.to_owned()];
    let mut lines = SyntaxLines::new(for_name("cs"), doc.len());
    lines.ensure(AT + 60, |i| doc[i].as_str());
    work(move |out, frame| {
        let typed = both[frame as usize % 2].as_str();
        let text = |i: usize| if i == AT { typed } else { doc[i].as_str() };
        lines.edit(AT, 0, 0);
        lines.ensure(AT + 60, text);
        for i in AT..AT + 60 {
            tokens(out, text(i), lines.tokens(i, text));
        }
    })
}

fn near_misses() -> Box<dyn Scene> {
    let lines = [
        ("markdown", "*a _b ~c [d](e <f http:/ h:// "),
        ("cs", "a/ b< TOD0 http:/ x. 1. 0x ' @ $ # "),
        ("shell", "$ a- b= << 'c' ${d} # "),
        ("xml", "< a= &amp b/ > <! - "),
        ("yaml", "a b c d e f g h "),
    ]
    .map(|(name, part)| (for_name(name).expect("a language"), part.repeat(1900 / part.len())));
    let mut found = Vec::with_capacity(4096);
    work(move |out, _| {
        for (language, line) in &lines {
            let mut block = START;
            tokenize(line, 0, language, &mut block, &mut found);
            tokens(out, line, &found);
            put(out, block);
        }
    })
}

fn markdown_text() -> String {
    let from = [
        "# A title",
        "## A smaller one",
        "",
        "Some *emphasis*, **strong**, `code` and a [link](https://example.com) in a paragraph",
        "that goes on over more lines than one, with räksmörgås and 终端 in it.",
        "- an item with **bold** words",
        "  - a nested one",
        "1. first",
        "> quoted ~~gone~~ words",
        "```rust",
        "fn main() { let x = 1; /* c */ }",
        "```",
        "| name | what it is |",
        "|:-----|----------:|",
        "| a | the first letter |",
        "---",
        "",
    ];
    made(200, &from, 1, "", 16).join("\n")
}

fn markdown_layout() -> Box<dyn Scene> {
    let text = markdown_text();
    work(move |out, frame| {
        let layout = parse(&text).layout(40 + frame % 50);
        for line in layout.lines() {
            put(out, line.width);
            for piece in &line.pieces {
                put_text(out, &piece.text);
            }
        }
    })
}

fn markdown_scroll() -> Box<dyn Scene> {
    let layout = parse(&markdown_text()).layout(200);
    let mut back = CellBuffer::new(200, 60);
    let mut renderer = Renderer::new(200, 60);
    work(move |out, frame| {
        back.clear();
        let first = frame as usize % (layout.lines().len() - 60);
        let clip = Rect::new(0, 0, 200, 60);
        paint(&layout, &mut back, clip, (0, 0), first..first + 60, &Theme::NIGHT, Color::DEFAULT);
        renderer.render(&mut back, out, false);
    })
}

fn wrapped(words: [&'static str; 10], fits: bool) -> Box<dyn Scene> {
    let paragraphs = made(50, &words, if fits { 12 } else { 60 }, " ", 17);
    work(move |out, frame| {
        // the C# counts each emoji of a joined one, so those paragraphs have room to spare
        let width = if fits { 200 } else { 20 } + frame % 60;
        for paragraph in &paragraphs {
            for line in wrap(paragraph, width) {
                put_text(out, line);
            }
        }
    })
}

fn ellipsized(words: [&'static str; 10]) -> Box<dyn Scene> {
    let texts = made(200, &words, 14, " ", 18);
    work(move |out, frame| {
        for (i, text) in texts.iter().enumerate() {
            let width = 4 + (frame + i as i32) % 60;
            put_text(out, &ellipsize(text, width));
            put_text(out, &fit(text, width, i % 2 == 0));
        }
    })
}
