use super::{TreeEvent, TreeItem, TreeView};
use crate::Color;
use crate::anim::Clock;
use crate::core::theme::Theme;
use crate::core::{App, DragData, DropEffect, Id, OverlaySettings, Ui};
use crate::terminal::keys::{Key, KeyEvent};
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::Container;
use std::time::Duration;

type Name = &'static str;

#[derive(Default)]
struct Mine {
    told: Vec<TreeEvent<Name>>,
}

impl App for Mine {
    type Msg = TreeEvent<Name>;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: TreeEvent<Name>) {
        self.told.push(msg);
    }
}

fn leaf(key: Name) -> TreeItem<Name> {
    TreeItem::new(key, key)
}

fn folder(key: Name, children: impl IntoIterator<Item = TreeItem<Name>>) -> TreeItem<Name> {
    children.into_iter().fold(leaf(key), TreeItem::child)
}

/// proj: src (main.cs, lib.cs), readme.md
fn project() -> TreeItem<Name> {
    folder("proj", [folder("src", [leaf("main.cs"), leaf("lib.cs")]), leaf("readme.md")])
}

/// r: a (a1, a2), b, c (c1), d
fn letters() -> TreeItem<Name> {
    folder(
        "r",
        [folder("a", [leaf("a1"), leaf("a2")]), leaf("b"), folder("c", [leaf("c1")]), leaf("d")],
    )
}

struct Desk {
    app: Mine,
    ui: Ui<Mine>,
    tree: Id<TreeView<Name>>,
}

impl Desk {
    fn new(tree: TreeView<Name>, width: i32, height: i32) -> Self {
        let mut ui = Ui::new(width, height);
        let tree = ui.root(tree);
        ui.on(tree, Some);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.focus(tree);
        let mut desk = Self { app: Mine::default(), ui, tree };
        desk.frame();
        desk
    }

    fn frame(&mut self) {
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    fn view(&mut self) -> &mut TreeView<Name> {
        self.ui.get_mut(self.tree).unwrap()
    }

    fn row(&self, y: i32) -> String {
        let screen = self.ui.screen();
        let row: String = (0..screen.width()).map(|x| screen.get(x, y).unwrap().ch()).collect();
        row.trim_end().to_owned()
    }

    fn rows(&mut self) -> Vec<Name> {
        self.view().visible().copied().collect()
    }

    fn marked(&mut self) -> Vec<Name> {
        let view = self.view();
        view.visible().copied().filter(|key| view.is_marked(key)).collect()
    }
}

#[test]
fn a_tree_shows_its_hierarchy_with_glyphs() {
    let desk = Desk::new(TreeView::new(project()), 20, 6);
    assert_eq!(desk.row(0), "▾ proj");
    assert_eq!(desk.row(1), "  ▾ src");
    assert_eq!(desk.row(2), "    · main.cs");
    assert_eq!(desk.row(4), "  · readme.md");
    // no mouse has moved: no row but the cursor's is lit
    let screen = desk.ui.screen();
    assert!((1..6).all(|y| screen.get(0, y).unwrap().bg.is_default()));
}

#[test]
fn a_key_the_tree_uses_takes_the_light_off_a_row_the_pointer_has_left() {
    let mut ui = Ui::new(20, 8);
    let column = ui.root(Container::column());
    let upper = ui.add(column, TreeView::new(letters()).without_root());
    let lower = ui.add(column, TreeView::new(project()));
    for tree in [upper.raw(), lower.raw()] {
        ui.style_mut(tree).unwrap().height = Some(4);
    }
    ui.focus(upper);
    let mut app = Mine::default();
    ui.frame(&mut app, &mut Vec::new());
    let mut send = |ui: &mut Ui<Mine>, kind, y| {
        let event = MouseEvent {
            x: 4,
            y,
            button: if kind == MouseKind::Motion { 3 } else { 0 },
            kind,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        ui.dispatch_mouse(&mut app, &event);
        ui.frame(&mut app, &mut Vec::new());
    };
    let band = |ui: &Ui<Mine>| !ui.screen().get(4, 2).unwrap().bg.is_default();

    send(&mut ui, MouseKind::Motion, 2);
    assert!(band(&ui));
    // the wheel takes the pointer on without a hover: the row stays lit
    send(&mut ui, MouseKind::WheelDown, 6);
    assert!(band(&ui));
    // Right on a leaf changes nothing, but the tree used it and paints again
    ui.focus(upper);
    ui.send_key(&mut Mine::default(), upper, &KeyEvent::of(Key::Down));
    ui.send_key(&mut Mine::default(), upper, &KeyEvent::of(Key::Right));
    ui.frame(&mut Mine::default(), &mut Vec::new());
    assert!(!band(&ui));
}

#[test]
fn a_row_of_the_widget_skips_what_is_folded() {
    let tree = folder("root", [folder("folded", [leaf("hidden")]).collapsed(), leaf("kept")]);
    let mut desk = Desk::new(TreeView::new(tree), 40, 12);
    let view = desk.view();
    assert_eq!(view.node_at(0), Some(&"root"));
    assert_eq!(view.node_at(1), Some(&"folded"));
    assert_eq!(view.node_at(2), Some(&"kept"));
    assert_eq!(view.node_at(3), None);
    assert_eq!(view.node_at(-1), None);
}

#[test]
fn without_its_root_the_children_are_the_top_level() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    assert_eq!(desk.rows(), ["a", "a1", "a2", "b", "c", "c1", "d"]);
    assert_eq!(desk.view().selected(), Some(&"a"));
    assert_eq!(desk.row(1), "  · a1");
}

#[test]
fn moving_the_cursor_by_call_leaves_the_selection_alone() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.view().select_nodes([&"a"]);
    let tree = desk.tree;
    desk.ui.with(&mut desk.app, tree, |view, cx| view.move_cursor_by(cx, 1));
    assert_eq!(desk.view().selected(), Some(&"a1"));
    assert_eq!(desk.marked(), ["a"]);
    assert_eq!(desk.app.told, [TreeEvent::SelectionChanged("a1")]);
}

#[test]
fn cursor_and_selection_stay_on_their_nodes_while_rows_above_open_and_close() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.view().select_nodes([&"b", &"d"]);
    desk.view().set_expanded(&"a", false);
    assert_eq!(desk.view().selected(), Some(&"d"));
    assert_eq!(desk.marked(), ["b", "d"]);
    desk.view().set_expanded(&"a", true);
    desk.view().set_children(&"a", [leaf("a0"), leaf("a1"), leaf("a2"), leaf("a3")]);
    assert_eq!(desk.view().selected(), Some(&"d"));
    assert_eq!(desk.marked(), ["b", "d"]);
}

#[test]
fn closing_a_folder_takes_what_it_hides_out_of_the_selection() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.view().select_nodes([&"b", &"a2"]);
    desk.view().set_expanded(&"a", false);
    assert_eq!(desk.marked(), ["b"]);
    assert_eq!(desk.view().selected(), Some(&"a"));
    // nor does opening it bring them back
    desk.view().set_expanded(&"a", true);
    assert_eq!(desk.marked(), ["b"]);
}

#[test]
fn a_folder_that_hides_all_of_the_selection_is_selected_instead() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.view().select_nodes([&"a1", &"a2"]);
    desk.view().set_expanded(&"a", false);
    assert_eq!(desk.marked(), ["a"]);
    assert_eq!(desk.view().selected(), Some(&"a"));
}

#[test]
fn a_node_that_goes_hands_the_cursor_to_the_next_then_the_one_before_then_its_parent() {
    let children = |keys: &[Name]| keys.iter().map(|&key| leaf(key)).collect::<Vec<_>>();
    let tree = folder("r", [folder("f", [leaf("x"), leaf("y"), leaf("z")]), leaf("g")]);
    let mut desk = Desk::new(TreeView::new(tree), 20, 10);
    desk.view().select_nodes([&"y"]);
    desk.view().set_children(&"f", children(&["x", "z"]));
    assert_eq!(desk.view().selected(), Some(&"z"));
    desk.view().set_children(&"f", children(&["x"]));
    assert_eq!(desk.view().selected(), Some(&"x"));
    desk.view().set_children(&"f", children(&[]));
    assert_eq!(desk.view().selected(), Some(&"f"));
    assert_eq!(desk.marked(), [] as [Name; 0]);
}

#[test]
fn a_reload_of_the_same_keys_keeps_cursor_and_selection() {
    let mut desk = Desk::new(TreeView::new(letters()), 20, 10);
    desk.view().select_nodes([&"a2", &"c1"]);
    let tree = letters();
    desk.view().set_children(&"r", tree.children);
    assert_eq!(desk.view().selected(), Some(&"c1"));
    assert_eq!(desk.marked(), ["a2", "c1"]);
}

#[test]
fn a_selected_folder_above_the_view_marks_the_rows_under_it() {
    let tree = folder("r", [folder("f", [leaf("x"), leaf("y"), leaf("z")]), leaf("g")]);
    let mut desk = Desk::new(TreeView::new(tree).without_root(), 20, 2);
    desk.view().select_nodes([&"f"]);
    let tree = desk.tree;
    desk.ui.with(&mut desk.app, tree, |view, cx| view.scroll_to(cx, 2));
    desk.frame();
    assert!(desk.row(0).starts_with('▏'), "{:?}", desk.row(0));
    assert!(desk.row(1).starts_with('▏'), "{:?}", desk.row(1));
}

#[test]
fn a_selected_row_inside_a_selected_folder_does_not_end_its_mark() {
    let tree = folder("r", [folder("f", [leaf("x"), leaf("y")])]);
    let mut desk = Desk::new(TreeView::new(tree).without_root(), 20, 3);
    desk.view().select_nodes([&"f", &"x"]);
    desk.frame();
    assert!(desk.row(2).starts_with('▏'), "{:?}", desk.row(2));
}

#[test]
fn a_very_long_tree_scrolls_to_any_row() {
    let rows = (0..100_000).map(|i| TreeItem::new(i, format!("row {i}")));
    let tree = rows.fold(TreeItem::new(-1, "root"), TreeItem::child);
    let mut ui: Ui<Long> = Ui::new(20, 5);
    let tree = ui.root(TreeView::new(tree).without_root());
    let mut app = Long;
    ui.frame(&mut app, &mut Vec::new());
    ui.with(&mut app, tree, |view, cx| view.scroll_by(cx, 70_000));
    ui.frame(&mut app, &mut Vec::new());
    assert_eq!(ui.get(tree).unwrap().offset(), 70_000);
    assert_eq!(ui.get(tree).unwrap().node_at(0), Some(&70_000));
    ui.with(&mut app, tree, |view, cx| view.scroll_to_node(cx, &10));
    // out of view: a third of the height above it
    assert_eq!(ui.get(tree).unwrap().offset(), 9);
}

struct Long;

impl App for Long {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

#[test]
fn keys_move_open_close_and_activate() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 10);
    let tree = desk.tree;
    let press = |desk: &mut Desk, key| {
        let key = KeyEvent::of(key);
        let used = desk.ui.with(&mut desk.app, tree, |view, cx| view.handle_key(cx, &key));
        assert_eq!(used, Some(true));
        desk.frame();
    };
    press(&mut desk, Key::Down);
    press(&mut desk, Key::Left);
    assert_eq!(desk.rows(), ["proj", "src", "readme.md"]);
    press(&mut desk, Key::Down);
    press(&mut desk, Key::Enter);
    press(&mut desk, Key::Left);
    press(&mut desk, Key::Right);
    assert_eq!(
        desk.app.told,
        [
            TreeEvent::SelectionChanged("src"),
            TreeEvent::Toggled("src"),
            TreeEvent::SelectionChanged("readme.md"),
            TreeEvent::Activated("readme.md"),
            TreeEvent::SelectionChanged("proj"),
            TreeEvent::SelectionChanged("src"),
        ]
    );
}

/// a b c d, the cursor and the selection on a.
fn picked(sticky: bool) -> Desk {
    let root = folder("r", [leaf("a"), leaf("b"), leaf("c"), leaf("d")]);
    let mut tree = TreeView::new(root).without_root();
    tree.sticky_selection = sticky;
    let mut desk = Desk::new(tree, 20, 8);
    desk.view().select_nodes([&"a"]);
    desk
}

impl Desk {
    fn press(&mut self, key: Key) {
        let key = KeyEvent::of(key);
        self.ui.with(&mut self.app, self.tree, |view, cx| view.handle_key(cx, &key)).unwrap();
    }

    fn step(&mut self) {
        self.ui.with(&mut self.app, self.tree, |view, cx| view.move_cursor_by(cx, 1)).unwrap();
    }
}

#[test]
fn a_sticky_selection_stands_while_keys_move_the_cursor() {
    let mut desk = picked(true);
    desk.step();
    desk.view().set_marked(&"b", true);
    desk.press(Key::Down);
    desk.press(Key::Down);
    assert_eq!(desk.view().selected(), Some(&"d"));
    assert_eq!(desk.view().selected_roots(), ["a", "b"]);
}

#[test]
fn a_plain_selection_follows_the_cursor_even_when_sticky() {
    let mut desk = picked(true);
    desk.press(Key::Down);
    desk.press(Key::Down);
    assert_eq!(desk.view().selected_roots(), ["c"]);
}

#[test]
fn keys_replace_a_selection_that_is_not_sticky() {
    let mut desk = picked(false);
    desk.view().select_nodes([&"a", &"b"]);
    desk.press(Key::Down);
    assert_eq!(desk.view().selected_roots(), ["c"]);
}

#[test]
fn a_reload_with_nothing_shows_the_empty_text() {
    let mut tree = TreeView::new(folder("r", [leaf("a"), leaf("b")])).without_root();
    tree.empty_text = Some("empty".to_owned());
    let mut desk = Desk::new(tree, 20, 5);
    assert_eq!(desk.view().node_at(0), Some(&"a"));
    assert_eq!(desk.view().node_at(1), Some(&"b"));
    desk.view().set_root(leaf("nothing here"));
    desk.frame();
    assert_eq!(desk.view().node_at(0), None);
    assert!(desk.row(0).contains("empty"), "{:?}", desk.row(0));
}

#[test]
fn the_content_size_counts_what_is_open_and_its_detail() {
    let root = folder("r", [folder("d", [leaf("file")])]);
    let mut tree =
        TreeView::new(root).without_root().detail(|(): &(), key: &Name, out: &mut String| {
            if *key == "file" {
                out.push_str("12 K");
            }
        });
    // "file" at depth 1: 2 indent + 2 glyph + 4 name + 2 gap + 4 detail, + 1 scrollbar
    assert_eq!(tree.content_size(&(), 100), (15, 2));
}

impl Desk {
    fn send(&mut self, kind: MouseKind, x: i32, y: i32, ctrl: bool, shift: bool) {
        let button = 0;
        let event = MouseEvent { x, y, button, kind, px: -1, py: -1, shift, ctrl, alt: false };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.frame();
    }

    fn click(&mut self, x: i32, y: i32) {
        self.send(MouseKind::Press, x, y, false, false);
        self.send(MouseKind::Release, x, y, false, false);
    }
}

#[test]
fn a_click_on_a_mark_toggles_and_one_on_a_label_selects() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 10);
    desk.click(2, 1);
    assert_eq!(desk.rows(), ["proj", "src", "readme.md"]);
    assert_eq!(desk.view().selected(), Some(&"src"));
    desk.click(4, 2);
    assert_eq!(desk.view().selected(), Some(&"readme.md"));
}

#[test]
fn a_double_click_activates_a_leaf_and_not_a_folder() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 10);
    desk.click(5, 4);
    desk.click(5, 4);
    assert!(desk.app.told.contains(&TreeEvent::Activated("readme.md")));
    desk.app.told.clear();
    desk.click(5, 1);
    desk.click(5, 1);
    assert!(desk.app.told.contains(&TreeEvent::DoubleClicked("src")));
    assert!(!desk.app.told.iter().any(|event| matches!(event, TreeEvent::Activated(_))));
}

#[test]
fn a_click_on_a_node_that_took_anothers_place_is_a_first_click() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.click(5, 1);
    // loaded again, and once more so that each is back in the slot it had
    for _ in 0..2 {
        desk.view().set_children(&"a", [TreeItem::new("a1", "a1"), TreeItem::new("a2", "a2")]);
    }
    desk.frame();
    desk.app.told.clear();
    desk.click(5, 1);
    assert!(!desk.app.told.iter().any(|event| matches!(event, TreeEvent::DoubleClicked(_))));
}

#[test]
fn ctrl_and_shift_presses_pick_several_and_a_plain_click_narrows_them() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    // rows: a a1 a2 b c c1 d
    desk.click(4, 1);
    desk.send(MouseKind::Press, 4, 3, true, false);
    desk.send(MouseKind::Release, 4, 3, true, false);
    assert_eq!(desk.marked(), ["a1", "b"]);
    desk.send(MouseKind::Press, 4, 4, false, true);
    assert_eq!(desk.marked(), ["b", "c"]);
    desk.send(MouseKind::Press, 4, 3, false, false);
    assert_eq!(desk.marked(), ["b", "c"], "all stay for a drag");
    desk.send(MouseKind::Release, 4, 3, false, false);
    assert_eq!(desk.marked(), ["b"]);
}

#[test]
fn a_lost_release_narrows_no_selection() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.click(4, 1);
    desk.send(MouseKind::Press, 4, 3, true, false);
    desk.send(MouseKind::Release, 4, 3, true, false);
    desk.send(MouseKind::Press, 4, 3, false, false);
    // a motion with no button held: the release was lost
    let lost = MouseEvent {
        x: 4,
        y: 3,
        button: 3,
        kind: MouseKind::Motion,
        px: -1,
        py: -1,
        shift: false,
        ctrl: false,
        alt: false,
    };
    desk.ui.dispatch_mouse(&mut desk.app, &lost);
    desk.frame();
    assert_eq!(desk.marked(), ["a1", "b"]);
}

#[test]
fn the_wheel_and_the_scrollbar_move_the_view() {
    let root = folder("r", ["a", "b", "c", "d", "e", "f", "g", "h"].map(leaf));
    let mut desk = Desk::new(TreeView::new(root).without_root(), 10, 4);
    desk.send(MouseKind::WheelDown, 0, 0, false, false);
    assert_eq!(desk.view().offset(), 3);
    desk.send(MouseKind::WheelUp, 0, 0, false, false);
    assert_eq!(desk.view().offset(), 0);
    desk.send(MouseKind::Press, 9, 3, false, false);
    desk.send(MouseKind::Release, 9, 3, false, false);
    assert_eq!(desk.view().offset(), 4);
    assert_eq!(desk.view().selected(), Some(&"a"), "the scrollbar selects nothing");
}

#[test]
fn a_row_dragged_onto_a_folder_is_told_of_with_where() {
    let tree = TreeView::new(project())
        .drag_source(|_: &Mine, keys: &[Name]| {
            let payload = Box::new(keys.to_vec());
            Some(DragData { payload, label: keys.join(" "), ..DragData::default() })
        })
        .accept_drop(|_: &Mine, _, onto: Option<&Name>| match onto {
            Some(&"src") => DropEffect::Move,
            _ => DropEffect::None,
        });
    let mut desk = Desk::new(tree, 20, 10);
    desk.send(MouseKind::Press, 5, 4, false, false);
    desk.send(MouseKind::Motion, 5, 3, false, false);
    desk.send(MouseKind::Motion, 5, 1, false, false);
    desk.send(MouseKind::Release, 5, 1, false, false);
    assert!(desk.app.told.contains(&TreeEvent::Dropped {
        keys: vec!["readme.md"],
        onto: Some("src"),
        effect: DropEffect::Move,
    }));
}

#[test]
fn a_dragged_row_travels_with_the_pointer() {
    let tree = TreeView::new(project()).drag_source(|_: &Mine, keys: &[Name]| {
        let payload = Box::new(keys.to_vec());
        Some(DragData { payload, label: "a label".into(), ..DragData::default() })
    });
    let mut desk = Desk::new(tree, 20, 10);
    desk.frame();
    let pressed = desk.row(4);
    desk.send(MouseKind::Press, 5, 4, false, false);
    desk.send(MouseKind::Motion, 5, 8, false, false);
    desk.frame();
    assert_eq!(desk.row(8), pressed);
}

#[test]
fn a_drag_resting_at_an_edge_scrolls_the_tree() {
    let root = folder("r", ["a", "b", "c", "d", "e", "f", "g", "h"].map(leaf));
    let tree = TreeView::new(root).without_root().drag_source(|_: &Mine, _: &[Name]| {
        Some(DragData { payload: Box::new(()), label: "a".into(), ..DragData::default() })
    });
    let mut desk = Desk::new(tree, 10, 4);
    desk.ui.set_clock(Clock::Virtual(Duration::ZERO));
    desk.send(MouseKind::Press, 1, 1, false, false);
    desk.send(MouseKind::Motion, 1, 3, false, false);
    desk.ui.clock_mut().advance(Duration::from_millis(70));
    desk.frame();
    assert_eq!(desk.view().offset(), 1);
}

fn motion(desk: &mut Desk, x: i32, y: i32) {
    let event = MouseEvent {
        x,
        y,
        button: 3,
        kind: MouseKind::Motion,
        px: -1,
        py: -1,
        shift: false,
        ctrl: false,
        alt: false,
    };
    desk.ui.dispatch_mouse(&mut desk.app, &event);
    desk.frame();
}

impl Desk {
    fn button(&mut self, button: i32, x: i32, y: i32) {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y, button, kind: MouseKind::Press, px, py, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut self.app, &event);
        self.frame();
    }
}

fn lit(desk: &Desk, y: i32) -> bool {
    !desk.ui.screen().get(0, y).unwrap().bg.is_default()
}

#[test]
fn a_row_lights_when_the_pointer_comes_onto_it_from_the_scrollbar() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 6);
    motion(&mut desk, 19, 3);
    assert!(!lit(&desk, 3));
    motion(&mut desk, 4, 3);
    assert!(lit(&desk, 3));
    motion(&mut desk, 19, 3);
    assert!(!lit(&desk, 3));
}

#[test]
fn a_row_lights_when_the_pointer_moves_along_it_after_a_resize() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 6);
    motion(&mut desk, 15, 3);
    assert!(lit(&desk, 3));
    desk.ui.resize(10, 6);
    desk.frame();
    assert!(!lit(&desk, 3));
    motion(&mut desk, 4, 3);
    assert!(lit(&desk, 3));
}

#[test]
fn a_press_the_tree_uses_takes_the_light_off_a_row_the_pointer_has_left() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 6);
    motion(&mut desk, 4, 3);
    assert!(lit(&desk, 3));
    // the back button on the scrollbar, with no motion on the way there
    desk.button(8, 19, 3);
    assert!(!lit(&desk, 3));
}

#[test]
fn a_key_the_tree_uses_lights_the_row_a_press_took_the_pointer_to() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 6);
    motion(&mut desk, 4, 3);
    // the right button is not the tree's: it paints nothing
    desk.button(2, 4, 4);
    assert!(lit(&desk, 3) && !lit(&desk, 4));
    let tree = desk.tree;
    desk.ui.focus(tree);
    // up on the first row changes nothing, but the tree used it
    desk.ui.send_key(&mut desk.app, tree, &KeyEvent::of(Key::Up));
    desk.frame();
    assert!(!lit(&desk, 3) && lit(&desk, 4));
}

#[test]
fn a_click_after_a_new_root_is_a_first_click() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 6);
    let press = |desk: &mut Desk| {
        for kind in [MouseKind::Press, MouseKind::Release] {
            let event = MouseEvent {
                x: 4,
                y: 2,
                button: 0,
                kind,
                px: -1,
                py: -1,
                shift: false,
                ctrl: false,
                alt: false,
            };
            desk.ui.dispatch_mouse(&mut desk.app, &event);
        }
        desk.frame();
    };
    press(&mut desk);
    desk.view().set_root(project());
    desk.frame();
    press(&mut desk);
    let doubled = |desk: &Desk| {
        desk.app.told.iter().filter(|told| matches!(told, TreeEvent::DoubleClicked(_))).count()
    };
    assert_eq!(doubled(&desk), 0);
    press(&mut desk);
    assert_eq!(doubled(&desk), 1);
}

#[test]
fn scrolling_has_the_terminal_move_the_rows_it_keeps() {
    let mut desk = Desk::new(TreeView::new(project()), 20, 4);
    desk.ui.set_hardware_scroll(true);
    let tree = desk.tree;
    let scrolled = |desk: &mut Desk, rows: i32| {
        let mut out = Vec::new();
        desk.ui.with(&mut desk.app, tree, |view, cx| view.scroll_by(cx, rows));
        desk.ui.frame(&mut desk.app, &mut out);
        String::from_utf8(out).unwrap()
    };
    assert!(scrolled(&mut desk, 1).contains("\x1b[1S"));
    assert!(scrolled(&mut desk, -1).contains("\x1b[1T"));
}

#[test]
fn what_a_press_began_ends_with_the_tree_it_was_in() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.view().select_nodes([&"a1", &"b"]);
    desk.frame();
    // on one of several selected: the release would leave it alone selected
    desk.send(MouseKind::Press, 4, 3, false, false);
    desk.view().set_root(letters());
    desk.send(MouseKind::Release, 4, 3, false, false);
    assert_eq!(desk.view().selected_roots(), ["a"]);

    let tall = || folder("r", ["a", "b", "c", "d", "e", "f", "g", "h"].map(leaf));
    let mut desk = Desk::new(TreeView::new(tall()).without_root(), 10, 4);
    desk.send(MouseKind::Press, 9, 0, false, false);
    desk.view().set_root(tall());
    desk.send(MouseKind::Motion, 9, 3, false, false);
    assert_eq!(desk.view().offset(), 0);
}

#[test]
fn the_selected_roots_leave_out_what_lies_inside_another_of_them() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.view().select_nodes([&"a", &"a1", &"c1"]);
    assert_eq!(desk.view().selected_roots(), ["a", "c1"]);
}

#[test]
fn a_press_on_the_scrollbar_column_selects_nothing_when_all_rows_fit() {
    let mut desk = Desk::new(TreeView::new(letters()).without_root(), 20, 10);
    desk.send(MouseKind::Press, 19, 3, false, false);
    desk.send(MouseKind::Motion, 19, 6, false, false);
    desk.send(MouseKind::Release, 19, 6, false, false);
    assert_eq!(desk.view().selected(), Some(&"a"));
    assert_eq!(desk.view().offset(), 0);
    assert!(desk.app.told.is_empty());
}

#[test]
fn a_hint_is_about_one_node_and_there_is_none_below_the_last() {
    let mut desk = Desk::new(TreeView::new(folder("r", [leaf("a")])), 20, 6);
    desk.ui.set_tooltip(desk.tree, "about it");
    let hover = |desk: &mut Desk, y| {
        let event = MouseEvent {
            x: 3,
            y,
            button: 3,
            kind: MouseKind::Motion,
            px: -1,
            py: -1,
            shift: false,
            ctrl: false,
            alt: false,
        };
        desk.ui.dispatch_mouse(&mut desk.app, &event);
        desk.frame();
        desk.ui.rest_deadline().is_some()
    };
    assert!(hover(&mut desk, 0));
    assert!(!hover(&mut desk, 4));
    assert!(hover(&mut desk, 1));

    // shown for one node, it starts over on the next
    desk.ui.set_clock(Clock::Virtual(Duration::from_secs(5)));
    desk.frame();
    assert!(desk.ui.rest_deadline().is_none());
    assert!(hover(&mut desk, 0));
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// A project with `src` shut, its rows proj, src, readme.md, taking drops of its own rows.
fn shut(delay: Option<Duration>) -> Desk {
    let mut tree = TreeView::new(project())
        .drag_source(|_: &Mine, keys: &[Name]| {
            let payload = Box::new(keys.to_vec());
            Some(DragData { payload, label: keys.join(" "), ..DragData::default() })
        })
        .accept_drop(|_: &Mine, _, onto: Option<&Name>| match onto {
            Some(_) => DropEffect::Move,
            None => DropEffect::None,
        });
    if let Some(delay) = delay {
        tree.drag_expand_delay = delay;
    }
    tree.set_expanded(&"src", false);
    Desk::new(tree, 30, 10)
}

impl Desk {
    fn wait(&mut self, time: Duration) {
        self.ui.clock_mut().advance(time);
        self.frame();
        self.frame();
    }

    /// Takes readme.md up and holds it over row `y`.
    fn carry(&mut self, y: i32) {
        self.send(MouseKind::Press, 5, 2, false, false);
        self.send(MouseKind::Motion, 5, 3, false, false);
        self.send(MouseKind::Motion, 6, y, false, false);
    }

    fn open(&mut self) -> bool {
        self.view().is_expanded(&"src") == Some(true)
    }

    fn toggles(&self) -> usize {
        self.app.told.iter().filter(|told| matches!(told, TreeEvent::Toggled(_))).count()
    }
}

#[test]
fn a_folder_under_a_resting_drag_opens_and_then_takes_the_drop() {
    let mut desk = shut(None);
    desk.carry(1);
    assert!(!desk.open());
    desk.wait(ms(700));
    assert!(desk.open());
    assert_eq!(desk.toggles(), 1);
    desk.send(MouseKind::Motion, 6, 2, false, false);
    desk.send(MouseKind::Release, 6, 2, false, false);
    assert!(desk.app.told.contains(&TreeEvent::Dropped {
        keys: vec!["readme.md"],
        onto: Some("main.cs"),
        effect: DropEffect::Move,
    }));
}

#[test]
fn staying_on_a_folder_goes_on_waiting_and_leaving_it_starts_over() {
    let mut desk = shut(None);
    desk.carry(1);
    desk.wait(ms(400));
    // along the row: still the same folder
    desk.send(MouseKind::Motion, 8, 1, false, false);
    assert!(!desk.open());
    desk.wait(ms(200));
    assert!(desk.open());

    let mut desk = shut(None);
    desk.carry(1);
    desk.wait(ms(400));
    desk.send(MouseKind::Motion, 6, 0, false, false);
    desk.send(MouseKind::Motion, 6, 1, false, false);
    desk.wait(ms(400));
    assert!(!desk.open());
    desk.wait(ms(200));
    assert!(desk.open());
}

#[test]
fn a_drag_that_left_the_tree_or_ended_opens_nothing_later() {
    // off the tree's edge
    let mut desk = shut(None);
    desk.carry(1);
    desk.send(MouseKind::Motion, 6, -1, false, false);
    assert!(desk.view().rest_timer.is_none());
    // let go over the folder, and the next drag to rest there waits afresh
    let mut desk = shut(None);
    desk.carry(1);
    desk.send(MouseKind::Release, 6, 1, false, false);
    assert!(desk.view().rest_timer.is_none());
    desk.wait(ms(700));
    assert!(!desk.open());
    desk.carry(1);
    desk.wait(ms(700));
    assert!(desk.open());
    // called off
    let mut desk = shut(None);
    desk.carry(1);
    desk.ui.cancel_drag();
    desk.frame();
    desk.wait(ms(700));
    assert!(!desk.open());
}

#[test]
fn only_a_shut_folder_under_a_drag_starts_a_timer() {
    let mut desk = shut(None);
    desk.carry(2);
    assert!(desk.view().rest_timer.is_none(), "a leaf");
    desk.send(MouseKind::Motion, 6, 0, false, false);
    assert!(desk.view().rest_timer.is_none(), "an open folder");
    desk.send(MouseKind::Motion, 29, 1, false, false);
    assert!(desk.view().rest_timer.is_none(), "the scrollbar's column");
    desk.send(MouseKind::Motion, 6, 1, false, false);
    assert!(desk.view().rest_timer.is_some());

    let mut desk = shut(Some(Duration::ZERO));
    desk.carry(1);
    assert!(desk.view().rest_timer.is_none());
    desk.wait(ms(5000));
    assert!(!desk.open());
}

#[test]
fn a_new_tree_under_a_resting_drag_is_not_opened_by_the_old_wait() {
    let mut desk = shut(None);
    desk.carry(1);
    desk.view().set_root(project());
    desk.view().set_expanded(&"src", false);
    desk.wait(ms(700));
    assert!(!desk.open());
    assert_eq!(desk.toggles(), 0);
}

#[test]
fn the_row_of_the_cursor_can_be_read_without_the_keyboard() {
    for (original_look, ink) in [(false, 231), (true, 232)] {
        let mut tree = TreeView::new(project());
        tree.cursor_visible_unfocused = true;
        let mut ui = Ui::new(12, 6);
        ui.set_theme(Theme::NIGHT);
        ui.set_overlay_settings(OverlaySettings { original_look, ..ui.overlay_settings() });
        ui.root(tree);
        ui.frame(&mut Mine::default(), &mut Vec::new());
        let at = |x| ui.screen().get(x, 0).map(|c| (c.fg, c.bg)).expect("on screen");
        assert_eq!([at(0), at(2)], [(Color::palette(ink), Theme::NIGHT.border); 2]);
    }
}
