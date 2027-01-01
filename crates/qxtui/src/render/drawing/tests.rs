use std::collections::HashMap;

use super::area::{Area, LEAST, NARROW_MARKS, NARROW_POINTS, bytes, needed};
use super::*;
use crate::Rect;
use crate::render::{Cell, CellBuffer, Kind, Shape};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, end: u32) -> u32 {
        self.next() % end
    }

    /// Between the two, in steps small enough to fall anywhere in a dot.
    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.below(1 << 16) as f32 / 65536.0
    }
}

const RED: Color = Color::rgb(200, 30, 30);
const PAPER: Color = Color::rgb(10, 20, 30);

fn listed<T: Copy>(items: &[T]) -> Listed<T> {
    let mut list = Listed::new();
    list.edit().extend_from_slice(items);
    list
}

/// Every dot of the paper by the plainest way there is: each is worked out and then looked at.
struct Plain {
    width: i32,
    height: i32,
    dots: HashMap<(i32, i32), Color>,
}

impl Plain {
    fn dot(&mut self, x: i32, y: i32, color: Color) {
        if (0..self.width).contains(&x) && (0..self.height).contains(&y) {
            if color == PAPER {
                self.dots.remove(&(x, y));
            } else {
                self.dots.insert((x, y), color);
            }
        }
    }

    fn near(&mut self, x: f32, y: f32, color: Color) {
        self.dot(x.round_ties_even() as i32, y.round_ties_even() as i32, color);
    }

    fn draw(&mut self, mark: &Mark, points: &[[f32; 2]], camera: Camera) {
        let [[x, y], [x1, y1]] =
            [mark.a, mark.b].map(|n| points.get(n as usize).copied().unwrap_or_default());
        let place = |x, y| (x * camera.zoom + camera.x, y * camera.zoom + camera.y);
        let ((x, y), (x1, y1), size) = (place(x, y), place(x1, y1), mark.measure.at(camera.zoom));
        match mark.kind {
            MarkKind::Line => {
                let steps = (x1 - x).abs().max((y1 - y).abs()) as i32;
                for step in 0..=steps {
                    let t = if steps == 0 { 0.0 } else { step as f32 / steps as f32 };
                    self.near(x + (x1 - x) * t, y + (y1 - y) * t, mark.color);
                }
            }
            MarkKind::Disc => {
                let r = size.ceil() as i32;
                for (dx, dy) in (-r..=r).flat_map(|dx| (-r..=r).map(move |dy| (dx, dy))) {
                    if (dx * dx + dy * dy) as f32 <= size * size + 0.5 {
                        self.dot(x as i32 + dx, y as i32 + dy, mark.color);
                    }
                }
            }
            MarkKind::Ring => {
                let steps = ((size * 7.0) as i32).max(12);
                for step in 0..steps {
                    let a = f64::from(step) * std::f64::consts::PI * 2.0 / f64::from(steps);
                    self.near(x + a.cos() as f32 * size, y + a.sin() as f32 * size, mark.color);
                }
            }
        }
    }
}

#[test]
fn braille_has_the_dots_of_every_mark_and_the_last_ones_colour() {
    let mut random = Random(7);
    let mut seen = [0; 3];
    for scene in 0..3000 {
        let area = Rect::new(
            random.below(9) as i32 - 4,
            random.below(9) as i32 - 4,
            4 + random.below(12) as i32,
            3 + random.below(8) as i32,
        );
        let clip = match random.below(4) {
            0..3 => area,
            _ => Rect::new(random.below(8) as i32, random.below(6) as i32, 6, 4),
        };
        // most are about as large as the paper, some reach far beyond it
        let far = [20.0, 20.0, 60.0, 1500.0][random.below(4) as usize];
        let zoom = [1.0, 0.3, 2.5][random.below(3) as usize];
        let camera = Camera { x: random.between(-3.0, 19.0), y: random.between(-3.0, 19.0), zoom };
        let mut points: Vec<[f32; 2]> =
            (0..8).map(|_| [0; 2].map(|_| random.between(-far, far))).collect();
        // and some lie at the middle of a dot, or on its edge
        points.extend([[2.0, 2.0], [2.0, 8.0], [8.5, 2.0], [2.5, 2.5]]);
        let marks: Vec<Mark> = (1..=1 + random.below(8) as u8)
            .map(|n| {
                let [a, b] = [0; 2].map(|_| random.below(points.len() as u32));
                let measure = Measure::zoomed(random.between(0.0, 5.0), 0.5, 2.0);
                let measure = measure.plus(random.between(0.0, 2.0));
                // one in the ground's colour takes dots away
                let color = if random.below(5) == 0 { PAPER } else { Color::rgb(n, 0, 0) };
                match random.below(3) {
                    0 => Mark::disc(a, measure, color),
                    1 => Mark::ring(a, measure, 1.0, color),
                    _ => Mark::line(a, b, measure, color),
                }
            })
            .collect();

        let mut plain = Plain { width: area.w * 2, height: area.h * 4, dots: HashMap::new() };
        marks.iter().for_each(|mark| plain.draw(mark, &points, camera));
        let mut screen = CellBuffer::new(12, 9);
        let before = Cell::new('x', Color::DEFAULT, PAPER);
        screen.fill_rect(Rect::new(0, 0, 12, 9), before);
        draw_braille(&mut screen, area, clip, (&points, &marks), camera, PAPER);

        let inside = clip.intersect(area);
        for (x, y) in (0..12).flat_map(|x| (0..9).map(move |y| (x, y))) {
            let (left, top) = ((x - area.x) * 2, (y - area.y) * 4);
            let dots = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
            let mut bits = 0;
            let mut colors = Vec::new();
            for (bit, (dx, dy)) in dots.into_iter().enumerate() {
                if let Some(color) = plain.dots.get(&(left + dx, top + dy)) {
                    bits |= 1 << bit;
                    colors.push(color.raw());
                }
            }
            let cell = screen.get(x, y).unwrap();
            if bits == 0 && cell.ch() == '\u{2800}' {
                seen[2] += 1;
                continue;
            }
            if bits == 0 || !inside.contains(x, y) {
                assert_eq!(cell, before, "scene {scene}, cell {x}, {y}");
                seen[0] += 1;
                continue;
            }
            assert_eq!(cell.ch() as u32, 0x2800 | bits, "scene {scene}, cell {x}, {y}");
            // of the marks with a dot here the last one gave the colour, and each dot knows its
            // own; one whose dots here were all taken away again may have come after it
            let last = colors.into_iter().max().unwrap();
            let erased = marks.iter().any(|mark| mark.color == PAPER);
            assert!(cell.fg.raw() == last || erased && cell.fg.raw() > last, "scene {scene}");
            assert_eq!(cell.bg, PAPER);
            seen[1] += 1;
        }
    }
    assert!(seen[0] > 50_000 && seen[1] > 10_000 && seen[2] > 100, "{seen:?}");
}

#[test]
fn braille_leaves_glows_out_and_mixes_what_lets_the_ground_through() {
    let mut screen = CellBuffer::new(4, 1);
    let points = [[1.0, 1.0], [3.0, 1.0], [5.0, 1.0], [f32::NAN, 1.0]];
    let small = Measure::fixed(0.0);
    let marks = [
        Mark { alpha: 63, ..Mark::disc(0, small, RED) },
        Mark { alpha: 128, soft: 8, ..Mark::disc(1, small, RED) },
        Mark::disc(2, small, Color::palette(3)),
        Mark::disc(3, small, RED),
        Mark::line(0, 9, small, RED),
    ];
    let area = Rect::new(0, 0, 4, 1);
    let camera = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
    draw_braille(&mut screen, area, area, (&points, &marks), camera, PAPER);
    let row = |screen: &CellBuffer| [0, 1, 2, 3].map(|x| screen.get(x, 0).unwrap());
    let before = row(&screen);
    assert_eq!([before[0], before[3]], [CellBuffer::new(1, 1).get(0, 0).unwrap(); 2]);
    assert_eq!(before[1].fg, RED.faded(PAPER, 127.0 / 255.0));
    assert_eq!(before[2].fg, Color::palette(3));

    for wrong in [
        Camera { zoom: 0.0, ..camera },
        Camera { zoom: f32::NAN, ..camera },
        Camera { x: f32::INFINITY, ..camera },
    ] {
        draw_braille(&mut screen, area, area, (&points, &marks), wrong, PAPER);
    }
    assert_eq!(row(&screen), before);
}

#[test]
fn a_mark_lies_as_the_protocol_has_it() {
    let width = Measure::zoomed(1.5, 0.25, 2.0).plus(1.0);
    let line = Mark::line(3, 0x102, width, Color::rgb(1, 2, 3));
    let mark = Mark { alpha: 200, soft: 12, ..line };
    let [color, size, bounds, rest] =
        [0x4001_0203, 16 << 16 | 24, 512 << 16 | 64, 12 << 16 | 200 << 8 | 1];
    assert_eq!(mark.words(), [3, 0x102, color, size, bounds, rest]);
    assert_eq!(mark.narrow_words(), [0x0102_0003, color, size, bounds, rest]);
    assert_eq!(Mark { joined: true, ..mark }.words()[5], rest | 1 << 24);
    let ring =
        Mark::ring(70_000, Measure::zoomed(2.0, 0.0, f32::INFINITY), 1.25, Color::palette(9));
    assert_eq!(ring.words(), [70_000, 20, 0x0000_0009, 32, 0xFFFF_0000, 255 << 8 | 3]);
    let disc = Mark::disc(0, Measure::fixed(3.0), Color::DEFAULT);
    let default = Color::DEFAULT.raw() as u32;
    assert_eq!(disc.words(), [0, 0, default, 48, 256 << 16 | 256, 255 << 8 | 2]);
    // a point that 16 bits can't number: nothing, not a mark at another
    assert_eq!(ring.narrow_words(), [0; NARROW_WORDS]);
    assert_eq!(Mark::line(1, 1 << 16, width, RED).narrow_words(), [0; NARROW_WORDS]);
    assert_ne!(Mark::line(1, 0xFFFF, width, RED).narrow_words(), [0; NARROW_WORDS]);
}

#[test]
fn a_measure_grows_with_the_zoom_only_between_its_bounds() {
    let radius = Measure::zoomed(2.0, 0.5, 1.5).plus(3.0);
    assert_eq!([0.1, 0.5, 1.0, 1.5, 9.0].map(|zoom| radius.at(zoom)), [4.0, 4.0, 5.0, 6.0, 6.0]);
    let free = Measure::zoomed(2.0, 0.0, f32::INFINITY);
    assert_eq!([0.0, 1.0, 400.0].map(|zoom| free.at(zoom)), [0.0, 2.0, 800.0]);
    assert_eq!([0.1, 7.0].map(|zoom| Measure::fixed(1.25).at(zoom)), [1.25; 2]);
}

#[test]
fn a_camera_keeps_what_is_under_the_pointer_there() {
    let camera = Camera::with([100.0, 50.0], [40.0, 20.0], 0.5);
    assert_eq!(camera.units_of([100.0, 50.0]), [40.0, 20.0]);
    let point = camera.point_at([10.0, 6.0]);
    let near = camera.zoomed(4.0, [10.0, 6.0]);
    assert_eq!(near.units_of(point), [10.0, 6.0]);
    assert_eq!(near.units_of([point[0] + 1.0, point[1]]), [14.0, 6.0]);

    let units = Units { row: 4.5 };
    assert_eq!(units.cell([5.9, 8.9]), Point::new(2, 1));
    assert_eq!(units.cell([-0.1, 9.0]), Point::new(-1, 2));
    assert_eq!(units.middle(Point::new(2, 1)), [5.0, 6.75]);
    assert_eq!(units.of(10, 2), [20.0, 9.0]);
}

#[test]
fn a_list_has_another_version_after_each_change_and_a_clone_the_same() {
    let mut points = Points::new();
    assert_eq!(points.version(), Marks::new().version());
    points.edit().push([1.0, 2.0]);
    let (first, copy) = (points.version(), points.clone());
    assert_ne!(first, 0);
    points.edit()[0][0] = 3.0;
    assert_ne!(points.version(), first);
    assert_eq!((copy.version(), copy[0]), (first, [1.0, 2.0]));
    assert_ne!(listed(&[[0.0; 2]]).version(), points.version());
}

fn shape(lists: [u32; 2]) -> Shape {
    Shape { kind: Kind::Drawing, lists, ..Shape::default() }
}

#[test]
fn lists_are_kept_while_a_shape_names_them_and_their_room_is_used_again() {
    let mut drawings = Drawings::default();
    let mut points = listed(&[[1.0, 1.0]; 40]);
    let marks = listed(&[Mark::disc(0, Measure::fixed(1.0), RED); 9]);
    let mut last = drawings.keep(&points, &marks);
    for n in 0..20 {
        points.edit()[0][0] = n as f32;
        let lists = drawings.keep(&points, &marks);
        // both are there until it is known that the frame before is gone
        assert_eq!(
            (drawings.points(last[0]).len(), drawings.points(lists[0])[0][0]),
            (40, n as f32)
        );
        assert_eq!(lists[1], last[1]);
        drawings.sweep([Shape::default(), shape(lists)].iter());
        last = lists;
    }
    assert_eq!((drawings.held(), drawings.marks(last[1]).len()), ([2, 1], 9));
    drawings.sweep([Shape::default()].iter());
    assert!(drawings.is_empty() && drawings.points(last[0]).is_empty());
}

/// What a terminal reads of drawing `n`: the versions, and what is where its header says.
fn read(area: &[u32], n: usize) -> ([u32; 2], Vec<[f32; 2]>, Vec<[u32; MARK_WORDS]>) {
    let [points, count, a, marks, many, b, kind, 0] = area[n * 8..][..8] else {
        panic!("a wrong header");
    };
    assert!(points % 8 == 0 && marks % 4 == 0);
    assert_eq!(kind, u32::from(many > 0));
    let points = area[points as usize / 4..][..count as usize * 2].as_chunks::<2>().0;
    let marks = area[marks as usize / 4..][..many as usize * MARK_WORDS].as_chunks().0;
    ([a, b], points.iter().map(|p| p.map(f32::from_bits)).collect(), marks.to_vec())
}

#[test]
fn a_buffer_gets_the_lists_it_lacks_and_those_in_use_twice_once() {
    let room = LEAST as usize / 4;
    let mut buffers = [vec![0; room], vec![0; room]];
    let (mut area, mut drawings) = (Area::new(2, true), Drawings::default());
    let mut points = listed(&(0..100).map(|n| [n as f32, 0.5]).collect::<Vec<_>>());
    let web = listed(&[Mark::line(1, 2, Measure::fixed(1.0), RED); 50]);
    let ring = listed(&[Mark::ring(5, Measure::fixed(4.0), 1.0, RED)]);
    let mut shapes = [&web, &ring].map(|marks| shape(drawings.keep(&points, marks)));

    area.arrange(&shapes, &drawings, room);
    area.put(0, &drawings, &mut buffers[0]);
    let ([all, one], [web_words, ring_words]) =
        ([read(&buffers[0], 0), read(&buffers[0], 1)], [web[0].words(), ring[0].words()]);
    assert_eq!((&all.1[..], &all.2[..]), (&points[..], &[web_words; 50][..]));
    assert_eq!((&one.1, &one.2[..]), (&all.1, &[ring_words][..]));
    assert_eq!(one.0[0], all.0[0]);
    assert_ne!(one.0[1], all.0[1]);

    // the same lists again: nothing of them is written, wherever they are
    area.arrange(&shapes, &drawings, room);
    buffers[0][64..].fill(7);
    area.put(0, &drawings, &mut buffers[0]);
    assert!(buffers[0][64..].iter().all(|n| *n == 7));
    assert_eq!(buffers[0][2], all.0[0]);

    // one list is another: only that one, and in the buffer that has none of them all
    points.edit()[3] = [-1.0, -2.0];
    shapes.iter_mut().zip([&web, &ring]).for_each(|(shape, marks)| {
        shape.lists = drawings.keep(&points, marks);
    });
    area.arrange(&shapes, &drawings, room);
    for (n, buffer) in buffers.iter_mut().enumerate() {
        area.put(n, &drawings, buffer);
        let now = read(buffer, 0);
        assert_eq!(now.1[..], points[..]);
        assert_ne!(now.0[0], all.0[0]);
        assert_eq!(now.0[1], all.0[1]);
        assert_eq!(now.2[0] == web_words, n == 1);
    }
}

#[test]
fn lists_that_moved_or_were_cut_have_another_version() {
    let disc = Mark::disc(0, Measure::fixed(1.0), RED);
    let many = listed(&vec![disc; 1500]);
    let (few, points) = (listed(&[disc; 700]), listed(&[[0.0; 2]; 300]));
    let mut drawings = Drawings::default();
    let shapes = [&many, &few].map(|marks| shape(drawings.keep(&points, marks)));
    let mut area = Area::new(1, true);
    let mut buffer = vec![0; 40_000];
    let mut read_all = |area: &mut Area, shapes: &[Shape], room: usize| {
        area.arrange(shapes, &drawings, room);
        buffer.truncate(room);
        area.put(0, &drawings, &mut buffer);
        [0, 1].map(|n| read(&buffer, n)).map(|(v, points, marks)| (v, points.len(), marks))
    };
    let roomy = read_all(&mut area, &shapes, 40_000);
    assert_eq!(roomy.each_ref().map(|d| (d.1, d.2.len())), [(300, 1500), (300, 700)]);

    // no room to spare: they lie closer, and all are there
    let tight = 64 + 600 + 2200 * MARK_WORDS;
    let close = read_all(&mut area, &shapes, tight);
    assert_eq!(close.each_ref().map(|d| (d.1, d.2.len())), [(300, 1500), (300, 700)]);
    assert!(close.iter().flat_map(|d| &d.2).all(|mark| *mark == disc.words()));
    assert_eq!(close[0].0[0], roomy[0].0[0]);
    assert_ne!(close[0].0[1], roomy[0].0[1]);
    assert_ne!(close[1].0[1], roomy[1].0[1]);

    // too little for the last ones: those that fit are there
    let cut = read_all(&mut area, &shapes, tight - 100 * MARK_WORDS - 3);
    assert_eq!(cut.each_ref().map(|d| (d.1, d.2.len())), [(300, 1500), (300, 599)]);
    assert_ne!(cut[1].0[1], close[1].0[1]);
    assert_eq!(cut[0].0, close[0].0);
}

#[test]
fn an_older_terminal_gets_as_much_as_it_takes() {
    let disc = Mark::disc(0, Measure::fixed(1.0), RED);
    let mut drawings = Drawings::default();
    let points = listed(&vec![[0.0; 2]; NARROW_POINTS + 5]);
    let marks = [40_000, 40_000, 5].map(|n| listed(&vec![disc; n]));
    let shapes = marks.each_ref().map(|marks| shape(drawings.keep(&points, marks)));
    let mut area = Area::new(1, false);
    let room = LEAST as usize / 4 * 2;
    let mut buffer = vec![0; room];
    area.arrange(&shapes, &drawings, room);
    area.put(0, &drawings, &mut buffer);
    let counts = [0, 1, 2].map(|n| [buffer[n * 8 + 1], buffer[n * 8 + 4], buffer[n * 8 + 6]]);
    let [points, marks] = [NARROW_POINTS as u32, NARROW_MARKS as u32];
    assert_eq!(counts, [[points, 40_000, 0], [points, marks - 40_000, 0], [points, 0, 0]]);
    let first = buffer[3] as usize / 4;
    assert_eq!(buffer[first..][..NARROW_WORDS], disc.narrow_words());
}

#[test]
fn an_area_that_is_large_enough_takes_lists_of_any_length() {
    let mut drawings = Drawings::default();
    let (points, marks) = (300_000, 600_000);
    let dots = listed(&vec![[0.0; 2]; points]);
    let lines = listed(&vec![Mark::line(299_999, 70_000, Measure::fixed(1.0), RED); marks]);
    let shapes = [0; 2].map(|_| shape(drawings.keep(&dots, &lines)));
    // lists in use twice lie there once
    let room = needed(&shapes, &drawings);
    assert_eq!(room, 64 * 4 + bytes(points, marks));
    let mut area = Area::new(1, true);
    let mut buffer = vec![0; room / 4];
    area.arrange(&shapes, &drawings, room / 4);
    area.put(0, &drawings, &mut buffer);
    let drawn = read(&buffer, 1);
    assert_eq!((drawn.1.len(), drawn.2.len()), (points, marks));
    assert_eq!(drawn.2[marks - 1], lines[marks - 1].words());
}
