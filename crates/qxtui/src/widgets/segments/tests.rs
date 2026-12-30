use super::{Segments, SegmentsEvent, Strip};
use crate::core::{App, Id, Ui};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::Container;

#[derive(Default)]
struct Mine(Vec<usize>);

impl App for Mine {
    type Msg = usize;

    fn update(&mut self, _ui: &mut Ui<Self>, option: usize) {
        self.0.push(option);
    }
}

fn desk() -> (Ui<Mine>, Mine, Id<Segments>) {
    let mut ui = Ui::new(40, 3);
    let root = ui.root(Container::row());
    let segments = ui.add(root, Segments::new(["Names", "Contents"]));
    ui.on(segments, |event| match event {
        SegmentsEvent::Chosen(option) => Some(option),
    });
    let mut app = Mine::default();
    ui.frame(&mut app, &mut Vec::new());
    (ui, app, segments)
}

fn click(ui: &mut Ui<Mine>, app: &mut Mine, x: i32) {
    for kind in [MouseKind::Press, MouseKind::Release] {
        let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
        let event = MouseEvent { x, y: 0, button: 0, kind, px, py, shift, ctrl, alt };
        ui.dispatch_mouse(app, &event);
    }
    ui.frame(app, &mut Vec::new());
}

fn key(ui: &mut Ui<Mine>, app: &mut Mine, key: Key) {
    ui.dispatch_key(app, &KeyEvent::of(key));
    ui.frame(app, &mut Vec::new());
}

#[test]
fn every_column_of_the_strip_is_an_options_or_none() {
    let options = ["ab", "c"];
    assert_eq!(Strip::width(&options), 9);
    let at: Vec<_> = (-1..10).map(|x| Strip::at(&options, x)).collect();
    let (first, second) = (Some(0), Some(1));
    let want =
        [None, first, first, first, first, first, second, second, second, second, None];
    assert_eq!(at, want);
    assert_eq!(Strip::<&str>::at(&[], 0), None);
}

#[test]
fn a_click_chooses_and_the_arrows_do_while_it_has_the_keyboard() {
    let (mut ui, mut app, segments) = desk();
    click(&mut ui, &mut app, 12);
    assert_eq!(app.0, [1]);
    assert_eq!(ui.get(segments).map(Segments::current), Some(1));
    ui.focus(segments);
    key(&mut ui, &mut app, Key::Right);
    key(&mut ui, &mut app, Key::Left);
    key(&mut ui, &mut app, Key::End);
    assert_eq!(app.0, [1, 0, 1], "nothing is said where nothing changes");
    Segments::set_current(&mut ui, segments, 0);
    assert_eq!(ui.get(segments).map(Segments::current), Some(0));
    assert_eq!(app.0, [1, 0, 1]);
}

#[test]
fn a_disabled_one_is_not_changed() {
    let (mut ui, mut app, segments) = desk();
    ui.focus(segments);
    if let Some(widget) = ui.get_mut(segments) {
        widget.disabled = true;
    }
    ui.frame(&mut app, &mut Vec::new());
    click(&mut ui, &mut app, 12);
    key(&mut ui, &mut app, Key::Right);
    assert!(app.0.is_empty());
    assert_eq!(ui.get(segments).map(Segments::current), Some(0));
}
