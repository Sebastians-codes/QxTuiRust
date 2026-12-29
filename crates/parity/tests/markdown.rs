//! Markdown: what a text is read as, how it is laid out at a width and what painting it
//! leaves in a buffer.

use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, agreeing, dump};
use qxtui::core::markdown::paint;
use qxtui::core::theme::file::built_in;
use qxtui::render::CellBuffer;
use qxtui::text::markdown::{Layout, parse};
use qxtui::{Color, Rect};

const THEMES: [&str; 3] = ["night", "nightRgb", "mono"];

/// What a line may start with.
const STARTS: &[&str] = &[
    "",
    "",
    "",
    "",
    "",
    "# ",
    "## ",
    "###### ",
    "####### ",
    "#",
    "- ",
    "* ",
    "+ ",
    "• ",
    "1. ",
    "12) ",
    "1234567890. ",
    "٣. ",
    "  - ",
    "    - ",
    "              - ",
    "- [ ] ",
    "- [x] ",
    "- [X] ",
    "> ",
    ">",
    "   > ",
    "    ",
    "  ",
    "   ",
    "\t",
    "|",
];

/// Whole lines that are something.
const LINES: &[&str] = &[
    "",
    "",
    "",
    "===",
    "---",
    "- - -",
    "***",
    "___",
    "  =  ",
    "```",
    "```rust",
    "```cs",
    "``` {.py}",
    "~~~",
    "````",
    "   ```js",
    "|---|---|",
    "| :-- | :-: | --: |",
    "--|--",
    "|:-|",
    "||",
    "-",
    "=",
    "# ",
    "- ",
];

const WORDS: &[&str] = &[
    "a",
    "the",
    "word",
    "longerwordthatgoeson",
    " ",
    " ",
    " ",
    " ",
    "  ",
    "*",
    "**",
    "***",
    "_",
    "__",
    "~~",
    "~",
    "`",
    "``",
    "[",
    "]",
    "(",
    ")",
    "](",
    "](u \"t\")",
    "<",
    ">",
    "!",
    "!\u{5b}",
    "\\",
    "\\*",
    "|",
    "\\|",
    "&amp;",
    "&lt;",
    "&gt;",
    "&quot;",
    "&apos;",
    "&nbsp;",
    "&mdash;",
    "&ndash;",
    "&hellip;",
    "&copy;",
    "&reg;",
    "&trade;",
    "&larr;",
    "&rarr;",
    "&uarr;",
    "&darr;",
    "&times;",
    "&middot;",
    "&bull;",
    "&laquo;",
    "&raquo;",
    "&deg;",
    "&plusmn;",
    "&ne;",
    "&le;",
    "&ge;",
    "&#65;",
    "&#x1F600;",
    "&#0;",
    "&#xD800;",
    "&#1114112;",
    "&nope;",
    "&#X41;",
    "&#٣;",
    "&",
    ";",
    "<br>",
    "<BR />",
    "<br\t/>",
    "<b>",
    "</b>",
    "<span a=\"1\">",
    "<pre>",
    "<bx>",
    "<a\u{200c}>",
    "<details",
    "http://",
    "https://x.y/z",
    "ftp://a.",
    "<https://q>",
    "<mailto:a@b>",
    ".",
    ",",
    "?",
    "'",
    "\"",
    "é",
    "Ω",
    "漢字",
    "漢",
    "😀",
    "e\u{301}",
    "👨\u{200d}👩\u{200d}👧",
    "🇩🇪",
    "\u{a0}",
    "\u{3000}",
    "\u{2028}",
    "٣",
    "int x = 1;",
    "// note",
    "\"s\"",
];

fn line(rng: &mut Rng) -> String {
    if rng.one_in(5) {
        return (*rng.pick(LINES)).to_owned();
    }
    let mut line = (*rng.pick(STARTS)).to_owned();
    for _ in 0..*rng.pick(&[1, 2, 4, 7, 12]) {
        line.push_str(rng.pick(WORDS));
    }
    if rng.one_in(6) {
        line.push_str(rng.pick(&["  ", "\\", " |", " #", " ##", "\r"]));
    }
    // closing hashes stuck to a word are read differently on purpose
    while is_heading_glued(&line) {
        line.push_str(" x");
    }
    line
}

/// A heading ending in hashes that no space parts from the title: the C# drops them, which
/// takes the `#` off `C#`.
fn is_heading_glued(line: &str) -> bool {
    let line = line.trim_end();
    let rest = line.trim_start_matches(' ');
    if !rest.starts_with('#') {
        return false;
    }
    let bare = line.trim_end_matches('#');
    bare.len() < line.len() && !bare.is_empty() && !bare.ends_with(char::is_whitespace)
}

/// A table as one is written, which lines drawn one by one hardly ever make.
fn table(rng: &mut Rng) -> Vec<String> {
    let columns = rng.range(1, 5);
    let row = |rng: &mut Rng, cell: &dyn Fn(&mut Rng) -> String| {
        let cells: Vec<String> = (0..columns).map(|_| cell(rng)).collect();
        format!("| {} |", cells.join(" | "))
    };
    let words = |rng: &mut Rng| (0..rng.below(4)).map(|_| *rng.pick(WORDS)).collect::<String>();
    let mut lines = vec![row(rng, &words)];
    lines.push(row(rng, &|rng| (*rng.pick(&["---", ":--", ":-:", "--:"])).to_owned()));
    for _ in 0..rng.below(4) {
        lines.push(row(rng, &words));
    }
    lines
}

fn document(rng: &mut Rng) -> String {
    let mut lines: Vec<String> = (0..rng.range(1, 12)).map(|_| line(rng)).collect();
    if rng.one_in(4) {
        let at = rng.below(lines.len() as i32 + 1) as usize;
        lines.splice(at..at, table(rng));
    }
    apart(&lines.join(if rng.one_in(8) { "\r\n" } else { "\n" }))
}

/// Parts an emoji from a backslash or a quote before it: in a code block the C# highlighter
/// cuts such a one in half (parity/DIVERGENCES.md, under Highlighting).
fn apart(text: &str) -> String {
    let mut parted = String::new();
    for c in text.chars() {
        if u32::from(c) > 0xFFFF && parted.ends_with(['\\', '\'']) {
            parted.push('x');
        }
        parted.push(c);
    }
    parted
}

/// A flag is one cluster four columns wide: a code block with less room never ends in the C#.
fn fitting(text: String, width: i32) -> String {
    if width < 8 { text.replace("🇩🇪", "x") } else { text }
}

struct Paint {
    theme: &'static str,
    code: i32,
    code_bg: i32,
    bg: i32,
    size: (i32, i32),
    at: (i32, i32),
    clip: Rect,
    first: i32,
    rows: i32,
}

fn read_paint(l: &mut Line) -> Paint {
    let name = l.text().to_owned();
    let theme = THEMES.into_iter().find(|t| *t == name).expect("a theme");
    Paint {
        theme,
        code: l.int(),
        code_bg: l.int(),
        bg: l.int(),
        size: (l.int(), l.int()),
        at: (l.int(), l.int()),
        clip: Rect::new(l.int(), l.int(), l.int(), l.int()),
        first: l.int(),
        rows: l.int(),
    }
}

fn painted(layout: &Layout, p: &Paint) -> CellBuffer {
    let mut theme = built_in(p.theme).expect("a theme");
    if p.code >= 0 {
        theme = theme.with("markdown.code", Color::from_raw(p.code));
    }
    if p.code_bg >= 0 {
        theme = theme.with("markdown.codeBlock", Color::from_raw(p.code_bg));
    }
    let mut buffer = CellBuffer::new(p.size.0, p.size.1);
    buffer.clear_dirty();
    paint(
        layout,
        &mut buffer,
        p.clip,
        p.at,
        p.first as usize..(p.first + p.rows) as usize,
        &theme,
        Color::from_raw(p.bg),
    );
    buffer
}

/// A paint's arguments, the layout's width and which of its lines are code blocks'.
type Painting = (Paint, i32, Vec<bool>);

/// What the port answers, and what each paint was of.
fn port(script: &Script) -> (Reply, Vec<Option<Painting>>) {
    let mut layout: Option<Layout> = None;
    let (mut reply, mut paints) = (Reply::new(), Vec::new());
    for l in script.lines() {
        let mut l = Line::new(l);
        let mut out = String::new();
        let mut painting = None;
        match l.verb() {
            "md" => {
                let width = l.int();
                let document = parse(l.text());
                let laid = document.layout(width);
                _ = writeln!(
                    out,
                    "{} {} {}",
                    document.natural_width(),
                    u8::from(document.is_empty()),
                    laid.width()
                );
                for line in laid.lines() {
                    _ = write!(out, "{},{}:", line.width, u8::from(line.code_block));
                    for p in &line.pieces {
                        _ = write!(
                            out,
                            "<{}|{}|{}|{}|{}>",
                            p.text,
                            p.attr.bits(),
                            p.token as i32,
                            p.url.as_deref().unwrap_or("-"),
                            p.level
                        );
                    }
                    out.push('\n');
                }
                layout = Some(laid);
            }
            "link" => {
                let (line, column) = (l.int() as usize, l.int());
                let layout = layout.as_ref().expect("md comes first");
                out.push_str(layout.link_at(line, column).unwrap_or("-"));
            }
            "paint" => {
                let p = read_paint(&mut l);
                let layout = layout.as_ref().expect("md comes first");
                out = dump(&painted(layout, &p));
                let code = layout.lines().iter().map(|line| line.code_block).collect();
                painting = Some((p, layout.width(), code));
            }
            verb => panic!("no such verb: {verb}"),
        }
        reply.push(out.into_bytes());
        paints.push(painting);
    }
    (reply, paints)
}

/// The C# paints a code block's background past the layout's width, and it and the styles of
/// pieces outside the clip: those cells are not compared, and the port must have left
/// them alone. Returns whether the rest agrees.
fn same_but_for_overpainting(want: &str, got: &str, (p, width, code): &Painting) -> bool {
    let cells = |dump: &str| -> Vec<Vec<String>> {
        dump.lines()
            .skip(1)
            .map(|row| row.split_inclusive(']').map(str::to_owned).collect())
            .collect()
    };
    let untouched = cells(&dump(&CellBuffer::new(p.size.0, p.size.1)));
    let (want, got) = (cells(want), cells(got));
    let inside_clip = |x: i32, y: i32| {
        (p.clip.x..p.clip.right()).contains(&x) && (p.clip.y..p.clip.bottom()).contains(&y)
    };
    let mut same = want.len() == got.len();
    for (y, (w, g)) in want.iter().zip(&got).enumerate() {
        for (x, (w, g)) in w.iter().zip(g).enumerate() {
            let (cx, cy) = (x as i32, y as i32);
            if w == g {
                continue;
            }
            let line = usize::try_from(cy - p.at.1).ok().filter(|&row| row < p.rows as usize);
            let code_row = line.and_then(|row| code.get(p.first as usize + row)) == Some(&true);
            let outside = !inside_clip(cx, cy) || code_row && cx >= p.at.0 + width;
            same &= outside && *g == untouched[y][x];
        }
    }
    same
}

#[track_caller]
fn compare(script: &Script) -> usize {
    let want = Oracle::start().ask(script);
    let (got, paints) = port(script);
    let mut passed = 0;
    for (i, (w, g)) in want.iter().zip(&got).enumerate() {
        if w == g {
            continue;
        }
        let (w, g) = (String::from_utf8_lossy(w), String::from_utf8_lossy(g));
        if let Some(painting) = &paints[i]
            && same_but_for_overpainting(&w, &g, painting)
        {
            passed += 1;
            continue;
        }
        let from = script.lines()[..=i].iter().rposition(|l| l.starts_with("md "));
        panic!(
            "part {i} differs\n  C#:   {w}\n  Rust: {g}\nscript:\n{}",
            script.lines()[from.unwrap_or(0)..=i].join("\n")
        );
    }
    assert_eq!(want.len(), got.len(), "one side answered more parts");
    passed
}

#[test]
fn texts_are_laid_out_as_in_csharp() {
    let mut rng = Rng::new(41);
    let mut script = Script::new("markdown");
    for _ in 0..5_000 {
        let width = *rng.pick(&[0, 4, 5, 8, 12, 20, 33, 80]);
        let text = fitting(agreeing(&document(&mut rng)), width);
        script.push(format!("md {width} {}", Script::quote(&text)));
        for _ in 0..3 {
            script.push(format!("link {} {}", rng.below(8), rng.below(20)));
        }
    }
    compare(&script);
}

#[test]
fn layouts_are_painted_as_in_csharp() {
    let mut rng = Rng::new(42);
    let mut script = Script::new("markdown");
    for _ in 0..1_500 {
        let width = rng.range(4, 24);
        let text = fitting(agreeing(&document(&mut rng)), width);
        script.push(format!("md {width} {}", Script::quote(&text)));
        for _ in 0..2 {
            let (w, h) = (rng.range(1, 30), rng.range(1, 10));
            let whole = rng.one_in(2);
            let clip = if whole {
                Rect::new(0, 0, w, h)
            } else {
                Rect::new(rng.range(0, w), rng.range(0, h), rng.range(0, w), rng.range(0, h))
            };
            script.push(format!(
                "paint {} {} {} {} {w} {h} {} {} {} {} {} {} {} {}",
                rng.pick(&THEMES),
                rng.pick(&[-1, -1, 7]),
                rng.pick(&[-1, -1, 4]),
                rng.pick(&[-1, -1, 4, 236]),
                rng.pick(&[0, 0, 2, -3]),
                rng.pick(&[0, 0, 1, -2]),
                clip.x,
                clip.y,
                clip.w,
                clip.h,
                rng.pick(&[0, 0, 1, 3]),
                rng.pick(&[0, 1, 5, 30]),
            ));
        }
    }
    let passed = compare(&script);
    assert!(passed < script.lines().len() / 4, "{passed} paints passed over in part");
}
