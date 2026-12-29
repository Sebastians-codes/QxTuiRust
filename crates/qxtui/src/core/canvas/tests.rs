use super::*;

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
        let mut c =
            Canvas::new(&mut b, widget, widget, &theme, &mut hint).with_shapes(list, before);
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
