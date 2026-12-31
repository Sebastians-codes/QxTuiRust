//! The list and the one-line question over the screen.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::anim::Clock;
use crate::core::theme::{RowMark, Theme};
use crate::core::{App, Id, OverlaySettings, Ui};
use crate::terminal::{Key, KeyEvent, KeyParser, MouseEvent, MouseKind};
use crate::widgets::{Container, Picker, PickerEvent, Prompt, PromptEvent, TextField};
use crate::{Color, Size};

type Then = Box<dyn FnOnce(&mut Ui<Shell>)>;

#[derive(Default)]
struct Shell {
    said: Vec<String>,
    /// Keys the preview takes before anyone else sees them.
    take: bool,
    previewed: u32,
    /// What `on_paste` kept, when `paste_first` asks it to try the focused input first.
    pasted: Vec<String>,
    paste_first: bool,
    /// What it does on hearing the next thing said.
    then: Option<Then>,
}

impl App for Shell {
    type Msg = String;

    fn update(&mut self, ui: &mut Ui<Self>, msg: String) {
        self.said.push(msg);
        if let Some(then) = self.then.take() {
            then(ui);
        }
    }

    fn key_preview(&mut self, _ui: &mut Ui<Self>, _key: &KeyEvent) -> bool {
        self.previewed += 1;
        self.take
    }

    fn on_paste(&mut self, ui: &mut Ui<Self>, text: &str) -> bool {
        if !self.paste_first {
            return false;
        }
        if !ui.paste_into_focused(self, text) {
            self.pasted.push(text.to_owned());
        }
        true
    }
}

struct Rig {
    app: Shell,
    ui: Ui<Shell>,
    now: Duration,
    root: Id<Container>,
}

impl Rig {
    fn new(width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_overlay_settings(OverlaySettings { animate: false, ..ui.overlay_settings() });
        let root = ui.root(Container::column());
        let mut rig = Self { app: Shell::default(), ui, now: Duration::ZERO, root };
        rig.frame();
        rig
    }

    /// As the original draws.
    fn original(width: i32, height: i32) -> Self {
        let mut rig = Self::new(width, height);
        let settings = rig.ui.overlay_settings();
        rig.ui.set_overlay_settings(OverlaySettings { original_look: true, ..settings });
        rig
    }

    fn after(&mut self, time: Duration) {
        self.now += time;
        self.ui.set_clock(Clock::Virtual(self.now));
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    fn frame(&mut self) {
        // long enough for fades and gliding boxes
        self.after(Duration::from_secs(1));
    }

    fn pick(&mut self, picker: Picker) -> Id<Picker> {
        let id = self.ui.open(picker);
        self.ui.on(id, |event: PickerEvent| Some(format!("{event:?}")));
        self.frame();
        id
    }

    fn ask(&mut self, prompt: Prompt) -> Id<Prompt> {
        let id = self.ui.open(prompt);
        self.ui.on(id, |event: PromptEvent| match event {
            PromptEvent::Changed(_) => None,
            answer => Some(format!("{answer:?}")),
        });
        self.frame();
        id
    }

    /// What a terminal would send.
    fn send(&mut self, bytes: &[u8]) {
        let mut parser = KeyParser::new();
        parser.feed(bytes, 0);
        while let Some(key) = parser.read_key() {
            self.ui.dispatch_key(&mut self.app, &key);
        }
        self.frame();
    }

    fn key(&mut self, key: KeyEvent) {
        self.ui.dispatch_key(&mut self.app, &key);
        self.frame();
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        let event = MouseEvent {
            x,
            y,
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

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, x, y);
        self.mouse(MouseKind::Release, x, y);
    }

    fn row(&self, y: i32) -> String {
        let cells = (0..self.ui.size().w).map(|x| self.ui.screen().get(x, y).expect("on screen"));
        cells.map(|cell| cell.ch()).collect()
    }

    /// Where `text` starts, by column and row.
    fn find(&self, text: &str) -> Option<(i32, i32)> {
        let Size { h, .. } = self.ui.size();
        (0..h).find_map(|y| {
            let row = self.row(y);
            let at = row.find(text)?;
            Some((row[..at].chars().count() as i32, y))
        })
    }

    fn shows(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    fn cell(&self, x: i32, y: i32) -> (char, Color, Color) {
        let cell = self.ui.screen().get(x, y).expect("on screen");
        (cell.ch(), cell.fg, cell.bg)
    }

    fn box_height(&self) -> i32 {
        let top = self.find("╭").expect("a box").1;
        self.find("╰").expect("a box").1 - top + 1
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.app.said)
    }
}

const DOWN: &[u8] = b"\x1b[B";
const ESCAPE: &[u8] = b"\x1b[27u";

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|&item| item.to_owned()).collect()
}

/// The items that hold the query, ignoring case.
fn containing(query: &str, items: &[String], out: &mut Vec<u32>) {
    let query = query.to_lowercase();
    let held = items.iter().enumerate().filter(|(_, item)| item.to_lowercase().contains(&query));
    out.extend(held.map(|(i, _)| i as u32));
}

fn searching(items: &[&str]) -> Picker {
    Picker::new("find", strings(items)).search(containing)
}

fn picked(row: usize, item: usize, query: &str) -> String {
    format!("{:?}", PickerEvent::Picked { row, item, query: query.to_owned() })
}

fn submitted(text: &str) -> String {
    format!("{:?}", PromptEvent::Submitted(text.to_owned()))
}

fn cancelled() -> String {
    format!("{:?}", PromptEvent::Cancelled)
}

// ---- picker -----------------------------------------------------------------------------

#[test]
fn enter_picks_the_row_under_the_cursor_and_esc_picks_nothing() {
    let mut rig = Rig::new(40, 12);
    let picker = rig.pick(Picker::new("pick one", strings(&["one", "two", "three"])));
    assert!(rig.shows("two"));
    rig.send(DOWN);
    rig.send(b"\r");
    assert_eq!(rig.said(), [picked(1, 1, "")]);
    assert!(!rig.ui.is_open(picker));
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.pick(Picker::new("pick one", strings(&["one", "two"])));
    rig.send(ESCAPE);
    assert_eq!(rig.ui.overlay_count(), 0);
    assert!(rig.said().is_empty());
}

#[test]
fn a_list_that_stays_open_takes_pick_after_pick_until_the_app_closes_it() {
    let mut rig = Rig::new(40, 12);
    let picker = rig.pick(Picker::new("pick", strings(&["a", "b"])).stays_open());
    rig.send(b"\r");
    rig.send(DOWN);
    rig.send(b"\r");
    assert_eq!(rig.said(), [picked(0, 0, ""), picked(1, 1, "")]);
    assert!(rig.ui.is_open(picker));
    rig.ui.close(picker);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn a_handler_of_a_pick_finds_the_list_closed_and_its_focus_wins() {
    let mut rig = Rig::new(40, 12);
    let root = rig.root;
    let [_, second] = [0, 1].map(|_| rig.ui.add(root, TextField::new()));
    rig.pick(Picker::new("pick", strings(&["a"])));
    rig.app.then = Some(Box::new(move |ui| {
        assert_eq!(ui.overlay_count(), 0);
        ui.focus(second);
    }));
    rig.send(b"\r");
    assert_eq!(rig.ui.focused(), Some(second.into()));
}

#[test]
fn keys_the_list_has_no_use_for_are_said_and_leave_it_open() {
    let mut rig = Rig::new(40, 12);
    rig.pick(Picker::new("pick", strings(&["a", "b"])).commands());
    rig.send(DOWN);
    rig.send(b"x");
    let said = PickerEvent::Key { ch: 'x', row: 1, query: String::new() };
    assert_eq!(rig.said(), [format!("{said:?}")]);
    assert_eq!(rig.ui.overlay_count(), 1);
}

#[test]
fn a_search_filters_the_lines_and_enter_picks_among_those_left() {
    let mut rig = Rig::new(40, 12);
    let picker = rig.pick(searching(&["alpha one", "beta two", "alpha three"]));
    rig.send(b"alpha");
    assert!(rig.shows("alpha one") && !rig.shows("beta two"));
    assert_eq!(rig.ui.get(picker).unwrap().shown(), [0, 2]);
    rig.send(DOWN);
    rig.send(b"\r");
    assert_eq!(rig.said(), [picked(1, 2, "alpha")]);
}

#[test]
fn ctrl_j_and_ctrl_k_move_while_letters_type() {
    let mut rig = Rig::new(40, 12);
    rig.pick(searching(&["alpha one", "beta two", "alpha three"]));
    rig.send(b"jk");
    assert!(!rig.shows("alpha one"));
    // the query emptied, down twice and up once
    rig.send(b"\x7f\x7f\x0a\x0a\x0b\r");
    assert_eq!(rig.said(), [picked(1, 1, "")]);
}

#[test]
fn the_apps_preview_takes_a_key_ahead_of_the_list() {
    let mut rig = Rig::new(40, 12);
    rig.pick(Picker::new("t", strings(&["a"])));
    rig.app.take = true;
    rig.send(b"\r");
    assert_eq!(rig.app.previewed, 1);
    assert!(rig.said().is_empty());
    rig.app.take = false;
    rig.send(b"\r");
    assert_eq!(rig.app.previewed, 2);
    assert_eq!(rig.said(), [picked(0, 0, "")]);
}

#[test]
fn a_space_joins_the_query() {
    let mut rig = Rig::new(40, 12);
    let seen = Rc::new(RefCell::new(String::new()));
    let saw = seen.clone();
    let picker = Picker::new("t", strings(&["a"])).search(move |query, _, out| {
        query.clone_into(&mut saw.borrow_mut());
        out.push(0);
    });
    rig.pick(picker);
    rig.send(b"a b");
    assert_eq!(*seen.borrow(), "a b");
}

#[test]
fn enter_with_no_match_creates_what_was_typed() {
    let mut rig = Rig::new(40, 12);
    rig.pick(searching(&["existing"]).creates());
    rig.send(b"brand-new ");
    rig.send(b"\r");
    assert_eq!(rig.said(), [format!("{:?}", PickerEvent::Created("brand-new".to_owned()))]);
}

#[test]
fn a_control_character_is_a_command_even_while_searching() {
    let mut rig = Rig::new(40, 12);
    rig.pick(searching(&["main", "feature"]).commands());
    rig.send(b"ma");
    rig.send(b"d");
    assert!(rig.said().is_empty());
    rig.send(b"\x04");
    let said = PickerEvent::Key { ch: '\x04', row: 0, query: "mad".to_owned() };
    assert_eq!(rig.said(), [format!("{said:?}")]);
}

#[test]
fn a_box_glides_to_its_size_as_the_results_change() {
    let mut rig = Rig::original(60, 40);
    let settings = rig.ui.overlay_settings();
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..settings });
    let items = (0..20).map(|i| format!("item {i}")).collect();
    rig.pick(Picker::new("pick", items).search(containing));
    assert_eq!(rig.box_height(), 20 + 3);
    for ch in ['1', '7'] {
        rig.ui.dispatch_key(&mut rig.app, &KeyEvent::of_char(ch));
    }
    rig.after(Duration::ZERO);
    rig.after(Duration::from_millis(40));
    let mid = rig.box_height();
    assert!((1 + 3 + 1..20 + 3).contains(&mid), "{mid}");
    rig.after(Duration::from_millis(400));
    assert_eq!(rig.box_height(), 1 + 3);
}

#[test]
fn ctrl_v_reads_the_apps_clipboard_into_the_query() {
    let mut rig = Rig::new(60, 12);
    rig.ui.set_clipboard(|_| {}, || Some("be\nta".to_owned()));
    let picker = rig.pick(searching(&["alpha", "beta"]));
    rig.key(KeyEvent::of_char('\x16'));
    // lines join, as the query is one
    assert_eq!(rig.ui.get(picker).unwrap().query(), "be ta");
    assert!(
        rig.ui.dispatch_paste(&mut rig.app, "!") || rig.ui.paste_into_focused(&mut rig.app, "!")
    );
    assert!(rig.ui.get(picker).unwrap().query().starts_with("be ta!"));
}

#[test]
fn a_paste_with_a_list_open_goes_to_its_query_not_the_field_behind() {
    let mut rig = Rig::new(60, 12);
    rig.ui.paste_into_inputs(true);
    let field = rig.ui.add(rig.root, TextField::new());
    rig.ui.focus(field);
    rig.frame();
    let picker = rig.pick(searching(&["a"]));
    assert!(rig.ui.dispatch_paste(&mut rig.app, "foo"));
    assert_eq!(rig.ui.get(picker).unwrap().query(), "foo");
    assert_eq!(rig.ui.get(field).unwrap().text(), "");
}

#[test]
fn a_paste_into_a_list_without_a_search_is_not_swallowed() {
    let mut rig = Rig::new(60, 12);
    rig.pick(Picker::new("pick", strings(&["a"])));
    assert!(!rig.ui.paste_into_focused(&mut rig.app, "x"));
}

#[test]
fn the_current_row_is_filled_or_barred_as_the_theme_says() {
    for mark in [RowMark::Fill, RowMark::Bar] {
        let mut rig = Rig::original(40, 12);
        let theme = Theme { current_row: mark, ..Theme::NIGHT };
        rig.ui.set_theme(theme.clone());
        rig.pick(Picker::new("pick", strings(&["alpha", "beta"])));
        let (x, y) = rig.find("alpha").unwrap();
        let (bx, by) = rig.find("beta").unwrap();
        let lead = rig.cell(x - 1, y);
        if mark == RowMark::Fill {
            assert_eq!(rig.cell(x, y).2, theme.accent);
            assert_eq!(lead.0, ' ');
            assert_eq!(rig.cell(bx, by).2, theme.panel_bg);
        } else {
            assert_eq!(rig.cell(x, y).1, theme.accent);
            assert_eq!(rig.cell(x, y).2, theme.panel_bg);
            assert_eq!((lead.0, lead.1), ('▌', theme.accent));
            assert_eq!(rig.cell(bx - 1, by).0, ' ');
            assert_eq!(rig.cell(bx, by).1, theme.text);
        }
    }
}

#[test]
fn a_click_on_a_scrolled_list_picks_the_line_under_the_pointer() {
    let items: Vec<String> = (0..30).map(|i| format!("item {i:02}")).collect();
    let mut rig = Rig::new(40, 16);
    rig.pick(Picker::new("pick", items.clone()));
    for _ in 0..20 {
        rig.send(DOWN);
    }
    assert!(!rig.shows("item 00"));
    let (x, y) = rig.find("item 18").expect("in sight");
    rig.click(x, y);
    assert_eq!(rig.said(), [picked(18, 18, "")]);
    // as the original: the scroll is forgotten, and a line higher up in the list is picked
    let mut rig = Rig::original(40, 16);
    rig.pick(Picker::new("pick", items));
    for _ in 0..20 {
        rig.send(DOWN);
    }
    let (x, y) = rig.find("item 18").expect("in sight");
    let top = rig.find("╭").unwrap().1;
    rig.click(x, y);
    let row = (y - top - 1) as usize;
    assert_eq!(rig.said(), [picked(row, row, "")]);
}

#[test]
fn a_press_beside_the_box_closes_the_list() {
    let mut rig = Rig::new(40, 12);
    rig.pick(Picker::new("pick", strings(&["a"])));
    rig.click(0, 0);
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn the_query_is_edited_where_the_cursor_is() {
    let mut rig = Rig::new(40, 12);
    let picker = rig.pick(searching(&["abc"]));
    rig.send(b"ac");
    rig.key(KeyEvent::of(Key::Left));
    rig.send(b"b");
    assert_eq!(rig.ui.get(picker).unwrap().query(), "abc");
    // the original types at its end only, and Backspace takes a whole character
    let mut rig = Rig::original(40, 12);
    let picker = rig.pick(searching(&["abc"]));
    rig.send("a🙂".as_bytes());
    rig.send(b"\x7f");
    rig.key(KeyEvent::of(Key::Left));
    rig.send(b"b");
    assert_eq!(rig.ui.get(picker).unwrap().query(), "ab");
}

#[test]
fn new_items_show_in_an_open_list() {
    let mut rig = Rig::new(40, 12);
    let picker = rig.pick(searching(&["old"]));
    rig.send(b"n");
    assert_eq!(rig.ui.get(picker).unwrap().shown(), [0u32; 0]);
    rig.ui.get_mut(picker).unwrap().set_items(strings(&["older", "new"]));
    rig.frame();
    // the box grows by a line, which takes a frame to start
    rig.frame();
    assert_eq!(rig.ui.get(picker).unwrap().shown(), [1]);
    assert!(rig.shows("new"));
}

/// A search is asked when the query or the items change, not for each frame.
#[test]
fn a_frame_asks_the_search_nothing() {
    let mut rig = Rig::new(40, 12);
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    rig.pick(Picker::new("t", strings(&["a"])).search(move |_, _, out| {
        count.set(count.get() + 1);
        out.push(0);
    }));
    let before = asked.get();
    rig.send(DOWN);
    rig.frame();
    assert_eq!(asked.get(), before);
}

// ---- prompt -----------------------------------------------------------------------------

#[test]
fn a_prompt_takes_typing_at_once_submits_on_enter_and_cancels_on_esc() {
    let mut rig = Rig::new(40, 12);
    rig.ask(Prompt::new("message", "type…"));
    rig.send(b"abc");
    rig.send(b"\r");
    assert_eq!(rig.said(), [submitted("abc")]);
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.ask(Prompt::new("message", "type…"));
    rig.send(b"z");
    rig.send(ESCAPE);
    assert_eq!(rig.ui.overlay_count(), 0);
    assert_eq!(rig.said(), [cancelled()]);
}

#[test]
fn a_secret_prompt_shows_dots_and_submits_what_was_typed() {
    let mut rig = Rig::new(60, 12);
    rig.ask(Prompt::new("Password for 'https://host':", "").secret());
    rig.send(b"hunter2");
    assert!(!rig.shows("hunter2"));
    assert!(rig.shows("•••••••"));
    rig.send(b"\r");
    assert_eq!(rig.said(), [submitted("hunter2")]);
}

#[test]
fn leaving_a_prompt_without_an_answer_says_cancelled() {
    for leave in [ESCAPE, b"\r"] {
        let mut rig = Rig::new(60, 12);
        rig.ask(Prompt::new("Username:", ""));
        rig.send(leave);
        assert_eq!(rig.said(), [cancelled()]);
    }
    // closed from outside
    let mut rig = Rig::new(60, 12);
    let prompt = rig.ask(Prompt::new("Username:", ""));
    rig.ui.close(prompt);
    rig.frame();
    assert_eq!(rig.said(), [cancelled()]);
}

#[test]
fn a_prompt_that_may_be_empty_submits_nothing_typed_and_esc_still_cancels() {
    let ask = || Prompt::new("Name", "").text("x").may_be_empty();
    let mut rig = Rig::new(60, 12);
    rig.ask(ask());
    rig.send(b"\x7f");
    rig.send(b"\r");
    assert_eq!(rig.said(), [submitted("")]);
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.ask(ask());
    rig.send(b"\x7f");
    rig.send(ESCAPE);
    assert_eq!(rig.said(), [cancelled()]);
}

#[test]
fn a_handler_of_a_submit_finds_the_prompt_closed_and_its_focus_wins() {
    let mut rig = Rig::new(40, 12);
    let root = rig.root;
    let [_, second] = [0, 1].map(|_| rig.ui.add(root, TextField::new()));
    rig.ask(Prompt::new("name", ""));
    rig.app.then = Some(Box::new(move |ui| {
        assert_eq!(ui.overlay_count(), 0);
        ui.focus(second);
    }));
    rig.send(b"a\r");
    assert_eq!(rig.said().last(), Some(&submitted("a")));
    assert_eq!(rig.ui.focused(), Some(second.into()));
}

#[test]
fn a_handler_of_a_cancel_finds_the_prompt_closed_and_may_open_the_next() {
    let mut rig = Rig::new(40, 12);
    rig.ask(Prompt::new("first", ""));
    rig.app.then = Some(Box::new(|ui| {
        assert_eq!(ui.overlay_count(), 0);
        ui.open(Prompt::new("second", ""));
    }));
    rig.send(ESCAPE);
    assert!(rig.shows("second") && !rig.shows("first"));
    rig.send(b"x");
    rig.send(b"\r");
    assert_eq!(rig.ui.overlay_count(), 0);
}

#[test]
fn closing_a_prompt_gives_the_focus_back() {
    let mut rig = Rig::new(60, 12);
    let field = rig.ui.add(rig.root, TextField::new());
    rig.ui.focus(field);
    rig.frame();
    let prompt = rig.ask(Prompt::new("rename", "name"));
    assert_ne!(rig.ui.focused(), Some(field.into()));
    rig.ui.close(prompt);
    assert_eq!(rig.ui.focused(), Some(field.into()));
}

#[test]
fn a_bracketed_paste_goes_whole_into_an_open_prompt_without_submitting_it() {
    let mut rig = Rig::new(60, 12);
    rig.ui.paste_into_inputs(true);
    rig.ask(Prompt::new("url", ""));
    assert!(rig.ui.dispatch_paste(&mut rig.app, "https://example.com/r.git\n"));
    rig.frame();
    assert!(rig.said().is_empty());
    assert_eq!(rig.ui.overlay_count(), 1);
    rig.send(b"\r");
    assert_eq!(rig.said(), [submitted("https://example.com/r.git")]);
}

#[test]
fn an_apps_own_paste_handler_can_send_pastes_to_an_open_prompt_first() {
    let mut rig = Rig::new(60, 12);
    rig.app.paste_first = true;
    rig.ui.dispatch_paste(&mut rig.app, "to the app");
    assert_eq!(rig.app.pasted, ["to the app"]);
    rig.ask(Prompt::new("name", ""));
    rig.ui.dispatch_paste(&mut rig.app, "into the prompt");
    rig.send(b"\r");
    assert_eq!(rig.said(), [submitted("into the prompt")]);
    assert_eq!(rig.app.pasted, ["to the app"]);
}

#[test]
fn a_list_that_gets_shorter_takes_the_cursor_with_it() {
    let six = strings(&["a", "b", "c", "d", "e", "f"]);
    for (mut rig, cursor) in [(Rig::new(40, 16), 2), (Rig::original(40, 16), 5)] {
        let picker = rig.pick(Picker::new("pick", six.clone()));
        for _ in 0..5 {
            rig.send(DOWN);
        }
        rig.ui.get_mut(picker).unwrap().set_items(six[..3].to_vec());
        assert_eq!(rig.ui.get(picker).unwrap().cursor(), cursor);
    }
}

#[test]
fn a_hint_stands_at_the_right_of_its_line_and_the_box_is_wide_enough_for_both() {
    let mut rig = Rig::new(40, 12);
    let picker = searching(&["copy", "rename the file"]).hints(strings(&["Ctrl+C", "F2"]));
    rig.pick(picker);
    let line = |word: &str| rig.row(rig.find(word).unwrap().1).trim().to_owned();
    assert!(line("copy").ends_with("Ctrl+C │"), "{}", line("copy"));
    assert!(line("rename").contains("rename the file  F2 "), "{}", line("rename"));
}
