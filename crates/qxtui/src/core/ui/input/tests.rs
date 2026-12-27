use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::anim::Clock;
use crate::core::canvas::Canvas;
use crate::core::{Cx, Styled, View, Widget};
use crate::widgets::Container;

type Log = Rc<RefCell<Vec<String>>>;

#[derive(Default)]
struct Keys {
    log: Log,
    /// The key `key_preview` keeps.
    previewed: Option<char>,
    paste: bool,
}

impl App for Keys {
    type Msg = ();

    const CATCHES_WIDGET_ERRORS: bool = true;

    fn widget_error(&mut self, _ui: &mut Ui<Self>, _id: WidgetId, what: &str) {
        self.log.borrow_mut().push(format!("error {what}"));
    }

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}

    fn key_preview(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        self.previewed == Some(key.ch)
    }

    fn on_key(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.log.borrow_mut().push(format!("app {:?}", key.key));
    }

    fn on_key_release(&mut self, _ui: &mut Ui<Self>, key: &KeyEvent) {
        self.log.borrow_mut().push(format!("app up {}", key.ch));
    }

    fn on_paste(&mut self, _ui: &mut Ui<Self>, text: &str) -> bool {
        self.log.borrow_mut().push(format!("app paste {text}"));
        self.paste
    }

    fn focus_changed(&mut self, ui: &mut Ui<Self>, to: Option<WidgetId>) {
        assert_eq!(ui.focused(), to);
        self.log.borrow_mut().push(format!("focus {}", to.is_some()));
    }
}

/// Focusable; writes down what it hears under its name.
struct Sink {
    name: char,
    log: Log,
    takes: bool,
    focusable: bool,
}

impl Styled for Sink {}

impl Widget<Keys> for Sink {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Keys>, _canvas: &mut Canvas<'_>) {}

    fn flags(&self) -> Flags {
        Flags { focusable: self.focusable, ..Flags::default() }
    }

    fn key(&mut self, _cx: &mut Cx<'_, Keys, ()>, key: &KeyEvent) -> bool {
        self.log.borrow_mut().push(format!("key {} {}", self.name, key.ch));
        // a sink handed '!' breaks
        assert!(key.ch != '!', "broken");
        self.takes
    }

    fn key_release(&mut self, _cx: &mut Cx<'_, Keys, ()>, key: &KeyEvent) -> bool {
        self.log.borrow_mut().push(format!("up {} {}", self.name, key.ch));
        self.takes
    }

    fn descendant_focused(&mut self, cx: &mut Cx<'_, Keys, ()>, focused: WidgetId) {
        assert_eq!(cx.ui.focused(), Some(focused));
        self.log.borrow_mut().push(format!("inside {}", self.name));
    }
}

struct Rig {
    app: Keys,
    ui: Ui<Keys>,
}

impl Rig {
    fn new() -> Self {
        let mut ui = Ui::new(20, 5);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        Self { app: Keys::default(), ui }
    }

    fn sink(&self, name: char) -> Sink {
        Sink { name, log: self.app.log.clone(), takes: true, focusable: true }
    }

    fn frame(&mut self) {
        self.ui.frame(&mut self.app, &mut Vec::new());
        self.log();
    }

    fn press(&mut self, key: KeyEvent) -> Vec<String> {
        self.ui.dispatch_key(&mut self.app, &key);
        self.log()
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.app.log.borrow_mut())
    }
}

fn typed(c: char) -> KeyEvent {
    let mut key = KeyEvent::of(Key::Char);
    key.ch = c;
    key
}

#[test]
fn a_key_goes_to_the_preview_then_the_focused_widget_then_the_app() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let outer = rig.ui.add(root, rig.sink('o'));
    let mut inner = rig.sink('i');
    inner.takes = false;
    let inner = rig.ui.add(outer, inner);
    rig.ui.focus(inner);
    rig.frame();

    // the widget around the focused one is never offered it
    assert_eq!(rig.press(typed('a')), ["key i a", "app Char"]);
    rig.app.previewed = Some('b');
    assert!(rig.press(typed('b')).is_empty());
    rig.ui.get_mut(inner).unwrap().takes = true;
    assert_eq!(rig.press(typed('c')), ["key i c"]);
}

#[test]
fn a_key_handler_that_panics_is_reported_and_keeps_the_key_from_the_app() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let sink = rig.ui.add(root, rig.sink('i'));
    rig.ui.focus(sink);
    rig.frame();

    assert_eq!(rig.press(typed('!')), ["key i !", "error broken"]);
    // the widget is still there
    assert_eq!(rig.press(typed('a')), ["key i a"]);
}

#[test]
fn a_release_goes_to_the_focused_widget_then_the_app_and_is_no_press() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let sink = rig.ui.add(root, rig.sink('s'));
    rig.ui.focus(sink);
    rig.frame();

    let mut up = typed('w');
    up.kind = KeyKind::Release;
    assert_eq!(rig.press(up), ["up s w"]);
    rig.ui.get_mut(sink).unwrap().takes = false;
    assert_eq!(rig.press(up), ["up s w", "app up w"]);
}

#[test]
fn tab_walks_the_focusable_widgets_in_tree_order_and_back() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let box_ = rig.ui.add(root, Container::column());
    let a = rig.ui.add(box_, rig.sink('a'));
    let mut plain = rig.sink('p');
    plain.focusable = false;
    rig.ui.add(box_, plain);
    let b = rig.ui.add(box_, rig.sink('b'));
    let c = rig.ui.add(root, rig.sink('c'));

    let tab = KeyEvent::of(Key::Tab);
    let back = KeyEvent::of(Key::BackTab);
    rig.press(tab);
    assert_eq!(rig.ui.focused(), Some(a.into()));
    rig.press(back);
    assert_eq!(rig.ui.focused(), Some(c.into()));
    rig.press(tab);
    rig.press(tab);
    assert_eq!(rig.ui.focused(), Some(b.into()));
    rig.ui.blur();
    rig.press(back);
    assert_eq!(rig.ui.focused(), Some(c.into()));
}

#[test]
fn without_tab_cycling_tab_is_a_key_like_any_other() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    rig.ui.add(root, rig.sink('a'));
    rig.ui.tab_cycles_focus(false);
    assert_eq!(rig.press(KeyEvent::of(Key::Tab)), ["app Tab"]);
    assert_eq!(rig.ui.focused(), None);
}

#[test]
fn a_disabled_widget_hears_nothing_is_passed_over_and_loses_the_focus() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let a = rig.ui.add(root, rig.sink('a'));
    let group = rig.ui.add(root, Container::column());
    let b = rig.ui.add(group, rig.sink('b'));
    let c = rig.ui.add(root, rig.sink('c'));
    rig.ui.focus(b);
    rig.frame();

    rig.ui.set_enabled(group, false);
    assert_eq!(rig.ui.focused(), None);
    rig.press(KeyEvent::of(Key::Tab));
    assert_eq!(rig.ui.focused(), Some(a.into()));
    rig.press(KeyEvent::of(Key::Tab));
    assert_eq!(rig.ui.focused(), Some(c.into()));
    // focus given it anyway: its keys go past it
    rig.ui.focus(b);
    assert_eq!(rig.press(typed('x')).last().map(String::as_str), Some("app Char"));
    assert!(!rig.ui.send_key(&mut rig.app, b, &typed('x')));
    // nor does switching something else on take it away
    rig.ui.set_enabled(c, false);
    rig.ui.focus(b);
    rig.ui.set_enabled(c, true);
    assert_eq!(rig.ui.focused(), Some(b.into()));
}

#[test]
fn a_widget_that_leaves_the_screen_gives_the_focus_up() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let group = rig.ui.add(root, Container::column());
    let a = rig.ui.add(group, rig.sink('a'));
    rig.ui.focus(a);
    rig.frame();

    rig.ui.detach(group);
    assert_eq!(rig.ui.focused(), None);
    assert_eq!(rig.press(typed('x')), ["focus false", "app Char"]);
}

#[test]
fn what_lies_around_both_ends_is_told_and_painted_again() {
    let mut rig = Rig::new();
    let root = rig.ui.root(Container::column());
    let left = rig.ui.add(root, rig.sink('l'));
    let a = rig.ui.add(left, rig.sink('a'));
    let right = rig.ui.add(root, rig.sink('r'));
    let b = rig.ui.add(right, rig.sink('b'));
    rig.frame();
    let painted = |rig: &Rig| [left, right].map(|id| rig.ui.paint_count(id));

    rig.ui.focus(a);
    rig.ui.dispatch_key(&mut rig.app, &typed('k'));
    assert_eq!(rig.log(), ["inside l", "focus true", "key a k"]);
    rig.frame();
    let before = painted(&rig);
    rig.ui.focus(b);
    rig.frame();
    assert_eq!(painted(&rig), before.map(|n| n + 1));

    // no change: nothing said
    rig.ui.focus(b);
    rig.ui.blur();
    rig.ui.blur();
    assert_eq!(rig.press(typed('k')), ["focus false", "app Char"]);
}

#[test]
fn a_paste_is_the_apps_unless_it_is_left_to_be_typed() {
    let mut rig = Rig::new();
    assert!(!rig.ui.dispatch_paste(&mut rig.app, "one"));
    rig.app.paste = true;
    assert!(rig.ui.dispatch_paste(&mut rig.app, "two"));
    assert_eq!(rig.log(), ["app paste one", "app paste two"]);
}
