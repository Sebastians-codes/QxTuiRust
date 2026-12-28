//! No move may make a loop of parents and openers: walking up, removing and telling must all
//! come to an end.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use super::*;

type Told = Rc<RefCell<Vec<String>>>;

struct Plain;

impl App for Plain {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: ()) {}
}

struct Node(&'static str, Told);

impl Styled for Node {}

impl Widget<Plain> for Node {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, Plain>, _canvas: &mut Canvas<'_>) {}

    fn mounted(&mut self, cx: &mut Cx<'_, Plain, ()>) {
        cx.ui.every(0, Duration::from_millis(10));
    }

    fn tick(&mut self, _cx: &mut Cx<'_, Plain, ()>, _key: u32, _cycle: i64) {
        self.1.borrow_mut().push(format!("tick {}", self.0));
    }

    fn detached(&mut self, cx: &mut Cx<'_, Plain, ()>) {
        self.1.borrow_mut().push(format!("detached {}", self.0));
        // a timer that outlives its widget until the next removal ends it
        if self.0 == "late" {
            cx.ui.every(1, Duration::from_millis(10));
        }
    }

    fn child(&mut self, _cx: &mut Cx<'_, Plain, ()>, _from: WidgetId, _event: &dyn Any) -> bool {
        self.1.borrow_mut().push(format!("{} hears", self.0));
        false
    }
}

struct Scene {
    ui: Ui<Plain>,
    told: Told,
    root: WidgetId,
}

impl Scene {
    fn new() -> Self {
        let told = Told::default();
        let mut ui = Ui::new(20, 12);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Node("root", told.clone())).into();
        Self { ui, told, root }
    }

    fn node(&self, name: &'static str) -> Node {
        Node(name, self.told.clone())
    }

    fn add(&mut self, under: WidgetId, name: &'static str) -> WidgetId {
        let node = self.node(name);
        self.ui.add(under, node).into()
    }

    fn open(&mut self, from: WidgetId, name: &'static str) -> WidgetId {
        let node = self.node(name);
        let id = self.ui.with(&mut Plain, from.cast::<Node>(), |_, cx| cx.ui.open(node));
        id.expect("live").into()
    }

    fn frame(&mut self) {
        self.ui.frame(&mut Plain, &mut Vec::new());
    }

    /// Who hears what `from` says.
    fn said_by(&mut self, from: WidgetId) -> Vec<String> {
        self.frame();
        self.told.borrow_mut().clear();
        self.ui.with(&mut Plain, from.cast::<Node>(), |_, cx| cx.ui.emit(())).expect("live");
        self.told.take()
    }

    /// Walks up from every widget, which must end within the number there are.
    fn assert_no_loop(&self) {
        let slots = &self.ui.store.slots;
        for start in 0..slots.len() {
            if slots[start].flags & LIVE == 0 {
                continue;
            }
            let mut at = Some(start);
            let mut steps = 0;
            while let Some(index) = at {
                steps += 1;
                assert!(steps <= slots.len(), "a loop above slot {start}");
                at = match slots[index].parent {
                    NONE => self.ui.opener(index).and_then(|id| self.ui.store.find(id)),
                    up => Some(up as usize),
                };
            }
            if self.ui.opener(start).is_some() {
                assert_eq!(slots[start].parent, NONE, "an overlay with a parent");
            }
        }
    }
}

#[test]
fn a_child_of_an_overlay_that_a_hidden_one_opened_goes_alone() {
    let mut s = Scene::new();
    let first = s.open(s.root, "first");
    s.ui.hide(first);
    let second = s.open(first, "second");
    s.frame();
    let child = s.add(second, "child");
    s.ui.remove(child);
    s.frame();
    assert!(s.ui.is_open(second));
    assert_eq!(s.ui.children(second).count(), 0);
    // it goes with its opener all the same
    s.ui.remove(first);
    s.frame();
    assert_eq!(s.ui.overlay_count(), 0);
}

#[test]
fn what_an_opener_leaving_the_screen_had_opened_is_closed_and_no_more() {
    let mut s = Scene::new();
    let inner = s.add(s.root, "inner");
    let other = s.add(s.root, "other");
    let first = s.open(inner, "first");
    s.ui.hide(first);
    let hidden_opened = s.open(first, "of a hidden one");
    let shown = s.open(inner, "of inner");
    s.frame();
    s.ui.remove(other);
    assert!(s.ui.is_open(shown) && s.ui.is_open(hidden_opened));
    s.ui.detach(inner);
    assert!(!s.ui.is_open(shown));
    assert!(s.ui.is_open(hidden_opened));
}

#[test]
fn an_overlay_moved_under_its_opener_is_a_child_like_any() {
    for reparent in [true, false] {
        for remove in [true, false] {
            let mut s = Scene::new();
            let opener = s.add(s.root, "opener");
            let overlay = s.open(opener, "overlay");
            s.frame();
            if reparent {
                s.ui.reparent(overlay, opener);
            } else {
                s.ui.attach(opener, overlay);
            }
            assert_eq!(s.ui.overlay_count(), 0);
            assert_eq!(s.ui.parent(overlay), Some(opener));
            s.assert_no_loop();
            assert_eq!(s.said_by(overlay), ["opener hears", "root hears"]);
            if remove {
                s.ui.remove(opener);
            } else {
                s.ui.detach(opener);
            }
            s.frame();
            s.assert_no_loop();
        }
    }
}

#[test]
fn a_hidden_overlay_is_not_taken_into_its_opener_both_ways() {
    let mut s = Scene::new();
    let opener = s.add(s.root, "opener");
    s.frame();
    let overlay = s.open(opener, "overlay");
    s.ui.detach(overlay);
    s.ui.attach(overlay, opener);
    s.assert_no_loop();
    assert_eq!(s.ui.parent(opener), Some(s.root));
    s.ui.remove(opener);
    s.frame();
    assert!(s.ui.store.find(overlay).is_none());
}

#[test]
fn a_hidden_overlay_moved_into_the_tree_is_one_no_longer() {
    let mut s = Scene::new();
    let opener = s.add(s.root, "opener");
    let away = s.add(s.root, "away");
    let overlay = s.open(opener, "overlay");
    s.ui.hide(overlay);
    s.ui.detach(away);
    s.ui.attach(away, overlay);
    s.assert_no_loop();
    s.ui.remove(opener);
    assert!(s.ui.get(overlay.cast::<Node>()).is_some());
    assert_eq!(s.ui.parent(overlay), Some(away));
}

#[test]
fn a_move_that_would_close_a_loop_changes_nothing() {
    for hidden in [false, true] {
        let mut s = Scene::new();
        let opener = s.add(s.root, "opener");
        let first = s.open(opener, "first");
        let child = s.add(first, "child");
        let second = s.open(child, "second");
        let deep = s.add(second, "deep");
        s.frame();
        if hidden {
            s.ui.hide(second);
            s.ui.hide(first);
        }
        let layers = s.ui.overlay_count();
        for (parent, id) in [(child, opener), (deep, opener), (deep, first), (first, opener)] {
            s.ui.attach(parent, id);
            s.ui.reparent(id, parent);
            s.assert_no_loop();
        }
        assert_eq!(s.ui.overlay_count(), layers);
        assert_eq!(s.ui.parent(opener), Some(s.root));
        assert_eq!(s.ui.parent(first), None);
        s.frame();
        let heard = ["child hears", "first hears", "opener hears", "root hears"];
        if !hidden {
            assert_eq!(s.said_by(deep)[..2], ["second hears", "child hears"]);
            assert_eq!(s.said_by(second), heard);
        }
        s.ui.remove(opener);
        s.frame();
        assert_eq!(s.ui.overlay_count(), 0);
        assert!([first, child, second, deep].iter().all(|&id| s.ui.store.find(id).is_none()));
    }
}

#[test]
fn removing_none_that_lives_leaves_the_ticks_in_their_order() {
    let order = |remove: bool| {
        let mut s = Scene::new();
        let gone = s.add(s.root, "late");
        s.frame();
        s.ui.remove(gone);
        s.frame();
        // behind the late one's timer
        for name in ["a", "b", "c", "d", "e"] {
            s.add(s.root, name);
        }
        s.frame();
        if remove {
            s.ui.remove_all([gone]);
        }
        s.told.borrow_mut().clear();
        // the first tick takes a cancelled one out, the second shows what that did
        for _ in 0..2 {
            s.ui.clock_mut().advance(Duration::from_millis(10));
            s.frame();
        }
        s.told.take()
    };
    assert_eq!(order(true), order(false));
}

/// One random run of every move there is.
fn scramble(seed: u64) {
    let mut roll = {
        let mut r = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        move |n: usize| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            (r % n as u64) as usize
        }
    };
    let mut s = Scene::new();
    let mut ids = vec![s.root];
    for _ in 0..60 {
        let a = ids[roll(ids.len())];
        let b = ids[roll(ids.len())];
        match roll(14) {
            0..=2 => ids.push(s.add(a, "n")),
            3 | 4 if s.ui.store.find(a).is_some() => ids.push(s.open(a, "o")),
            5 => s.ui.hide(a),
            6 => _ = s.ui.show(a),
            7 => s.ui.detach(a),
            8 => s.ui.attach(a, b),
            9 => s.ui.reparent(a, b),
            10 => s.ui.remove(a),
            11 => s.ui.remove_all([a, b]),
            12 => s.frame(),
            _ => {}
        }
        s.assert_no_loop();
        let from = ids[roll(ids.len())];
        _ = s.ui.with(&mut Plain, from.cast::<Node>(), |_, cx| cx.ui.emit(()));
        s.told.borrow_mut().clear();
    }
}

#[test]
fn any_moves_in_any_order_come_to_an_end() {
    let (done, ran) = mpsc::channel();
    // a `Ui` stays on its thread, and a loop inside a call can only be watched from outside
    let runs = std::thread::spawn(move || {
        for seed in 0..4000 {
            scramble(seed);
            done.send(seed).unwrap();
        }
    });
    for seed in 0..4000 {
        match ran.recv_timeout(Duration::from_secs(10)) {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("seed {seed} does not end"),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    runs.join().unwrap();
}
