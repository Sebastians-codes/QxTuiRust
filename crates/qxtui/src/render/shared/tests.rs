use super::*;
use crate::render::{CHARACTER, FreeText, Mask, Says, Style, TextStyle};
use crate::{Color, Rect};

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as usize % n
    }
}

/// With room after each row, as a terminal may leave it.
fn sheet(width: i32, height: i32) -> Sheet {
    Sheet::new(Size::new(width, height), 64, width as u32 * 12 + 20).unwrap()
}

fn put(sheet: &Sheet, from: &CellBuffer) -> Vec<u32> {
    let mut to = vec![0; sheet.needed()];
    (0..sheet.height).for_each(|y| sheet.put_row(from, y, &mut to, &mut Texts::default(), &mut []));
    to
}

/// Every run told of: row, first column, how many.
fn runs(sheet: &Sheet, buffer: &[u32], count: usize) -> Vec<(u32, u32, u32)> {
    let runs = buffer[sheet.runs()..].chunks(2).take(count);
    runs.map(|run| (run[0] & 0xFFFF, run[0] >> 16, run[1])).collect()
}

const LOOK: TextStyle = TextStyle { fg: Color::palette(3), bg: Color::rgb(1, 2, 3), bold: false };

#[test]
fn a_cell_lies_as_the_protocol_has_it() {
    let sheet = sheet(4, 2);
    let mut screen = CellBuffer::new(4, 2);
    let styled = Cell::new('x', Color::palette(200), Color::rgb(1, 2, 3)).styled(Style::UNDERLINE);
    screen.fill_rect(Rect::new(1, 1, 1, 1), styled);
    screen.fill_rect(Rect::new(2, 1, 1, 1), Cell::image(5, 7, Color::rgb(0, 1, 0), Color::DEFAULT));
    screen.set_underline(Rect::new(1, 1, 1, 1), Color::palette(9));
    let buffer = put(&sheet, &screen);

    let row = 16 + 17; // 64 bytes in front, and 68 a row
    let empty = [u32::MAX, u32::MAX, 32];
    assert_eq!(buffer[..16], [0; 16]);
    assert_eq!(buffer[16..28], [empty; 4].concat());
    assert_eq!(buffer[row..row + 3], empty);
    let look = 1 << 26 | 1 << 31;
    assert_eq!(buffer[row + 3..row + 6], [200, 0x4001_0203, look | 'x' as u32]);
    assert_eq!(buffer[row + 6..row + 9], [0x4000_0100, u32::MAX, 1 << 21 | 5 << 10 | 7]);
    // the second plane begins behind the rows, eight bytes a cell
    let more = 16 + 2 * 17;
    assert_eq!(buffer[more + 4 * 2 + 2..more + 4 * 2 + 4], [9, 0]);
    assert_eq!(sheet.needed(), more + 2 * 4 * 2 + 2 * 4 * 2);
}

/// The numbers of the cell at a place, and its two of the second plane.
fn at(sheet: &Sheet, buffer: &[u32], x: usize, y: usize) -> (Shown, [u32; 2]) {
    let cell = &buffer[sheet.row(y)].as_chunks::<3>().0[x];
    (*cell, buffer[sheet.more(y)].as_chunks::<2>().0[x])
}

#[test]
fn the_colours_have_the_protocols_values_in_all_three_places() {
    let sheet = sheet(1, 1);
    for (color, value) in [
        (Color::DEFAULT, 0xFFFF_FFFF),
        (Color::from_raw(-7), 0xFFFF_FFFF),
        (Color::palette(0), 0),
        (Color::palette(255), 255),
        // black is not the palette's first
        (Color::rgb(0, 0, 0), 0x4000_0000),
        (Color::rgb(0x12, 0x34, 0x56), 0x4012_3456),
        (Color::rgb(255, 255, 255), 0x40FF_FFFF),
    ] {
        let other = Color::palette(77);
        let cell = |fg, bg| {
            let mut screen = CellBuffer::new(1, 1);
            screen.fill_rect(Rect::new(0, 0, 1, 1), Cell::new('x', fg, bg));
            screen
        };
        let put = |screen: &CellBuffer| at(&sheet, &put(&sheet, screen), 0, 0);
        assert_eq!(put(&cell(color, other)).0, [value, 77, 'x' as u32], "{color:?}");
        assert_eq!(put(&cell(other, color)).0, [77, value, 'x' as u32], "{color:?}");
        let mut lined = cell(other, other);
        lined.get_mut(0, 0).unwrap().set_style(Style::UNDERLINE);
        lined.set_underline(Rect::new(0, 0, 1, 1), color);
        let (cell, more) = put(&lined);
        // without a colour of its own a line has the text's, and nobody looks further
        let own = color != Color::DEFAULT;
        assert_eq!(cell[2] >> 31 != 0, own, "{color:?}");
        assert!(!own || more == [value, 0], "{color:?}: {more:x?}");
    }
}

#[test]
fn each_look_has_the_bit_the_protocol_gives_it() {
    let sheet = sheet(1, 1);
    // in the order of the protocol's table
    for (bit, style) in (23..).zip([
        Style::BOLD,
        Style::STRIKE,
        Style::ITALIC,
        Style::UNDERLINE,
        Style::DOUBLE_UNDERLINE,
        Style::CURLY_UNDERLINE,
        Style::FAINT,
        Style::BLINK,
    ]) {
        let mut screen = CellBuffer::new(1, 1);
        let cell = Cell::new('x', Color::DEFAULT, Color::DEFAULT).styled(style);
        screen.fill_rect(Rect::new(0, 0, 1, 1), cell);
        let (cell, _) = at(&sheet, &put(&sheet, &screen), 0, 0);
        assert_eq!(cell[2], 1 << bit | 'x' as u32, "{style:?}");
    }
}

#[test]
fn a_pictures_cell_is_never_taken_for_a_text_in_the_store() {
    const PICTURE: u32 = 1 << 21;
    const RIGHT: u32 = 1 << 22;
    let sheet = sheet(4, 1);
    let id = Color::rgb(1, 2, 3);
    let mut screen = CellBuffer::new(4, 1);
    for (row, column) in [(0, 0), (0, 1023), (1023, 0), (1023, 1023)] {
        screen.fill_rect(Rect::new(0, 0, 1, 1), Cell::image(row, column, id, Color::DEFAULT));
        let (cell, _) = at(&sheet, &put(&sheet, &screen), 0, 0);
        assert_eq!(cell, [0x4001_0203, u32::MAX, PICTURE | row << 10 | column]);
    }
    // whatever else is done to one, the two bits never stand together: that is the store's
    let picture = Cell::image(1023, 1023, id, Color::DEFAULT);
    let (mut right, mut text) = (picture, picture);
    right.set_pad('😀');
    text.set_ch('\u{10FFFF}');
    let wide = Cell::new('😀', Color::DEFAULT, Color::DEFAULT);
    for row in [
        [wide, right, picture, picture],
        [picture, right, right, wide],
        [text, picture, wide, picture],
        [wide, picture, right, text],
    ] {
        screen.cells_mut().copy_from_slice(&row);
        let buffer = put(&sheet, &screen);
        for (x, from) in row.iter().enumerate() {
            let look = at(&sheet, &buffer, x, 0).0[2];
            assert_ne!(look & (PICTURE | RIGHT), PICTURE | RIGHT, "{x}: {look:x}");
            assert_eq!(look & PICTURE != 0, from.place().is_some(), "{x}: {look:x}");
        }
    }
}

#[test]
fn rows_that_move_take_the_colour_of_their_underlines_along() {
    let sheet = sheet(6, 4);
    let mut screen = CellBuffer::new(6, 4);
    for y in 0..4 {
        screen.write_text(0, y, "a漢b", LOOK);
        screen.set_underline(Rect::new(0, y, 4, 1), Color::palette(y as u8 + 1));
    }
    let old = put(&sheet, &screen);
    screen.clear_dirty();
    screen.move_rows(Rect::new(0, 0, 6, 4), 1);
    let moved = Moved { first: 0, rows: 4, up: 1 };
    let mut new = put(&sheet, &screen);
    for (y, color) in [(0, 2), (1, 3), (2, 4)] {
        // both halves of the wide character too
        for x in 0..4 {
            let (cell, more) = at(&sheet, &new, x, y);
            assert_eq!((cell[2] >> 31, more), (1, [color, 0]), "({x}, {y})");
        }
        assert_eq!(at(&sheet, &new, 4, y).0[2] >> 31, 0);
    }
    // only the row that came in is told of, and the terminal's copy has the colours too
    let count = sheet.compare(&mut new, &old, &[false; 4], Some(moved));
    assert!(runs(&sheet, &new, count).iter().all(|run| run.0 == 3), "{count}");
    let mut shown = old;
    take(&sheet, &mut shown, &new, count, Some(moved));
    assert!(sheet.shows(&mut shown, &screen, &mut Texts::default(), &mut []));
}

#[test]
fn half_a_wide_character_is_as_it_would_be_printed() {
    let sheet = sheet(8, 1);
    let mut screen = CellBuffer::new(8, 1);
    screen.write_text(0, 0, "日本語", LOOK);
    let whole = put(&sheet, &screen);
    // cut by hand: the first loses its right half, the second its left one
    let mut cells = screen.cells().to_vec();
    cells[1].set_ch('a');
    cells[2].set_ch('b');
    // the right half has a look of its own, which nobody sees
    cells[5].bg = Color::palette(1);
    cells[7].set_ch('字');
    screen.cells_mut().copy_from_slice(&cells);
    let cut = put(&sheet, &screen);
    let shown = |of: &[u32]| of[16..16 + 24].as_chunks::<3>().0.iter().map(|c| c[2]).collect();
    let (whole, cut): (Vec<u32>, Vec<u32>) = (shown(&whole), shown(&cut));
    let pad = 1 << 22;
    let blank = ' ' as u32;
    assert_eq!(whole[..6], ['日' as u32, pad, '本' as u32, pad, '語' as u32, pad]);
    assert_eq!(
        cut,
        ['?' as u32, 'a' as u32, 'b' as u32, blank, '語' as u32, pad, blank, '?' as u32]
    );
}

#[test]
fn a_layout_that_can_not_be_is_refused() {
    let size = Size::new(10, 5);
    assert!(Sheet::new(size, 16, 120).is_some());
    for (size, offset, stride) in [
        (size, 12, 120), // over the cursor
        (size, 66, 120), // crooked
        (size, 64, 122), // the same
        (size, 64, 116), // rows over each other
        (size, u64::MAX, 120),
        (size, 64, u32::MAX - 3),
        (Size::new(0, 5), 64, 120),
        (Size::new(10, -1), 64, 120),
        (Size::new(10, 1 << 16), 64, 120),
    ] {
        assert_eq!(Sheet::new(size, offset, stride), None, "{size:?} {offset} {stride}");
    }
}

#[test]
fn near_changes_are_one_run_and_a_fifth_goes_into_the_fourth() {
    let sheet = sheet(200, 2);
    let mut screen = CellBuffer::new(200, 2);
    let old = put(&sheet, &screen);
    let mut told = |columns: &[i32]| {
        for &x in columns {
            screen.write_text(x, 1, "x", LOOK);
        }
        let mut new = put(&sheet, &screen);
        let count = sheet.compare(&mut new, &old, &[true, true], None);
        screen.clear();
        runs(&sheet, &new, count)
    };
    assert_eq!(told(&[]), []);
    assert_eq!(told(&[5]), [(1, 5, 1)]);
    // eight that stayed between them are joined, nine are not
    assert_eq!(told(&[5, 14, 24]), [(1, 5, 10), (1, 24, 1)]);
    // also where the blocks compared meet
    assert_eq!(told(&[63, 64, 130]), [(1, 63, 2), (1, 130, 1)]);
    let four = [(1, 0, 1), (1, 20, 1), (1, 40, 1), (1, 60, 1)];
    assert_eq!(told(&[0, 20, 40, 60]), four);
    assert_eq!(told(&[0, 20, 40, 60, 80, 199]), [four[0], four[1], four[2], (1, 60, 140)]);
}

#[test]
fn an_underline_of_another_colour_is_a_change() {
    let sheet = sheet(10, 1);
    let mut screen = CellBuffer::new(10, 1);
    screen.write_text(0, 0, "underlined", LOOK);
    screen.set_underline(Rect::new(2, 0, 3, 1), Color::palette(1));
    let old = put(&sheet, &screen);
    let mut same = put(&sheet, &screen);
    assert_eq!(sheet.compare(&mut same, &old, &[true], None), 0);
    screen.set_underline(Rect::new(3, 0, 1, 1), Color::palette(2));
    assert!(!sheet.has_row(&screen, 0, &old));
    let mut new = put(&sheet, &screen);
    let count = sheet.compare(&mut new, &old, &[true], None);
    assert_eq!(runs(&sheet, &new, count), [(0, 3, 1)]);
}

/// The terminal's side of a frame: `shown` holds the rows of the frame before.
fn take(sheet: &Sheet, shown: &mut [u32], buffer: &[u32], count: usize, moved: Option<Moved>) {
    if let Some(Moved { first, rows, up }) = moved {
        for plane in [Sheet::row, Sheet::more] {
            let all = Moved { first, rows, up }.all();
            let mut lines: Vec<_> = all.clone().map(|y| shown[plane(sheet, y)].to_vec()).collect();
            lines.rotate_left(up.rem_euclid(rows) as usize);
            for (y, line) in all.zip(lines) {
                shown[plane(sheet, y)].copy_from_slice(&line);
            }
        }
    }
    for (y, x, n) in runs(sheet, buffer, count) {
        let (y, x, n) = (y as usize, x as usize, n as usize);
        for (plane, each) in [(Sheet::row as fn(&_, _) -> Range<usize>, 3), (Sheet::more, 2)] {
            let at = plane(sheet, y).start;
            let cells = at + x * each..at + (x + n) * each;
            shown[cells.clone()].copy_from_slice(&buffer[cells]);
        }
    }
}

#[test]
fn moves_and_runs_make_each_frame_of_the_one_before() {
    let texts = ["a", "word", "日本", "é", "│", "⣿", "😀", "  ", "ｗ"];
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut kept = [0; 2];
    for _ in 0..300 {
        let (width, height) = (1 + random.below(150) as i32, 1 + random.below(12) as i32);
        let sheet = sheet(width, height);
        let mut screen = CellBuffer::new(width, height);
        let mut old = put(&sheet, &screen);
        let mut shown = old.clone();
        for _ in 0..20 {
            screen.clear_dirty();
            let first = random.below(height as usize) as i32;
            let rows = 1 + random.below((height - first) as usize) as i32;
            let up = random.below(2 * rows as usize - 1) as i32 - (rows - 1);
            let moved = (up != 0 && random.below(3) == 0).then_some(Moved { first, rows, up });
            if moved.is_some() {
                screen.move_rows(Rect::new(0, first, width, rows), up);
            }
            for _ in 0..random.below(12) {
                let (x, y) =
                    (random.below(width as usize) as i32, random.below(height as usize) as i32);
                let look = TextStyle {
                    fg: Color::palette(random.below(4) as u8),
                    bg: Color::palette(random.below(3) as u8),
                    bold: random.below(2) == 0,
                };
                let rect = Rect::new(x, y, random.below(20) as i32, 1);
                match random.below(6) {
                    0 => screen.fill_rect(rect, Cell::new(' ', look.fg, look.bg)),
                    1 => screen.set_underline(rect, look.fg),
                    // the right half of a wide character goes, and the left one stays
                    2 => screen.get_mut(x, y).unwrap().set_ch('h'),
                    _ => _ = screen.write_text(x, y, texts[random.below(texts.len())], look),
                }
            }
            let mut marked = screen.row_dirty().to_vec();
            if let Some(moved) = moved {
                marked[moved.all()].fill(true);
            }
            let mut new = put(&sheet, &screen);
            for y in 0..height as usize {
                let same = new[sheet.row(y)] == old[sheet.row(y)];
                let plain = screen.cells()[y * sheet.width..][..sheet.width].iter();
                let plain = !screen.lines.in_row(y) && plain.clone().all(Cell::is_simple);
                let has = sheet.has_row(&screen, y, &old);
                assert!(if plain { has == same } else { same || !has }, "row {y}");
                kept[usize::from(plain)] += usize::from(has);
            }
            let count = sheet.compare(&mut new, &old, &marked, moved);
            assert!(count <= 4 * marked.iter().filter(|m| **m).count());
            take(&sheet, &mut shown, &new, count, moved);
            assert!(sheet.shows(&mut shown, &screen, &mut Texts::default(), &mut []), "{moved:?}");
            assert!(sheet.shows(&mut new, &screen, &mut Texts::default(), &mut []));
            old = new;
        }
    }
    assert!(kept[0] > 1000 && kept[1] > 1000, "{kept:?}");
}

/// The address the second plane names for a cell, as the terminal reads it.
fn leads<'a>(
    sheet: &Sheet,
    buffer: &[u32],
    store: &'a [u8],
    x: usize,
    y: usize,
) -> Option<&'a str> {
    let (cell, more) = at(sheet, buffer, x, y);
    let place = (more[1] & 0x1F_FFFF) as usize * 8;
    if cell[2] >> 31 == 0 || place == 0 {
        return None;
    }
    let len = u32::from_le_bytes(store[place..][..4].try_into().unwrap()) as usize;
    Some(std::str::from_utf8(&store[place + 4..][..len]).unwrap())
}

#[test]
fn a_link_lies_in_the_store_once_and_the_cells_name_its_place() {
    let sheet = sheet(8, 2);
    let (mut texts, mut store) = (Texts::default(), vec![0; 4096]);
    let mut screen = CellBuffer::new(8, 2);
    screen.write_text(0, 0, "日本 go", LOOK);
    // one byte of this letter is 0x9C: the store has the address as it was given
    let a = "https://x.example/Ü";
    screen.set_link(Rect::new(0, 0, 1, 1), a);
    screen.set_link(Rect::new(5, 0, 2, 1), "https://b.example");
    screen.set_link(Rect::new(0, 1, 3, 1), a);
    screen.set_underline(Rect::new(0, 1, 1, 1), Color::palette(9));
    let mut new = vec![0; sheet.needed()];
    for y in 0..2 {
        sheet.put_row(&screen, y, &mut new, &mut texts, &mut store);
    }
    let first: Vec<_> = (0..8).map(|x| leads(&sheet, &new, &store, x, 0)).collect();
    let b = Some("https://b.example");
    assert_eq!(first, [Some(a), Some(a), None, None, None, b, b, None]);
    assert_eq!(leads(&sheet, &new, &store, 2, 1), Some(a));
    assert_eq!(at(&sheet, &new, 0, 1).1[0], 9);
    // place 0 stays empty, and each address is there once: 8 + 24 + 24
    assert_eq!(store[..8], [0; 8]);
    assert_eq!(texts.used, 8 + 24 + 24);
    assert!(sheet.shows(&mut new, &screen, &mut texts, &mut store));
    assert!(!texts.sent() && !texts.full);
}

#[test]
fn another_address_under_the_same_text_is_a_run_of_its_own() {
    let sheet = sheet(8, 1);
    let (mut texts, mut store) = (Texts::default(), vec![0; 4096]);
    let mut screen = CellBuffer::new(8, 1);
    screen.write_text(0, 0, "go there", LOOK);
    screen.set_link(Rect::new(3, 0, 5, 1), "https://one");
    let mut old = vec![0; sheet.needed()];
    sheet.put_row(&screen, 0, &mut old, &mut texts, &mut store);
    let mut new = old.clone();
    sheet.put_row(&screen, 0, &mut new, &mut texts, &mut store);
    assert_eq!(sheet.compare(&mut new, &old, &[true], None), 0);
    screen.set_link(Rect::new(3, 0, 5, 1), "https://two");
    sheet.put_row(&screen, 0, &mut new, &mut texts, &mut store);
    let count = sheet.compare(&mut new, &old, &[true], None);
    assert_eq!(runs(&sheet, &new, count), [(0, 3, 5)]);
    assert_eq!(leads(&sheet, &new, &store, 3, 0), Some("https://two"));
}

#[test]
fn a_full_store_is_replaced_only_where_a_fresh_one_would_do() {
    let sheet = sheet(4, 1);
    let mut screen = CellBuffer::new(4, 1);
    let mut to = vec![0; sheet.needed()];
    // room for one address of up to 12 bytes
    let (mut texts, mut store) = (Texts::default(), vec![0; 24]);
    screen.set_link(Rect::new(0, 0, 4, 1), "https://one");
    sheet.put_row(&screen, 0, &mut to, &mut texts, &mut store);
    assert!(!texts.sent());
    screen.set_link(Rect::new(0, 0, 4, 1), "https://two");
    sheet.put_row(&screen, 0, &mut to, &mut texts, &mut store);
    assert_eq!(leads(&sheet, &to, &store, 0, 0), None);
    assert!(texts.sent(), "a fresh one would take it");

    // what is too much from the first frame on would be so again and again
    let (mut texts, mut store) = (Texts::default(), vec![0; 24]);
    screen.set_link(Rect::new(0, 0, 4, 1), "https://much.too.long.for.it");
    sheet.put_row(&screen, 0, &mut to, &mut texts, &mut store);
    assert!(!texts.sent() && !texts.sent());
    // and no store at all is none to be had
    let mut texts = Texts::default();
    sheet.put_row(&screen, 0, &mut to, &mut texts, &mut []);
    assert!(!texts.sent());
}

#[test]
fn the_drawings_have_room_behind_the_shapes_or_there_are_none() {
    let plain = sheet(6, 2);
    let shaped = plain.with_shapes((plain.needed() as u64 * 4 + 8) & !7, 32).unwrap();
    let behind = (shaped.needed() as u64 * 4).next_multiple_of(8);
    let least = drawing::area::LEAST;
    let room = shaped.with_drawings(behind, least).unwrap();
    assert_eq!(room.drawings(), behind as usize / 4..(behind as usize + least as usize) / 4);
    assert_eq!(room.needed(), room.drawings().end);
    assert!(shaped.drawings().is_empty());
    for (at, size) in
        [(behind - 8, least), (behind + 4, least), (behind, least - 8), (1 << 40, least)]
    {
        assert!(shaped.with_drawings(at, size).is_none(), "{at} {size}");
    }
    assert!(plain.with_drawings(behind, least).is_none(), "without shapes");
}

#[test]
fn each_drawing_has_the_number_of_its_header_and_one_too_many_is_no_shape() {
    let plain = sheet(6, 2);
    let shaped = plain.with_shapes((plain.needed() as u64 * 4 + 8) & !7, 32).unwrap();
    let mut buffer = vec![0; shaped.needed()];
    let drawing = Shape { area: Rect::new(0, 0, 6, 2), kind: Kind::Drawing, ..Shape::default() };
    let boxed = Shape { kind: Kind::Box, ..drawing };
    let list = [&[boxed, drawing, boxed][..], &[drawing; 9]].concat();
    shaped.put_shapes(&list, &[], &[], &mut buffer);
    let (count, records) = shaped.listed(&buffer);
    assert_eq!(count, 12);
    let numbers: Vec<_> = records.chunks(10).map(|r| (r[2] & 0xFF, r[2] >> 16 & 0xFF)).collect();
    let kinds: Vec<_> = numbers.iter().map(|n| n.0).collect();
    assert_eq!(
        kinds,
        [boxed.words()[2] & 0xFF, 6, boxed.words()[2] & 0xFF, 6, 6, 6, 6, 6, 6, 6, 0, 0]
    );
    let of_drawings: Vec<_> = numbers.iter().filter(|n| n.0 == 6).map(|n| n.1).collect();
    assert_eq!(of_drawings, [0, 1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(records[10 * 10..], [0; 20]);
}

#[test]
fn a_whole_character_says_where_its_text_lies_and_without_room_its_first_stands() {
    let sheet = sheet(4, 1);
    let mut screen = CellBuffer::new(4, 1);
    screen.write_text(0, 0, "❤\u{FE0F}e\u{301}", TextStyle::default());
    for (room, whole) in [(64, true), (8, false)] {
        let mut store = vec![0; room];
        let mut to = vec![0; sheet.needed()];
        sheet.put_row(&screen, 0, &mut to, &mut Texts::default(), &mut store);
        let (heart, _) = at(&sheet, &to, 0, 0);
        let (accented, _) = at(&sheet, &to, 2, 0);
        for (cell, text) in [(heart, "❤\u{FE0F}"), (accented, "e\u{301}")] {
            if whole {
                assert_eq!(cell[2] >> 21 & 3, 3, "{text:?}");
                let from = (cell[2] & 0x1F_FFFF) as usize * 8;
                assert_eq!(store[from..from + 4], (text.len() as u32).to_le_bytes(), "{text:?}");
                assert_eq!(&store[from + 4..from + 4 + text.len()], text.as_bytes());
            } else {
                assert_eq!(cell[2], text.chars().next().unwrap() as u32, "{text:?}");
            }
        }
        // the right half of the wide one is a right half still
        assert_eq!(at(&sheet, &to, 1, 0).0[2], 1 << 22);
    }
}

#[test]
fn what_scrolls_lies_behind_the_shapes_and_is_cut_first() {
    let plain = sheet(6, 2);
    let shaped = plain.with_shapes((plain.needed() as u64 * 4 + 8) & !7, 32).unwrap();
    let mut buffer = vec![0; shaped.needed()];
    let area = Rect::new(0, 0, 6, 2);
    let boxed = Shape { area, ..Shape::default() };
    let areas = [1, 2].map(|key| Scrolled { area, key, offset: 7, ..Scrolled::default() });
    for (shapes, count) in [(0, 2), (3, 5), (30, 32), (31, 32), (32, 32), (40, 32)] {
        shaped.put_shapes(&vec![boxed; shapes], &[], &areas, &mut buffer);
        let (listed, records) = shaped.listed(&buffer);
        assert_eq!(listed, count);
        let (records, _) = records.as_chunks::<10>();
        let shapes = shapes.min(count);
        assert!(records[..shapes].iter().all(|r| *r == boxed.words()), "{shapes} shapes");
        let rest = areas.iter().map(Scrolled::words).take(count - shapes);
        assert!(records[shapes..].iter().copied().eq(rest), "{shapes} shapes");
    }
}

#[test]
fn a_free_text_that_finds_no_room_in_the_store_is_read_in_its_cells() {
    let names = ["one", "a second", "two"];
    let mut screen = CellBuffer::new(12, 3);
    let mut free = FreeTexts::default();
    for (y, name) in (0..).zip(names) {
        let area = Rect::new(0, y, 10, 1);
        let columns = screen.write_text(1, y, name, LOOK);
        let cells = Rect::new(1, y, columns, 1);
        let text = FreeText { id: free.keep(name), cells, ..FreeText::default() };
        let stands = Some(LOOK.bg);
        screen.shapes_mut().push(Shape {
            kind: Kind::Text,
            area,
            stands,
            text,
            ..Shape::default()
        });
    }
    screen.mark_shapes();
    // for the first and the last of them, 8 bytes each, after the 8 that stay empty
    let (mut texts, mut store, mut places) = (Texts::default(), vec![0; 24], Vec::new());
    let read = |store: &[u8], place: u32| {
        let at = place as usize * 8;
        let len = u32::from_le_bytes(store[at..][..4].try_into().unwrap()) as usize;
        String::from_utf8(store[at + 4..][..len].to_vec()).unwrap()
    };
    let marked = |screen: &CellBuffer| [0, 1, 2].map(|y| screen.mark(1, y) & CHARACTER != 0);
    assert_eq!(marked(&screen), [true; 3]);
    screen.clear_dirty();
    texts.place_free(&mut screen, &free, &mut store, &mut places);
    let plain: Vec<bool> = screen.shapes().iter().map(|shape| shape.text.plain).collect();
    assert_eq!((plain, marked(&screen)), (vec![false, true, false], [true, false, true]));
    assert_eq!(screen.row_dirty(), [false, true, false]);
    let drawn: Vec<String> = places.iter().map(|&place| read(&store, place)).collect();
    assert_eq!(drawn, ["one", "two"]);

    // moved, each is where it was in the store
    let (before, was) = (store.clone(), places.clone());
    screen.shapes_mut().iter_mut().for_each(|shape| shape.seen.x += 0.25);
    texts.place_free(&mut screen, &free, &mut store, &mut places);
    assert!((store, places, texts.used) == (before, was, 24));
}

#[test]
fn a_masks_bytes_lie_in_the_store_once_and_one_without_room_stays_in_its_cells() {
    static ONE: [u8; 4] = [1, 2, 3, 4];
    static TWO: [u8; 2] = [5, 6];
    static FIRST: Mask = Mask { bytes: &ONE, width: 2, height: 2 };
    static SECOND: Mask = Mask { bytes: &TWO, width: 2, height: 1 };
    let mut screen = CellBuffer::new(10, 3);
    for (y, mask) in (0..).zip([&FIRST, &FIRST, &SECOND]) {
        let area = Rect::new(0, y, 1, 1);
        let spare =
            Shape { kind: Kind::Stroke, area, spare: true, rests: true, ..Shape::default() };
        let mask = Shape::mask(area, Says::default(), mask, [0, 0], Size::new(8, 16));
        screen.shapes_mut().extend([spare, mask]);
    }
    // for the first one alone, after the 8 bytes that stay empty
    let (mut texts, mut store, mut places) = (Texts::default(), vec![0; 16], Vec::new());
    texts.place_free(&mut screen, &FreeTexts::default(), &mut store, &mut places);
    let masks = screen.shapes().iter().skip(1).step_by(2);
    let plain: Vec<bool> = masks.map(|shape| shape.mask.plain).collect();
    assert_eq!((plain, places), (vec![false, false, true], vec![1, 1]));
    // and what stands by for that one is drawn
    let rests: Vec<bool> = screen.shapes().iter().step_by(2).map(|shape| shape.rests).collect();
    assert_eq!(rests, [true, true, false]);
    assert_eq!(store[8..], [4, 0, 0, 0, 1, 2, 3, 4]);
}
