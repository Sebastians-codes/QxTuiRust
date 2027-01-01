//! Lines, discs and rings at any angle and size, in an app's own coordinates: where the terminal
//! can, it draws them at the screen's pixels (docs/PICTURE-PROTOCOL.md, A.9), and everywhere
//! else they are made of braille.
//!
//! The screen is counted in **units** here: half a cell's width, the same across and down, so
//! that a disc is round whatever the font. A braille cell has 2 by 4 of them.

use std::ops::Deref;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::{Color, Point};

pub(crate) mod area;
mod braille;
mod kept;

pub(crate) use braille::draw as draw_braille;
pub(crate) use kept::Drawings;

/// Most drawings on a screen.
pub const MOST_DRAWINGS: usize = 8;

/// Units a cell is high where they are the dots of braille.
pub const BRAILLE_ROW: f32 = 4.0;

/// Numbers of four bytes a mark takes, and one for a terminal that numbers points in 16 bits.
pub(crate) const MARK_WORDS: usize = 6;
pub(crate) const NARROW_WORDS: usize = 5;

/// The last version given to a list.
static VERSION: AtomicU32 = AtomicU32::new(0);

/// A list that a drawing is made of. It knows when it was last touched: one that was not is
/// neither copied nor sent again.
#[derive(Clone, Debug)]
pub struct Listed<T> {
    items: Vec<T>,
    /// No other list has the same, but for a clone that holds the same; 0 for one never touched.
    version: u32,
}

/// The points marks lie at.
pub type Points = Listed<[f32; 2]>;
/// What is drawn, in this order, later marks over earlier ones.
pub type Marks = Listed<Mark>;

impl<T> Listed<T> {
    pub const fn new() -> Self {
        Self { items: Vec::new(), version: 0 }
    }

    /// The list to change. Asking for it counts as a change.
    pub fn edit(&mut self) -> &mut Vec<T> {
        self.version = VERSION.fetch_add(1, Ordering::Relaxed).wrapping_add(1).max(1);
        &mut self.items
    }

    pub(crate) fn version(&self) -> u32 {
        self.version
    }
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Deref for Listed<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        &self.items
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// From one point to another, with round ends.
    Line = 1,
    /// A filled circle.
    Disc = 2,
    /// The line of a circle.
    Ring = 3,
}

/// How wide a line is, or how far a circle reaches, and what the zoom does to it. All of it is
/// in units, up to 4096 and in sixteenths; what a zoom is held between goes up to 256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measure {
    size: u16,
    extra: u16,
    low: u16,
    high: u16,
}

/// The number for a zoom that nothing holds back.
const UNBOUND: u16 = u16::MAX;

impl Measure {
    /// The same however near one looks.
    pub fn fixed(units: f32) -> Self {
        Self { size: steps(units, 16.0), extra: 0, low: 256, high: 256 }
    }

    /// `units` at zoom 1, growing with the zoom but only between `low` and `high`: with 0 and
    /// [`f32::INFINITY`] it is a part of the drawing like the points.
    pub fn zoomed(units: f32, low: f32, high: f32) -> Self {
        let high = if high >= 256.0 { UNBOUND } else { steps(high, 256.0) };
        Self { size: steps(units, 16.0), extra: 0, low: steps(low, 256.0), high }
    }

    /// The same and `units` more, which the zoom leaves alone.
    #[must_use]
    pub fn plus(self, units: f32) -> Self {
        Self { extra: steps(units, 16.0).saturating_add(self.extra), ..self }
    }

    /// What it comes to at `zoom`, in units.
    pub fn at(self, zoom: f32) -> f32 {
        let [low, high] = [self.low, self.high].map(|of| f32::from(of) / 256.0);
        let high = if self.high == UNBOUND { f32::INFINITY } else { high };
        (f32::from(self.size) * zoom.min(high).max(low) + f32::from(self.extra)) / 16.0
    }
}

/// `of` in parts of which `to_one` make one.
fn steps(of: f32, to_one: f32) -> u16 {
    (of * to_one).round() as u16
}

/// One line, disc or ring, at places of a list of points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: MarkKind,
    /// A line's first end, or the middle.
    pub a: u32,
    /// A line's other end; how wide the line of a ring is, in sixteenths of a unit; 0 for a disc.
    pub b: u32,
    /// A line's width, or the radius.
    pub measure: Measure,
    pub color: Color,
    /// 0 for nothing, 255 for solid.
    pub alpha: u8,
    /// How far beyond its edge the colour fades to nothing, in eighths of a unit.
    pub soft: u8,
    /// A line that goes on from the mark before it, a line that ends at the point where this one
    /// begins. The two meet without lying over each other, and this one goes from the colour and
    /// the alpha of the other to its own: a curve of many is one line, however see-through.
    pub joined: bool,
}

impl Mark {
    const fn new(kind: MarkKind, [a, b]: [u32; 2], measure: Measure, color: Color) -> Self {
        Self { kind, a, b, measure, color, alpha: 255, soft: 0, joined: false }
    }

    /// A line from point `a` to point `b`.
    pub const fn line(a: u32, b: u32, width: Measure, color: Color) -> Self {
        Self::new(MarkKind::Line, [a, b], width, color)
    }

    /// A filled circle around point `at`.
    pub const fn disc(at: u32, radius: Measure, color: Color) -> Self {
        Self::new(MarkKind::Disc, [at, 0], radius, color)
    }

    /// A circle around point `at`, its line `width` units wide however near one looks.
    pub fn ring(at: u32, radius: Measure, width: f32, color: Color) -> Self {
        Self::new(MarkKind::Ring, [at, u32::from(steps(width, 16.0))], radius, color)
    }

    /// The mark as it lies in memory.
    pub(crate) fn words(&self) -> [u32; MARK_WORDS] {
        let [color, size, bounds, rest] = self.looks();
        [self.a, self.b, color, size, bounds, rest]
    }

    /// The mark for a terminal that numbers points in 16 bits: one of nothing where it names a
    /// point behind those.
    pub(crate) fn narrow_words(&self) -> [u32; NARROW_WORDS] {
        let [color, size, bounds, rest] = self.looks();
        match (u16::try_from(self.a), u16::try_from(self.b)) {
            (Ok(a), Ok(b)) => [u32::from(a) | u32::from(b) << 16, color, size, bounds, rest],
            _ => [0; NARROW_WORDS],
        }
    }

    /// All but where it lies.
    fn looks(&self) -> [u32; 4] {
        let pair = |a: u16, b: u16| u32::from(a) | u32::from(b) << 16;
        let Measure { size, extra, low, high } = self.measure;
        [
            self.color.raw() as u32,
            pair(size, extra),
            pair(low, high),
            u32::from_le_bytes([self.kind as u8, self.alpha, self.soft, u8::from(self.joined)]),
        ]
    }
}

/// From where a drawing is seen: a point (x, y) of it shows `x * zoom + self.x` units right of
/// the first corner of its area, and `y * zoom + self.y` below it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Camera {
    /// The one at `zoom` that has `point` at `units`.
    pub fn with(point: [f32; 2], units: [f32; 2], zoom: f32) -> Self {
        Self { x: units[0] - point[0] * zoom, y: units[1] - point[1] * zoom, zoom }
    }

    /// Where a point shows, in units.
    pub fn units_of(self, point: [f32; 2]) -> [f32; 2] {
        [point[0] * self.zoom + self.x, point[1] * self.zoom + self.y]
    }

    /// The point that shows at `units`.
    pub fn point_at(self, units: [f32; 2]) -> [f32; 2] {
        [(units[0] - self.x) / self.zoom, (units[1] - self.y) / self.zoom]
    }

    /// Looks from `zoom` with what shows at `units` staying there.
    #[must_use]
    pub fn zoomed(self, zoom: f32, units: [f32; 2]) -> Self {
        Self::with(self.point_at(units), units, zoom)
    }
}

/// How large a cell is in units: what brings a drawing and the text over it together. It is 2
/// wide, always.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Units {
    /// How high it is.
    pub row: f32,
}

impl Units {
    /// The cell that `units` lie in, counted from the same corner.
    pub fn cell(self, units: [f32; 2]) -> Point {
        Point::new((units[0] / 2.0).floor() as i32, (units[1] / self.row).floor() as i32)
    }

    /// The middle of a cell.
    pub fn middle(self, cell: Point) -> [f32; 2] {
        [cell.x as f32 * 2.0 + 1.0, (cell.y as f32 + 0.5) * self.row]
    }

    /// Where `units` lie in cells, as fine as they do: for a free text beside a point.
    pub fn cells(self, units: [f32; 2]) -> [f32; 2] {
        [units[0] / 2.0, units[1] / self.row]
    }

    /// How many units `columns` and `rows` are.
    pub fn of(self, columns: i32, rows: i32) -> [f32; 2] {
        [columns as f32 * 2.0, rows as f32 * self.row]
    }
}

#[cfg(test)]
mod tests;
