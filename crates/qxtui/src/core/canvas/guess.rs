//! What a widget that names no part has painted, recognised from its finished cells and from
//! what the library knows of it (docs/GRAPHICS.md §4.1).
//!
//! Characters and colours alone prove little, as a text may hold any of them. Each guess
//! rests on something a text cannot know: the widget's own size, room left on both sides, or
//! what the widget answers about its cells. Where that is missing the cells stay as they are.

use std::cell::Cell as Slot;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

use super::parts::{self, Part, PartState, Sign, is_count};
use super::{Said, Theme, Under, bare, lit};
use crate::core::theme::ThemeRole;
use crate::core::widget::Flags;
use crate::render::frame::BoxStyle;
use crate::render::free_text::{self, FreeTexts};
use crate::render::{Cell, CellBuffer, Kind, Shape, Style};
use crate::{Color, Point, Rect, Size};

/// More grounds than this in one row are a picture.
const MOST_RUNS: usize = 64;
/// More than this of one kind in a widget are a chart or a drawing.
const MOST_FOUND: usize = 64;
/// Grounds in one row of a list, with what is on it.
const MOST_ON_ROW: usize = 9;
/// Cells of the longest count or state at the end of a list's row.
const MOST_ON_COUNT: i32 = 24;
/// How far apart the parts of a grey may be: many have a little blue in them.
const GREY: u8 = 24;
/// Rows of the highest button, field or list row.
const TALL: i32 = 3;
/// A widget placed further out than this is not looked at: it has no size to measure by.
const FAR: i32 = 1 << 20;

const STYLES: [BoxStyle; 4] =
    [BoxStyle::SINGLE, BoxStyle::ROUNDED, BoxStyle::DOUBLE, BoxStyle::HEAVY];

/// What the library knows of a widget besides its cells.
pub(crate) struct Known<'a> {
    pub flags: Flags,
    /// Of the widget as a whole.
    pub state: PartState,
    /// Where on it the pointer is, from its top left.
    pub pointer: Option<Point>,
    /// A button is held.
    pub held: bool,
    /// How many keys, presses and turns of the wheel there have been: while it stays, the
    /// pointer has only moved.
    pub acts: u32,
    /// The one ground there was all round its edge before it painted.
    pub behind: Option<Color>,
    /// What its cells of the terminal's own ground are seen as.
    pub plain: Color,
    /// What lies under all shapes.
    pub(in crate::core) under: Under,
    /// What it said scrolls.
    pub(in crate::core) said: &'a [Said],
    /// The box of the overlay it is in, which has its surface already.
    pub outline: Option<Rect>,
    pub element: &'a dyn Fn(Point) -> u64,
    /// Whether it has text selected.
    pub selects: &'a dyn Fn() -> bool,
}

/// What a widget keeps from one paint to the next.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    size: Size,
    places: Vec<Place>,
    /// The wide ground that was last on the pointer's row, and [`Known::acts`] then.
    band: Option<(Rect, u32)>,
    /// Such a ground went with the pointer from row to row: these are rows of a list.
    list: bool,
    /// The ground of a list's current row, as last seen away from the pointer.
    current: Option<Color>,
    /// The row that only the pointer lights, the one it lit before, and what is behind them.
    lit: Option<(Rect, Color)>,
    left: Option<(Rect, Color)>,
}

impl Memory {
    /// Whether the pointer goes from one of the parts found that it lights to another, or on or
    /// off one, as it goes from one cell to the other. They are counted from the widget's top left.
    pub(crate) fn parts(&self, from: Point, to: Point) -> bool {
        let is_lit = |place: &&Place| !matches!(place.kind, Placed::Badge | Placed::Count);
        from != to
            && self.places.iter().filter(is_lit).any(|place| {
                let Rect { x, y, w, h } = place.area;
                // with the ends that may round it, which are part of it
                let around = Rect::new(x - 1, y, w + 2, h);
                let on = |at: Point| (place.area.contains(at.x, at.y), around.contains(at.x, at.y));
                on(from) != on(to) || place.kind == Placed::Choice && on(to).0
            })
    }
}

/// Something that stays what it was taken for while it is there, whatever a caret or a
/// selection does to its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    kind: Placed,
    area: Rect,
    ground: Color,
    behind: Color,
    /// The ground it first had at rest, and with the pointer on it.
    first: [Option<Color>; 2],
    /// Its ground says something: it has changed since then, or is not that of its likes.
    telling: bool,
}

impl Place {
    fn new(kind: Placed, area: Rect, ground: Color, behind: Color) -> Self {
        Place { kind, area, ground, behind, first: [None; 2], telling: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placed {
    Field,
    Control,
    Badge,
    /// Turned on or off.
    Switch(bool),
    /// A choice between a few side by side, on the ground of those not chosen.
    Choice,
    /// A badge at the end of a list's row, with others right above and below it.
    Count,
}

impl Placed {
    /// Whether it shows in the cells at every paint, so that there is nothing to remember.
    fn shows(self) -> bool {
        matches!(self, Placed::Switch(_) | Placed::Choice | Placed::Count)
    }
}

/// Cells side by side on one ground.
#[derive(Clone, Copy)]
struct Run {
    x: i32,
    end: i32,
    ground: Color,
    /// The block it is a row of.
    block: usize,
}

/// Runs below one another with the same ground and ends.
#[derive(Clone, Copy, Debug)]
struct Block {
    area: Rect,
    ground: Color,
}

/// A closed frame of box characters.
#[derive(Clone, Copy, Debug)]
struct Frame {
    area: Rect,
    ink: Color,
    ground: Color,
    title: bool,
    /// Text in the bottom edge, with the blanks around it.
    note: Option<Rect>,
}

/// What a frame at `area` leaves for the rest.
fn inset(area: Rect) -> Rect {
    Rect::new(area.x + 1, area.y + 1, area.w - 2, area.h - 2)
}

/// A ground across a list, and why it is a row of one.
#[derive(Clone, Copy)]
struct Band {
    area: Rect,
    ground: Color,
    behind: Color,
    /// With the bar that says it is the current one.
    bar: bool,
    on: bool,
}

/// A thumb, and the track it runs along if that shows.
#[derive(Clone, Copy)]
struct Scrollbar {
    /// All of it, the thumb's rows among them.
    track: Rect,
    ink: Option<Color>,
    thumb: Rect,
    /// Quarters of its first row above the thumb, and of its last below it.
    cut: [u8; 2],
    color: Color,
}

/// Lists kept for their capacity.
#[derive(Default)]
pub(crate) struct Scratch {
    runs: Vec<Run>,
    /// Where the runs of each row begin.
    rows: Vec<usize>,
    blocks: Vec<Block>,
    /// Grounds of one row that go on behind something on another.
    joined: Vec<Block>,
    corners: Vec<Point>,
    frames: Vec<Frame>,
    bands: Vec<Band>,
    places: Vec<Place>,
    line: String,
}

/// The grounds round the edge of a widget.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Rim {
    /// The one there is, if it is one.
    pub(crate) ground: Option<Color>,
    /// Tells the grounds of several from those of others.
    trace: u64,
}

/// The grounds round the edge of `area`, where the terminal's own stands for `plain`.
pub(crate) fn rim(cells: &CellBuffer, area: Rect, plain: Color) -> Rim {
    if area.is_empty() {
        return Rim::default();
    }
    let (right, bottom) = (area.right() - 1, area.bottom() - 1);
    let across = [area.y, bottom].into_iter().flat_map(|y| (area.x..=right).map(move |x| (x, y)));
    let down = [area.x, right].into_iter().flat_map(|x| (area.y..=bottom).map(move |y| (x, y)));
    let mut trace = DefaultHasher::new();
    let (mut last, mut changes) = (None, 0);
    for (at, (x, y)) in across.chain(down).enumerate() {
        let Some(cell) = cells.get(x, y) else { return Rim::default() };
        if last != Some(cell.bg) {
            (at, cell.bg).hash(&mut trace);
            (last, changes) = (Some(cell.bg), changes + 1);
        }
    }
    let ground = last.filter(|_| changes == 1);
    let ground = ground.map(|own| if own.is_default() { plain } else { own });
    Rim { ground, trace: trace.finish() }
}

/// Appends to `list`, which holds what the widget laid itself, the shapes of what it painted
/// at `rect`, of which `area` shows. `texts` are those of a terminal that draws free texts.
pub(crate) fn guess(
    cells: &CellBuffer,
    (rect, area): (Rect, Rect),
    theme: &Theme,
    known: &Known<'_>,
    memory: &mut Option<Box<Memory>>,
    scratch: &mut Scratch,
    (list, texts): (&mut Vec<Shape>, Option<&mut FreeTexts>),
) {
    let near = |n: i32| (-FAR..FAR).contains(&n);
    if area.is_empty() || ![rect.x, rect.y, rect.w, rect.h].into_iter().all(near) {
        return;
    }
    let sheet = Sheet {
        cells: cells.cells(),
        stride: cells.width() as usize,
        origin: Point::new(rect.x, rect.y),
        shown: Rect::new(area.x - rect.x, area.y - rect.y, area.w, area.h),
        size: Size::new(rect.w, rect.h),
        plain: known.plain,
    };
    let kept = memory.as_deref_mut();
    let mut before = std::mem::take(&mut scratch.places);
    before.clear();
    if let Some(kept) = kept {
        if kept.size == sheet.size {
            before.append(&mut kept.places);
        }
        kept.places.clear();
    }
    let named = list.len();
    let selects = Slot::new(None);
    let base = Color::DEFAULT;
    let mut guess = Guess { sheet, theme, known, list, texts, named, selects, base };
    let uprights = guess.sheet.scan(scratch);
    guess.base = scratch.blocks.iter().max_by_key(|b| b.area.w * b.area.h).unwrap().ground;
    guess.frames(scratch);
    guess.scrollbars(&scratch.frames);
    guess.lines(&scratch.frames, uprights);
    guess.rows(scratch, memory);
    guess.places(scratch, &before);
    guess.signs(scratch);
    if !scratch.places.is_empty() || !before.is_empty() {
        let kept = memory.get_or_insert_default();
        kept.size = guess.sheet.size;
        kept.places.append(&mut scratch.places);
    }
    before.clear();
    scratch.places = before;
}

/// A widget's cells, counted from its top left.
struct Sheet<'a> {
    cells: &'a [Cell],
    stride: usize,
    origin: Point,
    /// What of the widget can be read.
    shown: Rect,
    size: Size,
    plain: Color,
}

impl Sheet<'_> {
    fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.size.w, self.size.h)
    }

    fn at(&self, x: i32, y: i32) -> Option<&Cell> {
        if !self.shown.contains(x, y) {
            return None;
        }
        let (x, y) = ((self.origin.x + x) as usize, (self.origin.y + y) as usize);
        self.cells.get(y * self.stride + x)
    }

    fn row(&self, y: i32) -> &[Cell] {
        let from = (self.origin.y + y) as usize * self.stride;
        let from = from + (self.origin.x + self.shown.x) as usize;
        &self.cells[from..from + self.shown.w as usize]
    }

    fn ch(&self, x: i32, y: i32) -> char {
        self.at(x, y).map_or('\0', Cell::ch)
    }

    fn ground(&self, x: i32, y: i32) -> Option<Color> {
        self.at(x, y).map(|cell| cell.bg)
    }

    fn blank(&self, x: i32, y: i32) -> bool {
        self.at(x, y).is_some_and(Cell::is_blank)
    }

    /// Whether two grounds look the same.
    fn alike(&self, a: Color, b: Color) -> bool {
        let seen = |ground: Color| if ground.is_default() { self.plain } else { ground };
        seen(a) == seen(b)
    }

    /// Whether the cell is there and on a ground that looks unlike `ground`.
    fn unlike(&self, x: i32, y: i32, ground: Color) -> bool {
        self.ground(x, y).is_some_and(|other| !self.alike(other, ground))
    }

    /// One look at every cell: the grounds, and where a frame may begin. Answers how many
    /// upright lines there are.
    fn scan(&self, into: &mut Scratch) -> usize {
        let Scratch { runs, rows, blocks, joined, corners, .. } = into;
        runs.clear();
        rows.clear();
        blocks.clear();
        joined.clear();
        corners.clear();
        let mut uprights = 0;
        for y in self.shown.y..self.shown.bottom() {
            let first = runs.len();
            rows.push(first);
            let row = self.row(y);
            let mut ground = row[0].bg;
            let mut from = 0;
            for (at, cell) in row.iter().enumerate() {
                if cell.bg != ground {
                    let (x, end) = (self.shown.x + from as i32, self.shown.x + at as i32);
                    runs.push(Run { x, end, ground, block: usize::MAX });
                    (ground, from) = (cell.bg, at);
                }
                if cell.is_box_drawing() {
                    match cell.ch() {
                        '│' => uprights += 1,
                        '┌' | '╭' | '╔' | '┏' if corners.len() < MOST_FOUND => {
                            corners.push(Point::new(self.shown.x + at as i32, y));
                        }
                        _ => {}
                    }
                }
            }
            let x = self.shown.x + from as i32;
            runs.push(Run { x, end: self.shown.right(), ground, block: usize::MAX });
            if runs.len() - first > MOST_RUNS {
                runs.truncate(first);
            }
            joined.extend(self.around(&runs[first..], y));
            let above = if rows.len() > 1 { rows[rows.len() - 2] } else { first };
            join(&mut runs[above..], first - above, y, blocks);
        }
        rows.push(runs.len());
        if blocks.is_empty() {
            blocks.push(Block { area: Rect::default(), ground: Color::DEFAULT });
        }
        uprights
    }
}

impl Sheet<'_> {
    /// The ground that goes on behind the few other things in row `y`, such as a count.
    fn around(&self, runs: &[Run], y: i32) -> Option<Block> {
        if !(3..=MOST_ON_ROW).contains(&runs.len()) {
            return None;
        }
        runs.iter().enumerate().find_map(|(at, first)| {
            let ground = first.ground;
            let last = runs[at + 1..].iter().rfind(|run| run.ground == ground)?;
            let area = Rect::new(first.x, y, last.end - first.x, 1);
            let own = runs.iter().filter(|run| run.ground == ground).map(|run| run.end - run.x);
            let most = own.sum::<i32>() * 3 >= area.w * 2;
            (most && !self.alike(ground, self.plain)).then_some(Block { area, ground })
        })
    }
}

/// Gives each run of row `y`, those from `first` on, the block it goes on or begins.
fn join(runs: &mut [Run], first: usize, y: i32, blocks: &mut Vec<Block>) {
    let (above, row) = runs.split_at_mut(first);
    let mut above = above.iter().peekable();
    for run in row {
        while above.next_if(|a| a.x < run.x).is_some() {}
        let same = |a: &&Run| (a.x, a.end, a.ground) == (run.x, run.end, run.ground);
        if let Some(over) = above.peek().filter(|a| same(a)) {
            run.block = over.block;
            blocks[run.block].area.h += 1;
        } else {
            run.block = blocks.len();
            let area = Rect::new(run.x, y, run.end - run.x, 1);
            blocks.push(Block { area, ground: run.ground });
        }
    }
}

/// The one text on a ground, and the room around it.
struct Label {
    row: i32,
    first: i32,
    last: i32,
    left: i32,
    right: i32,
}

impl Label {
    /// In the middle, as a button's is.
    fn centred(&self) -> bool {
        (self.left - self.right).abs() <= 1
    }

    /// With no more room than a tag has.
    fn tight(&self) -> bool {
        self.left <= 2 && self.right <= 2
    }
}

struct Guess<'a> {
    sheet: Sheet<'a>,
    theme: &'a Theme,
    known: &'a Known<'a>,
    list: &'a mut Vec<Shape>,
    texts: Option<&'a mut FreeTexts>,
    /// How many of `list` the widget laid itself.
    named: usize,
    /// [`Known::selects`], once it was asked.
    selects: Slot<Option<bool>>,
    /// The ground most of the widget has.
    base: Color,
}

impl Guess<'_> {
    fn on_screen(&self, area: Rect) -> Rect {
        let origin = self.sheet.origin;
        Rect::new(origin.x + area.x, origin.y + area.y, area.w, area.h)
    }

    /// Whether a ground is only the page's or the overlay's.
    fn is_plain(&self, ground: Color) -> bool {
        self.sheet.alike(ground, self.known.plain)
    }

    /// Whether no part the widget named is at `area`, other than a box around it, and no
    /// drawing or free text.
    fn free(&self, area: Rect) -> bool {
        let at = self.on_screen(area);
        self.list[..self.named].iter().all(|shape| {
            let own = shape.area;
            shape.kind == Kind::Ground
                || own.intersect(at).is_empty()
                || !matches!(shape.kind, Kind::Drawing | Kind::Text | Kind::Mask)
                    && own.h >= 3
                    && (at.x > own.x && at.right() < own.right())
                    && (at.y > own.y && at.bottom() < own.bottom())
        })
    }

    fn lay(&mut self, part: Part, area: Rect, behind: Color, state: PartState) {
        self.lay_as(part, area, behind, state, |_| {});
    }

    /// Lays `part` on what is `behind` it, each shape changed by `with` first.
    fn lay_as(
        &mut self,
        part: Part,
        area: Rect,
        behind: Color,
        state: PartState,
        with: impl Fn(&mut Shape),
    ) {
        let at = self.on_screen(area);
        let shown = self.on_screen(self.sheet.shown);
        let under = at.intersect(shown);
        if under.is_empty() {
            return;
        }
        let covers = |s: &&Shape| s.area.intersect(under) == under && s.kind != Kind::Mask;
        let mut here = self.list.iter().rev().filter(covers).peekable();
        // the overlay's box lies under all of it, or the page
        let boxed = self.known.outline.is_some() && behind == self.known.plain;
        let stood = (boxed || behind == self.known.under.theme)
            && bare(self.list, under.x, under.y)
            || here.peek().is_some_and(|s| s.kind == Kind::Ground && s.fill == behind)
            || here.find(|s| s.kind != Kind::Ground).is_some_and(|s| s.stands == Some(behind));
        if !stood && !behind.is_default() {
            let ground =
                Shape { kind: Kind::Ground, area: under, fill: behind, ..Shape::default() };
            self.list.push(Shape { fill_alpha: 255, ..ground });
        }
        let state = PartState { disabled: self.known.state.disabled, ..state };
        let Known { mut under, said, .. } = *self.known;
        // a knob's character says other things too: only a widget that names a switch has its mask
        if matches!(part, Part::Mark { sign: Sign::Switch(_), .. }) {
            under.masks = None;
        }
        parts::lay(part, (at, under.row_of(said, at)), state, self.theme, under, |mut shape| {
            with(&mut shape);
            self.list.extend(shape.clipped(shown));
        });
    }

    /// Whether the pointer is on `area`, which it can only be if it is on the widget.
    fn on(&self, area: Rect) -> bool {
        self.known.state.hover && self.known.pointer.is_some_and(|at| area.contains(at.x, at.y))
    }

    /// The state of what lies at `area` and has the keyboard or not.
    fn state(&self, area: Rect, focus: bool) -> PartState {
        let hover = self.on(area);
        let pressed = self.known.state.pressed && hover;
        PartState { hover, focus, pressed, ..PartState::default() }
    }

    /// What is on a new ground may be a selection, not a part.
    fn selects(&self) -> bool {
        self.selects.get().unwrap_or_else(|| {
            let selects = (self.known.selects)();
            self.selects.set(Some(selects));
            selects
        })
    }

    /// The box of the overlay the widget is in, from the widget's top left.
    fn outline(&self) -> Option<Rect> {
        let origin = self.sheet.origin;
        let boxed = self.known.outline?;
        let near = |n: i32| (-FAR..FAR).contains(&n);
        let known = [boxed.x, boxed.y, boxed.w, boxed.h].into_iter().all(near);
        known.then(|| Rect::new(boxed.x - origin.x, boxed.y - origin.y, boxed.w, boxed.h))
    }

    // ---- frames and lines

    /// Finds the closed frames that are a surface, and draws them.
    fn frames(&mut self, scratch: &mut Scratch) {
        let Scratch { corners, frames, .. } = scratch;
        frames.clear();
        for &corner in corners.iter() {
            let Some(frame) = self.trace(corner) else { continue };
            // the overlay's own has its surface already
            if self.outline() == Some(frame.area) {
                let edge = Rect { h: 1, ..frame.area };
                if frame.title && frame.area.h > 2 && self.free(edge) {
                    let band = Part::TitleBar(self.known.plain);
                    self.lay(band, edge, frame.ground, PartState::default());
                }
                continue;
            }
            let Some(behind) = self.behind_frame(&frame) else { continue };
            if !self.free(frame.area) {
                continue;
            }
            self.surface(&frame, behind);
            frames.push(frame);
        }
    }

    fn surface(&mut self, frame: &Frame, behind: Color) {
        // on the page's own ground it is filled as a named one is
        let plain = self.is_plain(frame.ground);
        let own = if plain { self.known.plain } else { frame.ground };
        let own = (!plain || self.known.outline.is_some()).then_some(own);
        // a pop-up's may be shown off the terminal's
        let own = own.map(|own| match parts::popup_ground(self.theme, self.known.under.terminal) {
            Some((ground, shown)) if ground == own => shown,
            _ => own,
        });
        let look = self.theme.shapes;
        let state =
            PartState { focus: frame.ink == self.theme.accent, ..self.state(frame.area, false) };
        let ground = frame.ground;
        self.lay_as(Part::Surface(frame.ink), frame.area, behind, state, |shape| {
            if shape.kind == Kind::Box {
                shape.stands = Some(ground);
                if frame.title {
                    // the band takes the whole first row, and the card starts with it
                    shape.inset[1] = 0;
                }
                if let Some(own) = own {
                    let filled = parts::shaded(frame.area, own, look.gradient);
                    (shape.fill, shape.fill_to) = (filled.fill, filled.fill_to);
                    shape.fill_alpha = 255;
                }
            }
        });
        let rest = PartState::default();
        if frame.title {
            let own = own.filter(|own| own.is_rgb()).map(|own| own.lifted(look.lift.title));
            let edge = Rect::new(frame.area.x, frame.area.y, frame.area.w, 1);
            self.lay_as(Part::TitleBar(Color::DEFAULT), edge, ground, rest, |shape| {
                if let Some(own) = own {
                    let filled = parts::shaded(edge, own, look.bevel);
                    (shape.fill, shape.fill_to) = (filled.fill, filled.fill_to);
                }
            });
        }
        if let Some(note) = frame.note {
            self.lay(Part::Badge(ground), note, ground, rest);
        }
    }

    /// What a frame lies on, if it is a surface: it is the whole widget, or has a ground of
    /// its own. Any other may be part of a drawing.
    fn behind_frame(&self, frame: &Frame) -> Option<Color> {
        if frame.area == self.sheet.bounds() {
            return self.known.behind;
        }
        let Rect { x, y, .. } = frame.area;
        let (right, bottom) = (frame.area.right(), frame.area.bottom());
        let around = [
            (x - 1, y),
            (x - 1, bottom - 1),
            (right, y),
            (right, bottom - 1),
            (x, y - 1),
            (right - 1, y - 1),
            (x, bottom),
            (right - 1, bottom),
        ];
        let mut outside = around.into_iter().filter_map(|(x, y)| self.sheet.ground(x, y));
        let behind = outside.next()?;
        let inner =
            [(x + 1, y + 1), (right - 2, y + 1), (x + 1, bottom - 2), (right - 2, bottom - 2)];
        let filled = inner.into_iter().all(|(x, y)| self.sheet.ground(x, y) == Some(frame.ground));
        let own = filled
            && !self.sheet.alike(behind, frame.ground)
            && outside.all(|ground| ground == behind);
        own.then_some(behind)
    }

    /// The frame whose top left corner is at `from`, if it is closed, in one ink and with
    /// nothing branching off.
    fn trace(&self, from: Point) -> Option<Frame> {
        let Point { x, y } = from;
        let first = self.sheet.at(x, y)?;
        let (ink, ground) = (first.fg, first.bg);
        let style = STYLES.iter().find(|style| style.top_left == first.ch())?;
        let corners = [style.top_right; 2];
        let (right, title, _) = self.edge(first, from, style.horizontal, corners)?;
        let same = |cell: &&Cell| cell.fg == ink && cell.bg == ground;
        let mut bottom = y + 1;
        loop {
            let left = self.sheet.at(x, bottom).filter(same)?.ch();
            if left == style.bottom_left {
                break;
            }
            match (left, self.sheet.at(right, bottom).filter(same)?.ch()) {
                (l, r) if l == style.vertical && r == l => {}
                ('├', '┤') => {}
                _ => return None,
            }
            bottom += 1;
        }
        // a window that can be sized says so in its last corner
        let corners = [style.bottom_right, '◢'];
        let start = Point::new(x, bottom);
        let (end, noted, note) = self.edge(first, start, style.horizontal, corners)?;
        if end != right || right - x < 2 || bottom - y < 2 {
            return None;
        }
        let area = Rect::new(x, y, right - x + 1, bottom - y + 1);
        let note = note.filter(|_| noted);
        Some(Frame { area, ink, ground, title, note })
    }

    /// Follows a frame's edge from the corner at `from` to one of `corners`: its column,
    /// whether text stands in the edge, and where, if it is one with blanks around it.
    fn edge(
        &self,
        first: &Cell,
        from: Point,
        line: char,
        corners: [char; 2],
    ) -> Option<(i32, bool, Option<Rect>)> {
        let Point { x, y } = from;
        let mut text: Option<Rect> = None;
        let (mut lines, mut broken) = (0, false);
        for at in x + 1.. {
            let cell = self.sheet.at(at, y)?;
            let ch = cell.ch();
            let own = cell.fg == first.fg && cell.bg == first.bg;
            if ch == line && own {
                lines += 1;
            } else if corners.contains(&ch) && (own || ch == '◢') {
                let padded = |t: &Rect| {
                    let ends = [t.x, t.right() - 1];
                    t.w > 2 && ends.into_iter().all(|x| self.sheet.blank(x, y))
                };
                let one = text.filter(|t| !broken && padded(t));
                return (lines > 0).then_some((at, text.is_some(), one));
            } else if cell.is_box_drawing() {
                return None;
            } else if cell.bg != first.bg {
                broken = true;
            } else if let Some(text) = &mut text {
                broken |= text.right() != at;
                text.w = at + 1 - text.x;
            } else {
                text = Some(Rect::new(at, y, 1, 1));
            }
        }
        None
    }

    /// `uprights` is how many upright line characters the widget has.
    fn lines(&mut self, frames: &[Frame], uprights: usize) {
        let shown = self.sheet.shown;
        let bounds = self.sheet.bounds();
        for y in shown.y..shown.bottom() {
            if let Some(rule) = self.rule(y, bounds, 2) {
                self.line(rule, bounds.h == 1);
            }
        }
        let boxed = self.outline().map(inset);
        for inside in frames.iter().map(|frame| inset(frame.area)).chain(boxed) {
            for y in inside.y.max(shown.y)..inside.bottom().min(shown.bottom()) {
                // the overlay's box may have no frame of the widget's
                let side = self.sheet.at(inside.x - 1, y);
                if side.is_some_and(|cell| cell.is_box_drawing() && cell.ch() != '─')
                    && let Some(rule) = self.rule(y, inside, 0)
                {
                    self.line(rule, false);
                }
            }
        }
        if bounds.w == 1 {
            // a splitter may have a sign at its end
            let drawn = |y: &i32| self.sheet.ch(0, *y) == '│';
            let first = (shown.y..shown.bottom()).find(drawn);
            let last = (shown.y..shown.bottom()).rev().find(drawn);
            if let (Some(first), Some(last)) = (first, last) {
                let line = Rect::new(0, first, 1, last + 1 - first);
                if line.h >= 3 && line.h == uprights as i32 && shown.h - line.h <= 3 {
                    self.upright(line, true);
                }
            }
            return;
        }
        if uprights == 0 || shown.h < 3 {
            return;
        }
        // with others beside it, it belongs to a table or to code
        for x in [0, bounds.w - 1] {
            let down = Rect::new(x, shown.y, 1, shown.h);
            if uprights as i32 == shown.h {
                self.upright(down, false);
            }
        }
    }

    /// A rule across `room` in row `y`, alone there and with the same few blanks at both ends.
    fn rule(&self, y: i32, room: Rect, most: i32) -> Option<Rect> {
        let mut x = room.x;
        while x - room.x < most && self.sheet.blank(x, y) {
            x += 1;
        }
        let first = *self.sheet.at(x, y).filter(|cell| cell.ch() == '─')?;
        let (inset, end) = (x - room.x, room.right() - (x - room.x));
        let own = |x| self.sheet.at(x, y).is_some_and(|c| (c.ch(), c.fg) == ('─', first.fg));
        let alone = end - x >= 3
            && (x..end).all(own)
            && (end..end + inset).all(|x| self.sheet.blank(x, y))
            && (room.x..room.right())
                .all(|x| self.sheet.ground(x, y).is_some_and(|g| self.sheet.alike(g, first.bg)));
        alone.then(|| Rect::new(x, y, end - x, 1))
    }

    fn upright(&mut self, area: Rect, whole: bool) {
        let Some(first) = self.sheet.at(area.x, area.y).copied() else { return };
        let same = |y| {
            let cell = self.sheet.at(area.x, y);
            cell.is_some_and(|c| (c.ch(), c.fg, c.bg) == ('│', first.fg, first.bg))
        };
        if (area.y..area.bottom()).all(same) {
            self.line(area, whole);
        }
    }

    /// A line in the theme's own colour is an edge like the others.
    fn edge_ink(&self, ink: Color) -> Color {
        if ink == self.theme.border { Color::DEFAULT } else { ink }
    }

    /// `whole`: the widget is nothing but this line, so that what takes the mouse is it.
    fn line(&mut self, area: Rect, whole: bool) {
        let Some(first) = self.sheet.at(area.x, area.y).copied().filter(|_| self.free(area)) else {
            return;
        };
        let (ground, ink) = (first.bg, self.edge_ink(first.fg));
        let dragged = whole && self.known.flags.captures_mouse;
        let state = if dragged { self.known.state } else { PartState::default() };
        self.lay(Part::Line(ground, ink), area, ground, state);
        if dragged {
            self.lay(Part::Grip, area, ground, state);
        }
    }

    // ---- scrollbars

    /// A scrollbar runs down the last column of the widget, of a frame in it or of its overlay.
    fn scrollbars(&mut self, frames: &[Frame]) {
        let bounds = self.sheet.bounds();
        let boxed = self.outline().map(inset).filter(|room| *room != bounds);
        for room in frames.iter().map(|frame| inset(frame.area)).chain(boxed).chain([bounds]) {
            if let Some(bar) = self.scrollbar(room) {
                self.lay_scrollbar(bar);
            }
        }
    }

    fn scrollbar(&self, room: Rect) -> Option<Scrollbar> {
        let x = room.right() - 1;
        let shown = room.intersect(self.sheet.shown);
        let is_thumb = |y: &i32| thumb(self.sheet.ch(x, *y)).is_some();
        let top = (shown.y..shown.bottom()).find(is_thumb)?;
        let bottom = (top..shown.bottom()).find(|y| !is_thumb(y)).unwrap_or(shown.bottom());
        let first = *self.sheet.at(x, top)?;
        let (from, _) = thumb(first.ch())?;
        let (_, to) = thumb(self.sheet.ch(x, bottom - 1))?;
        let braille = is_braille(first.ch());
        let one = (top..bottom).all(|y| {
            let own = self.sheet.at(x, y).filter(|c| (c.fg, c.bg) == (first.fg, first.bg));
            let whole = own.and_then(|cell| match braille {
                true => thumb(cell.ch()),
                false => (cell.ch() == first.ch()).then_some((0, 3)),
            });
            // it is partly there in its first and last row alone, and no end of a drawing
            whole.is_some_and(|(a, b)| (a == 0 || y == top) && (b == 3 || y == bottom - 1))
                && !is_block(self.sheet.ch(x - 1, y))
        });
        if !one {
            return None;
        }
        let on_track = |y: &i32| {
            self.sheet.at(x, *y).is_some_and(|cell| cell.ch() == '│' && cell.bg == first.bg)
        };
        let start = (shown.y..top).rev().take_while(on_track).last().unwrap_or(top);
        let end = (bottom..shown.bottom()).take_while(on_track).last().map_or(bottom, |y| y + 1);
        let track = Rect::new(x, start, 1, end - start);
        let own = |y: &i32| !(top..bottom).contains(y);
        let mut inks = (start..end).filter(own).filter_map(|y| Some(self.sheet.at(x, y)?.fg));
        let ink = inks.next();
        let proven = match ink {
            // no side of a box or of a table, and no second thumb
            Some(ink) => {
                let ends = [start - 1, end];
                let open = |y| {
                    let cell = self.sheet.at(x, y);
                    !cell.is_some_and(|c| c.is_box_drawing() || thumb(c.ch()).is_some())
                };
                track.h >= 3 && inks.all(|other| other == ink) && ends.into_iter().all(open)
            }
            // between two rows it may cover all of a short track
            None if braille => track.h >= 3 && (from > 0 || to < 3),
            None => self.bare_thumb(x, top..bottom, shown, first.fg),
        };
        let thumb = Rect::new(x, top, 1, bottom - top);
        let found = Scrollbar { track, ink, thumb, cut: [from, 3 - to], color: first.fg };
        (proven && self.free(track)).then_some(found)
    }

    /// Whether what stands in column `x` at `rows` is a thumb though it has no track: a few
    /// rows of a column that is free otherwise, in one of the theme's colours for lines.
    fn bare_thumb(&self, x: i32, rows: Range<i32>, shown: Rect, ink: Color) -> bool {
        let theme = self.theme;
        let inks = [theme.accent, theme.border, theme.dim, theme.faint];
        let mut others = (shown.y..shown.bottom()).filter(|y| !rows.contains(y));
        // half blocks at both ends are a ring round what has the keyboard
        let ringed = |y| (shown.x..x).any(|x| self.sheet.ch(x, y) == '▌');
        rows.len() >= 2
            && inks.contains(&ink)
            && shown.h > rows.len() as i32
            && others.all(|y| self.sheet.blank(x, y))
            && !rows.clone().any(ringed)
    }

    fn lay_scrollbar(&mut self, bar: Scrollbar) {
        let Scrollbar { track, ink, thumb, cut, color } = bar;
        let ground = self.sheet.ground(thumb.x, thumb.y).unwrap_or_default();
        let theme = self.theme;
        // its widget says with its colour whether it is held; the greys of lines say nothing
        let held = color == theme.accent;
        let greys = [Color::DEFAULT, theme.border, theme.dim, theme.faint];
        let own = (!held && !greys.contains(&color)).then_some(color);
        let state = PartState { pressed: held, ..PartState::default() };
        let cut = cut.map(|quarters| quarters * 4);
        // one without a track is given none
        if ink.is_none() {
            self.lay_as(Part::Thumb(ground), thumb, ground, state, |shape| {
                (shape.radius, shape.inset[1], shape.inset[3]) = (u8::MAX, cut[0], cut[1]);
                shape.fill = own.unwrap_or(shape.fill);
            });
            return;
        }
        let from = (thumb.y - track.y) * 16 + i32::from(cut[0]);
        let to = (thumb.bottom() - track.y) * 16 - i32::from(cut[1]);
        let part = Part::Scrollbar { ground, thumb: ground, from, to };
        self.lay_as(part, track, ground, state, |shape| {
            // the thumb itself stands for no cells, those are the track's
            if shape.stands.is_none() {
                shape.fill = own.unwrap_or(shape.fill);
            }
        });
    }

    // ---- rows

    /// The room `area` is in: the innermost frame around it, the overlay's box or the widget.
    fn room(&self, area: Rect, frames: &[Frame]) -> Rect {
        let boxed = self.outline();
        let around = frames.iter().rev().map(|frame| inset(frame.area));
        // the box may have a frame of its own or none
        let mut around = around.chain(boxed.map(inset)).chain(boxed);
        let bounds = self.sheet.bounds();
        let holds = |room: &Rect| room.intersect(area) == area && room.intersect(bounds) == *room;
        around.find(holds).unwrap_or(bounds)
    }

    fn rows(&mut self, scratch: &mut Scratch, memory: &mut Option<Box<Memory>>) {
        let Scratch { blocks, joined, frames, bands, .. } = scratch;
        bands.clear();
        let mut followed = memory.as_ref().is_some_and(|m| m.list);
        for block in blocks.iter().chain(joined.iter()) {
            let room = self.room(block.area, frames);
            let Some(behind) = self.across(block, room) else { continue };
            let Block { area, ground } = *block;
            let on = self.on(area);
            if on && !self.known.held {
                let kept = memory.get_or_insert_default();
                let moved = kept.band.is_some_and(|(was, acts)| {
                    acts == self.known.acts && was == Rect { y: was.y, ..area } && was.y != area.y
                });
                kept.list |= moved;
                followed |= moved;
                kept.band = Some((area, self.known.acts));
            }
            let bar = self.bar(area, room);
            // what a list paints on its rows is as wide as what it painted under the pointer
            let alike = |m: &Memory| m.band.is_some_and(|(b, _)| (b.x, b.w) == (area.x, area.w));
            let proven = bar
                || followed && memory.as_deref().is_some_and(alike)
                || on && self.sheet.alike(lit(self.theme, behind), ground)
                || self.is_element(area, room);
            if proven && bands.len() < MOST_FOUND && self.free(area) {
                bands.push(Band { area, ground, behind, bar, on });
            }
        }
        // one that stands out is the current one, unless a bar says which is; of several, nothing
        // says what they are
        let barred = bands.iter().any(|band| band.bar);
        let away = |band: &&Band| !band.on && !band.bar;
        let one = !barred && bands.iter().filter(away).count() == 1;
        let last = memory.as_ref().and_then(|m| m.current).filter(|_| !barred);
        if let Some(band) = bands.iter().find(away).filter(|_| one) {
            memory.get_or_insert_default().current = Some(band.ground);
        }
        let mut lit = None;
        for band in bands.iter().filter(|band| band.bar || band.on || one) {
            let current = band.bar || !band.on || last == Some(band.ground);
            if !current {
                lit = Some((band.area, band.behind));
            }
            let state = PartState { current, ..self.state(band.area, false) };
            // the mark of the current one stands in for a bar there, and on nothing else
            let mut first = (band.area.y..band.area.bottom()).map(|y| (band.area.x, y));
            let row = match first.all(|(x, y)| self.sheet.blank(x, y) || self.is_bar(x, y)) {
                true => Part::Row(band.ground),
                false => Part::BareRow(band.ground),
            };
            self.lay(row, band.area, band.behind, state);
        }
        if let Some(kept) = memory.as_deref_mut() {
            self.leave(kept, lit);
        }
    }

    /// The row the light left stays among the shapes, on the ground it has again, so that it
    /// can fade out.
    fn leave(&mut self, kept: &mut Memory, lit: Option<(Rect, Color)>) {
        if lit != kept.lit {
            kept.left = kept.lit;
            kept.lit = lit;
        }
        kept.left = kept.left.filter(|&(area, behind)| {
            let ends =
                [Point::new(area.x, area.y), Point::new(area.right() - 1, area.bottom() - 1)];
            let again = |at: Point| self.sheet.ground(at.x, at.y) == Some(behind);
            ends.into_iter().all(again) && self.free(area)
        });
        if let Some((area, behind)) = kept.left {
            self.lay(Part::Row(behind), area, behind, PartState::default());
        }
    }

    /// Whether a ground lies across `room` as a row of a list does, and on what.
    fn across(&self, block: &Block, room: Rect) -> Option<Color> {
        let Block { area, ground } = *block;
        let (left, right) = (area.x - room.x, room.right() - area.right());
        let wide = area.w >= 4 && area.w * 2 >= room.w && (0..=1).contains(&left) && right <= 3;
        let own = !self.is_plain(ground)
            && self.known.behind.is_none_or(|behind| !self.sheet.alike(behind, ground));
        if !own || !wide || area.h > TALL {
            return None;
        }
        let beside = [area.y - 1, area.bottom()].map(|y| {
            let inside = y >= room.y && y < room.bottom();
            inside.then(|| self.sheet.ground(area.x, y).zip(self.sheet.ground(area.right() - 1, y)))
        });
        let mut behind = None;
        for (first, last) in beside.into_iter().flatten().flatten() {
            if self.sheet.alike(first, ground) || self.sheet.alike(last, ground) {
                return None;
            }
            // of two, the one that is not another row's
            if behind.is_none() || first == self.base {
                behind = Some(first);
            }
        }
        behind
    }

    /// Whether `area` has the bar of a current row, in a column all other rows leave free.
    fn bar(&self, area: Rect, room: Rect) -> bool {
        let barred = |y| self.is_bar(area.x, y);
        (area.y..area.bottom()).all(barred) && {
            let shown = room.intersect(self.sheet.shown);
            let mut others =
                (shown.y..shown.bottom()).filter(|y| !(area.y..area.bottom()).contains(y));
            others.all(|y| self.sheet.blank(area.x, y))
        }
    }

    fn is_bar(&self, x: i32, y: i32) -> bool {
        let accent = self.theme.accent;
        let cell = self.sheet.at(x, y);
        cell.is_some_and(|c| c.fg == accent && matches!(c.ch(), '▌' | '▍' | '▎'))
    }

    /// Whether a click means the same all over `area` and something else above or below it.
    fn is_element(&self, area: Rect, room: Rect) -> bool {
        if !self.known.flags.clickable {
            return false;
        }
        let element = |x, y| (self.known.element)(Point::new(x, y));
        let own = element(area.x, area.y);
        let (middle, last) = (area.x + area.w / 2, area.right() - 1);
        let shown = room.intersect(self.sheet.shown);
        let beside = [area.y - 1, area.bottom()];
        beside
            .into_iter()
            .any(|y| (shown.y..shown.bottom()).contains(&y) && element(middle, y) != own)
            && (area.y..area.bottom())
                .all(|y| [area.x, middle, last].into_iter().all(|x| element(x, y) == own))
    }

    // ---- buttons, fields and tags

    fn places(&mut self, scratch: &mut Scratch, before: &[Place]) {
        let Scratch { runs, rows, blocks, frames, bands, places, .. } = scratch;
        places.clear();
        let bounds = self.sheet.bounds();
        if self.known.flags.clickable {
            for (y, row) in (self.sheet.shown.y..).zip(rows.windows(2)) {
                let row = &runs[row[0]..row[1]];
                places.extend(row.iter().filter_map(|run| self.switch(run, y)));
                self.choices(row, y, frames, places);
            }
        }
        let shown = places.len();
        for place in before.iter().filter(|place| !place.kind.shows()) {
            let apart = |other: &Place| other.area.intersect(place.area).is_empty();
            if places[..shown].iter().all(apart) {
                places.extend(self.still(place));
            }
        }
        let new = |places: &[Place], area: Rect| {
            let apart = |place: &Place| place.area.intersect(area).is_empty();
            places.iter().all(apart) && self.free(area)
        };
        if bounds.h <= TALL && new(places, bounds) {
            places.extend(self.whole(blocks));
        }
        for block in blocks.iter() {
            let Block { area, ground } = *block;
            let few = area.h <= TALL && area.w >= 3 && !self.is_plain(ground) && area != bounds;
            let row = |band: &Band| band.area == area;
            if few && !bands.iter().any(row) && new(places, area) {
                let room = self.room(area, frames);
                places.extend(self.tag(block, room));
            }
        }
        if self.known.state.focus {
            for (y, row) in (self.sheet.shown.y..).zip(rows.windows(2)) {
                for three in runs[row[0]..row[1]].windows(3) {
                    let area = Rect::new(three[0].x, y, three[2].end - three[0].x, 1);
                    let caret = Rect::new(three[1].x, y, three[1].end - three[1].x, 1);
                    let one = three[0].ground == three[2].ground && self.is_caret(caret);
                    if one && !self.is_plain(three[0].ground) && area != bounds && new(places, area)
                    {
                        let room = self.room(area, frames);
                        places.extend(self.typed(area, three[0].ground, caret.x, room));
                    }
                }
            }
        }
        self.form(blocks, frames, places);
        if places.len() > MOST_FOUND {
            places.clear();
        }
        if self.known.flags.clickable {
            self.counts((runs, rows), (bands, frames), before, places);
        }
        self.agree((runs, rows), bands, places);
        self.compare(places);
        for &place in places.iter() {
            match place.kind {
                Placed::Choice => self.lay_choice(place),
                _ => self.lay_place(place),
            }
        }
    }

    /// Notes which of the buttons and fields say something with their ground. The rest have only
    /// the grey that their app paints such things in, and the look has its own for those.
    fn compare(&self, places: &mut [Place]) {
        let PartState { pressed, disabled, .. } = self.known.state;
        for kind in [Placed::Control, Placed::Field] {
            let mut likes: Option<Color> = None;
            let mut differ = false;
            for place in places.iter_mut().filter(|place| place.kind == kind) {
                let over = self.on(self.capped(place.area));
                // a field lights up for the keyboard, and some do for the pointer
                let (lit, passing) = match kind {
                    Placed::Field => (self.has_keys(place), over),
                    _ => (over, false),
                };
                if pressed || disabled || passing || !self.reads(kind, place.area, place.ground) {
                    continue;
                }
                let first = place.first[usize::from(lit)].get_or_insert(place.ground);
                place.telling |= *first != place.ground;
                differ |= !lit && *likes.get_or_insert(place.ground) != place.ground;
            }
            if differ {
                let alike = places.iter_mut().filter(|place| place.kind == kind);
                alike.for_each(|place| place.telling = true);
            }
        }
    }

    /// The ground the library's own text field would have here.
    fn field(&self) -> Color {
        match self.theme.overlay_ground() == self.known.plain {
            true => self.theme.overlay_field(),
            false => self.theme.get(ThemeRole::Field),
        }
    }

    /// Whether the look's own grey can take the place of `ground` under the text at `area`: it
    /// is a grey too, and the text reads as well on the other.
    fn reads(&self, kind: Placed, area: Rect, ground: Color) -> bool {
        let theme = self.theme;
        let own = match kind {
            Placed::Field => self.field(),
            _ => theme.shapes.control.unwrap_or(self.known.plain),
        };
        let instead = if own.is_default() { theme.overlay_ground() } else { own };
        let (own, instead) = (ground.to_rgb(), instead.to_rgb());
        if !own.is_rgb() || !instead.is_rgb() {
            return false;
        }
        let parts = [own.r(), own.g(), own.b()];
        let hue = parts.into_iter().max().unwrap() - parts.into_iter().min().unwrap();
        let mut cells =
            (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
        hue <= GREY
            && cells.all(|(x, y)| {
                let Some(cell) = self.sheet.at(x, y).filter(|cell| cell.bg == ground) else {
                    return true;
                };
                let ink = if cell.fg.is_default() { theme.text } else { cell.fg }.to_rgb();
                let away = |from: Color| (ink.luma() - from.luma()).abs();
                cell.is_blank() || !ink.is_rgb() || away(instead) * 4 >= away(own) * 3
            })
    }

    /// What ends the rows of a list on a ground of its own. Where all rows have one, they are
    /// one block of colour to look at: that a click tells the rows apart makes them many.
    fn counts(
        &self,
        (runs, rows): (&[Run], &[usize]),
        (bands, frames): (&[Band], &[Frame]),
        before: &[Place],
        places: &mut Vec<Place>,
    ) {
        let top = self.sheet.shown.y;
        // one that goes on above or below in what is none is a column, or a selection
        let ends = |places: &[Place], Place { area, ground, .. }: Place, y: i32| {
            let row = usize::try_from(y - top).ok().and_then(|at| rows.get(at..at + 2));
            row.is_none_or(|row| {
                let touches =
                    |run: &&Run| run.ground == ground && run.x < area.right() && run.end > area.x;
                runs[row[0]..row[1]].iter().filter(touches).all(|run| {
                    let other = Rect::new(run.x, y, run.end - run.x, 1);
                    places.iter().any(|place| place.area == other)
                        || bands.iter().any(|band| band.area == other)
                })
            })
        };
        let first = places.len();
        for (y, row) in (top..).zip(rows.windows(2)) {
            for run in &runs[row[0]..row[1]] {
                let area = Rect::new(run.x, y, run.end - run.x, 1);
                if !(3..=MOST_ON_COUNT).contains(&area.w) || self.is_plain(run.ground) {
                    continue;
                }
                let count = self.count(area, run.ground, before, frames);
                let free = |place: &Place| {
                    ends(places, *place, y - 1)
                        && places.iter().all(|p| p.area.intersect(area).is_empty())
                        && self.free(area)
                };
                if let Some(place) = count.filter(free) {
                    places.push(place);
                }
            }
        }
        for at in (first..places.len()).rev() {
            if !ends(places, places[at], places[at].area.y + 1) {
                places.remove(at);
            }
        }
    }

    /// What looks the same is the same: of the grounds in one column all are badges, or none.
    fn agree(&self, (runs, rows): (&[Run], &[usize]), bands: &[Band], places: &mut Vec<Place>) {
        let badge = |place: &Place| matches!(place.kind, Placed::Badge | Placed::Count);
        let mut found = 0;
        while self.sheet.size.h > 1 && found != places.len() && places.iter().any(badge) {
            found = places.len();
            for (y, row) in (self.sheet.shown.y..).zip(rows.windows(2)) {
                for run in &runs[row[0]..row[1]] {
                    let area = Rect::new(run.x, y, run.end - run.x, 1);
                    if !(3..=MOST_ON_COUNT).contains(&area.w) || self.is_plain(run.ground) {
                        continue;
                    }
                    let inside = |other: Rect| other.intersect(area) == area;
                    if places.iter().any(|place| inside(place.area))
                        || bands.iter().any(|band| inside(band.area))
                    {
                        continue;
                    }
                    places.retain(|place| {
                        let Rect { x, .. } = place.area;
                        let column = x == run.x || place.area.right() == run.end;
                        !(badge(place) && place.ground == run.ground && column)
                    });
                }
            }
        }
    }

    /// A short text in the middle of its ground, behind the words of a row that is clicked as
    /// one, with nothing more behind it.
    fn count(
        &self,
        area: Rect,
        ground: Color,
        before: &[Place],
        frames: &[Frame],
    ) -> Option<Place> {
        let label = self.label(area)?;
        if label.left != label.right || !label.tight() || label.left == 0 {
            return None;
        }
        let room = self.room(area, frames);
        let row = Rect::new(room.x, area.y, room.w, 1);
        if !self.labelled(area, room) || !self.is_element(row, room) {
            return None;
        }
        let behind = self.sides(area, ground, room, true)?;
        let last = (area.right()..room.right())
            .all(|x| self.sheet.blank(x, area.y) || self.sheet.unlike(x, area.y, behind));
        let place = Place::new(Placed::Count, area, ground, behind);
        let known = |old: &Place| old.kind == Placed::Count && old.area == area;
        (last && (!self.selects() || before.iter().any(known))).then_some(place)
    }

    /// Whether there are words to the left of `area`, as beside a field of a form. A line's
    /// number is none.
    fn labelled(&self, area: Rect, room: Rect) -> bool {
        (room.x..area.x - 1).any(|x| self.sheet.ch(x, area.y).is_alphabetic())
    }

    /// Of a form whose one field is known, the others: in the same column, and like it beside
    /// a label.
    fn form(&self, blocks: &[Block], frames: &[Frame], places: &mut Vec<Place>) {
        let known = places.iter().find(|place| {
            let Place { kind, area, .. } = **place;
            kind == Placed::Field && area.h == 1 && self.labelled(area, self.room(area, frames))
        });
        let Some(&Place { area: known, .. }) = known else { return };
        for block in blocks.iter().filter(|block| block.area.x == known.x && block.area.w >= 4) {
            let Block { area, ground } = *block;
            if self.is_plain(ground) || places.len() > MOST_FOUND {
                continue;
            }
            for y in area.y..area.bottom() {
                let area = Rect::new(area.x, y, area.w, 1);
                let room = self.room(area, frames);
                let taken = places.iter().any(|p| !p.area.intersect(area).is_empty());
                if taken || !self.free(area) || !self.labelled(area, room) || self.selects() {
                    continue;
                }
                if let Some(behind) = self.sides(area, ground, room, true) {
                    places.push(Place::new(Placed::Field, area, ground, behind));
                }
            }
        }
    }

    /// The characters of one row of `area`.
    fn written(&self, area: Rect) -> impl DoubleEndedIterator<Item = char> {
        let at = move |x| if self.sheet.blank(x, area.y) { ' ' } else { self.sheet.ch(x, area.y) };
        (area.x..area.right()).map(at)
    }

    fn lay_place(&mut self, place: Place) {
        let Place { kind, area, ground, behind, .. } = place;
        let around = self.capped(area);
        let whole = around == self.sheet.bounds();
        let mut state = self.state(around, self.has_keys(&place));
        if whole {
            (state.hover, state.pressed) = (self.known.state.hover, self.known.state.pressed);
        }
        let plain = !place.telling && self.reads(kind, area, ground);
        // the ground of what is laid, in place of the one the cells have
        let own = if kind == Placed::Field && plain { self.field() } else { ground };
        let part = match kind {
            Placed::Field => Part::Field(own),
            Placed::Control if ground == self.theme.accent => Part::Button { ground, main: true },
            Placed::Control if plain => Part::Button { ground, main: false },
            Placed::Control => Part::Control(ground),
            Placed::Switch(on) => {
                Part::Mark { sign: Sign::Switch(on), ink: self.theme.text, ground }
            }
            // its colour is the widget's own
            Placed::Badge | Placed::Count if is_count(self.written(area)) => {
                Part::Count { ground, tight: false, own: true }
            }
            Placed::Badge | Placed::Count | Placed::Choice => Part::Badge(ground),
        };
        self.lay_as(part, around, behind, state, |shape| {
            if shape.stands == Some(own) {
                shape.stands = Some(ground);
                shape.blocks = shape.blocks.or((around != area).then_some(ground));
            }
        });
    }

    /// Whether what was found is what the keyboard is at.
    fn has_keys(&self, place: &Place) -> bool {
        let Place { kind, area, ground, .. } = *place;
        let whole = || self.capped(area) == self.sheet.bounds();
        self.known.state.focus
            && match kind {
                Placed::Field => {
                    whole() || self.caret_in(area, ground).is_some() || self.ringed(area)
                }
                Placed::Control => whole() || self.ringed(area),
                Placed::Switch(_) => whole(),
                Placed::Badge | Placed::Count | Placed::Choice => false,
            }
    }

    // ---- switches and choices

    /// A dot alone at one end of a short ground is the knob of a switch.
    fn switch(&self, run: &Run, y: i32) -> Option<Place> {
        let Run { x, end, ground, .. } = *run;
        let area = Rect::new(x, y, end - x, 1);
        let around = self.capped(area);
        if self.is_plain(ground) || !(4..=6).contains(&around.w) {
            return None;
        }
        let mut dots = (x..end).filter(|&x| !self.sheet.blank(x, y));
        let (dot, None) = (dots.next()?, dots.next()) else { return None };
        let (left, right) = (dot - around.x, around.right() - 1 - dot);
        let on = match self.sheet.ch(dot, y) {
            '●' | '⬤' | '○' if left <= 1 && right >= left + 2 => false,
            '●' | '⬤' if right <= 1 && left >= right + 2 => true,
            _ => return None,
        };
        let behind = if around == self.sheet.bounds() {
            self.known.behind?
        } else {
            let mut beside = [around.x - 1, around.right()]
                .into_iter()
                .filter(|x| (0..self.sheet.size.w).contains(x))
                .map(|x| self.sheet.at(x, y).filter(|cell| cell.is_blank()).map(|cell| cell.bg));
            let behind = beside.next()??;
            if beside.any(|other| other != Some(behind)) {
                return None;
            }
            behind
        };
        let certain = !self.sheet.alike(behind, ground) && self.free(around) && !self.selects();
        certain.then(|| Place::new(Placed::Switch(on), area, ground, behind))
    }

    /// The texts in the row `area`: two blanks end one.
    fn labels(&self, area: Rect) -> impl Iterator<Item = Range<i32>> + '_ {
        let y = area.y;
        let blank = move |x: i32| self.sheet.blank(x, y) || self.is_cap(x, y);
        let mut from = area.x;
        std::iter::from_fn(move || {
            let start = (from..area.right()).find(|&x| !blank(x))?;
            let ends = |x: &i32| blank(*x) && (x + 1 >= area.right() || blank(x + 1));
            let end = (start..area.right()).find(ends).unwrap_or(area.right());
            from = end;
            Some(start..end)
        })
    }

    /// Finds the choices between a few in row `y`: labels as far from one another on one
    /// ground, and one of them on another.
    fn choices(&self, row: &[Run], y: i32, frames: &[Frame], places: &mut Vec<Place>) {
        if row.len() < 2 || self.known.flags.captures_mouse {
            return;
        }
        let tall = self.sheet.size.h > 1;
        let apart = |run: &Run| self.is_plain(run.ground) || tall && run.ground == self.base;
        for runs in row.split(apart).filter(|runs| (2..=5).contains(&runs.len())) {
            let area = Rect::new(runs[0].x, y, runs[runs.len() - 1].end - runs[0].x, 1);
            let Some(ground) = self.track(area, runs) else { continue };
            let around = self.capped(area);
            let behind = if around == self.sheet.bounds() {
                self.known.behind.filter(|&behind| !self.sheet.alike(behind, ground))
            } else {
                self.sides(area, ground, self.room(area, frames), false)
            };
            let taken = places.iter().any(|place| !place.area.intersect(area).is_empty());
            if let Some(behind) = behind.filter(|_| !taken && self.free(around) && !self.selects())
            {
                places.push(Place::new(Placed::Choice, area, ground, behind));
            }
        }
    }

    /// The ground of those not chosen, if `runs` are the labels of a choice.
    fn track(&self, area: Rect, runs: &[Run]) -> Option<Color> {
        let labels = || self.labels(area);
        let ground = |label: &Range<i32>| self.sheet.ground(label.start, area.y);
        let count = labels().count();
        let over = |run: &Run| self.on(Rect::new(run.x, area.y, run.end - run.x, 1));
        let accent = self.theme.accent;
        let track = runs
            .iter()
            .filter(|run| run.ground != accent)
            .max_by_key(|run| {
                (labels().filter(|l| ground(l) == Some(run.ground)).count(), !over(run))
            })?
            .ground;
        // the chosen one, and maybe the one under the pointer
        let pieces = || runs.iter().filter(|run| run.ground != track);
        let held = match pieces().count() {
            1 => true,
            2 => pieces().filter(|run| over(run)).count() == 1,
            _ => false,
        };
        // of two, only the accent says which it is
        let told = count > 2 || pieces().any(|run| run.ground == accent);
        if !(2..=MOST_ON_ROW).contains(&count) || !held || !told {
            return None;
        }
        let padded = pieces().all(|run| {
            let own = Rect::new(run.x, area.y, run.end - run.x, 1);
            let label = self.label(own);
            label.is_some_and(|label| label.centred() && label.left > 0)
        });
        // as far apart all along, and no further from the ends
        let gaps = || labels().zip(labels().skip(1)).map(|(a, b)| b.start - a.end);
        let (least, most) = (gaps().min()?, gaps().max()?);
        let first = labels().next()?.start - area.x;
        let last = area.right() - labels().last()?.end;
        let even = most <= 8 && most - least <= 2 && first.max(last) <= most && first.min(last) > 0;
        // where the widget says what is clicked, each is something else
        let element = |x| (self.known.element)(Point::new(x, area.y));
        let each = || labels().map(|label| (element(label.start), element(label.end - 1)));
        let alone =
            each().all(|(from, to)| from == to) && each().zip(each().skip(1)).all(|(a, b)| a != b);
        let unsaid = count > 2 && (area.x..area.right()).all(|x| element(x) == element(area.x));
        (padded && even && (alone || unsaid)).then_some(track)
    }

    fn lay_choice(&mut self, place: Place) {
        let Place { area, ground, behind, .. } = place;
        // the greys of the look only where the text stays readable on them
        let reads = self.reads(Placed::Choice, area, ground);
        let rest = PartState::default();
        self.lay_as(Part::Trough(ground), self.capped(area), behind, rest, |shape| {
            if !reads {
                shape.fill = ground;
            }
        });
        let y = area.y;
        let mut from = area.x;
        let mut pieces = 0;
        // those not chosen reach as far as if they were, so that each stays in its place
        let mut pad = [1, 1];
        let piece = |sheet: &Sheet<'_>, label: &Range<i32>| {
            let own = sheet.ground(label.start, y).filter(|own| *own != ground)?;
            let on =
                |x: &i32| (area.x..area.right()).contains(x) && sheet.ground(*x, y) == Some(own);
            let left = (area.x..label.start).rev().take_while(on).last().unwrap_or(label.start);
            let right = (label.start..area.right()).take_while(on).last()? + 1;
            Some((own, Rect::new(left, y, right - left, 1)))
        };
        for label in self.labels(area) {
            if let Some((_, own)) = piece(&self.sheet, &label) {
                pieces += 1;
                pad = [label.start - own.x, own.right() - label.end];
            }
        }
        loop {
            let label = self.labels(Rect::new(from, y, area.right() - from, 1)).next();
            let Some(label) = label else { break };
            from = label.end;
            let own = piece(&self.sheet, &label);
            let at = match own {
                Some((_, at)) => self.capped(at),
                None => {
                    let [left, right] = [label.start - pad[0], label.end + pad[1]];
                    Rect::new(left, y, right - left, 1).intersect(area)
                }
            };
            let hover = self.on(at);
            let current = own.is_some() && (pieces == 1 || !hover);
            let state = PartState { current, hover: hover && reads, ..rest };
            let on = own.map_or(ground, |(own, _)| own);
            self.lay_as(Part::Segment(on), at, ground, state, |shape| {
                // its text is of a colour that goes with this one
                if own.is_some() {
                    (shape.fill, shape.fill_alpha) = (on, 255);
                }
            });
        }
    }

    /// What was found at the last paint, if it is still there: a caret, a selection or another
    /// colour does not make it something else.
    fn still(&self, place: &Place) -> Option<Place> {
        let Place { area, .. } = *place;
        if !self.free(area) {
            return None;
        }
        let shown = area.intersect(self.sheet.shown);
        if shown.is_empty() {
            return Some(*place);
        }
        let selected = || self.selects().then_some(*place);
        let row = |y| (self.sheet.ground(shown.x, y), self.sheet.ground(shown.right() - 1, y));
        let ground = match row(shown.y) {
            (Some(first), Some(last)) if first == last => first,
            (first, last) if [first, last].contains(&Some(place.ground)) => place.ground,
            _ => return selected(),
        };
        let bounds = self.sheet.bounds();
        let whole = area == bounds;
        // what it lies on may have another colour by now, as a card that has the keyboard
        let beside = || {
            let near = self.capped(area);
            let shows = |&x: &i32| self.sheet.shown.contains(x, shown.y);
            let mut sides = [near.x - 1, near.right()]
                .into_iter()
                .filter(shows)
                .filter_map(|x| self.sheet.ground(x, shown.y));
            let first = sides.next()?;
            sides.all(|side| side == first).then_some(first)
        };
        let behind = if whole { self.known.behind? } else { beside().unwrap_or(place.behind) };
        let ends = |y| {
            let (first, last) = row(y);
            first == Some(ground) || last == Some(ground)
        };
        let outside = |x, y| !self.sheet.shown.contains(x, y) || self.sheet.unlike(x, y, ground);
        let apart = |y| outside(area.x - 1, y) && outside(area.right(), y);
        let stands = !self.is_plain(ground)
            && !self.sheet.alike(ground, behind)
            && (shown.y..shown.bottom()).all(|y| ends(y) && apart(y));
        if stands { Some(Place { ground, behind, ..*place }) } else { selected() }
    }

    /// What a widget of a few rows is when all of it has one ground.
    fn whole(&self, blocks: &[Block]) -> Option<Place> {
        let area = self.sheet.bounds();
        let behind = self.known.behind?;
        let ground = blocks.iter().max_by_key(|b| b.area.w * b.area.h)?.ground;
        let alike = self.sheet.alike(ground, behind);
        if self.is_plain(ground) || alike || self.sheet.shown != area {
            return None;
        }
        let own = |x, y| self.sheet.ground(x, y) == Some(ground);
        let cells = || (0..area.h).flat_map(|y| (0..area.w).map(move |x| (x, y)));
        let foreign = cells().filter(|&(x, y)| !own(x, y)).count();
        let place = |kind| Some(Place::new(kind, area, ground, behind));
        let caret = self.caret_in(area, ground);
        if self.known.state.focus
            && let Some(at) = caret
        {
            let typed = foreign <= 2 && self.has_room(Rect::new(0, at.y, area.w, 1), at.x);
            return if typed && !self.selects() { place(Placed::Field) } else { None };
        }
        if foreign > 0 || self.selects() {
            return None;
        }
        if self.is_field(area, ground) {
            return place(Placed::Field);
        }
        // one that keeps the mouse while a button is held selects text in itself
        let Flags { clickable, captures_mouse, .. } = self.known.flags;
        let label = self.label(area)?;
        match () {
            () if captures_mouse || !label.centred() || label.left == 0 => None,
            () if clickable => place(Placed::Control),
            () if area.h == 1 && label.tight() => place(Placed::Badge),
            () => None,
        }
    }

    /// What a ground with room on both sides is.
    fn tag(&self, block: &Block, room: Rect) -> Option<Place> {
        let Block { area, ground } = *block;
        let behind = self.apart(area, ground, room)?;
        let place = |kind| Some(Place::new(kind, area, ground, behind));
        if self.is_field(area, ground) {
            return if self.selects() { None } else { place(Placed::Field) };
        }
        if self.waits(area, room) {
            return place(Placed::Field);
        }
        let label = self.label(area)?;
        if !label.centred() || label.left == 0 || self.selects() {
            return None;
        }
        let Flags { clickable, captures_mouse, .. } = self.known.flags;
        let mut around = (area.y..area.bottom()).flat_map(|y| {
            (room.x..room.right())
                .filter(move |x| !(area.x..area.right()).contains(x))
                .map(move |x| (x, y))
        });
        let mut others = 0;
        let alone = around.all(|(x, y)| {
            let plain = !self.sheet.unlike(x, y, behind);
            others += i32::from(!plain);
            !plain || self.sheet.blank(x, y) || self.is_ring(x, y) || self.is_cap(x, y)
        });
        // the only thing in a row that keeps the mouse may be a text field
        let typed = captures_mouse && self.sheet.size.h == 1 && alone && others == 0;
        match () {
            () if typed => None,
            () if clickable && alone => place(Placed::Control),
            () if area.h == 1 && label.tight() => place(Placed::Badge),
            () => None,
        }
    }

    /// What `area` lies on, if it stands apart from all beside it: running text leaves one
    /// blank between words, so there are two, or the end of a widget one row high.
    fn apart(&self, area: Rect, ground: Color, room: Rect) -> Option<Color> {
        let pad = |x, y| self.sheet.blank(x, y) || self.is_ring(x, y);
        let rows = area.y..area.bottom();
        if !rows.clone().all(|y| pad(area.x, y) && pad(area.right() - 1, y)) {
            return None;
        }
        let behind = self.beside(area, ground, room, false)?;
        // with a text beside it on what would be behind it, and then its own ground again, it
        // is the one behind, and that text the tag
        let between = |step: i32, from: i32| {
            let mut texts = false;
            let mut x = from;
            while self.sheet.ground(x, area.y) == Some(behind) {
                texts |= !(self.sheet.blank(x, area.y) || self.is_cap(x, area.y));
                x += step;
            }
            texts && self.sheet.ground(x, area.y) == Some(ground)
        };
        (!between(-1, area.x - 1) && !between(1, area.right())).then_some(behind)
    }

    /// [`Guess::apart`] without a look at what is on it.
    fn beside(&self, area: Rect, ground: Color, room: Rect, field: bool) -> Option<Color> {
        // the rows above and below have it neither
        let ends = [area.x, area.right() - 1];
        let clear = [area.y - 1, area.bottom()].into_iter().all(|y| {
            ends.into_iter()
                .all(|x| !self.sheet.shown.contains(x, y) || self.sheet.unlike(x, y, ground))
        });
        if clear { self.sides(area, ground, room, field) } else { None }
    }

    /// What `area` lies on, by what is to its left and right. A `field` beside its label may go
    /// to the end of the row, or have a sign there.
    fn sides(&self, area: Rect, ground: Color, room: Rect, field: bool) -> Option<Color> {
        let one_row = self.sheet.size.h == 1;
        let labelled = field && area.h == 1 && self.labelled(area, room);
        // up to a frame that is there
        let framed = room != self.sheet.bounds();
        let inside = |x| (room.x..room.right()).contains(&x);
        let mut behind = None;
        for y in area.y..area.bottom() {
            for (x, next) in [(area.x - 1, area.x - 2), (area.right(), area.right() + 1)] {
                let ends = labelled && x >= area.right();
                if !inside(x) {
                    if one_row || framed || ends { continue } else { return None }
                }
                let cell = self.sheet.at(x, y)?;
                let ring = self.is_ring(x, y) || self.is_cap(x, y);
                if !(cell.is_blank() || ring) || *behind.get_or_insert(cell.bg) != cell.bg {
                    return None;
                }
                if !(one_row || ring || ends) && inside(next) && !self.sheet.blank(next, y) {
                    return None;
                }
            }
        }
        behind.filter(|&behind| !self.sheet.alike(behind, ground))
    }

    /// The ground at `area` has a caret in it: it is typed into, if it stands apart.
    fn typed(&self, area: Rect, ground: Color, caret: i32, room: Rect) -> Option<Place> {
        let behind = self.beside(area, ground, room, true)?;
        // a line of an editor has others above and below it, on the ground beside it
        let clear = |y| {
            (area.x..area.right()).all(|x| {
                self.sheet.at(x, y).is_none_or(|cell| {
                    cell.bg != behind || cell.is_blank() || cell.is_box_drawing()
                })
            })
        };
        let typed = area.w >= 4
            && (self.sheet.size.h == 1 || clear(area.y - 1) && clear(area.bottom()))
            && self.has_room(area, caret)
            && !self.selects();
        typed.then_some(Place::new(Placed::Field, area, ground, behind))
    }

    /// Whether the row at `area` is a text that begins at the left and can go on, or has the
    /// caret behind its end: a letter picked out in a button's label is neither.
    fn has_room(&self, area: Rect, caret: i32) -> bool {
        let ring = |x| (x == area.x || x == area.right() - 1) && self.is_ring(x, area.y);
        let text = |x: &i32| *x != caret && !self.sheet.blank(*x, area.y) && !ring(*x);
        let first = (area.x..area.right()).find(text);
        let last = (area.x..area.right()).rev().find(text);
        let (Some(first), Some(last)) = (first, last) else { return true };
        caret > last || area.right() - 1 - last > first - area.x + 1
    }

    /// Whether a ground is the one the theme has for fields, with what is typed at its left.
    fn is_field(&self, area: Rect, ground: Color) -> bool {
        let theme = self.theme;
        let field = match self.known.outline {
            Some(_) => Some(theme.overlay_field()),
            None => theme.field.filter(|&field| field != theme.panel_bg),
        };
        if field != Some(ground) || ground.is_default() || area.w < 8 || area.h > 1 {
            return false;
        }
        let text = |x: &i32| !self.sheet.blank(*x, area.y);
        let last = (area.x..area.right()).rev().find(text);
        let first = (area.x..area.right()).find(text);
        match (first, last) {
            (Some(first), Some(last)) => {
                first - area.x <= 2 && area.right() - 1 - last > first - area.x + 1
            }
            _ => true,
        }
    }

    /// Whether a ground that stands apart is to be typed into, though it has no caret yet: it is
    /// alone beside its label in what takes the keyboard, with a text that has room to go on.
    fn waits(&self, area: Rect, room: Rect) -> bool {
        // with the keyboard it would have a caret, and what has none then is a cell picked out
        let may = self.known.flags.focusable && !self.known.state.focus;
        if !may || area.h > 1 || area.w < 12 || !self.labelled(area, room) || self.selects() {
            return false;
        }
        let Some(label) = self.label(area) else { return false };
        let mut beside = [area.y - 1, area.y + 1]
            .into_iter()
            .flat_map(|y| (room.x..room.right()).map(move |x| (x, y)))
            .chain((area.right()..room.right()).map(|x| (x, area.y)));
        label.left <= 2
            && label.right * 3 >= area.w
            && beside.all(|(x, y)| self.sheet.at(x, y).is_none_or(Cell::is_blank))
    }

    fn is_caret(&self, area: Rect) -> bool {
        let wide = || self.sheet.at(area.x + 1, area.y).is_some_and(Cell::is_pad);
        area.w == 1 || area.w == 2 && wide()
    }

    /// The caret in a ground: the one cell unlike it, or a thin bar in the accent.
    fn caret_in(&self, area: Rect, ground: Color) -> Option<Point> {
        let accent = self.theme.accent;
        let mut found = None;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let cell = self.sheet.at(x, y)?;
                let caret =
                    cell.bg != ground && !cell.is_pad() || cell.ch() == '▏' && cell.fg == accent;
                if caret && found.replace(Point::new(x, y)).is_some() {
                    return None;
                }
            }
        }
        found
    }

    /// Half blocks in the accent, which some put beside what has the keyboard.
    fn is_ring(&self, x: i32, y: i32) -> bool {
        let cell = self.sheet.at(x, y);
        cell.is_some_and(|c| c.fg == self.theme.accent && matches!(c.ch(), '▌' | '▐'))
    }

    /// A half block that goes on with the ground beside it, as its rounded end.
    fn is_cap(&self, x: i32, y: i32) -> bool {
        self.sheet.at(x, y).is_some_and(|cell| {
            let beside = match cell.ch() {
                '▐' => x + 1,
                '▌' => x - 1,
                _ => return false,
            };
            cell.fg != cell.bg && self.sheet.ground(beside, y) == Some(cell.fg)
        })
    }

    /// `area` with the caps at its ends.
    fn capped(&self, area: Rect) -> Rect {
        let all = |x, cap| {
            (area.y..area.bottom()).all(|y| self.sheet.ch(x, y) == cap && self.is_cap(x, y))
        };
        let (left, right) = (all(area.x - 1, '▐'), all(area.right(), '▌'));
        let (left, right) = (i32::from(left), i32::from(right));
        Rect::new(area.x - left, area.y, area.w + left + right, area.h)
    }

    fn ringed(&self, area: Rect) -> bool {
        let y = area.y;
        let pair = |left, right| self.sheet.ch(left, y) == '▌' && self.sheet.ch(right, y) == '▐';
        pair(area.x, area.right() - 1) || pair(area.x - 1, area.right())
    }

    /// The text on `area`, if there is one alone, in at most two colours.
    fn label(&self, area: Rect) -> Option<Label> {
        let mut label: Option<Label> = None;
        let mut inks: [Option<Color>; 2] = [None; 2];
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let cell = self.sheet.at(x, y)?;
                if cell.is_blank() || self.is_ring(x, y) && (x == area.x || x == area.right() - 1) {
                    continue;
                }
                // lines, bars and graphs are not text, nor is a picture
                if matches!(cell.ch(), '\u{2500}'..='\u{259F}' | '\u{2800}'..='\u{28FF}')
                    || cell.place().is_some()
                {
                    return None;
                }
                if !inks.contains(&Some(cell.fg)) && !cell.is_pad() {
                    *inks.iter_mut().find(|ink| ink.is_none())? = Some(cell.fg);
                }
                match &mut label {
                    None => {
                        label = Some(Label { row: y, first: x, last: x, left: 0, right: 0 });
                    }
                    // two blanks end a text
                    Some(label) if label.row != y || x - label.last > 2 => return None,
                    Some(label) => label.last = x,
                }
            }
        }
        let mut label = label?;
        (label.left, label.right) = (label.first - area.x, area.right() - 1 - label.last);
        Some(label)
    }

    // ---- signs

    /// Chevrons at either end of a button's text, and before the text of a list's rows.
    fn signs(&mut self, scratch: &mut Scratch) {
        for place in &scratch.places {
            let Some(label) = self.label(place.area).filter(|_| place.kind == Placed::Control)
            else {
                continue;
            };
            let Label { row, mut first, mut last, .. } = label;
            let mut signs = [None; 2];
            if first == last
                && let Some(sign) = self.sheet.at(first, row).and_then(|cell| self.sign_of(cell))
            {
                self.sign((sign, Rect::new(place.area.x, row, place.area.w, 1)));
                continue;
            }
            if last - first >= 2 {
                signs[0] = self.sign_at(first, row);
                if self.sheet.blank(last - 1, row)
                    && let Some(sign) = self.sheet.at(last, row).and_then(|cell| self.sign_of(cell))
                {
                    signs[1] = Some((sign, Rect::new(last, row, 1, 1)));
                }
            }
            let around = self.capped(place.area);
            let by = (around.right() - 1 - last) - (first - around.x);
            if let Some((_, at)) = signs[0] {
                first = at.right() + 1;
            }
            if signs[1].is_some() {
                last -= 2;
            }
            let run = Rect::new(first, row, last + 1 - first, 1);
            // in the middle of its cells, but for the half column these can't have
            let by =
                if by.abs() == 1 && self.label_from(run, by, &mut scratch.line) { by } else { 0 };
            for (sign, at) in signs.into_iter().flatten() {
                // in the middle of its own cells and the one it is drawn half into
                self.sign((sign, Rect::new(at.x + by.min(0), at.y, at.w + by.abs(), 1)));
            }
        }
        let Flags { clickable, captures_mouse, .. } = self.known.flags;
        if !clickable {
            return;
        }
        let (bounds, shown) = (self.sheet.bounds(), self.sheet.shown);
        use Sign::{ChevronDown, ChevronLeft, ChevronRight, ChevronUp};
        // what is not one thing to click is no tick box, but maybe a field with such a text
        let whole = bounds.h == 1 && !captures_mouse && scratch.places.is_empty();
        for y in shown.y..shown.bottom() {
            let mut cells = self.sheet.row(y).iter().zip(shown.x..);
            let barred = |x| x == shown.x && self.is_bar(x, y);
            let first = cells.find(|(cell, x)| !cell.is_blank() && !barred(*x));
            let Some((_, mut x)) = first else { continue };
            // a tree has a tick box behind the chevron
            for _ in 0..2 {
                let Some((sign, at)) = self.sign_at(x, y) else { break };
                // before the text of a row these are text, as in a diff
                let chevron = [ChevronUp, ChevronDown, ChevronLeft, ChevronRight].contains(&sign);
                let ticked = matches!(sign, Sign::Check(_) | Sign::Radio(_));
                if !chevron && !ticked {
                    break;
                }
                let area = Rect::new(x, y, shown.right() - x, 1);
                let own = area.w >= 4 && self.is_element(area, bounds) || ticked && whole;
                if !own || !self.free(area) {
                    break;
                }
                self.sign((sign, at));
                x = at.right() + 1;
                if ticked {
                    break;
                }
            }
        }
    }

    /// Draws the text that the cells of `run` have, of one ink and weight, half a column to the
    /// left or right of them, as `by` says. Answers whether that was done.
    fn label_from(&mut self, run: Rect, by: i32, line: &mut String) -> bool {
        if self.texts.is_none() || run.is_empty() {
            return false;
        }
        let Some(own) = self.sheet.at(run.x, run.y).copied() else { return false };
        line.clear();
        for x in run.x..run.right() {
            let Some(cell) = self.sheet.at(x, run.y).filter(|cell| cell.bg == own.bg) else {
                return false;
            };
            if !cell.is_blank() && (cell.fg, cell.style()) != (own.fg, own.style()) {
                return false;
            }
            cell.write_to(line);
        }
        let bold = own.style() == Style::BOLD;
        if !(bold || own.style() == Style::NONE) || !free_text::is_drawable(line) {
            return false;
        }
        let cells = self.on_screen(run);
        let shown = self.on_screen(self.sheet.shown);
        let ground = if own.bg.is_default() { self.known.under.theme } else { own.bg };
        let Some(texts) = &mut self.texts else { return false };
        let mut shape = free_text::moved(cells, by as f32 / 2.0);
        (shape.fill, shape.stands) = (own.fg, Some(ground));
        (shape.text.id, shape.text.bold) = (texts.keep(line), bold);
        self.list.extend(shape.clipped(shown));
        true
    }

    /// The sign before a text that begins at `x`, one blank between them.
    fn sign_at(&self, x: i32, y: i32) -> Option<(Sign, Rect)> {
        // with something joined to it, it is another character
        let cell = self.sheet.at(x, y).filter(|cell| cell.cluster().is_none())?;
        let (sign, w) = match cell.ch() {
            '☐' => (Sign::Check(false), 1),
            '☑' => (Sign::Check(true), 1),
            open @ ('[' | '(') => {
                let [inner, close] = [x + 1, x + 2].map(|x| self.sheet.at(x, y));
                let (inner, close) = (inner?, close?);
                if inner.bg != cell.bg || close.bg != cell.bg {
                    return None;
                }
                let sign = match (open, inner.ch(), close.ch()) {
                    ('[', ' ', ']') => Sign::Check(false),
                    ('[', 'x' | 'X' | '✓' | '✔', ']') => Sign::Check(true),
                    ('(', ' ', ')') => Sign::Radio(false),
                    ('(', '•' | '●', ')') => Sign::Radio(true),
                    _ => return None,
                };
                (sign, 3)
            }
            _ => (self.sign_of(cell)?, 1),
        };
        let wide = self.sheet.at(x + w, y).is_some_and(Cell::is_pad);
        let w = w + i32::from(wide);
        let before_text = self.sheet.blank(x + w, y)
            && self.sheet.at(x + w + 1, y).is_some_and(|cell| !cell.is_blank());
        before_text.then(|| (sign, Rect::new(x, y, w, 1)))
    }

    fn sign_of(&self, cell: &Cell) -> Option<Sign> {
        if cell.cluster().is_some() {
            return None;
        }
        let sign = Sign::of(cell.ch().encode_utf8(&mut [0; 4]))?;
        sign.is_drawn(self.known.under.masks).then_some(sign)
    }

    fn sign(&mut self, (sign, area): (Sign, Rect)) {
        let mut cells = (area.x..area.right()).filter_map(|x| self.sheet.at(x, area.y));
        let Some(cell) = cells.find(|cell| !cell.is_blank()).copied() else { return };
        let part = Part::Mark { sign, ink: cell.fg, ground: cell.bg };
        self.lay_as(part, area, cell.bg, PartState::default(), |shape| {
            // a box alone leaves the characters in it
            shape.every = shape.kind == Kind::Box;
        });
    }
}

/// The quarters of a row that a character of a thumb fills, from the top: first and last.
fn thumb(ch: char) -> Option<(u8, u8)> {
    Some(match ch {
        '⣿' | '█' | '▐' | '┃' => (0, 3),
        '⣶' => (1, 3),
        '⣤' => (2, 3),
        '⣀' => (3, 3),
        '⠉' => (0, 0),
        '⠛' => (0, 1),
        '⠿' => (0, 2),
        _ => return None,
    })
}

fn is_braille(ch: char) -> bool {
    matches!(ch, '\u{2801}'..='\u{28FF}')
}

fn is_block(ch: char) -> bool {
    matches!(ch, '\u{2580}'..='\u{259F}') || is_braille(ch)
}

#[cfg(test)]
mod tests;
