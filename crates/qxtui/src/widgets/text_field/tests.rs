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
