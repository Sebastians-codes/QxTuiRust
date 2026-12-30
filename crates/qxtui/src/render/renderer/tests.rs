//! The exact bytes of frames, and what a terminal fed them shows.

use super::*;
use crate::render::{CaretShape, TextStyle, width};
use crate::testing::{ScreenCell, TerminalScreen};

const NONE: Color = Color::DEFAULT;

fn ink(n: u8) -> Color {
    Color::palette(n)
}

fn plain_cell(ch: char, fg: Color, bg: Color) -> Cell {
    Cell::new(ch, fg, bg)
}

fn put(b: &mut CellBuffer, x: i32, y: i32, cell: Cell) {
    *b.get_mut(x, y).expect("inside") = cell;
}

fn at(b: &CellBuffer, x: i32, y: i32) -> Cell {
    b.cells()[(y * b.width() + x) as usize]
}

fn text(b: &mut CellBuffer, x: i32, y: i32, s: &str, fg: Color, bg: Color) -> i32 {
    b.write_text(x, y, s, TextStyle { fg, bg, bold: false })
}

fn fill(b: &mut CellBuffer, x: i32, y: i32, w: i32, h: i32, cell: Cell) {
    b.fill_rect(Rect::new(x, y, w, h), cell);
}

fn renderer(w: i32, h: i32) -> Renderer {
    let mut r = Renderer::new(w, h);
    r.synchronized_output = false;
    r
}

fn frame(r: &mut Renderer, b: &mut CellBuffer) -> String {
    render(r, b).0
}

fn render(r: &mut Renderer, b: &mut CellBuffer) -> (String, RenderResult) {
    let mut out = Vec::new();
    let result = r.render(b, &mut out, false);
    (String::from_utf8(out).expect("UTF-8"), result)
}

fn shows(screen: &TerminalScreen, b: &CellBuffer, context: &str) {
    if let Some((x, y)) = screen.mismatch(b) {
        panic!("{context}: ({x},{y}) wants {:?}, shows {:?}", at(b, x, y), screen.get(x, y));
    }
}

/// Whether `s` holds `ESC [ digits <last>`.
fn has_csi(s: &str, last: char) -> bool {
    s.split("\x1b[").skip(1).any(|p| {
        let rest = p.trim_start_matches(|c: char| c.is_ascii_digit());
        rest.len() < p.len() && rest.starts_with(last)
    })
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(n)) as u32
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }

    fn colour(&mut self) -> Color {
        match self.below(3) {
            0 => NONE,
            1 => ink(self.below(256) as u8),
            _ => Color::rgb(self.below(256) as u8, self.below(256) as u8, self.below(256) as u8),
        }
    }
}

#[test]
fn an_identical_frame_writes_nothing() {
    let mut back = CellBuffer::new(40, 10);
    let mut r = Renderer::new(40, 10);
    text(&mut back, 5, 3, "hello world", ink(42), NONE);
    frame(&mut r, &mut back);

    let (s, result) = render(&mut r, &mut back);
    assert_eq!(s, ""); // not even an empty sync pair
    assert_eq!((result.dirty_cells, result.bytes_written), (0, 0));
}

#[test]
fn a_single_changed_cell_is_all_that_is_sent() {
    let mut back = CellBuffer::new(40, 10);
    let mut r = Renderer::new(40, 10);
    text(&mut back, 0, 0, "aaaa", ink(7), NONE);
    frame(&mut r, &mut back);
    put(&mut back, 2, 5, plain_cell('X', ink(7), NONE));

    let (s, result) = render(&mut r, &mut back);
    assert_eq!(result.dirty_cells, 1);
    assert!(result.bytes_written < 64, "{s:?}");
    assert!(s.contains("\x1b[6;3H") && s.contains('X') && !s.contains('a'), "{s:?}");
}

#[test]
fn an_empty_first_frame_writes_nothing() {
    let mut back = CellBuffer::new(10, 4);
    assert_eq!(frame(&mut renderer(10, 4), &mut back), "");
}

#[test]
fn massive_damage_repaints_in_full() {
    let mut back = CellBuffer::new(200, 60);
    let mut r = renderer(200, 60);
    frame(&mut r, &mut back);
    for y in 0..60 {
        for x in (0..200).step_by(2) {
            put(&mut back, x, y, plain_cell('*', ink(9), NONE));
        }
    }
    let (s, result) = render(&mut r, &mut back);
    assert!(result.full_repaint);
    assert!(s.contains("\x1b[H"));
}

#[test]
fn adjacent_cells_are_one_run() {
    let mut back = CellBuffer::new(40, 10);
    let mut r = renderer(40, 10);
    frame(&mut r, &mut back);
    put(&mut back, 5, 2, plain_cell('a', ink(7), NONE));
    put(&mut back, 6, 2, plain_cell('b', ink(7), NONE));

    let (s, result) = render(&mut r, &mut back);
    assert_eq!((result.dirty_cells, result.damage_rects), (2, 1));
    assert!(s.contains("\x1b[3;6H") && s.contains("ab"), "{s:?}");
}

#[test]
fn a_rows_text_is_written_before_the_cursor_moves_on() {
    let mut back = CellBuffer::new(20, 4);
    text(&mut back, 0, 0, "row-zero", ink(7), NONE);
    text(&mut back, 0, 1, "row-one!", ink(7), NONE);
    let s = frame(&mut renderer(20, 4), &mut back);

    let first = s.find("row-zero").expect("row 0");
    let moved = s.find("\x1b[2;1H").expect("the move to row 1");
    let second = s.find("row-one!").expect("row 1");
    assert!(first < moved && moved < second, "{s:?}");
}

#[test]
fn colours_are_sent_only_when_they_change() {
    let mut back = CellBuffer::new(20, 3);
    for x in 0..10 {
        put(&mut back, x, 1, plain_cell('=', ink(if x < 5 { 1 } else { 2 }), NONE));
    }
    let (s, result) = render(&mut renderer(20, 3), &mut back);
    assert_eq!(s.matches("\x1b[0").count(), 1, "{s:?}");
    assert_eq!(s.matches("\x1b[38;5;2m").count(), 1, "{s:?}");
    assert_eq!(result.dirty_cells, 10);
}

#[test]
fn only_what_changed_is_sent_and_blanks_ignore_the_foreground() {
    let (red, blue, green) = (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255), Color::rgb(0, 255, 0));
    let mut back = CellBuffer::new(20, 3);
    put(&mut back, 0, 0, plain_cell('▀', red, blue));
    put(&mut back, 1, 0, plain_cell('▀', green, blue));
    put(&mut back, 2, 0, plain_cell(' ', blue, blue));
    put(&mut back, 3, 0, plain_cell('▀', green, red));
    put(&mut back, 4, 0, plain_cell('x', NONE, NONE).styled(Style::BOLD));
    put(&mut back, 5, 0, plain_cell('y', NONE, NONE));
    let s = frame(&mut renderer(20, 3), &mut back);

    assert!(s.contains("\x1b[0;38;2;255;0;0;48;2;0;0;255m▀"), "{s:?}");
    assert!(s.contains("\x1b[38;2;0;255;0m▀"), "{s:?}");
    assert!(s.contains("▀ \x1b[48;2;255;0;0m▀"), "{s:?}");
    assert!(s.contains("\x1b[1;39;49mx"), "{s:?}");
    assert!(s.contains("\x1b[22my"), "{s:?}");
}

fn row_of(styles: &[Style]) -> String {
    let mut back = CellBuffer::new(20, 3);
    for (x, (&style, ch)) in styles.iter().zip('a'..).enumerate() {
        put(&mut back, x as i32, 0, plain_cell(ch, NONE, NONE).styled(style));
    }
    frame(&mut renderer(20, 3), &mut back)
}

#[test]
fn strikethrough_is_sgr_9_and_29_and_keeps_bold_apart() {
    let (strike, bold) = (Style::STRIKE, Style::BOLD);
    let s = row_of(&[Style::NONE, strike, strike.with(bold), bold, Style::NONE]);
    for part in ["a\x1b[9mb", "b\x1b[1mc", "c\x1b[29md", "d\x1b[22me"] {
        assert!(s.contains(part), "{part:?} in {s:?}");
    }
}

#[test]
fn italic_underline_faint_and_blink_have_their_sgr() {
    let s = row_of(&[
        Style::NONE,
        Style::ITALIC,
        Style::ITALIC.with(Style::UNDERLINE),
        Style::UNDERLINE.with(Style::CURLY_UNDERLINE),
        Style::FAINT,
        Style::FAINT.with(Style::BOLD),
        Style::BOLD,
        Style::BLINK,
        Style::NONE,
    ]);
    for part in [
        "a\x1b[3mb",
        "b\x1b[4mc",
        "c\x1b[23;4:3md",
        "d\x1b[2;24me",
        "e\x1b[1mf",
        "f\x1b[22;1mg",
        "g\x1b[22;5mh",
        "h\x1b[25mi",
    ] {
        assert!(s.contains(part), "{part:?} in {s:?}");
    }
}

#[test]
fn a_struck_blank_keeps_the_line_and_the_one_after_is_not_struck() {
    let mut back = CellBuffer::new(20, 3);
    for (i, ch) in "a b c".chars().enumerate() {
        let style = if i < 3 { Style::STRIKE } else { Style::NONE };
        put(&mut back, i as i32, 0, plain_cell(ch, NONE, NONE).styled(style));
    }
    let s = frame(&mut renderer(20, 3), &mut back);

    assert!(s.contains("\x1b[0;9ma b"), "{s:?}");
    let after_b = s.find("a b").expect("struck") + 3;
    let after = &s[after_b..after_b + s[after_b..].find('c').expect("c")];
    assert!(!after.contains(' ') && after.ends_with("\x1b[29m"), "{s:?}");
}

const LINES: [Style; 4] = [
    Style::STRIKE,
    Style::UNDERLINE,
    Style::UNDERLINE.with(Style::DOUBLE_UNDERLINE),
    Style::UNDERLINE.with(Style::CURLY_UNDERLINE),
];

#[test]
fn a_line_through_or_under_a_blank_has_the_blanks_own_colour() {
    for line in LINES {
        let mut back = CellBuffer::new(8, 1);
        for (x, ch) in "a  b  c".chars().enumerate() {
            // the first three share a style, the later ones each change it
            let style = if x < 4 { line } else { line.with(Style::from_bits(1 << (x % 2 * 6))) };
            put(&mut back, x as i32, 0, plain_cell(ch, ink(x as u8 + 1), ink(9)).styled(style));
        }
        let mut lines = Vec::new();
        write_lines(&back, &mut lines, true);
        let mut frames = vec![String::from_utf8(lines).expect("UTF-8")];
        for rep in [false, true] {
            let mut r = renderer(8, 1);
            r.use_rep = rep;
            back.mark_all_dirty();
            frames.push(frame(&mut r, &mut back));
        }
        for drawn in frames {
            // the line break would scroll the one row away
            let mut screen = TerminalScreen::new(8, 1);
            screen.feed(drawn.trim_end_matches('\n').as_bytes());
            for x in 0..7 {
                let (cell, shown) = (at(&back, x, 0), screen.get(x, 0));
                assert_eq!((shown.fg, shown.style), (cell.fg, cell.style()), "{x} in {drawn:?}");
            }
        }
    }
}

#[test]
fn a_blank_whose_text_colour_nobody_sees_keeps_the_pens() {
    let mut back = CellBuffer::new(5, 1);
    for (x, ch) in "a b c".chars().enumerate() {
        let lined = if x < 3 { Style::UNDERLINE } else { Style::NONE };
        // the first blank's underline has a colour of its own, the second has no line
        put(&mut back, x as i32, 0, plain_cell(ch, ink(1 + x as u8 % 2), NONE).styled(lined));
    }
    back.set_underline(Rect::new(0, 0, 3, 1), ink(3));
    let drawn = frame(&mut renderer(5, 1), &mut back);
    assert!(drawn.contains("a b\x1b[24m c") && !drawn.contains("38;5;2"), "{drawn:?}");
}

#[test]
fn a_block_caret_on_a_blank_sends_it_in_its_own_colours() {
    let caret = |x, y, shape| Some(Caret { x, y, shape, blink: false });
    let mut back = CellBuffer::new(10, 3);
    text(&mut back, 0, 0, "ab", ink(1), NONE);
    fill(&mut back, 2, 0, 8, 1, plain_cell(' ', ink(2), ink(4)));
    let mut r = renderer(10, 3);
    r.caret = caret(3, 0, CaretShape::Block);
    let blank = "\x1b[1;4H\x1b[0;38;5;2;48;5;4m \x1b[1;4H";
    let s = frame(&mut r, &mut back);
    assert!(s.ends_with(&format!("{blank}\x1b[2 q\x1b[?25h")), "{s:?}");
    assert_eq!(frame(&mut r, &mut back), "");

    // a frame that draws elsewhere leaves the blank as it is
    text(&mut back, 0, 1, "c", ink(1), NONE);
    let s = frame(&mut r, &mut back);
    assert!(s.contains('c') && !s.contains(blank) && s.ends_with("\x1b[1;4H\x1b[?25h"), "{s:?}");
    // one that draws over it doesn't
    fill(&mut back, 2, 0, 8, 1, plain_cell(' ', ink(5), ink(4)));
    let s = frame(&mut r, &mut back);
    assert!(s.contains("\x1b[1;4H\x1b[0;38;5;5;48;5;4m \x1b[1;4H"), "{s:?}");
    // nor one that sends everything
    let mut out = Vec::new();
    r.render(&mut back, &mut out, true);
    let s = String::from_utf8(out).expect("UTF-8");
    assert!(s.contains("\x1b[1;4H\x1b[0;38;5;5;48;5;4m \x1b[1;4H"), "{s:?}");

    // the other shapes are drawn in a colour of the terminal's, a character has its own already
    r.caret = caret(4, 0, CaretShape::Bar);
    assert_eq!(frame(&mut r, &mut back), "\x1b[?25l\x1b[1;5H\x1b[6 q\x1b[?25h");
    r.caret = caret(1, 0, CaretShape::Block);
    assert_eq!(frame(&mut r, &mut back), "\x1b[?25l\x1b[1;2H\x1b[2 q\x1b[?25h");
    // outside the screen there is no blank
    for (x, y) in [(10, 0), (-1, 0), (0, 3), (0, -1), (i32::MAX, i32::MAX), (i32::MIN, i32::MIN)] {
        r.caret = caret(x, y, CaretShape::Block);
        let s = frame(&mut r, &mut back);
        assert!(!s.contains(' ') && !s.contains('m'), "{s:?}");
    }
}

#[test]
fn lines_and_a_block_caret_on_blanks_have_the_blanks_colours_in_every_frame() {
    let glyphs = ['a', ' ', ' ', ' ', '中', '😀'];
    let colours = [NONE, TINT, ink(4), ink(1)];
    let mut rng = Rng(23);
    let (mut lined, mut under) = (0, 0);
    for round in 0..400 {
        // every tenth is big enough for bands
        let (w, h) = if round % 10 == 0 { (200, 101) } else { (14, 6) };
        let mut back = CellBuffer::new(w, h);
        let mut r = renderer(w, h);
        r.threads = 4;
        r.hardware_scroll = true;
        r.use_rep = rng.below(3) == 0;
        let mut screen = TerminalScreen::new(w, h);
        for n in 0..10 {
            for _ in 0..rng.below(if w > 100 { 300 } else { 5 }) {
                let (x, y) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
                let (fg, bg) = (rng.pick(&colours), rng.pick(&colours));
                let mut cell = plain_cell(rng.pick(&glyphs), fg, bg);
                if rng.below(2) == 0 {
                    cell.set_style(Style::from_bits(rng.below(256) as u16));
                }
                let area = Rect::new(x, y, 1 + rng.below(9) as i32, 1 + rng.below(3) as i32);
                match rng.below(5) {
                    0 => back.set_underline(area, rng.pick(&colours)),
                    1 => back.move_rows(area, if rng.below(2) == 0 { 1 } else { -1 }),
                    2 => fill(&mut back, x, y, w, 1, plain_cell(' ', fg, bg)),
                    3 => fill(&mut back, area.x, area.y, area.w, area.h, cell),
                    _ => put(&mut back, x, y, cell),
                }
            }
            if rng.below(4) == 0 {
                let area = Rect::new(0, 1, w, h - 2);
                back.move_rows(area, 1);
                r.scroll_hint(area, -1);
            }
            if rng.below(3) == 0 {
                let (x, y) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
                let shape = if rng.below(4) == 0 { CaretShape::Bar } else { CaretShape::Block };
                r.caret = (rng.below(6) > 0).then_some(Caret { x, y, shape, blink: false });
            }
            let mut out = Vec::new();
            r.render(&mut back, &mut out, rng.below(20) == 0);
            screen.feed(&out);
            shows(&screen, &back, &format!("round {round} frame {n}"));
            lined += screen.cells().iter().filter(|c| c.ch == ' ' && c.seen().fg != NONE).count();

            let Some(Caret { x, y, shape: CaretShape::Block, .. }) = r.caret else { continue };
            let (want, shown) = (ScreenCell::printed(&back, x, y), screen.get(x, y));
            if want.ch == ' ' && !want.pad {
                // its text colour shows as a character's does
                let look = |cell| ScreenCell { ch: 'x', ..cell }.seen();
                assert_eq!(look(shown), look(want), "round {round} frame {n}: caret ({x},{y})");
                under += 1;
            }
        }
    }
    assert!(lined > 1000 && under > 500, "{lined} lined blanks, {under} under a block caret");
}

#[test]
fn a_run_of_text_ends_where_the_underline_colour_changes() {
    let mut r = renderer(6, 1);
    let mut b = CellBuffer::new(6, 1);
    let lined = plain_cell('a', ink(1), ink(2)).styled(Style::UNDERLINE);
    fill(&mut b, 0, 0, 6, 1, lined);
    b.set_underline(Rect::new(0, 0, 3, 1), ink(3));
    b.set_underline(Rect::new(3, 0, 3, 1), ink(4));
    let drawn = frame(&mut r, &mut b);
    assert!(drawn.contains("58;5;3maaa\x1b[58;5;4maaa"), "{drawn:?}");
}

#[test]
fn a_repeated_cell_ends_where_the_underline_colour_changes() {
    let mut r = renderer(20, 1);
    r.use_rep = true;
    let mut b = CellBuffer::new(20, 1);
    fill(&mut b, 0, 0, 20, 1, plain_cell('a', ink(1), ink(2)).styled(Style::UNDERLINE));
    b.set_underline(Rect::new(0, 0, 10, 1), ink(3));
    b.set_underline(Rect::new(10, 0, 10, 1), ink(4));
    let drawn = frame(&mut r, &mut b);
    assert!(drawn.contains("58;5;3ma\x1b[9b\x1b[58;5;4ma\x1b[9b"), "{drawn:?}");
}

#[test]
fn an_unknown_pen_is_reset_with_all_styles() {
    let mut back = CellBuffer::new(10, 2);
    put(&mut back, 0, 0, plain_cell('x', NONE, NONE).styled(Style::BOLD.with(Style::STRIKE)));
    assert!(frame(&mut renderer(10, 2), &mut back).contains("\x1b[0;1;9mx"));
}

fn image_row(b: &mut CellBuffer, cols: i32) {
    for x in 0..cols {
        put(b, x, 0, Cell::image(0, x as u32, Color::rgb(0, 0, 9), NONE));
    }
}

fn stated(row: usize, col: usize) -> String {
    [image::PLACEHOLDER, image::DIACRITICS[row], image::DIACRITICS[col]].iter().collect()
}

#[test]
fn only_an_image_runs_first_cell_carries_its_place() {
    let mut back = CellBuffer::new(6, 1);
    image_row(&mut back, 3);
    put(&mut back, 3, 0, plain_cell('|', NONE, NONE));
    let s = frame(&mut renderer(6, 1), &mut back);

    let run = format!("{}{1}{1}", stated(0, 0), image::PLACEHOLDER);
    let after = &s[s.find(&run).expect("the run") + run.len()..];
    assert!(after.starts_with("\x1b[") && after.contains('|'), "{s:?}");
}

#[test]
fn an_image_cell_whose_neighbour_was_covered_is_sent_again() {
    let mut back = CellBuffer::new(10, 1);
    let mut r = renderer(10, 1);
    image_row(&mut back, 10);
    frame(&mut r, &mut back);
    put(&mut back, 3, 0, plain_cell('│', NONE, NONE));
    put(&mut back, 4, 0, plain_cell('│', NONE, NONE));

    let s = frame(&mut r, &mut back);
    let border = s.find("││").expect("the border");
    assert!(s[border..].contains(&stated(0, 5)), "{s:?}");
}

#[test]
fn unchanged_image_cells_are_not_sent_again() {
    let mut back = CellBuffer::new(8, 2);
    let mut r = renderer(8, 2);
    image_row(&mut back, 6);
    frame(&mut r, &mut back);
    put(&mut back, 7, 0, plain_cell('z', NONE, NONE));

    let s = frame(&mut r, &mut back);
    assert!(s.contains('z') && !s.contains(image::PLACEHOLDER), "{s:?}");
}

#[test]
fn an_underlines_colour_is_sent_once_and_only_where_a_line_is_drawn() {
    let mut back = CellBuffer::new(20, 2);
    let mut r = Renderer::new(20, 2);
    for (x, ch) in "abcd".chars().enumerate() {
        let wavy = Style::UNDERLINE.with(Style::CURLY_UNDERLINE);
        put(&mut back, x as i32, 0, plain_cell(ch, NONE, NONE).styled(wavy));
    }
    back.set_underline(Rect::new(0, 0, 4, 1), Color::rgb(240, 60, 60));
    put(&mut back, 5, 0, plain_cell('e', NONE, NONE));
    put(&mut back, 7, 0, plain_cell('f', NONE, NONE).styled(Style::UNDERLINE));
    let s = frame(&mut r, &mut back);

    assert_eq!(s.matches("58;2;240;60;60").count(), 1, "{s:?}");
    assert!(s.contains("4:3"), "{s:?}");
    let (e, f) = (s.find('e').expect("e"), s.find('f').expect("f"));
    assert!(!s[..e].contains("\x1b[59m") && s[e..f].contains("\x1b[59m"), "{s:?}");
}

#[test]
fn a_resize_repaints_everything() {
    let mut back = CellBuffer::new(10, 5);
    let mut r = renderer(10, 5);
    text(&mut back, 0, 0, "hi", NONE, NONE);
    frame(&mut r, &mut back);
    back.resize(12, 6, true);
    r.resize(12, 6);

    let (s, result) = render(&mut r, &mut back);
    assert!(result.full_repaint && s.contains("hi"), "{s:?}");
}

#[test]
#[should_panic(expected = "resize first")]
fn a_buffer_of_another_size_is_refused() {
    frame(&mut Renderer::new(20, 5), &mut CellBuffer::new(10, 5));
}

#[test]
fn a_run_from_a_wide_characters_right_half_redraws_all_of_it() {
    let mut back = CellBuffer::new(10, 1);
    let mut r = renderer(10, 1);
    text(&mut back, 0, 0, "ウab|", ink(7), NONE);
    frame(&mut r, &mut back);
    back.get_mut(1, 0).expect("inside").bg = ink(4);
    let a = back.get_mut(2, 0).expect("inside");
    a.set_ch('Z');
    a.bg = ink(4);

    let s = frame(&mut r, &mut back);
    assert!(s.contains("\x1b[1;1H") && !s.contains("\x1b[1;2H"), "{s:?}");
    assert!(s.find('ウ').expect("ウ") < s.find('Z').expect("Z"));
}

#[test]
fn a_box_over_half_a_wide_character_leaves_no_half_behind() {
    let mut below = CellBuffer::new(10, 1);
    text(&mut below, 0, 0, "aイウム|", ink(7), NONE);
    let mut window = CellBuffer::new(10, 1);
    fill(&mut window, 4, 0, 2, 1, plain_cell('#', ink(1), NONE));
    below.blit_from(&window, Rect::new(4, 0, 2, 1));

    let chars: String = (3..8).map(|x| at(&below, x, 0).ch()).collect();
    assert_eq!(chars, " ## |");
    assert!(!at(&below, 6, 0).is_pad());
    let s = frame(&mut renderer(10, 1), &mut below);
    assert!(!s.contains('ウ') && !s.contains('ム'), "{s:?}");
}

#[test]
fn a_wide_character_is_sent_once_and_its_pad_never() {
    let mut back = CellBuffer::new(10, 3);
    text(&mut back, 0, 0, "你好", ink(7), NONE);
    let s = frame(&mut renderer(10, 3), &mut back);
    assert_eq!((s.matches('你').count(), s.matches('好').count()), (1, 1));
    assert!(!s.contains('\0'));
}

fn line(s: &str) -> String {
    let mut back = CellBuffer::new(14, 1);
    text(&mut back, 0, 0, s, ink(7), NONE);
    frame(&mut renderer(14, 1), &mut back)
}

#[test]
fn characters_past_the_basic_plane_arrive_whole_and_in_order() {
    assert!(line("👍").contains('👍'));
    let mut s = line("𝓣𝓮𝓪𝓶|x");
    // the cursor moves between them aside
    while let Some(start) = s.find("\x1b[") {
        let end = start + 2 + s[start + 2..].find(|c: char| c.is_ascii_alphabetic()).expect("end");
        s.replace_range(start..=end, "");
    }
    assert!(s.contains("𝓣𝓮𝓪𝓶|x"), "{s:?}");
}

#[test]
fn the_cell_after_an_emoji_is_placed_outright() {
    assert!(line("a\u{1FA76}b").contains("\u{1FA76}\x1b[1;4Hb"));
}

#[test]
fn plain_text_and_borders_stay_one_run() {
    assert!(line("│ åäö ─── │").contains("│ åäö ─── │"));
}

#[test]
fn colours_are_sent_as_24_bit_or_palette() {
    let mut back = CellBuffer::new(6, 2);
    put(&mut back, 1, 1, plain_cell('x', Color::rgb(10, 20, 30), Color::rgb(1, 2, 3)));
    let s = frame(&mut renderer(6, 2), &mut back);
    assert!(s.contains("38;2;10;20;30") && s.contains("48;2;1;2;3"), "{s:?}");

    put(&mut back, 1, 1, plain_cell('x', ink(42), NONE));
    let s = frame(&mut renderer(6, 2), &mut back);
    assert!(s.contains("38;5;42") && !s.contains("38;2;"), "{s:?}");
}

#[test]
fn an_image_cell_states_its_row_and_column() {
    let mut back = CellBuffer::new(10, 4);
    let mut r = Renderer::new(10, 4);
    image::put(&mut back, 2, 1, 2, 2, 7, Rect::new(0, 0, 10, 4), NONE);
    let s = frame(&mut r, &mut back);

    assert!(s.contains("38;2;0;0;7"), "{s:?}");
    for row in 0..2 {
        assert!(s.contains(&format!("{}{}", stated(row, 0), image::PLACEHOLDER)), "{s:?}");
    }
}

#[test]
fn an_image_is_clipped_and_a_changed_place_or_text_over_it_is_damage() {
    let mut back = CellBuffer::new(10, 4);
    image::put(&mut back, 0, 0, 6, 3, 1, Rect::new(0, 0, 4, 2), NONE);
    assert_eq!(at(&back, 3, 1).place(), Some((1, 3)));
    assert_eq!((at(&back, 4, 0).place(), at(&back, 0, 2).place()), (None, None));

    let mut r = Renderer::new(10, 4);
    frame(&mut r, &mut back);
    let id = at(&back, 1, 0).fg;
    put(&mut back, 1, 0, Cell::image(0, 2, id, NONE));
    assert_eq!(render(&mut r, &mut back).1.dirty_cells, 1);

    text(&mut back, 0, 0, "ab", NONE, NONE);
    assert_eq!((at(&back, 0, 0).place(), at(&back, 1, 0).place()), (None, None));
}

#[test]
fn every_image_diacritic_takes_no_column() {
    for c in image::DIACRITICS {
        assert_eq!(width::of(c), 0, "U+{:04X}", u32::from(c));
    }
}

#[test]
fn a_forced_frame_sends_the_whole_screen() {
    let mut back = CellBuffer::new(40, 10);
    let mut r = renderer(40, 10);
    text(&mut back, 5, 5, "x", ink(7), NONE);
    let delta = render(&mut r, &mut back).1;
    let mut full = Vec::new();
    let forced = r.render(&mut back, &mut full, true);
    assert!(forced.full_repaint && forced.bytes_written > delta.bytes_written);

    // a terminal showing anything at all shows exactly the frame after it
    let mut junk = CellBuffer::new(40, 10);
    for y in 0..10 {
        text(&mut junk, 0, y, &"#".repeat(40), ink(3), ink(4));
    }
    let mut paint = Vec::new();
    renderer(40, 10).render(&mut junk, &mut paint, true);
    let mut screen = TerminalScreen::new(40, 10);
    screen.feed(&paint);
    screen.feed(&full);
    shows(&screen, &back, "forced");
}

#[test]
fn half_blocks_are_never_swapped_to_save_a_colour() {
    let (red, blue) = (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
    let mut back = CellBuffer::new(4, 1);
    put(&mut back, 0, 0, plain_cell('▀', red, blue));
    put(&mut back, 1, 0, plain_cell('▀', blue, red));
    assert!(!frame(&mut renderer(4, 1), &mut back).contains('▄'));
}

#[test]
fn scattered_changes_replay_exactly_frame_after_frame() {
    // the second size is big enough to be written in parallel bands
    for (w, h, frames) in [(80, 30, 40), (240, 120, 12)] {
        let mut back = CellBuffer::new(w, h);
        let mut r = Renderer::new(w, h);
        r.threads = 4;
        let mut screen = TerminalScreen::new(w, h);
        let mut rng = Rng(42);
        let glyphs = [' ', '▀', '▄', '█', 'a', 'B'];
        let colours = [
            Color::rgb(10, 20, 30),
            Color::rgb(200, 100, 50),
            Color::rgb(0, 255, 0),
            ink(33),
            NONE,
        ];
        let mut saw_skip = false;
        for n in 0..frames {
            for y in 0..h {
                for x in 0..w {
                    if n == 0 || rng.below(10) < 3 {
                        let cell =
                            plain_cell(rng.pick(&glyphs), rng.pick(&colours), rng.pick(&colours));
                        let bold = rng.below(5) == 0;
                        put(&mut back, x, y, if bold { cell.styled(Style::BOLD) } else { cell });
                    }
                }
            }
            let (s, result) = render(&mut r, &mut back);
            saw_skip |= n > 0 && result.full_repaint && has_csi(&s, 'C');
            screen.feed(s.as_bytes());
            shows(&screen, &back, &format!("{w}x{h} frame {n}"));
        }
        assert!(saw_skip, "never jumped over unchanged cells");
    }
}

#[test]
fn a_mostly_still_frame_sends_far_less_than_every_cell() {
    let mut back = CellBuffer::new(200, 60);
    let mut r = renderer(200, 60);
    for y in 0..60 {
        for x in 0..200 {
            let cell = plain_cell(
                '▀',
                Color::rgb(x as u8, y as u8, 100),
                Color::rgb(x as u8, y as u8, 120),
            );
            put(&mut back, x, y, cell);
        }
    }
    frame(&mut r, &mut back);
    for y in 0..60 {
        for x in (0..200).step_by(10) {
            put(&mut back, x, y, plain_cell('▀', Color::rgb(255, 0, 0), Color::rgb(0, 0, 255)));
        }
    }
    let (s, result) = render(&mut r, &mut back);
    assert!(result.full_repaint);
    assert!((1..=18_000).contains(&s.len()), "{} bytes", s.len());
}

const TINT: Color = Color::rgb(39, 39, 46);

fn tinted_page(w: i32, h: i32, tint_row: i32) -> CellBuffer {
    let mut b = CellBuffer::new(w, h);
    for y in 0..h {
        let bg = if y == tint_row { TINT } else { NONE };
        fill(&mut b, 0, y, w, 1, plain_cell(' ', NONE, bg));
        text(&mut b, 2, y, &format!("line {y} of text"), ink(7), bg);
    }
    b
}

#[test]
fn a_tinted_rows_blanks_are_erased_where_the_terminal_erases_in_colour() {
    for bce in [true, false] {
        let mut r = renderer(120, 6);
        r.erase_with_background = bce;
        let mut screen = TerminalScreen::new(120, 6);
        screen.feed(frame(&mut r, &mut tinted_page(120, 6, 1)).as_bytes());
        let mut b = tinted_page(120, 6, 2);
        let s = frame(&mut r, &mut b);
        screen.feed(s.as_bytes());
        shows(&screen, &b, "tint");
        assert_eq!(bce, s.contains("\x1b[K") && !s.contains(&" ".repeat(50)), "{s:?}");
        assert!(if bce { s.len() < 120 } else { s.len() > 100 }, "{bce}: {} bytes", s.len());
    }
}

#[test]
fn default_blanks_are_erased_on_every_terminal() {
    let mut r = renderer(120, 3);
    let mut a = CellBuffer::new(120, 3);
    fill(&mut a, 0, 0, 120, 3, plain_cell(' ', NONE, TINT));
    frame(&mut r, &mut a);
    let s = frame(&mut r, &mut CellBuffer::new(120, 3));
    assert!(s.contains("\x1b[K") && s.len() < 60, "{s:?}");
}

#[test]
fn random_tinted_frames_stay_right_on_the_terminal() {
    let mut rng = Rng(7);
    let mut r = renderer(60, 12);
    r.erase_with_background = true;
    let mut screen = TerminalScreen::new(60, 12);
    let colours = [NONE, TINT, Color::rgb(10, 80, 20), ink(4)];
    for n in 0..300 {
        let mut b = CellBuffer::new(60, 12);
        for y in 0..12 {
            fill(&mut b, 0, y, 60, 1, plain_cell(' ', NONE, rng.pick(&colours)));
            if rng.below(3) > 0 {
                let x = rng.below(20) as i32;
                let s = "x".repeat(1 + rng.below(29) as usize);
                let fg = ink(rng.below(8) as u8);
                let style = TextStyle { fg, bg: rng.pick(&colours), bold: rng.below(4) == 0 };
                b.write_text(x, y, &s, style);
            }
            if rng.below(6) == 0 {
                put(&mut b, 59, y, plain_cell(' ', NONE, rng.pick(&colours)));
            }
        }
        screen.feed(frame(&mut r, &mut b).as_bytes());
        shows(&screen, &b, &format!("frame {n}"));
    }
}

#[test]
fn a_frame_with_a_caret_goes_to_its_rows_and_then_the_caret() {
    let mut r = Renderer::new(40, 6);
    r.caret = Some(Caret::new(5, 1));
    frame(&mut r, &mut tinted_page(40, 6, 1));
    r.caret = Some(Caret::new(5, 2));
    let s = frame(&mut r, &mut tinted_page(40, 6, 2));
    assert!(!s.contains("\x1b[H") && !s.contains("\x1b[1;1H"), "{s:?}");
    assert!(s.ends_with("\x1b[3;6H\x1b[?25h\x1b[?2026l"), "{s:?}");

    // with no caret the hidden cursor is still parked top left, for a shrinking terminal
    r.caret = None;
    assert!(frame(&mut r, &mut tinted_page(40, 6, 3)).contains("\x1b[1;1H"));
}

#[test]
fn a_caret_alone_is_sent_when_it_changes_and_its_shape_once() {
    let mut back = CellBuffer::new(10, 3);
    let mut r = renderer(10, 3);
    r.caret = Some(Caret { x: 1, y: 2, shape: CaretShape::Underline, blink: false });
    assert_eq!(frame(&mut r, &mut back), "\x1b[3;2H\x1b[4 q\x1b[?25h");
    assert_eq!(frame(&mut r, &mut back), "");
    r.caret = Some(Caret { x: 4, y: 2, shape: CaretShape::Underline, blink: false });
    // without synchronized output the caret is hidden while the frame goes out
    assert_eq!(frame(&mut r, &mut back), "\x1b[?25l\x1b[3;5H\x1b[?25h");
    r.caret = None;
    // once before anything is drawn, once as the caret itself
    assert_eq!(frame(&mut r, &mut back), "\x1b[?25l\x1b[?25l");
}

#[test]
fn the_diff_finds_exactly_the_cells_that_changed() {
    let (w, h) = (97, 9); // an odd width: runs end at every alignment
    let mut rng = Rng(11);
    let mut r = renderer(w, h);
    let mut back = CellBuffer::new(w, h);
    frame(&mut r, &mut back);
    let look = |b: &CellBuffer| -> Vec<(Cell, Color)> {
        let at = |i: usize| (i as i32 % w, i as i32 / w);
        let line = |i| b.underline(at(i).0, at(i).1);
        b.cells().iter().enumerate().map(|(i, &cell)| (cell, line(i))).collect()
    };
    let mut last = look(&back);
    for _ in 0..200 {
        for _ in 0..rng.below(40) {
            let (x, y) = (rng.below(w as u32) as i32, rng.below(h as u32) as i32);
            let cell = back.get_mut(x, y).expect("inside");
            match rng.below(4) {
                0 => cell.set_ch(char::from(b'a' + rng.below(26) as u8)),
                1 => cell.fg = ink(rng.below(8) as u8),
                2 => cell.set_style(Style::from_bits(cell.style().bits() ^ Style::BOLD.bits())),
                _ => {
                    let color = [NONE, ink(0), ink(1)][rng.below(3) as usize];
                    back.set_underline(Rect::new(x, y, 1 + rng.below(4) as i32, 1), color);
                }
            }
        }
        let new = look(&back);
        let expected = new.iter().zip(&last).filter(|(a, b)| a != b).count();
        assert_eq!(render(&mut r, &mut back).1.dirty_cells, expected);
        last = new;
    }
}

fn lettered(w: i32, h: i32, shift: i32) -> CellBuffer {
    let mut b = CellBuffer::new(w, h);
    for y in 0..h {
        let ch = char::from(b'a' + ((y + shift) % 26) as u8);
        fill(&mut b, 0, y, w, 1, plain_cell(ch, ink(7), NONE));
    }
    b
}

fn scroller() -> Renderer {
    let mut r = renderer(20, 10);
    r.hardware_scroll = true;
    r
}

#[test]
fn a_scroll_hint_scrolls_the_region_and_repaints_the_exposed_rows() {
    let mut r = scroller();
    let full = render(&mut r, &mut lettered(20, 10, 0)).1;
    let mut shifted = lettered(20, 10, 3);
    r.scroll_hint(Rect::new(0, 0, 20, 10), 3);
    let (s, hinted) = render(&mut r, &mut shifted);

    assert!(s.contains("\x1b[1;10r") && s.contains("\x1b[3S"), "{s:?}");
    assert!(hinted.bytes_written < full.bytes_written / 2);
    assert_eq!(render(&mut r, &mut shifted).1.dirty_cells, 0);
}

#[test]
fn a_downward_scroll_uses_sd() {
    let mut r = scroller();
    frame(&mut r, &mut lettered(20, 10, 3));
    r.scroll_hint(Rect::new(0, 0, 20, 10), -3);
    assert!(frame(&mut r, &mut lettered(20, 10, 0)).contains("\x1b[3T"));
}

#[test]
fn a_hint_that_keeps_no_row_is_ignored() {
    let mut r = scroller();
    frame(&mut r, &mut lettered(20, 10, 0));
    r.scroll_hint(Rect::new(0, 0, 20, 10), 10);
    let s = frame(&mut r, &mut lettered(20, 10, 10));
    assert!(!has_csi(&s, 'S') && !s.contains("\x1b[1;10r"), "{s:?}");
}

#[test]
fn exposed_rows_repaint_even_when_the_frame_looks_unchanged() {
    let mut r = scroller();
    let mut b = CellBuffer::new(20, 10);
    fill(&mut b, 0, 0, 20, 10, plain_cell('x', ink(7), NONE));
    frame(&mut r, &mut b);
    r.scroll_hint(Rect::new(0, 0, 20, 10), 2);
    assert!(render(&mut r, &mut b).1.dirty_cells >= 40);
}

#[test]
fn a_hint_leaves_the_rows_outside_it_alone() {
    let page = |shift| {
        let mut b = lettered(20, 10, shift);
        fill(&mut b, 0, 0, 20, 1, plain_cell('H', ink(7), NONE));
        b
    };
    let mut r = scroller();
    frame(&mut r, &mut page(0));
    r.scroll_hint(Rect::new(0, 1, 20, 9), 2);
    let (s, result) = render(&mut r, &mut page(2));
    assert!(s.contains("\x1b[2;10r"), "{s:?}");
    assert!(result.dirty_cells <= 40, "{}", result.dirty_cells);
}

const GROUND: &str = "\x1b[49m";

/// Ten rows of twenty, all of them blank but for a coloured cell at the left of row `y`.
fn marked(y: i32, bg: Color) -> CellBuffer {
    let mut b = CellBuffer::new(20, 10);
    put(&mut b, 0, y, plain_cell('x', NONE, bg));
    b
}

#[test]
fn rows_a_scroll_uncovers_are_blank_whatever_the_pen_was() {
    for by in [3, -3] {
        let mut r = scroller();
        let mut screen = TerminalScreen::new(20, 10);
        let mut step = |r: &mut Renderer, mut b: CellBuffer, context: &str| {
            let s = frame(r, &mut b);
            screen.feed(s.as_bytes());
            shows(&screen, &b, &format!("by {by}, {context}: {s:?}"));
            s
        };
        step(&mut r, marked(5, ink(1)), "the first frame");
        r.scroll_hint(Rect::new(0, 0, 20, 10), by);
        let s = step(&mut r, marked(5 - by, ink(1)), "the scroll");
        assert!(s.starts_with(&format!("{GROUND}\x1b[1;10r\x1b[3")), "{s:?}");
        // nothing was written after it, so the pen is as it should be
        r.scroll_hint(Rect::new(0, 0, 20, 10), -by);
        let s = step(&mut r, marked(5, ink(1)), "back");
        assert!(s.starts_with("\x1b[1;10r\x1b[3"), "{s:?}");
    }
}

/// Whether a scroll right after what `before` does sets the background first.
fn sets_ground(before: impl FnOnce(&mut Renderer)) -> bool {
    let mut r = scroller();
    before(&mut r);
    r.scroll_hint(Rect::new(0, 0, 20, 10), 1);
    let s = frame(&mut r, &mut CellBuffer::new(20, 10));
    assert!(s.contains("\x1b[1;10r\x1b[1S"), "{s:?}");
    s.contains(&format!("{GROUND}\x1b[1;10r"))
}

#[test]
fn a_scroll_sets_the_background_only_where_the_pen_has_another() {
    let show = |r: &mut Renderer, bg| _ = frame(r, &mut marked(4, bg));
    assert!(!sets_ground(|_| {}));
    assert!(!sets_ground(|r| show(r, NONE)));
    assert!(sets_ground(|r| show(r, ink(1))));
    // a frame that sends nothing leaves the pen as it was
    assert!(sets_ground(|r| (0..2).for_each(|_| show(r, ink(1)))));
    // one that never reached the terminal, too
    for (shown, dropped) in [(NONE, ink(1)), (ink(1), NONE)] {
        let set = sets_ground(|r| {
            show(r, shown);
            r.hold();
            show(r, dropped);
            r.undo();
        });
        assert_eq!(set, shown == ink(1));
    }
    // which of some frames was the last to reach it isn't known
    assert!(sets_ground(|r| {
        show(r, NONE);
        r.adopt_prev(&marked(4, NONE));
    }));
    // the blank under a block caret is sent last
    for (cell, under) in [(NONE, ink(1)), (ink(1), NONE)] {
        let set = sets_ground(|r| {
            let mut b = marked(4, cell);
            put(&mut b, 9, 9, plain_cell(' ', NONE, under));
            r.caret = Some(Caret { x: 9, y: 9, shape: CaretShape::Block, blink: false });
            frame(r, &mut b);
        });
        assert_eq!(set, under == ink(1));
    }
}

#[test]
fn a_scroll_after_a_frame_in_bands_knows_the_pen() {
    let (w, h) = (200, 120);
    let all = Rect::new(0, 0, w, h);
    // the colour of the cells above and below the middle; the last band that writes counts
    for (above, below, set) in [(ink(1), NONE, false), (NONE, ink(1), true)] {
        let mut r = renderer(w, h);
        (r.hardware_scroll, r.threads) = (true, 4);
        let mut screen = TerminalScreen::new(w, h);
        let mut b = CellBuffer::new(w, h);
        fill(&mut b, 0, 0, w, h / 2, plain_cell('a', NONE, above));
        fill(&mut b, 0, h / 2, w, h / 2, plain_cell('b', NONE, below));
        for (step, wants) in [(0, None), (1, Some(set)), (2, Some(above == ink(1)))] {
            if step == 2 {
                // only the bands of the upper half write
                fill(&mut b, 0, 0, w, h / 2, plain_cell('c', ink(3), above));
                screen.feed(frame(&mut r, &mut b).as_bytes());
            }
            if step > 0 {
                b.move_rows(all, -1);
                fill(&mut b, 0, h - 1, w, 1, Cell::EMPTY);
                r.scroll_hint(all, 1);
            }
            let s = frame(&mut r, &mut b);
            screen.feed(s.as_bytes());
            shows(&screen, &b, &format!("step {step}, {above:?} over {below:?}"));
            if let Some(wants) = wants {
                assert_eq!(s.starts_with(GROUND), wants, "step {step}, {above:?} over {below:?}");
            }
        }
    }
}

/// Columns 5 to 14 scroll; their neighbours stand still.
fn side_by_side(shift: i32) -> CellBuffer {
    let mut b = CellBuffer::new(20, 10);
    for y in 0..10 {
        for x in 0..20 {
            let ch =
                if (5..15).contains(&x) { b'a' + ((y + shift) % 26) as u8 } else { b'0' + y as u8 };
            put(&mut b, x, y, plain_cell(char::from(ch), ink(7), NONE));
        }
    }
    b
}

#[test]
fn a_hint_narrower_than_the_screen_is_ignored() {
    for rect in [Rect::new(5, 0, 10, 10), Rect::new(0, 0, 15, 10)] {
        let mut r = scroller();
        frame(&mut r, &mut side_by_side(0));
        r.scroll_hint(rect, 3);
        let (s, result) = render(&mut r, &mut side_by_side(3));
        assert!(!has_csi(&s, 'S') && !has_csi(&s, 'T') && !has_csi(&s, 'r'), "{s:?}");
        assert!(result.dirty_cells <= 100, "{}", result.dirty_cells);
    }
}

#[test]
fn without_hardware_scroll_a_hint_is_only_a_diff() {
    let mut r = renderer(20, 10);
    frame(&mut r, &mut lettered(20, 10, 0));
    r.scroll_hint(Rect::new(0, 0, 20, 10), 3);
    let s = frame(&mut r, &mut lettered(20, 10, 3));
    assert!(!s.contains("\x1b[3S") && !s.contains("\x1b[1;10r"), "{s:?}");
}

#[test]
fn a_full_width_hint_repaints_the_exposed_scrollbar_and_a_narrow_one_scrolls_nothing() {
    let page = |shift| {
        let mut b = lettered(20, 10, shift);
        fill(&mut b, 19, 0, 1, 10, plain_cell('│', ink(8), NONE));
        b
    };
    for (w, scrolls) in [(20, true), (19, false)] {
        let mut r = scroller();
        frame(&mut r, &mut page(0));
        r.scroll_hint(Rect::new(0, 0, w, 10), 2);
        let s = frame(&mut r, &mut page(2));
        assert_eq!((s.contains('│'), has_csi(&s, 'S')), (scrolls, scrolls), "{s:?}");
    }
}

#[test]
fn a_hint_past_the_ends_of_i32_is_ignored() {
    let mut r = scroller();
    frame(&mut r, &mut lettered(20, 10, 0));
    r.scroll_hint(Rect::new(0, 0, 20, 10), i32::MIN);
    r.scroll_hint(Rect::new(0, 5, 20, i32::MAX), 2);
    let s = frame(&mut r, &mut lettered(20, 10, 2));
    assert!(!has_csi(&s, 'S') && !has_csi(&s, 'r'), "{s:?}");
}

#[test]
fn an_adopted_frame_is_repaired_with_a_delta() {
    let page = |ch| {
        let mut b = CellBuffer::new(20, 10);
        fill(&mut b, 0, 0, 20, 10, plain_cell(ch, ink(7), NONE));
        b
    };
    let (a, mut b) = (page('a'), page('b'));
    let mut r = renderer(20, 10);
    frame(&mut r, &mut page('a'));
    frame(&mut r, &mut b);
    r.adopt_prev(&a); // the terminal actually shows a: a frame was dropped

    let repair = render(&mut r, &mut b).1;
    assert!(repair.dirty_cells >= 200 && !repair.full_repaint, "{repair:?}");
    assert_eq!(render(&mut r, &mut b).1.dirty_cells, 0);
}

#[test]
fn the_terminal_shows_every_fuzzed_frame() {
    let (w, h) = (48, 16);
    let mut back = CellBuffer::new(w, h);
    let mut r = Renderer::new(w, h);
    r.hardware_scroll = true;
    let mut screen = TerminalScreen::new(w, h);
    let mut rng = Rng(7);
    let words = [
        "hello",
        "中文字",
        "a😀b",
        "░▒▓█",
        "⠋⠙⠹",
        "→←",
        "  ",
        "x",
        "ｗｉｄｅ",
        "é",
        "𝓣ext",
        "────────────",
        "aaaaaaaaaaaaaaaa",
        "⠿⠿⠿⠿⠿⠿⠿⠿",
        "                    ",
    ];
    let mut reps = 0;
    for n in 0..1500 {
        let edits = match rng.below(10) {
            0 => 400,
            1 => 0,
            _ => rng.below(12),
        };
        for _ in 0..edits {
            let style = TextStyle { fg: rng.colour(), bg: rng.colour(), bold: rng.below(2) == 0 };
            let x = rng.below(w as u32 + 2) as i32 - 2;
            let y = rng.below(h as u32) as i32;
            match rng.below(4) {
                0 => {
                    back.write_text(x, y, rng.pick(&words), style);
                }
                1 => {
                    let (fw, fh) = (rng.below(10) as i32, rng.below(4) as i32);
                    fill(&mut back, x, y, fw, fh, plain_cell(' ', style.fg, style.bg));
                }
                2 => fill(&mut back, x.max(0), y, 1, 1, plain_cell('▀', style.fg, style.bg)),
                _ => {
                    back.write_text(x, y, "plain", style);
                }
            }
        }
        if rng.below(20) == 0 {
            // a full-width scroll, shifted in the back buffer as a list would
            let by = if rng.below(2) == 0 { 1 } else { -1 };
            let rect = Rect::new(0, 2, w, 10);
            let copy = back.cells().to_vec();
            for y in rect.y..rect.bottom() {
                let from = y + by;
                for x in 0..w {
                    let cell = if (rect.y..rect.bottom()).contains(&from) {
                        copy[(from * w + x) as usize]
                    } else {
                        Cell::EMPTY
                    };
                    put(&mut back, x, y, cell);
                }
            }
            r.scroll_hint(rect, by);
        }
        r.use_rep = rng.below(2) == 0;
        let mut out = Vec::new();
        r.render(&mut back, &mut out, rng.below(50) == 0);
        if r.use_rep && has_csi(std::str::from_utf8(&out).expect("UTF-8"), 'b') {
            reps += 1;
        }
        screen.feed(&out);
        shows(&screen, &back, &format!("frame {n}"));
    }
    assert!(reps > 50, "REP was used in only {reps} frames");
}

#[test]
fn big_frames_in_parallel_bands_show_exactly_the_buffer() {
    // none, two, more than one a core, and more than the rows allow
    for threads in [1, 2, 4, 64] {
        frames_in_bands_show_the_buffer(threads);
    }
}

/// About the most runs a frame may have, and with cells that differ without being sent.
#[test]
fn bands_find_the_changes_one_thread_finds() {
    let (w, h) = (300, 150);
    let mut rng = Rng(23);
    let mut alone = renderer(w, h);
    let mut split = renderer(w, h);
    let mut back = CellBuffer::new(w, h);
    let mut seen = [0; 3];
    for round in 0..120 {
        back.clear_dirty();
        if round % 3 > 0 {
            back.mark_all_dirty();
        }
        for _ in 0..[0, 60, 120, 170, 200, 1500][round % 6] {
            // mostly below where the threads are asked for help, and often over another emoji
            let (x, y) = (rng.below(75) as i32 * 4, rng.pick(&[40, 0]) + rng.below(110) as i32);
            let text = rng.pick(&["x", "中", "\u{1F600}", "\u{1F601}", "abcdefgh"]);
            back.write_text(x, y, text, TextStyle::default());
            // whole rows at times
            if rng.below(100) == 0 {
                back.fill_rect(Rect::new(0, y, w, 2), Cell::EMPTY);
            }
        }
        let scan_all = round % 5 == 0;
        let one = alone.diff(&back, scan_all, 1);
        let many = split.diff(&back, scan_all, 2 + round % 40);
        assert_eq!((one.cells, one.too_many), (many.cells, many.too_many), "round {round}");
        assert_eq!(alone.damage, split.damage, "round {round}");
        assert!(one.too_many || one.passed_over == many.passed_over, "round {round}");
        seen[0] += usize::from(one.too_many);
        seen[1] += usize::from(!one.too_many && !alone.damage.is_empty());
        seen[2] += usize::from(!one.too_many && one.passed_over);
        for r in [&mut alone, &mut split] {
            r.prev.copy_from_slice(back.cells());
        }
    }
    assert!(seen.iter().all(|&n| n > 5), "too many, some, passed over: {seen:?}");
}

fn frames_in_bands_show_the_buffer(threads: usize) {
    let (w, h) = (320, 120);
    let mut back = CellBuffer::new(w, h);
    let mut r = Renderer::new(w, h);
    r.use_rep = true;
    r.threads = threads;
    let mut screen = TerminalScreen::new(w, h);
    let mut rng = Rng(11);
    for n in 0..10u8 {
        for y in 0..h {
            let mut x = 0;
            while x < w {
                let k = rng.below(20) as u8;
                if k == 0 && x + 1 < w {
                    back.write_text(x, y, "中", TextStyle { fg: ink(3), bg: NONE, bold: true });
                    x += 2;
                    continue;
                }
                let ch = match k {
                    0..10 => '▀',
                    10..15 => char::from(b'a' + k),
                    _ => ' ',
                };
                let fg = if k.is_multiple_of(3) {
                    NONE
                } else {
                    Color::rgb(rng.below(256) as u8, rng.below(256) as u8, n)
                };
                let bg = if k.is_multiple_of(4) {
                    ink(rng.below(256) as u8)
                } else {
                    Color::rgb(rng.below(256) as u8, 9, 9)
                };
                let cell = plain_cell(ch, fg, bg);
                put(
                    &mut back,
                    x,
                    y,
                    if k.is_multiple_of(5) { cell.styled(Style::BOLD) } else { cell },
                );
                x += 1;
            }
        }
        screen.feed(frame(&mut r, &mut back).as_bytes());
        shows(&screen, &back, &format!("frame {n}"));
    }
}

#[test]
fn a_frame_written_in_bands_parks_the_cursor() {
    for threads in [1, 8] {
        let mut back = CellBuffer::new(320, 120);
        let mut r = renderer(320, 120);
        r.threads = threads;
        fill(&mut back, 0, 0, 320, 120, plain_cell('a', ink(1), NONE));
        assert!(frame(&mut r, &mut back).ends_with("\x1b[1;1H"), "{threads} threads");
        back.mark_all_dirty();
        assert_eq!(frame(&mut r, &mut back), "", "{threads} threads, nothing changed");
    }
}

#[test]
fn an_emoji_beside_anothers_right_half_is_drawn_as_itself() {
    // another emoji's, and a CJK character's
    for other in ["\u{1F916}", "\u{4E2D}"] {
        let mut back = CellBuffer::new(4, 2);
        text(&mut back, 0, 0, "\u{1F600}", NONE, NONE);
        text(&mut back, 0, 1, other, NONE, NONE);
        // the right half alone moves up: the lower pad beside the upper emoji's lead
        back.move_rows(Rect::new(1, 0, 3, 2), 1);
        let drawn = frame(&mut renderer(4, 2), &mut back);
        assert!(drawn.contains('\u{1F600}') && !drawn.contains(['?', '\u{1F516}']), "{drawn:?}");
        let mut lines = Vec::new();
        write_lines(&back, &mut lines, false);
        assert!(String::from_utf8(lines).expect("UTF-8").starts_with("\u{1F600}\n"), "{other}");
    }
}

/// Every cell of the screen as it looks.
fn looks(screen: &TerminalScreen) -> Vec<ScreenCell> {
    screen.cells().iter().map(|cell| cell.seen()).collect()
}

#[test]
fn incremental_frames_leave_the_screen_a_full_redraw_does() {
    let glyphs = ['a', ' ', '▀', '中', '한', '\u{1100}', '😀', '😁', '𝓣'];
    let colours = [NONE, TINT, ink(4), ink(1)];
    let mut rng = Rng(11);
    for round in 0..600 {
        // every tenth is big enough for bands, and busy enough to repaint in full
        let (w, h) = if round % 10 == 0 { (200, 101) } else { (14, 6) };
        let mut back = CellBuffer::new(w, h);
        let mut r = renderer(w, h);
        r.threads = 4;
        r.use_rep = rng.below(2) == 0;
        let mut screen = TerminalScreen::new(w, h);
        for n in 0..8 {
            for _ in 0..1 + rng.below(if w > 100 { 400 } else { 5 }) {
                let x = rng.below(w as u32) as i32;
                let y = rng.below(h as u32) as i32;
                let (fg, bg) = (rng.pick(&colours), rng.pick(&colours));
                match rng.below(5) {
                    0 | 1 => {
                        let s: String = (0..1 + rng.below(8)).map(|_| rng.pick(&glyphs)).collect();
                        text(&mut back, x, y, &s, fg, bg);
                    }
                    2 => {
                        // a lone half, of either side
                        let mut cell = plain_cell(rng.pick(&glyphs), fg, bg);
                        if rng.below(2) == 0 {
                            cell.set_pad(rng.pick(&glyphs));
                        }
                        put(&mut back, x, y, cell);
                    }
                    _ => {
                        let area =
                            Rect::new(x, y, 1 + rng.below(9) as i32, 2 + rng.below(4) as i32);
                        back.move_rows(area, if rng.below(2) == 0 { 1 } else { -1 });
                    }
                }
            }
            screen.feed(frame(&mut r, &mut back).as_bytes());
            let mut copy = CellBuffer::new(w, h);
            copy.cells_mut().copy_from_slice(back.cells());
            let mut full = TerminalScreen::new(w, h);
            full.feed(frame(&mut renderer(w, h), &mut copy).as_bytes());
            let (got, want) = (looks(&screen), looks(&full));
            if let Some(i) = (0..got.len()).find(|&i| got[i] != want[i]) {
                let (x, y) = (i as i32 % w, i as i32 / w);
                panic!(
                    "round {round} frame {n}: ({x},{y}) shows {:?}, redrawn {:?}",
                    got[i], want[i]
                );
            }
        }
    }
}

#[test]
fn half_a_wide_character_takes_its_own_column() {
    for wide in ['中', '😀'] {
        let mut back = CellBuffer::new(4, 2);
        text(&mut back, 0, 0, "abcd", NONE, NONE);
        text(&mut back, 0, 1, &format!("{wide}{wide}"), NONE, NONE);
        // column 1 alone moves up: a right half without its left, then a left half without
        // its right
        back.move_rows(Rect::new(1, 0, 1, 2), 1);
        back.move_rows(Rect::new(2, 0, 1, 2), 1);
        let drawn = frame(&mut renderer(4, 2), &mut back);
        let mut screen = TerminalScreen::new(4, 2);
        screen.feed(drawn.as_bytes());
        let row: String = (0..4).map(|x| screen.get(x, 0).ch).collect();
        assert_eq!(row, "a ?d", "{wide}: {drawn:?}");
        // the blank goes out in its place, not jumped over and come back to
        assert!(drawn.contains("a ?"), "{drawn:?}");
        let mut lines = Vec::new();
        write_lines(&back, &mut lines, false);
        assert!(String::from_utf8(lines).expect("UTF-8").starts_with("a ?d\n"), "{wide}");
    }
}

#[test]
fn an_emoji_changed_beside_anothers_right_half_is_sent_again() {
    let mut back = CellBuffer::new(4, 1);
    let mut r = renderer(4, 1);
    let mut screen = TerminalScreen::new(4, 1);
    let mut pad = Cell::pad(NONE, NONE);
    pad.set_pad('中');
    put(&mut back, 1, 0, pad);
    // the same upper half in UTF-16, which alone counts as the same cell
    for emoji in ['😀', '😁'] {
        put(&mut back, 0, 0, plain_cell(emoji, NONE, NONE));
        screen.feed(frame(&mut r, &mut back).as_bytes());
        assert_eq!(screen.get(0, 0).ch, emoji);
    }
}

#[test]
fn a_big_frame_with_little_changed_is_remembered_whole() {
    let (w, h) = (600, 60);
    let mut back = CellBuffer::new(w, h);
    let mut renderer = Renderer::new(w, h);
    let mut out = Vec::new();
    renderer.render(&mut back, &mut out, false);
    for frame in 0..50 {
        // runs at both ends of a row, long and short, and more of them than damage holds
        for n in 0..300 {
            let (x, y) = ((n * 37 + frame * 11) % w, (n * 13 + frame) % h);
            back.write_text(x, y, &"x".repeat(1 + (n % 7) as usize), TextStyle::default());
            back.write_text(w - 1 - n % 3, y, "y", TextStyle::default());
        }
        renderer.render(&mut back, &mut out, false);
        assert!(back.cells() == &renderer.prev[..], "frame {frame}");
        back.clear();
    }
}

#[test]
fn a_frame_taken_back_leaves_what_was_there_to_compare_with_again_and_again() {
    let mut r = renderer(6, 1);
    let mut b = CellBuffer::new(6, 1);
    text(&mut b, 0, 0, "first", NONE, NONE);
    frame(&mut r, &mut b);
    let mut sent = Vec::new();
    for word in ["fresh", "frost", "fires"] {
        r.undo();
        r.hold();
        text(&mut b, 0, 0, word, NONE, NONE);
        sent.push(frame(&mut r, &mut b));
    }
    // none of them was sent: each is told apart from "first" alone
    let mut alone = renderer(6, 1);
    let mut c = CellBuffer::new(6, 1);
    text(&mut c, 0, 0, "first", NONE, NONE);
    frame(&mut alone, &mut c);
    text(&mut c, 0, 0, "fires", NONE, NONE);
    assert_eq!(sent[2], frame(&mut alone, &mut c));
}

#[test]
fn a_frame_taken_back_takes_its_underline_colours_back() {
    let mut r = renderer(6, 1);
    let mut b = CellBuffer::new(6, 1);
    fill(&mut b, 0, 0, 6, 1, plain_cell('a', NONE, NONE).styled(Style::UNDERLINE));
    b.set_underline(Rect::new(0, 0, 6, 1), ink(3));
    frame(&mut r, &mut b);
    r.hold();
    b.set_underline(Rect::new(0, 0, 6, 1), ink(4));
    let lost = frame(&mut r, &mut b);
    assert!(lost.contains("58;5;4maaaaaa"), "{lost:?}");
    r.undo();
    assert_eq!(frame(&mut r, &mut b), lost);
    r.undo();
    // nothing to send: the terminal still shows the first colour
    b.set_underline(Rect::new(0, 0, 6, 1), ink(3));
    assert_eq!(frame(&mut r, &mut b), "");
}

#[test]
fn a_repaint_taken_back_is_made_again_with_its_clear() {
    let mut r = renderer(6, 1);
    let mut b = CellBuffer::new(6, 1);
    text(&mut b, 0, 0, "first", NONE, NONE);
    frame(&mut r, &mut b);
    r.hold();
    r.request_clear();
    let lost = frame(&mut r, &mut b);
    assert!(lost.contains("\x1b[2J") && !r.clear_pending());
    r.undo();
    assert_eq!(frame(&mut r, &mut b), lost);
}

#[test]
fn content_taken_over_after_a_frame_was_taken_back_is_what_is_held() {
    let mut r = renderer(6, 1);
    let mut b = CellBuffer::new(6, 1);
    frame(&mut r, &mut b);
    r.hold();
    text(&mut b, 0, 0, "lost", NONE, NONE);
    frame(&mut r, &mut b);
    r.undo();
    let mut shown = CellBuffer::new(6, 1);
    text(&mut shown, 0, 0, "shown", NONE, NONE);
    r.adopt_prev(&shown);
    r.hold();
    frame(&mut r, &mut b);
    r.undo();
    // compared with "shown" again, not with what was held before it
    assert_eq!(frame(&mut r, &mut shown), "");
}

#[test]
#[should_panic(expected = "past the right edge")]
fn the_test_screen_excuses_late_frames_until_one_for_its_size_has_arrived() {
    let mut screen = TerminalScreen::new(4, 2);
    screen.resize(3, 2);
    let late = "\x1b[?2026h\x1b[1;3H你\x1b[?2026l".as_bytes();
    screen.feed(late);
    screen.feed(late);
    screen.feed("\x1b[?2026h\x1b[2J\x1b[1;1H你\x1b[?2026l".as_bytes());
    screen.feed(late);
}

/// Where each cell of the screen leads, as the address was sent.
fn links(screen: &TerminalScreen, y: i32) -> Vec<Option<&str>> {
    (0..screen.width()).map(|x| screen.link(x, y).map(|link| link.1)).collect()
}

/// Draws `b` and feeds the terminal; no link may be left open after a frame.
fn draw(r: &mut Renderer, screen: &mut TerminalScreen, b: &mut CellBuffer) -> String {
    let sent = frame(r, b);
    screen.feed(sent.as_bytes());
    assert!(!screen.link_open(), "a link left open: {sent:?}");
    shows(screen, b, "after a frame");
    sent
}

fn terminal(w: i32, h: i32) -> (Renderer, TerminalScreen, CellBuffer) {
    (renderer(w, h), TerminalScreen::new(w, h), CellBuffer::new(w, h))
}

const A: &str = "https://a.example/x?y=1;z=%20";

#[test]
fn a_link_goes_out_as_osc_8_around_its_cells() {
    let (mut r, mut screen, mut b) = terminal(10, 2);
    text(&mut b, 0, 0, "see here now", NONE, NONE);
    b.set_link(Rect::new(4, 0, 4, 1), A);
    let sent = draw(&mut r, &mut screen, &mut b);
    assert!(sent.contains("\x1b]8;id=qx"), "{sent:?}");
    let a = Some(A);
    assert_eq!(links(&screen, 0), [None, None, None, None, a, a, a, a, None, None]);
    assert_eq!(links(&screen, 1), [None; 10]);
}

#[test]
fn one_address_is_one_link_over_several_rows_and_frames() {
    let (mut r, mut screen, mut b) = terminal(10, 3);
    text(&mut b, 6, 0, "long", NONE, NONE);
    text(&mut b, 0, 1, "link", NONE, NONE);
    b.set_link(Rect::new(6, 0, 4, 1), A);
    b.set_link(Rect::new(0, 1, 4, 1), A);
    draw(&mut r, &mut screen, &mut b);
    let id = screen.link(6, 0).unwrap().0.to_owned();
    assert_eq!(screen.link(0, 1).unwrap().0, id);
    text(&mut b, 0, 2, "more", NONE, NONE);
    b.set_link(Rect::new(0, 2, 4, 1), A);
    draw(&mut r, &mut screen, &mut b);
    assert_eq!(screen.link(3, 2).unwrap(), (id.as_str(), A));
}

#[test]
fn a_quiet_frame_sends_nothing_and_a_new_address_under_the_same_text_is_sent() {
    let (mut r, mut screen, mut b) = terminal(10, 1);
    let paint = |b: &mut CellBuffer, address: &str| {
        b.clear();
        text(b, 0, 0, "here", NONE, NONE);
        b.set_link(Rect::new(0, 0, 4, 1), address);
    };
    paint(&mut b, A);
    draw(&mut r, &mut screen, &mut b);
    paint(&mut b, A);
    assert_eq!(draw(&mut r, &mut screen, &mut b), "");
    paint(&mut b, "https://b.example");
    let sent = draw(&mut r, &mut screen, &mut b);
    assert!(sent.contains("https://b.example") && sent.contains("here"), "{sent:?}");
    assert_eq!(screen.link(0, 0).unwrap().1, "https://b.example");
    // and taken away again
    paint(&mut b, "");
    let sent = draw(&mut r, &mut screen, &mut b);
    assert!(sent.contains("here") && !sent.contains("]8;"), "{sent:?}");
    assert_eq!(links(&screen, 0), [None; 10]);
}

#[test]
fn a_quiet_frame_right_after_the_links_were_swept_sends_nothing() {
    let (mut r, mut screen, mut b) = terminal(20, 2);
    let paint = |b: &mut CellBuffer, other: &str| {
        b.clear();
        text(b, 0, 0, "stays", NONE, NONE);
        b.set_link(Rect::new(0, 0, 5, 1), A);
        b.set_link(Rect::new(0, 1, 5, 1), other);
    };
    for n in 0..40 {
        b.lines.links.set_room(60);
        paint(&mut b, &format!("https://passing.example/{n}"));
        draw(&mut r, &mut screen, &mut b);
        paint(&mut b, &format!("https://passing.example/{n}"));
        assert_eq!(draw(&mut r, &mut screen, &mut b), "", "frame {n}");
    }
    assert!(b.lines.links.len() < 8, "{}", b.lines.links.len());
    assert_eq!(screen.link(0, 0).unwrap().1, A);
}

#[test]
fn a_wide_character_leads_where_its_left_half_does() {
    let (mut r, mut screen, mut b) = terminal(8, 2);
    text(&mut b, 0, 0, "日本", NONE, NONE);
    text(&mut b, 0, 1, "日本", NONE, NONE);
    // one half each: the left ones, then the right ones
    b.set_link(Rect::new(0, 0, 1, 1), A);
    b.set_link(Rect::new(1, 1, 1, 1), A);
    draw(&mut r, &mut screen, &mut b);
    assert_eq!(links(&screen, 0)[..3], [Some(A), Some(A), None]);
    assert_eq!(links(&screen, 1), [None; 8]);
}

#[test]
fn an_address_cannot_break_out_of_its_escape_code() {
    let (mut r, mut screen, mut b) = terminal(10, 1);
    text(&mut b, 0, 0, "abc", NONE, NONE);
    for bad in ["x\x1b\\\x1b]0;title\x07", "x\x07", "x\nrm", "x\u{9c}", "x\u{7f}"] {
        b.set_link(Rect::new(0, 0, 3, 1), bad);
        let sent = draw(&mut r, &mut screen, &mut b);
        assert!(!sent.contains("]8;") && !sent.contains("title"), "{bad:?}: {sent:?}");
    }
    // one byte of this letter is 0x9C, which ends the code for some terminals
    b.set_link(Rect::new(0, 0, 3, 1), "https://x.example/Ü €");
    let sent = draw(&mut r, &mut screen, &mut b);
    assert_eq!(screen.link(0, 0).unwrap().1, "https://x.example/%C3%9C %E2%82%AC");
    assert!(sent.bytes().all(|byte| byte < 127), "{sent:?}");
    assert_eq!(b.link(0, 0), Some("https://x.example/Ü €"));
}

#[test]
fn a_blank_that_leads_somewhere_is_neither_erased_nor_left_out() {
    let paint = |b: &mut CellBuffer| {
        text(b, 0, 0, "x", NONE, NONE);
        b.set_link(Rect::new(1, 0, 6, 1), A);
        b.set_link(Rect::new(0, 1, 2, 1), A);
    };
    let (mut r, mut screen, mut b) = terminal(20, 2);
    paint(&mut b);
    draw(&mut r, &mut screen, &mut b);
    assert_eq!(links(&screen, 0)[..8], [&[None][..], &[Some(A); 6], &[None]].concat()[..]);
    assert_eq!(links(&screen, 1)[..3], [Some(A), Some(A), None]);
    // inline, where a blank at a row's end is otherwise not written at all
    let (mut r, mut b) = (renderer(20, 2), CellBuffer::new(20, 2));
    r.relative_rows = true;
    paint(&mut b);
    let sent = frame(&mut r, &mut b);
    assert!(sent.contains("      \x1b]8;;\x1b\\"), "{sent:?}");
    assert!(sent.contains("\x1b\\  \x1b]8;;"), "{sent:?}");
    let mut b = CellBuffer::new(20, 1);
    b.set_link(Rect::new(0, 0, 3, 1), A);
    let mut out = Vec::new();
    write_lines(&b, &mut out, true);
    let line = String::from_utf8(out).unwrap();
    assert!(line.starts_with("\x1b]8;id=qx") && line.ends_with("   \x1b]8;;\x1b\\\n"), "{line:?}");
    let mut out = Vec::new();
    write_lines(&b, &mut out, false);
    assert_eq!(out, b"\n");
}

#[test]
fn a_repeated_cell_ends_where_the_link_changes() {
    let (mut r, mut screen, mut b) = terminal(40, 1);
    r.use_rep = true;
    fill(&mut b, 0, 0, 40, 1, plain_cell('-', NONE, NONE));
    b.set_link(Rect::new(0, 0, 20, 1), A);
    b.set_link(Rect::new(20, 0, 10, 1), "https://b.example");
    b.set_underline(Rect::new(15, 0, 10, 1), ink(3));
    let sent = draw(&mut r, &mut screen, &mut b);
    assert!(has_csi(&sent, 'b'), "{sent:?}");
    let want: Vec<_> = (0..40).map(|x| b.link(x, 0)).collect();
    assert_eq!(links(&screen, 0), want);
}

#[test]
fn links_stay_with_their_cells_when_rows_move() {
    let (mut r, mut screen, mut b) = terminal(10, 6);
    for y in 0..6 {
        text(&mut b, 0, y, &format!("row {y}"), NONE, NONE);
    }
    b.set_link(Rect::new(0, 3, 5, 1), A);
    draw(&mut r, &mut screen, &mut b);
    let area = Rect::new(0, 0, 10, 6);
    b.move_rows(area, 2);
    r.scroll_hint(area, 2);
    fill(&mut b, 0, 4, 10, 2, Cell::EMPTY);
    draw(&mut r, &mut screen, &mut b);
    assert_eq!(links(&screen, 1)[..6], [&[Some(A); 5][..], &[None]].concat()[..]);
    assert_eq!(links(&screen, 3), [None; 10]);
}

#[test]
fn a_buffer_copied_or_laid_over_another_brings_its_links_along() {
    let (mut under, mut over) = (CellBuffer::new(8, 3), CellBuffer::new(8, 3));
    under.set_link(Rect::new(0, 0, 8, 3), A);
    text(&mut over, 2, 1, "box", NONE, NONE);
    over.set_link(Rect::new(2, 1, 2, 1), "https://b.example");
    under.blit_from(&over, Rect::new(2, 1, 4, 1));
    let row: Vec<_> = (0..8).map(|x| under.link(x, 1)).collect();
    let (a, b) = (Some(A), Some("https://b.example"));
    assert_eq!(row, [a, a, b, b, None, None, a, a]);
    let mut copy = CellBuffer::new(8, 3);
    copy.copy_row(&under, 1);
    assert_eq!((copy.link(2, 1), copy.link(0, 1), copy.link(0, 0)), (b, a, None));
}

#[test]
fn set_link_is_cut_to_the_clip_and_a_fill_takes_it_away() {
    let mut b = CellBuffer::new(8, 3);
    b.set_clip(Rect::new(2, 1, 3, 1));
    b.set_link(Rect::new(-4, 0, 20, 9), A);
    b.reset_clip();
    let linked = |b: &CellBuffer| {
        let all = (0..3).flat_map(|y| (0..8).map(move |x| (x, y)));
        all.filter(|&(x, y)| b.link(x, y).is_some()).collect::<Vec<_>>()
    };
    assert_eq!(linked(&b), [(2, 1), (3, 1), (4, 1)]);
    fill(&mut b, 3, 0, 1, 3, Cell::EMPTY);
    assert_eq!(linked(&b), [(2, 1), (4, 1)]);
    // the underline's colour comes and goes without touching the link
    b.set_underline(Rect::new(0, 1, 8, 1), ink(3));
    assert_eq!((linked(&b), b.underline(2, 1)), (vec![(2, 1), (4, 1)], ink(3)));
    b.set_underline(Rect::new(0, 1, 8, 1), NONE);
    assert_eq!((linked(&b), b.underline(2, 1)), (vec![(2, 1), (4, 1)], NONE));
}

#[test]
fn every_frame_of_a_changing_screen_leads_where_the_buffer_says() {
    let addresses = [A, "https://b.example", "file:///c", ""];
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut leading = 0;
    for round in 0..300 {
        // every tenth big enough to be written on several threads
        let (w, h) = if round % 10 == 0 { (200, 80) } else { (24, 6) };
        let (mut r, mut screen, mut b) = terminal(w, h);
        r.use_rep = round % 3 == 0;
        for n in 0..8 {
            for _ in 0..1 + rng.below(12) {
                let x = rng.below(w as u32) as i32;
                let y = rng.below(h as u32) as i32;
                let area = Rect::new(x, y, 1 + rng.below(20) as i32, 1 + rng.below(3) as i32);
                match rng.below(8) {
                    0..3 => b.set_link(area, rng.pick(&addresses)),
                    3 => b.set_underline(area, rng.pick(&[NONE, ink(1)])),
                    4 => {
                        text(&mut b, x, y, rng.pick(&["ab", "日本", "   ", "x"]), NONE, NONE);
                    }
                    5 => b.fill_rect(area, plain_cell(rng.pick(&[' ', '-']), NONE, NONE)),
                    6 => {
                        let area = Rect::new(0, 0, w, h);
                        b.move_rows(area, 1);
                        r.scroll_hint(area, 1);
                    }
                    _ => b.set_link(Rect::new(x, y, w, 1), rng.pick(&addresses)),
                }
            }
            draw(&mut r, &mut screen, &mut b);
            for y in 0..h {
                for x in 0..w {
                    // a right half leads where its character does
                    let row = &b.cells()[(y * w) as usize..][..w as usize];
                    let pad = row[x as usize].is_pad() && x > 0 && is_wide(&row[x as usize - 1]);
                    let want = b.link(if pad { x - 1 } else { x }, y);
                    let shown = screen.link(x, y).map(|link| link.1);
                    assert_eq!(shown, want, "round {round} frame {n}: ({x},{y})");
                    leading += usize::from(want.is_some());
                }
            }
        }
    }
    assert!(leading > 10_000, "{leading}");
}

/// What stands on row 0: a column's whole text, nothing for the right half of a wide one.
fn read(screen: &TerminalScreen) -> String {
    (0..screen.width())
        .map(|x| screen.get(x, 0))
        .filter(|cell| !cell.pad)
        .map(|cell| cell.cluster.map_or_else(|| cell.ch.to_string(), str::to_owned))
        .collect()
}

const PEOPLE: [&str; 6] =
    ["👨\u{200D}👩\u{200D}👧", "🏳\u{FE0F}\u{200D}🌈", "👍🏽", "❤\u{FE0F}", "🇩🇪", "e\u{301}"];

#[test]
fn a_terminal_that_joins_shows_each_whole_character_and_a_changed_one_is_sent() {
    let mut back = CellBuffer::new(12, 1);
    let mut r = renderer(12, 1);
    let mut screen = TerminalScreen::new(12, 1);
    for who in PEOPLE.iter().chain(&["e\u{300}", "e", "👍", "👍🏽"]) {
        back.clear();
        text(&mut back, 0, 0, &format!("a{who}b"), NONE, NONE);
        screen.feed(frame(&mut r, &mut back).as_bytes());
        shows(&screen, &back, who);
        assert_eq!(read(&screen).trim_end(), format!("a{who}b"));
    }
    assert_eq!(frame(&mut r, &mut back), "");
}

#[test]
fn a_terminal_that_joins_nothing_shows_the_first_part_and_the_row_does_not_shift() {
    for who in PEOPLE {
        let mut back = CellBuffer::new(14, 1);
        let mut r = renderer(14, 1);
        let mut screen = TerminalScreen::new(14, 1);
        screen.apart = true;
        text(&mut back, 0, 0, "0123456789", NONE, NONE);
        screen.feed(frame(&mut r, &mut back).as_bytes());
        back.clear();
        text(&mut back, 0, 0, &format!("a{who}bcdefg"), NONE, NONE);
        screen.feed(frame(&mut r, &mut back).as_bytes());
        let width = width::of_text(who);
        assert_eq!(screen.get(1, 0).ch, who.chars().next().unwrap(), "{who:?}");
        for (i, c) in "bcdefg".chars().enumerate() {
            assert_eq!(screen.get(1 + width + i as i32, 0).ch, c, "{who:?}");
        }
        assert_eq!(screen.get(1 + width + 6, 0).ch, ' ', "{who:?}");
        // and blanked again, nothing of the spill is left
        back.clear();
        screen.feed(frame(&mut r, &mut back).as_bytes());
        assert_eq!(read(&screen).trim(), "", "{who:?}");
    }
}

#[test]
fn a_tinted_row_keeps_its_ground_behind_a_character_that_spills_to_the_edge() {
    for (bce, apart) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut back = CellBuffer::new(16, 1);
        let mut r = renderer(16, 1);
        r.erase_with_background = bce;
        let mut screen = TerminalScreen::new(16, 1);
        screen.apart = apart;
        // the change ends at column 12, and the parts of the family reach to the edge
        for who in [PEOPLE[0], "👨\u{200D}👩\u{200D}👦"] {
            fill(&mut back, 0, 0, 16, 1, plain_cell(' ', NONE, TINT));
            text(&mut back, 10, 0, who, ink(7), TINT);
            screen.feed(frame(&mut r, &mut back).as_bytes());
            for x in (0..16).filter(|x| !(10..12).contains(x)) {
                let cell = screen.get(x, 0);
                assert_eq!((cell.ch, cell.bg), (' ', TINT), "bce {bce}, apart {apart}, {x}");
            }
        }
    }
}

#[test]
fn a_change_beside_whole_characters_and_a_scroll_keep_them_whole() {
    let mut back = CellBuffer::new(12, 4);
    let mut r = renderer(12, 4);
    let mut screen = TerminalScreen::new(12, 4);
    for step in 0..30 {
        back.clear();
        for y in 0..4 {
            let who = PEOPLE[((y + step) % PEOPLE.len() as i32) as usize];
            text(&mut back, step % 5, y, &format!("{who}{who}x"), NONE, NONE);
        }
        // over half of one
        text(&mut back, step % 7, step % 4, "y", NONE, NONE);
        if step % 3 == 0 {
            r.scroll_hint(Rect::new(0, 0, 12, 4), 1);
        }
        screen.feed(frame(&mut r, &mut back).as_bytes());
        shows(&screen, &back, &format!("step {step}"));
    }
}

#[test]
fn room_for_a_character_in_the_last_column_is_erased_where_that_keeps_the_ground() {
    let heart = "❤\u{FE0F}";
    for (bce, bg) in [(true, NONE), (true, TINT), (false, NONE), (false, TINT)] {
        for x in [3, 6] {
            let mut back = CellBuffer::new(8, 1);
            let mut r = renderer(8, 1);
            r.erase_with_background = bce;
            let mut screen = TerminalScreen::new(8, 1);
            text(&mut back, x, 0, "ab", ink(7), bg);
            screen.feed(frame(&mut r, &mut back).as_bytes());
            text(&mut back, x, 0, heart, ink(7), bg);
            let sent = frame(&mut r, &mut back);
            screen.feed(sent.as_bytes());

            let erased = x == 6 && (bce || bg == NONE);
            assert_eq!(sent.contains("\x1b[2X"), erased, "{bce} {bg:?} {x}: {sent:?}");
            assert_eq!(sent.contains(&format!("  \x1b[1;{}H", x + 1)), !erased, "{x}: {sent:?}");
            let cell = screen.get(x, 0);
            assert_eq!((cell.cluster, cell.bg), (Some(heart), bg), "{bce} {bg:?} {x}");
            assert_eq!(screen.get(x + 1, 0).bg, bg, "{bce} {bg:?} {x}");
        }
    }
}
