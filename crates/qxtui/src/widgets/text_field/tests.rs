use super::{TextEvent, TextField};
use crate::Color;
use crate::core::theme::ThemeRole;
use crate::core::{App, Id, Ui};
use crate::terminal::keys::{Key, KeyEvent};

#[derive(Default)]
struct Mine {
    told: Vec<TextEvent>,
}

impl App for Mine {
    type Msg = TextEvent;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: TextEvent) {
        self.told.push(msg);
    }
}

struct Desk {
    app: Mine,
    ui: Ui<Mine>,
    field: Id<TextField>,
}

impl Desk {
    fn new(field: TextField, width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        let field = ui.root(field);
        ui.on(field, Some);
        let mut desk = Self { app: Mine::default(), ui, field };
        desk.frame();
        desk
    }

    fn frame(&mut self) {
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    fn view(&mut self) -> &mut TextField {
        self.ui.get_mut(self.field).unwrap()
    }

    fn row(&self, y: i32) -> String {
        let screen = self.ui.screen();
        (0..screen.width()).map(|x| screen.get(x, y).unwrap().ch()).collect()
    }
}

#[test]
fn an_empty_field_shows_its_placeholder_a_column_in() {
    let mut desk = Desk::new(TextField::new().placeholder("filter"), 10, 1);
    assert_eq!(desk.row(0), " filter   ");
    desk.view().set_text("a");
    desk.frame();
    assert_eq!(desk.row(0), " a        ");
}

#[test]
fn long_text_scrolls_to_keep_the_cursor_in_view() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    desk.view().set_text("012345678901234567890123456789");
    desk.frame();
    let row = desk.row(0);
    assert_eq!(&row[17..18], "9", "{row:?}");
    assert_eq!(&row[1..2], "3", "{row:?}");
}

#[test]
fn a_masked_field_shows_one_mask_for_each_character() {
    let mut desk = Desk::new(TextField::new().mask('•'), 10, 1);
    desk.view().set_text("pa中");
    desk.frame();
    assert_eq!(desk.row(0), " •••      ");
}

#[test]
fn a_selection_is_marked_and_a_selected_line_break_takes_a_cell() {
    let mut desk = Desk::new(TextField::new().multiline(), 10, 2);
    desk.view().set_text("ab\ncd");
    desk.view().select(2, 2);
    desk.frame();
    let accent = desk.ui.theme().get(ThemeRole::Accent);
    let marked: Vec<(i32, i32)> = (0..2)
        .flat_map(|y| (0..10).map(move |x| (x, y)))
        .filter(|&(x, y)| desk.ui.screen().get(x, y).unwrap().bg == accent)
        .collect();
    assert_eq!(marked, [(3, 0), (1, 1)]);
    assert_eq!(desk.ui.screen().get(3, 0).unwrap().fg, Color::palette(232));
}

#[test]
fn a_multiline_field_grows_with_its_text() {
    let mut field = TextField::new().multiline();
    assert_eq!(field.rows_for(12), 1);
    field.set_text("one two three");
    assert_eq!(field.rows_for(12), 2);
}

#[test]
fn text_put_in_by_call_says_so_once() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    let field = desk.field;
    desk.ui.with(&mut desk.app, field, |view, cx| view.insert_text(cx, "hi"));
    desk.ui.with(&mut desk.app, field, |view, cx| view.insert_text(cx, ""));
    desk.frame();
    assert_eq!(desk.app.told, [TextEvent::Changed("hi".to_owned())]);
    desk.view().set_text("no");
    desk.frame();
    assert_eq!(desk.app.told.len(), 1);
}

#[test]
fn typing_says_each_change_and_enter_submits() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    let field = desk.field;
    let keys = [
        KeyEvent::of_char('h'),
        KeyEvent::of(Key::Backspace),
        KeyEvent::of_char('i'),
        KeyEvent::of(Key::Enter),
    ];
    for key in keys {
        let used = desk.ui.with(&mut desk.app, field, |view, cx| view.handle_key(cx, &key));
        assert_eq!(used, Some(true));
    }
    let tab = KeyEvent::of(Key::Tab);
    let used = desk.ui.with(&mut desk.app, field, |view, cx| view.handle_key(cx, &tab));
    assert_eq!(used, Some(false));
    desk.frame();
    let changed = |text: &str| TextEvent::Changed(text.to_owned());
    assert_eq!(
        desk.app.told,
        [changed("h"), changed(""), changed("i"), TextEvent::Submitted("i".to_owned())]
    );
}

impl Desk {
    fn press(&mut self, keys: &[KeyEvent]) {
        for key in keys {
            self.ui.with(&mut self.app, self.field, |view, cx| view.handle_key(cx, key)).unwrap();
        }
    }
}

fn typed(text: &str) -> Vec<KeyEvent> {
    text.chars().map(KeyEvent::of_char).collect()
}

#[test]
fn a_letter_typed_after_an_arrow_goes_into_the_middle() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    desk.view().set_text("ac");
    desk.press(&[KeyEvent::of(Key::Left)]);
    desk.press(&typed("b"));
    let view = desk.view();
    assert_eq!((view.text(), view.cursor()), ("abc", 2));
}

#[test]
fn shift_enter_breaks_the_line_and_enter_still_submits() {
    let mut desk = Desk::new(TextField::new().newline_on_shift_enter(), 20, 2);
    let enter = KeyEvent::of(Key::Enter);
    desk.press(&typed("a"));
    desk.press(&[KeyEvent { shift: true, ..enter }]);
    desk.press(&typed("b"));
    desk.press(&[enter]);
    desk.frame();
    assert_eq!(desk.app.told.last(), Some(&TextEvent::Submitted("a\nb".to_owned())));
}

#[test]
fn a_multiline_field_shows_every_row_and_up_walks_them() {
    let field = TextField::new().multiline().newline_on_shift_enter();
    let mut desk = Desk::new(field, 12, 3);
    desk.view().set_text("one\ntwo\nlong line wraps");
    desk.frame();
    assert_eq!(desk.view().rows_for(12), 4);
    assert_eq!(desk.row(0).trim(), "two");
    assert_eq!(desk.row(2).trim(), "wraps");
    desk.press(&[KeyEvent::of(Key::Up)]);
    desk.press(&typed("X"));
    assert_eq!(desk.view().text(), "one\ntwo\nlong Xline wraps");
}

#[test]
fn a_masked_field_of_many_lines_hides_every_one() {
    let mut desk = Desk::new(TextField::new().multiline().mask('•'), 30, 6);
    let field = desk.field;
    desk.ui.with(&mut desk.app, field, |view, cx| view.insert_text(cx, "hunter2\nsecret"));
    desk.frame();
    let screen: String = (0..6).map(|y| desk.row(y)).collect();
    assert!(!screen.contains("hunter") && !screen.contains("secret"), "{screen:?}");
    assert!(screen.contains("•••••••"), "{screen:?}");
    assert_eq!(desk.view().text(), "hunter2\nsecret");
}

#[test]
fn one_line_turns_newlines_into_spaces_and_many_keep_them() {
    for (field, put, kept) in [
        (TextField::new(), "one\r\ntwo\tthree\n", "one two three"),
        (TextField::new().multiline(), "one\r\ntwo", "one\ntwo"),
    ] {
        let mut desk = Desk::new(field, 20, 4);
        let field = desk.field;
        desk.ui.with(&mut desk.app, field, |view, cx| view.insert_text(cx, put));
        assert_eq!(desk.view().text(), kept);
    }
}
