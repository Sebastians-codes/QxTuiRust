//! Toasts: where they stand, how long, and what they leave alone.

use super::*;
use crate::core::theme::ThemeRole;
use crate::core::{Toast, ToastKind, ToastPlacement};
use crate::render::frame::BoxStyle;
use crate::widgets::Picker;

const MS: Duration = Duration::from_millis(1);

/// An empty screen whose clock goes on by a millisecond a frame.
fn desk(width: i32, height: i32) -> Rig {
    let (mut rig, _) = Rig::new(width, height);
    rig.step = MS;
    rig
}

fn of(kind: ToastKind, text: &str) -> Toast {
    Toast { kind, ..Toast::from(text) }
}

impl Rig {
    fn toast(&mut self, toast: impl Into<Toast>) {
        self.ui.toast(toast);
        self.frame();
    }

    fn after(&mut self, wait: Duration) {
        let step = std::mem::replace(&mut self.step, wait);
        self.frame();
        self.step = step;
    }

    /// The box of the front overlay.
    fn boxed(&self) -> Rect {
        self.box_at(self.ui.overlay_count() - 1)
    }

    fn box_at(&self, layer: usize) -> Rect {
        self.ui.box_of(&self.app, self.ui.overlays.root(layer)).expect("it has a box")
    }

    fn role(&self, role: ThemeRole) -> Color {
        self.ui.theme().get(role)
    }
}

#[test]
fn a_toast_goes_by_itself_and_a_new_one_takes_its_place() {
    let mut rig = desk(40, 12);
    rig.toast("saved");
    assert!(rig.anywhere("saved"));

    rig.toast("again");
    assert_eq!(rig.ui.overlay_count(), 1);
    assert!(rig.anywhere("again") && !rig.anywhere("saved"));

    rig.after(Duration::from_millis(2490));
    assert!(rig.anywhere("again"));
    rig.after(Duration::from_millis(10));
    assert_eq!(rig.ui.overlay_count(), 0);
    assert!(!rig.anywhere("again"));
}

#[test]
fn a_toast_stays_as_long_as_it_is_told() {
    let mut rig = desk(40, 6);
    rig.toast(Toast { lasts: 500 * MS, ..Toast::from("saved") });
    rig.after(498 * MS);
    assert!(rig.anywhere("saved"));
    rig.after(2 * MS);
    assert!(!rig.anywhere("saved"));
}

#[test]
fn a_toast_looks_like_a_tooltip_with_its_kind_on_the_frame() {
    let mut rig = desk(40, 12);
    rig.toast(of(ToastKind::Error, "boom"));

    // ten columns with the frame and the icon, in the middle of forty
    assert_eq!((rig.ch(15, 8), rig.fg(15, 8)), ('╭', rig.role(ThemeRole::Danger)));
    assert_eq!((rig.ch(17, 9), rig.fg(17, 9)), ('✗', rig.role(ThemeRole::Danger)));
    assert_eq!((rig.ch(19, 9), rig.fg(19, 9)), ('b', rig.role(ThemeRole::Text)));
    assert_eq!(rig.bg(19, 9), rig.role(ThemeRole::PanelBg));
}

#[test]
fn each_kind_of_toast_has_its_colour_and_icon() {
    for (kind, role, icon) in [
        (ToastKind::Info, ThemeRole::Accent, 'i'),
        (ToastKind::Success, ThemeRole::Success, '✓'),
        (ToastKind::Warning, ThemeRole::Warning, '!'),
        (ToastKind::Error, ThemeRole::Danger, '✗'),
    ] {
        assert_eq!((kind.role(), kind.icon()), (role, icon));
    }
}

#[test]
fn a_long_toast_wraps_and_is_not_cut() {
    let mut rig = desk(40, 12);
    let text = "merge failed: CONFLICT in src/app.cs and two other files";
    rig.toast(of(ToastKind::Error, text));

    let left = (0..40).find(|&x| rig.ch(x, 7) == '╭').expect("two lines, so it is four high");
    assert_eq!(rig.ch(left, 10), '╰');
    assert!(rig.anywhere("two other files"));
}

#[test]
fn a_toast_of_too_many_lines_ends_in_an_ellipsis() {
    let mut rig = desk(30, 12);
    rig.toast("one\r\ntwo  \nthree\nfour and\nfive and six and seven");
    assert_eq!(rig.boxed().h, 6);
    assert!(rig.anywhere(" two ") && rig.anywhere(" four and five and six… "), "{}", rig.row(9));
}

#[test]
fn a_toast_wraps_by_the_columns_its_text_takes() {
    let mut rig = desk(30, 10);
    rig.toast("日本語 ".repeat(12));
    let boxed = rig.boxed();
    assert!(boxed.w <= 30 && boxed.h > 3, "{boxed:?}");
}

#[test]
fn a_toast_takes_the_border_it_is_given() {
    let mut rig = desk(40, 12);
    rig.toast(Toast { frame: BoxStyle::SINGLE, ..Toast::from("note") });
    assert_eq!((rig.ch(15, 8), rig.fg(15, 8)), ('┌', rig.role(ThemeRole::Accent)));
}

#[test]
fn a_toast_is_a_desktop_notice_only_when_asked_for() {
    let mut rig = desk(40, 12);
    let sent = Rc::<RefCell<Vec<(String, String)>>>::default();
    let into = sent.clone();
    rig.ui.set_notifier(move |title, body| into.borrow_mut().push((title.into(), body.into())));
    let took = || std::mem::take(&mut *sent.borrow_mut());
    let notice = |title: &str, body: &str| vec![(title.to_owned(), body.to_owned())];

    rig.ui.toast(Toast { desktop: true, ..of(ToastKind::Success, "saved") });
    assert_eq!(took(), notice("qxtui", "saved"));
    rig.ui.toast("quiet");
    assert_eq!(took(), []);

    rig.ui.set_desktop_toasts(true);
    rig.ui.toast(of(ToastKind::Warning, "loud"));
    assert_eq!(took(), notice("qxtui", "loud"));

    rig.ui.set_desktop_title("editor");
    rig.ui.toast("named");
    rig.ui.toast(Toast { desktop_title: Some("build".into()), ..Toast::from("own") });
    assert_eq!(took(), [notice("editor", "named"), notice("build", "own")].concat());
}

#[test]
fn a_toast_sits_where_the_app_puts_toasts() {
    let mut rig = desk(60, 20);
    rig.toast("saved");
    let centre = rig.boxed();
    assert_eq!((centre.x, centre.y), ((60 - centre.w) / 2, 20 - centre.h - 1));

    // the one that is up moves too
    rig.ui.set_toast_placement(ToastPlacement::TopRight);
    rig.frame();
    let corner = rig.boxed();
    assert_eq!((corner.x, corner.y), (60 - corner.w - 1, 1));
    assert_eq!((rig.ch(corner.x, 1), rig.ch(centre.x, centre.y)), ('╭', 'T'));

    // beside twenty columns the app keeps free
    rig.ui.set_toast_placement(ToastPlacement::BottomCenter);
    rig.ui.set_toast_area(|_, screen| Rect::new(20, 0, screen.w - 20, screen.h));
    rig.frame();
    let beside = rig.boxed();
    assert_eq!(beside.x, 20 + (40 - beside.w) / 2);
}

#[test]
fn the_area_for_toasts_follows_the_apps_state_and_one_too_small_counts_for_nothing() {
    let mut rig = desk(60, 20);
    // the app's lines stand in for the width of its sidebar
    rig.ui.set_toast_area(|cx, screen| {
        let side = cx.app.said.len() as i32 * 20;
        Rect::new(side, 0, screen.w - side, screen.h)
    });
    rig.toast("saved");
    assert_eq!(rig.boxed().x, 24);
    rig.app.said.push(String::new());
    rig.frame();
    assert_eq!(rig.boxed().x, 34);
    assert_eq!(rig.ch(34, 16), '╭');
    rig.app.said.extend([String::new(), String::new()]);
    rig.frame();
    assert_eq!(rig.boxed().x, 24);
}

#[test]
fn a_toast_follows_the_screens_size() {
    let mut rig = desk(40, 12);
    rig.toast("merge failed: CONFLICT in src/app.cs and two other files");
    assert_eq!(rig.boxed().h, 4);
    rig.ui.resize(80, 30);
    rig.frame();
    assert_eq!((rig.boxed().y, rig.boxed().h), (26, 3));
    // smaller than any box: nothing, or in the original's look what fits of its frame
    for original_look in [false, true] {
        let settings = OverlaySettings { original_look, ..rig.ui.overlay_settings() };
        rig.ui.set_overlay_settings(settings);
        rig.ui.resize(3, 2);
        rig.frame();
        let frame = if original_look { Rect::new(0, 0, 3, 2) } else { Rect::default() };
        assert_eq!(rig.boxed(), frame);
        rig.ui.resize(1, 1);
        rig.frame();
    }
}

fn at_top(rig: &mut Rig) {
    rig.ui.set_overlay_settings(OverlaySettings { at_top: true, ..rig.ui.overlay_settings() });
}

#[test]
fn at_the_top_a_toast_lies_right_below_the_open_dialog() {
    let mut rig = desk(60, 20);
    at_top(&mut rig);
    let picker = rig.ui.open(Picker::new("branch", ["one", "two"].map(str::to_owned).to_vec()));
    rig.toast(of(ToastKind::Error, "cannot delete the current branch"));
    assert_eq!(rig.boxed().y, rig.box_at(0).bottom());
    assert_eq!(rig.ch(rig.boxed().x, rig.boxed().y), '╭');
    rig.ui.close(picker);
    rig.frame();
    assert_eq!((rig.boxed().y, rig.ch(rig.boxed().x, 0)), (0, '╭'));
}

#[test]
fn at_the_top_a_menu_moves_no_toast() {
    let mut rig = desk(60, 20);
    at_top(&mut rig);
    rig.ui.open(menu(vec![item("one")], 1, 18));
    rig.toast("saved");
    assert_eq!(rig.boxed().y, 0);
}

#[test]
fn at_the_top_alone_a_toast_has_the_first_row() {
    let mut rig = desk(60, 20);
    at_top(&mut rig);
    rig.toast("saved");
    assert_eq!(rig.boxed().y, 0);
}

#[test]
fn a_toast_stays_in_front_of_what_is_opened_or_raised_after_it() {
    let mut rig = desk(40, 12);
    let below = rig.open(floating("below", "l"));
    rig.toast("saved");
    let toast = rig.top();
    let above = rig.open(floating("above", "l"));
    rig.ui.open(menu(vec![item("one")], 1, 1));
    rig.frame();
    assert_eq!(rig.top(), toast);
    for id in [below, above] {
        rig.ui.bring_to_front(id);
        rig.frame();
        assert_eq!(rig.top(), toast);
    }
    assert!(rig.anywhere("saved"));
}

#[test]
fn a_press_on_a_toast_reaches_what_is_under_it() {
    let (mut rig, base) = Rig::new(40, 12);
    rig.step = MS;
    // also before a frame has shown it
    rig.ui.toast("saved");
    rig.click(17, 9);
    assert_eq!(base.clicks.get(), 1);
    rig.click(17, 9);
    assert_eq!(base.clicks.get(), 2);
    assert!(rig.anywhere("saved"));

    // nor does it keep a menu from closing
    rig.ui.open(menu(vec![item("one")], 1, 1));
    rig.frame();
    rig.click(17, 9);
    assert_eq!((rig.ui.overlay_count(), base.clicks.get()), (1, 2));
}

#[test]
fn a_toast_leaves_the_keyboard_where_it_is_when_it_comes_and_when_it_goes() {
    let mut rig = desk(40, 12);
    rig.ui.focus(rig.under);
    rig.toast("saved");
    assert_eq!(rig.ui.focused(), Some(rig.under));
    rig.ui.blur();
    rig.toast("again");
    assert_eq!(rig.ui.focused(), None);
    rig.after(3000 * MS);
    assert_eq!((rig.ui.overlay_count(), rig.ui.focused()), (0, None));
}

#[test]
fn a_dialog_closed_under_a_toast_gives_the_keyboard_back() {
    let mut rig = desk(60, 20);
    rig.ui.focus(rig.under);
    let field = with_field(&mut rig);
    rig.toast("saved");
    assert_eq!(rig.ui.focused(), Some(field.into()));
    let dialog = rig.ui.overlay_at(0).unwrap();
    rig.ui.close(dialog);
    rig.after(3000 * MS);
    assert_eq!(rig.ui.focused(), Some(rig.under));
}

#[test]
fn a_toast_leaves_the_hover_and_a_resting_pointer_alone() {
    let (mut rig, _) = resting();
    rig.ui.set_tooltip(rig.under, "tip");
    rig.move_to(30, 3);
    rig.after(200 * MS);
    rig.toast(Toast { lasts: 50 * MS, ..Toast::from("saved") });
    rig.after(60 * MS);
    assert_eq!(rig.ui.store.hovered, Some(rig.under));
    assert!(!rig.anywhere("saved") && !rig.anywhere("tip"));
    // 300 ms after the pointer came to rest, not after the toast
    rig.after(40 * MS);
    assert!(rig.anywhere("tip"));
}

#[test]
fn a_toast_unfolds_and_folds_by_the_clock_of_the_ui() {
    let mut rig = desk(40, 12);
    rig.ui.set_overlay_settings(OverlaySettings { animate: true, ..rig.ui.overlay_settings() });
    rig.toast("saved");
    assert!(!rig.anywhere("saved") && rig.ui.overlays.animating());
    rig.after(200 * MS);
    assert!(rig.anywhere("saved") && !rig.ui.overlays.animating());
    rig.after(2300 * MS);
    assert_eq!(rig.ui.overlay_count(), 0);
    assert!(rig.ui.overlays.animating());
    rig.after(200 * MS);
    assert!(!rig.anywhere("saved") && !rig.ui.overlays.animating());
}

#[test]
fn a_copy_says_how_many_characters_a_person_would_count() {
    let mut rig = desk(40, 12);
    let copied = Rc::<RefCell<Vec<String>>>::default();
    let into = copied.clone();
    rig.ui.set_clipboard(move |text| into.borrow_mut().push(text.into()), || None);

    rig.ui.copy_silently("abc");
    rig.ui.copy("");
    assert_eq!(rig.ui.overlay_count(), 0);
    rig.ui.copy("abc");
    assert_eq!(rig.ui.overlay_count(), 1);
    assert_eq!(*copied.borrow(), ["abc", "abc"]);

    let family = "👨\u{200D}👩\u{200D}👧";
    for (text, says) in [
        ("abc", "i copied 3 characters │"),
        ("x", "i copied 1 character │"),
        ("e\u{301}", "i copied 1 character │"),
        (family, "i copied 1 character │"),
        ("a\r\nb日", "i copied 4 characters │"),
    ] {
        rig.ui.copy(text);
        rig.frame();
        assert!(rig.anywhere(says), "{text:?}");
    }
}

#[test]
fn a_field_says_what_it_copied_and_cuts_without_a_word() {
    let mut rig = desk(40, 12);
    rig.ui.set_clipboard(|_| {}, || None);
    let root = rig.ui.root(Container::column());
    let field = rig.ui.add(root, TextField::new());
    rig.ui.focus(field);
    let ctrl = |ch| KeyEvent { ctrl: true, ..KeyEvent::of_char(ch) };
    for ch in "grün".chars() {
        rig.key(&typed(ch));
    }
    rig.key(&ctrl('a'));
    rig.key(&ctrl('x'));
    assert_eq!(rig.ui.overlay_count(), 0);
    for ch in "grün".chars() {
        rig.key(&typed(ch));
    }
    rig.key(&ctrl('a'));
    rig.key(&ctrl('c'));
    assert!(rig.anywhere("copied 4 characters"));
}

#[test]
fn a_fields_menu_says_what_it_copied_and_cuts_without_a_word() {
    let mut rig = desk(40, 12);
    rig.ui.set_clipboard(|_| {}, || None);
    let root = rig.ui.root(Container::column());
    let field = rig.ui.add(root, TextField::new());
    rig.ui.focus(field);
    rig.ui.get_mut(field).unwrap().set_text("abc");
    rig.frame();
    for (row, says) in [("copy", true), ("cut", false)] {
        rig.key(&KeyEvent { ctrl: true, ..KeyEvent::of_char('a') });
        rig.mouse(MouseKind::Press, 2, 1, 0);
        rig.mouse(MouseKind::Release, 2, 1, 0);
        let (x, y) = rig.find(row).expect("the menu is open");
        rig.click(x, y);
        assert_eq!(rig.anywhere("copied 3 characters"), says, "{row}");
        rig.after(3000 * MS);
    }
}

#[test]
fn a_toast_with_no_room_for_its_text_leaves_the_screen_alone() {
    for (width, height, shown) in [(7, 3, true), (6, 3, false), (40, 2, false), (3, 1, false)] {
        let mut rig = desk(width, height);
        let under = rig.ui.root(Rows { log: Rc::default(), count: 9, scrolls: false });
        rig.frame();
        let before: Vec<String> = (0..height).map(|y| rig.row(y)).collect();
        rig.toast("saved");
        let after: Vec<String> = (0..height).map(|y| rig.row(y)).collect();
        assert_eq!(before != after, shown, "{width}x{height}");
        assert_eq!(rig.boxed().is_empty(), !shown, "{width}x{height}");
        // it comes when there is room, and goes at its time
        assert_eq!(rig.ui.overlay_count(), 1);
        rig.ui.resize(40, 8);
        rig.ui.invalidate(under);
        rig.frame();
        assert!(!rig.boxed().is_empty());
        rig.after(Duration::from_secs(3));
        assert_eq!(rig.ui.overlay_count(), 0);
    }
}
