//! Boxes drawn with line characters, a title set into the top edge.

use super::chars::one_line;
use super::{Cell, CellBuffer, TextStyle, width};
use crate::{Color, Rect};

/// The characters a box is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxStyle {
    pub horizontal: char,
    pub vertical: char,
    pub top_left: char,
    pub top_right: char,
    pub bottom_left: char,
    pub bottom_right: char,
}

impl BoxStyle {
    pub const SINGLE: Self = Self::new(['─', '│', '┌', '┐', '└', '┘']);
    pub const DOUBLE: Self = Self::new(['═', '║', '╔', '╗', '╚', '╝']);
    pub const ROUNDED: Self = Self::new(['─', '│', '╭', '╮', '╰', '╯']);
    pub const HEAVY: Self = Self::new(['━', '┃', '┏', '┓', '┗', '┛']);

    const fn new(c: [char; 6]) -> Self {
        Self {
            horizontal: c[0],
            vertical: c[1],
            top_left: c[2],
            top_right: c[3],
            bottom_left: c[4],
            bottom_right: c[5],
        }
    }
}

/// The column of a box its title has the first character in.
pub(crate) const TITLE: i32 = 3;

/// Draws the edge of `rect`, in the buffer and its clip; a rect narrower or lower than two
/// cells has none. The title is left out when the edge is too short for it; one without a
/// colour of its own takes the edge's. Answers whether there is a title.
pub fn draw(
    buf: &mut CellBuffer,
    rect: Rect,
    style: &BoxStyle,
    fg: Color,
    title: Option<(&str, TextStyle)>,
) -> bool {
    let Rect { x, y, w, h } = rect;
    if w < 2 || h < 2 {
        return false;
    }
    let (right, bottom) = (x.saturating_add(w - 1), y.saturating_add(h - 1));
    // as fills, which clear the other half of a wide character cut by the edge
    let mut edge = |area, ch| buf.fill_rect(area, Cell::new(ch, fg, Color::DEFAULT));
    edge(Rect::new(x, y, w, 1), style.horizontal);
    edge(Rect::new(x, bottom, w, 1), style.horizontal);
    edge(Rect::new(x, y, 1, h), style.vertical);
    edge(Rect::new(right, y, 1, h), style.vertical);
    edge(Rect::new(x, y, 1, 1), style.top_left);
    edge(Rect::new(right, y, 1, 1), style.top_right);
    edge(Rect::new(x, bottom, 1, 1), style.bottom_left);
    edge(Rect::new(right, bottom, 1, 1), style.bottom_right);

    if let Some((title, mut look)) = title
        && !title.is_empty()
        && w.saturating_sub(4) > width::of_text(title)
    {
        if look.fg.is_default() {
            look.fg = fg;
        }
        let edge = Rect::new(x, y, w, 1);
        padded(&one_line(title), |text| {
            buf.write_text_clipped(edge, x.saturating_add(TITLE - 1), y, text, look)
        });
        return true;
    }
    false
}

/// Gives `write` the text between two blanks, as one string: a mark at its start joins the
/// blank. Titles are short, and one drawn every frame must not allocate.
fn padded(text: &str, write: impl FnOnce(&str) -> i32) {
    let mut short = [b' '; 256];
    if let Some(room) = short.get_mut(1..text.len() + 1) {
        room.copy_from_slice(text.as_bytes());
        if let Some(Ok(padded)) = short.get(..text.len() + 2).map(std::str::from_utf8) {
            write(padded);
            return;
        }
    }
    write(&format!(" {text} "));
}

#[cfg(test)]
mod tests {
    use super::*;

    const FG: Color = Color::palette(7);

    fn ch(buf: &CellBuffer, x: i32, y: i32) -> char {
        buf.get(x, y).expect("a cell").ch()
    }

    #[test]
    fn single_style_draws_edges_and_corners() {
        let mut buf = CellBuffer::new(12, 6);
        draw(&mut buf, Rect::new(1, 1, 8, 4), &BoxStyle::SINGLE, FG, None);
        assert_eq!([ch(&buf, 1, 1), ch(&buf, 8, 1)], ['┌', '┐']);
        assert_eq!([ch(&buf, 1, 4), ch(&buf, 8, 4)], ['└', '┘']);
        assert_eq!([ch(&buf, 4, 1), ch(&buf, 1, 2), ch(&buf, 4, 2)], ['─', '│', ' ']);
    }

    #[test]
    fn a_title_is_set_into_the_top_edge() {
        let mut buf = CellBuffer::new(20, 6);
        let look = TextStyle { fg: Color::palette(9), ..TextStyle::default() };
        draw(&mut buf, Rect::new(0, 0, 16, 4), &BoxStyle::SINGLE, FG, Some(("HI", look)));
        assert_eq!([ch(&buf, 2, 0), ch(&buf, 3, 0), ch(&buf, 4, 0)], [' ', 'H', 'I']);
        assert_eq!(buf.get(3, 0).expect("a cell").fg, Color::palette(9));
    }

    #[test]
    fn a_title_without_a_colour_takes_the_edges() {
        let mut buf = CellBuffer::new(12, 3);
        let title = Some(("HI", TextStyle::default()));
        draw(&mut buf, Rect::new(0, 0, 12, 3), &BoxStyle::SINGLE, FG, title);
        assert_eq!(buf.get(3, 0).expect("a cell").fg, FG);
    }

    #[test]
    fn a_tab_is_one_blank_of_a_title() {
        let mut buf = CellBuffer::new(12, 3);
        let title = Some(("\ta", TextStyle::default()));
        draw(&mut buf, Rect::new(0, 0, 8, 3), &BoxStyle::SINGLE, FG, title);
        assert_eq!([ch(&buf, 3, 0), ch(&buf, 4, 0), ch(&buf, 7, 0)], [' ', 'a', '┐']);
    }

    #[test]
    fn all_styles_have_their_corners() {
        for style in [BoxStyle::SINGLE, BoxStyle::DOUBLE, BoxStyle::ROUNDED, BoxStyle::HEAVY] {
            let corners = [style.top_left, style.top_right, style.bottom_left, style.bottom_right];
            assert!(!corners.contains(&'\0'));
        }
    }

    #[test]
    fn a_wide_title_that_would_cover_the_corner_is_left_out() {
        let mut buf = CellBuffer::new(20, 4);
        let title = Some(("日本語", TextStyle::default()));
        draw(&mut buf, Rect::new(0, 0, 8, 3), &BoxStyle::SINGLE, FG, title);
        assert_eq!([ch(&buf, 3, 0), ch(&buf, 7, 0)], ['─', '┐']);
    }

    #[test]
    fn a_wide_character_the_edge_cuts_is_cleared_whole() {
        let mut buf = CellBuffer::new(10, 3);
        buf.write_text(0, 1, "你好世界啊", TextStyle::default());
        // its edges fall on the right half of 你 and the left half of 世
        draw(&mut buf, Rect::new(1, 0, 4, 3), &BoxStyle::SINGLE, FG, None);
        let row: String = (0..10).map(|x| ch(&buf, x, 1)).collect();
        // 好 stands whole inside the box
        assert_eq!(row, " │好 │ 界 啊 ");
        assert!(!buf.get(5, 1).expect("a cell").is_pad());

        // the clip's edge between a box edge and the half outside it
        let mut buf = CellBuffer::new(6, 3);
        buf.write_text(0, 1, "你好", TextStyle::default());
        buf.set_clip(Rect::new(1, 0, 5, 3));
        draw(&mut buf, Rect::new(1, 0, 4, 3), &BoxStyle::SINGLE, FG, None);
        assert_eq!([ch(&buf, 0, 1), ch(&buf, 1, 1)], [' ', '│']);
    }

    #[test]
    fn too_small_draws_nothing() {
        let mut buf = CellBuffer::new(6, 6);
        draw(&mut buf, Rect::new(0, 0, 1, 6), &BoxStyle::SINGLE, FG, None);
        draw(&mut buf, Rect::new(0, 0, 6, 1), &BoxStyle::SINGLE, FG, None);
        assert!(buf.cells().iter().all(|c| *c == Cell::EMPTY));
    }

    #[test]
    fn past_the_edge_is_cut() {
        let mut buf = CellBuffer::new(6, 4);
        draw(&mut buf, Rect::new(3, 2, 10, 10), &BoxStyle::DOUBLE, FG, None);
        assert_eq!([ch(&buf, 3, 2), ch(&buf, 5, 2), ch(&buf, 3, 3)], ['╔', '═', '║']);
    }
}
