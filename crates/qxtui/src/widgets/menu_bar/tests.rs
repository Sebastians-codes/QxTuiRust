use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use super::{BarButton, BarEvent, Menu, MenuBar};
use crate::anim::Clock;
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{App, Id, MenuItem, Ui};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::Container;

#[derive(Default)]
struct Mine {
    ran: Vec<&'static str>,
}

impl App for Mine {
    type Msg = &'static str;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: &'static str) {
        self.ran.push(msg);
    }
}

fn file() -> Menu<Mine> {
    Menu::new("File", |_| {
        vec![MenuItem::new("New", "new"), MenuItem::separator(), MenuItem::new("Quit", "quit")]
    })
}

fn menu(title: &str, rows: &'static [&'static str]) -> Menu<Mine> {
    Menu::new(title, move |_| rows.iter().map(|&row| MenuItem::new(row, row)).collect())
}

fn two() -> MenuBar<Mine> {
    MenuBar::new([file(), menu("Edit", &["Copy"])])
}

struct Desk {
    app: Mine,
    ui: Ui<Mine>,
    bar: Id<MenuBar<Mine>>,
}

impl Desk {
    fn new(bar: MenuBar<Mine>, width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::column());
        let bar = ui.add(root, bar);
        ui.add(root, Container::column().grow(1.0));
        ui.on(bar, |event| {
            Some(match event {
                BarEvent::Search => "search",
                BarEvent::Leading(0) => "back",
                BarEvent::Leading(_) => "forward",
                BarEvent::Trailing(_) => "toggle",
            })
        });
        let mut desk = Self { app: Mine::default(), ui, bar };
        desk.frames();
        desk
    }

    fn frames(&mut self) {
        for _ in 0..3 {
            self.ui.frame(&mut self.app, &mut Vec::new());
        }
    }

    fn bar(&mut self) -> &mut MenuBar<Mine> {
        self.ui.get_mut(self.bar).unwrap()
    }

    fn set_menus(&mut self, menus: impl IntoIterator<Item = Menu<Mine>>) {
        MenuBar::set_menus(&mut self.ui, self.bar, menus);
    }

    fn open(&self) -> Option<usize> {
        self.ui.get(self.bar).unwrap().open_index()
    }

    fn mouse(&mut self, kind: MouseKind, button: i32, x: i32, y: i32) {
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
        self.frames();
    }

    fn move_to(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Motion, 3, x, y);
    }

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, 0, x, y);
        self.mouse(MouseKind::Release, 0, x, y);
    }

    fn send(&mut self, key: KeyEvent) {
        self.ui.dispatch_key(&mut self.app, &key);
        self.frames();
    }

    fn key(&mut self, key: Key) {
        self.send(KeyEvent::of(key));
    }

    fn row(&self, y: i32) -> String {
        let screen = self.ui.screen();
        let row: String = (0..screen.width()).map(|x| screen.get(x, y).unwrap().ch()).collect();
        row.trim_end().to_owned()
    }

    fn column(&self, y: i32, what: char) -> Option<i32> {
        self.row(y).chars().position(|c| c == what).map(|x| x as i32)
    }
}

#[test]
fn open_on_hover_opens_at_rest_and_closes_when_the_pointer_leaves() {
    let mut bar = two();
    bar.open_on_hover = true;
    let mut desk = Desk::new(bar, 40, 10);
    desk.move_to(3, 0);
    assert_eq!(desk.open(), Some(0));
    desk.move_to(9, 0);
    assert_eq!(desk.open(), Some(1));
    desk.move_to(9, 2);
    assert_eq!(desk.open(), Some(1));
    desk.move_to(30, 8);
    assert_eq!(desk.open(), None);
    assert_eq!(desk.ui.overlay_count(), 0);

    desk.move_to(3, 0);
    // the click meant to open it keeps it open
    desk.click(3, 0);
    assert_eq!(desk.open(), Some(0));
    desk.move_to(30, 8);
    assert_eq!(desk.open(), Some(0));
    desk.click(4, 4);
    assert_eq!(desk.app.ran, ["quit"]);
}

#[test]
fn a_tag_menu_shows_its_title_and_asks_for_its_rows_each_time_it_opens() {
    let projects = Rc::new(RefCell::new(vec!["edq"]));
    let listed = projects.clone();
    let mut tag = Menu::new("qxtui", move |_: &Mine| {
        listed.borrow().iter().map(|&p| MenuItem::new(p, p)).collect()
    });
    tag.tag = true;
    tag.letter = false;
    let mut desk = Desk::new(MenuBar::new([tag, menu("File", &["New"])]), 40, 10);
    assert!(desk.row(0).starts_with("  qxtui   File"), "{}", desk.row(0));
    let ground = |x| desk.ui.screen().get(x, 0).unwrap().bg;
    assert_ne!(ground(30), ground(2));

    projects.borrow_mut().push("hyq");
    desk.bar().set_title(0, "hyq");
    desk.frames();
    assert!(desk.row(0).starts_with("  hyq   File"), "{}", desk.row(0));
    desk.click(2, 0);
    let all: String = (0..10).map(|y| desk.row(y)).collect();
    assert!(all.contains("edq") && all.contains("hyq"), "{all}");
    desk.click(30, 5);
    // File moved with the shorter tag
    desk.click(9, 0);
    assert_eq!(desk.open(), Some(1));
}

#[test]
fn without_open_on_hover_resting_opens_nothing() {
    let mut desk = Desk::new(two(), 40, 10);
    desk.move_to(3, 0);
    assert_eq!(desk.open(), None);
}

#[test]
fn a_click_drops_the_menu_and_a_row_runs() {
    let mut desk = Desk::new(two(), 40, 10);
    assert_eq!(desk.row(0), "  File  Edit");
    desk.click(3, 0);
    assert_eq!(desk.open(), Some(0));
    assert!(desk.row(2).contains("New"));
    assert!(desk.row(3).contains('├'));
    assert!(desk.row(4).contains("Quit"));
    desk.click(4, 4);
    assert_eq!(desk.app.ran, ["quit"]);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (None, 0));
}

#[test]
fn with_a_menu_down_moving_along_the_bar_switches_menus() {
    let mut desk = Desk::new(two(), 40, 10);
    desk.click(3, 0);
    desk.move_to(9, 0);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(1), 1));
    assert!(desk.row(2).contains("Copy"));
    desk.key(Key::Left);
    assert_eq!(desk.open(), Some(0));
    desk.key(Key::Escape);
    assert_eq!(desk.open(), None);
}

#[test]
fn f10_and_alt_with_a_letter_open_from_the_keyboard() {
    let mut desk = Desk::new(two(), 40, 10);
    desk.key(Key::F10);
    assert_eq!(desk.open(), Some(0));
    desk.key(Key::Enter);
    assert_eq!(desk.app.ran, ["new"]);

    let alt_e = KeyEvent { ch: 'e', alt: true, ..KeyEvent::of(Key::Char) };
    desk.send(alt_e);
    assert_eq!(desk.open(), Some(1));
    desk.key(Key::F10);
    assert_eq!(desk.open(), None);
}

#[test]
fn a_bar_without_shortcuts_or_disabled_leaves_the_keys() {
    let mut bar = two();
    bar.shortcuts = false;
    let mut desk = Desk::new(bar, 40, 10);
    desk.key(Key::F10);
    assert_eq!(desk.open(), None);

    let mut desk = Desk::new(two(), 40, 10);
    desk.ui.set_enabled(desk.bar, false);
    desk.key(Key::F10);
    assert_eq!(desk.open(), None);
}

#[test]
fn a_submenu_takes_left_and_right_before_the_bar_does() {
    let tools = Menu::new("Tools", |_: &Mine| {
        vec![MenuItem::sub("More", vec![MenuItem::new("Ping", "ping")])]
    });
    let mut desk = Desk::new(MenuBar::new([tools, menu("Edit", &["Copy"])]), 40, 10);
    desk.key(Key::F10);
    desk.key(Key::Right);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(0), 2));
    // on a row with nothing beside it, Right in a submenu goes nowhere
    desk.key(Key::Right);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(0), 2));
    desk.key(Key::Left);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(0), 1));
    desk.key(Key::Left);
    assert_eq!(desk.open(), Some(1));
}

#[test]
fn a_hovered_menu_stays_while_the_pointer_is_in_a_submenu() {
    let tools = Menu::new("Tools", |_: &Mine| {
        // the first row is the menu's choice already, and only a move onto a row opens it
        vec![
            MenuItem::new("Run", "run"),
            MenuItem::sub("More", vec![MenuItem::new("Ping", "ping")]),
        ]
    });
    let mut bar = MenuBar::new([tools]);
    bar.open_on_hover = true;
    let mut desk = Desk::new(bar, 40, 10);
    desk.move_to(3, 0);
    desk.move_to(4, 3);
    assert_eq!(desk.ui.overlay_count(), 2);
    let x = desk.column(3, 'P').expect("the submenu's row");
    desk.move_to(x, 3);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(0), 2));
    desk.move_to(30, 8);
    assert_eq!((desk.open(), desk.ui.overlay_count()), (None, 0));
}

fn title_bar(back: Rc<Cell<bool>>) -> MenuBar<Mine> {
    let mut bar = two();
    bar.search = Some("myproject".to_owned());
    let mut left = BarButton::new("←");
    left.tooltip = Some("Go Back".to_owned());
    left.enabled = back.get();
    let mut right = BarButton::new("→");
    right.tooltip = Some("Go Forward".to_owned());
    bar.leading = vec![left, right];
    let mut toggle = BarButton::new("◧");
    toggle.tooltip = Some("Toggle Left Bar".to_owned());
    toggle.icon_off = Some("□".to_owned());
    toggle.on = Some(true);
    bar.trailing = vec![toggle];
    bar
}

#[test]
fn it_can_carry_a_search_box_in_the_middle_with_buttons() {
    let mut desk = Desk::new(title_bar(Rc::default()), 80, 6);
    assert!(desk.row(0).starts_with("  File  Edit"));
    let at = desk.column(0, '⌕').unwrap();
    assert!((30..=40).contains(&at), "{at}");
    assert!(desk.row(0).contains("⌕ myproject"));
    let (left, right) = (desk.column(0, '←').unwrap(), desk.column(0, '→').unwrap());
    assert!(left < at && right < at);
    assert_eq!(desk.column(0, '◧'), Some(78));

    desk.click(at + 3, 0);
    assert_eq!(desk.app.ran, ["search"]);
    // disabled: nothing
    desk.click(left, 0);
    desk.click(right, 0);
    assert_eq!(desk.app.ran, ["search", "forward"]);
    desk.click(78, 0);
    assert_eq!(desk.app.ran, ["search", "forward", "toggle"]);
    desk.bar().trailing[0].on = Some(false);
    desk.frames();
    assert!(desk.row(0).contains('□'));
    desk.move_to(78, 0);
    assert_eq!(desk.bar().hovered_tooltip(), Some("Toggle Left Bar"));
}

#[test]
fn narrow_shrinks_the_search_box_to_its_icon_and_keeps_menus_and_buttons() {
    let mut desk = Desk::new(title_bar(Rc::default()), 30, 6);
    let row = desk.row(0);
    assert!(row.starts_with("  File  Edit"), "{row}");
    assert!(!row.contains("myproject"));
    assert!(row.contains('←') && row.contains('◧'), "{row}");
    desk.click(desk.column(0, '⌕').unwrap(), 0);
    assert_eq!(desk.app.ran, ["search"]);
}

#[test]
fn replacing_the_menus_keeps_an_open_one_and_left_and_right_walk_the_new() {
    let tools = || menu("Tools", &["Ping", "Pong"]);
    let mut desk = Desk::new(two(), 40, 10);
    desk.click(3, 0);
    desk.set_menus([menu("File", &["New"]), tools(), menu("Edit", &["Copy"])]);
    desk.frames();
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(0), 1));
    assert!(desk.row(2).contains("New"));

    desk.key(Key::Right);
    assert_eq!(desk.open(), Some(1));
    assert!(desk.row(2).contains("Ping"));
    desk.key(Key::Right);
    assert_eq!(desk.open(), Some(2));
    desk.key(Key::Left);
    assert_eq!(desk.open(), Some(1));
    assert!(desk.row(2).contains("Ping"));

    // an open menu follows its title when menus are put before it
    desk.key(Key::Escape);
    MenuBar::open(&mut desk.ui, &mut desk.app, desk.bar, Some(2));
    desk.frames();
    assert_eq!(desk.open(), Some(2));
    desk.set_menus([
        menu("Run", &["Start"]),
        menu("File", &["New"]),
        tools(),
        menu("Edit", &["Copy"]),
    ]);
    desk.frames();
    assert_eq!((desk.open(), desk.ui.overlay_count()), (Some(3), 1));
    assert!(desk.row(2).contains("Copy"));

    desk.set_menus([menu("Run", &["Start"])]);
    desk.frames();
    assert_eq!((desk.open(), desk.ui.overlay_count()), (None, 0));
}

#[test]
fn buttons_show_their_tooltips_and_menus_have_none() {
    let mut desk = Desk::new(title_bar(Rc::default()), 40, 10);
    let at = desk.column(0, '◧').unwrap();
    desk.move_to(at, 0);
    desk.ui.clock_mut().advance(Duration::from_secs(2));
    desk.frames();
    let all: String = (0..10).map(|y| desk.row(y)).collect();
    assert!(all.contains("Toggle Left Bar"), "{all}");
    desk.move_to(2, 0);
    desk.ui.clock_mut().advance(Duration::from_secs(2));
    desk.frames();
    assert_eq!(desk.ui.overlay_count(), 0);
}

#[test]
fn a_key_before_the_menu_is_drawn_does_not_scroll_it() {
    let mut desk = Desk::new(two(), 40, 10);
    desk.ui.dispatch_key(&mut desk.app, &KeyEvent::of(Key::F10));
    desk.ui.dispatch_key(&mut desk.app, &KeyEvent::of(Key::Down));
    desk.frames();
    assert!(desk.row(2).contains("New"), "{}", desk.row(2));
}

#[test]
fn an_open_menu_follows_a_bar_that_layout_moves() {
    let mut ui: Ui<Mine> = Ui::new(30, 12);
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    let root = ui.root(Container::column());
    ui.add(root, Container::column().grow(1.0));
    let bar = ui.add(root, two());
    ui.add(root, Container::column().height(6));
    let mut desk = Desk { app: Mine::default(), ui, bar };
    desk.frames();
    desk.click(2, 5);
    assert!(desk.row(6).contains('╭'), "{:?}", desk.row(6));

    desk.ui.resize(30, 14);
    desk.frames();

    assert!(desk.row(8).contains('╭'), "{:?}", desk.row(8));
}

#[test]
fn it_stands_on_the_theme_s_bar() {
    let mut desk = Desk::new(two(), 40, 4);
    for theme in [Theme::NIGHT, Theme::very_vague()] {
        desk.ui.set_theme(theme.clone());
        desk.frames();
        let bar = theme.get(ThemeRole::Bar);
        assert!((0..40).all(|x| desk.ui.screen().get(x, 0).unwrap().bg == bar));
    }
}
