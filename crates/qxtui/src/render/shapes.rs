//! What the terminal is to draw between and behind the cells where it can: rounded boxes,
//! shadows, lines and flat grounds, as records of forty bytes in cell units (docs/GRAPHICS.md
//! §6). The cells stay the whole text interface; a record only says how some of them look.

use super::among::Among;
use super::drawing::{Camera, Drawings};
use super::free_text::{Anchor, FreeText, FreeTexts};
use super::mask::Masked;
use super::over::Over;
use crate::{Color, Rect};

/// Most records a screen can hold.
pub const MOST: usize = 4096;

/// Numbers of four bytes in a record.
pub const WORDS: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// A rounded rectangle, filled and with a line round it.
    #[default]
    Box,
    /// A soft shadow of `fill` around the rectangle.
    Shadow,
    /// A line through the middle of the cells, along their longer side.
    Line,
    /// A flat rectangle: what lies behind the shapes over it.
    Ground,
    /// A straight stroke with round ends from one point to another, for marks like a tick.
    Stroke,
    /// Lines, discs and rings from lists of their own (docs/PICTURE-PROTOCOL.md, A.9).
    Drawing,
    /// A line of text at a place finer than the cells (A.10).
    Text,
    /// A mask in place of some cells' characters (A.11).
    Mask,
    /// A picture over everything the cells show, which stay as they are (A.12).
    Over,
    /// The part of a picture that some cells show, in their place (A.13).
    Among,
}

/// From where a drawing is seen, as its record says it: where its point (0, 0) lies in cells
/// right of and below the area's first corner, and the zoom. Of a free text, which has no zoom,
/// where its anchor and its upper edge lie.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Seen {
    /// What `camera` sees where a cell is `row` units high.
    pub fn by(camera: Camera, row: f32) -> Self {
        Self { x: camera.x / 2.0, y: camera.y / row, zoom: camera.zoom }
    }

    fn bits(self) -> [u32; 3] {
        [self.x, self.y, self.zoom].map(f32::to_bits)
    }
}

/// To the bit, as the terminal gets it: a number that is none is the same as itself.
impl PartialEq for Seen {
    fn eq(&self, other: &Self) -> bool {
        self.bits() == other.bits()
    }
}

impl Eq for Seen {}

/// Which sides of a shape were cut off by its widget's edge: no corner and no line is drawn
/// there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cut {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Cut {
    fn bits(self) -> u32 {
        u32::from(self.left)
            | u32::from(self.top) << 1
            | u32::from(self.right) << 2
            | u32::from(self.bottom) << 3
    }

    fn any_of(self, other: Cut) -> Cut {
        Cut {
            left: self.left || other.left,
            top: self.top || other.top,
            right: self.right || other.right,
            bottom: self.bottom || other.bottom,
        }
    }
}

/// The kinds of the records that have a layout of their own.
const DRAWING: u32 = 6;
const TEXT: u32 = 7;
const MASK: u32 = 9;
const OVER: u32 = 10;
const AMONG: u32 = 11;
/// Of a free text: it is bold.
const BOLD: u32 = 4;
/// Of a picture among the shapes: it shows at half its strength.
const FAINT: u32 = 1;

const STRIP: u32 = 1 << 4;
const GRADIENT: u32 = 1 << 5;
const UPRIGHT: u32 = 1 << 6;
const GLIDES: u32 = 1 << 7;

/// One record. Lengths across cells are sixteenths of a cell, radius and line width quarters
/// of a logical pixel, which the terminal scales; so none of it depends on the font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub kind: Kind,
    pub area: Rect,
    pub cut: Cut,
    /// How far inside its cells it lies: left, top, right, bottom.
    pub inset: [u8; 4],
    pub radius: u8,
    pub line_width: u8,
    /// A stroke's two ends, x and y of each in sixteenths of a cell from the area's first
    /// corner; outside the area where that was cut.
    pub ends: [i16; 4],
    /// Of a drawing, whose `fill` is a tint and `fill_alpha` how far all its colours go there.
    pub seen: Seen,
    /// A drawing's points and marks, by their versions.
    pub lists: [u32; 2],
    pub text: FreeText,
    pub mask: Masked,
    /// Of a picture over the cells, whose `fill_alpha` is how much of it shows.
    pub over: Over,
    /// Of a picture among the shapes.
    pub among: Among,
    pub fill: Color,
    pub fill_alpha: u8,
    /// With this, the fill goes from `fill` at the top to it at the bottom.
    pub fill_to: Option<Color>,
    pub line: Color,
    pub line_alpha: u8,
    /// The line's left side as a strip of `line`, as wide as it says, instead of a line round.
    pub strip: bool,
    /// Columns of the top line left open for a title: the first, counted from the left edge,
    /// and how many.
    pub gap: (u16, u16),
    /// A shadow's blur in logical pixels and its strength.
    pub blur: u8,
    pub strength: u8,
    /// Milliseconds the terminal takes to get from what it shows to this record.
    pub fade: u16,
    /// The text of the cells under it fades with it.
    pub text_too: bool,
    /// Says which shape of the list before this one is: unique in a list.
    pub key: u16,
    /// With a number, the terminal lets it glide to where it is from where the widget's one of
    /// the same number and kind was, in the time of its fade; without, or in a terminal that
    /// can't, it is there at once. Numbers from 0x8000 on are those of the library's parts.
    pub glides: Option<u16>,
    /// The ground of the cells the shape stands for, which the terminal is not sent: cells in
    /// its area that have it are not painted themselves. `None` stands for no cell.
    pub stands: Option<Color>,
    /// A box that stands for every character in its area on that ground, not those of its
    /// outline alone: what is drawn there is shown by shapes, whatever it is made of. It says
    /// only what is not sent, so it is no part of the record.
    pub every: bool,
    /// Half blocks, and the slimmer bars, in its area whose ink is this are stood for by it: the
    /// rounded ends and the bars that the text look makes of them. Like `every`, no part of the record.
    pub blocks: Option<Color>,
    /// The fill it takes where its widget is disabled, whatever its own colour: for a shape that
    /// is there in place of characters, or behind such a one and has to stay apart from it. Like
    /// `every`, no part of the record.
    pub off: Option<Color>,
    /// It is there in case the next mask of the list, with nothing but such shapes between, is
    /// not sent, and `rests` while that is: then it is not drawn and stands for no cells.
    pub spare: bool,
    pub rests: bool,
}

impl Shape {
    /// The cells a drop shadow of this shape's area can be seen on: two columns to each side
    /// and a row above and below, as cells are twice as high as wide.
    #[must_use]
    pub(crate) fn spread(&self) -> Rect {
        let a = self.area;
        Rect::new(a.x - 2, a.y - 1, a.w + 4, a.h + 2)
    }

    /// The theme's ground, if this is what lies under the page: a ground on the `whole` screen.
    pub(crate) fn page(&self, whole: Rect) -> Option<Color> {
        (self.kind == Kind::Ground && self.area == whole).then_some(self.fill)
    }

    /// Whether it lies between the cells and what is under it: a ground, or what stands for
    /// cells. A line or a mark on a shape stands for none, or only for half blocks: the cells
    /// are still the shape's. A free text lies on a ground and is none.
    pub(crate) fn covers(&self) -> bool {
        self.kind == Kind::Ground || self.stands.is_some() && self.kind != Kind::Text
    }
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            kind: Kind::Box,
            area: Rect::new(0, 0, 0, 0),
            cut: Cut::default(),
            inset: [0; 4],
            radius: 0,
            line_width: 0,
            ends: [0; 4],
            seen: Seen::default(),
            lists: [0; 2],
            text: FreeText::default(),
            mask: Masked::default(),
            over: Over::default(),
            among: Among::default(),
            fill: Color::DEFAULT,
            fill_alpha: 255,
            fill_to: None,
            line: Color::DEFAULT,
            line_alpha: 0,
            strip: false,
            gap: (0, 0),
            blur: 0,
            strength: 0,
            fade: 0,
            text_too: false,
            key: 0,
            glides: None,
            stands: None,
            every: false,
            blocks: None,
            off: None,
            spare: false,
            rests: false,
        }
    }
}

impl Shape {
    /// The part of it inside `clip`, with the sides cut there marked; `None` when nothing is
    /// left. Insets and the gap stay with the sides they belong to.
    pub fn clipped(mut self, clip: Rect) -> Option<Self> {
        // it may reach into the blank cells around its own, whoever they belong to
        let own = self.mask.cells;
        if self.mask.says.is_whole() && own.intersect(clip) == own {
            return Some(self);
        }
        let whole = self.area;
        let area = whole.intersect(clip);
        if area.is_empty() {
            return None;
        }
        let cut = Cut {
            left: area.x > whole.x,
            top: area.y > whole.y,
            right: area.right() < whole.right(),
            bottom: area.bottom() < whole.bottom(),
        };
        if let Some(to) = self.fill_to
            && (cut.top || cut.bottom)
        {
            let gone = area.y - whole.y;
            let top = cut.top.then_some(gone as f32);
            let bottom = cut.bottom.then_some((gone + area.h) as f32);
            (self.fill, self.fill_to) = self.faded_between(to, whole.h, top, bottom);
        }
        for (side, cut) in self.inset.iter_mut().zip([cut.left, cut.top, cut.right, cut.bottom]) {
            if cut {
                *side = 0;
            }
        }
        if cut.left {
            let gone = (area.x - whole.x).clamp(0, i32::from(u16::MAX)) as u16;
            let (first, columns) = self.gap;
            let open = columns.saturating_sub(gone.saturating_sub(first));
            self.gap = (first.saturating_sub(gone), open);
        }
        // the ends stay where they are on the screen
        let gone = [area.x - whole.x, area.y - whole.y].map(|cells| cells.saturating_mul(16));
        for (end, gone) in self.ends.iter_mut().zip(gone.iter().cycle()) {
            *end = i32::from(*end).saturating_sub(*gone).clamp(i16::MIN.into(), i16::MAX.into())
                as i16;
        }
        let back = |at: i16, cells: i32, cell: u16| {
            let at = i32::from(at).saturating_sub(cells.saturating_mul(cell.into()));
            at.clamp(i16::MIN.into(), i16::MAX.into()) as i16
        };
        if self.mask.mask.is_some() {
            self.mask.x = back(self.mask.x, area.x - whole.x, self.mask.made_for.0);
            self.mask.y = back(self.mask.y, area.y - whole.y, self.mask.made_for.1);
        }
        if self.kind == Kind::Over {
            self.over.x = back(self.over.x, area.x - whole.x, self.over.made_for.0);
            self.over.y = back(self.over.y, area.y - whole.y, self.over.made_for.1);
        }
        if self.kind == Kind::Among {
            self.among = self.among.further(area.x - whole.x, area.y - whole.y);
        }
        self.seen.x -= (area.x - whole.x) as f32;
        self.seen.y -= (area.y - whole.y) as f32;
        (self.area, self.cut) = (area, self.cut.any_of(cut));
        Some(self)
    }

    /// The colours of its fill's run to `to` where a cut leaves it to begin and end, in rows
    /// from the top of the `rows` it has whole; `None` for an edge that stays. So each row left
    /// keeps the colour it had. A default colour has no value to take one from.
    fn faded_between(
        &self,
        to: Color,
        rows: i32,
        top: Option<f32>,
        bottom: Option<f32>,
    ) -> (Color, Option<Color>) {
        let from = self.fill;
        let (first, last) =
            (f32::from(self.inset[1]) / 16.0, rows as f32 - f32::from(self.inset[3]) / 16.0);
        if from.is_default() || to.is_default() || last <= first {
            return (from, Some(to));
        }
        let at = |y: f32| from.to_rgb().mix(to.to_rgb(), (y - first) / (last - first));
        (top.map_or(from, at), Some(bottom.map_or(to, at)))
    }

    /// All its colours gone `t` of the way to `into`, on top of the tint it has.
    pub(crate) fn tint(&mut self, into: Color, t: f32) {
        let had = f32::from(self.fill_alpha) / 255.0;
        let has = 1.0 - (1.0 - had) * (1.0 - t);
        // both tints as one: the later one has its share of it whole
        self.fill = if had == 0.0 { into } else { self.fill.faded(into, t / has) };
        self.fill_alpha = (has * 255.0).round() as u8;
    }

    /// A drawing's record, but for the number of its header.
    fn drawn(&self) -> [u32; WORDS] {
        let place = Self { kind: Kind::Ground, ..*self }.words();
        let [x, y, zoom] = self.seen.bits();
        let tint = self.fill.raw() as u32;
        let (amount, key) = (u32::from(self.fill_alpha) << 16, u32::from(self.key) << 16);
        [place[0], place[1], DRAWING, x, y, zoom, tint, 0, amount, key]
    }

    /// A free text's record, but for its place in the store; of one that stays in its cells
    /// alone, a record of no kind.
    fn written(&self) -> [u32; WORDS] {
        let FreeText { anchor, bold, plain, .. } = self.text;
        if plain {
            return [0; WORDS];
        }
        let place = Self { kind: Kind::Ground, ..*self }.words();
        let anchor = match anchor {
            Anchor::Start => 0,
            Anchor::Middle => 1,
            Anchor::End => 2,
        };
        let look = TEXT | (anchor | (u32::from(bold) * BOLD)) << 8;
        let [x, y, _] = self.seen.bits();
        let (ink, alpha) = (self.fill.raw() as u32, u32::from(self.fill_alpha) << 16);
        [place[0], place[1], look, x, y, 0, ink, 0, alpha, 0]
    }

    /// A mask's record, but for its place in the store; of one that is not sent, a record of
    /// no kind.
    fn masked(&self) -> [u32; WORDS] {
        let Masked { mask: Some(mask), x, y, made_for, plain: false, .. } = self.mask else {
            return [0; WORDS];
        };
        let [at, size] = place(self.area);
        let (ink, alpha) = (self.fill.raw() as u32, u32::from(self.fill_alpha) << 16);
        [
            at,
            size,
            MASK,
            pair(x as u16, y as u16),
            pair(mask.width, mask.height),
            0,
            ink,
            pair(made_for.0, made_for.1),
            alpha,
            u32::from(self.key) << 16,
        ]
    }

    fn laid_over(&self) -> [u32; WORDS] {
        let Over { picture, x, y, width, height, made_for } = self.over;
        let [at, size] = place(self.area);
        let (first, shown) = (pair(x as u16, y as u16), pair(width, height));
        let (cell, alpha) = (pair(made_for.0, made_for.1), u32::from(self.fill_alpha) << 16);
        [at, size, OVER, first, shown, picture, 0, cell, alpha, u32::from(self.key) << 16]
    }

    fn laid_among(&self) -> [u32; WORDS] {
        let Among { picture, row, column, faint } = self.among;
        let [at, size] = place(self.area);
        let look = AMONG | (u32::from(faint) * FAINT) << 8;
        [at, size, look, pair(column, row), 0, picture, 0, 0, 0, 0]
    }

    /// The record as it lies in memory; of one that rests, a record of no kind.
    pub fn words(&self) -> [u32; WORDS] {
        if self.rests {
            return [0; WORDS];
        }
        let four = |a: u8, b: u8, c: u8, d: u8| u32::from_le_bytes([a, b, c, d]);
        let kind = match self.kind {
            Kind::Box => 1,
            Kind::Shadow => 2,
            Kind::Line => 3,
            Kind::Ground => 4,
            Kind::Stroke => 5,
            Kind::Drawing => return self.drawn(),
            Kind::Text => return self.written(),
            Kind::Mask => return self.masked(),
            Kind::Over => return self.laid_over(),
            Kind::Among => return self.laid_among(),
        };
        let mut flags = self.cut.bits();
        if self.strip {
            flags |= STRIP;
        }
        if self.fill_to.is_some() {
            flags |= GRADIENT;
        }
        if self.kind == Kind::Line && self.area.h > self.area.w {
            flags |= UPRIGHT;
        }
        if self.glides.is_some() {
            flags |= GLIDES;
        }
        let [left, top, right, bottom] = self.inset;
        let [x, y, to_x, to_y] = self.ends.map(|end| end as u16);
        let stroke = self.kind == Kind::Stroke;
        let extra = match self.kind {
            Kind::Shadow => four(self.blur, self.strength, 0, 0),
            _ => pair(self.gap.0, self.gap.1),
        };
        let [at, size] = place(self.area);
        [
            at,
            size,
            four(kind, flags as u8, self.radius, self.line_width),
            if stroke { pair(x, y) } else { four(left, top, right, bottom) },
            self.fill.raw() as u32,
            self.line.raw() as u32,
            match () {
                () if stroke => pair(to_x, to_y),
                () => self.fill_to.map_or(0, |color| color.raw() as u32),
            },
            extra,
            u32::from(self.fade)
                | u32::from(self.fill_alpha) << 16
                | u32::from(self.line_alpha) << 24,
            u32::from(self.text_too) | u32::from(self.key) << 16,
        ]
    }
}

/// A part of the screen that shows rows of something longer: when another row is the first one
/// there, the terminal lets them glide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrolled {
    pub area: Rect,
    /// Says which one of the list before this one is: unique among them.
    pub key: u16,
    /// The row that is the first one in the area.
    pub offset: i32,
    /// Milliseconds the way takes, about.
    pub time: u16,
    /// The rows are there at once.
    pub at_once: bool,
}

impl Scrolled {
    /// The part of it inside `clip`, whose first row is another one when the top is cut off;
    /// `None` when nothing is left.
    pub fn clipped(self, clip: Rect) -> Option<Self> {
        let area = self.area.intersect(clip);
        let offset = self.offset.saturating_add(area.y.saturating_sub(self.area.y));
        (!area.is_empty()).then_some(Self { area, offset, ..self })
    }

    /// The record as it lies in memory.
    pub fn words(&self) -> [u32; WORDS] {
        let mut words = [0; WORDS];
        [words[0], words[1]] = place(self.area);
        words[2] = 8 | u32::from(self.at_once) << 8;
        words[3] = self.offset as u32;
        words[8] = self.time.into();
        words[9] = u32::from(self.key) << 16;
        words
    }
}

/// Where a record lies: column and row, columns and rows.
fn place(area: Rect) -> [u32; 2] {
    let short = |n: i32| n.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as u16;
    let long = |n: i32| n.clamp(0, i32::from(u16::MAX)) as u16;
    [pair(short(area.x), short(area.y)), pair(long(area.w), long(area.h))]
}

fn pair(a: u16, b: u16) -> u32 {
    u32::from(a) | u32::from(b) << 16
}

/// What the shapes of a screen name and don't have themselves.
#[derive(Default)]
pub(crate) struct Named {
    pub drawings: Drawings,
    pub texts: FreeTexts,
}

#[cfg(test)]
mod tests;
