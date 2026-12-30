//! The first app of docs/START.md.

use std::io;

use qxtui::core::{App, Id, Styled, Ui};
use qxtui::terminal::{Key, KeyEvent, PosixTerminal};
use qxtui::widgets::{Container, Label};

pub struct Counter {
    count: u32,
    shown: Id<Label>,
}

impl App for Counter {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: ()) {}

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        if key.key == Key::Space {
            self.count += 1;
            if let Some(label) = ui.get_mut(self.shown) {
                label.set_text(&format!("pressed {} times", self.count));
            }
        }
        if key.ch == 'q' || key.is_ctrl('c') {
            ui.quit();
        }
    }
}

pub fn build(ui: &mut Ui<Counter>) -> Counter {
    let page = ui.root(Container::column());
    ui.add(page, Label::new("Space counts, q leaves").height(1));
    let shown = ui.add(page, Label::new("pressed 0 times").height(1));
    Counter { count: 0, shown }
}

fn main() -> io::Result<()> {
    let mut ui = Ui::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    let mut app = build(&mut ui);
    ui.run(&mut app);
    Ok(())
}
