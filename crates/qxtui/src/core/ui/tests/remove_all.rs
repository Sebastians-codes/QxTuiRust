//! Removing many at once: the same as one by one, and a long list from its front.

use std::time::{Duration, Instant};

use super::*;
use crate::terminal::MouseKind;

#[derive(Default)]
struct Told {
    log: Log,
}

impl App for Told {
    type Msg = String;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: String) {
        self.log.borrow_mut().push(format!("update {msg}"));
    }

    fn focus_changed(&mut self, ui: &mut Ui<Self>, to: Option<WidgetId>) {
        let name = to.and_then(|id| name_of(ui, id));
        self.log.borrow_mut().push(format!("focus {name:?}"));
    }
}

/// Writes down everything that says who was told what.
struct Item {
    name: u32,
    log: Log,
    takes: bool,
}

impl Styled for Item {}

impl Widget<Told> for Item {
    type Event = String;

    fn flags(&self) -> Flags {
        Flags { focusable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Told>, canvas: &mut Canvas<'_>) {
        let ch = char::from_digit(self.name % 36, 36).unwrap();
        if let Some(at) = canvas.cell(0, 0) {
            *at = Cell::new(ch, crate::Color::palette(7), crate::Color::DEFAULT);
        }
    }

    fn mounted(&mut self, cx: &mut Cx<'_, Told, String>) {
        cx.ui.every(0, Duration::from_millis(10));
    }

    fn tick(&mut self, _cx: &mut Cx<'_, Told, String>, _key: u32, _cycle: i64) {
        self.log.borrow_mut().push(format!("tick {}", self.name));
    }

    fn detached(&mut self, cx: &mut Cx<'_, Told, String>) {
        self.log.borrow_mut().push(format!("detached {}", self.name));
        cx.ui.emit(format!("gone {}", self.name));
    }

    fn child(&mut self, _cx: &mut Cx<'_, Told, String>, _from: WidgetId, event: &dyn Any) -> bool {
        let said = event.downcast_ref::<String>().map_or("?", String::as_str);
        self.log.borrow_mut().push(format!("{said} heard by {}", self.name));
        self.takes
    }

    fn descendant_focused(&mut self, cx: &mut Cx<'_, Told, String>, focused: WidgetId) {
        let focused = name_of(&cx.ui, focused);
        self.log.borrow_mut().push(format!("{focused:?} focused under {}", self.name));
    }
}

fn name_of(ui: &Ui<Told>, id: WidgetId) -> Option<u32> {
    let slot = &ui.store.slots[ui.store.find(id)?];
    let widget = slot.widget.as_deref()?;
    (widget as &dyn Any).downcast_ref::<Item>().map(|item| item.name)
}

struct Dice(u64);

impl Dice {
    /// A number under `n`.
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

struct Scene {
    app: Told,
    ui: Ui<Told>,
    screen: TerminalScreen,
    ids: Vec<WidgetId>,
}

impl Scene {
    fn frame(&mut self) {
        let mut out = Vec::new();
        self.ui.frame(&mut self.app, &mut out);
        self.screen.feed(&out);
    }

    fn item(&self, name: usize, dice: &mut Dice) -> Item {
        Item { name: name as u32, log: self.app.log.clone(), takes: dice.roll(8) == 0 }
    }

    /// A random tree with overlays some widgets opened, one hidden, a focused widget and a
    /// hovered one. The same seed gives the same scene.
    fn new(dice: &mut Dice) -> Self {
        let mut ui = Ui::new(20, 12);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let screen = TerminalScreen::new(20, 12);
        let mut scene = Self { app: Told::default(), ui, screen, ids: Vec::new() };
        let root = scene.item(0, dice);
        let root = scene.ui.root(root);
        scene.ids.push(root.into());
        for name in 1..2 + dice.roll(30) {
            let item = scene.item(name, dice);
            // near the top more often than not, for long lists
            let under = dice.roll(scene.ids.len());
            let under = scene.ids[dice.roll(under + 1)];
            let id = if dice.roll(8) == 0 && name > 1 {
                let owner = Scene::typed(&scene.ui, under);
                scene.ui.with(&mut scene.app, owner, |_, cx| cx.ui.open(item)).unwrap()
            } else {
                scene.ui.add(under, item)
            };
            scene.ids.push(id.into());
        }
        scene.frame();
        if dice.roll(6) == 0 {
            let id = scene.ids[dice.roll(scene.ids.len())];
            scene.ui.hide(id);
        }
        let id = scene.ids[dice.roll(scene.ids.len())];
        scene.ui.focus(id);
        let (x, y) = (dice.roll(20) as i32, dice.roll(12) as i32);
        let kind = MouseKind::Motion;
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
        scene.ui.dispatch_mouse(&mut scene.app, &event);
        scene.frame();
        scene.app.log.borrow_mut().clear();
        scene
    }

    fn typed(ui: &Ui<Told>, id: WidgetId) -> Id<Item> {
        assert!(ui.store.find(id).is_some());
        id.cast()
    }

    /// Four more items, under the first widget that is still there.
    fn add(&mut self, dice: &mut Dice, first: usize) {
        for name in first..first + 4 {
            if let Some(&id) = self.ids.iter().find(|&&id| self.ui.store.find(id).is_some()) {
                let item = self.item(name, dice);
                self.ui.add(id, item);
            }
        }
    }

    /// Everything that can be seen of it, over a few frames.
    fn state(&mut self) -> Vec<String> {
        let mut seen = Vec::new();
        for _ in 0..3 {
            self.frame();
            self.ui.clock_mut().advance(Duration::from_millis(10));
        }
        seen.append(&mut self.app.log.borrow_mut());
        let name = |id: Option<WidgetId>| id.and_then(|id| name_of(&self.ui, id));
        seen.push(format!("focused {:?}", name(self.ui.focused())));
        seen.push(format!("hovered {:?}", name(self.ui.store.hovered)));
        for (n, &id) in self.ids.iter().enumerate() {
            let children: Vec<_> = self.ui.children(id).map(|c| name(Some(c))).collect();
            let layout = self.ui.store.find(id).map(|i| {
                let node = self.ui.store.slots[i].node;
                self.ui.layout.children(node).len()
            });
            seen.push(format!("{n}: {:?} {children:?} {layout:?}", self.ui.rect(id)));
        }
        for y in 0..12 {
            seen.push((0..20).map(|x| self.screen.get(x, y).ch).collect());
        }
        seen
    }
}

#[test]
fn many_at_once_leave_what_one_by_one_leaves() {
    for seed in 1..3000u64 {
        let seed = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut ran = Vec::new();
        for at_once in [false, true] {
            let mut dice = Dice(seed);
            let mut scene = Scene::new(&mut dice);
            // some twice, some under others, in any order
            let count = dice.roll(scene.ids.len() + 4);
            let gone: Vec<_> = (0..count).map(|_| scene.ids[dice.roll(scene.ids.len())]).collect();
            if at_once {
                scene.ui.remove_all(gone);
            } else {
                for id in gone {
                    scene.ui.remove(id);
                }
            }
            // added before anyone has heard, into places just freed
            scene.add(&mut dice, 100);
            let mut seen = scene.state();
            scene.add(&mut dice, 104);
            seen.extend(scene.state());
            ran.push(seen);
        }
        let [one, all] = &ran[..] else { unreachable!() };
        assert_eq!(one, all, "seed {seed}");
    }
}

#[test]
fn what_is_left_takes_the_room_of_what_went() {
    let mut ui: Ui<Told> = Ui::new(20, 6);
    let root = ui.root(Container::column());
    let list = ui.add(root, Container::column());
    let rows = ["one", "two", "three"].map(|text| ui.add(list, Label::new(text).height(1)));
    let foot = ui.add(root, Label::new("foot").height(1));
    let mut app = Told::default();
    ui.frame(&mut app, &mut Vec::new());
    // a layout that moves nothing: from here only what a removal touches is laid out
    ui.style_mut(foot);
    ui.frame(&mut app, &mut Vec::new());

    ui.remove_all([rows[0]]);
    ui.frame(&mut app, &mut Vec::new());
    let tops = [ui.rect(rows[1]).y, ui.rect(rows[2]).y, ui.rect(foot).y];
    assert_eq!(tops, [0, 1, 2]);
}

/// How long it takes to take `rows` rows out of a list, front first.
fn front_first(rows: usize, at_once: bool) -> Duration {
    let mut ui: Ui<Told> = Ui::new(80, 24);
    let root = ui.root(Container::column());
    let ids: Vec<_> = (0..rows).map(|_| ui.add(root, Label::new("row"))).collect();
    let mut app = Told::default();
    ui.frame(&mut app, &mut Vec::new());
    let start = Instant::now();
    if at_once {
        ui.remove_all(ids);
    } else {
        for id in ids {
            ui.remove(id);
        }
    }
    let took = start.elapsed();
    assert_eq!(ui.children(root).count(), 0);
    took
}

#[test]
#[ignore = "a coarse bench, run by name with --release"]
fn a_long_list_goes_in_a_time_that_grows_with_its_length() {
    for rows in [8_000, 32_000, 128_000] {
        let all = front_first(rows, true);
        let one = (rows <= 32_000).then(|| front_first(rows, false));
        println!("{rows} rows: at once {all:?}, one by one {one:?}");
    }
}
