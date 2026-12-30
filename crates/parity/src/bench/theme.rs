//! Themes: a theme file read, and a theme asked for colours: parity/oracle/BenchTheme.cs.

use qxtui::core::theme::file::parse;
use qxtui::core::theme::{Theme, ThemeRole, WidgetState};
use qxtui::text::syntax::TokenKind;

use super::{Build, kept, named, put};

const FILE: &str = r##"{
    // a theme with something of everything
    "name": "bench",
    "base": "nightRgb",
    "colors": {
        "border": "#444c56", "title": "#539bf5", "text": "#adbac7", "dim": "#768390",
        "faint": "#373e47", "accent": "#6cb6ff", "success": "#57ab5a", "warning": "#c69026",
        "danger": "#e5534b", "panel": "#22272e", "field": "#2d333b", "shadow": "#1c2128",
        "syntax.keyword": "#f47067", "syntax.function": "#dcbdfb", "syntax.string": "#96d0ff",
        "syntax.number": 75, "syntax.comment": "@dim", "syntax.type": "@warning",
        "syntax.brackets": ["#f69d50", "#dcbdfb", "#8ddb8c"],
        "gutter": "#636e7b", "badge": "@accent", "search": 214
    },
    "currentRow": "bar",
    "scrollbar": "solid",
    "italicComments": true,
}"##;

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

struct Asked {
    theme: Theme,
    sum: i32,
    problems: usize,
}

fn mix(sum: &mut i32, v: i32) {
    *sum = sum.wrapping_mul(31).wrapping_add(v);
}

fn read(a: &mut Asked, _: i32) {
    for _ in 0..20 {
        let parsed = parse(FILE, |_| None, None);
        a.problems = parsed.problems.len();
        a.theme = parsed.theme.expect("an object");
    }
}

fn lookup(a: &mut Asked, frame: i32) {
    let t = &a.theme;
    let mut sum = a.sum;
    for i in 0..100 {
        for role in ROLES {
            mix(&mut sum, t.get(role).raw());
        }
        for kind in TokenKind::ALL {
            mix(&mut sum, t.syntax_color(kind).raw());
        }
        mix(&mut sum, t.bracket_color(frame + i).raw());
        for state in 0..16u8 {
            let c = t.control(
                WidgetState::from_bits(state),
                ROLES[(usize::from(state) + 1) % 11],
                ThemeRole::PanelBg,
            );
            for colour in [c.fg, c.bg, c.border] {
                mix(&mut sum, colour.raw());
            }
        }
        let row = t.row_colors(i % 2 == 0, t.dim);
        mix(&mut sum, row.fg.raw());
        mix(&mut sum, row.bg.raw());
        for name in ["gutter", "badge", "search", "missing"] {
            mix(&mut sum, t.named(name, ThemeRole::Dim).raw());
        }
    }
    a.sum = sum;
}

fn show(a: &mut Asked, out: &mut Vec<u8>) {
    put(out, a.sum);
    put(out, a.problems as i32);
    for role in ROLES {
        put(out, a.theme.get(role).raw());
    }
}

fn asked() -> Asked {
    let theme = parse(FILE, |_| None, None).theme.expect("an object");
    Asked { theme, sum: 0, problems: 0 }
}

pub(super) fn scenes() -> Vec<(String, Build)> {
    named(&[
        ("theme-parse", || kept(asked(), read, show)),
        ("theme-lookup", || kept(asked(), lookup, show)),
    ])
}
