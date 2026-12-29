//! A drawing made of the dots of braille characters, 2 by 4 in a cell and all of one colour.

use std::f64::consts::TAU;

use super::{Camera, Mark, MarkKind};
use crate::render::CellBuffer;
use crate::{Color, Rect};

/// Marks fainter than this are left out: a dot is there or it isn't, and a glow of dots would
/// hide what it lies around.
const FAINTEST: u8 = 64;
/// Units a measure is cut to; so many are no screen's.
const FARTHEST: f32 = 4096.0;

/// The dots of a character by column and then row, as their bits.
const DOTS: [u32; 8] = [0x01, 0x02, 0x04, 0x40, 0x08, 0x10, 0x20, 0x80];
const EMPTY: u32 = 0x2800;

struct Paper<'a> {
    buf: &'a mut CellBuffer,
    /// Where the first dot is, and how many there are.
    area: Rect,
    width: i32,
    height: i32,
    /// The dots that may be set.
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Paper<'_> {
    /// Sets the dot at (x, y), or takes it away for `None`. The last colour is that of the whole
    /// cell.
    fn plot(&mut self, x: i32, y: i32, color: Option<Color>) {
        if x < self.left || y < self.top || x >= self.right || y >= self.bottom {
            return;
        }
        let Some(cell) = self.buf.get_mut(self.area.x + (x >> 1), self.area.y + (y >> 2)) else {
            return;
        };
        let there = match cell.ch() as u32 {
            ch @ 0x2800..=0x28FF => ch,
            _ if color.is_none() => return,
            _ => EMPTY,
        };
        let dot = DOTS[((x & 1) << 2 | y & 3) as usize];
        let dots = if color.is_some() { there | dot } else { there & !dot };
        cell.set_ch(char::from_u32(dots).unwrap_or(' '));
        if let Some(color) = color {
            cell.fg = color;
        }
    }

    /// One dot wide, a dot for each step along its longer side.
    fn line(&mut self, from: [f32; 2], to: [f32; 2], color: Option<Color>) {
        let ([x0, y0], [x1, y1]) = (from, to);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let steps = dx.abs().max(dy.abs());
        if !steps.is_finite() {
            return;
        }
        let steps = steps as i32;
        if steps == 0 {
            return self.plot(round(x0), round(y0), color);
        }
        // only what is on the paper is stepped through
        let (mut first, mut last) = (0.0_f32, 1.0_f32);
        for (at, by, end) in [(x0, dx, self.width), (y0, dy, self.height)] {
            let (low, high) = (-0.5, end as f32 - 0.5);
            if by == 0.0 {
                if at < low || at > high {
                    return;
                }
                continue;
            }
            let (enters, leaves) = ((low - at) / by, (high - at) / by);
            first = first.max(enters.min(leaves));
            last = last.min(enters.max(leaves));
        }
        if first > last {
            return;
        }
        let from = ((first * steps as f32) as i32).saturating_sub(1).max(0);
        let to = ((last * steps as f32) as i32).saturating_add(1).min(steps);
        for step in from..=to {
            let t = step as f32 / steps as f32;
            self.plot(round(x0 + dx * t), round(y0 + dy * t), color);
        }
    }

    fn disc(&mut self, [x, y]: [f32; 2], radius: f32, color: Option<Color>) {
        let (x, y) = (x as i32, y as i32);
        let reach = radius.ceil() as i32;
        let within = radius * radius + 0.5;
        let rows = y.saturating_sub(reach).max(self.top)..=y.saturating_add(reach).min(self.bottom);
        for down in rows {
            let columns =
                x.saturating_sub(reach).max(self.left)..=x.saturating_add(reach).min(self.right);
            for across in columns {
                let (dx, dy) = ((across - x) as f32, (down - y) as f32);
                if dx * dx + dy * dy <= within {
                    self.plot(across, down, color);
                }
            }
        }
    }

    fn ring(&mut self, [x, y]: [f32; 2], radius: f32, color: Option<Color>) {
        let near = |at: f32, end: i32| at + radius >= -1.0 && at - radius <= end as f32;
        if !near(x, self.width) || !near(y, self.height) {
            return;
        }
        let steps = ((radius * 7.0) as i32).max(12);
        for step in 0..steps {
            let angle = f64::from(step) * TAU / f64::from(steps);
            let (sin, cos) = angle.sin_cos();
            self.plot(round(x + cos as f32 * radius), round(y + sin as f32 * radius), color);
        }
    }
}

fn round(at: f32) -> i32 {
    at.round_ties_even() as i32
}

/// Draws `marks` over what the cells of `area` hold, inside `clip`. A colour that lets something
/// through is mixed with `ground`, what is of the ground's own takes the dots under it away;
/// lines are one dot wide whatever their width.
pub(crate) fn draw(
    buf: &mut CellBuffer,
    area: Rect,
    clip: Rect,
    (points, marks): (&[[f32; 2]], &[Mark]),
    camera: Camera,
    ground: Color,
) {
    let clip = clip.intersect(area).intersect(Rect::new(0, 0, buf.width(), buf.height()));
    let sees = camera.x.is_finite() && camera.y.is_finite() && camera.zoom.is_finite();
    if clip.is_empty() || !sees || camera.zoom <= 0.0 {
        return;
    }
    let (left, top) = ((clip.x - area.x) * 2, (clip.y - area.y) * 4);
    let mut paper = Paper {
        buf,
        area,
        width: area.w.saturating_mul(2),
        height: area.h.saturating_mul(4),
        left,
        top,
        right: left + clip.w * 2,
        bottom: top + clip.h * 4,
    };
    let place = |at: u16| {
        let at = camera.units_of(*points.get(usize::from(at))?);
        (at[0].is_finite() && at[1].is_finite()).then_some(at)
    };
    for mark in marks.iter().filter(|mark| mark.alpha >= FAINTEST) {
        let Some(a) = place(mark.a) else { continue };
        let color = match mark.alpha {
            // a colour of the palette stays the one it is
            255 => mark.color,
            alpha => mark.color.faded(ground, 1.0 - f32::from(alpha) / 255.0),
        };
        // dots in the ground's colour would hide the others of their cells
        let color = (color != ground || ground.is_default()).then_some(color);
        let radius = mark.measure.at(camera.zoom).min(FARTHEST);
        match mark.kind {
            MarkKind::Line => {
                if let Some(b) = place(mark.b) {
                    paper.line(a, b, color);
                }
            }
            MarkKind::Disc => paper.disc(a, radius, color),
            MarkKind::Ring => paper.ring(a, radius, color),
        }
    }
}
