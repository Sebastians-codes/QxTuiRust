use super::*;
use crate::core::theme::RowMark;
use crate::render::drawing::{Mark, Measure};
use crate::render::{Anchor, CHARACTER, GROUND};

/// Paints on a canvas that fills a buffer of `w` by `h`.
fn painted(w: i32, h: i32, paint: impl FnOnce(&mut Canvas<'_>)) -> CellBuffer {
    let mut b = CellBuffer::new(w, h);
    let all = Rect::new(0, 0, w, h);
    paint(&mut Canvas::new(&mut b, all, all, &Theme::NIGHT));
    b
}

fn row(b: &CellBuffer, y: i32) -> String {
    let cells = (0..b.width()).filter_map(|x| b.get(x, y));
    let line: String = cells.filter(|c| !c.is_pad()).map(|c| c.ch()).collect();
    line.trim_end().to_owned()
}

#[test]
fn the_canvas_draws_boxes_rules_and_wrapped_text_all_inside_the_widget() {
    let b = painted(20, 6, |c| {
        c.fill(Color::DEFAULT);
        c.frame(c.bounds(), &BoxStyle::ROUNDED, None, Some("card"), None);
        let plain = TextStyle::default();
        let lines = c.wrapped(2, 1, 15, "one two three four five", plain, i32::MAX);
        c.hline(1, 1 + lines, c.width() - 2, c.color(ThemeRole::Border), '─');
        c.text_centered(4, "end", plain);
        c.style(8, 4, 3, Style::UNDERLINE);
        c.underline(-4, 4, 13, Color::palette(1));
        c.underline(19, 0, 9, Color::palette(1));
        c.underline(0, 6, 9, Color::palette(1));
    });
    assert_eq!(row(&b, 0), "╭─ card ───────────╮");
    assert_eq!(row(&b, 1), "│ one two three    │");
    assert_eq!(row(&b, 2), "│ four five        │");
    assert_eq!(row(&b, 3), "│──────────────────│");
    assert_eq!(row(&b, 4), "│       end        │");
    assert_eq!(row(&b, 5), "╰──────────────────╯");
    assert!(b.get(8, 4).unwrap().style().has(Style::UNDERLINE));
    let red = |y| (0..20).filter(|&x| b.underline(x, y) == Color::palette(1)).collect::<Vec<_>>();
    assert_eq!((red(0), red(4), red(5)), (vec![19], (0..9).collect(), vec![]));
}

#[test]
fn a_canvas_counts_from_the_widget_and_keeps_to_it() {
    let theme = Theme::NIGHT;
    let mut b = CellBuffer::new(20, 4);
    let widget = Rect::new(4, 1, 12, 2);
    let mut c = Canvas::new(&mut b, widget, widget, &theme);
    c.fill(Color::DEFAULT);
    let dim = TextStyle { fg: c.color(ThemeRole::Dim), ..TextStyle::default() };
    c.text(0, 0, "level", dim);
    c.text_right(0, "3/10", TextStyle::default(), 0);
    c.fill_rect(Rect::new(0, 1, 3, 1), theme.accent);
    assert_eq!(c.text(100, 0, "far outside", TextStyle::default()), 0);
    assert_eq!(c.text(0, 2, "below", TextStyle::default()), 0);
    assert!(c.cell(12, 0).is_none());

    assert_eq!(row(&b, 1), "    level   3/10");
    assert_eq!(row(&b, 3), "");
    assert_eq!(b.get(6, 2).unwrap().bg, theme.accent);
    assert_ne!(b.get(7, 2).unwrap().bg, theme.accent);
}

#[test]
fn a_widget_half_off_screen_paints_what_shows() {
    let mut b = CellBuffer::new(6, 3);
    let widget = Rect::new(-3, -1, 8, 3);
    let theme = Theme::NIGHT;
    let mut c = Canvas::new(&mut b, widget, widget, &theme);
    c.text(0, 1, "abcdefgh", TextStyle::default());
    c.style(0, 1, 100, Style::UNDERLINE);
    c.style(0, 0, i32::MAX, Style::UNDERLINE);
    c.hline(i32::MIN, 1, 3, Color::DEFAULT, '-');
    c.fill_rect(Rect::new(i32::MAX, i32::MAX, i32::MAX, i32::MAX), theme.accent);
    assert_eq!(row(&b, 0), "defgh");
    assert!(b.get(4, 0).unwrap().style().has(Style::UNDERLINE));
}

#[test]
fn a_canvas_within_the_canvas_scrolls_the_whole_widget() {
    let mut b = CellBuffer::new(20, 5);
    let widget = Rect::new(4, 1, 12, 3);
    let theme = Theme::NIGHT;
    let mut said = Vec::new();
    let mut c = Canvas::new(&mut b, widget, widget, &theme).with_scrolls(&mut said);
    c.clipped(Rect::new(1, 1, 5, 1)).scrolls(Rect::new(0, 0, 12, 3), 2);
    let visible = Rect::new(5, 2, 5, 1);
    assert_eq!(said, [Said { area: widget, visible, offset: 2 }]);
}

#[test]
fn a_shape_lies_on_the_grounds_behind_it_and_keeps_them_when_painted_alone() {
    let (blue, red) = (Color::rgb(0, 0, 9), Color::rgb(9, 0, 0));
    let theme = Theme::NIGHT_RGB;
    let mut b = CellBuffer::new(12, 4);
    b.fill_rect(Rect::new(0, 0, 12, 3), Cell::new(' ', Color::DEFAULT, blue));
    let widget = Rect::new(2, 1, 6, 3);
    let button = Shape { area: Rect::new(0, 0, 6, 3), fill: red, ..Shape::default() };
    let mut paint = |list: &mut Vec<Shape>, before: Option<&[Shape]>| {
        let mut c = Canvas::new(&mut b, widget, widget, &theme).with_shapes(
            list,
            before,
            Default::default(),
            None,
        );
        c.shape(button);
        c.fill(red);
    };
    let mut first = Vec::new();
    paint(&mut first, None);
    let [ground, shape] = first[..] else { panic!("{first:?}") };
    // the third row had the terminal's own ground, which needs no shape
    assert_eq!(
        (ground.kind, ground.area, ground.fill),
        (Kind::Ground, Rect::new(2, 1, 6, 2), blue)
    );
    assert_eq!((shape.kind, shape.area), (Kind::Box, widget));
    // its own red is what the cells hold now
    let mut again = Vec::new();
    paint(&mut again, Some(&first));
    assert_eq!(again, first);
}

#[test]
fn without_shapes_there_are_none() {
    painted(4, 1, |c| {
        assert!(!c.has_shapes());
        c.shape(Shape { area: Rect::new(0, 0, 4, 1), ..Shape::default() });
    });
}

/// A drawing over the whole canvas on `theme`'s ground, with a line from corner to corner.
fn crossed(c: &mut Canvas<'_>, ground: Color) {
    let mut points = Points::new();
    points.edit().extend([[0.0, 0.0], [60.0, 60.0]]);
    let mut marks = Marks::new();
    marks.edit().push(Mark::line(0, 1, Measure::fixed(1.0), Color::rgb(9, 9, 9)));
    c.fill(ground);
    let area = Rect::new(0, 0, c.width(), c.height());
    c.drawing(area, (&points, &marks), Camera { x: 3.0, y: 6.0, zoom: 1.0 }, ground);
}

#[test]
fn a_drawing_is_a_shape_where_it_is_drawn_sharp_and_braille_elsewhere() {
    let theme = Theme::very_vague();
    let page = Color::rgb(4, 5, 6);
    let widget = Rect::new(-2, -1, 12, 6);
    for (shapes, sharp) in [(false, false), (true, false), (true, true)] {
        let mut b = CellBuffer::new(8, 4);
        let (mut list, mut drawings) = (Vec::new(), Drawings::default());
        let screen = Rect::new(0, 0, 8, 4);
        let mut c = Canvas::new(&mut b, widget, screen, &theme);
        if shapes {
            let sharp = sharp.then_some(Sharp {
                drawings: &mut drawings,
                row: 4.5,
                room: usize::MAX,
                earlier: &[],
            });
            c = c.with_shapes(&mut list, None, Under::default(), sharp);
        }
        assert_eq!(c.units().row, if sharp { 4.5 } else { 4.0 });
        crossed(&mut c, page);
        let dots = (0..32).filter(|i| b.get(i % 8, i / 8).unwrap().ch() != ' ').count();
        let own = |s: &Shape| (s.kind, s.area, s.fill) == (Kind::Ground, screen, page);
        assert_eq!(dots > 0, !sharp, "{dots} cells of dots");
        // with its ground laid it is taken for no control
        assert_eq!(list.first().is_some_and(own), shapes, "{list:?}");
        assert_eq!(list.len(), usize::from(shapes) + usize::from(sharp));
        assert_eq!(drawings.is_empty(), !sharp);
        if let [_, shape] = list[..] {
            // where the middle of the drawing lies follows the corner that is cut off
            let seen = Seen { x: 1.5 - 2.0, y: 6.0 / 4.5 - 1.0, zoom: 1.0 };
            assert_eq!((shape.kind, shape.area, shape.seen), (Kind::Drawing, screen, seen));
            assert_eq!((shape.stands, shape.fill_alpha), (Some(page), 0));
            assert_eq!(drawings.points(shape.lists[0]).len(), 2);
            assert_eq!(drawings.marks(shape.lists[1]).len(), 1);
        }
    }
}

#[test]
fn text_on_a_dark_fill_is_white() {
    let (dark, pale) = (Color::rgb(11, 99, 206), Color::rgb(230, 190, 190));
    let red = Color::palette(196);
    let (near_black, near_white) = (Color::palette(232), Color::palette(231));
    painted(4, 1, |c| {
        let inks = [dark, pale, Color::DEFAULT, red].map(|fill| c.ink_on(fill));
        assert_eq!(inks, [near_white, near_black, near_black, near_black]);
    });
    let mut b = CellBuffer::new(4, 1);
    shaped(&mut b, &Theme::very_vague(), |c| {
        // white on red looks right where the fill is drawn with its rim, though it reads no better
        let inks = [dark, pale, Color::DEFAULT, red].map(|fill| c.ink_on(fill));
        assert_eq!(inks, [near_white, near_black, near_black, near_white]);
    });
}

/// The shapes `paint` lays on a canvas filling `b`, with the marks the finished cells get.
fn shaped(b: &mut CellBuffer, theme: &Theme, paint: impl FnOnce(&mut Canvas<'_>)) -> Vec<Shape> {
    let all = Rect::new(0, 0, b.width(), b.height());
    let mut list = Vec::new();
    paint(&mut Canvas::new(b, all, all, theme).with_shapes(
        &mut list,
        None,
        Default::default(),
        None,
    ));
    b.shapes_mut().clone_from(&list);
    b.mark_all_dirty();
    b.mark_shapes();
    list
}

#[test]
fn a_drawn_sign_takes_the_place_of_its_character_on_its_own_ground_only() {
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(4, 1);
    let accent = theme.accent;
    let list = shaped(&mut b, &theme, |c| {
        let sign = Sign::ChevronDown;
        let part = Part::Mark { sign, ink: theme.dim, ground: Color::DEFAULT };
        c.part(part, Rect::new(0, 0, 1, 1), PartState::default());
        c.part(part, Rect::new(2, 0, 1, 1), PartState::default());
        c.text(0, 0, "▾", TextStyle::default());
        // something else is there now, on a ground of its own
        c.text(2, 0, "x", TextStyle { bg: accent, ..TextStyle::default() });
    });
    assert_eq!(list.iter().filter(|s| s.kind == Kind::Stroke).count(), 4);
    assert_eq!(b.mark(0, 0), GROUND | CHARACTER);
    assert_eq!(b.mark(2, 0), 0);
}

#[test]
fn a_sign_on_a_ground_no_part_stands_for_has_that_ground_laid_under_it() {
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(2, 1);
    let ground = theme.accent;
    let list = shaped(&mut b, &theme, |c| {
        let part = Part::Mark { sign: Sign::Check(false), ink: theme.dim, ground };
        c.part(part, c.bounds(), PartState::default());
    });
    assert_eq!((list[0].kind, list[0].fill, list[0].area), (Kind::Ground, ground, list[1].area));
}

#[test]
fn a_part_is_nothing_without_the_look_and_cut_to_the_widget_with_it() {
    let theme = Theme::very_vague();
    let every = [
        Part::Surface(theme.border),
        Part::Popup(theme.panel_bg),
        Part::TitleBar(Color::DEFAULT),
        Part::Control(theme.accent),
        Part::Field(Color::DEFAULT),
        Part::Row(Color::DEFAULT),
        Part::Line(Color::DEFAULT, Color::DEFAULT),
        Part::Grip,
        Part::Thumb(Color::DEFAULT),
        Part::Mark { sign: Sign::Switch(true), ink: theme.text, ground: Color::DEFAULT },
        Part::Badge(theme.accent),
    ];
    let state = PartState { current: true, focus: true, ..PartState::default() };
    let around = Rect::new(-2, 0, 12, 3);
    painted(8, 3, |c| {
        every.into_iter().for_each(|part| c.part(part, around, state));
    });
    for part in every {
        let mut b = CellBuffer::new(8, 3);
        let list = shaped(&mut b, &theme, |c| c.part(part, around, state));
        assert!(!list.is_empty(), "{part:?}");
        let screen = Rect::new(0, 0, 8, 3);
        assert!(list.iter().all(|s| s.area.intersect(screen) == s.area), "{part:?} {list:?}");
    }
}

#[test]
fn a_panel_on_the_terminals_own_ground_takes_its_colours_from_what_that_looks_like() {
    let theme = Theme::very_vague();
    let terminal = Color::rgb(23, 23, 36);
    let mut b = CellBuffer::new(20, 6);
    let mut list = Vec::new();
    let all = Rect::new(0, 0, 20, 6);
    let under = Under { terminal, ..Under::default() };
    Canvas::new(&mut b, all, all, &theme).with_shapes(&mut list, None, under, None).frame(
        all,
        &BoxStyle::ROUNDED,
        None,
        Some("notes"),
        None,
    );
    let boxes: Vec<Shape> = list.into_iter().filter(|s| s.kind == Kind::Box).collect();
    let [card, band] = boxes[..] else { panic!("{boxes:?}") };
    for shape in [card, band] {
        assert!(shape.fill_alpha == 255 && shape.fill.is_rgb(), "{shape:?}");
        assert!(shape.fill.luma() > terminal.luma(), "{shape:?}");
    }
    assert!(band.fill.luma() > card.fill.luma());
    // the band has the first row, and the card starts with it: its line stays in sight above
    assert_eq!((card.inset[1], band.inset[1]), (0, 1));
}

#[test]
fn a_pop_up_on_the_terminals_own_ground_takes_its_hue_and_stands_for_its_cells() {
    let theme = Theme::very_vague();
    let terminal = Color::rgb(30, 30, 46);
    let ground = theme.overlay_ground();
    let mut list = Vec::new();
    let part = Part::Popup(ground);
    parts::shapes(part, Rect::new(0, 0, 8, 4), PartState::default(), &theme, terminal, |s| {
        list.push(s)
    });
    let boxed = *list.last().unwrap();
    let [r, g, b] = [boxed.fill.r(), boxed.fill.g(), boxed.fill.b()];
    assert!(b > r && r == g && boxed.fill.luma() > terminal.luma(), "{boxed:?}");
    // the cells are still the theme's own, which the box covers
    assert_eq!(boxed.stands, Some(ground));
}

/// The box a part is drawn as, the topmost of those that show.
fn boxed(part: Part, state: PartState, theme: &Theme, terminal: Color) -> Shape {
    let mut list = Vec::new();
    parts::shapes(part, Rect::new(0, 0, 8, 1), state, theme, terminal, |s| list.push(s));
    *list.iter().rfind(|s| s.kind == Kind::Box && s.fill_alpha > 0).unwrap()
}

#[test]
fn every_neutral_of_the_look_has_the_hue_of_the_terminals_own_ground() {
    let theme = Theme::very_vague();
    let terminal = Color::rgb(30, 30, 46);
    let (menu, plain) = (theme.overlay_ground(), PartState::default());
    let over = PartState { hover: true, ..plain };
    let parts = [
        (Part::Surface(theme.border), plain),
        (Part::Popup(menu), plain),
        (Part::TitleBar(Color::DEFAULT), plain),
        (Part::TitleBar(menu), plain),
        (Part::Control(Color::DEFAULT), plain),
        (Part::Control(menu), over),
        (Part::Row(Color::DEFAULT), over),
        (Part::Row(theme.faint), over),
        (Part::Row(menu), over),
    ];
    for (part, state) in parts {
        let shape = boxed(part, state, &theme, terminal);
        for color in [shape.fill, shape.fill_to.unwrap_or(shape.fill)] {
            assert!(color.luma() > terminal.luma(), "{part:?} {color:?}");
            assert!(color.r() == color.g() && color.b() - color.r() >= 16, "{part:?} {color:?}");
        }
    }
}

#[test]
fn a_surface_is_lighter_at_its_top_or_darker_at_its_bottom_where_it_is_light() {
    let mut theme = Theme::very_vague();
    for (ground, own_at_top) in [(Color::rgb(30, 30, 46), false), (Color::rgb(240, 238, 230), true)]
    {
        theme.panel_bg = ground;
        let card = boxed(Part::Surface(theme.border), PartState::default(), &theme, ground);
        let low = card.fill_to.unwrap();
        assert!(card.fill.luma() > low.luma(), "{card:?}");
        assert_eq!(if own_at_top { card.fill } else { low }, ground);
    }
    theme.panel_bg = Color::rgb(30, 30, 46);
    theme.shapes.gradient = 0;
    let card = boxed(Part::Surface(theme.border), PartState::default(), &theme, theme.panel_bg);
    assert_eq!((card.fill, card.fill_to), (theme.panel_bg, None));
}

#[test]
fn a_field_is_sunk_into_what_it_is_on_in_a_dialog_too() {
    let terminal = Color::rgb(30, 30, 46);
    let mut own = Theme::very_vague();
    (own.panel_bg, own.overlay) = (Color::rgb(16, 26, 34), Some(Color::rgb(20, 33, 43)));
    let mut light = Theme::very_vague();
    (light.panel_bg, light.overlay) = (Color::rgb(251, 251, 252), None);
    let plain = PartState::default();
    for theme in [Theme::very_vague(), own, light] {
        let page = boxed(Part::Surface(theme.border), plain, &theme, terminal);
        let dialog = boxed(Part::Popup(theme.overlay_ground()), plain, &theme, terminal);
        for (ground, on) in [(Color::DEFAULT, page), (theme.overlay_field(), dialog)] {
            let field = boxed(Part::Field(ground), plain, &theme, terminal);
            // the end that is the ground itself: the lower one of a dark box
            let [top, low] = [on.fill, on.fill_to.unwrap()];
            let own = if low.luma() < 128 { low } else { top };
            let deep = own.luma() - field.fill.luma();
            assert!((5..=20).contains(&deep), "{deep} deep: {field:?} on {on:?}");
            assert_eq!((field.fill_to, field.stands), (None, Some(ground)));
        }
    }
}

#[test]
fn a_fields_own_colour_is_kept_in_a_dialog() {
    let mut theme = Theme::very_vague();
    let (own, terminal) = (Color::rgb(60, 20, 20), Color::rgb(30, 30, 46));
    theme.field = Some(own);
    assert_eq!(theme.overlay_field(), own);
    let field = boxed(Part::Field(own), PartState::default(), &theme, terminal).fill;
    assert!(field.r() > 2 * field.b() && field.g() == field.b(), "{field:?}");
}

#[test]
fn a_hovered_row_takes_the_hue_of_a_themes_own_ground() {
    let mut theme = Theme::very_vague();
    let (page, terminal) = (Color::rgb(16, 26, 34), Color::rgb(30, 30, 46));
    let hover = PartState { hover: true, ..PartState::default() };
    theme.panel_bg = page;
    let row = boxed(Part::Row(theme.faint), hover, &theme, terminal);
    assert_eq!((row.fill, row.stands), (page.lifted(theme.shapes.lift.hover), Some(theme.faint)));
    // with nothing known of what is under it, the grey is all there is
    theme.panel_bg = Color::DEFAULT;
    let row = boxed(Part::Row(theme.faint), hover, &theme, Color::DEFAULT);
    assert_eq!(row.fill, theme.faint);
}

#[test]
fn every_state_of_a_part_has_the_same_shapes_so_that_each_can_fade_into_the_next() {
    let theme = Theme::very_vague();
    let ground = Color::DEFAULT;
    let states = [
        PartState::default(),
        PartState { hover: true, ..PartState::default() },
        PartState { focus: true, ..PartState::default() },
        PartState { pressed: true, ..PartState::default() },
        PartState { current: true, ..PartState::default() },
        PartState { disabled: true, ..PartState::default() },
    ];
    let parts = [
        Part::Button { ground, main: false },
        Part::Button { ground, main: true },
        Part::Control(theme.accent),
        Part::Field(ground),
        Part::Row(ground),
        Part::BareRow(ground),
        Part::Trough(ground),
        Part::Segment(ground),
        Part::Mark { sign: Sign::Switch(false), ink: theme.text, ground },
        Part::Search(ground),
        Part::Tab(ground),
        Part::Line(ground, Color::DEFAULT),
        Part::Disc { ink: theme.text, ground },
        Part::Strip { ink: theme.accent, ground },
        Part::Cap { ground, on: ground },
        Part::Scrollbar { ground, thumb: ground, from: 0, to: 8 },
    ];
    for part in parts {
        let lists = states.map(|state| {
            let mut list = Vec::new();
            let area = Rect::new(0, 0, 8, 1);
            parts::shapes(part, area, state, &theme, ground, |s| list.push((s.kind, s.area)));
            list
        });
        assert!(lists.iter().all(|list| *list == lists[0]), "{part:?} {lists:?}");
    }
}

#[test]
fn every_button_of_a_look_is_the_same_box_whatever_its_cells_are_painted_with() {
    let theme = Theme::very_vague();
    let looks = [theme.faint, theme.panel_bg, theme.title].map(|ground| {
        let part = Part::Button { ground, main: false };
        let shape = boxed(part, PartState::default(), &theme, Color::DEFAULT);
        (shape.fill, shape.fill_to, shape.line, shape.radius)
    });
    assert!(looks.iter().all(|look| *look == looks[0]), "{looks:?}");
}

#[test]
fn a_switch_shows_one_of_its_two_knobs() {
    let theme = Theme::very_vague();
    for on in [false, true] {
        let mut b = CellBuffer::new(5, 1);
        let part = Part::Mark { sign: Sign::Switch(on), ink: theme.text, ground: Color::DEFAULT };
        let list = shaped(&mut b, &theme, |c| c.part(part, c.bounds(), PartState::default()));
        let [track, off, turned] = list[..] else { panic!("{list:?}") };
        assert_eq!(track.area, Rect::new(0, 0, 5, 1));
        assert_eq!((off.fill_alpha > 0, turned.fill_alpha > 0), (!on, on));
        assert!(off.area.x < turned.area.x);
    }
}

#[test]
fn the_half_blocks_of_a_rounded_end_are_stood_for_by_the_part() {
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(5, 1);
    let cap = theme.faint;
    shaped(&mut b, &theme, |c| {
        let part = Part::Button { ground: cap, main: false };
        c.part(part, c.bounds(), PartState::default());
        c.text(0, 0, "▐", TextStyle { fg: cap, ..TextStyle::default() });
        c.text(1, 0, " a ", TextStyle { bg: cap, ..TextStyle::default() });
        c.text(4, 0, "▌", TextStyle { fg: theme.accent, ..TextStyle::default() });
    });
    assert_eq!(b.mark(0, 0), GROUND | CHARACTER);
    assert_eq!(b.mark(1, 0), GROUND);
    // a half block of another ink says something of its own
    assert_eq!(b.mark(4, 0), 0);
}

/// Themes of 24-bit colours and of the palette's, dark ones and a light one.
fn themes() -> [Theme; 5] {
    let light = Theme {
        panel_bg: Color::rgb(245, 245, 245),
        overlay: None,
        text: Color::rgb(30, 30, 30),
        accent: Color::rgb(0, 90, 180),
        ..Theme::very_vague()
    };
    [Theme::very_vague(), Theme::NIGHT, Theme::NIGHT_RGB, Theme::MONO, light]
}

#[test]
fn a_switchs_knob_shows_on_its_track_in_every_theme() {
    let themes = themes();
    // as far apart as two colours are, by the measure for reading
    let contrast = |a: Color, b: Color| {
        let light = |c: Color| {
            let c = c.to_rgb();
            let channel = |v: u8| (f32::from(v) / 255.0).powf(2.2);
            0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b()) + 0.05
        };
        light(a).max(light(b)) / light(a).min(light(b))
    };
    for (theme, on) in themes.iter().flat_map(|theme| [(theme, false), (theme, true)]) {
        let part = Part::Mark { sign: Sign::Switch(on), ink: theme.text, ground: Color::DEFAULT };
        let mut list = Vec::new();
        let area = Rect::new(0, 0, 5, 1);
        parts::shapes(part, area, PartState::default(), theme, Color::DEFAULT, |s| list.push(s));
        let [track, off, turned] = list[..] else { panic!("{list:?}") };
        let knob = if on { turned } else { off };
        let found = contrast(knob.fill, track.fill);
        assert!(found >= 2.0, "{found} on {on}: {knob:?} {track:?}");
        // and a track that is off shows on a row lit under the pointer
        let ground = theme.overlay_ground();
        let part = Part::Mark { sign: Sign::Switch(false), ink: theme.text, ground };
        let mut list = Vec::new();
        parts::shapes(part, area, PartState::default(), theme, ground, |s| list.push(s));
        let row = ground.lifted(theme.shapes.lift.hover);
        let found = contrast(list[0].fill, row);
        assert!(found >= 1.08, "{found}: {:?} on {row:?}", list[0].fill);
    }
}

/// The shapes of a part over `area`, at rest or not.
fn laid(part: Part, area: Rect, state: PartState, theme: &Theme) -> Vec<Shape> {
    let mut list = Vec::new();
    parts::shapes(part, area, state, theme, Color::DEFAULT, |s| list.push(s));
    list
}

#[test]
fn a_row_at_rest_shows_nothing_and_the_mark_of_the_current_one_only_where_there_is_room() {
    let theme = Theme::very_vague();
    let (area, rest) = (Rect::new(0, 0, 8, 1), PartState::default());
    let current = PartState { current: true, ..rest };
    let seen = |s: &Shape| match s.kind {
        Kind::Shadow => s.strength > 0,
        _ => s.fill_alpha > 0 || s.line_alpha > 0,
    };
    for (part, marked) in
        [(Part::Row(Color::DEFAULT), true), (Part::BareRow(Color::DEFAULT), false)]
    {
        assert!(!laid(part, area, rest, &theme).iter().any(seen), "{part:?}");
        let list = laid(part, area, current, &theme);
        assert!(list[1].fill_alpha == 255 && list[1].line_alpha == 255, "{part:?}");
        assert_eq!(list[2].fill_alpha > 0, marked, "{part:?}");
    }
}

#[test]
fn a_scrollbars_thumb_lies_to_a_sixteenth_of_a_row_over_its_characters() {
    let theme = Theme::very_vague();
    let (track, thumb) = (theme.faint, theme.dim);
    let mut b = CellBuffer::new(1, 5);
    let list = shaped(&mut b, &theme, |c| {
        let part = Part::Scrollbar { ground: track, thumb, from: 20, to: 50 };
        c.part(part, c.bounds(), PartState::default());
        for y in 0..5 {
            let bg = if (2..4).contains(&y) { thumb } else { track };
            c.text(0, y, "⣿", TextStyle { bg, ..TextStyle::default() });
        }
    });
    let piece = list.last().unwrap();
    assert_eq!((piece.area, piece.inset[1], piece.inset[3]), (Rect::new(0, 1, 1, 3), 4, 14));
    assert!((0..5).all(|y| b.mark(0, y) == GROUND | CHARACTER));
}

#[test]
fn the_strip_of_the_current_row_leaves_the_first_cell_to_the_row() {
    let theme = Theme::very_vague();
    let (accent, ground) = (theme.accent, theme.faint);
    let current = PartState { current: true, ..PartState::default() };
    let bar = GROUND | CHARACTER;
    for (first, mark) in [(" ", GROUND), ("▌", bar), ("▍", bar), ("▎", bar), ("a", GROUND)] {
        let mut b = CellBuffer::new(4, 1);
        shaped(&mut b, &theme, |c| {
            c.part(Part::Row(ground), c.bounds(), current);
            c.fill(ground);
            c.text(0, 0, first, TextStyle { fg: accent, bg: ground, bold: false });
        });
        let marks: Vec<u8> = (0..4).map(|x| b.mark(x, 0)).collect();
        assert_eq!(marks, [mark, GROUND, GROUND, GROUND], "{first}");
    }
    // nor does a badge there need a ground under it, as if the row did not have the cell
    let list = shaped(&mut CellBuffer::new(4, 1), &theme, |c| {
        c.fill(ground);
        c.part(Part::Row(ground), c.bounds(), current);
        c.part(Part::Badge(accent), Rect::new(0, 0, 2, 1), PartState::default());
    });
    let laid = |s: &&Shape| s.kind == Kind::Ground;
    let row = list.iter().position(|s| s.stands == Some(ground)).expect("a row");
    assert_eq!(list[row..].iter().find(laid), None, "{list:?}");
}

#[test]
fn a_shadow_shows_on_the_pages_ground_and_not_through_what_lies_on_a_card() {
    let whole = Rect::new(0, 0, 20, 3);
    let [page, card, button] = [20, 60, 90].map(|v| Color::rgb(v, v, v));
    let at = Rect::new(5, 1, 6, 1);
    let marks = |carded: bool| {
        let mut b = CellBuffer::new(20, 3);
        b.fill_rect(whole, Cell::new(' ', Color::DEFAULT, page));
        let flat = Shape { kind: Kind::Ground, area: whole, fill: page, ..Shape::default() };
        b.shapes_mut().push(flat);
        if carded {
            // which leaves cells of the page's colour to the right of the button
            b.fill_rect(Rect::new(0, 0, 11, 3), Cell::new(' ', Color::DEFAULT, card));
            let stands = Some(card);
            let shape = Shape { kind: Kind::Box, area: whole, stands, ..Shape::default() };
            b.shapes_mut().push(shape);
        }
        b.fill_rect(at, Cell::new(' ', Color::DEFAULT, button));
        let shadow = Shape { kind: Kind::Shadow, area: at, strength: 80, ..Shape::default() };
        b.shapes_mut().push(Shape { fill: Color::rgb(0, 0, 0), ..shadow });
        let stands = Some(button);
        b.shapes_mut().push(Shape { kind: Kind::Box, area: at, stands, ..Shape::default() });
        b.mark_shapes();
        [11, 12, 13].map(|x| b.mark(x, 1))
    };
    assert_eq!(marks(false), [GROUND, GROUND, 0]);
    assert_eq!(marks(true), [0, 0, 0]);
}

#[test]
fn a_small_part_needs_the_pages_ground_under_it_only_where_something_else_is() {
    let theme = Theme::very_vague();
    let page = Color::rgb(250, 250, 250);
    let under = Under { theme: page, ..Under::default() };
    let all = Rect::new(0, 0, 4, 1);
    let mut b = CellBuffer::new(4, 1);
    let ground = Color::DEFAULT;
    let mut paint = |part, on: Option<Part>, before: Option<&[Shape]>| {
        let mut list = Vec::new();
        let mut canvas =
            Canvas::new(&mut b, all, all, &theme).with_shapes(&mut list, before, under, None);
        on.into_iter().for_each(|on| canvas.part(on, all, PartState::default()));
        canvas.part(part, Rect::new(1, 0, 1, 1), PartState::default());
        list
    };
    let other = Part::Badge(theme.accent);
    let small = [
        Part::Spin { turn: 0, ink: theme.accent, ground },
        Part::Mark { sign: Sign::Close, ink: theme.dim, ground },
        Part::Count { ground, tight: false, own: false },
        Part::Disc { ink: theme.text, ground },
    ];
    for part in small {
        // the page's lies under all shapes
        let alone = paint(part, None, None);
        assert!(alone.iter().all(|s| s.stands == Some(page)), "{part:?}: {alone:?}");
        assert_eq!(paint(part, None, Some(&alone)), alone, "{part:?}");
        // but not over what stands for another
        let on = paint(part, Some(other), None);
        let grounds: Vec<Color> =
            on.iter().filter(|s| s.kind == Kind::Ground).map(|s| s.fill).collect();
        assert_eq!(grounds, [page], "{part:?}: {on:?}");
        assert_eq!(on[on.len() - alone.len()..], alone, "{part:?}");
    }
}

#[test]
fn what_lies_round_a_button_starts_at_its_line() {
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(8, 1);
    let list = shaped(&mut b, &theme, |c| {
        let state = PartState { focus: true, ..PartState::default() };
        let part = Part::Button { ground: Color::DEFAULT, main: false };
        c.part(part, Rect::new(1, 0, 6, 1), state);
    });
    let body = list.iter().find(|s| s.kind == Kind::Box).expect("a body").inset;
    let round: Vec<_> = list.iter().filter(|s| s.kind == Kind::Shadow).map(|s| s.inset).collect();
    assert_eq!(round, [body; 2], "its glow and its shadow");
}

#[test]
fn a_pop_up_over_the_mark_of_a_current_row_lays_no_ground_on_it() {
    let theme = Theme::very_vague();
    let page = Color::rgb(250, 250, 250);
    let row = Rect::new(0, 0, 4, 1);
    let mut b = CellBuffer::new(4, 1);
    let mut list = shaped(&mut b, &theme, |c| {
        c.fill_rect(row, page);
        c.part(Part::Row(page), row, PartState { current: true, ..PartState::default() });
    });
    assert!(list.iter().any(|s| s.blocks.is_some() && s.stands.is_none()), "no mark");
    let laid = list.len();
    lay_grounds(&b, &mut list, None, laid, row, Under::default());
    assert_eq!(list[laid..], []);
}

#[test]
fn quiet_text_is_dim_where_the_raised_ground_has_come_up_to_its_colour() {
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(4, 1);
    let all = Rect::new(0, 0, 4, 1);
    let mut ink = |terminal: Option<Color>, theme: &Theme| {
        let mut list = Vec::new();
        let canvas = Canvas::new(&mut b, all, all, theme);
        match terminal {
            Some(terminal) => {
                let under = Under { terminal, ..Under::default() };
                canvas.with_shapes(&mut list, None, under, None).raised_ink(theme.faint)
            }
            None => canvas.raised_ink(theme.faint),
        }
    };
    let terminal = Color::rgb(23, 23, 36);
    assert_eq!(ink(None, &theme), theme.faint);
    assert_eq!(ink(Some(terminal), &theme), theme.dim);
    assert_eq!(ink(Some(Color::rgb(0, 0, 0)), &theme), theme.faint);
    let light = Theme {
        panel_bg: Color::rgb(251, 251, 252),
        overlay: None,
        faint: Color::rgb(208, 208, 214),
        ..Theme::very_vague()
    };
    assert_eq!(ink(Some(terminal), &light), light.faint);
}

#[test]
fn the_current_row_of_a_list_is_marked_the_same_in_every_theme_where_shapes_are_drawn() {
    let theme = Theme { current_row: RowMark::Fill, ..Theme::very_vague() };
    let mut b = CellBuffer::new(4, 1);
    let all = Rect::new(0, 0, 4, 1);
    let plain = Canvas::new(&mut b, all, all, &theme);
    assert_eq!(plain.row_colors(true, theme.text), theme.row_colors(true, theme.text));
    let mut list = Vec::new();
    let drawn = plain.with_shapes(&mut list, None, Under::default(), None);
    let marked = RowColors { fg: theme.accent, bg: theme.panel_bg, bar: true };
    assert_eq!(drawn.row_colors(true, theme.text), marked);
    assert_eq!(drawn.row_colors(false, theme.text), theme.row_colors(false, theme.text));
}

/// How far apart two colours are, in the channel they differ in most.
fn apart(a: Color, b: Color) -> u8 {
    let (a, b) = (a.to_rgb(), b.to_rgb());
    a.r().abs_diff(b.r()).max(a.g().abs_diff(b.g())).max(a.b().abs_diff(b.b()))
}

#[test]
fn the_current_row_and_the_one_under_the_pointer_show_in_every_theme() {
    let (area, rest) = (Rect::new(0, 0, 8, 1), PartState::default());
    let current = PartState { current: true, ..rest };
    let hover = PartState { hover: true, ..rest };
    let boxed = |part, state, theme: &Theme| {
        let list = laid(part, area, state, theme);
        *list.iter().find(|s| s.kind == Kind::Box).unwrap()
    };
    for (at, theme) in themes().iter().enumerate() {
        let on = boxed(Part::Popup(theme.overlay_ground()), rest, theme);
        let page = on.fill_to.unwrap_or(on.fill);
        for ground in [Color::DEFAULT, theme.panel_bg, theme.overlay_ground()] {
            for part in [Part::Row(ground), Part::BareRow(ground)] {
                let row = boxed(part, current, theme);
                assert_eq!((row.fill_alpha, row.line_alpha), (255, 255), "{at}: {part:?}");
                assert!(apart(row.fill, page) >= 4, "tint, {at}: {row:?} on {page:?}");
                assert!(apart(row.line, row.fill) >= 40, "rim, {at}: {row:?}");
                assert!(apart(row.line, page) >= 40, "rim, {at}: {row:?} on {page:?}");
                let lit = boxed(part, hover, theme);
                assert!(apart(lit.fill, page) >= 4, "hover, {at}: {lit:?} on {page:?}");
                // the cells are known by their own colour, of the palette or not
                assert_eq!((row.stands, lit.stands), (Some(ground), Some(ground)));
            }
        }
        // a picked row: its cells are lit under the pointer only where their colour can be mixed
        for (ground, same) in [(Color::rgb(60, 70, 90), true), (Color::palette(60), false)] {
            assert_eq!(boxed(Part::BareRow(ground), rest, theme).fill, ground);
            let lit = boxed(Part::BareRow(ground), hover, theme);
            assert_eq!(apart(lit.fill, ground) < 4, same, "picked, {at}: {lit:?}");
        }
    }
}

#[test]
fn what_is_raised_off_its_ground_is_so_in_every_theme() {
    let (area, rest) = (Rect::new(0, 0, 8, 1), PartState::default());
    let current = PartState { current: true, ..rest };
    let hover = PartState { hover: true, ..rest };
    for (at, theme) in themes().iter().enumerate() {
        let ground = theme.panel_bg;
        let page = theme.overlay_ground();
        for (part, state) in [
            (Part::Tab(ground), current),
            (Part::Tab(ground), hover),
            (Part::Bar(ground), rest),
            (Part::Segment(ground), hover),
            (Part::Cap { ground: theme.faint, on: ground }, rest),
            (Part::Button { ground, main: false }, rest),
            (Part::TitleBar(page), rest),
        ] {
            let list = laid(part, area, state, theme);
            let seen = |s: &&Shape| s.kind == Kind::Box && s.fill_alpha == 255;
            let most = list.iter().filter(seen).map(|s| apart(s.fill, page)).max();
            assert!(most >= Some(4), "{at}: {part:?} is flat, {list:?} on {page:?}");
        }
        // a field is sunk again by about as much: its line shows it
        let field = laid(Part::Search(ground), area, rest, theme)[0];
        assert!(apart(field.line, page) >= 4 && field.line_alpha == 255, "{at}: {field:?}");
        // under the pointer it changes, as do a button and a switch that is on
        let switch = Part::Mark { sign: Sign::Switch(true), ink: theme.text, ground };
        for part in [Part::Search(ground), Part::Button { ground, main: true }, switch] {
            let fill = |state| {
                let list = laid(part, area, state, theme);
                list.iter().find(|s| s.kind == Kind::Box).unwrap().fill
            };
            assert!(apart(fill(hover), fill(rest)) > 0, "{at}: {part:?}");
        }
    }
}

#[test]
fn a_stroke_for_no_ground_says_nothing_of_what_lies_under_it() {
    let ground = Color::rgb(30, 40, 50);
    let mut buf = CellBuffer::new(1, 3);
    for y in 0..3 {
        buf.write_text(0, y, "│", TextStyle { bg: ground, ..TextStyle::default() });
    }
    let area = Rect::new(0, 0, 1, 3);
    let line = Shape { kind: Kind::Line, area, stands: Some(ground), ..Shape::default() };
    // a grip's dot, drawn over the line that already says what is there
    let dot = Shape { kind: Kind::Stroke, area: Rect::new(0, 1, 1, 1), ..Shape::default() };
    let mut list = vec![line, dot];
    lay_grounds(&buf, &mut list, None, 0, area, Under::default());
    assert_eq!(list.len(), 2, "{list:?}");
}

#[test]
fn every_button_shows_the_pointer_in_every_theme() {
    // a light theme's accent is deep, and lifting it barely moves it
    let paper = Theme {
        panel_bg: Color::rgb(0xfb, 0xfb, 0xfc),
        overlay: None,
        text: Color::rgb(0x20, 0x21, 0x24),
        accent: Color::rgb(0x0b, 0x63, 0xce),
        ..Theme::very_vague()
    };
    let apart = |a: Color, b: Color| {
        let (a, b) = (a.to_rgb(), b.to_rgb());
        a.r().abs_diff(b.r()).max(a.g().abs_diff(b.g())).max(a.b().abs_diff(b.b()))
    };
    let parts = [false, true].map(|main| Part::Button { ground: Color::DEFAULT, main });
    let over = PartState { hover: true, ..PartState::default() };
    let area = Rect::new(0, 0, 8, 1);
    for (theme, part) in themes().iter().chain([&paper]).flat_map(|t| parts.map(|p| (t, p))) {
        let body = |state| laid(part, area, state, theme).pop().expect("a body");
        let (rest, lit) = (body(PartState::default()), body(over));
        let found = apart(rest.fill, lit.fill)
            .max(apart(rest.fill_to.unwrap_or(rest.fill), lit.fill_to.unwrap_or(lit.fill)));
        assert!(found >= 9, "{found} {part:?}: {:?} then {:?}", rest.fill, lit.fill);
    }
    // a choice and a menu's title are lit on the track or the bar they lie on, also where a
    // theme's own controls are darker or lighter than its bars
    let ground = Color::DEFAULT;
    let own = |theme: &Theme, grey: u8| {
        let mut theme = theme.clone();
        theme.shapes.control = Some(Color::rgb(grey, grey, grey));
        theme
    };
    let vague = Theme::very_vague();
    let owned = [(&vague, 0), (&vague, 24), (&vague, 90), (&paper, 255), (&paper, 200)];
    let owned = owned.map(|(theme, grey)| own(theme, grey));
    for theme in themes().iter().chain([&paper]).chain(&owned) {
        let lit = laid(Part::Segment(ground), area, over, theme).pop().expect("a piece");
        for part in [Part::Trough(ground), Part::Bar(ground)] {
            let under = laid(part, area, PartState::default(), theme);
            let under = under.first().expect("a ground");
            for color in [under.fill, under.fill_to.unwrap_or(under.fill)] {
                let found = apart(color, lit.fill);
                assert!(found >= 10, "{found} {part:?}: {color:?} under {:?}", lit.fill);
            }
        }
    }
}

#[test]
fn a_meter_of_one_colour_still_says_how_full_it_is() {
    let ink = Color::rgb(200, 80, 80);
    let part = Part::Meter { ground: Color::DEFAULT, empty: ink, fill: ink, filled: 32 };
    for theme in themes() {
        let list = laid(part, Rect::new(0, 0, 8, 1), PartState::default(), &theme);
        let [_, track, done] = list[..] else { panic!("{list:?}") };
        assert_ne!(track.fill, done.fill);
    }
}

#[test]
fn a_tree_s_arrows_and_the_line_under_them_share_one_middle() {
    let theme = Theme::very_vague();
    let shapes = |part, area| {
        let mut list = Vec::new();
        let state = PartState::default();
        parts::shapes(part, area, state, &theme, theme.panel_bg, |s| list.push(s));
        list
    };
    let (ink, ground) = (theme.accent, Color::DEFAULT);
    // in sixteenths of a cell from the row's start
    let arrow = |open| {
        let list = shapes(Part::Folder { open, ink, ground }, Rect::new(2, 0, 2, 1));
        let ends = list.iter().flat_map(|s| [s.ends[0], s.ends[2]]);
        let (low, high) = ends.fold((i16::MAX, 0), |(l, h), x| (l.min(x), h.max(x)));
        2 * 16 + (low + high) / 2
    };
    let guide = shapes(Part::Guide { ink, ground }, Rect::new(0, 0, 4, 1));
    let line = guide.iter().find(|s| s.fill_alpha > 0).expect("a line");
    let [left, _, right, _] = line.inset.map(i32::from);
    let middle = (line.area.x * 16 + left + line.area.right() * 16 - right) / 2;
    assert_eq!([arrow(true), arrow(false)].map(i32::from), [middle; 2]);
}

#[test]
fn a_count_takes_its_row_s_hue_and_keeps_off_the_row_s_edge() {
    let theme = Theme::very_vague();
    let pill = |current| {
        let state = PartState { current, ..PartState::default() };
        let part = Part::Count { ground: Color::DEFAULT, tight: false, own: false };
        boxed(part, state, &theme, theme.panel_bg)
    };
    let [plain, current] = [false, true].map(pill);
    assert_ne!(plain.fill, current.fill);
    for pill in [plain, current] {
        // twice as high as wide: a sixteenth down is two across
        assert_eq!(pill.inset[2], 2 * pill.inset[1]);
        assert_eq!(pill.radius, theme.shapes.control_radius);
    }
}

#[test]
fn what_a_box_holds_has_the_same_room_on_opposite_sides() {
    let theme = Theme::very_vague();
    let own = theme.panel_bg;
    let state = PartState { current: true, ..PartState::default() };
    let own_box = |part: Part| {
        let boxes = laid(part, Rect::new(0, 0, 5, 1), state, &theme);
        boxes.into_iter().rfind(|s| s.kind == Kind::Box && s.stands.is_some()).expect("a box")
    };
    for part in [
        Part::Count { ground: own, tight: false, own: false },
        Part::Count { ground: own, tight: false, own: true },
        Part::Button { ground: own, main: false },
        Part::Badge(own),
        Part::Cap { ground: own, on: own },
        Part::Tab(own),
    ] {
        let [left, _, right, _] = own_box(part).inset;
        assert_eq!(left, right, "{part:?}");
    }
    // a knob is as far from its end as from the top: a cell is twice as high as wide
    for on in [false, true] {
        let part = Part::Mark { sign: Sign::Switch(on), ink: theme.text, ground: own };
        let track = laid(part, Rect::new(0, 0, 5, 1), state, &theme);
        let knob = track[1 + usize::from(on)];
        let [left, top, right, bottom] = knob.inset;
        let [track_top, end] = [track[0].inset[1], if on { right } else { left }];
        assert_eq!((top, end), (bottom, 2 * (top - track_top)), "{knob:?}");
    }
}

#[test]
fn a_sign_is_drawn_about_the_middle_of_what_it_is_given() {
    let theme = Theme::very_vague();
    let signs = "▾ ▴ ‹ › × + − ◧ ◨ ⬓ ◫ ✓ ✗ ↑ ↓ ← → ↗ ↵";
    let signs = signs.split(' ').map(|sign| Sign::of(sign).expect("a drawn sign"));
    // those whose characters say other things too are named
    for sign in signs.chain([Sign::Grid, Sign::List]) {
        let part = |w| {
            let part = Part::Mark { sign, ink: theme.text, ground: theme.panel_bg };
            laid(part, Rect::new(0, 0, w, 1), PartState::default(), &theme)
        };
        for w in [1, 4, 5] {
            let list = part(w);
            // twice the middle of all it is made of, in sixteenths of a cell
            let middle = |at: usize| {
                let whole = [w as i16 * 16, 16][at];
                let ends = |s: &Shape| match s.kind {
                    Kind::Stroke => [s.ends[at], s.ends[at + 2]],
                    _ => [i16::from(s.inset[at]), whole - i16::from(s.inset[at + 2])],
                };
                let ends = || list.iter().flat_map(ends);
                ends().min().unwrap() + ends().max().unwrap()
            };
            assert_eq!([middle(0), middle(1)], [w as i16 * 16, 16], "{sign:?} in {w}");
        }
    }
}

#[test]
fn a_half_box_is_filled_on_its_side_up_to_the_middle() {
    let theme = Theme::very_vague();
    let halves = [("◧", [16, 4, 24, 4]), ("◨", [24, 4, 16, 4]), ("⬓", [16, 8, 16, 4])];
    for (sign, inset) in halves {
        let sign = Sign::of(sign).expect("a drawn sign");
        let part = Part::Mark { sign, ink: theme.text, ground: theme.panel_bg };
        let list = laid(part, Rect::new(0, 0, 3, 1), PartState::default(), &theme);
        let [frame, half] = &list[..] else { panic!("{list:?}") };
        assert_eq!((frame.inset, frame.fill_alpha), ([16, 4, 16, 4], 0), "{sign:?}");
        assert_eq!((half.inset, half.fill_alpha), (inset, 255), "{sign:?}");
        // or the character shows beside them
        assert!(half.every, "{sign:?}");
    }
}

/// What `paint` leaves in the cells and among the shapes of a page of one ground, at a widget
/// that lies partly off the screen; `texts`: the terminal draws free texts.
fn labelled(texts: bool, paint: impl FnOnce(&mut Canvas<'_>)) -> (CellBuffer, Vec<Shape>) {
    let (theme, mut kept) = (Theme::very_vague(), FreeTexts::default());
    let mut b = CellBuffer::new(12, 4);
    let all = Rect::new(0, 0, 12, 4);
    b.fill_rect(all, Cell::new(' ', Color::DEFAULT, LABELLED));
    let mut list = Vec::new();
    let widget = Rect::new(-2, -1, 13, 4);
    let mut c = Canvas::new(&mut b, widget, widget.intersect(all), &theme);
    let under = Under { theme: LABELLED, ..Under::default() };
    c = c.with_shapes(&mut list, None, under, None);
    paint(&mut if texts { c.with_texts(&mut kept) } else { c });
    (b, list)
}

const LABELLED: Color = Color::rgb(4, 5, 6);
const LABEL: TextStyle = TextStyle { fg: Color::rgb(200, 210, 220), bg: LABELLED, bold: false };

#[test]
fn a_free_text_is_written_into_the_nearest_cells_on_every_terminal() {
    // the widget's cell (2, 1) is the screen's first
    let places = [
        ([4.0, 2.0], Anchor::Start, Rect::new(4, 2, 4, 1)),
        ([4.49, 1.51], Anchor::Start, Rect::new(4, 2, 4, 1)),
        ([4.5, 2.49], Anchor::Start, Rect::new(5, 2, 4, 1)),
        ([6.2, 2.0], Anchor::Middle, Rect::new(4, 2, 4, 1)),
        ([8.6, 2.0], Anchor::End, Rect::new(5, 2, 4, 1)),
        ([0.4, 2.0], Anchor::Start, Rect::new(0, 2, 4, 1)),
        ([11.7, 2.0], Anchor::Start, Rect::new(12, 2, 4, 1)),
        ([-9.0, 90.0], Anchor::Start, Rect::new(-9, 90, 4, 1)),
    ];
    for (at, anchor, cells) in places {
        let mut answers = [Rect::default(); 2];
        let [plain, drawn] = [false, true].map(|texts| {
            labelled(texts, |c| {
                answers[usize::from(texts)] = c.free_text(at, "na界", LABEL, anchor);
            })
        });
        assert_eq!(answers, [cells; 2], "{at:?} {anchor:?}");
        assert_eq!(plain.0.cells(), drawn.0.cells(), "{at:?} {anchor:?}");
        let (written, _) = labelled(false, |c| _ = c.text(cells.x, cells.y, "na界", LABEL));
        assert_eq!(plain.0.cells(), written.cells(), "{at:?} {anchor:?}");
        assert!(plain.1.is_empty());
    }
    for at in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let (b, list) = labelled(true, |c| {
            assert_eq!(c.free_text([at, 1.0], "name", LABEL, Anchor::Start), Rect::default());
            assert_eq!(c.free_text([1.0, at], "name", LABEL, Anchor::Start), Rect::default());
            c.free_text([f32::MAX, f32::MIN], "name", LABEL, Anchor::Middle);
        });
        assert!(list.is_empty() && b.cells().iter().all(|cell| cell.ch() == ' '));
    }
}

#[test]
fn a_free_text_is_a_shape_that_keeps_its_place_when_it_is_cut() {
    let bold = TextStyle { bold: true, ..LABEL };
    let (_, list) = labelled(true, |c| {
        c.free_text([6.75, 1.25], "name", bold, Anchor::Middle);
        c.free_text([2.5, 1.0], "name", LABEL, Anchor::End);
        c.free_text([10.0, 3.5], "name", LABEL, Anchor::Start);
    });
    let [whole, left, corner] = list[..] else { panic!("{list:?}") };
    assert_eq!((whole.kind, whole.area), (Kind::Text, Rect::new(2, 0, 5, 2)));
    assert_eq!((whole.seen.x, whole.seen.y), (2.75, 0.25));
    assert_eq!((whole.fill, whole.fill_alpha, whole.stands), (bold.fg, 255, Some(LABELLED)));
    assert_eq!((whole.text.anchor, whole.text.bold), (Anchor::Middle, true));
    assert_eq!(whole.text.cells, Rect::new(3, 0, 4, 1));
    // it ends half a column into the screen
    assert_eq!((left.area, left.seen.x), (Rect::new(0, 0, 1, 1), 0.5));
    assert_eq!(left.text.cells, Rect::new(-3, 0, 4, 1));
    // the widget ends before the screen does
    assert_eq!((corner.area, corner.seen.y), (Rect::new(8, 2, 3, 1), 0.5));
    assert_eq!(corner.text.id, left.text.id);
}

#[test]
fn a_free_text_has_the_ground_it_is_written_on_laid_under_it() {
    let card = Color::rgb(60, 60, 74);
    let on = TextStyle { bg: card, ..LABEL };
    let grounds = |list: &[Shape]| -> Vec<_> {
        let grounds = list.iter().filter(|s| s.kind == Kind::Ground);
        grounds.map(|s| (s.fill, s.area)).collect()
    };
    // one that nothing stands for, under two of them
    let (_, list) = labelled(true, |c| {
        c.fill_rect(Rect::new(2, 1, 9, 3), card);
        c.free_text([3.5, 1.5], "name", on, Anchor::Start);
        c.free_text([3.5, 1.5], "name", on, Anchor::Start);
    });
    assert_eq!(grounds(&list), [(card, Rect::new(1, 0, 5, 2))]);
    assert_eq!(list.last().unwrap().kind, Kind::Text);
    // partly on the card, partly on the page
    let (_, list) = labelled(true, |c| {
        c.fill_rect(Rect::new(2, 1, 4, 3), card);
        c.free_text([4.5, 1.0], "name", on, Anchor::Start);
    });
    let covered = |x: i32| grounds(&list).iter().rfind(|(_, a)| a.contains(x, 0)).map(|g| g.0);
    assert_eq!((covered(2), covered(6)), (Some(card), Some(card)));
    // a part that stands for its ground needs none more than it has without the text
    let [bare, own] = [false, true].map(|texts| {
        let (_, list) = labelled(texts, |c| {
            c.fill_rect(Rect::new(2, 1, 9, 3), card);
            c.part(Part::Control(card), Rect::new(2, 1, 9, 3), PartState::default());
            c.free_text([4.5, 2.5], "name", on, Anchor::Start);
        });
        (grounds(&list), list.iter().filter(|s| s.kind == Kind::Text).count())
    });
    assert_eq!((own.1, bare.1), (1, 0));
    assert_eq!(own.0, bare.0);
}

#[test]
fn a_part_painted_after_a_free_text_finds_the_ground_that_is_under_both() {
    // a widget painted alone looks at what it laid before: a text says nothing of a ground
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(12, 2);
    let all = Rect::new(0, 0, 12, 2);
    b.fill_rect(all, Cell::new(' ', Color::DEFAULT, LABELLED));
    let mut kept = FreeTexts::default();
    let mut paint = |before: Option<&[Shape]>| {
        let mut list = Vec::new();
        let mut c = Canvas::new(&mut b, all, all, &theme)
            .with_shapes(&mut list, before, Under::default(), None)
            .with_texts(&mut kept);
        c.free_text([1.5, 0.5], "name", LABEL, Anchor::Start);
        c.part(Part::Button { ground: LABELLED, main: false }, all, PartState::default());
        list
    };
    let first = paint(None);
    assert_eq!(paint(Some(&first)), first);
}

/// The free texts among `list`: the cells each has, and the column it is drawn from.
fn moved(list: &[Shape]) -> Vec<(Rect, f32)> {
    let texts = list.iter().filter(|s| s.kind == Kind::Text);
    texts.map(|s| (s.text.cells, s.area.x as f32 + s.seen.x)).collect()
}

#[test]
fn a_label_is_drawn_in_the_very_middle_of_the_part_it_is_on() {
    let ground = Color::rgb(60, 60, 74);
    let on = TextStyle { bg: ground, ..LABEL };
    // nine cells from the screen's (1, 1)
    let button = Rect::new(3, 2, 9, 1);
    let paint = |texts: bool, label: &str, part: Option<Part>, sign: bool| {
        labelled(texts, |c| {
            if let Some(part) = part {
                c.part(part, button, PartState::default());
            }
            c.fill_rect(button, ground);
            if sign {
                let part = Part::Mark { sign: Sign::Plus, ink: on.fg, ground };
                c.part(part, button, PartState::default());
            }
            c.text_within(button.x, button.y, button.w, label, on);
        })
    };
    let part = Some(Part::Button { ground, main: false });
    let (cells, list) = paint(true, "name", part, false);
    assert_eq!(moved(&list), [(Rect::new(3, 1, 4, 1), 3.5)]);
    // the same cells as anywhere else, and what they do not have twice is in the text's area
    assert_eq!(cells.cells(), paint(false, "name", part, false).0.cells());
    assert_eq!(list.last().unwrap().area, Rect::new(3, 1, 5, 1));

    // an even number left over: its cells are in the middle
    assert_eq!(moved(&paint(true, "names", part, false).1), []);
    // no part to be in the middle of, or one that is drawn there in its place
    assert_eq!(moved(&paint(true, "name", None, false).1), []);
    assert_eq!(moved(&paint(true, "+-+-", part, true).1), []);
    assert_eq!(moved(&paint(false, "name", part, false).1), []);
}

#[test]
fn a_title_begins_over_the_text_in_its_box() {
    let framed = |area: Rect, title: &str, column: i32| {
        let fg = Some(LABEL.fg);
        let paint = |c: &mut Canvas<'_>| {
            c.frame_from(area, &BoxStyle::ROUNDED, None, Some((title, column)), fg);
        };
        let [plain, drawn] = [false, true].map(|texts| labelled(texts, paint));
        assert_eq!(plain.0.cells(), drawn.0.cells());
        assert_eq!(moved(&plain.1), []);
        moved(&drawn.1)
    };
    // the box begins at the screen's first cell
    let area = Rect::new(2, 1, 10, 3);
    assert_eq!(framed(area, "List", TITLE), [(Rect::new(3, 0, 4, 1), 2.0)]);
    // behind a chip its cells are the place
    assert_eq!(framed(area, "List", frame::TITLE), []);
    // one that is too long for its box is not there at all
    assert_eq!(framed(area, "A list", TITLE), []);
}

#[test]
fn the_arrows_on_a_key_cap_are_drawn_in_their_cells() {
    let theme = Theme { key_hints: KeyHintStyle::Caps, ..Theme::very_vague() };
    let cap_bg = Color::rgb(60, 60, 74);
    let colors = HintColors { fg: LABEL.fg, bg: Color::DEFAULT, cap_bg };
    let mut b = CellBuffer::new(20, 1);
    let list = shaped(&mut b, &theme, |c| _ = c.key_hint(0, 0, "ctrl+left enter tab", colors));
    let mut cells: Vec<i32> =
        list.iter().filter(|s| s.kind == Kind::Stroke).map(|s| s.area.x).collect();
    cells.dedup();
    let row = row(&b, 0);
    let shown: Vec<char> = cells.iter().map(|&x| row.chars().nth(x as usize).unwrap()).collect();
    assert_eq!(shown, ['←', '↵'], "{row}");
    assert!(cells.iter().all(|&x| b.mark(x, 0) == GROUND | CHARACTER));
}
