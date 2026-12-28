//! Themes and theme files: built role by role or read from JSON, then asked everything.

use std::fmt::Write as _;

use parity::{Line, Oracle, Reply, Rng, Script, assert_same};
use qxtui::Color;
use qxtui::core::theme::file::{self, built_in};
use qxtui::core::theme::{
    ControlGlyphs, RowMark, ScrollbarStyle, ShadowStyle, Theme, ThemeRole, WidgetState,
};
use qxtui::render::Style;
use qxtui::text::syntax::{SyntaxColors, TokenKind};

const ROLES: [ThemeRole; 11] = [
    ThemeRole::Border,
    ThemeRole::Title,
    ThemeRole::Text,
    ThemeRole::Dim,
    ThemeRole::Faint,
    ThemeRole::Accent,
    ThemeRole::Success,
    ThemeRole::Warning,
    ThemeRole::Danger,
    ThemeRole::PanelBg,
    ThemeRole::Field,
];

fn set_role(t: &mut Theme, role: i32, c: Color) {
    match role {
        0 => t.border = c,
        1 => t.title = c,
        2 => t.text = c,
        3 => t.dim = c,
        4 => t.faint = c,
        5 => t.accent = c,
        6 => t.success = c,
        7 => t.warning = c,
        8 => t.danger = c,
        9 => t.panel_bg = c,
        10 => t.field = Some(c),
        _ => t.shadow = Some(c),
    }
}

fn set_syntax(s: &mut SyntaxColors, which: i32, word: &str) {
    let v = (word != "-").then(|| Color::from_raw(word.parse().expect("a colour")));
    let plain = v.unwrap_or_default();
    let slot = match which {
        0 => return s.keyword = plain,
        1 => return s.function = plain,
        2 => return s.string = plain,
        3 => return s.number = plain,
        4 => return s.comment = plain,
        5 => return s.type_name = plain,
        6 => return s.property = plain,
        7 => return s.variable = plain,
        8 => &mut s.constant,
        9 => &mut s.directive,
        10 => &mut s.escape,
        11 => &mut s.tag,
        12 => &mut s.attribute,
        13 => &mut s.heading,
        14 => &mut s.operator,
        15 => &mut s.punctuation,
        16 => &mut s.doc_comment,
        17 => &mut s.marker,
        18 => &mut s.link,
        19 => &mut s.inserted,
        20 => &mut s.deleted,
        21 => &mut s.control,
        22 => &mut s.jump,
        23 => {
            let three = |b: Color| (0..3).map(|i| Color::from_raw(b.raw() + i)).collect();
            return s.brackets = v.map_or_else(Vec::new, three).into();
        }
        _ => return s.italic_comments = v.is_some_and(|c| c.raw() > 0),
    };
    *slot = v;
}

fn dump(t: &Theme) -> String {
    let mut b = String::new();
    for role in ROLES {
        _ = write!(b, "{} ", t.get(role).raw());
    }
    let or = |c: Option<Color>| c.map_or("-".to_owned(), |c| c.raw().to_string());
    let g = &t.glyphs;
    _ = write!(
        b,
        "| {} {} {} {} {} {} {} {} {} {} |",
        or(t.field),
        or(t.shadow),
        t.current_row as i32,
        t.scrollbar as i32,
        t.shadow_style as i32,
        t.key_hints as i32,
        g.check_on,
        g.check_off,
        g.radio_on,
        g.radio_off,
    );
    let mut custom: Vec<_> = t.custom.iter().collect();
    custom.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    for (k, v) in custom {
        _ = write!(b, " {k}={}", v.raw());
    }
    b.push_str(" |");
    for kind in TokenKind::ALL {
        _ = write!(b, " {}", t.syntax_color(kind).raw());
        if let Some(s) = &t.syntax {
            // the numbers of the C# CellStyle
            let style = s.style(kind);
            let numbered = [(Style::ITALIC, 1), (Style::UNDERLINE, 2)];
            let sum: i32 = numbered.iter().filter(|(one, _)| style == *one).map(|(_, n)| n).sum();
            _ = write!(b, "/{sum}");
        }
        if kind.bold() {
            b.push('b');
        }
    }
    if let Some(s) = &t.syntax {
        for depth in [i32::MIN, -5, -1, 0, 1, 2, 3, 4, 7, i32::MAX] {
            _ = write!(b, " d{}", s.bracket(depth).raw());
        }
    }
    b.push_str(" |");
    for state in 0..16_u8 {
        let accent = ROLES[usize::from(state % 11)];
        let surface = ROLES[usize::from((state * 7 + 3) % 11)];
        let c = t.control(WidgetState::from_bits(state), accent, surface);
        _ = write!(b, " {},{},{}", c.fg.raw(), c.bg.raw(), c.border.raw());
    }
    for current in [false, true] {
        let c = t.row_colors(current, Color::palette(99));
        _ = write!(b, " {},{},{}", c.fg.raw(), c.bg.raw(), i32::from(c.bar));
    }
    _ = write!(b, " {}", t.named("git.add", ThemeRole::Title).raw());
    b
}

fn port(script: &Script) -> Reply {
    let mut theme = Theme::NIGHT;
    let mut reply = Reply::new();
    for line in script.lines() {
        let mut l = Line::new(line);
        let verb = l.verb().to_owned();
        let answer = match verb.as_str() {
            "base" => {
                theme = built_in(l.text()).expect("a theme");
                continue;
            }
            "role" => {
                let role = l.int();
                set_role(&mut theme, role, Color::from_raw(l.int()));
                continue;
            }
            "syntax" => {
                let start = || {
                    let c = |i| Color::palette(i);
                    SyntaxColors::new([c(1), c(2), c(3), c(4), c(5), c(6), c(7), c(8)], &[])
                };
                let which = l.int();
                set_syntax(theme.syntax.get_or_insert_with(start), which, l.text());
                continue;
            }
            "plain" => {
                theme.syntax = None;
                continue;
            }
            "custom" => {
                let name = l.text().to_owned();
                theme = theme.with(&name, Color::from_raw(l.int()));
                continue;
            }
            "look" => {
                theme.current_row = [RowMark::Fill, RowMark::Bar][l.int() as usize];
                theme.scrollbar =
                    [ScrollbarStyle::Braille, ScrollbarStyle::Solid][l.int() as usize];
                theme.shadow_style = [ShadowStyle::Block, ShadowStyle::Soft][l.int() as usize];
                theme.glyphs = match l.int() {
                    0 => ControlGlyphs::CLASSIC,
                    1 => ControlGlyphs::SHAPES,
                    _ => {
                        let mut next = || l.text().to_owned().into();
                        ControlGlyphs {
                            check_on: next(),
                            check_off: next(),
                            radio_on: next(),
                            radio_off: next(),
                        }
                    }
                };
                continue;
            }
            "dump" => dump(&theme),
            "write" => {
                let name = l.more().then(|| l.text().to_owned());
                file::write(&theme, name.as_deref())
            }
            "parse" => {
                let json = l.text().to_owned();
                let fallback = l.text();
                let fallback = (fallback != "-").then(|| built_in(fallback)).flatten();
                let resolve = |name: &str| match name {
                    "mine" => Some(Theme { accent: Color::rgb(1, 2, 3), ..Theme::NIGHT_RGB }),
                    // no code colours, and a role left to the terminal
                    "bare" => Some(Theme { syntax: None, dim: Color::DEFAULT, ..Theme::NIGHT }),
                    _ => None,
                };
                // the script's files start where the original's do
                let fallback = fallback.or(Some(Theme::NIGHT_RGB));
                let r = file::parse(&json, resolve, fallback);
                let problems: Vec<&str> = r
                    .problems
                    .iter()
                    .map(|p| if p.starts_with("not JSON: ") { "not JSON" } else { p })
                    .collect();
                reply.push(problems.join("\n").into_bytes());
                let or =
                    |s: &Option<String>| s.as_ref().map_or("-".to_owned(), |s| format!("[{s}]"));
                let got = if r.theme.is_some() { "theme" } else { "none" };
                let head = format!("{}|{}|{got}", or(&r.name), or(&r.base));
                if let Some(t) = r.theme {
                    theme = t;
                }
                head
            }
            "color" => file::parse_color(l.text()).map_or("no".to_owned(), |c| c.raw().to_string()),
            "format" => file::format(Color::from_raw(l.int())),
            verb => panic!("no verb {verb}"),
        };
        reply.push(answer.into_bytes());
    }
    reply
}

fn color(rng: &mut Rng) -> i32 {
    match rng.below(8) {
        0 => -1,
        1 | 2 => rng.below(256),
        3 => Color::rgb(0, rng.below(256) as u8, 15).raw(),
        _ => Color::rgb(rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8).raw(),
    }
}

/// Names of roles, right, nearly right and made up.
fn role_name(rng: &mut Rng) -> String {
    const NAMES: [&str; 34] = [
        "border",
        "title",
        "text",
        "dim",
        "faint",
        "accent",
        "success",
        "warning",
        "danger",
        "panel",
        "panelBg",
        "field",
        "shadow",
        "git.add",
        "Git.Add",
        "a.b",
        "syntax.brackets",
        "syntax.text",
        "syntax.bogus",
        "acent",
        "boder",
        "tex",
        "succes",
        "warn",
        "zzzzzz",
        "",
        " ",
        "😀",
        "fie😀ld",
        "Ünknown",
        "\u{212a}",
        "İ",
        "ΟΔΟΣ",
        ".",
    ];
    let mut name = match rng.below(3) {
        0 => TokenKind::ALL[rng.below(24) as usize].role().to_owned(),
        _ => (*rng.pick(&NAMES)).to_owned(),
    };
    if rng.one_in(6) {
        name = name.to_uppercase();
    }
    if rng.one_in(8) {
        name = format!("{}{name}{}", rng.pick(&[" ", "\t", "\u{a0}"]), rng.pick(&["", " ", "\n"]));
    }
    name
}

/// A colour as a file might write it, well or badly.
fn color_text(rng: &mut Rng) -> String {
    let hex = |rng: &mut Rng, n: i32| -> String {
        (0..n).map(|_| *rng.pick(&['0', '1', '7', '9', 'a', 'c', 'F', 'f'])).collect()
    };
    let text = match rng.below(12) {
        0 => format!("#{}", hex(rng, 6)),
        1 => format!("#{}", hex(rng, 3)),
        2 => {
            let n = rng.range(0, 8);
            format!("#{}", hex(rng, n))
        }
        3 => rng.range(-3, 300).to_string(),
        4 => (*rng.pick(&["none", "default", "terminal", "None", "blue", "#", "@"])).to_owned(),
        5 => format!("@{}", role_name(rng)),
        6 => format!("+{}", rng.below(300)),
        7 => (*rng.pick(&["-0", "007", "1.5", "1e2", "0x10", "99999999999", "5\0", "5\0 "]))
            .to_owned(),
        8 => {
            let mut s: Vec<char> = format!("#{}", hex(rng, 4)).chars().collect();
            let at = rng.below(s.len() as i32 + 1) as usize;
            s.insert(at, *rng.pick(&[' ', '\t', '\0', 'g', '+', '-', '\u{a0}', 'é']));
            s.into_iter().collect()
        }
        _ => format!("#{}", hex(rng, 6)),
    };
    if rng.one_in(8) { format!(" {text}\u{a0}") } else { text }
}

/// Text as a JSON string, sometimes escaped more than it needs.
fn json_string(rng: &mut Rng, text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c if c < ' ' || rng.one_in(12) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Any value, mostly not the one asked for.
fn odd_value(rng: &mut Rng) -> String {
    (*rng.pick(&[
        "1",
        "0",
        "-0",
        "255",
        "256",
        "-1",
        "1.0",
        "1e2",
        "true",
        "false",
        "null",
        "[]",
        "[1, 2]",
        "{}",
        "{\"a\": [1,],}",
        "[ /* c */ ]",
        "1.5e+3",
        "\"\"",
        "\"x\"",
    ]))
    .to_owned()
}

fn color_value(rng: &mut Rng) -> String {
    match rng.below(10) {
        0 => odd_value(rng),
        1 => rng.below(256).to_string(),
        _ => {
            let text = color_text(rng);
            json_string(rng, &text)
        }
    }
}

fn member(rng: &mut Rng, key: &str, value: &str) -> String {
    let gap = *rng.pick(&["", " ", "\n", " // note\n", "/* c */", "\r\n\t"]);
    let before = if rng.one_in(200) { "/* c */" } else { " " };
    format!("{gap}{}{before}:{gap}{value}{gap}", json_string(rng, key))
}

fn theme_json(rng: &mut Rng) -> String {
    let mut members = Vec::new();
    if rng.one_in(2) {
        let name = if rng.one_in(6) { odd_value(rng) } else { "\"Dusk \\n \\/\"".to_owned() };
        members.push(member(rng, "name", &name));
    }
    if rng.one_in(2) {
        let base = *rng.pick(&[
            "\"night\"",
            "\"nightRgb\"",
            "\"NIGHT-RGB\"",
            "\"mono\"",
            "\"mine\"",
            "\"bare\"",
            "\"bare\"",
            "\"nope\"",
            "1",
        ]);
        members.push(member(rng, "base", base));
    }
    for _ in 0..*rng.pick(&[0, 1, 1, 1, 2]) {
        let colors = if rng.one_in(12) {
            odd_value(rng)
        } else {
            let list: Vec<String> = (0..rng.below(9))
                .map(|_| {
                    let key = role_name(rng);
                    let value = if key.to_lowercase().contains("brackets") && !rng.one_in(5) {
                        let items: Vec<String> =
                            (0..rng.below(5)).map(|_| color_value(rng)).collect();
                        format!("[{}]", items.join(","))
                    } else {
                        color_value(rng)
                    };
                    member(rng, &key, &value)
                })
                .collect();
            let tail = if !list.is_empty() && rng.one_in(4) { "," } else { "" };
            format!("{{{}{tail}}}", list.join(","))
        };
        let key = *rng.pick(&["colors", "colors", "colors", "colours", "Colors"]);
        members.push(member(rng, key, &colors));
    }
    for (key, words) in [
        ("currentRow", ["bar", "fill", "BAR"]),
        ("scrollbar", ["braille", "solid", "Solid"]),
        ("glyphs", ["classic", "shapes", "ascii"]),
        ("shadows", ["block", "soft", "ÄÖ"]),
        ("italicComments", ["true", "false", "x"]),
    ] {
        if rng.one_in(3) {
            let word = *rng.pick(&words);
            let value = match rng.below(8) {
                0 => odd_value(rng),
                _ if key == "italicComments" && word != "x" => word.to_owned(),
                _ => json_string(rng, word),
            };
            members.push(member(rng, key, &value));
        }
    }
    if rng.one_in(8) {
        let value = odd_value(rng);
        let key = *rng.pick(&["extra", "Name", "$schema", ""]);
        members.push(member(rng, key, &value));
    }
    for i in (1..members.len()).rev() {
        members.swap(i, rng.below(i as i32 + 1) as usize);
    }
    let tail = if !members.is_empty() && rng.one_in(4) { "," } else { "" };
    format!("{{{}{tail}}}", members.join(","))
}

/// Text with something broken in it, to agree on what is JSON at all.
fn damaged(rng: &mut Rng, mut json: String) -> String {
    for _ in 0..rng.range(1, 3) {
        let mut chars: Vec<char> = json.chars().collect();
        let at = rng.below(chars.len() as i32 + 1) as usize;
        match rng.below(4) {
            0 => chars.truncate(at),
            1 if at < chars.len() => _ = chars.remove(at),
            _ => chars.insert(
                at,
                *rng.pick(&[
                    '{', '}', '[', ']', ',', ':', '"', '\\', '/', '*', '0', '1', '.', '-', '+',
                    'e', 't', ' ', '\n', '\u{b}', '\u{c}', '\u{a0}', '\u{2028}', '\u{feff}', '\0',
                    '\'',
                ]),
            ),
        }
        json = chars.into_iter().collect();
    }
    json
}

/// A lone surrogate escape would stop the C# (parity/DIVERGENCES.md).
fn half_a_character(json: &str) -> bool {
    let unit = |at: usize| {
        let escape = json.get(at..at + 6)?.strip_prefix("\\u")?;
        u32::from_str_radix(escape, 16).ok()
    };
    let mut at = 0;
    while let Some(found) = json[at..].find('\\') {
        at += found;
        match unit(at) {
            Some(0xD800..0xDC00) if matches!(unit(at + 6), Some(0xDC00..0xE000)) => at += 12,
            Some(0xD800..0xE000) => return true,
            _ => at += 1 + json[at + 1..].chars().next().map_or(0, char::len_utf8),
        }
    }
    false
}

/// .NET's reader refuses a comment between a name and its colon (parity/DIVERGENCES.md).
fn comment_before_colon(json: &str) -> bool {
    let mut rest = json;
    let mut commented = false;
    while let Some(c) = rest.chars().next() {
        let mut taken = c.len_utf8();
        if rest.starts_with("//") {
            taken = rest.find('\n').unwrap_or(rest.len());
            commented = true;
        } else if rest.starts_with("/*") {
            taken = rest.find("*/").map_or(rest.len(), |end| end + 2);
            commented = true;
        } else if c == ':' && commented {
            return true;
        } else if c == '"' {
            let mut escaped = false;
            let end = rest[1..].find(|c| {
                let ends = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                ends
            });
            taken = end.map_or(rest.len(), |end| end + 2);
            commented = false;
        } else if !matches!(c, ' ' | '\t' | '\r' | '\n') {
            commented = false;
        }
        rest = &rest[taken..];
    }
    false
}

fn parse_line(rng: &mut Rng, json: &str) -> String {
    let fallback = rng.pick(&["-", "-", "night", "mono"]);
    format!("parse {} {fallback}", Script::quote(json))
}

#[test]
fn theme_files_read_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(7);
    let (mut run, mut halves, mut commented) = (0, 0, 0);
    while run < 6000 {
        let mut json = theme_json(&mut rng);
        if rng.one_in(3) {
            json = damaged(&mut rng, json);
        }
        // only an escape the damage made or cut: the generator's own come in pairs
        if half_a_character(&json) {
            halves += 1;
            continue;
        }
        if comment_before_colon(&json) {
            commented += 1;
            continue;
        }
        run += 1;
        let mut script = Script::new("theme");
        script.push(parse_line(&mut rng, &json));
        script.push("dump");
        script.push("write");
        assert_same(&mut oracle, &script, port);
    }
    assert!(halves < 100, "{halves} files with half a character left out");
    assert!(commented < 1000, "{commented} files with a comment before a colon left out");
}

#[test]
fn colours_are_read_and_written_as_in_csharp() {
    let mut rng = Rng::new(8);
    let mut script = Script::new("theme");
    for _ in 0..20_000 {
        script.push(format!("color {}", Script::quote(&color_text(&mut rng))));
        script.push(format!("format {}", color(&mut rng)));
    }
    assert_same(&mut Oracle::start(), &script, port);
}

#[test]
fn nesting_stops_where_csharp_stops() {
    let mut rng = Rng::new(9);
    let mut script = Script::new("theme");
    for depth in 60..70 {
        for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
            let inner = format!("{}1{}", open.repeat(depth), close.repeat(depth));
            script.push(parse_line(&mut rng, &inner));
            script.push(parse_line(&mut rng, &format!("{{\"x\":{inner}}}")));
        }
    }
    assert_same(&mut Oracle::start(), &script, port);
}

#[test]
fn names_are_lowercased_as_in_csharp() {
    let mut oracle = Oracle::start();
    let all: Vec<char> = (0x20..0x2_0000).filter_map(char::from_u32).collect();
    let mut rng = Rng::new(10);
    for chunk in all.chunks(256) {
        let word: String = chunk.iter().filter(|c| !matches!(c, '"' | '\\')).collect();
        let mut script = Script::new("theme");
        // the message shows the word as it was compared
        script.push(parse_line(&mut rng, &format!("{{\"currentRow\": \"{word}\"}}")));
        assert_same(&mut oracle, &script, port);
    }
}

#[test]
fn themes_built_in_code_answer_as_in_csharp() {
    let mut oracle = Oracle::start();
    let mut rng = Rng::new(11);
    for _ in 0..3000 {
        let mut script = Script::new("theme");
        script.push(format!("base {}", rng.pick(&["night", "mono", "nightRgb"])));
        if rng.one_in(2) {
            script.push("plain");
        }
        for _ in 0..rng.below(20) {
            match rng.below(9) {
                0..3 => script.push(format!("role {} {}", rng.below(12), color(&mut rng))),
                3..6 => {
                    let word =
                        if rng.one_in(4) { "-".to_owned() } else { color(&mut rng).to_string() };
                    script.push(format!("syntax {} {word}", rng.below(25)));
                }
                6 => {
                    let name = if rng.one_in(2) {
                        TokenKind::ALL[rng.below(24) as usize].role().to_owned()
                    } else {
                        (*rng.pick(&[
                            "git.add",
                            "x\"y.z",
                            "a\\b.c",
                            "n\n\t\r\u{1}.d",
                            "\u{e000}.e",
                            "😀.f",
                        ]))
                        .to_owned()
                    };
                    script.push(format!("custom {} {}", Script::quote(&name), color(&mut rng)));
                }
                7 => {
                    let glyphs = rng.below(3);
                    let own = if glyphs == 2 { " a b c d" } else { "" };
                    let (a, b, c) = (rng.below(2), rng.below(2), rng.below(2));
                    script.push(format!("look {a} {b} {c} {glyphs}{own}"));
                }
                _ => script.push("plain"),
            }
        }
        script.push("dump");
        let name = Script::quote(rng.pick(&["Copy", "a \"b\" \\ \n\u{1}", "😀"]));
        script.push(if rng.one_in(2) { "write".to_owned() } else { format!("write {name}") });
        // what is written is read again
        let written = port(&script).pop().expect("the file written");
        let written = String::from_utf8(written).expect("text");
        script.push(parse_line(&mut rng, &written));
        script.push("dump");
        assert_same(&mut oracle, &script, port);
    }
}
