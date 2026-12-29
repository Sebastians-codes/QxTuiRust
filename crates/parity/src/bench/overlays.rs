//! Frames with an overlay over the wide tree of the whole-app scenes:
//! parity/oracle/BenchOverlays.cs. Each runs at 200x60, 600x180 and 1920x540.
//!
//! The `look-` scenes are `overlay-` scenes in the port's own look. The original has another,
//! so they have no twin and no hash to agree on: they are read against earlier runs of the
//! port, with the original's time for its `overlay-` scene beside them.

use qxtui::Point;
use qxtui::core::{ContextMenu, Id, MenuItem, OverlaySettings, Toast, ToastKind, Ui};
use qxtui::terminal::KeyParser;
use qxtui::widgets::{
    Backdrop, Finder, FinderItem, Modal, Picker, Prompt, Setting, SettingsSection, SettingsView,
};

use super::widgets::{State, wide};
use super::{Build, Scene};

const NOTE: &str =
    "merge failed: CONFLICT in src/app.cs and two other files, see the log for the rest";
const KINDS: [ToastKind; 4] =
    [ToastKind::Info, ToastKind::Success, ToastKind::Warning, ToastKind::Error];

struct Frames<F> {
    app: State,
    ui: Ui<State>,
    out: Vec<u8>,
    change: F,
}

impl<F: FnMut(&mut State, &mut Ui<State>, usize)> Scene for Frames<F> {
    fn step(&mut self, frame: i32) -> &[u8] {
        self.out.clear();
        (self.change)(&mut self.app, &mut self.ui, frame as usize);
        self.ui.frame(&mut self.app, &mut self.out);
        &self.out
    }
}

fn scene<F>(size: (i32, i32), open: fn(&mut Ui<State>) -> F) -> Box<dyn Scene>
where
    F: FnMut(&mut State, &mut Ui<State>, usize) + 'static,
{
    // the hashes are compared with a program that has the plain look only
    scene_in(size, true, open)
}

fn scene_in<F>(
    size: (i32, i32),
    original_look: bool,
    open: fn(&mut Ui<State>) -> F,
) -> Box<dyn Scene>
where
    F: FnMut(&mut State, &mut Ui<State>, usize) + 'static,
{
    let (mut app, mut ui) = wide(size);
    ui.set_overlay_settings(OverlaySettings { original_look, ..ui.overlay_settings() });
    let change = open(&mut ui);
    let mut out = Vec::with_capacity(1 << 20);
    ui.frame(&mut app, &mut out);
    Box::new(Frames { app, ui, out, change })
}

fn modal(backdrop: Backdrop) -> Modal<State> {
    Modal::new("confirm")
        .backdrop(backdrop)
        .line("Delete the three files you selected?")
        .line("They go to the trash and can be taken back.")
        .chip("delete")
        .chip("cancel")
}

fn float(ui: &mut Ui<State>) -> Id<Modal<State>> {
    ui.open(modal(Backdrop::None))
}

pub fn scenes() -> Vec<(String, Build)> {
    let mut scenes = Vec::new();
    for (size, suffix) in [((200, 60), ""), ((600, 180), "-600x180"), ((1920, 540), "-1920x540")] {
        let mut add = |what: &str, build: fn((i32, i32)) -> Box<dyn Scene>| {
            let build: Build = Box::new(move || build(size));
            scenes.push((format!("overlay-{what}{suffix}"), build));
        };
        add("still", |size| {
            scene(size, |ui| {
                ui.open(modal(Backdrop::Dim));
                |_: &mut State, _: &mut Ui<State>, _| {}
            })
        });
        // a floating window over a screen that changes
        add("over", |size| {
            scene(size, |ui| {
                float(ui);
                change_one
            })
        });
        // a modal hides what changes
        add("under", |size| {
            scene(size, |ui| {
                ui.open(modal(Backdrop::Dim));
                change_one
            })
        });
        // the same with every label changing: the whole page to dim again
        add("flood", |size| {
            scene(size, |ui| {
                ui.open(modal(Backdrop::Dim));
                change_all
            })
        });
        let mut look = |what: &str, build: fn((i32, i32)) -> Box<dyn Scene>| {
            let build: Build = Box::new(move || build(size));
            scenes.push((format!("look-{what}{suffix}"), build));
        };
        look("still", |size| {
            scene_in(size, false, |ui| {
                ui.open(modal(Backdrop::Dim));
                |_: &mut State, _: &mut Ui<State>, _| {}
            })
        });
        // Its ratio to the original compares two looks: the original's dim hides the page, so
        // it writes nothing here. The port shows the page behind the modal and redoes each
        // changed row across the whole width, as changes are tracked by row.
        look("under", |size| {
            scene_in(size, false, |ui| {
                ui.open(modal(Backdrop::Dim));
                change_one
            })
        });
        look("flood", |size| {
            scene_in(size, false, |ui| {
                ui.open(modal(Backdrop::Dim));
                change_all
            })
        });
        let mut add = |what: &str, build: fn((i32, i32)) -> Box<dyn Scene>| {
            let build: Build = Box::new(move || build(size));
            scenes.push((format!("overlay-{what}{suffix}"), build));
        };
        add("move", |size| {
            scene(size, |ui| {
                let open = float(ui);
                move |_: &mut State, ui: &mut Ui<State>, frame: usize| {
                    ui.get_mut(open).expect("open").offset.x = frame as i32 % 40 - 20;
                    ui.invalidate(open);
                }
            })
        });
        add("open", |size| {
            scene(size, |ui| {
                let mut settings = ui.overlay_settings();
                settings.shadows = true;
                ui.set_overlay_settings(settings);
                let mut open = None;
                move |_: &mut State, ui: &mut Ui<State>, _| match open.take() {
                    None => open = Some(float(ui)),
                    Some(open) => ui.close(open),
                }
            })
        });
        add("menu", |size| {
            scene(size, |ui| {
                let items = (0..30)
                    .map(|i| {
                        let mut item = MenuItem::new(format!("item {i}"), ());
                        item.hint = Some("ctrl+x".into());
                        item
                    })
                    .collect();
                ui.open(ContextMenu::new(items, Point::new(10, 5)));
                let mut parser = KeyParser::new();
                move |app: &mut State, ui: &mut Ui<State>, _| {
                    parser.feed(b"\x1b[B", 0);
                    while let Some(key) = parser.read_key() {
                        ui.dispatch_key(app, &key);
                    }
                }
            })
        });
        // a toast at rest over a screen that changes, and each frame one in place of the last
        add("toast-over", |size| {
            scene(size, |ui| {
                ui.toast(NOTE);
                change_one
            })
        });
        add("toast-new", |size| {
            scene(size, |_| {
                |_: &mut State, ui: &mut Ui<State>, frame: usize| {
                    let text = if frame.is_multiple_of(2) { NOTE } else { "saved" };
                    ui.toast(Toast { kind: KINDS[frame % 4], ..Toast::from(text) });
                }
            })
        });
        // a list of 100,000 lines: at rest, and searched again for each letter
        add("pick-still", |size| {
            scene(size, |ui| {
                ui.open(long_list());
                |_: &mut State, _: &mut Ui<State>, _| {}
            })
        });
        add("pick-type", |size| {
            scene(size, |ui| {
                ui.open(long_list());
                typing()
            })
        });
        add("finder-still", |size| {
            scene(size, |ui| {
                ui.open(long_finder());
                |_: &mut State, _: &mut Ui<State>, _| {}
            })
        });
        add("finder-type", |size| {
            scene(size, |ui| {
                ui.open(long_finder());
                typing()
            })
        });
        add("prompt-type", |size| {
            scene(size, |ui| {
                ui.open(Prompt::new("commit message", "message"));
                typing()
            })
        });
        // a settings page: gone down and back up, and searched
        add("settings-move", |size| {
            scene(size, |ui| {
                ui.open(settings());
                let mut parser = KeyParser::new();
                move |app: &mut State, ui: &mut Ui<State>, frame: usize| {
                    parser.feed(if frame % 80 < 40 { b"\x1b[B" } else { b"\x1b[A" }, 0);
                    while let Some(key) = parser.read_key() {
                        ui.dispatch_key(app, &key);
                    }
                }
            })
        });
        add("settings-type", |size| {
            scene(size, |ui| {
                ui.open(settings());
                typing()
            })
        });
    }
    scenes
}

fn long_list() -> Picker {
    let items = (0..100_000).map(|i| format!("item {i}")).collect();
    Picker::new("pick", items).search(|query, items: &[String], out| {
        let held = items.iter().enumerate().filter(|(_, item)| item.contains(query));
        out.extend(held.map(|(i, _)| i as u32));
    })
}

/// Ranked on the frame thread, so that each frame does its own ranking and both sides draw
/// the same.
fn long_finder() -> Finder {
    let mut finder = Finder::new("Files");
    finder.rank_in_place_limit = usize::MAX;
    finder.set_items((0..100_000).map(|i| FinderItem::new(format!("item {i}"))).collect());
    finder
}

/// A hundred settings in four sections, a kind after another.
fn settings() -> SettingsView<State> {
    let setting = |i: i32| {
        let title = format!("Setting {i}");
        let setting = match i % 4 {
            0 => Setting::toggle(title, move |_: &State| i % 8 == 0, |_| ()),
            1 => {
                let options = ["Top", "Bottom", "Off"];
                Setting::choice(title, options, move |_: &State| i as usize % 3, |_| ())
            }
            2 => Setting::number(title, 0..=1000, move |_: &State| i, |_| ()).unit("ms"),
            _ => Setting::action(title, "Edit…", || ()),
        };
        setting.description(format!(
            "What setting {i} does, said at some length so that a narrow box has to wrap it."
        ))
    };
    let sections = (0..4)
        .map(|section| {
            let items = (section * 25..section * 25 + 25).map(setting).collect();
            SettingsSection::new(format!("Section {section}"), items)
        })
        .collect();
    SettingsView::new("Settings", sections)
}

/// A letter typed, and in the next frame taken back.
fn typing() -> impl FnMut(&mut State, &mut Ui<State>, usize) {
    let mut parser = KeyParser::new();
    move |app: &mut State, ui: &mut Ui<State>, frame: usize| {
        parser.feed(if frame.is_multiple_of(2) { b"7" } else { b"\x7f" }, 0);
        while let Some(key) = parser.read_key() {
            ui.dispatch_key(app, &key);
        }
    }
}

fn change_one(app: &mut State, _ui: &mut Ui<State>, frame: usize) {
    app.change_one(frame);
}

fn change_all(app: &mut State, _ui: &mut Ui<State>, frame: usize) {
    app.change_all(frame);
}
