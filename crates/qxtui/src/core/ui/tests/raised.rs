//! What lies off the page where shapes are drawn: what is dragged, a raised row with round
//! chips that say how many there are and what a drop would do, and the list under a field.

use super::*;
use crate::core::theme::{Theme, ThemeRole};
use crate::core::{DragData, DropEffect};
use crate::render::bar::Bar;
use crate::render::sparkline::Sparkline;
use crate::render::{CHARACTER, GROUND, Kind, RingHistory, Shape};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::{Container, TextField, TreeEvent, TreeItem, TreeView};

struct Told;

impl App for Told {
    type Msg = TreeEvent<&'static str>;

    fn update(&mut self, _ui: &mut Ui<Self>, _msg: Self::Msg) {}
}

struct Desk {
    app: Told,
    ui: Ui<Told>,
    root: WidgetId,
}

impl Desk {
    /// A folder, and in it two notes that can be dragged onto it, three at once as they say.
    fn new(theme: Theme) -> Self {
        let notes = ["seeds", "compost"].map(|name| TreeItem::new(name, name));
        let folder = notes.into_iter().fold(TreeItem::new("garden", "garden"), TreeItem::child);
        let tree = TreeView::new(folder)
            .drag_source(|_: &Told, _: &[&str]| {
                Some(DragData {
                    payload: Box::new(()),
                    label: "x".into(),
                    count: 3,
                    ..DragData::default()
                })
            })
            .accept_drop(|_: &Told, _, onto: Option<&&str>| match onto {
                Some(&"garden") => DropEffect::Move,
                _ => DropEffect::None,
            });
        let mut ui = Ui::new(40, 10);
        ui.shapes.assumed = true;
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        ui.set_theme(theme);
        let settings = ui.overlay_settings();
        ui.set_overlay_settings(OverlaySettings { animate: true, shadows: true, ..settings });
        let tree = ui.root(tree);
        ui.on(tree, Some);
        let mut desk = Self { app: Told, ui, root: tree.into() };
        desk.turn();
        desk
    }

    fn turn(&mut self) {
        self.ui.frame(&mut self.app, &mut Vec::new());
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        self.hand(kind, x, y);
        self.turn();
    }

    /// [`Desk::mouse`] with more to come before the next frame.
    fn hand(&mut self, kind: MouseKind, x: i32, y: i32) {
        let (shift, ctrl, alt) = (false, false, false);
        let event = MouseEvent { x, y, button: 0, kind, px: -1, py: -1, shift, ctrl, alt };
        self.ui.dispatch_mouse(&mut self.app, &event);
    }

    /// Lets what opens or closes come to its end.
    fn rest(&mut self) {
        self.ui.clock_mut().advance(Duration::from_secs(2));
        self.turn();
    }

    fn shapes(&self) -> &[Shape] {
        self.ui.screen().shapes()
    }

    /// Where the dragged row lies: the first thing off the page.
    fn carried(&self) -> Option<Rect> {
        self.shapes().iter().find(|s| s.kind == Kind::Shadow && s.fill.is_default()).map(|s| s.area)
    }
}

#[test]
fn a_dragged_row_is_raised_with_round_chips_and_folds_away_as_that() {
    let light = Theme { panel_bg: Color::rgb(251, 251, 252), ..Theme::very_vague() };
    for theme in [Theme::very_vague(), light] {
        let mut desk = Desk::new(theme.clone());
        desk.mouse(MouseKind::Press, 4, 2);
        assert_eq!(desk.carried(), None);
        desk.mouse(MouseKind::Motion, 4, 4);
        // far enough in that the mark left of it is on the screen
        desk.mouse(MouseKind::Motion, 10, 0);
        desk.rest();
        let row = desk.carried().expect("a row off the page");
        assert_eq!((row.x, row.y, row.h), (5, 0, 1));

        let raised = desk.shapes().iter().find(|s| s.kind == Kind::Box && s.area == row);
        assert_eq!(raised.unwrap().stands, Some(theme.overlay_ground()));
        let chips = desk.shapes().iter().filter(|s| s.stands == Some(theme.accent));
        let chips: Vec<Shape> = chips.copied().filter(|s| s.radius == u8::MAX).collect();
        let [more, does] = chips[..] else { panic!("{chips:?}") };
        assert_eq!((more.area.x, more.area.y, more.area.w), (row.right(), 0, 4));
        assert_eq!((does.area.y, does.area.w), (1, 8));
        let screen = desk.ui.screen();
        for x in row.x..row.right() {
            assert_ne!(screen.mark(x, 0) & GROUND, 0, "a square of the cells' at {x}");
        }
        // its mark is a shape too, in place of the half block
        assert_eq!(screen.mark(row.x, 0), GROUND | CHARACTER);

        desk.mouse(MouseKind::Motion, 4, 6);
        desk.mouse(MouseKind::Release, 4, 6);
        assert!(desk.carried().is_some(), "it folds away as what it was");
        desk.rest();
        assert_eq!(desk.carried(), None);
    }
}

#[test]
fn the_row_a_drag_would_drop_on_has_a_rim_and_no_ground_of_the_cells() {
    let theme = Theme::very_vague();
    let mut desk = Desk::new(theme.clone());
    desk.mouse(MouseKind::Press, 4, 2);
    desk.mouse(MouseKind::Motion, 4, 4);
    let rimmed = |desk: &Desk| {
        let on = |s: &&Shape| s.kind == Kind::Box && s.area.y == 0 && s.line_alpha == 255;
        desk.shapes().iter().any(|s| on(&s) && s.area.w > 20)
    };
    assert!(!rimmed(&desk));
    // the pointer at the end of the row, so that the dragged one covers little of it
    desk.mouse(MouseKind::Motion, 34, 0);
    assert!(rimmed(&desk), "{:?}", desk.shapes());
    assert_ne!(desk.ui.screen().get(1, 0).unwrap().bg, theme.title);
}

#[test]
fn the_list_of_a_field_casts_its_shadow_everywhere_but_on_the_field() {
    let theme = Theme::very_vague();
    // the list lies under the field, or over it where the screen ends; with one row or more
    for (space, offered) in [(3, 1), (3, 4), (9, 1), (9, 4)] {
        let mut ui = Ui::new(40, 10);
        ui.shapes.assumed = true;
        ui.set_theme(theme.clone());
        let page = ui.root(Container::column());
        let above = ui.add(page, Container::column());
        ui.style_mut(above).unwrap().height = Some(space);
        let offers = move |_: &Told, _: &str| (0..offered).map(|i| i.to_string().into()).collect();
        let field = ui.add(page, TextField::new().suggest(offers));
        ui.focus(field);
        let mut desk = Desk { app: Told, ui, root: page.into() };
        desk.turn();
        desk.ui.dispatch_key(&mut desk.app, &KeyEvent::of_char('a'));
        desk.turn();
        let field = desk.ui.rect(field);
        let list = desk.shapes().iter().rfind(|s| s.kind == Kind::Shadow && s.fill.is_default());
        let list = list.expect("a list with a shadow");
        let (rows, [left, top, right, bottom]) = (list.area.h, list.inset);
        assert_eq!((rows, left, right), (offered, 0, 0));
        let (near, far) = if space == 3 { (top, bottom) } else { (bottom, top) };
        assert_eq!(list.area.y, if space == 3 { field.bottom() } else { field.y - rows });
        // there is something left to cast it, too
        assert!(near >= 10 && i32::from(near) < rows * 16, "{near} of {rows} rows");
        assert_eq!(far, 0);

        // nor does the row that lies against the field, when it is the current one
        let up = KeyEvent::of(if space == 3 { Key::Down } else { Key::Up });
        desk.ui.dispatch_key(&mut desk.app, &up);
        desk.turn();
        let edge = if space == 3 { field.bottom() } else { field.y - 1 };
        // and it shows whole, its mark's cell too
        let shows = |x: &i32| desk.ui.screen().mark(*x, edge) & GROUND != 0;
        assert_eq!((field.x..field.right()).find(|x| !shows(x)), None);
        let own = |s: &&Shape| s.kind == Kind::Shadow && s.strength > 0 && s.area.h == 1;
        let row = desk.shapes().iter().rfind(|s| own(s) && s.area.y == edge && s.fade > 0);
        let row = row.expect("a raised row").inset;
        assert_eq!(if space == 3 { row[1] } else { row[3] }, 10);
    }
}

struct Painters;

impl Styled for Painters {}

/// A bar in the theme's colour, one in its own and a sparkline in its own, on rows 0 to 2.
impl Widget<Told> for Painters {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Told>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        let bar = Bar { fg: theme.accent, empty_fg: theme.faint, ..Bar::default() };
        canvas.bar(&bar, 0, 0, 10, 0.5);
        let own = Color::rgb(255, 0, 200);
        canvas.bar(&Bar { fg: own, empty_fg: own, ..bar }, 0, 1, 10, 0.5);
        let mut history = RingHistory::new(2);
        history.push(1.0);
        canvas.sparkline(&Sparkline { fg: own, ..Sparkline::default() }, 0, 2, 2, &history);
    }
}

#[test]
fn disabled_bars_and_sparklines_go_dim_and_still_say_how_full() {
    let rgb = |c: u32| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    let paper = [
        0xc4c7cc, 0x202124, 0x2b2d31, 0x62666d, 0xd6d8dc, 0x0b63ce, 0x1a7f37, 0x9a6700, 0xc5221f,
        0xfbfbfc,
    ];
    for theme in [Theme::very_vague(), Theme::new(paper.map(rgb), None)] {
        let mut ui = Ui::<Told>::new(20, 4);
        ui.shapes.assumed = true;
        ui.set_theme(theme.clone());
        let painters = ui.root(Painters);
        ui.set_enabled(painters, false);
        ui.frame(&mut Told, &mut Vec::new());
        let drawn = |y| {
            let of = |s: &&Shape| s.area.y == y && s.fill_alpha > 0;
            ui.screen().shapes().iter().filter(of).map(|s| s.fill).collect::<Vec<_>>()
        };
        let dim = theme.get(ThemeRole::Dim);
        for y in [0, 1] {
            let [track, fill] = drawn(y)[..] else { panic!("{:?}", drawn(y)) };
            assert_eq!(fill, dim, "row {y}");
            assert_ne!(track, fill, "row {y}");
            assert_ne!(track, Color::rgb(255, 0, 200), "row {y}");
        }
        assert_eq!(drawn(2), [dim]);
    }
}

/// The middle of the texts drawn over `row`, doubled, and what they say.
fn says(ui: &Ui<Told>, row: Rect) -> Option<(f32, String)> {
    let screen = ui.screen();
    let drawn = screen.shapes().iter().filter(|s| s.kind == Kind::Text && !s.text.plain);
    let texts: Vec<_> = drawn.filter(|s| row.intersect(s.area) == s.area).collect();
    let from = |s: &Shape| s.area.x as f32 + s.seen.x;
    let (first, last) = (texts.first()?, texts.last()?);
    let cells = first.text.cells.x..last.text.cells.right();
    let mut read = String::new();
    cells.filter_map(|x| screen.get(x, row.y)).for_each(|cell| cell.write_to(&mut read));
    Some((from(first) + from(last) + last.text.cells.w as f32, read))
}

fn cells_of(desk: &Desk) -> Vec<(char, Color, Color)> {
    desk.ui.screen().cells().iter().map(|cell| (cell.ch(), cell.fg, cell.bg)).collect()
}

#[test]
fn what_is_dragged_has_its_text_in_its_middle_where_free_texts_are_drawn() {
    let theme = Theme::very_vague();
    let mut cells = Vec::new();
    for texts in [false, true] {
        let mut desk = Desk::new(theme.clone());
        desk.ui.shapes.assumed_texts = texts;
        desk.mouse(MouseKind::Press, 4, 2);
        desk.mouse(MouseKind::Motion, 4, 4);
        desk.mouse(MouseKind::Motion, 10, 0);
        desk.rest();
        let row = desk.carried().expect("a row off the page");
        // the tree's own blanks and bullet before the name go with it on the page only
        let said = says(&desk.ui, row);
        let middle = (2 * row.x + row.w) as f32;
        assert_eq!(said.is_some(), texts);
        let whole = |(at, name): (f32, String)| at == middle && name.ends_with("compost");
        assert!(said.clone().is_none_or(whole), "{said:?} in {row:?}");
        cells.push(cells_of(&desk));

        // a label in place of the row
        let mut desk = Desk::new(theme.clone());
        desk.ui.shapes.assumed_texts = texts;
        desk.mouse(MouseKind::Press, 4, 2);
        let label = DragData {
            payload: Box::new(()),
            label: "be\u{301}ds".into(),
            count: 3,
            ..DragData::default()
        };
        assert!(desk.ui.begin_drag(desk.root, label, Point::new(4, 2)));
        desk.mouse(MouseKind::Motion, 6, 4);
        desk.rest();
        let row = desk.carried().expect("a label off the page");
        let said = says(&desk.ui, row);
        assert_eq!(said, texts.then(|| ((2 * row.x + row.w) as f32, "⧉ be\u{301}ds".to_owned())));
        cells.push(cells_of(&desk));
    }
    assert!(cells[0] == cells[2] && cells[1] == cells[3], "the cells say the same without them");
}

#[test]
fn a_dragged_row_shows_one_line_at_its_left_and_not_its_folders_guide_too() {
    let mut cells = Vec::new();
    for texts in [false, true] {
        let mut desk = Desk::new(Theme::very_vague());
        desk.ui.shapes.assumed_texts = texts;
        desk.mouse(MouseKind::Press, 4, 0);
        desk.mouse(MouseKind::Release, 4, 0);
        desk.rest();
        // within one frame, so the row goes as it was before the press chose it
        desk.hand(MouseKind::Press, 4, 2);
        desk.mouse(MouseKind::Motion, 4, 4);
        desk.mouse(MouseKind::Motion, 10, 0);
        desk.rest();
        let row = desk.carried().expect("a row off the page");
        let screen = desk.ui.screen();
        let guide = screen.get(row.x + 1, row.y).map(|cell| cell.ch());
        assert_eq!(guide, Some('▏'), "the folder is chosen");
        assert_ne!(screen.mark(row.x + 1, row.y) & CHARACTER, 0);
        let said = says(&desk.ui, row);
        assert_eq!(said, texts.then(|| ((2 * row.x + row.w) as f32, "· compost".to_owned())));
        cells.push(cells_of(&desk));
    }
    assert!(cells[0] == cells[1], "the cells say the same without free texts");
}

/// A card on a ground the widget lays itself.
struct Card;

impl crate::core::Styled for Card {}

impl Widget<Told> for Card {
    type Event = TreeEvent<&'static str>;

    fn paint(&mut self, _: &View<'_, Told>, c: &mut Canvas<'_>) {
        let (fill, fill_alpha, area) = (Color::rgb(0, 0, 0), 255, c.bounds());
        c.shape(Shape { kind: Kind::Ground, area, fill, fill_alpha, ..Shape::default() });
        let (area, radius) = (Rect::new(4, 2, 10, 3), 24);
        let cast = Shape { kind: Kind::Shadow, area, radius, blur: 8, ..Shape::default() };
        c.shape(Shape { fill: Color::rgb(255, 0, 0), fill_alpha, strength: 200, ..cast });
        let fill = Color::rgb(0, 0, 255);
        c.shape(Shape { kind: Kind::Box, area, fill, fill_alpha, radius, ..Shape::default() });
    }
}

#[test]
fn a_widget_painted_again_lays_the_same_shapes() {
    let mut ui: Ui<Told> = Ui::new(20, 8);
    ui.set_ground(None);
    ui.shapes.assumed = true;
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.root(Card);
    ui.frame(&mut Told, &mut Vec::new());
    let first = ui.base.shapes().to_vec();
    assert_eq!(first.len(), 3);
    assert!(first.iter().any(|s| s.kind == Kind::Shadow && s.strength == 200));
    ui.invalidate_all();
    ui.frame(&mut Told, &mut Vec::new());
    assert_eq!(ui.base.shapes(), first);
}

/// A see-through ground on cells of a panel's colour.
struct Veil;

impl crate::core::Styled for Veil {}

impl Widget<Told> for Veil {
    type Event = TreeEvent<&'static str>;

    fn paint(&mut self, _: &View<'_, Told>, c: &mut Canvas<'_>) {
        let area = c.bounds();
        c.fill_rect(area, Color::rgb(40, 40, 40));
        let (fill, fill_alpha) = (Color::rgb(255, 0, 0), 128);
        c.shape(Shape { kind: Kind::Ground, area, fill, fill_alpha, ..Shape::default() });
    }
}

#[test]
fn a_see_through_ground_has_what_is_behind_it_laid_under_it() {
    let mut ui: Ui<Told> = Ui::new(20, 8);
    ui.set_ground(None);
    ui.shapes.assumed = true;
    ui.set_clock(Clock::Virtual(Duration::ZERO));
    ui.root(Veil);
    ui.frame(&mut Told, &mut Vec::new());
    let shapes = ui.base.shapes();
    let under = shapes.iter().position(|s| s.fill == Color::rgb(40, 40, 40));
    let veil = shapes.iter().position(|s| s.fill_alpha == 128);
    assert!(under.is_some() && under < veil, "{shapes:?}");
}
