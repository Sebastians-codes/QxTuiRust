use std::fmt::Write;

use parity::{Line, Oracle, Reply, Rng, Script, agreeing, assert_same};
use qxtui::render::{CellBuffer, TextStyle, grapheme, text, width, wrap};

/// The clusters of `text`, as their lengths in code points.
fn elements(mut text: &str, out: &mut String) {
    while !text.is_empty() {
        let (first, rest) = text.split_at(grapheme::first(text));
        _ = write!(out, "{} ", first.chars().count());
        text = rest;
    }
}

fn wrapped(lines: &[&str]) -> String {
    format!("{}\n{}", lines.len(), lines.join("\n"))
}

/// Whether only one character of `line` takes any column.
fn lone(line: &str) -> bool {
    let (mut at, mut shown) = (0, 0);
    while at < line.len() {
        let next = at + grapheme::first(&line[at..]);
        // measured from the start: a joiner takes the next character's columns
        shown += i32::from(width::of_text(&line[..next]) > width::of_text(&line[..at]));
        at = next;
    }
    shown <= 1
}

/// Whether the C#'s answer is one the port should give too (parity/DIVERGENCES.md): both count
/// every line's columns alike, and the C# broke only between clusters.
fn comparable(text: &str, max_width: i32, reply: &str) -> bool {
    let alike = text.split('\n').all(|line| {
        let each: i32 = line.chars().map(width::of).sum();
        each == width::of_text(line)
            && !line.contains('\u{3000}')
            && !line.trim_end().contains('\t')
    });
    let mut boundaries = vec![0];
    let mut at = 0;
    while at < text.len() {
        // a newline ends a line whatever stands before it
        let line_end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        at = if at == line_end { at + 1 } else { at + grapheme::first(&text[at..line_end]) };
        boundaries.push(at);
    }
    let mut from = 0;
    alike
        && reply.split('\n').skip(1).filter(|line| !line.is_empty()).all(|line| {
            let Some(found) = text[from..].find(line) else { return false };
            if width::of_text(line) > max_width && !lone(line) {
                return false;
            }
            let (start, end) = (from + found, from + found + line.len());
            from = end;
            boundaries.binary_search(&start).is_ok() && boundaries.binary_search(&end).is_ok()
        })
}

const CONTEXTS: [(&str, &str); 10] = [
    ("a", "a"),
    ("", "\u{301}"),
    ("\u{2764}", "\u{200D}\u{2764}"),
    ("\u{2764}\u{200D}", ""),
    ("\u{1F1E6}", "\u{1F1E6}"),
    ("\u{1100}", "\u{1100}"),
    ("\u{1161}", "\u{1161}"),
    ("\u{11A8}", "\u{11A8}"),
    ("\u{AC00}", "\u{AC01}"),
    ("\u{915}\u{94D}", "\u{94D}\u{915}"),
];

fn port(script: &Script) -> Reply {
    script
        .lines()
        .iter()
        .map(|l| {
            let mut l = Line::new(l);
            let mut out = String::new();
            match l.verb() {
                "ellipsize" => {
                    let text = l.text().to_owned();
                    out = text::ellipsize(&text, l.int()).into_owned();
                }
                "fit" => {
                    let text = l.text().to_owned();
                    out = text::fit(&text, l.int(), l.bool());
                }
                "wrap" => {
                    let text = l.text().to_owned();
                    out = wrapped(&wrap::wrap(&text, l.int()));
                }
                "elements" => elements(l.text(), &mut out),
                "probe" => {
                    let (first, last) = (l.int() as u32, l.int() as u32);
                    for c in (first..=last).filter_map(char::from_u32) {
                        for (before, after) in CONTEXTS {
                            elements(&format!("{before}{c}{after}"), &mut out);
                            out.push(';');
                        }
                    }
                }
                verb => panic!("no verb {verb}"),
            }
            out.into_bytes()
        })
        .collect()
}

// every class of the grapheme rules, and what wraps: blanks, wide characters, marks
const CHARS: &[char] = &[
    'a',
    'b',
    'c',
    ' ',
    ' ',
    ' ',
    '-',
    '.',
    '\t',
    '\n',
    '\r',
    '\u{1}',
    '\u{85}',
    '\u{2028}',
    '\u{2003}',
    '\u{A0}',
    '\u{200B}',
    '\u{200C}',
    '\u{200D}',
    '\u{301}',
    '\u{FE0F}',
    '\u{1F3FD}',
    '\u{903}',
    '\u{915}',
    '\u{94D}',
    '\u{600}',
    '\u{E33}',
    '\u{1100}',
    '\u{1161}',
    '\u{11A8}',
    '\u{AC00}',
    '\u{AC01}',
    '\u{1F1E6}',
    '\u{1F1F8}',
    '\u{2764}',
    '\u{A9}',
    '\u{1F468}',
    '\u{1F469}',
    '\u{1F600}',
    '你',
    '好',
    'ア',
    '…',
    '𝓣',
];

fn sample(rng: &mut Rng) -> String {
    let long = if rng.one_in(10) { 60 } else { 14 };
    let text: String = (0..rng.below(long)).map(|_| *rng.pick(CHARS)).collect();
    agreeing(&text)
}

#[test]
fn text_is_cut_fitted_and_wrapped_as_the_csharp_does() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(1);
    for _ in 0..600 {
        let mut script = Script::new("text");
        for _ in 0..20 {
            let sample = sample(&mut rng);
            let text = Script::quote(&sample);
            let width = match rng.below(12) {
                0 => 0,
                1 => -rng.range(1, 4),
                2 => i32::MAX,
                3 => 1,
                _ => rng.range(2, 20),
            };
            script.push(match rng.below(3) {
                0 => format!("ellipsize {text} {width}"),
                1 if width < 100 => format!("fit {text} {width} {}", rng.below(2)),
                _ => format!("elements {text}"),
            });
        }
        assert_same(&mut oracle, &script, port);
    }
}

/// Text as it mostly is, for the wrap's way through plain ASCII.
fn plain(rng: &mut Rng) -> String {
    (0..rng.below(40)).map(|_| *rng.pick(&['a', 'b', '-', '.', ' ', ' ', ' ', '\n'])).collect()
}

#[test]
fn text_wraps_as_the_csharp_does_where_it_splits_nothing() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(2);
    let (mut compared, mut all) = (0, 0);
    for _ in 0..600 {
        let mut script = Script::new("text");
        let asked: Vec<(String, i32)> = (0..20)
            .map(|_| {
                let text = if rng.one_in(3) { plain(&mut rng) } else { sample(&mut rng) };
                let width = if rng.one_in(10) { rng.range(-1, 2) } else { rng.range(2, 20) };
                script.push(format!("wrap {} {width}", Script::quote(&text)));
                (text, width)
            })
            .collect();
        for (want, (text, width)) in oracle.ask(&script).iter().zip(&asked) {
            let want = String::from_utf8_lossy(want);
            let got = wrap::wrap(text, *width);
            all += 1;
            if comparable(text, *width, &want) {
                compared += 1;
                assert_eq!(wrapped(&got), want, "{text:?} at {width}");
            }
            // whatever the C# did: no line is painted wider than asked, unless it is one
            // character
            for line in got {
                let mut buf = CellBuffer::new(200, 1);
                let painted = buf.write_text(0, 0, line, TextStyle::default());
                assert!(
                    painted <= *width || lone(line),
                    "{line:?} of {text:?} at {width}: {painted}"
                );
            }
        }
    }
    assert!(compared * 2 > all, "{compared} of {all} compared");
}

#[test]
fn every_character_breaks_as_the_csharp_has_it() {
    let mut oracle = Oracle::start();
    // the first planes and the tag and selector block: the rest has nothing assigned
    for (first, last) in [(0, 0x3FFFF), (0xE0000, 0xE0FFF), (0x10FFF0, 0x10FFFF)] {
        for from in (first..=last).step_by(0x4000) {
            let mut script = Script::new("text");
            script.push(format!("probe {from} {}", last.min(from + 0x3FFF)));
            assert_same(&mut oracle, &script, port);
        }
    }
}
