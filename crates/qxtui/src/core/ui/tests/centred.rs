//! What a box holds, through the whole of a [`Ui`] on a terminal that draws free texts: labels
//! and values are in the middle of their box and titles over its text, while the cells are
//! those that every other terminal has.

use super::*;
use crate::core::theme::Theme;
use crate::core::{Flags, Styled};
use crate::render::key_hints::KeyHintStyle;
use crate::render::{CHARACTER, Kind, TextStyle, width};
use crate::widgets::{
    BarButton, Container, Finder, FinderItem, FinderPreview, KeyEntry, KeyGuide, MenuBar, Modal,
    Panel, PanelFrame, Picker, Prompt, Setting, SettingsSection, SettingsView,
};

struct Quiet;

impl App for Quiet {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, (): ()) {}
}

struct Desk {
    ui: Ui<Quiet>,
}

impl Desk {
    fn new(texts: bool, w: i32, h: i32) -> Self {
        let mut ui = Ui::new(w, h);
        (ui.shapes.assumed, ui.shapes.assumed_texts) = (true, texts);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_theme(Theme { key_hints: KeyHintStyle::Caps, ..Theme::very_vague() });
        let settings = ui.overlay_settings();
        ui.set_overlay_settings(OverlaySettings { animate: false, ..settings });
        Self { ui }
    }

    fn turn(&mut self) {
        self.ui.frame(&mut Quiet, &mut Vec::new());
    }

    fn read(&self, cells: Rect) -> String {
        let screen = self.ui.screen();
        let row = (cells.x..cells.right()).filter_map(|x| screen.get(x, cells.y));
        let mut read = String::new();
        row.for_each(|cell| cell.write_to(&mut read));
        read
    }

    /// The first cells that say `text`.
    fn written(&self, text: &str) -> Rect {
        let (screen, w) = (self.ui.screen(), width::of_text(text));
        let row = |y| (0..screen.width()).map(move |x| (x, y));
        let places = (0..screen.height()).flat_map(row);
        let mut cells = places.map(|(x, y)| Rect::new(x, y, w, 1));
        cells.find(|&at| self.read(at) == text).unwrap_or_else(|| panic!("no {text:?}"))
    }

    /// The column from which `text` is drawn: another than that of its cells, or none.
    fn drawn(&self, text: &str) -> Option<f32> {
        let shapes = self.ui.screen().shapes();
        let mut texts = shapes.iter().filter(|s| s.kind == Kind::Text && !s.text.plain);
        let shape = texts.find(|s| self.read(s.text.cells) == text)?;
        let hidden = |x| self.ui.screen().mark(x, shape.text.cells.y) & CHARACTER != 0;
        assert!((shape.text.cells.x..shape.text.cells.right()).all(hidden), "{text} shows twice");
        Some(shape.area.x as f32 + shape.seen.x)
    }

    /// Twice the middle of `text` as it is seen.
    fn middle(&self, text: &str) -> f32 {
        let cells = self.written(text);
        2.0 * self.drawn(text).unwrap_or(cells.x as f32) + cells.w as f32
    }

    /// The smallest box around the cells of `text`.
    fn around(&self, text: &str) -> Rect {
        let at = self.written(text);
        let boxes = self.ui.screen().shapes().iter().filter(|s| s.kind == Kind::Box);
        let holding = boxes.map(|s| s.area).filter(|area| area.intersect(at) == at);
        holding.min_by_key(|area| area.w * area.h).unwrap_or_else(|| panic!("no box: {text}"))
    }
}

/// One frame of what `build` puts on a screen, after it was seen to have the cells of a terminal
/// that draws no free texts.
fn shown((w, h): (i32, i32), build: impl Fn(&mut Ui<Quiet>)) -> Desk {
    let [plain, drawn] = [false, true].map(|texts| {
        let mut desk = Desk::new(texts, w, h);
        build(&mut desk.ui);
        desk.turn();
        desk
    });
    assert!(plain.ui.screen().shapes().iter().all(|s| s.kind != Kind::Text));
    let said = |desk: &Desk| {
        let cells = desk.ui.screen().cells().iter();
        cells.map(|cell| (cell.ch(), cell.fg, cell.bg, cell.style())).collect::<Vec<_>>()
    };
    assert_eq!(said(&plain), said(&drawn));
    drawn
}

#[test]
fn a_panels_title_is_over_its_text_unless_a_chip_is_before_it() {
    let panel = |change: fn(&mut Panel)| {
        shown((30, 6), |ui| {
            let mut node = Panel::new("Beds").grow(1.0);
            change(&mut node.widget);
            ui.root(node);
        })
    };
    let framed = panel(|_| {});
    assert_eq!((framed.written("Beds").x, framed.drawn("Beds")), (3, Some(2.0)));
    let behind = panel(|panel| panel.lead_chip = Some("◧"));
    assert_eq!((behind.written("Beds").x, behind.drawn("Beds")), (3, None));

    let section = panel(|panel| panel.frame = PanelFrame::Header);
    assert_eq!((section.written("Beds ─").x, section.drawn("Beds")), (1, Some(2.0)));
    // the rule keeps its distance: its first piece is not seen
    let hidden = |x| section.ui.screen().mark(x, 0) & CHARACTER != 0;
    assert_eq!([6, 7].map(hidden), [true, false]);
}

#[test]
fn a_pop_ups_title_is_over_the_text_in_it() {
    let over = |open: fn(&mut Ui<Quiet>)| {
        shown((60, 16), |ui| {
            ui.root(Container::column());
            open(ui);
        })
    };
    let dialog = over(|ui| _ = ui.open(Modal::new("Compost").line("Turn it?").chip("Turn")));
    assert_eq!(dialog.drawn("Compost"), Some(dialog.written("Turn it?").x as f32));
    let list = over(|ui| _ = ui.open(Picker::new("Tools", vec!["Spade".into(), "Fork".into()])));
    assert_eq!(list.drawn("Tools"), Some(list.written("Fork").x as f32));
    // over what is typed
    let asked = over(|ui| _ = ui.open(Prompt::new("Name", "bed")));
    assert_eq!((asked.drawn("Name"), asked.written("Name").x), (None, asked.written("bed").x));
    let guide = over(|ui| {
        let key = KeyEntry { key: "↵".into(), label: "sow".into(), ..KeyEntry::default() };
        ui.open(KeyGuide::new("Keys", vec![key]));
    });
    // with the blanks it has of its own
    assert_eq!(guide.drawn(" Keys "), Some(guide.written("↵").x as f32 - 1.0));
}

#[test]
fn a_finders_titles_are_over_what_is_typed_and_over_the_numbers_of_the_lines() {
    let over = |name: &'static str| {
        shown((100, 16), |ui| {
            ui.hold_jobs();
            ui.root(Container::column());
            let mut finder = Finder::new("Files").preview(|_, _| {
                let title = Some(name.to_owned());
                Some(FinderPreview { title, ..FinderPreview::new("beds: 4") })
            });
            finder.set_items(vec![FinderItem::new("plan.md")]);
            ui.open(finder);
            // the rows and the preview are found beside the frames
            for tenths in 1..5 {
                ui.set_clock(Clock::Virtual(Duration::from_millis(100 * tenths)));
                ui.frame(&mut Quiet, &mut Vec::new());
                ui.run_held_jobs();
            }
        })
    };
    let finder = over("The plan");
    assert_eq!(finder.drawn("Files"), Some(finder.written("❯").x as f32));
    let numbers = finder.written("1 beds: 4").x as f32;
    assert_eq!(finder.drawn("The plan"), Some(numbers));

    // one that is cut goes there with its end
    let long = over("The plan of all the beds behind the house and of the paths between them");
    let cut = long.written("…");
    let kept = long.ui.screen().shapes().iter().filter(|s| s.kind == Kind::Text);
    let kept = kept.map(|s| s.text.cells).find(|at| at.right() == cut.x).expect("the title");
    assert_eq!(long.drawn(&long.read(kept)), Some(numbers));
    assert_eq!(long.drawn("…"), Some(cut.x as f32 - 1.0));
}

#[test]
fn the_search_box_of_a_bar_has_its_sign_and_label_in_the_middle() {
    let mut halves = 0;
    for w in 40..60 {
        let desk = shown((w, 3), |ui| {
            let mut bar = MenuBar::new([]);
            bar.search = Some("Find a bed".into());
            bar.leading = vec![BarButton::new("⚙")];
            ui.root(bar);
        });
        let field = desk.around("Find a bed");
        // the sign and a blank are two columns more, before the label
        let middle = desk.middle("Find a bed") - 2.0;
        assert_eq!(middle, (2 * field.x + field.w) as f32, "{w}");
        let glass = desk.written("⌕").x;
        let strokes = desk.ui.screen().shapes().iter().filter(|s| s.kind == Kind::Stroke);
        let on: Vec<Rect> = strokes.map(|s| s.area).filter(|a| a.contains(glass, 0)).collect();
        let half = desk.drawn("Find a bed").is_some();
        assert_eq!(on[0], Rect::new(glass, 0, 1 + i32::from(half), 1), "{w}");
        halves += i32::from(half);
    }
    assert!((5..=15).contains(&halves), "{halves} of 20");
}

#[test]
fn a_wide_icon_of_a_bar_is_in_the_middle_of_its_button_and_written_from_its_second_cell() {
    for icon in ["i", "ab", "abc"] {
        let desk = shown((40, 3), |ui| {
            let mut bar = MenuBar::new([]);
            bar.leading = vec![BarButton::new("⚙"), BarButton::new(icon)];
            ui.root(bar);
        });
        // the first has one cell on each side, and buttons are three wide
        let second = desk.written("⚙").x + 3;
        assert_eq!(desk.written(icon).x, second, "{icon}");
        assert_eq!(desk.middle(icon), (2 * second + 1) as f32, "{icon}");
    }
}

#[test]
fn the_values_of_settings_are_in_the_middle_of_their_boxes() {
    for value in [7, 42, 128] {
        let desk = shown((90, 20), |ui| {
            let size = Setting::number("Rows", 0..=200, move |_: &Quiet| value, |_| ());
            let days = ["Short", "Middling", "Long"];
            let days = days.map(|day| {
                let at = ["Short", "Middling", "Long"].iter().position(|d| *d == day);
                Setting::choice(day, ["One", "Two", "Three"], move |_| at.unwrap_or(0), |_| ())
            });
            let all = days.into_iter().chain([size]).collect();
            ui.root(SettingsView::new("Settings", vec![SettingsSection::new("All", all)]));
        });
        // the track goes on past both arrows
        let value = value.to_string();
        let row = desk.written("Rows").y;
        let arrows = ["‹", "›"].map(|arrow| {
            let mut cells = (0..90).map(|x| Rect::new(x, row, 1, 1));
            cells.find(|&at| desk.read(at) == arrow).expect("an arrow").x as f32
        });
        assert_eq!(desk.middle(&value), arrows[0] + arrows[1] + 1.0, "{value}");
        for option in ["One", "Two", "Three"] {
            let piece = desk.around(option);
            assert_eq!(desk.middle(option), (2 * piece.x + piece.w) as f32, "{option}");
        }
        assert_eq!([desk.drawn("One"), desk.drawn("Three")].iter().flatten().count(), 2);
    }
}

/// A button of an app's own, which names no part.
struct Press(&'static str);

impl Styled for Press {}

impl Widget<Quiet> for Press {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, _cx: &View<'_, Quiet>, canvas: &mut Canvas<'_>) {
        let bg = Color::rgb(60, 60, 74);
        canvas.fill(bg);
        let style = TextStyle { fg: Color::rgb(220, 220, 230), bg, bold: true };
        canvas.text_centered(0, self.0, style);
    }
}

#[test]
fn the_label_of_a_button_painted_by_hand_is_in_its_middle() {
    // marks and joined signs go along with the character they are on
    for label in ["Sow", "Sa\u{303}o", "\u{2764}\u{FE0F}s"] {
        let desk = shown((30, 3), |ui| {
            let root = ui.root(Container::row());
            ui.add(root, Press(label).width(8).height(1));
        });
        assert_eq!((desk.written(label).x, desk.drawn(label)), (2, Some(2.5)), "{label}");
        assert_eq!(desk.around(label), Rect::new(0, 0, 8, 1), "{label}");
    }
}

#[test]
fn a_toasts_mark_is_drawn_in_the_middle_of_its_spot() {
    for (kind, mark, drawn) in [
        (ToastKind::Error, "✗", true),
        (ToastKind::Success, "✓", true),
        (ToastKind::Warning, "!", false),
    ] {
        let desk = shown((40, 9), |ui| {
            ui.root(Container::column());
            ui.toast(Toast { kind, ..Toast::from("Frost") });
        });
        let (at, spot) = (desk.written(mark), desk.around(mark));
        assert_eq!((spot.w, at.x), (3, spot.x + 1), "{mark}");
        let strokes = desk.ui.screen().shapes().iter().filter(|s| s.kind == Kind::Stroke);
        assert_eq!(strokes.filter(|s| s.area == spot).count(), if drawn { 2 } else { 0 }, "{mark}");
        let hidden = desk.ui.screen().mark(at.x, at.y) & CHARACTER != 0;
        assert_eq!(hidden, drawn, "{mark}");
    }
}
