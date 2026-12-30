//! Drawings in a screen: as shapes where the terminal draws them, and as braille where not.

use super::*;
use crate::core::theme::{Theme, ThemeRole};
use crate::render::drawing::{Camera, Mark, Marks, Measure, Points};
use crate::render::{Anchor, CHARACTER, GROUND, Kind, Shape, TextStyle};
use crate::terminal::{MouseEvent, MouseKind};
use crate::widgets::Modal;
use crate::{Color, Point};

struct Plain;

impl App for Plain {
    type Msg = ();

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: ()) {}
}

/// Two lines that cross and a disc where they do, a ring around it as a drawing of its own, and
/// a name over them; beside the disc a free text.
pub(super) struct Web {
    pub points: Points,
    pub marks: Marks,
    pub ring: Marks,
    pub camera: Camera,
    pub at: Option<[f32; 2]>,
}

impl Styled for Web {}

impl Web {
    pub fn new() -> Self {
        let (mut points, mut marks, mut ring) = (Points::new(), Marks::new(), Marks::new());
        points.edit().extend([[-9.0, -9.0], [9.0, 9.0], [9.0, -9.0], [-9.0, 9.0], [0.0, 0.0]]);
        let (width, ink) = (Measure::fixed(1.0), Color::rgb(80, 90, 100));
        let disc = Mark::disc(4, Measure::zoomed(3.0, 0.5, 2.0), Color::rgb(200, 90, 10));
        marks.edit().extend([Mark::line(0, 1, width, ink), Mark::line(2, 3, width, ink), disc]);
        ring.edit().push(Mark::ring(4, Measure::fixed(5.0), 1.0, Color::rgb(200, 90, 10)));
        Self { points, marks, ring, camera: Camera { x: 12.0, y: 14.0, zoom: 1.0 }, at: None }
    }
}

impl<A: App> Widget<A> for Web {
    /// Where the pointer is, in the drawing's units.
    type Event = [f32; 2];

    fn paint(&mut self, cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        let (ground, ink) = (cx.theme().panel_bg, cx.theme().text);
        let area = Rect::new(0, 0, canvas.width(), canvas.height());
        canvas.fill(ground);
        canvas.drawing(area, (&self.points, &self.marks), self.camera, ground);
        canvas.drawing(area, (&self.points, &self.ring), self.camera, ground);
        let style = TextStyle { fg: ink, bg: ground, bold: false };
        canvas.text(0, 0, "name", style);
        let at = canvas.units().cells([self.camera.x, self.camera.y + 3.0]);
        canvas.free_text(at, "a disc", style, Anchor::Middle);
    }

    fn mouse(&mut self, cx: &mut Cx<'_, A, Self::Event>, event: &MouseEvent) -> bool {
        let at = cx.ui.units_at(event);
        self.at = Some(at);
        cx.ui.emit(at);
        true
    }
}

struct Desk {
    ui: Ui<Plain>,
    web: Id<Web>,
}

impl Desk {
    fn new(sharp: Option<f32>) -> Self {
        let mut ui = Ui::new(30, 9);
        (ui.shapes.assumed, ui.shapes.assumed_sharp) = (true, sharp);
        ui.shapes.assumed_texts = sharp.is_some();
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_theme(Theme::very_vague());
        let settings = ui.overlay_settings();
        ui.set_overlay_settings(OverlaySettings { animate: false, ..settings });
        let root = ui.root(Container::row());
        ui.add(root, Label::new("x").width(3));
        let web = ui.add(root, Web::new().grow(1.0));
        let mut desk = Self { ui, web };
        desk.turn();
        desk
    }

    fn turn(&mut self) {
        self.ui.frame(&mut Plain, &mut Vec::new());
    }

    /// The drawings on the screen, with an overlay or without.
    fn drawings(&mut self) -> Vec<Shape> {
        let screen = self.ui.overlays.composed().unwrap_or(&mut self.ui.base);
        screen.shapes().iter().filter(|s| s.kind == Kind::Drawing).copied().collect()
    }

    /// The free texts, likewise.
    fn texts(&mut self) -> Vec<Shape> {
        let screen = self.ui.overlays.composed().unwrap_or(&mut self.ui.base);
        screen.shapes().iter().filter(|s| s.kind == Kind::Text).copied().collect()
    }

    fn dots(&self) -> usize {
        let braille = |cell: &Cell| ('\u{2800}'..='\u{28FF}').contains(&cell.ch());
        let cells = (0..30 * 9).filter_map(|i| self.ui.screen().get(i % 30, i / 30));
        cells.filter(braille).count()
    }
}

#[test]
fn a_drawing_lies_behind_blank_cells_and_the_text_over_it() {
    let mut desk = Desk::new(Some(4.5));
    let [web, ring] = desk.drawings()[..] else { panic!("{:?}", desk.drawings()) };
    assert_eq!((web.area, ring.area), (Rect::new(3, 0, 27, 9), web.area));
    // they share the points, and the big one's marks are not the ring's
    assert_eq!(web.lists[0], ring.lists[0]);
    assert_ne!(web.lists[1], ring.lists[1]);
    assert_eq!(desk.dots(), 0);
    let screen = desk.ui.screen();
    // it shows in all of its cells, and behind the letters too
    let all = (0..9).flat_map(|y| (3..30).map(move |x| (x, y)));
    assert!(all.clone().all(|(x, y)| screen.mark(x, y) & GROUND != 0));
    assert_eq!(screen.get(3, 0).unwrap().ch(), 'n');
}

#[test]
fn a_drawing_turns_to_braille_and_back_in_the_frame_in_which_the_terminal_does() {
    let mut desk = Desk::new(None);
    let braille = desk.dots();
    assert!(braille > 10 && desk.drawings().is_empty());
    for _ in 0..2 {
        desk.ui.shapes.assumed_sharp = Some(4.0);
        desk.turn();
        assert_eq!((desk.dots(), desk.drawings().len()), (0, 2));
        assert!(!desk.ui.shapes.named.drawings.is_empty());
        desk.ui.shapes.assumed_sharp = None;
        desk.turn();
        assert_eq!((desk.dots(), desk.drawings().len()), (braille, 0));
        // and what was kept for the terminal goes
        assert!(desk.ui.shapes.named.drawings.is_empty());
    }
    desk.ui.shapes.assumed_sharp = Some(4.0);
    desk.ui.shapes.assumed = false;
    desk.turn();
    assert_eq!((desk.dots(), desk.ui.screen().shapes().len()), (braille, 0));
}

/// In either look: a faint line is no fainter than the rest until the terminal has said what
/// its ground looks like.
#[test]
fn faint_marks_in_braille_are_mixed_with_the_ground_the_terminal_says_it_has() {
    let ink = Color::rgb(200, 90, 10);
    for shaped in [false, true] {
        let mut desk = Desk::new(None);
        desk.ui.shapes.assumed = shaped;
        for mark in desk.ui.get_mut(desk.web).unwrap().marks.edit() {
            (mark.color, mark.alpha) = (ink, 100);
        }
        desk.ui.invalidate_all();
        desk.turn();
        assert!(desk.ui.theme().panel_bg.is_default());
        for (ground, seen) in [
            (None, ink),
            (Some(Color::rgb(20, 20, 30)), ink.faded(Color::rgb(20, 20, 30), 155.0 / 255.0)),
            (Some(Color::rgb(250, 250, 250)), ink.faded(Color::rgb(250, 250, 250), 155.0 / 255.0)),
        ] {
            if let Some(ground) = ground {
                desk.ui.set_terminal_ground(ground);
            }
            desk.turn();
            let cells = (0..30 * 9).filter_map(|i| desk.ui.screen().get(i % 30, i / 30));
            let count = cells.filter(|cell| cell.ch() > '\u{2800}' && cell.fg == seen).count();
            assert!(count > 5, "{shaped} {ground:?}: {count}");
        }
    }
}

#[test]
fn a_change_of_a_list_or_of_the_camera_is_another_shape_and_no_other_cell() {
    let mut desk = Desk::new(Some(4.0));
    let web = desk.web;
    let first = desk.drawings();
    desk.ui.invalidate(web);
    desk.turn();
    assert_eq!(desk.drawings(), first);

    desk.ui.get_mut(web).unwrap().camera.zoom = 1.5;
    desk.turn();
    let zoomed = desk.drawings();
    assert_eq!((zoomed[0].seen.zoom, zoomed[0].lists), (1.5, first[0].lists));

    for n in 0..50 {
        desk.ui.get_mut(web).unwrap().points.edit()[4] = [n as f32, 0.0];
        desk.turn();
    }
    let moved = desk.drawings();
    assert_ne!(moved[0].lists[0], first[0].lists[0]);
    assert_eq!(moved[0].lists[1], first[0].lists[1]);
    let drawings = &desk.ui.shapes.named.drawings;
    assert_eq!(drawings.points(moved[0].lists[0])[4], [49.0, 0.0]);
    // no copy of what is gone stays, but for the room of one
    assert_eq!(drawings.held(), [2, 2]);
}

#[test]
fn a_disabled_drawing_and_one_below_a_dialog_are_tinted_as_their_dots_would_be() {
    let mut desk = Desk::new(Some(4.0));
    let web = desk.web;
    let theme = desk.ui.theme().clone();
    assert!(desk.drawings().iter().all(|s| s.fill_alpha == 0));
    desk.ui.set_enabled(web, false);
    desk.turn();
    assert!(desk.drawings().iter().all(|s| (s.fill, s.fill_alpha) == (theme.dim, 255)));
    desk.ui.set_enabled(web, true);
    let modal = desk.ui.open(Modal::new("question"));
    desk.turn();
    let tints: Vec<_> = desk.drawings().iter().map(|s| (s.fill, s.fill_alpha)).collect();
    assert!(matches!(tints[..], [(into, 128), (same, 128)] if into == same), "{tints:?}");
    desk.ui.close(modal);
    desk.turn();
    assert!(desk.drawings().iter().all(|s| s.fill_alpha == 0));
}

#[test]
fn the_pointer_is_told_in_the_units_of_the_drawing() {
    let mut desk = Desk::new(Some(4.5));
    let (shift, ctrl, alt) = (false, false, false);
    let event = MouseEvent {
        x: 5,
        y: 2,
        button: 0,
        kind: MouseKind::Press,
        px: -1,
        py: -1,
        shift,
        ctrl,
        alt,
    };
    desk.ui.dispatch_mouse(&mut Plain, &event);
    // the middle of the third column and the third row
    let middle = desk.ui.units().middle(Point::new(2, 2));
    assert_eq!(desk.ui.get(desk.web).unwrap().at, Some(middle));
    assert_eq!(middle, [5.0, 2.5 * 4.5]);
}

/// A free text on a page of the default ground, itself on a ground of its own or on none, and
/// that ground painted round it first or not.
struct Chip {
    at: [f32; 2],
    ground: Color,
    card: bool,
}

impl Styled for Chip {}

impl<A: App> Widget<A> for Chip {
    type Event = ();

    fn paint(&mut self, _cx: &View<'_, A>, canvas: &mut Canvas<'_>) {
        canvas.fill(Color::DEFAULT);
        if self.card {
            canvas.fill_rect(Rect::new(2, 1, 12, 5), self.ground);
        }
        let style = TextStyle { fg: Color::rgb(0, 0, 0), bg: self.ground, bold: false };
        canvas.free_text(self.at, "chip", style, Anchor::Start);
    }
}

#[test]
fn a_free_text_never_leaves_the_ground_that_only_its_cells_have() {
    let yellow = Color::rgb(230, 180, 60);
    let places = [[5.0, 3.0], [5.25, 3.0], [5.5, 3.0], [5.75, 3.0], [5.0, 3.45], [5.0, 2.55]];
    // on a theme that leaves the page the terminal's ground, and on one that gives it its own
    for own in [None, Some(ThemeRole::PanelBg)] {
        let mut ui = Ui::new(20, 8);
        (ui.shapes.assumed, ui.shapes.assumed_texts) = (true, true);
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        if own.is_some() {
            ui.set_theme(Theme::very_vague());
        }
        ui.set_ground(own);
        let root = ui.root(Container::column());
        let chip = Chip { at: places[0], ground: yellow, card: false };
        let chip = ui.add(root, chip.grow(1.0));
        for (ground, card) in [(yellow, false), (yellow, true), (Color::DEFAULT, false)] {
            for at in places {
                *ui.get_mut(chip).unwrap() = Chip { at, ground, card };
                ui.frame(&mut Plain, &mut Vec::new());
                let context = format!("{own:?} {ground:?} {card} {at:?}");
                let texts = ui.base.shapes().iter().filter(|s| s.kind == Kind::Text);
                let [text] = texts.collect::<Vec<_>>()[..] else { panic!("{context}") };
                // whole cells have all of their ground under it, wherever that ends
                let stays = at == places[0] || card || ground.is_default();
                assert_eq!(!text.text.plain, stays, "{context}");
                let cells = text.text.cells;
                let hidden = (cells.x..cells.right())
                    .filter(|&x| ui.base.mark(x, cells.y) & CHARACTER != 0)
                    .count();
                assert_eq!(hidden, if stays { 4 } else { 0 }, "{context}");
                let read = (cells.x..cells.right()).map(|x| ui.base.get(x, cells.y).unwrap());
                assert!(read.map(|cell| cell.ch()).eq("chip".chars()), "{context}");
            }
        }
    }
}

#[test]
fn a_free_text_that_is_disabled_or_below_a_dialog_is_drawn_in_the_ink_of_its_cells() {
    let mut desk = Desk::new(Some(4.0));
    let (web, theme) = (desk.web, desk.ui.theme().clone());
    // into the first row, where no dialog is
    desk.ui.get_mut(web).unwrap().camera = Camera { x: 20.0, y: -2.0, zoom: 1.0 };
    desk.turn();
    let ink = |desk: &mut Desk| {
        // the dialog's title is one of its own
        let texts = desk.texts();
        let [text] = texts.iter().filter(|s| s.area.y == 0).collect::<Vec<_>>()[..] else {
            panic!("{texts:?}")
        };
        assert!(!text.text.plain, "{text:?}");
        let cell = desk.ui.screen().get(text.text.cells.x, text.text.cells.y).unwrap();
        assert_eq!((cell.ch(), cell.fg), ('a', text.fill));
        text.fill
    };
    assert_eq!(ink(&mut desk), theme.text);
    desk.ui.set_enabled(web, false);
    desk.turn();
    assert_eq!(ink(&mut desk), theme.dim);
    desk.ui.set_enabled(web, true);
    let modal = desk.ui.open(Modal::new("q"));
    desk.turn();
    let faded = ink(&mut desk);
    assert!(faded != theme.text && faded != theme.dim, "{faded:?}");
    desk.ui.close(modal);
    desk.turn();
    assert_eq!(ink(&mut desk), theme.text);
}

#[test]
fn a_free_text_is_let_go_of_when_no_widget_has_it_any_more() {
    let mut desk = Desk::new(Some(4.0));
    assert!(!desk.ui.shapes.named.texts.is_empty());
    desk.ui.shapes.assumed_texts = false;
    desk.turn();
    assert!(desk.texts().is_empty());
    assert!(desk.ui.shapes.named.texts.is_empty());
}
