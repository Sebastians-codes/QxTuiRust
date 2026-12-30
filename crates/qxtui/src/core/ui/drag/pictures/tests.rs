use super::*;

fn look(size: Size, hold: Point, alpha: impl Fn(i32, i32) -> u8) -> DragPicture {
    let pixels = (0..size.h).flat_map(|y| (0..size.w).map(move |x| (x, y)));
    let rgba = pixels.flat_map(|(x, y)| [x as u8, y as u8, 7, alpha(x, y)]).collect();
    DragPicture { answer: None, makes_way: false, size, hold, rgba }
}

#[test]
fn the_pixel_that_is_held_comes_to_the_middle_of_the_pointers_cell() {
    let cell = Size::new(10, 20);
    for hold in [(0, 0), (5, 10), (29, 44), (-12, 7), (13, -31), (64, 90)] {
        let (size, hold) = (Size::new(30, 45), Point::new(hold.0, hold.1));
        let (laid, rgba) = lay_out(&look(size, hold, |_, _| 255), cell).unwrap();
        let (area, wide) = (laid.area, laid.area.w * cell.w);
        // the picture's first pixel, from the upper left corner of the pointer's cell
        let from = Point::new(5 - hold.x, 10 - hold.y);
        for (n, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (n as i32 % wide, n as i32 / wide);
            let (x, y) = (x + area.x * cell.w - from.x, y + area.y * cell.h - from.y);
            let inside = Rect::new(0, 0, size.w, size.h).contains(x, y);
            let want = if inside { [x as u8, y as u8, 7, 255] } else { [0; 4] };
            assert_eq!(*pixel, want, "held at {hold:?}, pixel {x}, {y}");
        }
        assert_eq!(rgba.len() as i32, wide * area.h * cell.h * 4);
        // no cell more than it needs
        assert!(laid.seen.iter().all(|&seen| seen), "held at {hold:?}");
    }
}

#[test]
fn a_cell_that_shows_next_to_nothing_of_it_is_the_pages() {
    let cell = Size::new(10, 20);
    let alpha = |x, y| match (x, y) {
        (0..10, _) => FAINT - 1,
        (25, 30) => FAINT,
        _ => 0,
    };
    let (laid, _) = lay_out(&look(Size::new(30, 40), Point::new(5, 10), alpha), cell).unwrap();
    assert_eq!(laid.area, Rect::new(0, 0, 3, 2));
    assert_eq!(laid.seen, [false, false, false, false, false, true]);
}

#[test]
fn a_picture_that_is_none_is_not_laid_out() {
    let cell = Size::new(10, 20);
    let fine = || look(Size::new(4, 4), Point::new(0, 0), |_, _| 255);
    assert!(lay_out(&fine(), cell).is_some());
    let far =
        [i32::MIN, i32::MAX, 5000].map(|at| DragPicture { hold: Point::new(at, 0), ..fine() });
    let sizes = [(0, 4), (4, 0), (-4, -4), (4, 5), (i32::MAX, i32::MAX), (i32::MAX, 1)];
    let odd = sizes.map(|(w, h)| DragPicture { size: Size::new(w, h), ..fine() });
    for look in far.iter().chain(&odd) {
        assert_eq!(lay_out(look, cell), None, "{:?} held at {:?}", look.size, look.hold);
    }
}
