//! Free text: lines that stand at a place finer than the cells where the terminal can draw them
//! there (docs/PICTURE-PROTOCOL.md, A.10). The cells nearest to that place have the text too.

use std::collections::HashMap;
use std::sync::Arc;

use super::{CellBuffer, Kind, Seen, Shape, Style, width};
use crate::Rect;

/// Most texts of a screen that are drawn at their places, how long one of them may be, and all
/// of them together: beyond that a text stays in its cells.
pub const MOST_TEXTS: usize = 1024;
pub const LONGEST: usize = 256;
pub const MOST_BYTES: usize = 32_768;

/// Which point of a line stands at the place it is given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    Start,
    Middle,
    End,
}

impl Anchor {
    /// Where a line of `columns` begins whose anchor is at `x`.
    pub(crate) fn begin(self, x: f32, columns: i32) -> f32 {
        match self {
            Self::Start => x,
            Self::Middle => x - columns as f32 / 2.0,
            Self::End => x - columns as f32,
        }
    }
}

/// Names a text of [`FreeTexts`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextId {
    at: u32,
    /// How many others had that place before it.
    version: u32,
}

/// What a shape of [`Kind::Text`] has that others don't. Its place is [`Shape::seen`], its
/// colour `fill`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FreeText {
    pub id: TextId,
    pub anchor: Anchor,
    pub bold: bool,
    /// The cells that have the text, none of them cut away.
    pub cells: Rect,
    /// It is read in its cells alone, which are painted as any others.
    pub plain: bool,
}

struct Kept {
    version: u32,
    free: bool,
    text: Arc<str>,
}

/// The free texts of a screen, each once however many shapes name it, so that one that only
/// moves needs no memory.
#[derive(Default)]
pub(crate) struct FreeTexts {
    kept: Vec<Kept>,
    places: HashMap<Arc<str>, u32>,
}

impl FreeTexts {
    pub fn keep(&mut self, text: &str) -> TextId {
        if let Some(&at) = self.places.get(text) {
            return TextId { at, version: self.kept[at as usize].version };
        }
        let text: Arc<str> = text.into();
        let at = self.kept.iter().position(|kept| kept.free).unwrap_or(self.kept.len());
        let version = self.kept.get(at).map_or(0, |kept| kept.version.wrapping_add(1));
        let kept = Kept { version, free: false, text: text.clone() };
        match self.kept.get_mut(at) {
            Some(place) => *place = kept,
            None => self.kept.push(kept),
        }
        self.places.insert(text, at as u32);
        TextId { at: at as u32, version }
    }

    pub fn get(&self, id: TextId) -> Option<&Arc<str>> {
        let kept = self.kept.get(id.at as usize)?;
        (kept.version == id.version && !kept.free).then_some(&kept.text)
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Lets go of what none of `shapes` names.
    pub fn sweep<'a>(&mut self, shapes: impl Iterator<Item = &'a Shape>) {
        self.kept.iter_mut().for_each(|kept| kept.free = true);
        for shape in shapes.filter(|shape| shape.kind == Kind::Text) {
            let id = shape.text.id;
            if let Some(kept) = self.kept.get_mut(id.at as usize)
                && kept.version == id.version
            {
                kept.free = false;
            }
        }
        let kept = &self.kept;
        self.places.retain(|_, at| !kept[*at as usize].free);
    }
}

/// The shape of a line that `cells`, one row of them, have, drawn `by` columns to the right of
/// them: with its id, colour and ground still to be given.
pub(crate) fn moved(cells: Rect, by: f32) -> Shape {
    let left = cells.x as f32 + by;
    // its cells are in the area too, or they would show it a second time
    let first = (left.floor() as i32).min(cells.x);
    let end = ((left + cells.w as f32).ceil() as i32).max(cells.right());
    Shape {
        kind: Kind::Text,
        area: Rect::new(first, cells.y, end - first, cells.h),
        seen: Seen { x: left - first as f32, ..Seen::default() },
        text: FreeText { cells, ..FreeText::default() },
        ..Shape::default()
    }
}

/// Whether the terminal takes `line` as a free text.
pub(crate) fn is_drawable(line: &str) -> bool {
    (1..=LONGEST).contains(&line.len()) && !line.chars().any(char::is_control)
}

/// Works out which texts of `list` may be drawn at their places: those the cells show as they
/// were written. One that something was painted over, that was lit up or lies on a ground of its
/// cells' own would be there twice, or not at all.
pub(crate) fn settle(list: &mut [Shape], texts: &FreeTexts, cells: &CellBuffer) {
    let (mut room, mut bytes) = (MOST_TEXTS, MOST_BYTES);
    // mostly nothing but texts comes after a text
    let end = list.iter().rposition(|shape| shape.kind != Kind::Text).map_or(0, |at| at + 1);
    for at in 0..list.len() {
        if list[at].kind != Kind::Text {
            continue;
        }
        let over = list.get(at + 1..end).unwrap_or_default();
        let line = texts.get(list[at].text.id).filter(|line| room > 0 && line.len() <= bytes);
        let drawn = line.is_some_and(|line| shows(cells, &list[at], line, over));
        if let Some(line) = line.filter(|_| drawn) {
            room -= 1;
            bytes -= line.len();
        }
        list[at].text.plain = !drawn;
    }
}

/// Whether `cells` have `line` as `shape` says it, but for where one of the shapes `over` it
/// hides it.
fn shows(cells: &CellBuffer, shape: &Shape, line: &str, over: &[Shape]) -> bool {
    let (area, run) = (shape.area, shape.text.cells);
    let meets = |s: &&Shape| {
        s.kind != Kind::Text
            && (s.covers() || s.blocks.is_some())
            && !s.area.intersect(area).is_empty()
    };
    // only a box hides both the text and its cells
    let hides = |s: &Shape| s.kind == Kind::Box && s.fill_alpha == 255 && s.stands.is_some();
    if !over.iter().filter(meets).all(hides) {
        return false;
    }
    let hidden = |x: i32, y: i32| over.iter().filter(meets).any(|s| s.area.contains(x, y));
    // its own ground stays in its cells, so what hangs off them needs the same one there
    let grounded =
        |x: i32, y: i32| cells.get(x, y).is_some_and(|cell| Some(cell.bg) == shape.stands);
    let around = (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)));
    let mut around = around.filter(|&(x, y)| !run.contains(x, y));
    if !around.all(|(x, y)| grounded(x, y) || hidden(x, y)) {
        return false;
    }
    let row = area.intersect(run);
    if row.is_empty() {
        return true;
    }
    let style = if shape.text.bold { Style::BOLD } else { Style::NONE };
    let weight = Style::BOLD.with(Style::FAINT);
    let mut x = run.x;
    let mut rest = line;
    while !rest.is_empty() {
        let (length, columns) = width::unit(rest);
        let (unit, after) = rest.split_at(length);
        rest = after;
        // what takes no cell is not in the cells
        let Some(c) = unit.chars().next().filter(|_| columns > 0) else { continue };
        let cluster = (unit.len() > c.len_utf8()).then_some(unit);
        let whole = x >= row.x && x + columns <= row.right();
        for at in x.max(row.x)..(x + columns).min(row.right()) {
            let Some(cell) = cells.get(at, run.y) else { return false };
            let blank = cell.ch() == ' ' && !cell.is_pad() && cell.place().is_none();
            let own = match () {
                // of a wide character cut in two the cells have neither half
                () if !whole || unit == " " => blank,
                () if at == x => cell.ch() == c && cell.cluster() == cluster,
                () => cell.is_pad(),
            };
            let look = match blank {
                true => cell.style().without(weight) == Style::NONE,
                false => cell.fg == shape.fill && cell.style() == style,
            };
            if !(own && look && Some(cell.bg) == shape.stands || hidden(at, run.y)) {
                return false;
            }
        }
        x += columns;
    }
    true
}

#[cfg(test)]
mod tests;
