use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::{TextEvent, TextField};
use crate::anim::Clock;
use crate::core::theme::ThemeRole;
use crate::core::{App, ContextMenu, Id, MenuItem, OverlaySettings, Styled, Ui, View, Widget};
use crate::terminal::keys::{Key, KeyEvent};
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::{Backdrop, Canvas, Container, Modal, Suggestion};
use crate::{Color, Point};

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
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let field = ui.root(field);
        ui.on(field, Some);
        ui.focus(field);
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

impl Desk {
    fn key(&mut self, key: KeyEvent) {
        self.ui.dispatch_key(&mut self.app, &key);
        self.frame();
    }

    fn mouse(&mut self, kind: MouseKind, x: i32) {
        let event = MouseEvent {
            x,
            y: 0,
            button: 0,
            kind,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.frame();
    }

    /// Has the clipboard keep what is copied in the list given back, and paste `text`.
    fn clipboard(&mut self, text: &'static str) -> Rc<RefCell<Vec<String>>> {
        let copied = Rc::new(RefCell::new(Vec::new()));
        let into = copied.clone();
        self.ui.set_clipboard(
            move |text| into.borrow_mut().push(text.to_owned()),
            move || Some(text.to_owned()),
        );
        copied
    }

    fn focused(&self) -> bool {
        self.ui.focused().is_some()
    }
}

#[test]
fn enter_keeps_the_keyboard_only_when_asked() {
    for keep in [false, true] {
        let mut field = TextField::new();
        field.keep_focus_on_submit = keep;
        let mut desk = Desk::new(field, 20, 1);
        desk.key(KeyEvent::of_char('a'));
        desk.key(KeyEvent::of(Key::Enter));
        assert_eq!(desk.focused(), keep);
        assert_eq!(desk.app.told.last(), Some(&TextEvent::Submitted("a".to_owned())));
    }
}

#[test]
fn a_field_without_the_keyboard_takes_no_keys() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    desk.ui.blur();
    let field = desk.field;
    let key = KeyEvent::of_char('a');
    let used = desk.ui.with(&mut desk.app, field, |view, cx| view.handle_key(cx, &key));
    assert_eq!(used, Some(false));
    assert_eq!(desk.view().text(), "");
}

#[test]
fn a_drag_selects_and_ctrl_c_copies_it() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    let copied = desk.clipboard("");
    desk.view().set_text("hello world");
    desk.mouse(MouseKind::Press, 1);
    desk.mouse(MouseKind::Motion, 6);
    desk.mouse(MouseKind::Release, 6);
    desk.key(KeyEvent::of_char('\u{3}'));
    assert_eq!(*copied.borrow(), ["hello"]);
}

#[test]
fn wide_characters_are_copied_and_pasted_whole() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    let copied = desk.clipboard("");
    desk.view().set_text("日本 語");
    // from the first cell of 日 to past 本, two columns each
    desk.mouse(MouseKind::Press, 1);
    desk.mouse(MouseKind::Motion, 5);
    desk.mouse(MouseKind::Release, 5);
    desk.key(KeyEvent::of_char('\u{3}'));
    assert_eq!(*copied.borrow(), ["日本"]);
    assert!(desk.ui.paste_into_focused(&mut desk.app, "한글"));
    assert_eq!(desk.view().text(), "한글 語");
}

#[test]
fn a_double_click_selects_a_word_and_ctrl_x_cuts_it() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    let copied = desk.clipboard("");
    desk.view().set_text("hello world");
    for _ in 0..2 {
        desk.mouse(MouseKind::Press, 8);
        desk.mouse(MouseKind::Release, 8);
    }
    desk.key(KeyEvent::of_char('\u{18}'));
    assert_eq!(*copied.borrow(), ["world"]);
    assert_eq!(desk.view().text(), "hello ");
}

#[test]
fn ctrl_v_puts_in_what_the_clipboard_holds() {
    for key in ['\u{16}', 'v'] {
        let mut desk = Desk::new(TextField::new(), 20, 1);
        desk.clipboard("pasted");
        desk.key(KeyEvent::of_char('a'));
        desk.key(KeyEvent { ctrl: key == 'v', ..KeyEvent::of_char(key) });
        assert_eq!(desk.view().text(), "apasted");
    }
}

#[test]
fn the_caret_of_a_focused_field_blinks_every_half_second_and_a_typed_key_shows_it() {
    let mut desk = Desk::new(TextField::new(), 10, 1);
    let lit = |desk: &Desk| desk.ui.screen().get(1, 0).unwrap().bg;
    let on = lit(&desk);
    let after = |desk: &mut Desk, ms| {
        desk.ui.clock_mut().advance(Duration::from_millis(ms));
        desk.frame();
        lit(desk)
    };
    assert_eq!(after(&mut desk, 499), on);
    let off = after(&mut desk, 1);
    assert_ne!(off, on);
    assert_eq!(after(&mut desk, 500), on);
    assert_eq!(after(&mut desk, 500), off);
    // typed in the dark half: the caret, a cell further on, is lit
    assert_eq!(after(&mut desk, 500), on);
    assert_eq!(after(&mut desk, 500), off);
    desk.press(&typed("x"));
    desk.frame();
    assert_eq!(desk.ui.screen().get(2, 0).unwrap().bg, on);
}

#[test]
fn a_field_that_lost_the_keyboard_ends_its_timer() {
    let mut desk = Desk::new(TextField::new(), 10, 1);
    assert!(desk.ui.next_deadline().is_some());
    desk.ui.blur();
    desk.frame();
    desk.ui.clock_mut().advance(Duration::from_millis(500));
    desk.frame();
    assert!(desk.ui.next_deadline().is_none());
}

#[test]
fn a_selection_made_in_code_shows_the_caret_and_an_edit_of_nothing_does_not() {
    let mut desk = Desk::new(TextField::new(), 10, 1);
    let lit = |desk: &Desk| desk.ui.screen().get(1, 0).unwrap().bg;
    let on = lit(&desk);
    desk.ui.clock_mut().advance(Duration::from_millis(500));
    desk.frame();
    let off = lit(&desk);
    assert_ne!(off, on);
    desk.press(&[KeyEvent::of(Key::Backspace)]);
    assert!(!desk.view().select_all());
    desk.frame();
    assert_eq!(lit(&desk), off);
    desk.view().select(0, 0);
    desk.frame();
    assert_eq!(lit(&desk), on);
}

#[test]
fn a_held_button_selects_no_further_once_the_focus_is_gone() {
    let mut desk = Desk::new(TextField::new(), 20, 1);
    desk.view().set_text("two lines");
    desk.frame();
    desk.mouse(MouseKind::Press, 2);
    desk.ui.blur();
    desk.frame();
    desk.ui.focus(desk.field);
    desk.frame();
    desk.mouse(MouseKind::Motion, 6);
    assert_eq!(desk.view().selected_text(), None);
}

const WORDS: [&str; 4] = ["apple", "apricot", "banana", "applesauce"];

fn completing() -> Desk {
    let field = TextField::new().suggest(|_: &Mine, text| {
        let fits = WORDS.iter().filter(|w| w.starts_with(text) && **w != text);
        fits.map(|&word| word.into()).collect()
    });
    Desk::in_a_column(field)
}

impl Desk {
    /// A field one row high at the top of a 30 by 10 screen.
    fn in_a_column(field: TextField) -> Self {
        let mut ui = Ui::new(30, 10);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::column());
        let field = ui.add(root, field.height(1));
        ui.on(field, Some);
        ui.focus(field);
        let mut desk = Self { app: Mine::default(), ui, field };
        desk.frame();
        desk
    }
}

impl Desk {
    fn types(&mut self, text: &str) {
        text.chars().for_each(|c| self.key(KeyEvent::of_char(c)));
    }

    fn pointer(&mut self, kind: MouseKind, button: u8, x: i32, y: i32) {
        self.undrawn(kind, button, x, y);
        self.frame();
    }

    /// An event with no frame after it.
    fn undrawn(&mut self, kind: MouseKind, button: u8, x: i32, y: i32) {
        let event = MouseEvent {
            x,
            y,
            button: button.into(),
            kind,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        self.ui.dispatch_mouse(&mut self.app, &event);
    }

    fn click(&mut self, button: u8, x: i32, y: i32) {
        self.pointer(MouseKind::Press, button, x, y);
        self.pointer(MouseKind::Release, button, x, y);
    }

    fn offered(&mut self) -> Vec<String> {
        self.view().suggestions().iter().map(|s| s.text.clone()).collect()
    }

    fn submitted(&self) -> Vec<&str> {
        let submitted = self.app.told.iter().filter_map(|event| match event {
            TextEvent::Submitted(text) => Some(text.as_str()),
            TextEvent::Changed(_) => None,
        });
        submitted.collect()
    }
}

#[test]
fn typing_shows_matches_under_the_field() {
    let mut desk = completing();
    desk.types("ap");
    assert_eq!(desk.offered(), ["apple", "apricot", "applesauce"]);
    assert!(desk.row(1).contains("apple"), "{:?}", desk.row(1));
    assert!(desk.row(2).contains("apricot"), "{:?}", desk.row(2));
}

#[test]
fn down_and_tab_complete_and_ask_again_then_enter_submits() {
    let mut desk = completing();
    desk.types("ap");
    desk.key(KeyEvent::of(Key::Down));
    desk.key(KeyEvent::of(Key::Tab));
    assert_eq!(desk.view().text(), "apple");
    assert_eq!(desk.offered(), ["applesauce"]);
    assert_eq!(desk.ui.focused(), Some(desk.field.into()));
    desk.key(KeyEvent::of(Key::Enter));
    assert_eq!(desk.submitted(), ["apple"]);
}

#[test]
fn enter_on_a_highlighted_suggestion_submits_it() {
    let mut desk = completing();
    desk.types("ap");
    desk.key(KeyEvent::of(Key::Down));
    desk.key(KeyEvent::of(Key::Down));
    desk.key(KeyEvent::of(Key::Enter));
    assert_eq!(desk.submitted(), ["apricot"]);
    assert!(desk.offered().is_empty());
}

#[test]
fn escape_closes_the_list() {
    let mut desk = completing();
    desk.types("ap");
    desk.key(KeyEvent::of(Key::Escape));
    assert!(desk.offered().is_empty());
    assert_eq!(desk.view().text(), "ap");
    assert_eq!(desk.row(1).trim(), "");
}

#[test]
fn clicking_a_suggestion_picks_and_submits() {
    let mut desk = completing();
    desk.types("ap");
    desk.click(0, 2, 2);
    assert_eq!(desk.submitted(), ["apricot"]);
    assert_eq!(desk.view().text(), "apricot");
}

#[test]
fn the_list_goes_with_the_focus_and_comes_back_with_it() {
    let mut desk = completing();
    desk.types("ap");
    desk.ui.blur();
    desk.frame();
    assert_eq!(desk.row(1).trim(), "");
    desk.ui.focus(desk.field);
    desk.frame();
    assert!(desk.row(1).contains("apple"), "{:?}", desk.row(1));
}

#[test]
fn the_right_click_menu_cuts_copies_pastes_and_selects_all() {
    let mut desk = Desk::in_a_column(TextField::new());
    let clipboard = Rc::new(RefCell::new(String::new()));
    let (write, read) = (clipboard.clone(), clipboard.clone());
    desk.ui.set_clipboard(
        move |text| *write.borrow_mut() = text.to_owned(),
        move || Some(read.borrow().clone()),
    );
    desk.view().set_text("hello");
    desk.frame();
    let pick = |desk: &mut Desk, downs: usize| {
        desk.click(2, 3, 0);
        (0..downs).for_each(|_| desk.key(KeyEvent::of(Key::Down)));
        desk.key(KeyEvent::of(Key::Enter));
        assert!((0..10).all(|y| !desk.row(y).contains("paste")));
    };
    // nothing selected: cut and copy are passed over, so the menu starts at paste
    pick(&mut desk, 1);
    assert_eq!(desk.view().selection(), Some(0..5));
    pick(&mut desk, 1);
    assert_eq!(*clipboard.borrow(), "hello");
    assert_eq!(desk.view().text(), "hello");
    pick(&mut desk, 0);
    assert_eq!(desk.view().text(), "");
    pick(&mut desk, 0);
    assert_eq!(desk.view().text(), "hello");
    let changed = |text: &str| TextEvent::Changed(text.to_owned());
    assert_eq!(desk.app.told, [changed(""), changed("hello")]);
}

#[test]
fn a_masked_field_offers_no_cut_or_copy() {
    let mut desk = Desk::in_a_column(TextField::new().mask('•'));
    desk.view().set_text("secret");
    desk.view().select_all();
    desk.frame();
    desk.click(2, 3, 0);
    let shown = (0..10).map(|y| desk.row(y)).collect::<String>();
    assert!(shown.contains("cut"), "{shown}");
    desk.key(KeyEvent::of(Key::Enter));
    // the first row that can be picked is paste
    assert_eq!(desk.view().text(), "secret");
}

#[test]
fn a_field_that_returns_has_its_list_with_it() {
    let offer = |_: &Mine, text: &str| vec![Suggestion::from(format!("{text}ple"))];
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    desk.types("ap");
    desk.key(KeyEvent::of(Key::Down));
    let (field, root) = (desk.field, desk.ui.parent(desk.field).expect("a column"));
    desk.ui.detach(field);
    desk.frame();
    desk.ui.attach(root, field);
    desk.ui.focus(field);
    desk.frame();
    assert!((0..30).any(|x| desk.ui.screen().get(x, 1).is_some_and(|cell| cell.ch() == 'p')));
    desk.key(KeyEvent::of(Key::Enter));
    assert_eq!(desk.submitted(), ["apple"]);
}

#[test]
fn suggestions_are_asked_of_the_app_as_it_is() {
    let kept = |app: &Mine, text: &str| vec![Suggestion::from(format!("{text}{}", app.told.len()))];
    let mut desk = Desk::in_a_column(TextField::new().suggest(kept));
    desk.types("ab");
    // the app has heard of both letters but the last when it is asked
    assert_eq!(desk.offered(), ["ab1"]);
}

#[test]
fn a_press_on_the_part_of_the_list_past_the_screen_is_not_the_list_s() {
    let offer = |_: &Mine, _: &str| ["ab", "ac", "ad", "ae"].map(Suggestion::from).to_vec();
    let mut desk = Desk::new(TextField::new().suggest(offer), 20, 2);
    desk.types("a");
    assert_eq!(desk.offered(), ["ab", "ac", "ad", "ae"]);
    // four rows with no room below or above lie over the field, the third and fourth past
    // the screen
    desk.click(0, 2, 2);
    assert_eq!(desk.submitted(), Vec::<&str>::new());
}

#[test]
fn a_list_over_its_field_takes_a_second_click_only_once_drawn() {
    let offer = |_: &Mine, _: &str| ["ab", "ac", "ad", "ae"].map(Suggestion::from).to_vec();
    let mut desk = Desk::new(TextField::new().suggest(offer), 20, 2);
    for kind in [MouseKind::Press, MouseKind::Release, MouseKind::Press, MouseKind::Release] {
        desk.undrawn(kind, 0, 2, 1);
    }
    assert_eq!(desk.submitted(), Vec::<&str>::new());
    desk.frame();
    desk.click(0, 2, 1);
    assert_eq!(desk.submitted(), ["ac"]);
}

#[test]
fn a_double_click_selects_a_word_under_a_list_not_yet_drawn() {
    let offer = |_: &Mine, _: &str| vec![Suggestion::from("ab")];
    let mut field = TextField::new().suggest(offer);
    field.set_text("one two");
    let mut desk = Desk::new(field, 20, 2);
    for kind in [MouseKind::Press, MouseKind::Release, MouseKind::Press, MouseKind::Release] {
        desk.undrawn(kind, 0, 7, 1);
    }
    assert_eq!(desk.view().selected_text(), Some("two"));
}

#[test]
fn a_list_opens_again_scrolled_as_it_was_left() {
    let offer = |_: &Mine, _: &str| (0..12).map(|i| Suggestion::from(format!("s{i}"))).collect();
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    let parent = desk.ui.parent(desk.field).unwrap();
    let other = desk.ui.add(parent, TextField::new().height(1));
    desk.types("s");
    for (key, times) in [(Key::Down, 9), (Key::Up, 3)] {
        for _ in 0..times {
            desk.key(KeyEvent::of(key));
        }
    }
    let listed = |desk: &Desk| (0..10).map(|y| desk.row(y)).collect::<Vec<_>>();
    let before = listed(&desk);
    assert!(before.iter().any(|row| row.contains("s2")), "{before:?}");

    desk.ui.focus(other);
    desk.frame();
    desk.ui.focus(desk.field);
    desk.frame();

    assert_eq!(listed(&desk), before);
}

#[test]
fn a_list_goes_at_once_with_its_field_where_overlays_fold_shut() {
    let offer = |_: &Mine, _: &str| vec![Suggestion::from("apple")];
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    desk.ui.set_overlay_settings(OverlaySettings { animate: true, ..desk.ui.overlay_settings() });
    desk.types("a");
    desk.ui.clock_mut().advance(Duration::from_secs(1));
    desk.frame();
    assert!(desk.row(1).contains("apple"));

    desk.ui.remove(desk.field);
    desk.frame();

    assert!((0..10).all(|y| desk.row(y).trim().is_empty()));
    assert!(!desk.ui.animating());
}

#[test]
fn a_field_moved_about_between_two_frames_has_one_list_or_none() {
    let offer = |_: &Mine, _: &str| vec![Suggestion::from("apple")];
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    desk.types("a");
    let parent = desk.ui.parent(desk.field).unwrap();
    for _ in 0..3 {
        desk.ui.detach(desk.field);
        desk.ui.attach(parent, desk.field);
    }
    desk.ui.focus(desk.field);
    desk.frame();
    assert_eq!(desk.ui.overlay_count(), 1);
    assert_eq!(desk.offered(), ["apple"]);
    desk.ui.detach(desk.field);
    desk.ui.attach(parent, desk.field);
    desk.ui.detach(desk.field);
    desk.frame();
    assert_eq!(desk.ui.overlay_count(), 0);
}

/// Says whether the pointer is over it.
struct Lit;

impl Styled for Lit {}

impl Widget<Mine> for Lit {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Mine>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::palette(if cx.hovered() { 2 } else { 1 }));
    }
}

#[test]
fn only_a_field_s_first_list_takes_the_hover() {
    let offer = |_: &Mine, _: &str| vec![Suggestion::from("apple")];
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    let root = desk.ui.parent(desk.field).unwrap();
    // the list is one row, under the field: the button is clear of it
    desk.ui.add(root, Container::column().height(1));
    desk.ui.add(root, Lit.height(1));
    desk.frame();
    let ground = |desk: &Desk| desk.ui.screen().get(1, 2).unwrap().bg;
    let plain = ground(&desk);
    desk.pointer(MouseKind::Motion, 3, 1, 2);
    let lit = ground(&desk);
    assert_eq!((plain, lit), (Color::palette(1), Color::palette(2)));
    desk.types("a");
    assert_eq!(ground(&desk), plain);
    desk.pointer(MouseKind::Motion, 3, 2, 2);
    desk.ui.detach(desk.field);
    desk.ui.attach(root, desk.field);
    desk.frame();
    desk.ui.focus(desk.field);
    desk.frame();
    // the list is back with the field
    assert_eq!(desk.ui.overlay_count(), 1);
    desk.types("p");
    // the field came back below the button, which has its row
    assert_eq!(desk.ui.screen().get(1, 1).unwrap().bg, lit);
}

#[test]
fn a_list_is_open_only_while_it_has_something_to_show() {
    let offer = |_: &Mine, text: &str| match text {
        "a" => vec![Suggestion::from("apple")],
        _ => Vec::new(),
    };
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    desk.types("a");
    assert_eq!(desk.ui.overlay_count(), 1);
    desk.types("b");
    assert_eq!(desk.ui.overlay_count(), 0);
    desk.ui.blur();
    desk.frame();
    assert_eq!(desk.ui.focused(), None);
}

#[test]
fn a_list_closes_when_the_keyboard_leaves_and_opens_when_it_is_back() {
    let offer = |_: &Mine, _: &str| vec![Suggestion::from("apple")];
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    desk.types("a");
    desk.ui.blur();
    desk.frame();
    assert_eq!((desk.ui.overlay_count(), desk.ui.focused()), (0, None));
    desk.ui.focus(desk.field);
    desk.frame();
    assert_eq!(desk.ui.overlay_count(), 1);
}

#[test]
fn a_list_that_comes_with_the_keyboard_lies_under_what_was_opened_over_its_field() {
    let offer = |_: &Mine, _: &str| vec![Suggestion::from("apple")];
    let mut desk = Desk::in_a_column(TextField::new().suggest(offer));
    desk.types("a");
    desk.ui.blur();
    desk.frame();
    let items = vec![MenuItem::new("copy", TextEvent::Changed(String::new()))];
    desk.ui.open(ContextMenu::new(items, Point::new(0, 0)));
    desk.frame();
    let menu = [desk.row(1), desk.row(2), desk.row(3)];
    // the app moves the keyboard back under the open menu
    desk.ui.focus(desk.field);
    desk.frame();
    assert_eq!(desk.ui.overlay_count(), 2);
    assert_eq!([desk.row(1), desk.row(2), desk.row(3)], menu);
}

impl Desk {
    /// A field with one thing to offer, typed into, in a window over an empty screen.
    fn in_a_window(backdrop: Backdrop) -> (Self, Id<Modal<Mine>>) {
        let mut ui: Ui<Mine> = Ui::new(40, 12);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.root(Container::column());
        let mut window = Modal::new("window").backdrop(backdrop).line("above");
        window.body_rows = 1;
        window.force_height = Some(9);
        window.offset.y = -1;
        let window = ui.open(window);
        let offer = |_: &Mine, _: &str| vec![Suggestion::from("apple")];
        let field = ui.add(window, TextField::new().suggest(offer));
        ui.on(field, Some);
        ui.focus(field);
        let mut desk = Self { app: Mine::default(), ui, field };
        desk.frame();
        desk.types("a");
        (desk, window)
    }

    /// Where `text` is first on the screen.
    fn find(&self, text: &str) -> Option<(i32, i32)> {
        (0..self.ui.screen().height()).find_map(|y| {
            let row = self.row(y);
            row.find(text).map(|at| (row[..at].chars().count() as i32, y))
        })
    }
}

#[test]
fn a_press_in_a_window_leaves_its_own_list_over_it() {
    for backdrop in [Backdrop::None, Backdrop::Dim] {
        for on_the_field in [true, false] {
            let (mut desk, _) = Desk::in_a_window(backdrop);
            let shown = desk.find("apple").unwrap();
            let (x, y) = if on_the_field {
                let field = desk.ui.rect(desk.field);
                (field.x + 3, field.y)
            } else {
                desk.find("window").unwrap()
            };

            desk.click(0, x, y);

            assert_eq!(desk.find("apple"), Some(shown), "{backdrop:?} {on_the_field}");
            desk.key(KeyEvent::of(Key::Down));
            desk.key(KeyEvent::of(Key::Enter));
            assert_eq!(desk.submitted(), ["apple"]);
        }
    }
}

#[test]
fn a_window_brought_to_the_front_takes_its_list_and_menu_along() {
    let (mut desk, window) = Desk::in_a_window(Backdrop::None);
    desk.ui.bring_to_front(window);
    desk.frame();
    assert!(desk.find("apple").is_some());

    let field = desk.ui.rect(desk.field);
    desk.click(2, field.x, field.y);
    let menu = desk.find("select all").unwrap();
    desk.ui.bring_to_front(window);
    desk.frame();
    assert_eq!(desk.find("select all"), Some(menu));
}
