//! A series as one row of eight levels of blocks, the newest at the right.

use super::{CellBuffer, RingHistory, TextStyle};
use crate::{Color, Rect};

const LEVELS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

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
        let len = history.len();
        let n = len.min(usize::try_from(width).unwrap_or(0));
        if n == 0 {
            return;
        }
        let max = if self.scale_max > 0.0 { self.scale_max } else { history.max(self.auto_floor) };
        let start = x.saturating_add(width - n as i32);
        let style = TextStyle { fg: self.fg, ..TextStyle::default() };
        let last = (len - 1) as f32;
        for i in 0..n {
            let index = (len - n + i) as f32 + self.phase;
            // not `min`: a phase that is no number must stay one
            let value = history.at_interp(if index > last { last } else { index });
            let level = ((value / max * 7.999) as i32).clamp(0, 7);
            let at = start.saturating_add(i as i32);
            buf.write_text_clipped(clip, at, y, LEVELS[level as usize], style);
        }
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
