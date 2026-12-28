use super::{KeyEntry, KeyGuide};
use crate::core::{App, Id, Ui};
use crate::testing::TerminalScreen;
use crate::widgets::Container;

struct Mine;

impl App for Mine {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Desk {
    ui: Ui<Mine>,
    screen: TerminalScreen,
}

impl Desk {
    fn open(guide: KeyGuide) -> (Self, Id<KeyGuide>) {
        let mut ui = Ui::new(80, 20);
        ui.root(Container::column());
        let guide = ui.open(guide);
        let mut desk = Self { ui, screen: TerminalScreen::new(80, 20) };
        desk.frame();
        (desk, guide)
    }

    fn frame(&mut self) {
        let mut out = Vec::new();
        self.ui.frame(&mut Mine, &mut out);
        self.screen.feed(&out);
    }

    fn find(&self, wanted: &str) -> Option<(usize, i32)> {
        (0..20).find_map(|y| {
            let row: String = (0..80).map(|x| self.screen.get(x, y).ch).collect();
            row.find(wanted).map(|at| (row[..at].chars().count(), y))
        })
    }
}

fn some(n: usize) -> Vec<KeyEntry> {
    (0..n)
        .map(|i| KeyEntry {
            key: char::from(b'a' + (i % 26) as u8).to_string(),
            label: format!("Command {i}"),
            group: i % 5 == 0,
        })
        .collect()
}

#[test]
fn lists_keys_and_labels_down_the_columns_above_the_inset() {
    let mut guide = KeyGuide::new("Space", some(6));
    guide.bottom_inset = 1;
    let (desk, _) = Desk::open(guide);
    assert!(desk.find("Space").is_some());
    let first = desk.find("a → +Command 0").expect("a group");
    let second = desk.find("b → Command 1").expect("the second");
    assert!(second.1 == first.1 + 1 || second.1 == first.1);
    // the box ends above the status row, and only it covers the screen
    assert!(desk.find("╰").is_some_and(|(_, y)| y == 18));
    assert!(desk.find("╭").is_some_and(|(_, y)| y > 0));
}

#[test]
fn columns_fill_down_then_across() {
    let (desk, _) = Desk::open(KeyGuide::new("g", some(12)));
    let a = desk.find("a →").expect("a");
    let b = desk.find("b →").expect("b");
    assert_eq!((b.0, b.1), (a.0, a.1 + 1));
}

#[test]
fn too_many_for_the_screen_are_cut_with_a_count() {
    let mut guide = KeyGuide::new("Space", some(200));
    guide.bottom_inset = 1;
    let (desk, _) = Desk::open(guide);
    assert!(desk.find("more").is_some());
}

#[test]
fn changing_what_it_lists_replaces_it() {
    let (mut desk, guide) = Desk::open(KeyGuide::new("Space", some(3)));
    let guide = desk.ui.get_mut(guide).expect("the guide is open");
    guide.title = "Space s".into();
    guide.show(vec![KeyEntry {
        key: "f".into(),
        label: "Find Files in Project".into(),
        group: false,
    }]);
    desk.frame();
    assert!(desk.find("Space s").is_some());
    assert!(desk.find("f → Find Files in Project").is_some());
    assert!(desk.find("Command 1").is_none());
}
