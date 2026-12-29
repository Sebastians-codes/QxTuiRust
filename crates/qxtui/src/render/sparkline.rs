//! A series as one row of eight levels of blocks, the newest at the right.

use super::{CellBuffer, RingHistory, TextStyle};
use crate::{Color, Rect};

const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// How a sparkline is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sparkline {
    pub fg: Color,
    /// The value of a full block (100 for percentages); 0 or less takes the largest sample.
    pub scale_max: f32,
    /// The least a full block stands for when the scale follows the samples.
    pub auto_floor: f32,
    /// How far into the next sample the series has scrolled, 0 to 1.
    pub phase: f32,
}

impl Default for Sparkline {
    fn default() -> Self {
        Self { fg: Color::DEFAULT, scale_max: 0.0, auto_floor: 1.0, phase: 0.0 }
    }
}

impl Sparkline {
    /// How many columns of `width` have a sample, and the value of a full one; `None` where
    /// there is none to draw.
    pub(crate) fn samples(&self, width: i32, history: &RingHistory) -> Option<(i32, f32)> {
        let n = history.len().min(usize::try_from(width).unwrap_or(0));
        let max = if self.scale_max > 0.0 { self.scale_max } else { history.max(self.auto_floor) };
        (n > 0).then_some((n as i32, max))
    }

    /// The sample of the `i`th of the `n` columns that have one.
    pub(crate) fn value(&self, history: &RingHistory, n: i32, i: i32) -> f32 {
        let len = history.len();
        let last = (len - 1) as f32;
        let index = (len - n as usize + i as usize) as f32 + self.phase;
        history.at_interp(if index > last { last } else { index })
    }

    /// Draws the samples that fit into `width` columns from (x, y), at the right of them.
    pub fn draw(
        &self,
        buf: &mut CellBuffer,
        clip: Rect,
        x: i32,
        y: i32,
        width: i32,
        history: &RingHistory,
    ) {
        let Some((n, max)) = self.samples(width, history) else { return };
        let start = x.saturating_add(width - n);
        let style = TextStyle { fg: self.fg, ..TextStyle::default() };
        buf.write_cells(clip, y, start, start.saturating_add(n), |column| {
            let value = self.value(history, n, column - start);
            let level = ((value / max * 7.999) as i32).clamp(0, 7);
            (LEVELS[level as usize], style)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(values: &[f32], width: i32, phase: f32) -> String {
        let mut history = RingHistory::new(4);
        values.iter().for_each(|&v| history.push(v));
        let mut buf = CellBuffer::new(width, 1);
        let look = Sparkline { scale_max: 100.0, phase, ..Sparkline::default() };
        look.draw(&mut buf, Rect::new(0, 0, 40, 10), 0, 0, width, &history);
        buf.cells().iter().map(super::super::Cell::ch).collect()
    }

    #[test]
    fn the_full_scale_is_a_full_block_at_the_right() {
        assert_eq!(drawn(&[100.0], 4, 0.0), "   █");
    }

    #[test]
    fn half_the_scale_is_a_middle_level() {
        assert_eq!(drawn(&[50.0], 4, 0.0), "   ▄");
    }

    #[test]
    fn the_phase_shifts_the_sampling() {
        assert_eq!(drawn(&[0.0, 100.0], 2, 0.0), "▁█");
        assert_eq!(drawn(&[0.0, 100.0], 2, 0.5), "▄█");
    }
}
