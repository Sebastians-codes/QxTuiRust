use super::*;
use crate::core::theme::RowMark;
use crate::render::{CHARACTER, GROUND};

/// Paints on a canvas that fills a buffer of `w` by `h`.
fn painted(w: i32, h: i32, paint: impl FnOnce(&mut Canvas<'_>)) -> CellBuffer {
    let mut b = CellBuffer::new(w, h);
    let all = Rect::new(0, 0, w, h);
    paint(&mut Canvas::new(&mut b, all, all, &Theme::NIGHT, &mut None));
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
    let mut hint = None;
    let mut c = Canvas::new(&mut b, widget, widget, &theme, &mut hint);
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
    let mut hint = None;
    let mut c = Canvas::new(&mut b, widget, widget, &theme, &mut hint);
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
    let mut hint = None;
    let mut c = Canvas::new(&mut b, widget, widget, &theme, &mut hint);
    c.clipped(Rect::new(1, 1, 5, 1)).scroll_hint(2);
    assert_eq!(hint, Some((widget, 2)));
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
        let mut hint = None;
        let mut c = Canvas::new(&mut b, widget, widget, &theme, &mut hint).with_shapes(
            list,
            before,
            Default::default(),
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

#[test]
fn text_on_a_dark_fill_is_white_only_where_shapes_are_drawn() {
    let (dark, pale) = (Color::rgb(11, 99, 206), Color::rgb(230, 190, 190));
    let (near_black, near_white) = (Color::palette(232), Color::palette(231));
    painted(4, 1, |c| {
        assert_eq!([dark, pale].map(|fill| c.ink_on(fill)), [near_black; 2]);
    });
    let mut b = CellBuffer::new(4, 1);
    shaped(&mut b, &Theme::very_vague(), |c| {
        assert_eq!(c.ink_on(dark), near_white);
        assert_eq!(c.ink_on(pale), near_black);
        assert_eq!(c.ink_on(Color::DEFAULT), near_black);
    });
}

/// The shapes `paint` lays on a canvas filling `b`, with the marks the finished cells get.
fn shaped(b: &mut CellBuffer, theme: &Theme, paint: impl FnOnce(&mut Canvas<'_>)) -> Vec<Shape> {
    let all = Rect::new(0, 0, b.width(), b.height());
    let mut list = Vec::new();
    paint(&mut Canvas::new(b, all, all, theme, &mut None).with_shapes(
        &mut list,
        None,
        Default::default(),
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
    let mut hint = None;
    let under = Under { terminal, ..Under::default() };
    Canvas::new(&mut b, all, all, &theme, &mut hint).with_shapes(&mut list, None, under).frame(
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
        Part::Strip { ink: theme.accent, ground, through: false },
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

#[test]
fn a_switchs_knob_shows_on_its_track_in_every_theme() {
    let light = Theme {
        panel_bg: Color::rgb(245, 245, 245),
        text: Color::rgb(30, 30, 30),
        accent: Color::rgb(0, 90, 180),
        ..Theme::very_vague()
    };
    let themes = [Theme::very_vague(), Theme::NIGHT, Theme::NIGHT_RGB, Theme::MONO, light];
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
fn a_small_part_on_the_pages_ground_has_the_themes_laid_under_it_at_every_paint() {
    let theme = Theme::very_vague();
    let page = Color::rgb(250, 250, 250);
    let under = Under { theme: page, ..Under::default() };
    let all = Rect::new(0, 0, 4, 1);
    let mut b = CellBuffer::new(4, 1);
    let ground = Color::DEFAULT;
    let mut paint = |part, before: Option<&[Shape]>| {
        let mut list = Vec::new();
        let mut hint = None;
        Canvas::new(&mut b, all, all, &theme, &mut hint)
            .with_shapes(&mut list, before, under)
            .part(part, Rect::new(1, 0, 1, 1), PartState::default());
        list
    };
    let small = [
        Part::Spin { turn: 0, ink: theme.accent, ground },
        Part::Mark { sign: Sign::Close, ink: theme.dim, ground },
        Part::Count(ground),
        Part::Disc { ink: theme.text, ground },
    ];
    for part in small {
        let first = paint(part, None);
        assert_eq!((first[0].kind, first[0].fill), (Kind::Ground, page), "{part:?}");
        assert!(first[1..].iter().all(|s| s.stands == Some(page)), "{part:?}");
        // and after a paint that had none, too
        for before in [&first[..], &first[1..]] {
            assert_eq!(paint(part, Some(before)), first, "{part:?}");
        }
    }
}

#[test]
fn quiet_text_is_dim_where_the_raised_ground_has_come_up_to_its_colour() {
    let theme = Theme::very_vague();
    let mut b = CellBuffer::new(4, 1);
    let all = Rect::new(0, 0, 4, 1);
    let mut ink = |terminal: Option<Color>, theme: &Theme| {
        let (mut list, mut hint) = (Vec::new(), None);
        let canvas = Canvas::new(&mut b, all, all, theme, &mut hint);
        match terminal {
            Some(terminal) => {
                let under = Under { terminal, ..Under::default() };
                canvas.with_shapes(&mut list, None, under).raised_ink(theme.faint)
            }
            None => canvas.raised_ink(theme.faint),
        }
    };
    let terminal = Color::rgb(23, 23, 36);
    assert_eq!(ink(None, &theme), theme.faint);
    assert_eq!(ink(Some(terminal), &theme), theme.dim);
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
    let mut hint = None;
    let plain = Canvas::new(&mut b, all, all, &theme, &mut hint);
    assert_eq!(plain.row_colors(true, theme.text), theme.row_colors(true, theme.text));
    let mut list = Vec::new();
    let drawn = plain.with_shapes(&mut list, None, Under::default());
    let marked = RowColors { fg: theme.accent, bg: theme.panel_bg, bar: true };
    assert_eq!(drawn.row_colors(true, theme.text), marked);
    assert_eq!(drawn.row_colors(false, theme.text), theme.row_colors(false, theme.text));
}

#[test]
fn a_cell_in_a_shadow_is_no_ground_of_its_own() {
    let page = Color::rgb(250, 250, 250);
    let dark = Color::rgb(140, 140, 140);
    let all = Rect::new(0, 0, 8, 3);
    let shadow = Shape { kind: Kind::Shadow, area: Rect::new(0, 0, 4, 2), ..Shape::default() };
    let ground =
        Shape { kind: Kind::Ground, area: all, fill: page, fill_alpha: 255, ..Shape::default() };
    let mut b = CellBuffer::new(8, 3);
    b.fill_rect(all, Cell::new(' ', Color::DEFAULT, page));
    // as the shadow of the cells darkens them: beside the box, and the row below it
    let shaded = |x: i32, y: i32| shadow.shades(x, y);
    for (x, y) in (0..8).flat_map(|x| (0..3).map(move |y| (x, y))) {
        assert_eq!(shaded(x, y), y == 1 && (4..6).contains(&x) || y == 2 && (1..6).contains(&x));
        if shaded(x, y) {
            b.get_mut(x, y).unwrap().bg = dark;
        }
    }
    let mut list = vec![ground, shadow];
    let row = Rect::new(0, 2, 8, 1);
    lay_grounds(&b, &mut list, None, 2, row, Under::default());
    assert!(list.iter().all(|s| s.fill != dark), "{list:?}");
    // a shadow of the page's own, a colour in it, is not in the cells
    let mut own = vec![ground, Shape { fill: Color::rgb(0, 0, 0), ..shadow }];
    lay_grounds(&b, &mut own, None, 2, row, Under::default());
    assert!(own.iter().any(|s| s.fill == dark), "{own:?}");
}

#[test]
fn what_a_shape_draws_stays_drawn_in_the_shadow_of_the_cells() {
    let theme = Theme::very_vague();
    let (track, dark) = (theme.faint, Color::rgb(1, 2, 3));
    let mut b = CellBuffer::new(3, 1);
    let bar =
        Shape { area: Rect::new(1, 0, 1, 1), stands: Some(track), every: true, ..Shape::default() };
    let card = Shape { area: Rect::new(0, 0, 3, 1), stands: Some(track), ..Shape::default() };
    let shadow = Shape { kind: Kind::Shadow, area: Rect::new(-1, -1, 4, 1), ..Shape::default() };
    for x in 0..3 {
        *b.get_mut(x, 0).unwrap() = Cell::new('⣿', theme.dim, dark);
    }
    b.shapes_mut().extend([card, bar, shadow]);
    b.mark_all_dirty();
    b.mark_shapes();
    assert_eq!([0, 1, 2].map(|x| b.mark(x, 0)), [GROUND, GROUND | CHARACTER, GROUND]);
}
