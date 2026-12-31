//! The settings page: drawn with its controls, worked by keys and mouse, narrowed by the
//! search, closed by Esc.

use std::time::Duration;

use crate::anim::Clock;
use crate::core::{App, Id, OverlaySettings, Ui};
use crate::terminal::{KeyParser, MouseEvent, MouseKind};
use crate::widgets::{Container, Setting, SettingsEvent, SettingsSection, SettingsView};

#[derive(Default)]
struct Editor {
    wrap: bool,
    vim: bool,
    status: usize,
    delay: i32,
    ran: u32,
    /// The settings changed, as said, with the delay the app held on hearing it.
    changed: Vec<(usize, usize, i32)>,
    closed: u32,
    /// The app takes no new delay.
    fixed: bool,
    saved: u32,
    cancelled: u32,
    picked: Vec<usize>,
}

enum Msg {
    Wrap(bool),
    Vim(bool),
    Status(usize),
    Delay(i32),
    Run,
    Said(SettingsEvent),
    Save,
    Cancel,
    Pick(usize),
}

impl App for Editor {
    type Msg = Msg;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: Msg) {
        match msg {
            Msg::Wrap(on) => self.wrap = on,
            Msg::Vim(on) => self.vim = on,
            Msg::Status(at) => self.status = at,
            Msg::Delay(ms) if !self.fixed => self.delay = ms,
            Msg::Delay(_) => {}
            Msg::Run => self.ran += 1,
            Msg::Save => self.saved += 1,
            Msg::Cancel => self.cancelled += 1,
            Msg::Pick(at) => {
                self.status = at;
                self.picked.push(at);
            }
            Msg::Said(SettingsEvent::Closed) => self.closed += 1,
            Msg::Said(SettingsEvent::Changed { section, item }) => {
                self.changed.push((section, item, self.delay));
            }
        }
    }
}

fn sections() -> Vec<SettingsSection<Editor>> {
    let delay = Setting::number("Hover delay", 100..=2000, |a: &Editor| a.delay, Msg::Delay);
    vec![
        SettingsSection::new(
            "Editor",
            vec![
                Setting::toggle("Word wrap", |a: &Editor| a.wrap, Msg::Wrap)
                    .description("Long lines wrap onto the rows below."),
                Setting::toggle("Vim keys", |a: &Editor| a.vim, Msg::Vim)
                    .description("Modal editing as in vim.")
                    .keywords("modal"),
                delay.description("How long the mouse rests.").step(100).unit("ms"),
            ],
        ),
        SettingsSection::new(
            "Appearance",
            vec![
                Setting::choice(
                    "Status bar",
                    ["Top", "Bottom", "Off"],
                    |a: &Editor| a.status,
                    Msg::Status,
                ),
                Setting::action("Theme file", "Edit…", || Msg::Run)
                    .description("Opens the theme's file."),
            ],
        ),
    ]
}

struct Rig {
    app: Editor,
    ui: Ui<Editor>,
    now: Duration,
    page: Id<SettingsView<Editor>>,
}

impl Rig {
    fn blank(width: i32, height: i32) -> Ui<Editor> {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_overlay_settings(OverlaySettings { animate: false, ..ui.overlay_settings() });
        ui
    }

    /// The page over the screen.
    fn open(width: i32, height: i32, page: SettingsView<Editor>) -> Self {
        let mut ui = Self::blank(width, height);
        ui.root(Container::column());
        let page = ui.open(page);
        Self::wired(ui, page)
    }

    fn wired(mut ui: Ui<Editor>, page: Id<SettingsView<Editor>>) -> Self {
        ui.on(page, |event| Some(Msg::Said(event)));
        let app = Editor { vim: true, status: 1, delay: 500, ..Editor::default() };
        let mut rig = Self { app, ui, now: Duration::ZERO, page };
        rig.frame();
        rig
    }

    fn new() -> Self {
        Self::open(100, 30, SettingsView::new("Settings", sections()))
    }

    fn frame(&mut self) {
        self.now += Duration::from_secs(1);
        self.ui.set_clock(Clock::Virtual(self.now));
        self.ui.frame(&mut self.app, &mut Vec::new());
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

    fn mouse(&mut self, kind: MouseKind, button: i32, (x, y): (i32, i32)) {
        let event = MouseEvent {
            x,
            y,
            button,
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

    fn click(&mut self, at: (i32, i32)) {
        self.mouse(MouseKind::Press, 0, at);
        self.mouse(MouseKind::Release, 0, at);
    }

    fn row(&self, y: i32) -> String {
        let cells = (0..self.ui.size().w).map(|x| self.ui.screen().get(x, y).expect("on screen"));
        cells.map(|cell| cell.ch()).collect()
    }

    /// Where `text` first starts, by column and row.
    fn find(&self, text: &str) -> Option<(i32, i32)> {
        (0..self.ui.size().h).find_map(|y| {
            let row = self.row(y);
            let at = row.find(text)?;
            Some((row[..at].chars().count() as i32, y))
        })
    }

    fn at(&self, text: &str) -> (i32, i32) {
        self.find(text).unwrap_or_else(|| panic!("no {text:?} on screen"))
    }

    fn shows(&self, text: &str) -> bool {
        self.find(text).is_some()
    }

    fn page(&self) -> &SettingsView<Editor> {
        self.ui.get(self.page).expect("open")
    }

    fn selected(&self) -> &str {
        &self.page().selected().expect("a setting").title
    }
}

const UP: &[u8] = b"\x1b[A";
const DOWN: &[u8] = b"\x1b[B";
const RIGHT: &[u8] = b"\x1b[C";
const LEFT: &[u8] = b"\x1b[D";
const ENTER: &[u8] = b"\r";
const ESCAPE: &[u8] = b"\x1b[27u";
const BACKSPACE: &[u8] = b"\x7f";

#[test]
fn it_shows_the_sections_each_setting_and_what_it_does() {
    let rig = Rig::new();
    for text in [
        " Settings ",
        "Search settings",
        "Editor",
        "Appearance",
        "Long lines wrap onto the rows below.",
        "500 ms",
        " Top  Bottom  Off ",
        " Edit… ",
    ] {
        assert!(rig.shows(text), "{text:?}");
    }
}

#[test]
fn keys_move_and_change_the_chosen_setting() {
    let mut rig = Rig::new();
    assert_eq!(rig.selected(), "Word wrap");
    rig.send(b" ");
    assert!(rig.app.wrap);
    rig.send(DOWN);
    rig.send(LEFT);
    assert!(!rig.app.vim);
    rig.send(DOWN);
    rig.send(RIGHT);
    rig.send(RIGHT);
    assert_eq!(rig.app.delay, 700);
    rig.send(DOWN);
    rig.send(LEFT);
    assert_eq!(rig.app.status, 0);
    rig.send(DOWN);
    rig.send(ENTER);
    assert_eq!(rig.app.ran, 1);
    rig.send(UP);
    assert_eq!(rig.selected(), "Status bar");
}

#[test]
fn a_change_is_said_after_the_app_has_it_and_not_when_nothing_changes() {
    let mut rig = Rig::new();
    rig.send(DOWN);
    rig.send(DOWN);
    rig.send(RIGHT);
    assert_eq!(rig.app.changed, [(0, 2, 600)]);
    rig.send(ENTER);
    rig.send(DOWN);
    rig.send(DOWN);
    rig.send(ENTER);
    assert_eq!(rig.app.ran, 1);
    assert_eq!(rig.app.changed.len(), 1, "neither a number's Enter nor an action is a change");
}

#[test]
fn a_value_the_app_does_not_take_springs_back() {
    let mut rig = Rig::new();
    rig.app.fixed = true;
    rig.send(DOWN);
    rig.send(DOWN);
    rig.send(RIGHT);
    assert!(rig.shows("500 ms"));
}

#[test]
fn the_mouse_works_each_control() {
    let mut rig = Rig::new();
    // the switch on Word wrap's row: the knob sits at the left while off
    let row = rig.at("Word wrap");
    let knob = rig.at("▐●");
    assert_eq!(row.1, knob.1);
    rig.click((knob.0 + 1, knob.1));
    assert!(rig.app.wrap);

    let off = rig.at(" Off ");
    rig.click((off.0 + 1, off.1));
    assert_eq!(rig.app.status, 2);

    let ms = rig.at("500 ms");
    rig.click((ms.0 + 7, ms.1)); // the › after it
    assert_eq!(rig.app.delay, 600);

    let edit = rig.at(" Edit… ");
    rig.click((edit.0 + 1, edit.1));
    assert_eq!(rig.app.ran, 1);

    // the first, in the list on the left
    let section = rig.at("Appearance");
    rig.click(section);
    assert_eq!(rig.selected(), "Status bar");

    let text = rig.at("Modal editing");
    rig.click(text);
    assert_eq!(rig.selected(), "Vim keys");
}

#[test]
fn typing_searches_and_esc_clears_then_closes() {
    let mut rig = Rig::new();
    rig.send(b"modal");
    assert_eq!(rig.selected(), "Vim keys", "by its keywords");
    assert!(!rig.shows("Word wrap"));
    rig.send(b"zzz");
    assert!(rig.shows("No settings match \"modalzzz\""));
    rig.send(ESCAPE);
    assert_eq!(rig.page().filter(), "");
    assert!(rig.shows("Word wrap"));
    rig.send(ESCAPE);
    assert_eq!(rig.app.closed, 1);
    assert!(!rig.ui.is_open(rig.page));
    assert!(!rig.shows("Search settings"));
}

#[test]
fn backspace_takes_one_character_as_drawn_out_of_the_search() {
    let mut rig = Rig::new();
    rig.send("ae\u{301}👍🏽".as_bytes());
    rig.send(b"\x7f");
    assert_eq!(rig.page().filter(), "ae\u{301}");
    rig.send(b"\x7f");
    assert_eq!(rig.page().filter(), "a");
}

#[test]
fn a_short_value_is_centred_by_the_columns_it_fills() {
    let size = Setting::choice(
        "Size",
        ["an option too long for segments", "你"],
        |a: &Editor| a.status,
        Msg::Status,
    );
    let rig = Rig::open(
        100,
        30,
        SettingsView::new("Settings", vec![SettingsSection::new("Editor", vec![size])]),
    );
    let (_, y) = rig.at("‹");
    let row = rig.row(y);
    let inside = row.split(['‹', '›']).nth(1).expect("between the arrows");
    let before = inside.chars().take_while(|&c| c == ' ').count();
    let after = inside.chars().rev().take_while(|&c| c == ' ').count();
    assert!(before.abs_diff(after) <= 1, "{row:?}");
}

#[test]
fn every_word_must_be_found_in_any_case() {
    let mut rig = Rig::new();
    // a number takes no space of its own, so it goes into the search
    rig.ui.with(&mut rig.app, rig.page, |page, _| page.set_filter("APPEARANCE theme"));
    rig.frame();
    assert_eq!(rig.selected(), "Theme file");
    assert!(!rig.shows("Status bar"));
    rig.send(BACKSPACE);
    assert_eq!(rig.page().filter(), "APPEARANCE them");
    rig.send(b"\x1b[127;5u");
    assert_eq!(rig.page().filter(), "APPEARANCE ");
    assert!(rig.shows("Status bar"));
}

#[test]
fn a_press_beside_the_box_closes_it_and_only_with_the_left_button() {
    let mut rig = Rig::new();
    rig.mouse(MouseKind::Press, 2, (0, 0));
    assert!(rig.ui.is_open(rig.page));
    rig.mouse(MouseKind::Press, 0, (0, 0));
    assert_eq!(rig.app.closed, 1);
    assert!(!rig.ui.is_open(rig.page));
}

#[test]
fn the_cross_closes_it() {
    let mut rig = Rig::new();
    let cross = rig.at(" × ");
    rig.click((cross.0 + 1, cross.1));
    assert_eq!(rig.app.closed, 1);
    assert!(!rig.ui.is_open(rig.page));
}

#[test]
fn a_long_page_scrolls_to_keep_the_chosen_setting_in_view() {
    let items = (1..=30)
        .map(|i| {
            Setting::toggle(format!("Option {i}"), |_: &Editor| false, Msg::Wrap)
                .description(format!("What option {i} does."))
        })
        .collect();
    let page = SettingsView::new("Long", vec![SettingsSection::new("All", items)]);
    let mut rig = Rig::open(80, 14, page);
    assert!(!rig.shows("Option 20"));
    for _ in 0..19 {
        rig.send(DOWN);
    }
    assert!(rig.shows("Option 20"));
    assert!(!rig.shows("Option 1 "));

    // the wheel leaves the chosen setting behind, until a key moves it
    let inside = rig.at("Option 20");
    for _ in 0..40 {
        rig.mouse(MouseKind::WheelUp, 0, inside);
    }
    assert!(rig.shows("Option 1 "));
    assert_eq!(rig.selected(), "Option 20");
    rig.send(DOWN);
    assert!(rig.shows("Option 21"));
}

#[test]
fn a_page_in_a_layout_fills_its_place_and_stays_on_esc() {
    let mut ui = Rig::blank(70, 20);
    let root = ui.root(Container::column());
    let page = ui.add(root, SettingsView::new("Settings", sections()));
    ui.style_mut(page).expect("added").grow = 1.0;
    let mut rig = Rig::wired(ui, page);
    assert!(rig.shows("Search settings"));
    assert!(!rig.shows("╭"), "no box of its own");
    assert_eq!(rig.ui.focused(), Some(rig.page.into()));
    let knob = rig.at("▐●");
    rig.click((knob.0 + 1, knob.1));
    assert!(rig.app.wrap);
    rig.send(ESCAPE);
    assert_eq!(rig.app.closed, 1);
    assert!(rig.shows("Search settings"));
}

#[test]
fn space_is_search_text_while_the_search_holds_some() {
    let mut rig = Rig::new();
    assert!(rig.shows("Space toggle   Esc close"));
    rig.send(b"word wrap");
    assert!(!rig.app.wrap);
    assert_eq!(rig.page().filter(), "word wrap");
    assert!(rig.shows("Enter toggle   Esc clear"));
    rig.send(b"\r");
    assert!(rig.app.wrap);
}

#[test]
fn a_press_beside_the_list_changes_nothing_of_it() {
    let options = ["the first of two rather long options", "and the other one, just as long"];
    let font = Setting::choice("Font", options, |a: &Editor| a.status, Msg::Status);
    let page = SettingsView::new("Settings", vec![SettingsSection::new("Editor", vec![font])]);
    let mut rig = Rig::open(80, 20, page);
    let (_, y) = rig.at("›");
    // the box's own border, then the line between the sections and the list
    let line = rig.row(y).chars().enumerate().filter(|&(_, c)| c == '│').nth(1);
    let (line, _) = line.expect("the sections' column");
    for x in 3..=i32::try_from(line).expect("a column") {
        rig.click((x, y));
        assert_eq!(rig.app.status, 1, "a press at {x}");
    }
    assert!(rig.ui.is_open(rig.page));
}

#[test]
fn an_arrow_brings_a_number_from_outside_its_range_inside() {
    let mut rig = Rig::new();
    for (from, arrow, to) in [(-500, "›", 100), (-500, "‹", 100), (5000, "›", 2000)] {
        rig.app.delay = from;
        rig.frame();
        let (_, y) = rig.at("ms");
        let row = rig.row(y);
        let x = row.chars().take_while(|&c| c.to_string() != arrow).count() as i32;
        rig.click((x, y));
        assert_eq!(rig.app.delay, to, "from {from} by {arrow}");
    }
}

#[test]
fn what_is_too_long_is_cut_inside_the_box() {
    let title = "a title much too long for the box it stands on";
    let mut rig = Rig::open(40, 20, SettingsView::new(title, sections()));
    let (_, top) = rig.at("×");
    assert!(rig.row(top).trim_end().ends_with("…  × ╮"), "{:?}", rig.row(top));
    rig.send(b"nothing is called anything like this at all");
    let (_, y) = rig.at("No settings match");
    assert!(rig.row(y).trim_end().ends_with("…│"), "{:?}", rig.row(y));
    assert!(rig.shows("…▏"));
}

fn drafted() -> SettingsView<Editor> {
    SettingsView::new("Settings", sections()).draft(|| Msg::Save, || Msg::Cancel)
}

#[test]
fn a_draft_is_saved_or_cancelled_once_whatever_the_way_out() {
    type Way = fn(&mut Rig);
    let ways: [(&str, Way, bool); 9] = [
        ("Ctrl+S", |r| r.send(b"\x13"), true),
        ("Tab, Enter", |r| r.send(b"\t\r"), true),
        ("Save", |r| r.click(r.at(" Save ")), true),
        ("Cancel", |r| r.click(r.at(" Cancel ")), false),
        ("Tab, Tab, Enter", |r| r.send(b"\t\t\r"), false),
        ("Esc", |r| r.send(ESCAPE), false),
        ("the cross", |r| r.click((r.at(" × ").0 + 1, r.at(" × ").1)), false),
        ("beside the box", |r| r.click((0, 0)), false),
        (
            "the app",
            |r| {
                r.ui.close(r.page);
                r.frame();
            },
            false,
        ),
    ];
    for (name, way, kept) in ways {
        let mut rig = Rig::open(100, 30, drafted());
        rig.send(b" ");
        way(&mut rig);
        rig.frame();
        let want = if kept { (1, 0) } else { (0, 1) };
        assert_eq!((rig.app.saved, rig.app.cancelled), want, "{name}");
        assert_eq!(rig.app.closed, 1, "{name}");
        assert!(!rig.ui.is_open(rig.page), "{name}");
    }
}

#[test]
fn a_draft_in_a_layout_stays_and_answers_again_after_a_change() {
    let mut ui = Rig::blank(90, 24);
    let root = ui.root(Container::column());
    let page = ui.add(root, drafted());
    ui.style_mut(page).expect("added").grow = 1.0;
    let mut rig = Rig::wired(ui, page);
    rig.send(b"\x13");
    rig.send(b"\x13");
    assert_eq!((rig.app.saved, rig.app.cancelled), (1, 0), "once");
    rig.send(b" ");
    rig.send(ESCAPE);
    assert_eq!((rig.app.saved, rig.app.cancelled), (1, 1));
    rig.ui.remove(rig.page);
    rig.frame();
    assert_eq!((rig.app.saved, rig.app.cancelled), (1, 1), "already answered");
}

fn themes() -> Rig {
    let names = (1..=12).map(|i| format!("Theme {i}."));
    let list = Setting::list("Theme", names, |a: &Editor| a.status, Msg::Pick);
    let more =
        (1..=20).map(|i| Setting::toggle(format!("Option {i}"), |_: &Editor| false, Msg::Wrap));
    let items = std::iter::once(list).chain(more).collect();
    let page = SettingsView::new("Settings", vec![SettingsSection::new("All", items)]);
    Rig::open(100, 24, page)
}

#[test]
fn keys_and_clicks_choose_in_a_list_and_the_view_follows() {
    let mut rig = themes();
    rig.send(RIGHT);
    assert_eq!(rig.app.picked, [2]);
    rig.send(b"\x1b[F");
    assert_eq!(rig.app.picked, [2, 11]);
    assert!(rig.shows("Theme 12.") && !rig.shows("Theme 5."));
    rig.send(b"\x1b[H");
    assert!(rig.shows("Theme 1."));
    rig.click(rig.at("Theme 4."));
    rig.click(rig.at("Theme 4."));
    assert_eq!(rig.app.picked, [2, 11, 0, 3], "a click on the value is no choice");
}

#[test]
fn the_wheel_over_a_list_scrolls_it_then_the_page_and_chooses_nothing() {
    let mut rig = themes();
    let at = rig.at("Theme 3.");
    for _ in 0..5 {
        rig.mouse(MouseKind::WheelDown, 0, at);
    }
    assert!(rig.shows("Theme 12.") && rig.shows("Theme 6.") && !rig.shows("Theme 5."));
    assert!(rig.shows("Theme    "), "the page has not moved");
    rig.mouse(MouseKind::WheelDown, 0, at);
    assert!(!rig.shows("Theme    "));
    assert!(rig.app.picked.is_empty());
}

#[test]
fn a_narrow_page_drops_the_sections_and_gives_a_wide_control_its_own_row() {
    let rig = Rig::open(34, 30, SettingsView::new("Settings", sections()));
    let (_, title) = rig.at("Status bar");
    let (_, control) = rig.at(" Top  Bottom  Off ");
    assert_eq!(control, title + 1);
    assert_eq!(rig.row(title).chars().filter(|&c| c == '│').count(), 2, "only the box's");
}

#[test]
fn the_row_under_the_pointer_is_lit_apart_from_the_chosen_one() {
    let mut rig = Rig::new();
    let ground = |rig: &Rig, (x, y): (i32, i32)| rig.ui.screen().get(x, y).expect("there").bg;
    let (chosen, other) = (rig.at("Word wrap"), rig.at("Vim keys"));
    let before = ground(&rig, other);
    rig.mouse(MouseKind::Motion, 3, other);
    assert_ne!(ground(&rig, other), before);
    assert_ne!(ground(&rig, other), ground(&rig, chosen));
}

#[test]
fn a_low_view_keeps_the_lists_value_on_screen() {
    for (width, height) in [(100, 19), (100, 16), (100, 12), (50, 12)] {
        let names = (1..=9).map(|i| format!("Theme {i}."));
        let list = Setting::list("Theme", names, |a: &Editor| a.status, Msg::Pick)
            .description("Each one shows as you move to it, and Cancel puts the old one back.");
        let page = SettingsView::new("Settings", vec![SettingsSection::new("All", vec![list])])
            .draft(|| Msg::Save, || Msg::Cancel);
        let mut rig = Rig::open(width, height, page);
        for _ in 0..8 {
            rig.send(RIGHT);
            let value = format!("Theme {}.", rig.app.status + 1);
            assert!(rig.shows(&value), "{width}x{height}: {value}");
        }
    }
}

#[test]
fn a_long_value_stays_in_its_column() {
    let long = "a value that is very much longer than its room";
    for width in [80, 74, 50, 40] {
        let options = [long, "short"];
        let choice = Setting::choice("Which", options, |a: &Editor| a.status, Msg::Pick);
        let section = SettingsSection::new("All", vec![choice]);
        let mut rig = Rig::open(width, 20, SettingsView::new("Settings", vec![section]));
        rig.app.status = 0;
        rig.ui.invalidate(rig.page);
        rig.frame();
        let (x, y) = rig.at("›");
        let row: Vec<char> = rig.row(y).chars().collect();
        let borders: Vec<usize> = (0..row.len()).filter(|&i| row[i] == '│').collect();
        let left = borders[borders.len() - 2];
        let start = row.iter().position(|&c| c == '‹').expect("the other arrow");
        assert!(start > left && usize::try_from(x).expect("a column") < borders[borders.len() - 1]);
        assert!(rig.shows("…"), "{width}");
        for x in 0..=i32::try_from(left).expect("a column") {
            rig.click((x, y));
        }
        assert!(rig.app.picked.is_empty(), "{width}");
    }
}

#[test]
fn the_originals_look_has_no_buttons_for_tab_to_reach() {
    let mut rig = Rig::open(100, 30, drafted());
    let mut settings = rig.ui.overlay_settings();
    settings.original_look = true;
    rig.ui.set_overlay_settings(settings);
    rig.frame();
    rig.send(b"\t\r");
    assert_eq!((rig.app.saved, rig.app.cancelled), (0, 0));
}

#[test]
fn the_wheel_where_the_list_was_finds_nothing_after_a_search_without_a_match() {
    let page = || {
        let names = (1..=9).map(|i| format!("Theme {i}."));
        let list = Setting::list("Theme", names, |a: &Editor| a.status, Msg::Pick);
        Rig::open(
            100,
            30,
            SettingsView::new("Settings", vec![SettingsSection::new("All", vec![list])]),
        )
    };
    // after the frame that shows nothing matches, and before it
    let mut rig = page();
    let at = rig.at("Theme 1.");
    rig.send(b"zz");
    rig.mouse(MouseKind::WheelDown, 0, at);
    let mut rig = page();
    let mut keys = KeyParser::new();
    keys.feed(b"zz", 0);
    while let Some(key) = keys.read_key() {
        rig.ui.dispatch_key(&mut rig.app, &key);
    }
    rig.mouse(MouseKind::WheelDown, 0, at);
}

#[test]
fn a_draft_page_shown_again_answers_again() {
    let mut ui = Rig::blank(90, 24);
    let root = ui.root(Container::column());
    let page = ui.add(root, drafted());
    ui.style_mut(page).expect("added").grow = 1.0;
    let mut rig = Rig::wired(ui, page);
    for shown in 1..=3 {
        rig.send(ESCAPE);
        assert_eq!((rig.app.saved, rig.app.cancelled), (shown - 1, shown), "cancel, {shown}");
        rig.ui.detach(page);
        rig.ui.attach(root, page);
        rig.frame();
        rig.send(b"\x13");
        assert_eq!((rig.app.saved, rig.app.cancelled), (shown, shown), "save, {shown}");
        rig.ui.detach(page);
        rig.ui.attach(root, page);
        rig.frame();
    }
}

#[test]
fn without_a_search_line_typing_does_nothing_and_esc_closes() {
    let mut page = SettingsView::new("Settings", sections());
    page.search = false;
    let mut rig = Rig::open(100, 30, page);
    assert!(!rig.shows("Search settings"));
    assert!(rig.shows("Word wrap"));
    rig.send(b"vim");
    rig.send(BACKSPACE);
    assert_eq!(rig.page().filter(), "");
    assert_eq!(rig.selected(), "Word wrap");
    rig.send(b" ");
    assert!(rig.app.wrap);
    rig.send(ESCAPE);
    assert!(!rig.ui.is_open(rig.page));
}

#[test]
fn a_filter_the_app_set_narrows_a_page_without_a_search_line() {
    let mut page = SettingsView::new("Settings", sections());
    page.search = false;
    page.set_filter("wrap");
    let mut rig = Rig::open(100, 30, page);
    assert_eq!(rig.selected(), "Word wrap");
    rig.send(b" ");
    assert!(rig.app.wrap);
    rig.send(ESCAPE);
    assert!(!rig.ui.is_open(rig.page));
}

#[test]
fn a_page_without_a_search_line_starts_its_list_higher_in_both_looks() {
    for original_look in [false, true] {
        let drawn = |search: bool| {
            let mut ui = Rig::blank(100, 30);
            ui.set_overlay_settings(OverlaySettings { original_look, ..ui.overlay_settings() });
            ui.root(Container::column());
            let mut page = SettingsView::new("Settings", sections());
            page.search = search;
            let page = ui.open(page);
            Rig::wired(ui, page)
        };
        let (with, without) = (drawn(true), drawn(false));
        assert!(!without.shows("Search settings"));
        assert!(without.at("Word wrap").1 < with.at("Word wrap").1, "{original_look}");
        // the rule under the search line goes with it; only the original draws one
        let joints = |rig: &Rig| (0..30).filter(|&y| rig.row(y).contains('├')).count();
        assert_eq!(joints(&without) + usize::from(original_look), joints(&with));
    }
}

#[test]
fn a_setting_described_anew_leaves_the_page_where_it_is() {
    let items = (1..=30)
        .map(|i| Setting::toggle(format!("Option {i}."), |_: &Editor| false, Msg::Wrap))
        .collect();
    let page = SettingsView::new("Long", vec![SettingsSection::new("All", items)]);
    let mut rig = Rig::open(80, 24, page);
    for _ in 0..19 {
        rig.send(DOWN);
    }
    // up again: the chosen setting is in the middle, which is no place a new page would choose
    for _ in 0..3 {
        rig.send(UP);
    }
    let (chosen, next) = (rig.at("Option 17."), rig.at("Option 18."));
    let mut describe = |title: &str, text: &str| {
        let done = rig.ui.with(&mut rig.app, rig.page, |page, _| page.describe(title, text));
        rig.frame();
        assert_eq!(rig.at("Option 17."), chosen);
        assert_eq!(rig.selected(), "Option 17.");
        (done, rig.shows(text), rig.at("Option 18.").1 - next.1)
    };
    assert_eq!(describe("Option 17.", "~/there"), (Some(true), true, 1));
    assert_eq!(describe("Option 17.", ""), (Some(true), true, 0));
    assert_eq!(describe("Option 99.", "nowhere"), (Some(false), false, 0));
}

#[test]
fn a_setting_described_anew_is_searched_anew_and_the_chosen_one_stays() {
    let mut rig = Rig::new();
    rig.ui.with(&mut rig.app, rig.page, |page, _| {
        page.set_filter("vim");
        // found now, and above the one chosen
        assert!(page.describe("Word wrap", "Not in vim."));
    });
    rig.frame();
    assert!(rig.shows("Word wrap"));
    assert_eq!(rig.selected(), "Vim keys");
    rig.ui.with(&mut rig.app, rig.page, |page, _| page.describe("Word wrap", "Long lines."));
    rig.frame();
    assert!(!rig.shows("Word wrap"));
    assert_eq!(rig.selected(), "Vim keys");
}
