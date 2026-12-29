//! The cells that the widgets of xidian, Edi and QxGit paint, by the code they have: what of
//! them is a part, and what must stay as it is.

use super::*;
use crate::core::theme::ScrollbarStyle;
use crate::widgets::vscroll::{self, Scroll, Track};

const PANEL: Color = Color::rgb(28, 28, 36);
const POPUP: Color = Color::rgb(46, 46, 58);
const WELL: Color = Color::rgb(38, 38, 48);
const LIT: Color = Color::rgb(58, 58, 72);
const CARET: Color = Color::rgb(240, 240, 250);

fn accent() -> Color {
    Theme::very_vague().accent
}

fn border() -> Color {
    Theme::very_vague().border
}

fn band(c: &mut Canvas<'_>, x: i32, y: i32, w: i32, bg: Color) {
    c.text(x, y, &" ".repeat(w as usize), on(bg));
}

// ---- recognised

#[test]
fn the_push_buttons_of_a_window_are_controls() {
    for bg in [accent(), LIT] {
        let mut look = Look::pressable(12, 1);
        look.page = POPUP;
        let part = Part::Button { ground: bg, main: bg == accent() };
        look.shows(&[(part, Rect::new(0, 0, 12, 1), REST)], |c| {
            c.fill(bg);
            c.text(3, 0, "Delete", TextStyle { bold: true, ..on(bg) });
        });
    }
}

/// xidian's form: labels to the right of their column, wells, a ring of half blocks beside the
/// one with the keyboard.
fn form(c: &mut Canvas<'_>, engaged: bool) {
    c.fill(POPUP);
    for (y, label, value) in [(0, "Title", "a note"), (2, "Folder", "work"), (4, "Tags", "")] {
        let own = if y == 0 && engaged { LIT } else { WELL };
        c.text(8 - label.len() as i32, y, label, on(POPUP));
        band(c, 10, y, 24, own);
        c.text(11, y, value, on(own));
    }
    if engaged {
        c.text(17, 0, " ", on(CARET));
        c.text(9, 0, "▌", ink(accent(), POPUP));
        c.text(33, 0, "▐", ink(accent(), LIT));
    }
}

#[test]
fn the_wells_of_a_form_are_fields_with_a_caret_and_before() {
    let well = |y| Rect::new(10, y, 24, 1);
    let mut look = Look::pressable(36, 6);
    look.page = POPUP;
    let rest = |y| (Part::Field(WELL), well(y), REST);
    look.shows(&[rest(0), rest(2), rest(4)], |c| form(c, false));
    look.state = FOCUS;
    look.shows(&[(Part::Field(LIT), well(0), FOCUS), rest(2), rest(4)], |c| form(c, true));
    // and stay it when the keyboard goes elsewhere
    look.state = REST;
    look.shows(&[rest(0), rest(2), rest(4)], |c| form(c, false));
}

#[test]
fn a_completion_list_has_its_current_row_and_its_count() {
    let whole = Rect::new(0, 0, 30, 6);
    let mut look = Look::new(30, 6);
    look.outline = Some(look.rect);
    let current = (Part::Row(LIT), Rect::new(1, 2, 28, 1), CURRENT);
    look.shows(&[current], |c| {
        c.fill(PANEL);
        framed(c, whole, &BoxStyle::ROUNDED, border(), PANEL);
        for (y, name) in (1..).zip(["Read", "ReadAll", "ReadLine", "Render"]) {
            let bg = if y == 2 { LIT } else { PANEL };
            band(c, 1, y, 28, bg);
            c.text(2, y, "ƒ", ink(accent(), bg));
            c.text(4, y, name, on(bg));
            c.text(23, y, "string", on(bg));
        }
        c.text(1, 2, "▌", ink(accent(), LIT));
        c.text(22, 5, " 3/20 ", on(PANEL));
    });
}

fn menu(c: &mut Canvas<'_>, current: Option<i32>) {
    c.fill(POPUP);
    framed(c, Rect::new(0, 0, 24, 7), &BoxStyle::ROUNDED, border(), POPUP);
    for (y, label, hint) in
        [(1, "Open", "enter"), (2, "Rename", "f2"), (3, "", ""), (4, "Trash", "")]
    {
        if label.is_empty() {
            c.text(0, y, &format!("├{}┤", "─".repeat(22)), ink(border(), POPUP));
            continue;
        }
        let bg = if current == Some(y) { LIT } else { POPUP };
        band(c, 1, y, 22, bg);
        c.text(4, y, label, on(bg));
        c.text(22 - hint.len() as i32, y, hint, on(bg));
    }
}

#[test]
fn a_menu_has_its_line_and_from_the_second_row_on_the_one_under_the_pointer() {
    let mut look = Look::new(24, 7);
    look.outline = Some(look.rect);
    let line = (Part::Line(POPUP, Color::DEFAULT), Rect::new(1, 3, 22, 1), REST);
    look.at(5, 1).shows(&[line], |c| menu(c, Some(1)));
    let lit = (Part::Row(LIT), Rect::new(1, 2, 22, 1), HOVER);
    look.at(5, 2).shows(&[line, lit], |c| menu(c, Some(2)));
}

#[test]
fn the_rows_of_a_view_and_the_rule_under_its_filter() {
    let mut look = Look::pressable(40, 8);
    look.page = PANEL;
    let rule = (Part::Line(PANEL, Color::DEFAULT), Rect::new(2, 2, 36, 1), REST);
    let paint = |hot: i32| {
        move |c: &mut Canvas<'_>| {
            c.fill(PANEL);
            c.text(2, 1, "›", ink(accent(), PANEL));
            c.text(4, 1, "find a note", on(PANEL));
            c.text(2, 2, &"─".repeat(36), ink(border(), PANEL));
            for y in 3..7 {
                let bg = if y == hot { LIT } else { PANEL };
                band(c, 1, y, 37, bg);
                c.text(3, y, "Vulkan", on(bg));
                c.text(30, y, "2 days", on(bg));
            }
        }
    };
    look.at(8, 4).shows(&[rule], paint(4));
    look.at(8, 5).shows(&[rule, (Part::Row(LIT), Rect::new(1, 5, 37, 1), HOVER)], paint(5));
}

#[test]
fn a_folded_panels_rail_is_a_line() {
    let mut look = Look::pressable(1, 10);
    look.page = PANEL;
    look.shows(&[(Part::Line(PANEL, Color::DEFAULT), Rect::new(0, 1, 1, 9), REST)], |c| {
        c.fill(PANEL);
        c.text(0, 0, "›", ink(accent(), PANEL));
        (1..10).for_each(|y| _ = c.text(0, y, "│", ink(border(), PANEL)));
    });
}

#[test]
fn a_view_with_the_librarys_scrollbar_has_the_look_of_its() {
    let theme = Theme::very_vague();
    for offset in 0..=30 {
        let mut look = Look::new(30, 10);
        look.page = PANEL;
        let list = look.paint(|c| {
            c.fill(PANEL);
            c.text(1, 1, "a note", on(PANEL));
            let (bar, view) =
                (Track { top: 2, height: 8 }, Scroll { offset, visible: 10, total: 40 });
            // its cells alone, as one that paints them by hand does: the library's names itself
            let (mut cells, mut hint) = (CellBuffer::new(1, 10), None);
            let all = Rect::new(0, 0, 1, 10);
            let mut own = Canvas::new(&mut cells, all, all, &theme, &mut hint);
            let (thumb, track) = (theme.dim, theme.faint);
            vscroll::draw(&mut own, 0, bar, view, thumb, track, ScrollbarStyle::Braille, REST);
            for y in 2..10 {
                let cell = cells.get(0, y).unwrap();
                c.text(29, y, cell.ch().encode_utf8(&mut [0; 4]), ink(cell.fg, PANEL));
            }
        });
        // the same as the library's, whose own thumb goes by finer steps
        let ([track, _, thumb], Part::Scrollbar { from, .. }) = (
            &list[..],
            vscroll::smooth(8, Scroll { offset, visible: 10, total: 40 }, PANEL, PANEL),
        ) else {
            panic!("at {offset}: {list:?}")
        };
        assert_eq!((track.area, track.stands), (Rect::new(33, 4, 1, 8), Some(PANEL)));
        let top = (thumb.area.y - track.area.y) * 16 + i32::from(thumb.inset[1]);
        assert!((top - from).abs() <= 4, "at {offset}: {top} and not {from}");
        // as long at every offset, to the quarter of a row
        let quarters = thumb.area.h * 4 - i32::from(thumb.inset[1] + thumb.inset[3]) / 4;
        assert_eq!(quarters, 8, "at {offset}: {thumb:?}");
    }
}

#[test]
fn a_slim_thumb_with_no_track_is_one() {
    let mut look = Look::pressable(30, 10);
    look.page = PANEL;
    let list = look.paint(|c| {
        c.fill(PANEL);
        for y in 1..10 {
            c.text(2, y, "Program.cs", on(PANEL));
        }
        (4..7).for_each(|y| _ = c.text(29, y, "▐", ink(accent(), PANEL)));
    });
    let [thumb] = list[..] else { panic!("{list:?}") };
    assert_eq!((thumb.area, thumb.stands), (Rect::new(33, 6, 1, 3), Some(PANEL)));
}

#[test]
fn the_file_tree_has_its_thumb_and_its_current_row_and_keeps_its_guides() {
    let mut look = Look::pressable(26, 7);
    look.flags.captures_mouse = true;
    let list = look.paint(|c| {
        c.fill(PANEL);
        c.text(1, 0, "EXPLORER", on(PANEL));
        for (y, text) in
            (1..).zip(["▾ src", "│ ▸ Core", "│ • Main.cs", "│ • App.cs", "• README.md"])
        {
            let bg = if y == 3 { LIT } else { PANEL };
            band(c, 0, y, 25, bg);
            c.text(1, y, text, on(bg));
        }
        c.text(0, 3, "▎", ink(accent(), LIT));
        c.text(25, 1, "▐", ink(accent(), PANEL));
        c.text(25, 2, "▐", ink(accent(), PANEL));
    });
    let (thumb, row) = list.split_first().unwrap();
    assert_eq!((thumb.area, thumb.stands), (Rect::new(29, 3, 1, 2), Some(PANEL)));
    assert_eq!(row, look.named(&[(Part::Row(LIT), Rect::new(0, 3, 25, 1), CURRENT)]));
}

#[test]
fn the_buttons_of_the_find_bar_are_tags_where_other_things_are_beside_them() {
    let mut look = Look::pressable(44, 4);
    look.outline = Some(look.rect);
    let (replace, all) = (Rect::new(27, 2, 9, 1), Rect::new(38, 2, 5, 1));
    look.shows(&[(Part::Badge(LIT), replace, REST), (Part::Badge(LIT), all, REST)], |c| {
        c.fill(PANEL);
        framed(c, Rect::new(0, 0, 44, 4), &BoxStyle::ROUNDED, border(), PANEL);
        c.text(1, 1, " ▾ needle", on(PANEL));
        c.text(28, 1, "3 of 12", on(PANEL));
        c.text(1, 2, "   thread", on(PANEL));
        c.text(27, 2, " Replace ", on(LIT));
        c.text(38, 2, " All ", on(LIT));
    });
}

#[test]
fn the_choices_of_a_setting_are_tags_beside_its_label() {
    let mut look = Look::pressable(44, 5);
    look.page = POPUP;
    let chip = |x, w, bg| (Part::Badge(bg), Rect::new(x, 2, w, 1), REST);
    look.shows(&[chip(14, 6, accent()), chip(21, 7, LIT)], |c| {
        c.fill(POPUP);
        c.text(2, 0, "Spacing", on(POPUP));
        c.text(14, 0, "‹ wide ›  2/3", on(POPUP));
        c.text(2, 2, "Theme", on(POPUP));
        c.text(14, 2, " dark ", on(accent()));
        c.text(21, 2, " light ", on(LIT));
        c.text(2, 4, "Sounds", on(POPUP));
        c.text(14, 4, "☑ on", on(POPUP));
    });
}

#[test]
fn of_a_status_bar_only_the_mode_is_a_tag() {
    let mut look = Look::pressable(80, 1);
    look.shows(&[(Part::Badge(accent()), Rect::new(0, 0, 8, 1), REST)], |c| {
        c.fill(PANEL);
        c.text(0, 0, " NORMAL ", TextStyle { bold: true, ..on(accent()) });
        c.text(9, 0, "Main.cs ● src/Core", on(PANEL));
        c.text(40, 0, "Ln 12, Col 4  of 90  Rust  UTF-8  LF ", on(PANEL));
    });
}

// ---- left alone

/// Edi's editor: a gutter with signs, folds, a current line, guides, a search and a caret.
fn editor(c: &mut Canvas<'_>, line: i32) {
    let code = [
        "fn main() {",
        "│ let a = [1, 2];",
        "│ if a.len() > 1 {",
        "│ │ print(\"┌──┐\");",
        "│ }",
        "}",
        "",
        "// ────────────────",
        "struct Point { ⋯ }",
    ];
    c.fill(PANEL);
    for (y, text) in (0..).zip(code) {
        let bg = if y == line { LIT } else { PANEL };
        band(c, 0, y, 50, bg);
        c.text(2, y, &format!("{:>2}", y + 1), on(bg));
        c.text(6, y, text, on(bg));
    }
    c.text(4, 0, "▾", on(if line == 0 { LIT } else { PANEL }));
    c.text(4, 8, "▸", on(if line == 8 { LIT } else { PANEL }));
    c.text(0, 3, "●", on(if line == 3 { LIT } else { PANEL }));
    c.text(8, 1, "let", on(OTHER));
    c.text(9, line, " ", on(CARET));
}

#[test]
fn an_editor_stays_as_it_is_wherever_its_caret_goes() {
    let mut look = Look::pressable(50, 9);
    look.flags.captures_mouse = true;
    look.page = PANEL;
    look.state = FOCUS;
    look.stays(|c| editor(c, 2));
    for line in 0..9 {
        // a press takes the caret there, and then the pointer rests on its line
        look.acts += 1;
        look.at(20, line).stays(|c| editor(c, line));
        look.at(24, line).stays(|c| editor(c, line));
    }
    look.selects = true;
    look.stays(|c| {
        editor(c, 1);
        c.text(12, 3, "  print  ", on(accent()));
    });
}

#[test]
fn a_short_file_with_its_current_line_is_no_form() {
    let mut look = Look::pressable(40, 6);
    look.flags.captures_mouse = true;
    look.state = FOCUS;
    look.stays(|c| {
        c.text(0, 0, "  1", on(Color::DEFAULT));
        band(c, 4, 0, 36, LIT);
        c.text(4, 0, "a", on(LIT));
        c.text(5, 0, " ", on(CARET));
        c.text(0, 1, "  2", on(Color::DEFAULT));
        c.text(4, 1, "b", on(Color::DEFAULT));
    });
}

/// xidian's note: headings, a quote, a callout, code, a table, a rule, tags with half circles.
fn note(c: &mut Canvas<'_>, line: i32) {
    c.fill(PANEL);
    let text = [
        "▍ Heading",
        "a line with a [[link]] and  code  in it",
        "▌ quoted, one line of it",
        "",
        "┌───────┬───────┐",
        "│ name  │ value │",
        "├───────┼───────┤",
        "│ a     │ 1     │",
        "└───────┴───────┘",
        "────────────────",
        "let x = 1;",
        "tags: rust  term",
    ];
    for (y, text) in (0..).zip(text) {
        let bg = if y == 10 { WELL } else { PANEL };
        band(c, 3, y, 42, bg);
        c.text(4, y, text, on(bg));
    }
    c.text(4, 0, "▍", ink(accent(), PANEL));
    c.text(4, 2, "▌", ink(accent(), PANEL));
    c.text(32, 1, " code ", on(WELL));
    if line >= 0 {
        band(c, 3, line, 42, LIT);
        c.text(4, line, text[line as usize], on(LIT));
        c.text(2, line, "▸", ink(accent(), PANEL));
    }
}

#[test]
fn a_note_stays_as_it_is() {
    let mut look = Look::pressable(50, 12);
    look.page = PANEL;
    look.stays(|c| note(c, -1));
    look.state = FOCUS;
    for line in 0..12 {
        look.acts += 1;
        look.at(10, line).stays(|c| note(c, line));
    }
}

#[test]
fn graphs_of_commits_and_numbers_stay() {
    let commits = [
        "● main  Merge the branch",
        "├─╮",
        "│ ● fix the build",
        "● │ a new thing",
        "├─╯",
        "● first",
    ];
    let mut look = Look::pressable(40, 6);
    look.element = |at| at.y as u64;
    look.stays(|c| rows(c, &commits));
    let bars = ["█▏ 3 ", "███▌", "██████▉", "━━━━╸", "▁▂▃▅▇█▇▅", "⣀⣤⣶⣿⣿⣶⣤⣀"];
    Look::pressable(40, 6).stays(|c| rows(c, &bars));
    Look::pressable(24, 3).stays(|c| {
        c.fill(LIT);
        c.text(4, 1, "⡇⢸⣿⣀⣤⣶⣿⣿⣶⣤⣀⡇", on(LIT));
    });
}

#[test]
fn the_grounds_of_a_diff_stay() {
    let (added, removed) = (Color::rgb(24, 48, 30), Color::rgb(56, 26, 30));
    let mut look = Look::pressable(50, 6);
    look.page = PANEL;
    look.at(10, 2);
    look.stays(|c| {
        c.fill(PANEL);
        c.text(1, 0, "⋯ lines 1–5 · fn main() ─────────", on(PANEL));
        for (y, bg, text) in [(2, removed, "- let a = 1;"), (3, added, "+ let a = 2;")] {
            band(c, 0, y, 50, bg);
            c.text(1, y, text, on(bg));
        }
        c.text(11, 3, " 2 ", on(Color::rgb(40, 90, 50)));
        band(c, 0, 5, 50, added);
        c.text(1, 5, "+ }", on(added));
    });
}

#[test]
fn of_a_bar_of_menus_only_the_open_one_is_a_tag() {
    let open = (Part::Badge(LIT), Rect::new(6, 0, 6, 1), REST);
    let mut look = Look::pressable(60, 1);
    look.page = PANEL;
    let titles = "File  Edit  View  Help";
    look.shows(&[open], |c| {
        c.fill(PANEL);
        c.text(1, 0, titles, on(PANEL));
        c.text(6, 0, " Edit ", on(LIT));
    });
    look.stays(|c| {
        c.fill(PANEL);
        c.text(1, 0, titles, on(PANEL));
    });
}

#[test]
fn a_path_and_a_title_that_goes_on_as_a_rule_stay() {
    Look::pressable(60, 1).stays(|c| rows(c, &[" src › Core › Main.cs › fn main"]));
    Look::new(30, 8).stays(|c| {
        c.fill(PANEL);
        c.text(1, 0, "Outline ───────────────────", on(PANEL));
        c.text(1, 2, "one", on(PANEL));
    });
}
