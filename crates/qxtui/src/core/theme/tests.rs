use super::file::{self, Parsed};
use super::*;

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
fn mistakes_are_reported_and_skipped() {
    let r = read(
        r##"{ "base": "nope", "colors": { "acent": "#ffffff", "text": "blue", "title": "@nothing" }, "extra": 1 }"##,
    );
    for part in ["did you mean \"accent\"", "\"text\"", "@nothing", "nope", "\"extra\""] {
        assert!(r.problems.iter().any(|p| p.contains(part)), "{part}: {:?}", r.problems);
    }
    assert_eq!(r.theme.unwrap().text, Theme::NIGHT_RGB.text);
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
