use super::*;
use crate::core::canvas::Under;
use crate::core::theme::Theme;
use crate::render::status_line::StatusItem;
use crate::render::{CHARACTER, CellBuffer, GROUND, Kind, Shape};

/// Paints on a canvas over a buffer of 12 by 1, with shapes or as the text look has it.
fn painted(shaped: bool, paint: impl Fn(&mut Canvas<'_>)) -> (CellBuffer, Vec<Shape>) {
    painted_in(&Theme::NIGHT, shaped, paint)
}

fn painted_in(
    theme: &Theme,
    shaped: bool,
    paint: impl Fn(&mut Canvas<'_>),
) -> (CellBuffer, Vec<Shape>) {
    let mut b = CellBuffer::new(12, 1);
    let all = Rect::new(0, 0, 12, 1);
    let mut list = Vec::new();
    let mut canvas = Canvas::new(&mut b, all, all, theme);
    if shaped {
        canvas = canvas.with_shapes(&mut list, None, Under::default(), None);
    }
    paint(&mut canvas);
    b.shapes_mut().clone_from(&list);
    b.mark_all_dirty();
    b.mark_shapes();
    (b, list)
}

fn row(b: &CellBuffer) -> String {
    b.cells().iter().map(crate::render::Cell::ch).collect()
}

/// The same cells with shapes as without them; answers the shapes and the marks.
fn both(paint: impl Fn(&mut Canvas<'_>)) -> (CellBuffer, Vec<Shape>) {
    let (plain, none) = painted(false, &paint);
    let (cells, list) = painted(true, &paint);
    assert_eq!(row(&plain), row(&cells));
    assert!(none.is_empty());
    (cells, list)
}

#[test]
fn a_bar_is_a_rounded_track_filled_to_the_sixteenth_of_a_column() {
    let bar = Bar { fg: Color::palette(4), ..Bar::default() };
    let (b, list) = both(|c| c.bar(&bar, 1, 0, 8, 0.3));
    assert_eq!(row(&b), " ██░░░░░░   ");
    let [stand_in, track, done] = list[..] else { panic!("{list:?}") };
    assert_eq!((stand_in.fill_alpha, stand_in.every, track.area.w), (0, true, 8));
    // 8 * 0.3 = 2.4 columns: three cells, the last 10 sixteenths short
    assert_eq!((done.area.w, done.inset[2], done.fill), (3, 10, Color::palette(4)));
    assert_eq!((0..10).map(|x| b.mark(x, 0)).filter(|&m| m == GROUND | CHARACTER).count(), 8);
}

#[test]
fn an_empty_bar_has_no_filling_and_one_past_the_edge_is_cut() {
    let (_, list) = both(|c| c.bar(&Bar::default(), 0, 0, 8, f64::NAN));
    assert_eq!(list.len(), 2);
    let (_, list) = both(|c| c.bar(&Bar::default(), 6, 0, i32::MAX, 2.0));
    assert!(list.iter().all(|s| s.area.right() <= 12), "{list:?}");
    both(|c| c.bar(&Bar::default(), 0, 3, 8, 0.5));
}

#[test]
fn a_sparkline_is_a_column_for_each_sample_as_high_as_it() {
    let mut history = RingHistory::new(8);
    [0.0, 50.0, 100.0].iter().for_each(|&v| history.push(v));
    let look = Sparkline { scale_max: 100.0, ..Sparkline::default() };
    let (b, list) = both(|c| c.sparkline(&look, 0, 0, 5, &history));
    let columns: Vec<_> = list.iter().filter(|s| s.fill_alpha > 0).collect();
    assert_eq!(columns.iter().map(|s| s.area.x).collect::<Vec<_>>(), [2, 3, 4]);
    assert_eq!(columns.iter().map(|s| s.inset[1]).collect::<Vec<_>>(), [14, 8, 0]);
    assert!((2..5).all(|x| b.mark(x, 0) == GROUND | CHARACTER));
    both(|c| c.sparkline(&look, 0, 0, 5, &RingHistory::new(2)));
}

#[test]
fn a_status_line_is_a_bar_with_badges_and_a_coloured_one_stays_cells() {
    let item = |text: &str, bg| StatusItem { bg, ..StatusItem::new(text) };
    let left = [item(" GO ", Color::palette(2)), item(" a", Color::DEFAULT)];
    let right = [item("ok ", Color::palette(3))];
    let paint = |bg| {
        let line = StatusLine { left: &left, right: &right, bg, ..StatusLine::default() };
        both(|c| _ = c.status_line(&line, 0, 0, 12))
    };
    let (_, list) = paint(Color::DEFAULT);
    let badges = |list: &[Shape]| {
        let own = [Color::palette(2), Color::palette(3)];
        let of = list.iter().filter(|s| s.kind == Kind::Box && own.map(Some).contains(&s.stands));
        of.map(|s| (s.area.x, s.area.w)).collect::<Vec<_>>()
    };
    assert_eq!(badges(&list), [(0, 4), (9, 3)]);
    assert!(list.iter().any(|s| s.area.w == 12 && s.fill_alpha > 0));
    let (_, list) = paint(Color::palette(4));
    assert!(!list.iter().any(|s| s.area.w == 12 && s.kind != Kind::Ground));
}

#[test]
fn a_status_line_on_the_theme_s_bar_ground_is_a_bar() {
    let theme = Theme::very_vague();
    let bar = |bg| {
        let line = StatusLine { bg, ..StatusLine::default() };
        let (_, list) = painted_in(&theme, true, |c| _ = c.status_line(&line, 0, 0, 12));
        list.iter().any(|s| s.area.w == 12 && s.kind != Kind::Ground)
    };
    assert!(bar(theme.get(ThemeRole::Bar)) && bar(theme.faint));
    assert!(!bar(theme.accent));
}

#[test]
fn a_status_line_s_count_is_its_own_colour_and_only_digits_with_room_are_one() {
    let theme = Theme::NIGHT;
    let shape = |text: &str| {
        let item = StatusItem { bg: theme.accent, ..StatusItem::new(text) };
        let line = StatusLine { left: &[item], ..StatusLine::default() };
        let (_, list) = painted(true, |c| _ = c.status_line(&line, 0, 0, 12));
        *list.iter().rfind(|s| s.kind == Kind::Box).expect("a box")
    };
    let [count, text] = [" 3 ", " x "].map(shape);
    assert_eq!((count.fill, count.radius), (text.fill, text.radius));
    assert_ne!(count.inset, text.inset);
    for bare in ["3", " 3", "3 "] {
        assert_eq!(shape(bare).inset, text.inset, "{bare:?}");
    }
}
