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

/// The colour a terminal fills a gradient with at the middle of screen row `y`.
fn colour_in(shape: &Shape, y: i32) -> [f32; 3] {
    let [top, bottom] = [shape.inset[1], shape.inset[3]].map(|n| f32::from(n) / 16.0);
    let first = shape.area.y as f32 + top;
    let last = shape.area.bottom() as f32 - bottom;
    let t = ((y as f32 + 0.5 - first) / (last - first)).clamp(0.0, 1.0);
    let (from, to) = (shape.fill, shape.fill_to.expect("a gradient"));
    let channel = |a: u8, b: u8| f32::from(a) + (f32::from(b) - f32::from(a)) * t;
    [channel(from.r(), to.r()), channel(from.g(), to.g()), channel(from.b(), to.b())]
}

#[test]
fn a_cut_cards_rows_keep_the_colours_they_have_in_the_whole_card() {
    let card = Shape {
        area: Rect::new(0, 4, 8, 9),
        inset: [0, 4, 0, 8],
        fill: Color::rgb(10, 200, 60),
        fill_to: Some(Color::rgb(250, 20, 60)),
        ..Shape::default()
    };
    let same = |piece: &Shape| {
        for y in piece.area.y..piece.area.bottom() {
            let (is, was) = (colour_in(piece, y), colour_in(&card, y));
            let off = is.iter().zip(was).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(off <= 1.0, "row {y} of {:?}: {is:?} for {was:?}", piece.area);
        }
    };
    // as scrolled out at the top, at the bottom and at both
    for from in card.area.y..card.area.bottom() {
        for to in from + 1..=card.area.bottom() {
            let piece = card.clipped(Rect::new(0, from, 8, to - from)).expect("some of it");
            same(&piece);
            // cut again, as at the screen's edge after its area's
            if to - from > 2 {
                same(&piece.clipped(Rect::new(0, from + 1, 8, to - from - 2)).expect("some"));
            }
        }
    }
    let sides = card.clipped(Rect::new(2, 0, 3, 40)).expect("some of it");
    assert_eq!((sides.fill, sides.fill_to), (card.fill, card.fill_to));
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

#[test]
fn a_drawings_record_says_where_its_first_point_lies_whatever_is_cut() {
    let area = Rect::new(-3, 2, 20, 10);
    let camera = Camera { x: 5.0, y: 9.0, zoom: 1.5 };
    let shape = Shape {
        area,
        kind: Kind::Drawing,
        seen: Seen::by(camera, 4.5),
        fill: Color::rgb(1, 2, 3),
        fill_alpha: 7,
        fade: 9,
        key: 0x1234,
        ..Shape::default()
    };
    let [x, y, zoom] = [2.5_f32, 2.0, 1.5].map(f32::to_bits);
    let place = [2 << 16 | 0xFFFD, 10 << 16 | 20];
    let rest = [6, x, y, zoom, 0x4001_0203, 0, 7 << 16, 0x1234 << 16];
    assert_eq!(shape.words(), [&place[..], &rest].concat()[..]);

    // three columns and a row less: the point is where it was on the screen
    let cut = shape.clipped(Rect::new(0, 3, 10, 5)).unwrap();
    assert_eq!((cut.area, cut.seen), (Rect::new(0, 3, 10, 5), Seen { x: -0.5, y: 1.0, zoom: 1.5 }));
}

#[test]
fn a_tint_on_a_tint_is_what_the_two_come_to_one_after_the_other() {
    let (ink, under) = (Color::rgb(200, 100, 0), Color::rgb(0, 0, 100));
    let mut shape = Shape { kind: Kind::Drawing, fill_alpha: 0, ..Shape::default() };
    shape.tint(ink, 0.5);
    assert_eq!((shape.fill, shape.fill_alpha), (ink, 128));
    shape.tint(under, 0.5);
    // a quarter of the colour itself is left, a quarter is the first tint and half the second
    assert_eq!(shape.fill_alpha, 192);
    let share = |of: u8| f32::from(of) / 192.0 * 255.0;
    let [r, g, b] = [shape.fill.r(), shape.fill.g(), shape.fill.b()].map(share);
    assert!(
        (r - 88.0).abs() < 4.0 && (g - 44.0).abs() < 4.0 && (b - 88.0).abs() < 4.0,
        "{r} {g} {b}"
    );
    shape.tint(ink, 1.0);
    assert_eq!((shape.fill, shape.fill_alpha), (ink, 255));
}

#[test]
fn a_shape_that_glides_says_so_and_changes_in_nothing_else() {
    for kind in [Kind::Box, Kind::Shadow, Kind::Line, Kind::Ground, Kind::Stroke] {
        let shape = Shape { kind, area: Rect::new(1, 2, 3, 4), key: 9, ..Shape::default() };
        let mut words = Shape { glides: Some(4), ..shape }.words();
        assert_eq!(words[2] >> 8 & 0x80, 0x80, "{kind:?}");
        words[2] &= !0x8000;
        assert_eq!(words, shape.words(), "{kind:?}");
    }
}

#[test]
fn what_scrolls_lies_as_the_protocol_has_it() {
    let area = Rect::new(-1, 2, 30, 7);
    let scrolled = Scrolled { area, key: 0x1234, offset: -2, time: 90, at_once: false };
    let words = [0x0002_FFFF, 0x0007_001E, 8, -2_i32 as u32, 0, 0, 0, 0, 90, 0x1234_0000];
    assert_eq!(scrolled.words(), words);
    let at_once = Scrolled { at_once: true, ..scrolled }.words();
    assert_eq!(at_once[2], 0x0108);
}

#[test]
fn a_free_texts_record_says_where_its_anchor_lies_whatever_is_cut() {
    let shape = Shape {
        area: Rect::new(-3, 2, 20, 2),
        kind: Kind::Text,
        seen: Seen { x: 5.5, y: 0.25, zoom: 0.0 },
        fill: Color::rgb(1, 2, 3),
        fill_alpha: 255,
        ..Shape::default()
    };
    let [x, y] = [5.5_f32, 0.25].map(f32::to_bits);
    let place = [2 << 16 | 0xFFFD, 2 << 16 | 20];
    // its place in the store is only known when it is written there
    let rest = [7, x, y, 0, 0x4001_0203, 0, 255 << 16, 0];
    assert_eq!(shape.words(), [&place[..], &rest].concat()[..]);
    let looks = [(Anchor::Start, true, 4), (Anchor::Middle, false, 1), (Anchor::End, true, 6)];
    for (anchor, bold, flags) in looks {
        let text = FreeText { anchor, bold, ..FreeText::default() };
        assert_eq!(Shape { text, ..shape }.words()[2], 7 | flags << 8);
    }
    let plain = FreeText { plain: true, ..FreeText::default() };
    assert_eq!(Shape { text: plain, ..shape }.words(), [0; 10]);

    let cut = shape.clipped(Rect::new(0, 3, 10, 5)).unwrap();
    assert_eq!((cut.area, cut.seen.x, cut.seen.y), (Rect::new(0, 3, 10, 1), 2.5, -0.75));
}
