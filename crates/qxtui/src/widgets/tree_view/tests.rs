use super::{TreeEvent, TreeItem, TreeView};
use crate::core::{App, Id, Ui};
use crate::terminal::keys::{Key, KeyEvent};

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
    // no mouse has moved: no row is lit
    let screen = desk.ui.screen();
    assert!((0..6).all(|y| screen.get(0, y).unwrap().bg.is_default()));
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
