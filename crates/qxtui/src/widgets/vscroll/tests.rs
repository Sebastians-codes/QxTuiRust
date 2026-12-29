use super::{Grab, Point, Scroll, Track, braille_band, draw};
use crate::core::canvas::{Canvas, PartState};
use crate::core::theme::{ScrollbarStyle, Theme};
use crate::render::{Cell, CellBuffer};
use crate::{Color, Rect};

fn view(offset: i32, visible: i32, total: i32) -> Scroll {
    Scroll { offset, visible, total }
}

fn track(top: i32, height: i32) -> Track {
    Track { top, height }
}

fn row(y: i32) -> Point {
    Point { y, pixel: None }
}

#[test]
fn the_thumb_is_sized_and_placed_by_the_view() {
    // 20 of 100 rows: a fifth of the track
    assert_eq!(track(0, 10).thumb(view(0, 20, 100)), (0, 2));
    // at the end
    assert_eq!(track(0, 10).thumb(view(80, 20, 100)), (8, 2));
    // it all fits: the whole track
    assert_eq!(track(3, 10).thumb(view(0, 20, 10)), (3, 10));
}

#[test]
fn a_press_holds_the_thumb_where_it_landed_and_off_it_at_its_middle() {
    let seen = view(40, 20, 100);
    // the thumb is at rows 4 and 5: grabbed one row in
    assert_eq!(track(0, 10).grab(row(5), 20, seen), Grab { rows: 1, pixels: 20 });
    // off it: the middle, where it jumps to
    assert_eq!(track(0, 10).grab(row(9), 20, seen), Grab { rows: 1, pixels: 20 });
}

#[test]
fn a_drag_moves_the_view_one_for_one_by_the_pixel_when_known() {
    let seen = view(0, 20, 100);
    let bar = track(0, 10);
    let none = Grab::default();
    assert_eq!(bar.drag(row(0), 0, none, seen), 0);
    // the thumb's top at the track's end
    assert_eq!(bar.drag(row(9), 0, Grab { rows: 1, pixels: 0 }, seen), 80);
    // halfway
    assert_eq!(bar.drag(row(4), 0, none, seen), 40);
    let by_rows = bar.drag(row(4), 20, none, seen);
    let by_pixels = bar.drag(Point { y: 4, pixel: Some(90) }, 20, none, seen);
    assert!(by_pixels > by_rows);
}

#[test]
fn the_braille_band_sets_both_sides_of_its_quarter_rows() {
    assert_eq!(braille_band(0, 3), '\u{28ff}');
    assert_eq!(braille_band(0, 0), '\u{2809}');
    assert_eq!(braille_band(3, 3), '\u{28c0}');
}

fn drawn(total: i32, style: ScrollbarStyle) -> CellBuffer {
    let mut buffer = CellBuffer::new(3, 8);
    let theme = Theme::default();
    let area = Rect::new(0, 0, 3, 8);
    let mut hint = None;
    let mut canvas = Canvas::new(&mut buffer, area, area, &theme, &mut hint);
    draw(
        &mut canvas,
        1,
        track(0, 8),
        view(0, 8, total),
        Color::palette(4),
        Color::palette(8),
        style,
        PartState::default(),
    );
    buffer
}

#[test]
fn a_solid_scrollbar_is_a_filled_thumb_in_a_gutter_a_braille_one_is_not() {
    let solid = drawn(32, ScrollbarStyle::Solid);
    let cell = |buffer: &CellBuffer, y| buffer.get(1, y).unwrap();
    // the gutter runs the whole track, the thumb fills its cells
    assert_eq!(cell(&solid, 7).bg, Color::palette(8));
    assert_eq!(cell(&solid, 0).bg, Color::palette(4));
    assert_eq!(cell(&solid, 0).ch(), ' ');

    let braille = drawn(32, ScrollbarStyle::Braille);
    assert_eq!(cell(&braille, 7).bg, Color::DEFAULT);
    assert_eq!(cell(&braille, 7).ch(), '│');

    // nothing to scroll: nothing drawn
    assert_eq!(cell(&drawn(8, ScrollbarStyle::Solid), 0), Cell::EMPTY);
}
