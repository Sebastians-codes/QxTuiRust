//! A fraction as a horizontal bar: progress, use of something.

use super::{CellBuffer, TextStyle};
use crate::{Color, Rect};

/// How a bar is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub fg: Color,
    pub empty_fg: Color,
    pub fill: char,
    pub empty: char,
}

impl Default for Bar {
    fn default() -> Self {
        Self { fg: Color::DEFAULT, empty_fg: Color::palette(236), fill: '█', empty: '░' }
    }
}

impl Bar {
    /// Draws `width` cells from (x, y), `fraction` of them filled (0 to 1, else the nearer).
    pub fn draw(
        &self,
        buf: &mut CellBuffer,
        clip: Rect,
        x: i32,
        y: i32,
        width: i32,
        fraction: f64,
    ) {
        if width <= 0 {
            return;
        }
        let filled = ((fraction * f64::from(width)) as i32).clamp(0, width);
        // only the cells on screen, however long the bar
        let left = i64::from(clip.x.max(0));
        let right = i64::from(clip.right().min(buf.width()));
        // and a few before it: a wide character or a tab reaches into it from there
        let from = (left - i64::from(x) - 8).max(0);
        let to = (right - i64::from(x)).min(i64::from(width));
        if from >= to {
            // the row still counts as painted
            buf.write_text_clipped(clip, x, y, "", TextStyle::default());
        }
        for i in from..to {
            let (ch, fg) = if i < i64::from(filled) {
                (self.fill, self.fg)
            } else {
                (self.empty, self.empty_fg)
            };
            let style = TextStyle { fg, ..TextStyle::default() };
            let at = (i64::from(x) + i) as i32;
            buf.write_text_clipped(clip, at, y, ch.encode_utf8(&mut [0; 4]), style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(fraction: f64) -> String {
        let mut buf = CellBuffer::new(10, 1);
        Bar::default().draw(&mut buf, Rect::new(0, 0, 40, 10), 0, 0, 10, fraction);
        buf.cells().iter().map(super::super::Cell::ch).collect()
    }

    #[test]
    fn the_fraction_is_filled() {
        assert_eq!(drawn(0.5), "█████░░░░░");
    }

    #[test]
    fn the_fraction_is_held_between_none_and_all() {
        assert_eq!(drawn(5.0), "██████████");
        assert_eq!(drawn(-1.0), "░░░░░░░░░░");
    }

    #[test]
    fn a_width_below_nothing_paints_nothing() {
        let mut buf = CellBuffer::new(4, 1);
        buf.clear_dirty();
        Bar::default().draw(&mut buf, Rect::new(0, 0, 4, 1), 0, 0, -5, 0.5);
        assert_eq!(buf.row_dirty(), [false]);
    }
}
