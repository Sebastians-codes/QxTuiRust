use super::{Edit, LineEdit};
use crate::terminal::keys::{Key, KeyEvent};

const WIDTH: i32 = 28;

fn key(field: &mut LineEdit, key: Key) -> Edit {
    field.key(&KeyEvent::of(key), WIDTH)
}

fn shifted(field: &mut LineEdit, key: Key) -> Edit {
    field.key(&KeyEvent { shift: true, ..KeyEvent::of(key) }, WIDTH)
}

fn control(field: &mut LineEdit, key: Key) -> Edit {
    field.key(&KeyEvent { ctrl: true, ..KeyEvent::of(key) }, WIDTH)
}

/// Typed as a terminal sends it: a blank is its own key.
fn typed(field: &mut LineEdit, text: &str) {
    for c in text.chars() {
        let event = match c {
            ' ' => KeyEvent::of(Key::Space),
            c => KeyEvent::of_char(c),
        };
        field.key(&event, WIDTH);
    }
}

fn undo(field: &mut LineEdit) {
    field.key(&KeyEvent::of_char('\x1a'), WIDTH);
}

fn redo(field: &mut LineEdit) {
    field.key(&KeyEvent::of_char('\x19'), WIDTH);
}

#[test]
fn typing_and_backspace() {
    let mut field = LineEdit::new("");
    typed(&mut field, "hello");
    assert_eq!(field.text(), "hello");
    assert_eq!(key(&mut field, Key::Backspace), Edit::Changed);
    assert_eq!(field.text(), "hell");
}

#[test]
fn arrows_move_the_cursor_and_typing_lands_there() {
    let mut field = LineEdit::new("ac");
    key(&mut field, Key::Left);
    typed(&mut field, "b");
    assert_eq!((field.text(), field.cursor()), ("abc", 2));
}

#[test]
fn enter_submits_and_shift_enter_breaks_the_line() {
    let mut field = LineEdit::new("a");
    field.newline_on_shift_enter = true;
    assert_eq!(shifted(&mut field, Key::Enter), Edit::Changed);
    typed(&mut field, "b");
    assert_eq!(key(&mut field, Key::Enter), Edit::Submit);
    assert_eq!(field.text(), "a\nb");
}

#[test]
fn up_and_down_walk_the_rows_at_the_same_column() {
    let mut field = LineEdit::new("one\ntwo\nlong line wraps");
    field.multiline = true;
    assert_eq!(field.rows(10).len(), 4);
    assert_eq!(field.scroll_rows(10, 3).1, 1);
    field.key(&KeyEvent::of(Key::Up), 10);
    field.key(&KeyEvent::of_char('X'), 10);
    assert_eq!(field.text(), "one\ntwo\nlong Xline wraps");
}

#[test]
fn long_text_scrolls_around_the_cursor() {
    let mut field = LineEdit::new("");
    typed(&mut field, "012345678901234567890123456789");
    assert_eq!(field.cursor(), 30);
    assert_eq!(field.scroll_to_cursor(18), 13);
}

#[test]
fn a_field_that_was_too_narrow_shows_all_its_text_once_there_is_room() {
    let mut field = LineEdit::new("co");
    assert_eq!(field.scroll_to_cursor(1), 2);
    assert_eq!(field.scroll_to_cursor(40), 0);
    // as far back as the room allows, the last cell kept for the cursor
    let mut field = LineEdit::new("0123456789");
    assert_eq!(field.scroll_to_cursor(3), 8);
    assert_eq!(field.scroll_to_cursor(6), 5);
    // the cursor in the middle, the text whole
    field.select(4, 0);
    assert_eq!(field.scroll_to_cursor(2), 4);
    assert_eq!(field.scroll_to_cursor(11), 0);
}

#[test]
fn deleting_at_the_end_of_a_long_text_brings_back_what_is_before_it() {
    let mut field = LineEdit::new("0123456789");
    assert_eq!(field.scroll_to_cursor(5), 6);
    key(&mut field, Key::Backspace);
    assert_eq!(field.scroll_to_cursor(5), 5);
    for _ in 0..5 {
        key(&mut field, Key::Backspace);
    }
    assert_eq!(field.text(), "0123");
    assert_eq!(field.scroll_to_cursor(5), 0);
    // a wide character is not cut to show more
    let mut field = LineEdit::new("a日本語");
    assert_eq!(field.scroll_to_cursor(5), "a日".len());
    key(&mut field, Key::Backspace);
    assert_eq!(field.scroll_to_cursor(5), "a".len());
}

#[test]
fn backspace_removes_a_whole_character_even_an_emoji_or_a_flag() {
    let mut field = LineEdit::new("");
    typed(&mut field, "a👍🇸🇪é");
    assert_eq!(field.text(), "a👍🇸🇪é");
    for left in ["a👍🇸🇪", "a👍", "a"] {
        key(&mut field, Key::Backspace);
        assert_eq!(field.text(), left);
    }
}

#[test]
fn a_character_of_several_code_points_is_one_step_and_one_backspace() {
    let parts = ["❤\u{FE0F}", "👨\u{200D}👩\u{200D}👧", "👍🏽", "1\u{FE0F}\u{20E3}", "e\u{301}"];
    let mut field = LineEdit::new(parts.concat());
    for part in parts.iter().rev() {
        let at = field.cursor();
        key(&mut field, Key::Left);
        assert_eq!(field.cursor(), at - part.len(), "{part:?}");
        assert_eq!(
            field.columns(0..at) - field.columns(0..field.cursor()),
            match *part {
                "e\u{301}" => 1,
                _ => 2,
            }
        );
    }
    key(&mut field, Key::End);
    for left in (0..parts.len()).rev() {
        key(&mut field, Key::Backspace);
        assert_eq!(field.text(), parts[..left].concat());
    }
}

#[test]
fn the_cursor_steps_over_wide_characters_and_typing_lands_between_them() {
    let mut field = LineEdit::new("日本👍");
    key(&mut field, Key::Left);
    assert_eq!(field.cursor(), "日本".len());
    key(&mut field, Key::Left);
    assert_eq!(field.cursor(), "日".len());
    typed(&mut field, "x");
    assert_eq!(field.text(), "日x本👍");
}

#[test]
fn shift_selects_typing_replaces_and_plain_arrows_collapse() {
    let mut field = LineEdit::new("hello world");
    for _ in 0..5 {
        shifted(&mut field, Key::Left);
    }
    assert_eq!(field.selected_text(), Some("world"));
    typed(&mut field, "you");
    assert_eq!(field.text(), "hello you");
    assert_eq!(field.selection(), None);

    shifted(&mut field, Key::Left);
    key(&mut field, Key::Left);
    assert_eq!((field.selection(), field.cursor()), (None, 8));
}

#[test]
fn undo_and_redo_step_through_edits_a_typed_run_at_a_time() {
    let mut field = LineEdit::new("");
    typed(&mut field, "abc");
    key(&mut field, Key::Backspace);
    assert_eq!(field.text(), "ab");
    undo(&mut field);
    assert_eq!(field.text(), "abc");
    undo(&mut field);
    assert_eq!(field.text(), "");
    redo(&mut field);
    assert_eq!(field.text(), "abc");
    redo(&mut field);
    assert_eq!(field.text(), "ab");
}

#[test]
fn ctrl_left_jumps_a_word_and_a_double_click_selects_one() {
    let mut field = LineEdit::new("alpha beta gamma");
    control(&mut field, Key::Left);
    assert_eq!(field.cursor(), 11);
    control(&mut field, Key::Left);
    assert_eq!(field.cursor(), 6);

    let at = field.index_at(1, 0, WIDTH);
    assert!(field.select_word(at));
    assert_eq!(field.selected_text(), Some("alpha"));
}

#[test]
fn several_lines_wrap_at_words_not_inside_them() {
    let mut field = LineEdit::new("aaaa bbbb cccc");
    field.multiline = true;
    let rows = field.rows(10).to_vec();
    assert_eq!(rows.len(), 2);
    assert_eq!(&field.text()[rows[0].clone()], "aaaa bbbb ");
    assert_eq!(&field.text()[rows[1].clone()], "cccc");
}

#[test]
fn a_one_line_field_turns_newlines_into_blanks_and_several_keep_them() {
    let mut line = LineEdit::new("");
    line.insert("one\r\ntwo\tthree\n");
    assert_eq!(line.text(), "one two three");

    let mut several = LineEdit::new("");
    several.multiline = true;
    several.insert("one\r\ntwo");
    assert_eq!(several.text(), "one\ntwo");
}

#[test]
fn a_masked_field_neither_copies_nor_cuts() {
    let mut field = LineEdit::new("secret");
    field.mask = Some('•');
    field.select_all();
    assert_eq!(field.selected_text(), None);
    assert_eq!(field.key(&KeyEvent::of_char('\x18'), WIDTH), Edit::Ignored);
    assert_eq!(field.text(), "secret");
}

#[test]
fn a_wide_character_over_a_selection_is_one_undo_step() {
    let mut field = LineEdit::new("abc");
    field.select_all();
    let cursor = field.cursor();
    typed(&mut field, "👍");
    undo(&mut field);
    assert_eq!(field.text(), "abc");
    assert_eq!((field.cursor(), field.selection()), (cursor, None));
}

#[test]
fn any_width_scrolls_without_overflow() {
    let mut field = LineEdit::new("abcdef");
    assert_eq!(field.scroll_to_cursor(2), 5);
    assert_eq!(field.scroll_to_cursor(i32::MAX), 0);
    assert_eq!(field.scroll_to_cursor(i32::MIN), 6);
}

#[test]
fn replacing_the_whole_text_is_an_edit_undo_takes_back() {
    let mut field = LineEdit::new("");
    typed(&mut field, "src/ma");
    assert_eq!(field.replace_all("src/main.rs"), Edit::Changed);
    assert_eq!((field.text(), field.cursor(), field.selection()), ("src/main.rs", 11, None));
    undo(&mut field);
    assert_eq!(field.text(), "src/ma");
    redo(&mut field);
    assert_eq!(field.text(), "src/main.rs");
    // typing after it is a step of its own
    typed(&mut field, "!");
    undo(&mut field);
    assert_eq!(field.text(), "src/main.rs");
}

#[test]
fn cutting_takes_the_selection_and_nothing_from_a_masked_field() {
    let mut field = LineEdit::new("hello world");
    assert_eq!(field.cut(), Edit::Ignored);
    field.select(0, 6);
    assert_eq!(field.cut(), Edit::Cut("hello ".into()));
    assert_eq!((field.text(), field.cursor()), ("world", 0));
    undo(&mut field);
    assert_eq!(field.text(), "hello world");
    field.mask = Some('*');
    field.select_all();
    assert_eq!(field.cut(), Edit::Ignored);
    assert_eq!(field.text(), "hello world");
}

/// Wrapping one character at a time, for ASCII and characters a column or two wide.
fn wrapped(text: &str, width: usize) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let (mut start, mut columns, mut blank) = (0, 0, None);
    for (at, c) in text.char_indices() {
        if c == '\n' {
            rows.push(start..at);
            (start, columns, blank) = (at + 1, 0, None);
            continue;
        }
        let wide = |s: &str| s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum::<usize>();
        let w = wide(&text[at..at + c.len_utf8()]);
        if columns + w > width && at > start {
            let cut = match blank {
                Some(blank) if blank > start && c != ' ' => blank,
                _ => at,
            };
            rows.push(start..cut);
            (start, columns, blank) = (cut, wide(&text[cut..at]), None);
        }
        columns += w;
        if c == ' ' {
            blank = Some(at + 1);
        }
    }
    rows.push(start..text.len());
    rows
}

#[test]
fn long_texts_wrap_as_they_would_a_character_at_a_time() {
    let pieces =
        ["a", "word ", "a-much-longer-run-of-letters", " ", "  ", "中", "\n", "plain text "];
    let mut seed = 7u32;
    for round in 0..3000 {
        let mut text = String::new();
        for _ in 0..round % 23 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            text.push_str(pieces[(seed >> 16) as usize % pieces.len()]);
        }
        let width = 2 + (seed >> 8) % 60;
        let mut field = LineEdit::new(text.as_str());
        let expected = wrapped(&text, width as usize);
        assert_eq!(field.rows(width as i32), expected, "{text:?} at {width}");
    }
}

#[test]
fn the_cursor_steps_over_a_flag_spelled_with_tags() {
    let wales = "\u{1F3F4}\u{E0067}\u{E0062}\u{E0077}\u{E006C}\u{E0073}\u{E007F}";
    let mut line = LineEdit::new(format!("a{wales}b"));
    let after = 1 + wales.len();
    assert_eq!((line.next(0), line.next(1)), (1, after));
    line.move_to(after, false);
    assert_eq!(line.columns(0..line.cursor()), 3);
}
