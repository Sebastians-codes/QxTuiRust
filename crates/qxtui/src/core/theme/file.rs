//! A theme as a JSON file a person can write and edit:
//!
//! ```text
//! {
//!   "name": "Dusk",
//!   "base": "nightRgb",              // night, nightRgb, mono, or a name the app resolves
//!   "colors": {
//!     "text": "#c8c8c8",             // "#rrggbb", "#rgb", 0-255 (the terminal's palette),
//!     "panel": "none",               // "none" (the terminal's own colour),
//!     "title": "@text",              // or "@role": another colour of this theme
//!     "syntax.keyword": "#7c90a0",   // the code colours
//!     "syntax.brackets": ["#ba7b89", "#d3b48f"],
//!     "git.add": "#819572"           // any other dotted name: an app's or a plugin's own role
//!   },
//!   "currentRow": "bar", "scrollbar": "solid", "glyphs": "shapes", "shadows": "soft",
//!   "italicComments": true
//! }
//! ```
//!
//! Comments and trailing commas are allowed. What can't be used is reported and skipped; only
//! text that is not JSON gives no theme.

use std::borrow::Cow;
use std::fmt::Write as _;

use super::json::{self, Json, Value};
use super::{ControlGlyphs, RowMark, ScrollbarStyle, ShadowStyle, Theme, ThemeRole};
use crate::color::Color;
use crate::text::syntax::{SyntaxColors, TokenKind};

/// What reading a theme file gave.
#[derive(Debug)]
pub struct Parsed {
    /// None only when the text was not a JSON object.
    pub theme: Option<Theme>,
    pub name: Option<String>,
    pub base: Option<String>,
    /// What was skipped and why.
    pub problems: Vec<String>,
}

const ROLES: [&str; 12] = [
    "border", "title", "text", "dim", "faint", "accent", "success", "warning", "danger", "panel",
    "field", "shadow",
];

const KNOWN: [&str; 9] = [
    "name",
    "base",
    "colors",
    "colours",
    "currentRow",
    "scrollbar",
    "glyphs",
    "shadows",
    "italicComments",
];

/// The themes there are by name: night, nightRgb, mono.
pub fn built_in(name: &str) -> Option<Theme> {
    match lower(name).as_str() {
        "night" => Some(Theme::NIGHT),
        "nightrgb" | "night-rgb" => Some(Theme::NIGHT_RGB),
        "mono" => Some(Theme::MONO),
        _ => None,
    }
}

/// Reads a theme. `resolve_base` finds a base of the app's own; a file that names none starts
/// from `default_base`, or [`Theme::NIGHT_RGB`].
pub fn parse(
    text: &str,
    resolve_base: impl FnOnce(&str) -> Option<Theme>,
    default_base: Option<Theme>,
) -> Parsed {
    let refused = |problem| Parsed { theme: None, name: None, base: None, problems: vec![problem] };
    let root = match json::parse(text) {
        Ok(root) => root,
        Err(why) => return refused(format!("not JSON: {why}")),
    };
    if !matches!(root.value, Value::Object) {
        return refused("a theme file is a JSON object: { \"colors\": { … } }".to_owned());
    }

    let mut problems = Vec::new();
    let text_of = |name| root.get(name).and_then(Json::str);
    let name = text_of("name").map(str::to_owned);
    let base = text_of("base").map(str::to_owned);
    let mut theme = default_base.unwrap_or(Theme::NIGHT_RGB);
    if let Some(base) = &base {
        match resolve_base(base).or_else(|| built_in(base)) {
            Some(found) => theme = found,
            None => problems
                .push(format!("base \"{base}\" is not a theme here; starting from the default")),
        }
    }

    // plain colours first, then "@role" references, which may name any of them
    let mut references = Vec::new();
    let mut brackets: Option<Vec<Color>> = None;
    if let Some(colors) = root.get("colors").or_else(|| root.get("colours")) {
        if !matches!(colors.value, Value::Object) {
            problems.push("\"colors\" is an object of role: colour".to_owned());
        }
        let members = matches!(colors.value, Value::Object).then(|| colors.members());
        for (key, value) in members.into_iter().flatten() {
            let key = key.trim();
            let low = lower(key);
            if low == "syntax.brackets" {
                if !matches!(value.value, Value::Array) {
                    problems.push("syntax.brackets is a list of colours".to_owned());
                    continue;
                }
                let mut list = Vec::new();
                for item in value.items() {
                    match read_color(item) {
                        Some(color) => list.push(color),
                        None => {
                            problems.push(format!("syntax.brackets: cannot read {}", item.shown()))
                        }
                    }
                }
                brackets = Some(list);
                continue;
            }
            if !low.contains('.') && !ROLES.contains(&canonical(&low)) {
                problems.push(format!(
                    "\"{key}\" is not a colour of a theme{}; roles of your own have a dot (\"git.add\")",
                    suggest(&low)
                ));
                continue;
            }
            if let Some(target) = value.str().and_then(|s| s.strip_prefix('@'))
                && !target.is_empty()
            {
                references.push((key, target));
                continue;
            }
            match read_color(value) {
                Some(color) => set(&mut theme, key, color),
                None => problems.push(format!(
                    "\"{key}\": cannot read {} as a colour (\"#rrggbb\", \"none\", 0-255 or \"@role\")",
                    value.shown()
                )),
            }
        }
    }
    for (key, target) in references {
        match lookup(&theme, target) {
            Some(color) => set(&mut theme, key, color),
            None => {
                problems.push(format!("\"{key}\": \"@{target}\" names no colour of this theme"))
            }
        }
    }

    let italic = root.get("italicComments");
    if brackets.is_some() || italic.is_some() {
        let mut syntax = theme.syntax.take().unwrap_or_else(|| derived(&mut theme));
        if let Some(brackets) = brackets.filter(|b| !b.is_empty()) {
            syntax.brackets = Cow::Owned(brackets);
        }
        match italic.map(|i| &i.value) {
            Some(&Value::Bool(on)) => syntax.italic_comments = on,
            Some(_) => problems.push("italicComments is true or false".to_owned()),
            None => {}
        }
        theme.syntax = Some(syntax);
    }

    let mut choice = |name, choices: &str| {
        let chosen = lower(text_of(name)?);
        let at = choices.split(" or ").position(|c| c == chosen);
        if at.is_none() {
            problems.push(format!("{name} \"{chosen}\": {choices}"));
        }
        at
    };
    if let Some(at) = choice("currentRow", "bar or fill") {
        theme.current_row = [RowMark::Bar, RowMark::Fill][at];
    }
    if let Some(at) = choice("scrollbar", "braille or solid") {
        theme.scrollbar = [ScrollbarStyle::Braille, ScrollbarStyle::Solid][at];
    }
    if let Some(at) = choice("glyphs", "classic or shapes") {
        theme.glyphs = [ControlGlyphs::CLASSIC, ControlGlyphs::SHAPES][at].clone();
    }
    if let Some(at) = choice("shadows", "block or soft") {
        theme.shadow_style = [ShadowStyle::Block, ShadowStyle::Soft][at];
    }
    for (name, _) in root.members() {
        if !KNOWN.contains(&name) {
            problems.push(format!("\"{name}\" is not part of a theme file"));
        }
    }
    Parsed { theme: Some(theme), name, base, problems }
}

/// A theme written out whole, every colour it paints with spelt out: a start for one's own.
pub fn write(theme: &Theme, name: Option<&str>) -> String {
    let mut out = String::from("{\n");
    if let Some(name) = name {
        _ = writeln!(out, "  \"name\": {},", quoted(name));
    }
    out.push_str("  \"colors\": {\n");
    let mut lines = Vec::new();
    for role in ROLES {
        // an unset shadow is painted as one, so it is left unset; `lookup` answers an unset
        // field with the colour it is painted with
        let color = match role {
            "shadow" => theme.shadow,
            _ => lookup(theme, role),
        };
        if let Some(color) = color {
            lines.push(format!("    \"{role}\": \"{}\"", format(color)));
        }
    }
    for &kind in &TokenKind::ALL[1..] {
        lines.push(format!("    \"{}\": \"{}\"", kind.role(), format(theme.syntax_color(kind))));
    }
    // a theme without a list of its own takes its brackets in turn from other colours
    let brackets = match &theme.syntax {
        Some(syntax) if !syntax.brackets.is_empty() => syntax.brackets.to_vec(),
        Some(_) => (0..4).map(|depth| theme.bracket_color(depth)).collect(),
        None => (0..3).map(|depth| theme.bracket_color(depth)).collect(),
    };
    let list: Vec<_> = brackets.iter().map(|&c| format!("\"{}\"", format(c))).collect();
    lines.push(format!("    \"syntax.brackets\": [{}]", list.join(", ")));
    let mut own: Vec<_> = theme.custom.iter().filter(|(k, _)| !k.starts_with("syntax.")).collect();
    own.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    lines.extend(own.iter().map(|&(k, &v)| format!("    {}: \"{}\"", quoted(k), format(v))));
    out.push_str(&lines.join(",\n"));
    out.push_str("\n  },\n");
    let row = if theme.current_row == RowMark::Bar { "bar" } else { "fill" };
    let bar = if theme.scrollbar == ScrollbarStyle::Solid { "solid" } else { "braille" };
    let glyphs = if theme.glyphs == ControlGlyphs::SHAPES { "shapes" } else { "classic" };
    let shadows = if theme.shadow_style == ShadowStyle::Soft { "soft" } else { "block" };
    let italic = theme.syntax.as_ref().is_some_and(|s| s.italic_comments);
    _ = write!(
        out,
        "  \"currentRow\": \"{row}\",\n  \"scrollbar\": \"{bar}\",\n  \"glyphs\": \"{glyphs}\",\n  \
         \"shadows\": \"{shadows}\",\n  \"italicComments\": {italic}\n}}\n"
    );
    out
}

/// `#rrggbb` for a truecolour, `none` for the terminal's own, else the palette number.
pub fn format(color: Color) -> String {
    if color.is_default() {
        "none".to_owned()
    } else if color.is_rgb() {
        format!("#{:02x}{:02x}{:02x}", color.r(), color.g(), color.b())
    } else {
        color.raw().to_string()
    }
}

/// One colour as a theme file writes it: `#rrggbb`, `#rgb`, `none`, or 0-255.
pub fn parse_color(text: &str) -> Option<Color> {
    let s = text.trim();
    if matches!(s, "none" | "default" | "terminal") {
        return Some(Color::DEFAULT);
    }
    if let Some(hex) = s.strip_prefix('#') {
        let len = hex.len();
        let value = number(hex, 16)?;
        let ch = |shift: u32, mask: i64| (value >> shift & mask) as u8;
        return match len {
            3 => Some(Color::rgb(ch(8, 15) * 17, ch(4, 15) * 17, ch(0, 15) * 17)),
            6 => Some(Color::rgb(ch(16, 255), ch(8, 255), ch(0, 255))),
            _ => None,
        };
    }
    u8::try_from(number(s, 10)?).ok().map(Color::palette)
}

/// A number as a theme file may write it: blanks around it and NULs after it are let be, and
/// in decimal it may have a sign.
fn number(text: &str, radix: u32) -> Option<i64> {
    let blank = |c: char| matches!(c, ' ' | '\t'..='\r');
    let digits = text.trim_end_matches('\0').trim_matches(blank);
    let (negative, digits) = match digits.strip_prefix(['+', '-']) {
        Some(rest) if radix == 10 => (digits.starts_with('-'), rest),
        _ => (false, digits),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let value = i64::from_str_radix(digits, radix).ok()?;
    Some(if negative { -value } else { value })
}

fn read_color(value: &Json<'_>) -> Option<Color> {
    match &value.value {
        // a fraction or an exponent is no palette number
        Value::Number => {
            value.raw.parse::<i32>().ok().and_then(|n| u8::try_from(n).ok()).map(Color::palette)
        }
        Value::String(s) => parse_color(s),
        _ => None,
    }
}

/// Lowercase letter by letter, as names are compared: no context, one for one.
fn lower(text: &str) -> String {
    text.chars()
        .map(|c| {
            let mut low = c.to_lowercase();
            match (low.next(), low.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

fn canonical(lower: &str) -> &str {
    if lower == "panelbg" { "panel" } else { lower }
}

fn set(theme: &mut Theme, key: &str, color: Color) {
    let low = lower(key);
    match canonical(&low) {
        "border" => theme.border = color,
        "title" => theme.title = color,
        "text" => theme.text = color,
        "dim" => theme.dim = color,
        "faint" => theme.faint = color,
        "accent" => theme.accent = color,
        "success" => theme.success = color,
        "warning" => theme.warning = color,
        "danger" => theme.danger = color,
        "panel" => theme.panel_bg = color,
        "field" => theme.field = Some(color),
        "shadow" => theme.shadow = Some(color),
        syntax if syntax.starts_with("syntax.") => _ = theme.custom.insert(low, color),
        // an app's or a plugin's role keeps its spelling
        _ => _ = theme.custom.insert(key.to_owned(), color),
    }
}

fn lookup(theme: &Theme, role: &str) -> Option<Color> {
    let low = lower(role.trim());
    let role_of = match canonical(&low) {
        "border" => ThemeRole::Border,
        "title" => ThemeRole::Title,
        "text" => ThemeRole::Text,
        "dim" => ThemeRole::Dim,
        "faint" => ThemeRole::Faint,
        "accent" => ThemeRole::Accent,
        "success" => ThemeRole::Success,
        "warning" => ThemeRole::Warning,
        "danger" => ThemeRole::Danger,
        "panel" => ThemeRole::PanelBg,
        "field" => ThemeRole::Field,
        "shadow" => return theme.shadow,
        other => {
            return match TokenKind::ALL[1..].iter().find(|k| k.role() == other) {
                Some(&kind) => Some(theme.syntax_color(kind)),
                None => theme.custom.get(role.trim()).copied(),
            };
        }
    };
    Some(theme.get(role_of))
}

/// The code colours of a theme that derives them, set down so that one can be changed. They
/// paint everything as the theme did before.
fn derived(theme: &mut Theme) -> SyntaxColors {
    let before = TokenKind::ALL.map(|kind| theme.syntax_color(kind));
    let brackets = [0, 1, 2].map(|depth| theme.bracket_color(depth));
    let of = |kind: TokenKind| before[kind as usize];
    let mut set = SyntaxColors::new(
        [
            of(TokenKind::Keyword),
            of(TokenKind::Function),
            of(TokenKind::String),
            of(TokenKind::Number),
            of(TokenKind::Comment),
            of(TokenKind::Type),
            of(TokenKind::Property),
            of(TokenKind::Variable),
        ],
        &[],
    );
    set.brackets = Cow::Owned(brackets.to_vec());
    theme.syntax = Some(set);
    for (kind, color) in TokenKind::ALL.into_iter().zip(before) {
        if theme.syntax_color(kind) == color {
            continue;
        }
        let slot = theme.syntax.as_mut().and_then(|s| match kind {
            TokenKind::Constant => Some(&mut s.constant),
            TokenKind::Directive => Some(&mut s.directive),
            TokenKind::Escape => Some(&mut s.escape),
            TokenKind::Tag => Some(&mut s.tag),
            TokenKind::Attribute => Some(&mut s.attribute),
            TokenKind::Heading => Some(&mut s.heading),
            TokenKind::DocComment => Some(&mut s.doc_comment),
            TokenKind::Marker => Some(&mut s.marker),
            TokenKind::Link => Some(&mut s.link),
            _ => None,
        });
        // the code colours cannot say "the terminal's own": only a named colour can
        match slot.filter(|_| !color.is_default()) {
            Some(slot) => *slot = Some(color),
            None => _ = theme.custom.insert(kind.role().to_owned(), color),
        }
    }
    theme.syntax.take().expect("set above")
}

/// The role a misspelt name is nearest to, if near enough.
fn suggest(name: &str) -> String {
    let mut best = None;
    let mut nearest = 3;
    for role in ROLES {
        let distance = distance(name, role);
        if distance < nearest {
            (nearest, best) = (distance, Some(role));
        }
    }
    best.map_or_else(String::new, |role| format!(" (did you mean \"{role}\"?)"))
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<u16> = b.encode_utf16().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.encode_utf16().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &y) in b.iter().enumerate() {
            let next = (row[j] + 1).min(row[j + 1] + 1).min(diagonal + usize::from(x != y));
            diagonal = std::mem::replace(&mut row[j + 1], next);
        }
    }
    row[b.len()]
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => _ = write!(out, "\\u{:04x}", u32::from(c)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
