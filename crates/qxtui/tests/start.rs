//! docs/START.md stays true: its code is the code of the two examples, and the second one
//! works without a terminal.

#[allow(dead_code)]
#[path = "../examples/start_more.rs"]
mod app;
#[allow(dead_code)]
#[path = "../examples/start.rs"]
mod first;

use std::fs;

use qxtui::Size;
use qxtui::core::Ui;
use qxtui::terminal::{HeadlessTerminal, Key, KeyEvent};

fn screen(ui: &mut Ui<app::Files>, files: &mut app::Files) -> String {
    ui.frame(files, &mut Vec::new());
    let cells = ui.screen();
    (0..cells.height()).map(|y| cells.row_text(y) + "\n").collect()
}

#[test]
fn a_screen_without_a_terminal() {
    let folder = std::env::temp_dir().join(format!("qxtui-start-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    for name in ["apple.txt", "banana.txt"] {
        fs::write(folder.join(name), "").unwrap();
    }

    // jobs wait until the test runs them, so the order is always the same
    let mut ui = Ui::new(40, 12);
    ui.hold_jobs();
    let mut files = app::build(&mut ui, folder.clone());
    assert!(!screen(&mut ui, &mut files).contains("apple.txt"));
    ui.run_held_jobs();
    assert!(screen(&mut ui, &mut files).contains("apple.txt"));

    ui.dispatch_key(&mut files, &KeyEvent::of(Key::Delete));
    assert!(screen(&mut ui, &mut files).contains("Take apple.txt off the list?"));
    ui.dispatch_key(&mut files, &KeyEvent::of_char('1'));
    let shown = screen(&mut ui, &mut files);
    assert!(!shown.contains("apple.txt") && shown.contains("banana.txt"), "{shown}");

    fs::remove_dir_all(folder).unwrap();
}

/// The first app counts what a terminal sends for the space bar.
#[test]
fn the_first_app_counts() {
    let mut ui = Ui::new(40, 4);
    let mut counter = first::build(&mut ui);
    let terminal = HeadlessTerminal::new(Size::new(40, 4)).unwrap();
    let keys = terminal.handle();
    ui.connect(terminal).unwrap();
    keys.input(b"  ");
    ui.turn(&mut counter);
    assert_eq!(ui.screen().row_text(1).trim(), "pressed 2 times");
}

/// Each piece of Rust on the page stands, line for line, in one of the files that are built.
#[test]
fn the_page_says_what_is_built() {
    let lines = |text: &str| {
        text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect::<Vec<_>>()
    };
    let built = [
        include_str!("../examples/start.rs"),
        include_str!("../examples/start_more.rs"),
        include_str!("start.rs"),
    ]
    .map(lines);
    let page = include_str!("../../../docs/START.md");
    let pieces = page.split("```rust\n").skip(1).map(|rest| rest.split("\n```").next().unwrap());
    let mut count = 0;
    for piece in pieces {
        let wanted = lines(piece);
        let found = built.iter().any(|file| file.windows(wanted.len()).any(|w| w == wanted));
        assert!(found, "not in an example:\n{piece}");
        count += 1;
    }
    assert!(count >= 8, "{count} pieces");
}
