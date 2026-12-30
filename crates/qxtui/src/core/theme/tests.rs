use super::file::{self, Parsed};
use super::*;
use crate::render::Style;

fn read(json: &str) -> Parsed {
    file::parse(json, |_| None, None)
}

fn hex(value: u32) -> Color {
    rgb(value)
}

#[test]
fn a_file_sets_colours_over_its_base_and_leaves_the_rest() {
    let r = read(
        r##"{
              // a comment, and a trailing comma below
              "name": "Dusk",
              "base": "nightRgb",
              "colors": { "text": "#c8c8c8", "accent": "#abc", "panel": "none", "border": 240, },
            }"##,
    );
    assert_eq!(r.problems, [""; 0]);
    assert_eq!(r.name.as_deref(), Some("Dusk"));
    let t = r.theme.unwrap();
    assert_eq!(t.text, hex(0xc8c8c8));
    assert_eq!(t.accent, hex(0xaabbcc));
    assert_eq!(t.panel_bg, Color::DEFAULT);
    assert_eq!(t.border, p(240));
    assert_eq!(t.danger, Theme::NIGHT_RGB.danger);
}

#[test]
fn code_colours_own_roles_and_references_are_read() {
    let t = read(
        r##"{ "colors": {
                "accent": "#102030",
                "syntax.keyword": "@accent",
                "syntax.string": "#405060",
                "git.add": "#00ff00",
                "syntax.brackets": ["#111111", "#222222"] },
              "italicComments": true, "currentRow": "bar", "scrollbar": "solid", "glyphs": "shapes" }"##,
    )
    .theme
    .unwrap();
    assert_eq!(t.syntax_color(TokenKind::Keyword), hex(0x102030));
    assert_eq!(t.syntax_color(TokenKind::String), hex(0x405060));
    assert_eq!(t.named("git.add", ThemeRole::Text), hex(0x00ff00));
    let syntax = t.syntax.as_ref().unwrap();
    assert_eq!(syntax.bracket(1), hex(0x222222));
    assert!(syntax.italic_comments);
    assert_eq!(t.current_row, RowMark::Bar);
    assert_eq!(t.scrollbar, ScrollbarStyle::Solid);
    assert_eq!(t.glyphs, ControlGlyphs::SHAPES);
}

#[test]
fn a_colour_set_by_name_is_found_by_name_and_by_its_kind() {
    let plain = Theme::NIGHT_RGB;
    let t = TokenKind::ALL
        .into_iter()
        .fold(plain.clone(), |t, kind| t.with(kind.role(), p(kind as u8)))
        .with("syntax.none", p(100))
        .with("gutter", p(101))
        .with("gutter", p(102));
    for kind in TokenKind::ALL {
        let painted = if kind == TokenKind::Text { t.text } else { p(kind as u8) };
        assert_eq!(t.syntax_color(kind), painted);
        assert_eq!(t.named(kind.role(), ThemeRole::Dim), p(kind as u8));
        assert_eq!(plain.named(kind.role(), ThemeRole::Dim), plain.dim);
    }
    assert_eq!(t.named("syntax.none", ThemeRole::Dim), p(100));
    assert_eq!(t.named("gutter", ThemeRole::Dim), p(102));
    assert_eq!(t.named("Gutter", ThemeRole::Dim), t.dim);
    assert_eq!(t.custom.iter().count(), TokenKind::ALL.len() + 2);
    assert_ne!(t, plain);
}

#[test]
fn a_colour_taken_away_by_name_is_gone() {
    let kind = TokenKind::ALL[1];
    let mut t = Theme::NIGHT_RGB.with(kind.role(), p(1)).with("gutter", p(2));
    t.custom.remove(kind.role());
    t.custom.remove("gutter");
    assert_eq!(t, Theme::NIGHT_RGB);
}

#[test]
fn mistakes_are_reported_and_skipped() {
    let r = read(
        r##"{ "base": "nope", "colors": { "acent": "#ffffff", "text": "blue", "title": "@nothing" }, "extra": 1 }"##,
    );
    for part in ["did you mean \"accent\"", "\"text\"", "@nothing", "nope", "\"extra\""] {
        assert!(r.problems.iter().any(|p| p.contains(part)), "{part}: {:?}", r.problems);
    }
    assert_eq!(r.theme.unwrap().text, Theme::very_vague().text);
}

#[test]
fn text_that_is_not_json_gives_no_theme_and_says_why() {
    let r = read("{ \"colors\": ");
    assert!(r.theme.is_none());
    assert_eq!(r.problems.len(), 1);
}

#[test]
fn an_app_resolves_bases_of_its_own() {
    let mine = Theme { accent: hex(0x010203), ..Theme::NIGHT_RGB };
    let resolve = |name: &str| (name == "mine").then_some(mine);
    let t = file::parse(r#"{ "base": "mine" }"#, resolve, None).theme.unwrap();
    assert_eq!(t.accent, hex(0x010203));
}

#[test]
fn a_theme_written_out_reads_back_the_same_colours() {
    let original =
        Theme { panel_bg: Color::DEFAULT, current_row: RowMark::Bar, ..Theme::NIGHT_RGB }
            .with("git.add", hex(0x090807));
    let r = read(&file::write(&original, Some("Copy")));
    assert_eq!(r.problems, [""; 0]);
    assert_eq!(r.name.as_deref(), Some("Copy"));
    let t = r.theme.unwrap();
    assert_eq!(t.accent, original.accent);
    assert_eq!(t.panel_bg, Color::DEFAULT);
    assert_eq!(t.current_row, RowMark::Bar);
    assert_eq!(t.named("git.add", ThemeRole::Text), hex(0x090807));
    for kind in TokenKind::ALL {
        assert_eq!(t.syntax_color(kind), original.syntax_color(kind), "{kind:?}");
    }
}

#[test]
fn a_string_with_half_a_character_is_read_not_refused() {
    let r = read(r#"{ "name": "a\ud800b" }"#);
    assert_eq!(r.name.as_deref(), Some("a\u{fffd}b"));
}

#[test]
fn a_control_takes_its_colours_from_its_state() {
    let t = Theme::NIGHT;
    let of = |state| t.control(state, ThemeRole::Danger, ThemeRole::Field);
    let all = WidgetState::DISABLED | WidgetState::PRESSED;
    assert_eq!(of(all), ControlColors { fg: t.dim, bg: t.panel_bg, border: t.faint });
    assert_eq!(of(WidgetState::HOVERED).border, t.danger);
    assert_eq!(of(WidgetState::NONE).border, t.border);
}

#[test]
fn a_comment_may_stand_before_a_colon() {
    let r = file::parse(
        "{ \"name\" /* why */: \"Dusk\", \"base\" // why\n: \"mono\" }",
        |_| None,
        None,
    );
    assert_eq!(r.problems, Vec::<String>::new());
    assert_eq!(r.name.as_deref(), Some("Dusk"));
}

#[test]
fn an_escaped_surrogate_pair_is_one_character() {
    let r = read(r#"{ "name": "\ud83d\ude00 \udbff\udfff" }"#);
    assert_eq!(r.name.as_deref(), Some("\u{1f600} \u{10ffff}"));
}

/// The base of the two tests below: no code colours of its own, and one role left to the
/// terminal.
fn bare() -> Theme {
    Theme { syntax: None, dim: Color::DEFAULT, ..Theme::NIGHT }
}

fn assert_paints_alike(got: &Theme, want: &Theme) {
    for role in [ThemeRole::Field, ThemeRole::Bar] {
        assert_eq!(got.get(role), want.get(role), "{role:?}");
    }
    for kind in TokenKind::ALL {
        assert_eq!(got.syntax_color(kind), want.syntax_color(kind), "{kind:?}");
    }
    for depth in 0..12 {
        assert_eq!(got.bracket_color(depth), want.bracket_color(depth), "bracket {depth}");
    }
}

#[test]
fn a_theme_written_out_keeps_the_field_and_brackets_it_paints_with() {
    let no_list = {
        let mut theme = Theme::NIGHT;
        theme.syntax.as_mut().expect("code colours").brackets = Vec::new().into();
        theme
    };
    for theme in [Theme::NIGHT, Theme::MONO, bare(), no_list] {
        let r = read(&file::write(&theme, None));
        assert_eq!(r.problems, [""; 0]);
        assert_paints_alike(&r.theme.unwrap(), &theme);
    }
}

#[test]
fn italics_or_no_brackets_leave_the_code_colours_as_they_were() {
    for json in [r#"{ "italicComments": false }"#, r#"{ "colors": { "syntax.brackets": [] } }"#] {
        let r = file::parse(json, |_| None, Some(bare()));
        assert_eq!(r.problems, [""; 0]);
        let theme = r.theme.unwrap();
        assert!(theme.syntax.is_some());
        assert_paints_alike(&theme, &bare());
    }
}

#[test]
fn a_theme_file_picks_the_shadow_style() {
    let soft = read(r#"{ "shadows": "soft" }"#);
    assert_eq!(soft.problems, [""; 0]);
    let soft = soft.theme.unwrap();
    assert_eq!(soft.shadow_style, ShadowStyle::Soft);
    let again = read(&file::write(&soft, Some("t"))).theme.unwrap();
    assert_eq!(again.shadow_style, ShadowStyle::Soft);
    assert_eq!(read(r#"{ "shadows": "fuzzy" }"#).problems.len(), 1);
}

fn numbered() -> SyntaxColors {
    SyntaxColors::new([1, 2, 3, 4, 5, 6, 7, 8].map(Color::palette), &[])
}

#[test]
fn the_control_colour_is_the_keywords_until_a_theme_sets_it() {
    let plain = numbered();
    let p = |i| Some(Color::palette(i));
    assert_eq!(plain.of(TokenKind::Control), p(1));
    let control = SyntaxColors { control: p(9), ..plain.clone() };
    assert_eq!(control.of(TokenKind::Control), p(9));
    assert_eq!(
        Theme::NIGHT.syntax_color(TokenKind::Keyword),
        Theme::NIGHT.syntax_color(TokenKind::Control)
    );
    let red = hex(0xff0000);
    let file = read(r##"{ "base": "night-rgb", "colors": { "syntax.control": "#ff0000" } }"##);
    assert_eq!(file.problems, [""; 0]);
    let file = file.theme.unwrap();
    assert_eq!(file.syntax_color(TokenKind::Control), red);
    assert!(file::write(&file, Some("t")).contains("\"syntax.control\""));
    // jumps take the control colour, then the keyword's, until set
    assert_eq!(plain.of(TokenKind::Jump), p(1));
    assert_eq!(control.of(TokenKind::Jump), p(9));
    assert_eq!(SyntaxColors { jump: p(5), ..control }.of(TokenKind::Jump), p(5));
    assert_eq!(file.syntax_color(TokenKind::Jump), red);
    let both = read(
        r##"{ "base": "night-rgb", "colors": { "syntax.control": "#ff0000", "syntax.jump": "#00ff00" } }"##,
    );
    assert_eq!(both.problems, [""; 0]);
    assert_eq!(both.theme.unwrap().syntax_color(TokenKind::Jump), hex(0x00ff00));
}

#[test]
fn syntax_colors_fall_back_sensibly_for_the_new_kinds() {
    let c = numbered();
    let p = |i| Color::palette(i);
    assert_eq!(c.of(TokenKind::DocComment), Some(p(5)));
    assert_eq!(c.of(TokenKind::Marker), Some(p(8)));
    assert_eq!(c.of(TokenKind::Link), Some(p(2)));
    assert_eq!(c.of(TokenKind::Operator), None);
    assert_eq!(c.style(TokenKind::Link), Style::UNDERLINE);
    assert_eq!(c.style(TokenKind::Comment), Style::NONE);
    let italic = SyntaxColors { italic_comments: true, ..c.clone() };
    assert_eq!(italic.style(TokenKind::Comment), Style::ITALIC);
    assert_eq!([0, 1, 2, 3, 4].map(|d| c.bracket(d)), [p(8), p(1), p(6), p(2), p(8)]);
    let own = SyntaxColors { brackets: vec![p(9), p(10)].into(), ..c.clone() };
    assert_eq!(own.bracket(2), p(9));

    let theme = Theme { syntax: Some(c), ..Theme::NIGHT };
    assert_eq!(theme.syntax_color(TokenKind::Operator), theme.text);
    assert_eq!(theme.syntax_color(TokenKind::Inserted), theme.success);
    assert_eq!(theme.syntax_color(TokenKind::Deleted), theme.danger);
}

#[test]
fn a_theme_takes_named_colours_and_falls_back_to_a_built_in_role() {
    let theme = Theme::NIGHT;
    let accent = theme.get(ThemeRole::Accent);
    assert_eq!(theme.named("badge", ThemeRole::Accent), accent);
    let mine = theme.clone().with("badge", Color::palette(201)).with("gutter", Color::palette(17));
    assert_eq!(mine.named("badge", ThemeRole::Accent), Color::palette(201));
    assert_eq!(mine.named("gutter", ThemeRole::Faint), Color::palette(17));
    assert_eq!(theme.named("badge", ThemeRole::Accent), accent);
    let solid = Theme { scrollbar: ScrollbarStyle::Solid, ..mine };
    assert_eq!(solid.named("badge", ThemeRole::Text), Color::palette(201));
}

#[test]
fn control_colours_follow_the_state() {
    let t = Theme::NIGHT_RGB;
    let of = |state| t.control(state, ThemeRole::Accent, ThemeRole::Field);
    let idle = of(WidgetState::NONE);
    assert_eq!((idle.fg, idle.bg, idle.border), (t.text, t.get(ThemeRole::Field), t.border));
    assert_eq!(of(WidgetState::FOCUSED).border, t.accent);
    assert_eq!(of(WidgetState::HOVERED).fg, t.title);
    assert_eq!(of(WidgetState::PRESSED).bg, t.accent);
    let danger = t.control(WidgetState::PRESSED, ThemeRole::Danger, ThemeRole::Field);
    assert_eq!(danger.bg, t.danger);
    // disabled wins over everything else
    let all = WidgetState::DISABLED | WidgetState::FOCUSED | WidgetState::PRESSED;
    assert_eq!(of(all).fg, t.dim);
    let chip = t.control(WidgetState::NONE, ThemeRole::Accent, ThemeRole::PanelBg);
    assert_eq!(chip.bg, t.panel_bg);
}

#[test]
fn a_capital_past_ascii_is_lowered_in_a_name() {
    let r = read(r##"{ "colors": { "syntax.É": "#010203", "text": "@syntax.é" } }"##);
    assert_eq!(r.problems, [""; 0]);
    let t = r.theme.unwrap();
    assert_eq!(t.custom.get("syntax.é"), Some(hex(0x010203)));
    assert_eq!(t.custom.get("syntax.É"), None);
    assert_eq!(t.text, hex(0x010203));
}

#[test]
fn very_vague_is_the_colours_written_here() {
    let t = Theme::default();
    assert_eq!(t, Theme::very_vague());
    assert_eq!(file::built_in("VeryVague"), Some(t.clone()));
    let roles = [
        ("border", t.border, 0x27272e),
        ("title", t.title, 0xbdbdc8),
        ("text", t.text, 0xc8c8c8),
        ("dim", t.dim, 0x686875),
        ("faint", t.faint, 0x27272e),
        ("accent", t.accent, 0xb18d8d),
        ("success", t.success, 0x819572),
        ("warning", t.warning, 0xd3b48f),
        ("danger", t.danger, 0xba7b89),
    ];
    for (name, color, want) in roles {
        assert_eq!(color, hex(want), "{name}");
    }
    assert_eq!(t.panel_bg, Color::DEFAULT);
    assert_eq!(t.field, Some(Color::DEFAULT));
    assert_eq!(t.overlay_ground(), hex(0x19191e));
    assert_eq!(t.get(ThemeRole::Bar), hex(0x1e1e22));
    assert_eq!((t.shadow, t.shadow_style), (None, ShadowStyle::Soft));
    assert_eq!(t.current_row, RowMark::Bar);

    use TokenKind as K;
    let code = [
        (K::Keyword, 0x7c90a0),
        (K::Function, 0xb18d8d),
        (K::String, 0xcdb097),
        (K::Number, 0xbf9e7c),
        (K::Comment, 0x686875),
        (K::Type, 0x9dabaf),
        (K::Property, 0xbdbdc8),
        (K::Variable, 0xaeaec2),
        (K::Constant, 0xaeaec2),
        (K::Directive, 0x7c90a0),
        (K::Escape, 0xb2c5c2),
        (K::Operator, 0x949da8),
        (K::Punctuation, 0x949da8),
        (K::DocComment, 0x7c90a0),
        (K::Marker, 0xb18d8d),
        (K::Link, 0x8f9ecb),
        (K::Tag, 0xb2c5c2),
        (K::Attribute, 0xbdbdc8),
        (K::Heading, 0x8f9ecb),
        (K::Inserted, 0x819572),
        (K::Deleted, 0xba7b89),
        (K::Control, 0xbb9dbd),
        (K::Jump, 0xba7b89),
    ];
    for (kind, want) in code {
        assert_eq!(t.syntax_color(kind), hex(want), "{}", kind.role());
    }
    let brackets = [0xba7b89, 0xb18d8d, 0xd3b48f, 0x819572, 0x8f9ecb, 0xaf9fb0, 0x7c90a0];
    for (depth, want) in (0..).zip(brackets) {
        assert_eq!(t.bracket_color(depth), hex(want), "bracket {depth}");
    }
    assert!(t.syntax.as_ref().is_some_and(|s| s.italic_comments));
    let named = [
        ("Backdrop", 0x0b0b0d),
        ("FloatBorder", 0x868686),
        ("Inactive", 0x1e1e22),
        ("Line", 0x27272e),
        ("PopupBg", 0x19191e),
        ("Search", 0x47515e),
        ("Visual", 0x343637),
    ];
    let has: Vec<_> = t.custom.iter().collect();
    assert_eq!(has, named.map(|(name, value)| (name, hex(value))));
}

#[test]
fn a_light_file_without_a_base_gets_no_dark_ground() {
    let light = r##"{ "colors": { "text": "#202124", "panel": "#fbfbfc" } }"##;
    for json in
        [light.to_owned(), light.replace("{ \"colors", "{ \"base\": \"veryvague\", \"colors")]
    {
        let r = read(&json);
        assert_eq!(r.problems, [""; 0]);
        let t = r.theme.unwrap();
        assert_eq!(t.overlay_ground(), hex(0xfbfbfc));
        assert_eq!(t.get(ThemeRole::Bar), t.faint);
        assert_eq!(t.named("PopupBg", ThemeRole::PanelBg), hex(0xfbfbfc));
        assert_eq!(t.named("FloatBorder", ThemeRole::Border), hex(0x868686));
    }
    let own = read(
        r##"{ "colors": { "panel": "#fbfbfc", "overlay": "#eeeeee", "Visual": "#dddddd" } }"##,
    );
    let t = own.theme.unwrap();
    assert_eq!(t.overlay_ground(), hex(0xeeeeee));
    assert_eq!(t.named("Visual", ThemeRole::Faint), hex(0xdddddd));
    for colors in [r##""text": "#ffffff""##, r#""panel": "none""#, r#""panel": "nonsense""#] {
        let other = read(&format!("{{ \"colors\": {{ {colors} }} }}")).theme.unwrap();
        assert_eq!(other.overlay_ground(), hex(0x19191e), "no panel of its own: {colors}");
        assert_eq!(other.get(ThemeRole::Bar), hex(0x1e1e22), "{colors}");
    }
}

#[test]
fn bars_have_the_faint_colour_until_a_theme_gives_them_their_own() {
    for theme in [Theme::NIGHT, Theme::NIGHT_RGB, Theme::MONO] {
        assert_eq!(theme.get(ThemeRole::Bar), theme.faint);
    }
    let bar = |colors: &str| {
        let r = read(&format!("{{ \"colors\": {{ {colors} }} }}"));
        assert_eq!(r.problems, [""; 0]);
        let theme = r.theme.unwrap();
        (theme.get(ThemeRole::Bar), theme.overlay_ground())
    };
    let ground = hex(0x19191e);
    assert_eq!(bar(r##""bar": "#202020""##), (hex(0x202020), ground));
    // one that says what is faint in it says it of its bars too
    assert_eq!(bar(r##""faint": "#303030""##), (hex(0x303030), ground));
    assert_eq!(bar(r##""faint": "#303030", "bar": "#202020""##), (hex(0x202020), ground));
    assert_eq!(bar(r##""faint": "#303030", "bar": "@panel""##), (Color::DEFAULT, ground));
    let named = read(r#"{ "colors": { "git.add": "@bar" } }"#).theme.unwrap();
    assert_eq!(named.custom.get("git.add"), Some(hex(0x1e1e22)));
}

#[test]
fn very_vague_written_out_reads_back() {
    let theme = Theme::very_vague();
    let r = read(&file::write(&theme, None));
    assert_eq!(r.problems, [""; 0]);
    let again = r.theme.unwrap();
    assert_paints_alike(&again, &theme);
    assert_eq!(again.overlay_ground(), theme.overlay_ground());
    assert_eq!(again.custom.get("PopupBg"), theme.custom.get("PopupBg"));
}

#[test]
fn text_on_a_fill_is_white_only_where_near_black_is_harder_to_read() {
    let (dark, light) = (Color::palette(232), Color::palette(231));
    let filled = |accent: Color| {
        let theme = Theme { accent, current_row: RowMark::Fill, ..Theme::NIGHT };
        let row = theme.row_colors(true, theme.dim);
        let pressed = theme.control(WidgetState::PRESSED, ThemeRole::Accent, ThemeRole::Field);
        assert_eq!((row.bg, pressed.bg, pressed.fg), (accent, accent, row.fg));
        row.fg
    };
    for theme in [Theme::NIGHT, Theme::NIGHT_RGB, Theme::MONO, Theme::very_vague()] {
        for fill in [theme.accent, theme.title, theme.success, theme.warning, theme.danger] {
            assert_eq!(filled(fill), dark, "{fill:?}");
        }
    }
    assert_eq!(filled(hex(0x0b63ce)), light);
    assert_eq!(filled(Color::palette(238)), light);
    // the two read alike on a grey of 0x76
    assert_eq!([0x757575, 0x787878].map(|c| filled(hex(c))), [light, dark]);
    // what these are the terminal says
    assert_eq!([Color::DEFAULT, Color::palette(0), Color::palette(4)].map(filled), [dark; 3]);
}

#[test]
fn faint_words_are_lifted_until_they_can_be_read_and_stay_fainter_than_dim_ones() {
    let paper = Theme {
        faint: hex(0xd6d8dc),
        dim: hex(0x62666d),
        panel_bg: hex(0xfbfbfc),
        ..Theme::NIGHT_RGB
    };
    let vague = Theme::very_vague();
    assert!(vague.panel_bg.is_default());
    for theme in [Theme::NIGHT, Theme::NIGHT_RGB, Theme::MONO, vague, paper] {
        let ground = match theme.panel_bg {
            Color::DEFAULT => theme.overlay_ground(),
            panel => panel,
        };
        let ink = theme.faint_ink();
        let [faint, lifted, dim] = [theme.faint, ink, theme.dim].map(|c| c.contrast(ground));
        assert!(faint < 1.5 && (2.2..2.6).contains(&lifted) && dim > 3.0, "{faint} {lifted} {dim}");
        assert_eq!(ink.is_rgb(), theme.faint.is_rgb());
    }
    let clear = Theme { faint: Color::palette(245), ..Theme::NIGHT };
    assert_eq!(clear.faint_ink(), clear.faint);
    // no further than the dim colour, and not from or toward the terminal's own
    let dark = Theme { dim: Color::palette(237), ..Theme::NIGHT };
    assert_eq!(dark.faint_ink(), dark.dim);
    let unknown = Theme { dim: Color::DEFAULT, ..Theme::NIGHT };
    assert_eq!(unknown.faint_ink(), unknown.faint);
}
