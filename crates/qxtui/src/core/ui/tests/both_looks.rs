//! One script of keys, the pointer, pastes and resizes, run on three apps, one laying shapes,
//! one laying those that glide too, and one laying none. The graphical look may change what a terminal shows behind and between the cells,
//! and nothing else, but for four: the row of a focused tree or of a field's suggestions has a
//! rim there instead of being a solid bar of the accent; the selected tab is not underlined, it
//! has a bar of its own; the cells a drawn shadow reaches are not shaded; and a drawing's braille
//! is blank where the terminal draws it. A free text is in the same cells in both.

use std::fmt::Debug;

use super::drawings::Web;
use super::orders::Rng;
use super::*;
use crate::core::canvas::{Part, PartState, Sign};
use crate::core::theme::{Theme, ThemeRole};
use crate::core::ui::Clock;
use crate::core::{ContextMenu, MenuItem, Toast};
use crate::render::{CHARACTER, GROUND, Kind, Scrolled, Shape, Style};
use crate::terminal::{Key, KeyEvent, MouseEvent, MouseKind};
use crate::widgets::{
    BarButton, Divider, KeyEntry, KeyGuide, Menu, MenuBar, Modal, Panel, PanelEvent, Picker,
    Prompt, Spinner, Split, TabStrip, TextField, TreeItem, TreeView,
};
use crate::{Color, Point, Rect, Size};

#[derive(Default)]
struct Heard(Vec<String>);

impl App for Heard {
    type Msg = String;

    fn update(&mut self, _ui: &mut Ui<Self>, msg: String) {
        self.0.push(msg);
    }
}

fn say<E: Debug>(event: E) -> Option<String> {
    Some(format!("{event:?}"))
}

/// A cell's character and what else it holds in its place.
type Held = (char, u16, bool, Option<(u32, u32)>);

struct Side {
    ui: Ui<Heard>,
    app: Heard,
    ids: Vec<WidgetId>,
    out: Vec<u8>,
}

impl Side {
    /// On a terminal that lets rows and marks glide.
    fn gliding() -> Self {
        let mut side = Self::new(true);
        side.ui.shapes.assumed_glides = true;
        side
    }

    fn new(shaped: bool) -> Self {
        let mut ui = Ui::<Heard>::new(60, 18);
        ui.shapes.assumed = shaped;
        // as high as in braille, so that the pointer is at the same place in both
        ui.shapes.assumed_sharp = shaped.then(|| ui.units().row);
        ui.shapes.assumed_texts = shaped;
        // a spinner stands still and a toast stays
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        let root = ui.root(Container::column());
        let row = |name: &str| MenuItem {
            hint: Some("ctrl+k".into()),
            ..MenuItem::new(name, name.to_string())
        };
        let sub = move || vec![row("new"), MenuItem::sub("more", vec![row("deep")]), row("old")];
        let mut bar = MenuBar::new(["file", "edit"].map(|t| Menu::new(t, move |_: &Heard| sub())));
        bar.search = Some("find".to_string());
        bar.trailing = vec![BarButton::new("◧"), BarButton::new("›")];
        let bar = ui.add(root, bar);
        let mut tabs = TabStrip::new(["one", "two", "three", "a longer one", "and one more"]);
        (tabs.closable, tabs.addable, tabs.movable, tabs.focusable) = (true, true, true, true);
        let tabs = ui.add(root, tabs);
        let split = ui.add(root, Split::new(0.4).grow(1.0));
        let panel = ui.add(split, Panel::collapsible(Panel::new("notes")));
        let leaf = |name: &str| TreeItem::new(name.to_string(), name);
        let tree = leaf("root").child(leaf("a").child(leaf("x"))).child(leaf("b")).child(leaf("c"));
        let tree = ui.add(panel, TreeView::new(tree).without_root().grow(1.0));
        let right = ui.add(split, Container::column());
        let words = |_: &Heard, text: &str| {
            let all = ["aa", "ab", "aé", "ba"].iter();
            all.filter(|w| !text.is_empty() && w.contains(text)).map(|&w| w.into()).collect()
        };
        let field = ui.add(right, TextField::new().suggest(words));
        ui.add(right, Divider::new(20));
        ui.add(right, Spinner::new(12));
        let label = ui.add(right, Label::new("some plain text"));
        let web = ui.add(right, Web::new().grow(1.0));
        ui.on(web, say::<[f32; 2]>);
        ui.on(panel, say::<PanelEvent>);
        ui.focus(tree);
        let ids = vec![tabs.into(), split.into(), panel.into(), tree.into(), field.into()];
        let ids = [ids, vec![right.into(), label.into(), bar.into(), web.into()]].concat();
        Self { ui, app: Heard::default(), ids, out: Vec::new() }
    }

    fn turn(&mut self) {
        self.ui.turn(&mut self.app);
        self.out.clear();
        self.ui.frame(&mut self.app, &mut self.out);
    }

    /// Every cell and its underline, but not that the buffer keeps something about it, which
    /// the shapes' marks alone may be.
    fn cells(&self) -> Vec<(Held, Color, Color, (Style, Color))> {
        let screen = self.ui.screen();
        let cell = |x, y| {
            let c = screen.get(x, y).unwrap();
            let held = (c.ch(), c.pad_low(), c.is_pad(), c.place());
            (held, c.fg, c.bg, (c.style(), screen.underline(x, y)))
        };
        (0..screen.height()).flat_map(|y| (0..screen.width()).map(move |x| cell(x, y))).collect()
    }

    fn rects(&self) -> Vec<Rect> {
        self.ids.iter().map(|&id| self.ui.rect(id)).collect()
    }

    /// The list without its keys, which a fresh paint hands out anew, and each cell's marks.
    fn laid(&self) -> (Vec<[u32; 10]>, Vec<u8>) {
        let screen = self.ui.screen();
        let list = screen.shapes().iter().map(|shape| {
            let mut words = shape.words();
            words[9] &= 0xFFFF;
            words
        });
        let list = list.collect();
        let marks = (0..screen.height())
            .flat_map(|y| (0..screen.width()).map(move |x| screen.mark(x, y)))
            .collect();
        (list, marks)
    }

    /// Everything painted and laid anew, as when the terminal first says it draws shapes.
    fn paint_afresh(&mut self) {
        self.ui.set_shapes(false);
        self.ui.set_shapes(true);
        self.turn();
    }

    /// The screen's characters and colours.
    fn text(&self) -> Vec<Option<(char, i32, i32)>> {
        let screen = self.ui.screen();
        let cells = (0..screen.height()).flat_map(|y| (0..screen.width()).map(move |x| (x, y)));
        let looks = |(x, y)| screen.get(x, y).map(|c| (c.ch(), c.fg.raw(), c.bg.raw()));
        cells.map(looks).collect()
    }

    /// Whether two looks' cells are the same but for what the top of this file names. Where a
    /// shadow is drawn, only the characters have to be, but for the half blocks of a cell shadow.
    fn same(&self, shaped_side: &Side) -> bool {
        let accent = self.ui.theme().accent;
        let [tabs, tree, right, web] = [0, 3, 5, 8].map(|at| self.ui.rect(self.ids[at]));
        let width = self.ui.screen().width() as usize;
        let (plain, shaped) = (self.cells(), shaped_side.cells());
        let mut solid = Vec::new();
        let drawn = |s: &&Shape| s.kind == Kind::Shadow && s.fill.is_default();
        let shadows: Vec<Rect> =
            shaped_side.ui.screen().shapes().iter().filter(drawn).map(Shape::spread).collect();
        let like = plain.iter().zip(&shaped).enumerate().all(|(at, (a, b))| {
            let (x, y) = ((at % width) as i32, (at / width) as i32);
            let dots = ('\u{2800}'..='\u{28FF}').contains(&a.0.0) && web.contains(x, y);
            if dots && b.0.0 == ' ' {
                return a.2 == b.2 || shadows.iter().any(|reach| reach.contains(x, y));
            }
            if shadows.iter().any(|reach| reach.contains(x, y)) {
                let at = |side: &Side| side.ui.screen().get(x, y).unwrap().ch();
                return a.0 == b.0 || at(shaped_side) == ' ' && matches!(at(self), '▀' | '▌' | '▘');
            }
            // the colour of a blank shows in its underline alone
            let lost = a.3.0 != b.3.0 && a.0.0 == ' ';
            let mut coloured = (a.1 == b.1 || lost) && a.2 == b.2;
            // below a pop-up the bar is dimmed, and is known by its place
            let bar = a.2 == accent || tree.contains(x, y) || right.contains(x, y);
            if !coloured && bar && !a.2.is_default() {
                if !solid.contains(&y) {
                    solid.push(y);
                }
                coloured = solid.len() <= 2;
            }
            let lined = |style: Style| match tabs.contains(x, y) {
                true => style.bits() & !Style::UNDERLINE.bits(),
                false => style.bits(),
            };
            let like = a.0 == b.0 && (lined(a.3.0), a.3.1) == (b.3.0.bits(), b.3.1) && coloured;
            if !like {
                eprintln!("({x}, {y}): {a:?}, with shapes {b:?}, accent rows {solid:?}");
            }
            like
        });
        like && plain.len() == shaped.len()
    }

    fn hits(&mut self) -> Vec<Option<WidgetId>> {
        let (width, height) = (self.ui.screen().width(), self.ui.screen().height());
        let mut hits = Vec::new();
        for y in 0..height {
            for x in 0..width {
                hits.push(self.ui.widget_at(&self.app, x, y));
            }
        }
        hits
    }
}

#[derive(Clone, Debug)]
enum Step {
    Key(KeyEvent),
    Mouse(MouseKind, i32, i32, i32),
    Paste(&'static str),
    Resize(i32, i32),
    Menu(i32, i32),
    Modal,
    Picker,
    Prompt,
    Guide,
    Toast,
}

fn step(rng: &mut Rng, size: Size) -> Step {
    let keys = [Key::Up, Key::Down, Key::Left, Key::Right, Key::Enter, Key::Escape, Key::Tab];
    let mut at = |most: i32| rng.below(most as u64 + 2) as i32 - 1;
    let (x, y) = (at(size.w), at(size.h));
    match rng.below(24) {
        0..=4 => Step::Key(KeyEvent::of(keys[rng.below(keys.len() as u64) as usize])),
        5 => {
            let mut key = KeyEvent::of(Key::Char);
            key.ch = ['a', 'é', '界', ' '][rng.below(4) as usize];
            Step::Key(key)
        }
        6..=9 => Step::Mouse(MouseKind::Motion, 3, x, y),
        10..=11 => Step::Mouse(MouseKind::Press, 0, x, y),
        12..=13 => Step::Mouse(MouseKind::Release, 0, x, y),
        14 => Step::Mouse(MouseKind::Motion, 0, x, y),
        15 => Step::Paste("two\nlines"),
        16 => Step::Resize(rng.below(70) as i32 + 1, rng.below(22) as i32 + 1),
        17 => Step::Menu(x, y),
        18 => Step::Modal,
        19 => Step::Picker,
        20 => Step::Prompt,
        21 => Step::Guide,
        22 => Step::Toast,
        _ => Step::Mouse(MouseKind::Press, 2, x, y),
    }
}

fn take(side: &mut Side, step: &Step) {
    let Side { ui, app, .. } = side;
    match *step {
        Step::Key(key) => ui.dispatch_key(app, &key),
        Step::Mouse(kind, button, x, y) => {
            let (px, py, shift, ctrl, alt) = (-1, -1, false, false, false);
            ui.dispatch_mouse(app, &MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt });
        }
        Step::Paste(text) => {
            ui.dispatch_paste(app, text);
        }
        Step::Resize(width, height) => ui.resize(width, height),
        Step::Menu(x, y) => {
            let items =
                vec![MenuItem::new("first", "1".into()), MenuItem::new("second", "2".into())];
            ui.open(ContextMenu::new(items, Point::new(x, y)));
        }
        Step::Modal => {
            ui.open(Modal::new("sure?"));
        }
        Step::Picker => {
            let names = (0..30).map(|n| format!("name {n}")).collect();
            let found = |_: &str, all: &[String], shown: &mut Vec<u32>| {
                shown.extend(0..all.len() as u32);
            };
            ui.open(Picker::new("pick", names).search(found));
        }
        Step::Prompt => {
            ui.open(Prompt::new("name", "a name"));
        }
        Step::Guide => {
            let entry = |key: &str| KeyEntry {
                key: key.to_string(),
                label: format!("does {key}"),
                group: false,
            };
            ui.open(KeyGuide::new("space", ["a", "ctrl+b", "c"].map(entry).to_vec()));
        }
        Step::Toast => ui.toast(Toast { text: "it is done".to_string(), ..Toast::default() }),
    }
    side.turn();
}

/// One script; answers how many shapes there were and how many of them drawings, how many
/// messages and how many of them a drawing's, how often what was kept was compared with a fresh
/// paint, how many free texts were drawn and how many were left to their cells, and how many areas
/// scrolled and marks glided.
fn play(seed: u64) -> [usize; 9] {
    let (mut shapes, mut drawn, mut compared, mut texts) = (0, 0, 0, [0; 2]);
    let (mut scrolled, mut marks) = (0, 0);
    let mut rng = Rng(seed);
    let (mut plain, mut shaped) = (Side::new(false), Side::new(true));
    let mut gliding = Side::gliding();
    // a third of them with a theme that paints its ground, a third on a terminal that has
    // said what its own looks like
    match seed % 3 {
        1 => {
            for side in [&mut plain, &mut shaped, &mut gliding] {
                let mut theme = Theme::very_vague();
                theme.panel_bg = Color::rgb(30, 40, 50);
                side.ui.set_theme(theme);
                side.ui.set_ground(Some(ThemeRole::PanelBg));
            }
        }
        2 => {
            for side in [&mut shaped, &mut gliding] {
                side.ui.set_terminal_ground(Color::rgb(20, 20, 30));
            }
        }
        _ => {}
    }
    if seed % 5 < 2 {
        for side in [&mut plain, &mut shaped, &mut gliding] {
            let mut settings = side.ui.overlay_settings();
            settings.shadows = true;
            side.ui.set_overlay_settings(settings);
        }
    }
    plain.turn();
    shaped.turn();
    gliding.turn();
    let mut pointer = None;
    for at in 0..60 {
        let next = step(&mut rng, Size::new(plain.ui.screen().width(), plain.ui.screen().height()));
        if let Step::Mouse(_, _, x, y) = next {
            pointer = Some((x, y));
        }
        take(&mut plain, &next);
        take(&mut shaped, &next);
        take(&mut gliding, &next);
        let here = format!("seed {seed}, step {at}: {next:?}");
        assert!(plain.same(&shaped), "cells, {here}");
        assert_eq!(plain.ui.focused().is_some(), shaped.ui.focused().is_some(), "{here}");
        let order = |side: &Side| side.ids.iter().position(|&id| side.ui.focused() == Some(id));
        assert_eq!(order(&plain), order(&shaped), "focus, {here}");
        assert_eq!(plain.rects(), shaped.rects(), "rects, {here}");
        assert_eq!(plain.ui.renderer.caret, shaped.ui.renderer.caret, "caret, {here}");
        assert_eq!(plain.app.0, shaped.app.0, "messages, {here}");
        let of = |side: &mut Side| {
            let ids = side.ids.clone();
            side.hits()
                .into_iter()
                .map(|hit| hit.map(|h| ids.iter().position(|&i| i == h)))
                .collect::<Vec<_>>()
        };
        assert_eq!(of(&mut plain), of(&mut shaped), "hits, {here}");
        assert!(plain.ui.screen().shapes().is_empty(), "{here}");
        // what glides is said beside the same cells, which stand on the same shapes
        assert!(shaped.cells() == gliding.cells(), "cells that glide, {here}");
        assert!(shaped.laid().1 == gliding.laid().1, "marks that glide, {here}");
        assert_eq!(shaped.rects(), gliding.rects(), "rects that glide, {here}");
        assert_eq!(shaped.ui.renderer.caret, gliding.ui.renderer.caret, "caret, {here}");
        assert_eq!(shaped.app.0, gliding.app.0, "messages, {here}");
        assert_eq!(of(&mut shaped), of(&mut gliding), "hits, {here}");
        assert!(shaped.ui.screen().scrolled().is_empty(), "{here}");
        let (list, areas) = (gliding.ui.screen().shapes(), gliding.ui.screen().scrolled());
        for (at, area) in areas.iter().enumerate() {
            let meets = |other: &Scrolled| !other.area.intersect(area.area).is_empty();
            assert!(!areas[..at].iter().any(meets), "{areas:?}, {here}");
        }
        for (at, mark) in list.iter().enumerate().filter(|(_, s)| s.glides.is_some()) {
            let twice =
                |s: &Shape| (s.kind, s.key, true) == (mark.kind, mark.key, s.glides.is_some());
            assert!(!list[..at].iter().any(twice), "{mark:?}, {here}");
            marks += 1;
        }
        scrolled += areas.len();
        let list = shaped.ui.screen().shapes();
        shapes += list.len();
        drawn += list.iter().filter(|s| s.kind == Kind::Drawing).count();
        for text in list.iter().filter(|s| s.kind == Kind::Text) {
            texts[usize::from(text.text.plain)] += 1;
        }
        // not at every step, so that what a partial repaint leaves behind has time to show
        if rng.one_in(4) {
            // a button let go where the pointer was never seen to move leaves a widget with
            // the light where it was; the turn is also one more for a layout to come to rest
            let (x, y) = pointer.unwrap_or((-1, -1));
            let seen_there = Step::Mouse(MouseKind::Motion, 3, x, y);
            take(&mut plain, &seen_there);
            take(&mut shaped, &seen_there);
            take(&mut gliding, &seen_there);
            let (kept, moving) = (shaped.laid(), gliding.laid());
            // the text look too may keep what a fresh paint would not: nothing to
            // compare with then
            let was = plain.text();
            plain.ui.invalidate_all();
            plain.turn();
            shaped.paint_afresh();
            gliding.paint_afresh();
            if was == plain.text() {
                let fresh = shaped.laid();
                let odd = kept.0.iter().zip(&fresh.0).find(|(a, b)| a != b);
                assert!(kept.0 == fresh.0, "list, {here}: {odd:x?}");
                assert!(kept.1 == fresh.1, "marks, {here}");
                let fresh = gliding.laid();
                let odd = moving.0.iter().zip(&fresh.0).find(|(a, b)| a != b);
                assert!(moving == fresh, "list that glides, {here}: {odd:x?}");
                compared += 1;
            }
        }
    }
    let seen = &shaped.app.0;
    let pointed = seen.iter().filter(|message| message.starts_with('[')).count();
    [shapes, drawn, seen.len(), pointed, compared, texts[0], texts[1], scrolled, marks]
}

#[test]
fn both_looks_show_and_do_the_same() {
    let mut all = [0; 9];
    for seed in 0..150 {
        let counts = play(seed);
        all = std::array::from_fn(|at| all[at] + counts[at]);
    }
    let [shapes, drawn, seen, pointed, compared, free, plain, scrolled, marks] = all;
    // the script reaches what it is there to reach
    assert!(
        shapes > 50_000 && drawn > 5_000 && seen - pointed > 20 && pointed > 100 && compared > 500,
        "{shapes} shapes, {drawn} drawings, {seen} messages, {pointed} of a drawing, \
         {compared} compared"
    );
    assert!(free > 2_000 && plain > 100, "{free} free texts and {plain} in cells alone");
    assert!(scrolled > 1_000 && marks > 1_000, "{scrolled} scrolled areas, {marks} marks");
}

/// A drawn shadow is soft on all sides: every cell it can reach lets it show and keeps its
/// colour, so that a second pop-up takes no darkened one for the ground there.
#[test]
fn a_drawn_shadow_takes_the_cell_shadow_s_place_and_shows_all_round() {
    let mut side = Side::new(true);
    let ground = Color::rgb(20, 30, 40);
    let mut theme = Theme::very_vague();
    theme.panel_bg = ground;
    // the style that darkens blank cells too
    theme.shadow_style = crate::core::theme::ShadowStyle::Block;
    side.ui.set_theme(theme);
    side.ui.set_ground(Some(ThemeRole::PanelBg));
    let mut settings = side.ui.overlay_settings();
    settings.shadows = true;
    side.ui.set_overlay_settings(settings);
    side.turn();
    // over the bare page, where no widget's shape has marked a cell or laid a ground
    let at = Point::new(32, 9);
    let items = || vec![MenuItem::new("New", "1".into()), MenuItem::new("Old", "2".into())];
    side.ui.open(ContextMenu::new(items(), at));
    side.turn();
    let screen = side.ui.screen();
    let menu = screen.shapes().iter().find(|s| s.kind == Kind::Shadow && s.fill.is_default());
    let menu = menu.expect("a drawn shadow").area;
    let reach = Rect::new(menu.x - 2, menu.y - 1, menu.w + 4, menu.h + 2);
    for y in reach.y..reach.bottom() {
        for x in reach.x..reach.right() {
            if !menu.contains(x, y) {
                assert_eq!(screen.get(x, y).unwrap().bg, ground, "darkened at {x},{y}");
                assert_eq!(screen.mark(x, y) & GROUND, GROUND, "painted over at {x},{y}");
                let under = |s: &Shape| s.kind == Kind::Ground && s.area.contains(x, y);
                assert!(screen.shapes().iter().any(under), "no ground at {x},{y}");
            }
        }
    }
    side.ui.open(ContextMenu::new(items(), Point::new(menu.right(), menu.y)));
    side.turn();
    // the second reads the cells under the first one's shadow for their ground
    let shapes = side.ui.screen().shapes();
    for shape in shapes.iter().filter(|s| s.kind == Kind::Ground) {
        assert_eq!(shape.fill, ground, "{:?}", shape.area);
    }
}

/// Grey lit onto the cells would cover the raised row that stands for them.
#[test]
fn the_pointer_on_the_focused_row_leaves_its_cells_to_the_shape() {
    let mut side = Side::new(true);
    // a layout may take one turn more to come to rest
    side.turn();
    side.turn();
    let tree = side.ui.rect(side.ids[3]);
    let cell = |side: &Side| {
        let screen = side.ui.screen();
        let at = (tree.right() - 2, tree.y);
        (screen.get(at.0, at.1).unwrap().bg, screen.mark(at.0, at.1) & GROUND)
    };
    let before = cell(&side);
    assert_eq!(before.1, GROUND, "the current row has its shape");
    take(&mut side, &Step::Mouse(MouseKind::Motion, 3, tree.x + 1, tree.y));
    assert_eq!(cell(&side), before);
}

/// A button an app paints itself: a fill of a colour and its word.
struct Pressed(ThemeRole);

impl Widget<Heard> for Pressed {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { focusable: true, clickable: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Heard>, canvas: &mut Canvas<'_>) {
        let bg = cx.theme().get(self.0);
        let area = Rect::new(0, 0, cx.rect().w, cx.rect().h);
        canvas.fill_rect(area, bg);
        canvas.text(area.w / 2 - 1, 0, "go", TextStyle { bg, ..TextStyle::default() });
    }
}

/// A disabled control's cells go flat, and its box with them: a box that still stood for the
/// colour would leave them to be painted over it.
#[test]
fn a_disabled_coloured_control_is_flat_in_its_box_too() {
    let mut ui = Ui::<Heard>::new(20, 6);
    ui.shapes.assumed = true;
    let root = ui.root(Container::column());
    let button = ui.add(root, Pressed(ThemeRole::Accent));
    ui.style_mut(button).unwrap().height = Some(1);
    ui.set_enabled(button, false);
    let mut side = Side { ui, app: Heard::default(), ids: Vec::new(), out: Vec::new() };
    side.turn();
    let at = side.ui.rect(button);
    let screen = side.ui.screen();
    let accent = side.ui.theme().get(ThemeRole::Accent);
    let body = screen.shapes().iter().find(|s| s.kind == Kind::Box && s.stands.is_some());
    let body = body.expect("a box");
    assert_eq!(body.stands, Some(screen.get(at.x, at.y).unwrap().bg));
    assert_ne!(body.fill, accent);
    assert_eq!(screen.mark(at.x, at.y) & GROUND, GROUND);
}

/// A check box an app paints itself, ticked.
struct Ticked;

impl Widget<Heard> for Ticked {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Heard>, canvas: &mut Canvas<'_>) {
        let ink = cx.theme().get(ThemeRole::Accent);
        let part = Part::Mark { sign: Sign::Check(true), ink, ground: Color::DEFAULT };
        canvas.part(part, Rect::new(0, 0, 3, 1), PartState::default());
        canvas.text(1, 0, "x", TextStyle { fg: ink, ..TextStyle::default() });
    }
}

#[test]
fn a_disabled_sign_and_its_box_go_dim() {
    let mut ui = Ui::<Heard>::new(20, 6);
    ui.shapes.assumed = true;
    let root = ui.root(Container::column());
    let ticked = ui.add(root, Ticked);
    ui.style_mut(ticked).unwrap().height = Some(1);
    ui.set_enabled(ticked, false);
    let mut side = Side { ui, app: Heard::default(), ids: Vec::new(), out: Vec::new() };
    side.turn();
    let (dim, accent) =
        (side.ui.theme().get(ThemeRole::Dim), side.ui.theme().get(ThemeRole::Accent));
    let shapes = side.ui.screen().shapes();
    let ticks: Vec<_> = shapes.iter().filter(|s| s.kind == Kind::Stroke).collect();
    assert_eq!(ticks.len(), 2);
    assert!(ticks.iter().all(|s| s.line == dim), "{ticks:?}");
    let boxed = shapes.iter().find(|s| s.kind == Kind::Box).expect("a box");
    assert_ne!(boxed.fill, accent);
    assert_ne!(boxed.line, accent);
}

/// A button with rounded ends, and under it the strips of a picked row and of a current one.
struct Rounded;

impl Widget<Heard> for Rounded {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Heard>, canvas: &mut Canvas<'_>) {
        let theme = cx.theme();
        let (cap, accent) = (theme.get(ThemeRole::Faint), theme.get(ThemeRole::Accent));
        let ink = |fg| TextStyle { fg, ..TextStyle::default() };
        let part = Part::Button { ground: cap, main: false };
        canvas.part(part, Rect::new(0, 0, 6, 1), PartState::default());
        canvas.text(0, 0, "▐", ink(cap));
        canvas.text(1, 0, " go ", TextStyle { bg: cap, ..TextStyle::default() });
        canvas.text(5, 0, "▌", ink(cap));
        let strip = Part::Strip { ink: accent, ground: Color::DEFAULT };
        canvas.part(strip, Rect::new(0, 1, 1, 1), PartState::default());
        canvas.text(0, 1, "▌", ink(accent));
        let current = PartState { current: true, ..PartState::default() };
        canvas.part(Part::Row(Color::DEFAULT), Rect::new(0, 2, 6, 1), current);
        canvas.text(0, 2, "▌", ink(accent));
    }
}

/// Half blocks take the ink of what is dimmed. What stands for them has to follow, or they are
/// painted over the round end and the strip that are drawn there.
#[test]
fn half_blocks_stay_with_their_parts_when_dimmed() {
    for theme in [Theme::very_vague(), Theme::NIGHT] {
        for disabled in [false, true] {
            let mut ui = Ui::<Heard>::new(40, 12);
            ui.shapes.assumed = true;
            ui.set_theme(theme.clone());
            let root = ui.root(Container::column());
            let rounded = ui.add(root, Rounded);
            ui.style_mut(rounded).unwrap().height = Some(3);
            let mut side = Side { ui, app: Heard::default(), ids: Vec::new(), out: Vec::new() };
            side.turn();
            let at = side.ui.rect(rounded);
            let blocks = [(0, 0), (5, 0), (0, 1), (0, 2)].map(|(x, y)| (at.x + x, at.y + y));
            let look = |side: &Side| {
                let screen = side.ui.screen();
                blocks.map(|(x, y)| (screen.get(x, y).unwrap().fg, screen.mark(x, y)))
            };
            let before = look(&side);
            assert_eq!(before.map(|(_, mark)| mark), [GROUND | CHARACTER; 4]);
            if disabled {
                side.ui.set_enabled(rounded, false);
            } else {
                let mut modal = Modal::new("sure?");
                modal.force_width = Some(10);
                side.ui.open(modal);
            }
            side.turn();
            let after = look(&side);
            assert!(before.iter().zip(after).all(|(b, a)| b.0 != a.0), "not dimmed: {after:?}");
            let marks = after.map(|(_, mark)| mark);
            assert_eq!(marks, [GROUND | CHARACTER; 4], "painted over, disabled {disabled}");
        }
    }
}

/// A switch turned off.
struct Switched;

impl Widget<Heard> for Switched {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Heard>, canvas: &mut Canvas<'_>) {
        let ink = cx.theme().get(ThemeRole::Text);
        let part = Part::Mark { sign: Sign::Switch(false), ink, ground: Color::DEFAULT };
        canvas.part(part, Rect::new(0, 0, 5, 1), PartState::default());
    }
}

/// On a terminal that has said its ground, a theme without one has its edges off that: a
/// disabled control keeps them, and a rule in the accent does not stay bright.
#[test]
fn a_disabled_control_keeps_the_rim_the_terminals_ground_gives_it() {
    let rim = |enabled: bool, switch: bool| {
        let mut ui = Ui::<Heard>::new(20, 6);
        ui.shapes.assumed = true;
        ui.set_terminal_ground(Color::rgb(20, 20, 30));
        let root = ui.root(Container::column());
        let control: WidgetId = if switch {
            ui.add(root, Switched).into()
        } else {
            ui.add(root, Pressed(ThemeRole::Faint)).into()
        };
        ui.style_mut(control).unwrap().height = Some(1);
        ui.set_enabled(control, enabled);
        let mut side = Side { ui, app: Heard::default(), ids: Vec::new(), out: Vec::new() };
        side.turn();
        let shapes = side.ui.screen().shapes();
        shapes.iter().find(|s| s.kind == Kind::Box).expect("a box").line
    };
    assert_eq!(rim(false, false), rim(true, false));
    assert_eq!(rim(false, true), rim(true, true));
}

/// A rule an app draws in the accent.
struct Ruled;

impl Widget<Heard> for Ruled {
    type Event = ();

    fn paint(&mut self, cx: &View<'_, Heard>, canvas: &mut Canvas<'_>) {
        let ink = cx.theme().get(ThemeRole::Accent);
        canvas.part(Part::Line(Color::DEFAULT, ink), Rect::new(0, 0, 4, 1), PartState::default());
    }
}

#[test]
fn a_disabled_rule_in_the_accent_goes_dim() {
    let mut ui = Ui::<Heard>::new(20, 6);
    ui.shapes.assumed = true;
    let root = ui.root(Container::column());
    let ruled = ui.add(root, Ruled);
    ui.style_mut(ruled).unwrap().height = Some(1);
    ui.set_enabled(ruled, false);
    let mut side = Side { ui, app: Heard::default(), ids: Vec::new(), out: Vec::new() };
    side.turn();
    let shapes = side.ui.screen().shapes();
    let line = shapes.iter().find(|s| s.kind == Kind::Line).expect("a line").line;
    assert_eq!(line, side.ui.theme().get(ThemeRole::Dim));
}

#[test]
fn a_drawn_folder_arrow_is_hit_where_it_is_seen_and_a_character_only_in_its_column() {
    for shaped in [false, true] {
        let mut ui = Ui::<Heard>::new(20, 6);
        ui.shapes.assumed = shaped;
        let folder = TreeItem::new("a", "a").child(TreeItem::new("x", "x"));
        let root = TreeItem::new("r", "r").child(folder).child(TreeItem::new("b", "b"));
        let tree = ui.root(TreeView::new(root).without_root());
        ui.on(tree, say);
        let mut side = Side { ui, app: Heard::default(), ids: Vec::new(), out: Vec::new() };
        side.turn();
        // whether a click there opened or closed something
        let mut toggles = |x, y| {
            side.app.0.clear();
            for kind in [MouseKind::Press, MouseKind::Release] {
                let event = MouseEvent {
                    x,
                    y,
                    kind,
                    button: 0,
                    px: -1,
                    py: -1,
                    shift: false,
                    ctrl: false,
                    alt: false,
                };
                side.ui.dispatch_mouse(&mut side.app, &event);
                side.turn();
            }
            side.app.0.iter().any(|told| told.starts_with("Toggled"))
        };
        assert_eq!([(0, 0), (1, 0), (2, 0)].map(|(x, y)| toggles(x, y)), [true, shaped, false]);
        // "b", the last row, has no arrow
        assert!(!toggles(1, 1) && !toggles(0, 1), "{shaped}");
    }
}
