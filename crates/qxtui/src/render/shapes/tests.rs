use super::*;

#[test]
fn a_record_lies_where_the_protocol_has_it() {
    let shape = Shape {
        area: Rect::new(-2, 3, 10, 1),
        inset: [1, 2, 3, 4],
        radius: 16,
        line_width: 4,
        fill: Color::rgb(1, 2, 3),
        fill_alpha: 200,
        fill_to: Some(Color::rgb(4, 5, 6)),
        line: Color::palette(7),
        line_alpha: 100,
        gap: (2, 5),
        fade: 100,
        text_too: true,
        key: 9,
        ..Shape::default()
    };
    assert_eq!(
        shape.words(),
        [
            0x0003_FFFE,
            0x0001_000A,
            0x0410_2001,
            0x0403_0201,
            0x4001_0203,
            7,
            0x4004_0506,
            0x0005_0002,
            0x64C8_0064,
            0x0009_0001,
        ]
    );
}

#[test]
fn a_line_is_upright_where_it_is_taller_than_wide() {
    let line = |w, h| Shape { kind: Kind::Line, area: Rect::new(0, 0, w, h), ..Shape::default() };
    assert_eq!(line(1, 5).words()[2] >> 8 & 0xFF, UPRIGHT);
    assert_eq!(line(5, 1).words()[2] >> 8 & 0xFF, 0);
}

#[test]
fn a_cut_shape_says_which_sides_it_lost_and_keeps_no_inset_there() {
    let shape =
        Shape { area: Rect::new(0, 0, 10, 4), inset: [8; 4], gap: (2, 5), ..Shape::default() };
    let cut = shape.clipped(Rect::new(3, 0, 20, 2)).expect("some of it shows");
    assert_eq!(cut.area, Rect::new(3, 0, 7, 2));
    assert_eq!(cut.cut, Cut { left: true, top: false, right: false, bottom: true });
    assert_eq!(cut.inset, [0, 8, 8, 0]);
    // one of the title's five columns went with the three cut off
    assert_eq!(cut.gap, (0, 4));
    assert_eq!(shape.clipped(Rect::new(10, 0, 4, 4)), None);
}

#[test]
fn a_stroke_carries_its_ends_and_keeps_them_in_place_when_cut() {
    let area = Rect::new(2, 1, 3, 1);
    let stroke =
        Shape { kind: Kind::Stroke, area, ends: [1, 8, 40, 9], line_width: 6, ..Shape::default() };
    let words = stroke.words();
    assert_eq!((words[2] & 0xFF, words[2] >> 24), (5, 6));
    assert_eq!((words[3], words[6]), (0x0008_0001, 0x0009_0028));
    // a column cut off the left: both ends are sixteen nearer the new corner
    let cut = stroke.clipped(Rect::new(3, 0, 10, 10)).expect("some of it shows");
    assert_eq!((cut.area, cut.ends), (Rect::new(3, 1, 2, 1), [-15, 8, 24, 9]));
}
