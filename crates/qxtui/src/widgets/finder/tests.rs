//! The fuzzy finder.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Row, rank};
use crate::render::split::Split;

use crate::anim::Clock;
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{App, Id, OverlaySettings, Ui};
use crate::render::Style;
use crate::terminal::{KeyEvent, KeyParser, MouseEvent, MouseKind};
use crate::widgets::{
    Container, Finder, FinderEvent, FinderFeed, FinderItem, FinderPreview, TextField,
};
use crate::{Color, Size};

const FILES: [&str; 7] = [
    "README.md",
    "src/App/EdqApp.cs",
    "src/App/EdqConfig.cs",
    "src/UI/EditorView.cs",
    "src/UI/ExplorerWidget.cs",
    "tests/EditorTests.cs",
    "docs/plans/06-plugins.md",
];

fn items<S: AsRef<str>>(paths: &[S]) -> Vec<FinderItem> {
    let item = |path: &S| {
        let path = path.as_ref();
        let emphasis_from = path.rfind('/').map_or(0, |slash| slash + 1);
        FinderItem { emphasis_from, ..FinderItem::new(path) }
    };
    paths.iter().map(item).collect()
}

fn files() -> Finder {
    let mut finder = Finder::new("Files");
    finder.set_items(items(&FILES));
    finder
}

type Then = Box<dyn FnOnce(&mut Ui<Shell>)>;

#[derive(Default)]
struct Shell {
    picked: Vec<(String, String)>,
    cancelled: u32,
    seen: Vec<Option<String>>,
    then: Option<Then>,
}

impl App for Shell {
    type Msg = FinderEvent;

    fn update(&mut self, ui: &mut Ui<Self>, event: FinderEvent) {
        match event {
            FinderEvent::Picked { item, query } => self.picked.push((item.text.clone(), query)),
            FinderEvent::Cancelled => self.cancelled += 1,
            FinderEvent::Selected(item) => {
                self.seen.push(item.map(|item| item.text.clone()));
                return;
            }
        }
        if let Some(then) = self.then.take() {
            then(ui);
        }
    }
}

struct Rig {
    app: Shell,
    ui: Ui<Shell>,
    now: Duration,
    finder: Option<Id<Finder>>,
}

impl Rig {
    fn new(width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_overlay_settings(OverlaySettings { animate: false, ..ui.overlay_settings() });
        ui.set_theme(Theme::NIGHT_RGB);
        ui.hold_jobs();
        ui.root(Container::column());
        let mut rig = Self { app: Shell::default(), ui, now: Duration::ZERO, finder: None };
        rig.settle();
        rig
    }

    fn open(finder: Finder) -> Self {
        Self::sized(finder, 100, 24)
    }

    fn sized(finder: Finder, width: i32, height: i32) -> Self {
        let mut rig = Self::new(width, height);
        rig.show(finder);
        rig
    }

    fn show(&mut self, finder: Finder) {
        let id = self.ui.open(finder);
        self.ui.on(id, Some);
        self.finder = Some(id);
        self.settle();
    }

    fn finder(&mut self) -> &mut Finder {
        let id = self.finder.expect("opened");
        self.ui.get_mut(id).expect("open")
    }

    fn open_now(&self) -> bool {
        self.finder.is_some_and(|id| self.ui.get(id).is_some())
    }

    fn frame(&mut self, later: Duration) {
        self.now += later;
        self.ui.set_clock(Clock::Virtual(self.now));
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    /// Frames until the jobs that frames start have answered.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(Duration::from_millis(100));
            self.ui.run_held_jobs();
        }
        self.frame(Duration::from_millis(1));
    }

    /// What a terminal would send.
    fn send(&mut self, bytes: &[u8]) {
        let mut parser = KeyParser::new();
        parser.feed(bytes, 0);
        parser.flush(1_000_000_000);
        while let Some(key) = parser.read_key() {
            self.ui.dispatch_key(&mut self.app, &key);
        }
        self.settle();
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
        self.settle();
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

    fn cell(&self, x: i32, y: i32) -> (Color, Color, Style) {
        let cell = self.ui.screen().get(x, y).expect("on screen");
        (cell.fg, cell.bg, cell.style())
    }

    fn selected(&mut self) -> String {
        self.finder().selected().expect("a row").text.clone()
    }

    fn results(&mut self) -> Vec<String> {
        self.finder().results().iter().map(|row| row.text.clone()).collect()
    }
}

const UP_CTRL_K: &[u8] = b"\x0b";
const DOWN: &[u8] = b"\x1b[B";
const BACKSPACE: &[u8] = b"\x7f";
const LEFT: &[u8] = b"\x1b[D";
const RIGHT: &[u8] = b"\x1b[C";
const ENTER: &[u8] = b"\r";
const ESC: &[u8] = b"\x1b";
const CTRL_U: &[u8] = b"\x15";
const CTRL_W: &[u8] = b"\x17";
const HOME: &[u8] = b"\x1b[H";
const END: &[u8] = b"\x1b[F";
const TAB: &[u8] = b"\t";

#[test]
fn typing_narrows_the_list_best_match_first_and_the_count_follows() {
    let mut rig = Rig::open(files());
    assert!(rig.shows("7/7"));
    assert!(rig.shows("README.md"));

    rig.send(b"edview");
    assert_eq!(rig.selected(), "src/UI/EditorView.cs");
    assert!(rig.shows("1/7"));
    assert!(!rig.shows("README.md"));

    rig.send(b" ");
    for _ in 0..7 {
        rig.send(BACKSPACE);
    }
    assert!(rig.shows("7/7"));
}

#[test]
fn matched_letters_are_lit_and_a_paths_folder_is_dim() {
    let mut finder = Finder::new("Files");
    finder.set_items(items(&["src/App/EdqApp.cs"]));
    let mut rig = Rig::open(finder);
    rig.send(b"eapp");
    let (x, y) = rig.find("src/App/EdqApp.cs").expect("the row");
    let theme = Theme::NIGHT_RGB;
    let folder = rig.cell(x, y);
    let lit = rig.cell(x + 8, y);
    // the current row may be filled with the accent: then lit letters are underlined instead
    if folder.1 == theme.accent {
        assert!(lit.2.has(Style::UNDERLINE));
    } else {
        assert_eq!(folder.0, theme.get(ThemeRole::Dim));
        assert_eq!(lit.0, theme.accent);
    }
}

#[test]
fn arrows_and_ctrl_k_move_enter_picks_and_the_finder_closes() {
    let mut rig = Rig::open(files());
    rig.send(DOWN);
    rig.send(DOWN);
    assert_eq!(rig.selected(), FILES[2]);
    rig.send(UP_CTRL_K);
    assert_eq!(rig.selected(), FILES[1]);
    rig.send(ENTER);
    assert_eq!(rig.app.picked, [(FILES[1].to_owned(), String::new())]);
    assert_eq!(rig.app.cancelled, 0);
    assert!(!rig.open_now());
}

#[test]
fn esc_closes_and_says_so() {
    let mut rig = Rig::open(files());
    rig.send(ESC);
    assert_eq!(rig.app.cancelled, 1);
    assert!(!rig.open_now());
}

#[test]
fn a_handler_of_a_pick_finds_the_finder_closed_and_may_open_the_next() {
    let mut rig = Rig::open(files());
    rig.app.then = Some(Box::new(|ui| {
        assert_eq!(ui.focused(), None);
        let id = ui.open(Finder::new("next"));
        ui.on(id, Some);
    }));
    rig.send(ENTER);
    assert_eq!(rig.app.picked.len(), 1);
    assert!(rig.shows(" next "));
}

#[test]
fn a_handler_of_a_cancel_finds_the_focus_back_and_its_own_focus_wins() {
    let mut rig = Rig::new(100, 24);
    let root = rig.ui.root(Container::column());
    let first = rig.ui.add(root, TextField::new());
    let second = rig.ui.add(root, TextField::new());
    rig.ui.focus(first);
    rig.show(files());
    let before = first;
    rig.app.then = Some(Box::new(move |ui| {
        assert_eq!(ui.focused(), Some(before.into()));
        ui.focus(second);
    }));
    rig.send(ESC);
    assert_eq!(rig.ui.focused(), Some(second.into()));
}

#[test]
fn the_query_edits_like_a_line_caret_word_and_line() {
    let mut rig = Rig::open(files());
    rig.send(b"src view");
    rig.send(CTRL_W);
    assert_eq!(rig.finder().query(), "src ");
    rig.send(HOME);
    rig.send(b"x");
    assert_eq!(rig.finder().query(), "xsrc ");
    rig.send(END);
    rig.send(CTRL_U);
    assert_eq!(rig.finder().query(), "");
    rig.ui.paste_into_inputs(true);
    rig.ui.dispatch_paste(&mut rig.app, "a\nb");
    assert_eq!(rig.finder().query(), "a b");
}

#[test]
fn the_query_takes_whole_characters_and_scrolls_to_the_caret() {
    let mut rig = Rig::sized(Finder::new("Files"), 30, 12);
    rig.send("abcdefghij漢字漢字漢字漢字漢字x".as_bytes());
    assert!(rig.shows("x"));
    assert!(!rig.shows("abc"));
    rig.send(BACKSPACE);
    rig.send(BACKSPACE);
    assert_eq!(rig.finder().query(), "abcdefghij漢字漢字漢字漢字漢");
    rig.send(HOME);
    assert!(rig.shows("abc"));
}

#[test]
fn the_query_steps_over_a_character_of_several_code_points_as_one() {
    let mut rig = Rig::sized(Finder::new("Files"), 30, 12);
    let family = "👨\u{200D}👩\u{200D}👧";
    rig.send(format!("a{family}e\u{301}❤\u{FE0F}").as_bytes());
    rig.send(BACKSPACE);
    assert_eq!(rig.finder().query(), format!("a{family}e\u{301}"));
    rig.send(LEFT);
    rig.send(LEFT);
    rig.send(b"x");
    assert_eq!(rig.finder().query(), format!("ax{family}e\u{301}"));
    rig.send(RIGHT);
    rig.send(b"y");
    assert_eq!(rig.finder().query(), format!("ax{family}ye\u{301}"));
}

#[test]
fn a_paste_and_the_apps_clipboard_go_into_the_query() {
    let mut rig = Rig::open(files());
    rig.ui.paste_into_inputs(true);
    rig.ui.dispatch_paste(&mut rig.app, "explorer");
    rig.settle();
    assert_eq!(rig.finder().query(), "explorer");
    assert_eq!(rig.selected(), "src/UI/ExplorerWidget.cs");

    rig.send(CTRL_U);
    rig.ui.set_clipboard(|_| {}, || Some("be\nta".to_owned()));
    rig.send(b"\x16!");
    assert_eq!(rig.finder().query(), "be ta!");
}

#[test]
fn rows_added_from_another_thread_join_the_list_while_it_is_open() {
    let mut finder = Finder::new("Files");
    finder.set_loading(true);
    let mut rig = Rig::open(finder);
    rig.send(b"view");
    let (sender, id) = (rig.ui.sender(), rig.finder.expect("opened"));
    let index = std::thread::spawn(move || {
        sender.to(id, FinderFeed::Rows(items(&FILES[..3])));
        sender.to(id, FinderFeed::Rows(items(&FILES[3..])));
        sender.to(id, FinderFeed::Loading(false));
    });
    index.join().expect("the thread");
    rig.settle();
    assert_eq!(rig.results(), ["src/UI/EditorView.cs"]);
    assert!(rig.shows("1/7"));
    assert!(!rig.shows("⠋"));
}

#[test]
fn rows_added_keep_the_row_under_the_cursor() {
    let mut rig = Rig::open(files());
    rig.send(DOWN);
    rig.send(b"md");
    rig.send(DOWN);
    let before = rig.selected();
    rig.finder().add_items(items(&["a/md", "md"]));
    rig.settle();
    assert_eq!(rig.selected(), before);
}

#[test]
fn a_finder_off_screen_runs_no_spinner() {
    let mut rig = Rig::open(files());
    let id = rig.finder.expect("opened");
    rig.ui.hide(id);
    rig.settle();
    rig.ui.sender().to(id, FinderFeed::Loading(true));
    rig.settle();
    assert_eq!(rig.ui.next_deadline(), None);
}

#[test]
fn rows_set_from_outside_in_a_long_list_are_ranked_by_the_next_frames() {
    let mut finder = Finder::new("Files");
    finder.rank_in_place_limit = 2;
    let mut rig = Rig::open(finder);
    rig.send(b"view");
    rig.finder().set_items(items(&FILES));
    rig.settle();
    assert_eq!(rig.results(), ["src/UI/EditorView.cs"]);
}

#[test]
fn a_long_list_is_ranked_behind_the_frame_and_the_result_arrives() {
    let mut many: Vec<String> =
        (0..30_000).map(|i| format!("src/module{}/file{i}.cs", i % 97)).collect();
    many.push("src/special/TheOne.cs".to_owned());
    let mut finder = Finder::new("Files");
    finder.rank_in_place_limit = 1000;
    finder.set_items(items(&many));
    let mut rig = Rig::open(finder);
    for key in b"theone" {
        rig.ui.dispatch_key(&mut rig.app, &KeyEvent::of_char(char::from(*key)));
    }
    rig.frame(Duration::from_millis(1));
    assert_eq!(rig.results().len(), 30_001, "ranked on the frame thread");
    rig.settle();
    assert_eq!(rig.results()[0], "src/special/TheOne.cs");
}

#[test]
fn a_search_runs_for_the_queries_search_when_accepts_and_tab_completes() {
    let mut finder =
        Finder::new("Files").search_when(|query| query.starts_with('/')).search(|query, sink| {
            let docs = format!("{query}docs/");
            let completion = Some(docs.clone());
            sink.add(vec![FinderItem { completion, ..FinderItem::new(docs) }]);
            sink.add(vec![FinderItem::new(format!("{query}notes.txt"))]);
            Ok(())
        });
    finder.search_delay = Duration::ZERO;
    finder.set_items(vec![FinderItem::new("alpha.cs"), FinderItem::new("beta.cs")]);
    let mut rig = Rig::open(finder);
    rig.send(b"alp");
    assert_eq!(rig.results(), ["alpha.cs"]);
    rig.send(CTRL_U);
    rig.send(b"/tmp/");
    assert_eq!(rig.results(), ["/tmp/docs/", "/tmp/notes.txt"]);
    rig.send(TAB);
    assert_eq!(rig.finder().query(), "/tmp/docs/");
    assert_eq!(rig.results()[0], "/tmp/docs/docs/");
    rig.send(DOWN);
    rig.send(TAB);
    assert_eq!(rig.finder().query(), "/tmp/docs/");
    rig.finder().set_query("be");
    rig.settle();
    assert_eq!(rig.results(), ["beta.cs"]);
}

#[test]
fn a_search_runs_per_query_after_a_pause_and_its_rows_stream_in() {
    let queries = Arc::new(Mutex::new(Vec::new()));
    let ran = queries.clone();
    let finder = Finder::new("Grep").search(move |query, sink| {
        ran.lock().expect("the list").push(query.to_owned());
        for i in 0..3 {
            let text = format!("file{i}.cs:{}: {query} here", i + 1);
            let marks = std::iter::once(13..13 + query.len()).collect();
            sink.add(vec![FinderItem { marks, ..FinderItem::new(text) }]);
        }
        Ok(())
    });
    let mut rig = Rig::open(finder);
    assert!(rig.results().is_empty(), "nothing typed, nothing run");
    rig.send(b"needle");
    assert_eq!(rig.results().len(), 3);
    assert!(rig.shows("file2.cs:3: needle here"));
    assert_eq!(*queries.lock().expect("the list"), ["needle"]);
}

#[test]
fn a_search_keeps_no_more_than_the_most_and_a_failed_one_says_why() {
    let mut finder = Finder::new("Grep").search(|query, sink| {
        if query.starts_with('x') {
            return Err("no such folder".to_owned());
        }
        if query.starts_with('p') {
            panic!("it broke");
        }
        let mut n = 0;
        while sink.add(vec![FinderItem::new(format!("row {n}")), FinderItem::new("more")]) {
            n += 1;
        }
        Ok(())
    });
    finder.max_results = 5;
    let mut rig = Rig::open(finder);
    rig.send(b"a");
    assert_eq!(rig.results().len(), 5);
    rig.send(CTRL_U);
    rig.send(b"x");
    assert!(rig.results().is_empty());
    assert!(rig.shows("no such folder"));
    rig.send(CTRL_U);
    rig.send(b"p");
    assert!(rig.shows("it broke"));
    assert!(!rig.shows("⠋"));
}

#[test]
fn a_preview_is_loaded_off_the_frame_thread_highlighted_and_brought_to_its_line() {
    let code: Vec<String> = (1..=200)
        .map(|i| if i == 120 { "var target = 42;".to_owned() } else { format!("// line {i}") })
        .collect();
    let code = code.join("\n");
    let mut finder = Finder::new("Files").preview(move |_, _| {
        let language = Some("x.cs".to_owned());
        let (line, column, length) = (Some(119), 4, 6);
        Some(FinderPreview { language, line, column, length, ..FinderPreview::new(code.clone()) })
    });
    finder.set_items(items(&FILES));
    let mut rig = Rig::sized(finder, 120, 30);
    assert!(rig.finder().current_preview().is_some());
    let (x, y) = rig.find("var target = 42;").expect("the line");
    assert!(rig.shows("120"));
    let theme = Theme::NIGHT_RGB;
    assert_eq!(rig.cell(x, y).0, theme.syntax.expect("colours").keyword);
    assert_eq!(rig.cell(x + 4, y).1, theme.accent);

    rig.send(b"\x1b[1;2B");
    assert_ne!(rig.find("var target = 42;"), Some((x, y)));
}

#[test]
fn a_preview_that_panics_shows_why() {
    let mut finder = Finder::new("Files").preview(|_, _| panic!("unreadable"));
    finder.set_items(items(&FILES));
    let rig = Rig::sized(finder, 120, 30);
    assert!(rig.shows("unreadable"));
}

#[test]
fn a_long_search_hit_keeps_its_file_and_line_and_the_match_giving_way_in_the_middle() {
    let prefix = "src/UI/EditorView.cs:828: ";
    let text = format!(
        "{prefix}// paints what is on screen from a guess (and much more text here) before the NEEDLE shows up"
    );
    let at = text.find("NEEDLE").expect("there");
    let finder = Finder::new("Grep").search(move |_, sink| {
        let marks = std::iter::once(at..at + 6).collect();
        let item = FinderItem { emphasis_from: prefix.len(), marks, ..FinderItem::new(&*text) };
        sink.add(vec![item]);
        Ok(())
    });
    let mut rig = Rig::sized(finder, 70, 12);
    rig.send(b"needle");
    let y = rig.find("src/UI/EditorView.cs:828:").expect("the row").1;
    let row = rig.row(y);
    assert!(row.contains("src/UI/EditorView.cs:828: …"), "{row}");
    assert!(row.contains("NEEDLE"), "{row}");
}

#[test]
fn in_a_narrow_list_a_search_hit_drops_its_folders_before_its_file_name_or_match() {
    let prefix = "tests/Edq.Tests/EditorBatteriesTests.cs:49: ";
    let text = format!("{prefix}Assert.True(done(), \"timed out \" + why?.Invoke());");
    let at = text.find("Invoke").expect("there");
    let finder = Finder::new("Grep").search(move |_, sink| {
        let marks = std::iter::once(at..at + 6).collect();
        let item = FinderItem { emphasis_from: prefix.len(), marks, ..FinderItem::new(&*text) };
        sink.add(vec![item]);
        Ok(())
    });
    let mut rig = Rig::sized(finder, 50, 12);
    rig.send(b"invoke");
    let y = rig.find("EditorBatteriesTests.cs:49:").expect("the row").1;
    let row = rig.row(y);
    assert!(row.contains("…EditorBatteriesTests.cs:49: "), "{row}");
    assert!(row.contains("Invoke"), "{row}");
}

#[test]
fn each_new_current_row_is_told_once() {
    let mut finder = Finder::new("Themes");
    finder.set_items(vec![
        FinderItem::new("dusk"),
        FinderItem::new("dawn"),
        FinderItem::new("noon"),
    ]);
    let mut rig = Rig::sized(finder, 60, 12);
    rig.settle();
    rig.send(DOWN);
    rig.send(DOWN);
    rig.settle();
    let want = ["dusk", "dawn", "noon"].map(|row| Some(row.to_owned()));
    assert_eq!(rig.app.seen, want);
}

#[test]
fn the_mouse_hovers_rows_and_a_click_picks() {
    let mut rig = Rig::open(files());
    let (x, y) = rig.find("EdqConfig.cs").expect("the row");
    rig.mouse(MouseKind::Motion, x, y);
    assert_eq!(rig.selected(), "src/App/EdqConfig.cs");
    rig.mouse(MouseKind::Press, x, y);
    rig.mouse(MouseKind::Release, x, y);
    assert_eq!(rig.app.picked, [("src/App/EdqConfig.cs".to_owned(), String::new())]);
}

#[test]
fn a_press_beside_the_box_closes_it() {
    let mut rig = Rig::open(files());
    rig.mouse(MouseKind::Press, 0, 0);
    assert!(!rig.open_now());
    assert_eq!(rig.app.cancelled, 1);
}

#[test]
fn typing_keeps_the_preview_until_the_results_it_waits_for_are_in() {
    let mut finder = Finder::new("Files")
        .preview(|item, _| Some(FinderPreview::new(format!("inside {}", item.text))));
    finder.rank_in_place_limit = 2;
    finder.set_items(items(&FILES));
    let mut rig = Rig::sized(finder, 120, 30);
    rig.send(DOWN);
    assert!(rig.shows("inside src/App/EdqApp.cs"));
    rig.ui.dispatch_key(&mut rig.app, &KeyEvent::of_char('v'));
    rig.frame(Duration::from_millis(1));
    assert!(rig.shows("inside src/App/EdqApp.cs"), "a preview of a row about to go");
    rig.settle();
    assert!(rig.shows("inside src/UI/EditorView.cs"));
}

#[test]
fn of_two_equal_rows_new_rows_leave_the_cursor_on_the_first() {
    let mut finder = Finder::new("Files");
    finder.set_items(items(&["dup", "dup"]));
    let mut rig = Rig::open(finder);
    rig.send(DOWN);
    rig.finder().add_items(items(&["z"]));
    rig.settle();
    rig.send(DOWN);
    assert_eq!(rig.selected(), "dup");
}

#[test]
fn a_box_too_short_for_a_border_has_no_title() {
    let rig = Rig::sized(files(), 23, 3);
    assert!(!rig.shows("Files"));
}

#[test]
fn a_query_that_leaves_the_search_within_the_pause_runs_none() {
    let queries = Arc::new(Mutex::new(Vec::new()));
    let ran = queries.clone();
    let finder = Finder::new("Files").search_when(|query| query.starts_with('/')).search(
        move |query, sink| {
            ran.lock().expect("the list").push(query.to_owned());
            sink.add(vec![FinderItem::new("found")]);
            Ok(())
        },
    );
    let mut finder = finder;
    finder.set_items(items(&FILES));
    let mut rig = Rig::open(finder);
    rig.ui.dispatch_key(&mut rig.app, &KeyEvent::of_char('/'));
    rig.frame(Duration::from_millis(1));
    rig.send(BACKSPACE);
    assert_eq!(rig.results(), FILES);
    assert!(queries.lock().expect("the list").is_empty());
}

#[test]
fn rows_rank_alike_over_however_many_parts() {
    // many ties in score and length, so that the order of equals shows
    let words = ["render", "layout", "widget", "buffer", "héllo", "漢字"];
    let pool: Vec<Row> = (0..997)
        .map(|i| {
            let text = format!("{}/{}_{}.rs", words[i % 6], words[i / 7 % 6], i % 13);
            Arc::new(FinderItem::new(text))
        })
        .collect();
    let ranked = |parts: usize, query: &str| {
        let mut split = Split::new(1000);
        split.fixed = Some(parts);
        let rows = rank(&pool, query, None, &Mutex::new(split)).expect("not cancelled");
        rows.iter().map(|row| Arc::as_ptr(row) as usize).collect::<Vec<_>>()
    };
    for query in ["r", "er", "lay rs", "漢", "zzz"] {
        let one = ranked(1, query);
        assert_eq!(one.is_empty(), query == "zzz", "{query}");
        for parts in [2, 3, 8] {
            assert!(ranked(parts, query) == one, "{query} in {parts}");
        }
    }
}

#[test]
fn the_second_word_of_a_row_can_be_read() {
    let words = ["open", "close"]
        .map(|word| FinderItem { detail: Some("ctrl+k".to_owned()), ..FinderItem::new(word) });
    let theme = Theme::NIGHT_RGB;
    assert_ne!(theme.faint_ink(), theme.faint);
    for (original_look, ink) in [(false, theme.faint_ink()), (true, theme.faint)] {
        let mut finder = Finder::new("Words");
        finder.set_items(words.to_vec());
        let mut rig = Rig::new(100, 24);
        let settings = OverlaySettings { original_look, ..rig.ui.overlay_settings() };
        rig.ui.set_overlay_settings(settings);
        rig.show(finder);
        // not on the current row
        let (x, y) = rig.find("close  ctrl+k").expect("the second row");
        assert_eq!(rig.cell(x + 7, y).0, ink);
    }
}
