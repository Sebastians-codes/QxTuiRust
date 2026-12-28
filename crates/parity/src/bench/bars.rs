//! Frames with a menu bar and a tab strip under the wide tree of the whole-app scenes:
//! parity/oracle/BenchBars.cs. Each runs at 200x60, 600x180 and 1920x540.

use qxtui::Point;
use qxtui::core::{Id, MenuItem, OverlaySettings, Ui};
use qxtui::terminal::{MouseEvent, MouseKind};
use qxtui::widgets::{BarButton, Menu, MenuBar, TabStrip};

use super::widgets::{State, rooted};
use super::{Build, Scene};

struct Bars {
    bar: Id<MenuBar<State>>,
    strip: Id<TabStrip>,
    /// The row of the menu bar.
    row: i32,
}

struct Frames {
    app: State,
    ui: Ui<State>,
    out: Vec<u8>,
    bars: Bars,
    change: fn(&mut State, &mut Ui<State>, &Bars, i32),
}

impl Scene for Frames {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        (self.change)(&mut self.app, &mut self.ui, &self.bars, frame);
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

fn menu(title: &str) -> Menu<State> {
    Menu::new(title, |_| {
        (0..8)
            .map(|i| {
                let mut item = MenuItem::new(format!("item {i}"), ());
                item.hint = Some("ctrl+x".into());
                item
            })
            .collect()
    })
}

fn build(size: (i32, i32), change: fn(&mut State, &mut Ui<State>, &Bars, i32)) -> Box<dyn Scene> {
    let (mut app, mut ui, root) = rooted(size);
    // the hashes are compared with a program that has the plain look only
    ui.set_overlay_settings(OverlaySettings { original_look: true, ..ui.overlay_settings() });
    let mut bar = MenuBar::new(["File", "Edit", "View", "Go", "Run", "Help"].map(menu));
    bar.search = Some("workspace".into());
    bar.leading = vec![BarButton::new("←"), BarButton::new("→")];
    bar.trailing = vec![BarButton::new("◧"), BarButton::new("⬓")];
    let bar = ui.add(root, bar);
    let mut strip = TabStrip::new((0..30).map(|i| format!("file{i}.rs")));
    (strip.closable, strip.addable) = (true, true);
    let strip = ui.add(root, strip);
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut app, &mut out);
    // the two bars are the last rows, under the tree
    let row = size.1 - 2;
    Box::new(Frames { app, ui, out, bars: Bars { bar, strip, row }, change })
}

pub fn scenes() -> Vec<(String, Build)> {
    let mut scenes = Vec::new();
    for (size, suffix) in [((200, 60), ""), ((600, 180), "-600x180"), ((1920, 540), "-1920x540")] {
        let mut add = |what: &str, build: Build| {
            scenes.push((format!("bars-{what}{suffix}"), build));
        };
        // both painted again, with nothing new
        add(
            "still",
            Box::new(move || {
                build(size, |_, ui, bars, _| {
                    ui.invalidate(bars.bar);
                    ui.invalidate(bars.strip);
                })
            }),
        );
        // the selection walks the tabs, which scroll to show it
        add(
            "tabs",
            Box::new(move || {
                build(size, |_, ui, bars, frame| {
                    let strip = ui.get_mut(bars.strip).expect("a live strip");
                    strip.set_selected(frame as usize % 30);
                })
            }),
        );
        add(
            "hover",
            Box::new(move || {
                build(size, |app, ui, bars, frame| {
                    let at = Point::new(frame % 40, bars.row);
                    let event = MouseEvent {
                        x: at.x,
                        y: at.y,
                        button: 0,
                        kind: MouseKind::Motion,
                        ctrl: false,
                        alt: false,
                        shift: false,
                        px: -1,
                        py: -1,
                    };
                    ui.dispatch_mouse(app, &event);
                })
            }),
        );
        // the menus walked one after another, as Left and Right do
        add(
            "menu",
            Box::new(move || {
                build(size, |app, ui, bars, frame| {
                    MenuBar::open(ui, app, bars.bar, Some(frame as usize % 6));
                })
            }),
        );
    }
    scenes
}
