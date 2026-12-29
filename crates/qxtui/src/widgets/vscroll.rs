//! The scrollbar of anything that scrolls itself: where its thumb stands, what a press and a
//! drag on it come to, and the drawing of it.
//!
//! A press on the thumb holds it where it landed, one on the track beside it jumps there, and a
//! drag moves the view one for one, by the pixel where the terminal says pixels.

use crate::core::canvas::{Canvas, Part, PartState};
use crate::core::theme::ScrollbarStyle;
use crate::render::TextStyle;
use crate::{Color, Rect};

/// The rows a scrolling view and its content come to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scroll {
    /// The first row shown.
    pub offset: i32,
    /// The rows shown.
    pub visible: i32,
    /// The rows there are.
    pub total: i32,
}

/// What a press on the scrollbar holds the thumb by: rows from its top, and pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grab {
    pub rows: i32,
    pub pixels: i32,
}

/// A pointer's row, and its pixel where the terminal says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub y: i32,
    pub pixel: Option<i32>,
}

/// The column a scrollbar runs down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    pub top: i32,
    pub height: i32,
}

fn to_i32(n: i64) -> i32 {
    i32::try_from(n).unwrap_or(if n < 0 { i32::MIN } else { i32::MAX })
}

impl Track {
    /// The thumb's top row and its height.
    pub fn thumb(self, view: Scroll) -> (i32, i32) {
        let Scroll { offset, visible, total } = view;
        if total <= visible || self.height <= 0 {
            return (self.top, self.height);
        }
        let height = (i64::from(visible) * i64::from(self.height) / i64::from(total)).max(1);
        let room = i64::from(self.height) - height;
        let top = i64::from(offset) * room / i64::from(total - visible).max(1);
        (self.top.saturating_add(to_i32(top)), to_i32(height))
    }

    /// Where a press holds the thumb: on it where it landed, off it at its middle.
    /// `cell_height` is a cell's pixels, 0 when unknown.
    pub fn grab(self, press: Point, cell_height: i32, view: Scroll) -> Grab {
        let (top, height) = self.thumb(view);
        if press.y >= top && press.y < top.saturating_add(height) {
            let rows = press.y - top;
            let pixels = match press.pixel {
                Some(pixel) if cell_height > 0 => {
                    pixel.saturating_sub(top.saturating_mul(cell_height))
                }
                _ => rows.saturating_mul(cell_height),
            };
            return Grab { rows, pixels };
        }
        Grab { rows: height / 2, pixels: height.saturating_mul(cell_height) / 2 }
    }

    /// The offset a drag, or the press that began it, puts the view at.
    pub fn drag(self, at: Point, cell_height: i32, grab: Grab, view: Scroll) -> i32 {
        let Scroll { visible, total, .. } = view;
        if total <= visible {
            return 0;
        }
        let (_, height) = self.thumb(Scroll { offset: 0, ..view });
        let room = f64::from(self.height) - f64::from(height);
        let fraction = match at.pixel {
            Some(pixel) if cell_height > 0 => {
                let cell = f64::from(cell_height);
                let top = f64::from(pixel) - f64::from(self.top) * cell - f64::from(grab.pixels);
                top / (room * cell).max(1.0)
            }
            _ => (f64::from(at.y) - f64::from(self.top) - f64::from(grab.rows)) / room.max(1.0),
        };
        (fraction.clamp(0.0, 1.0) * f64::from(total - visible)).round_ties_even() as i32
    }
}

/// The scrollbar of the graphical look on a track `height` rows high, for a view that does not
/// show everything. Its thumb is a row high at least.
pub(crate) fn smooth(height: i32, view: Scroll, ground: Color, thumb: Color) -> Part {
    let Scroll { offset, visible, total } = view;
    let track = i64::from(height) * 16;
    let long = (i64::from(visible) * track / i64::from(total.max(1))).clamp(16, track.max(16));
    let room = i64::from(total.saturating_sub(visible)).max(1);
    let from = (i64::from(offset) * (track - long) / room).clamp(0, (track - long).max(0));
    Part::Scrollbar { ground, thumb, from: to_i32(from), to: to_i32(from + long) }
}

/// The braille cell with the quarter rows `from` to `to` set, both sides.
pub(crate) fn braille_band(from: i32, to: i32) -> char {
    const ROWS: [u32; 4] = [0x09, 0x12, 0x24, 0xc0];
    let bits = (from.max(0)..=to.min(3)).fold(0, |bits, row| bits | ROWS[row as usize]);
    char::from_u32(0x2800 + bits).unwrap_or(' ')
}

/// The eighths of a cell filled from its bottom: `▁` for one, up to `▇` for seven.
fn lower_block(eighths: i64) -> char {
    char::from_u32(0x2580 + eighths as u32).unwrap_or(' ')
}

fn put(canvas: &mut Canvas<'_>, x: i32, y: i32, glyph: char, fg: Color, bg: Color) {
    let style = TextStyle { fg, bg, bold: false };
    canvas.text(x, y, glyph.encode_utf8(&mut [0; 4]), style);
}

/// Draws the scrollbar at column `x` as `style` has it: the thumb in `thumb`, the rest of the
/// track in `track`. Nothing when everything fits. `state` is the pointer's on the bar, which
/// only the graphical look shows.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    x: i32,
    bar: Track,
    view: Scroll,
    thumb: Color,
    track: Color,
    style: ScrollbarStyle,
    state: PartState,
) {
    let Scroll { offset, visible, total } = view;
    if total <= visible || bar.height <= 0 || visible <= 0 {
        return;
    }
    // rows off the canvas cost nothing, however long the track
    let bottom = bar.top.saturating_add(bar.height);
    let shown = bar.top.max(0)..bottom.min(canvas.height());
    let (ground, thumb_ground) = match style {
        ScrollbarStyle::Braille => (Color::DEFAULT, Color::DEFAULT),
        ScrollbarStyle::Solid => (track, thumb),
    };
    canvas.part(
        smooth(bar.height, view, ground, thumb_ground),
        Rect::new(x, bar.top, 1, bar.height),
        state,
    );
    match style {
        ScrollbarStyle::Braille => {
            for y in shown.clone() {
                put(canvas, x, y, '│', track, Color::DEFAULT);
            }
            draw_braille_thumb(canvas, x, bar, view, thumb, shown.end);
        }
        ScrollbarStyle::Solid => {
            let track8 = i64::from(bar.height) * 8;
            let len8 = (i64::from(visible) * track8 / i64::from(total)).clamp(8, track8);
            let top8 = (f64::from(offset) * (track8 - len8) as f64
                / f64::from((total - visible).max(1)))
            .round_ties_even();
            let top8 = (top8 as i64).clamp(0, track8 - len8);
            let end8 = top8 + len8;
            for y in shown {
                let cell_top = i64::from(y - bar.top) * 8;
                let cell_end = cell_top + 8;
                let (from, to) = (top8.max(cell_top), end8.min(cell_end));
                let (glyph, fg, bg) = if to <= from {
                    (' ', track, track)
                } else if from == cell_top && to == cell_end {
                    (' ', thumb, thumb)
                } else if to == cell_end {
                    // the thumb starts in this row: its lower part
                    (lower_block(cell_end - from), thumb, track)
                } else {
                    // the thumb ends in this row: its upper part
                    (lower_block(cell_end - to), track, thumb)
                };
                put(canvas, x, y, glyph, fg, bg);
            }
        }
    }
}

/// The thumb in quarter rows, over a track already drawn.
fn draw_braille_thumb(
    canvas: &mut Canvas<'_>,
    x: i32,
    bar: Track,
    view: Scroll,
    color: Color,
    end: i32,
) {
    let Scroll { offset, visible, total } = view;
    let height = (i64::from(visible) * i64::from(bar.height) / i64::from(total)).max(1);
    let exact = f64::from(offset) * (i64::from(bar.height) - height) as f64
        / f64::from((total - visible).max(1));
    let quarters = (exact * 4.0).round_ties_even() as i64;
    let top = i64::from(bar.top) + quarters / 4;
    let rest = (quarters % 4) as i32;
    // a partly covered row at each end when the thumb stands between rows
    let last = top + height - i64::from(rest == 0);
    for y in top.max(0)..=last.min(i64::from(end) - 1) {
        let (from, to) = match y {
            _ if rest == 0 => (0, 3),
            y if y == top => (rest, 3),
            y if y == top + height => (0, rest - 1),
            _ => (0, 3),
        };
        put(canvas, x, to_i32(y), braille_band(from, to), color, Color::DEFAULT);
    }
}

#[cfg(test)]
mod tests;
