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
        let none = laid.shows.contains(&Shows::Nothing);
        assert!(!none, "held at {hold:?}");
    }
}

#[test]
fn a_cell_with_a_shadow_or_a_corner_shows_little_of_it() {
    let cell = Size::new(10, 20);
    // a sixteenth of a cell is twelve pixels and a half
    let alpha = |x, y| match (x, y) {
        (0..10, 0..20) => FAINT - 1,
        (10..20, 0..20) => SOLID - 1,
        (25, 10) => FAINT,
        (0..4, 20..23) | (10, 25..38) => SOLID,
        _ => 0,
    };
    let (laid, _) = lay_out(&look(Size::new(30, 40), Point::new(5, 10), alpha), cell).unwrap();
    assert_eq!(laid.area, Rect::new(0, 0, 3, 2));
    let (nothing, little, enough) = (Shows::Nothing, Shows::Little, Shows::Enough);
    assert_eq!(laid.shows, [nothing, little, little, little, enough, nothing]);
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

#[test]
fn over_the_cells_a_picture_is_held_at_the_pointers_pixel_in_no_cell_too_many() {
    for (cell, device) in [(10, 10), (10, 20), (9, 14), (20, 13), (1, 7), (7, 1)] {
        for pixel in 0..cell {
            for (at, first, cells) in [(4, -2, 3), (0, 0, 1), (3, 5, 2)] {
                let told = Some(at * cell + pixel);
                let (from, reach, start, long) =
                    along(at, told, (first, cells), cell, device).unwrap();
                let wide = i32::from(device);
                assert_eq!(i32::from(long), cells * wide);
                // where the first pixel should be, and is, on the display
                let moved = f64::from((pixel - cell / 2) * wide) / f64::from(cell);
                let want = f64::from((at + first) * wide) + moved;
                let is = from * wide + i32::from(start);
                let what = format!("{pixel} of {cell} as {device}, at {at} {first} {cells}");
                assert!((f64::from(is) - want).abs() <= 0.5, "{is}, not {want}: {what}");
                assert!((0..wide).contains(&start.into()), "{what}");
                let end = is + i32::from(long);
                assert_eq!((from + reach) * wide - end, (wide - i32::from(start)) % wide, "{what}");
            }
        }
        // no pixel told, or one that is of another cell
        let middle = along(4, None, (0, 1), cell, device);
        assert_eq!(middle, Some((4, 1, 0, device)));
        let last = along(4, Some(5 * cell - 1), (0, 1), cell, device);
        assert_eq!(along(4, Some(9 * cell), (0, 1), cell, device), last);
    }
    assert_eq!(along(0, None, (0, 5000), 10, 20), None);
}
