//! A theme as a JSON file a person can write and edit:
//!
//! ```text
//! {
//!   "name": "Dusk",
//!   "base": "nightRgb",              // veryvague, night, nightRgb, mono, or the app's own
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
//! A file that names no base starts from veryvague (`"base": "night-rgb"` asks for night in
//! 24-bit hues). Where such a file, or one based on veryvague, sets `"panel"`, the grounds it
//! would inherit (the overlay's and the named ones) follow the panel instead. `"bar"` is the ground
//! of tab strips and menu bars: the faint colour where a theme names none, and also where such a
//! file sets its own `"panel"` or `"faint"`.
//!
//! Comments and trailing commas are allowed. What can't be used is reported and skipped; only
//! text that is not JSON gives no theme.

use std::borrow::Cow;
use std::fmt::Write as _;

use super::json::{self, Json, Value};
use super::{ControlGlyphs, RowMark, ScrollbarStyle, ShadowStyle, Theme, ThemeRole};
use crate::color::Color;
use crate::render::chars::{lower, number};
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

/// The general colours an editor names without a dot, which veryvague has.
const NAMED: [&str; 7] =
    ["Line", "Visual", "Inactive", "Search", "FloatBorder", "Backdrop", "PopupBg"];

/// The themes there are by name: veryvague, night, nightRgb, mono.
pub fn built_in(name: &str) -> Option<Theme> {
    match lower(name).as_str() {
        "veryvague" => Some(Theme::very_vague()),
        "night" => Some(Theme::NIGHT),
        "nightrgb" | "night-rgb" => Some(Theme::NIGHT_RGB),
        "mono" => Some(Theme::MONO),
        _ => None,
    }
}

/// Reads a theme. `resolve_base` finds a base of the app's own; a file that names none starts
/// from `default_base`, or [`Theme::very_vague`].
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
    let mut theme = default_base.unwrap_or_default();
    if let Some(base) = &base {
        match resolve_base(base).or_else(|| built_in(base)) {
            Some(found) => theme = found,
            None => problems
                .push(format!("base \"{base}\" is not a theme here; starting from the default")),
        }
    }

    let colors = root.get("colors").or_else(|| root.get("colours"));
    let own = |role| {
        colors.filter(|colors| matches!(colors.value, Value::Object)).is_some_and(|colors| {
            colors.members().any(|(key, value)| {
                // "none" and what can't be read leave the colour as it was
                canonical(&folded(key.trim())) == role
                    && (value.str().is_some_and(|s| s.starts_with('@'))
                        || read_color(value).is_some_and(|c| !c.is_default()))
            })
        })
    };
    // a light panel under an inherited dark ground would be unreadable
    if theme == Theme::very_vague() {
        let (own_panel, own_faint) = (own("panel"), own("faint"));
        if own_panel || own_faint {
            theme.bar = None;
        }
        if own_panel {
            theme.overlay = None;
            for ground in NAMED.into_iter().filter(|&name| name != "FloatBorder") {
                theme.custom.remove(ground);
            }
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
            let low = folded(key);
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
            let role = ROLES.contains(&canonical(&low)) || matches!(&*low, "overlay" | "bar");
            if !low.contains('.') && !role && !NAMED.contains(&key) {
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
    for (role, color) in [("overlay", theme.overlay), ("bar", theme.bar)] {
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
    lines.extend(own.iter().map(|&(k, v)| format!("    {}: \"{}\"", quoted(k), format(v))));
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

/// A name in lower case, itself where it has nothing to lower.
fn folded(name: &str) -> Cow<'_, str> {
    if name.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
        Cow::Borrowed(name)
    } else {
        Cow::Owned(lower(name))
    }
}

fn canonical(lower: &str) -> &str {
    if lower == "panelbg" { "panel" } else { lower }
}

fn set(theme: &mut Theme, key: &str, color: Color) {
    let low = folded(key);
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
        "overlay" => theme.overlay = Some(color),
        "bar" => theme.bar = Some(color),
        syntax if syntax.starts_with("syntax.") => theme.custom.set(syntax, color),
        // an app's or a plugin's role keeps its spelling
        _ => theme.custom.set(key, color),
    }
}

fn lookup(theme: &Theme, role: &str) -> Option<Color> {
    let low = folded(role.trim());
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
        "overlay" => return theme.overlay,
        "bar" => ThemeRole::Bar,
        other => {
            return match TokenKind::of_role(other) {
                Some(kind) if kind != TokenKind::Text => Some(theme.syntax_color(kind)),
                _ => theme.custom.get(role.trim()),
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
            None => theme.custom.set(kind.role(), color),
        }
    }
    theme.syntax.take().expect("set above")
}

/// The role a misspelt name is nearest to, if near enough.
fn suggest(name: &str) -> String {
    let mut best = None;
    let mut nearest = 3;
    let long = name.encode_utf16().count();
    for (role, places) in ROLES.into_iter().zip(&PLACES) {
        // it takes at least as many edits as their lengths differ
        if long.abs_diff(role.len()) >= nearest {
            continue;
        }
        let distance = distance(name, places, role.len());
        if distance < nearest {
            (nearest, best) = (distance, Some(role));
        }
    }
    best.map_or_else(String::new, |role| format!(" (did you mean \"{role}\"?)"))
}

/// Where in each of [`ROLES`] each ASCII character stands, as bits.
const PLACES: [[u8; 128]; ROLES.len()] = {
    let mut places = [[0; 128]; ROLES.len()];
    let mut role = 0;
    while role < ROLES.len() {
        let name = ROLES[role].as_bytes();
        assert!(name.len() <= 8);
        let mut i = 0;
        while i < name.len() {
            places[role][name[i] as usize] |= 1 << i;
            i += 1;
        }
        role += 1;
    }
    places
};

/// The edits from a name to a role: the usual table of distances a column at a time, as the
/// bits of which cells go up and which down from the one above (Myers).
fn distance(name: &str, places: &[u8; 128], length: usize) -> usize {
    let last = 1u32 << (length - 1);
    let (mut up, mut down) = (u32::MAX, 0u32);
    let mut distance = length;
    for unit in name.encode_utf16() {
        let same = places.get(usize::from(unit)).map_or(0, |&bits| u32::from(bits));
        let kept = same | down;
        let diagonal = (((same & up).wrapping_add(up)) ^ up) | same;
        let right = down | !(diagonal | up);
        let left = up & diagonal;
        distance += usize::from(right & last != 0);
        distance -= usize::from(left & last != 0);
        let right = right << 1 | 1;
        up = left << 1 | !(kept | right);
        down = right & kept;
    }
    distance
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

#[cfg(test)]
mod tests {
    use super::{PLACES, ROLES, distance};

    fn by_table(name: &str, role: &str) -> usize {
        let name: Vec<u16> = name.encode_utf16().collect();
        let mut row: Vec<usize> = (0..=role.len()).collect();
        for (i, &x) in name.iter().enumerate() {
            let mut diagonal = row[0];
            row[0] = i + 1;
            for (j, y) in role.bytes().enumerate() {
                let other = diagonal + usize::from(x != u16::from(y));
                let next = (row[j] + 1).min(row[j + 1] + 1).min(other);
                diagonal = std::mem::replace(&mut row[j + 1], next);
            }
        }
        row[role.len()]
    }

    #[test]
    fn the_distance_to_a_role_is_the_tables() {
        // the roles' own letters, so that names come near, and a few past ASCII
        let letters: Vec<char> = "abcdefghilnoprstuwxé€😀".chars().collect();
        let mut seed = 1u64;
        let mut next = |below: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % below
        };
        for _ in 0..20_000 {
            let mut name: Vec<char> = ROLES[next(ROLES.len())].chars().collect();
            for _ in 0..next(6) {
                let at = next(name.len() + 1);
                match next(3) {
                    0 => name.insert(at, letters[next(letters.len())]),
                    1 if at < name.len() => name[at] = letters[next(letters.len())],
                    _ if at < name.len() => _ = name.remove(at),
                    _ => {}
                }
            }
            let name: String = name.into_iter().collect();
            for (role, places) in ROLES.into_iter().zip(&PLACES) {
                assert_eq!(
                    distance(&name, places, role.len()),
                    by_table(&name, role),
                    "{name:?} {role}"
                );
            }
        }
    }
}
