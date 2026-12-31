//! An app's own pictures of what it drags, on the screen's cells around the pointer: for as long
//! as the drag is QxTui's own, where the terminal shows pictures as they are.

use super::{Drag, DragPicture, fitting};
use crate::core::pictures::{Graphics, Picture};
use crate::core::{App, Ui};
use crate::render::Over;
use crate::terminal::pictures::{Colors, Format, Still};
use crate::{Point, Rect, Size};

/// A pixel with less alpha changes nothing one sees: a cell with no other is the page's.
const FAINT: u8 = 10;

/// A pixel with less lets most of what is under it through, as a soft shadow does.
const SOLID: u8 = 128;

/// The part of a cell, one in so many, that has to be solid for the picture to take the cell from
/// a text or a picture: a corner that only just reaches into it would leave a hole beside it.
const CORNER: usize = 16;

/// The most cells a picture has either way, and the farthest it begins from the pointer.
const MOST: i64 = 250;

/// The pictures of one drag, as far as they were needed.
#[derive(Default)]
pub(in crate::core::ui) struct OnCells {
    /// The cells they are laid out for; `None` where the look in cells has to do.
    cell: Option<Size>,
    made: Vec<Made>,
    /// Which of `made` is at the pointer: the last that fitted and had come to the terminal.
    shown: Option<usize>,
}

struct Made {
    /// Its place among the drag's pictures; `None` for one of an earlier look.
    index: Option<usize>,
    picture: Picture,
    laid: Laid,
}

/// A picture on whole cells, the pointer in the middle of one.
#[derive(Debug, PartialEq, Eq)]
struct Laid {
    /// The cells it lies on, counted from the pointer's.
    area: Rect,
    /// How much of it shows in each of them, row by row.
    shows: Vec<Shows>,
}

/// How much of a picture shows in a cell, which can't hold it beside what the page has there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::core::ui) enum Shows {
    Nothing,
    /// Its shadow, or the tip of a corner: too little to take a text or a picture away for.
    Little,
    Enough,
}

impl OnCells {
    /// Whether nothing else is to be painted at the pointer. The picture itself may still be on
    /// its way there.
    pub fn takes_over(&self) -> bool {
        self.cell.is_some()
    }

    /// The drag has another look: what is at the pointer stays until the terminal has a picture
    /// of that.
    pub fn renew(&mut self) {
        let last = self.shown.map(|at| self.made.swap_remove(at));
        self.made.clear();
        self.made.extend(last.map(|last| Made { index: None, ..last }));
        self.shown = self.shown.map(|_| 0);
    }

    /// The picture with the pointer at `at`: which one, the cells it lies on, and how much of it
    /// shows in one.
    pub fn at(&self, at: Point) -> Option<(u32, Rect, impl Fn(i32, i32) -> Shows)> {
        let Made { picture, laid, .. } = &self.made[self.shown?];
        let (x, y) = (at.x.saturating_add(laid.area.x), at.y.saturating_add(laid.area.y));
        let area = Rect { x, y, ..laid.area };
        let shows = move |x: i32, y: i32| match area.contains(x, y) {
            true => laid.shows[((y - area.y) * area.w + x - area.x) as usize],
            false => Shows::Nothing,
        };
        Some((picture.id().0, area, shows))
    }

    /// The same picture over the cells of a terminal whose cells are of `device` pixels, held at
    /// the very pixel the pointer is at: the cells it is seen in, and how it lies there. `None`
    /// where the terminal hasn't got it by a number, or it is too large for a record.
    pub fn over(&self, drag: &Drag, device: (u16, u16)) -> Option<(Rect, Over)> {
        let Made { picture, laid: Laid { area, .. }, .. } = &self.made[self.shown?];
        let cell = self.cell.filter(|_| picture.is_shared())?;
        let (at, pixel) = (drag.at(), drag.pixel());
        let (x, columns, left, width) =
            along(at.x, pixel.map(|p| p.x), (area.x, area.w), cell.w, device.0)?;
        let (y, rows, top, height) =
            along(at.y, pixel.map(|p| p.y), (area.y, area.h), cell.h, device.1)?;
        let picture = picture.id().0;
        let over = Over { picture, x: left, y: top, width, height, made_for: device };
        Some((Rect::new(x, y, columns, rows), over))
    }
}

/// One way across the screen: the cells that a picture laid out on `cells` of them, the first
/// counted from the pointer's, is seen in when it is held at the pointer's own pixel and not in
/// the middle of its cell, then its first pixel from there and how long it is, both in cells of
/// `device` pixels. `at` is the pointer's cell and `pixel` its pixel, both of the whole screen,
/// where a cell has `cell` of them.
fn along(
    at: i32,
    pixel: Option<i32>,
    (first, cells): (i32, i32),
    cell: i32,
    device: u16,
) -> Option<(i32, i32, i16, u16)> {
    let middle = cell / 2;
    let inside = pixel.map_or(middle, |pixel| pixel.saturating_sub(at.saturating_mul(cell)));
    let off = i64::from(inside.clamp(0, cell - 1) - middle);
    let (cell, long) = (i64::from(cell), i64::from(device));
    // to the nearest of the display's pixels
    let off = (2 * off * long + cell).div_euclid(2 * cell);
    let from = at.saturating_add(first).saturating_sub(i32::from(off < 0));
    let reach = cells + i32::from(off != 0);
    let start = i16::try_from(off.rem_euclid(long)).ok()?;
    Some((from, reach, start, u16::try_from(i64::from(cells) * long).ok()?))
}

impl<A: App> Ui<A> {
    /// Before a frame: has the terminal hold the picture for what a drop would do now. The one
    /// before it stays at the pointer until then.
    pub(in crate::core) fn follow_drag_pictures(&mut self) {
        let Some(mut on_cells) = self.drag_pictures().map(std::mem::take) else { return };
        let before = (on_cells.cell, on_cells.shown);
        if !self.fit_drag_picture(&mut on_cells) {
            on_cells = OnCells::default();
        }
        self.overlays.changed |= before != (on_cells.cell, on_cells.shown);
        if let Some(kept) = self.drag_pictures() {
            *kept = on_cells;
        }
    }

    /// `false` where there is none to show, or nothing it could be shown on.
    fn fit_drag_picture(&mut self, on_cells: &mut OnCells) -> bool {
        let Graphics { colors, cell } = self.store.looks.graphics;
        let shows = colors == Colors::Full && cell.w > 0 && cell.h > 0;
        let Some(drag) = self.store.drag.as_ref().filter(|_| shows) else { return false };
        if self.was_asked_for(drag) {
            // the window system shows it, unless that says no
            return on_cells.takes_over();
        }
        let index = fitting(drag.pictures(), drag.answer(), drag.makes_way);
        let Some(look) = drag.pictures().get(index) else { return false };
        if on_cells.cell != Some(cell) {
            *on_cells = OnCells { cell: Some(cell), ..OnCells::default() };
        }
        let made = on_cells.made.iter().position(|made| made.index == Some(index));
        let at = match made {
            Some(at) => at,
            None => {
                let Some((laid, rgba)) = lay_out(look, cell) else { return false };
                let cells = Size::new(laid.area.w, laid.area.h);
                let size = Size::new(cells.w * cell.w, cells.h * cell.h);
                let picture = self.picture(Still::pixels(size, Format::Rgba, rgba));
                picture.tell_when_there(cells);
                on_cells.made.push(Made { index: Some(index), picture, laid });
                on_cells.made.len() - 1
            }
        };
        if on_cells.made[at].picture.is_there() {
            on_cells.shown = Some(at);
        }
        true
    }
}

/// Lays `look` on cells of `cell` pixels. Its pixels come with a clear edge that fills the
/// outer ones. `None` for one that has no size, not the pixels it says or is far too large.
fn lay_out(look: &DragPicture, cell: Size) -> Option<(Laid, Vec<u8>)> {
    let Size { w, h } = look.size;
    // the first cell, the pixels in it before the picture begins, and how many cells it takes
    let along = |hold: i32, length: i32, cell: i32| {
        let (length, cell) = (i64::from(length), i64::from(cell));
        let from = cell / 2 - i64::from(hold);
        let (first, clear) = (from.div_euclid(cell), from.rem_euclid(cell));
        let cells = (clear + length + cell - 1) / cell;
        let fits = length > 0 && cells <= MOST && first.abs() <= MOST;
        fits.then_some((first as i32, clear as usize, cells as i32))
    };
    let (x, left, columns) = along(look.hold.x, w, cell.w)?;
    let (y, top, rows) = along(look.hold.y, h, cell.h)?;
    let of_cells = [columns, rows, cell.w, cell.h].map(|n| n as usize);
    let [across, down, cell_w, cell_h] = of_cells;
    let line = w as usize * 4;
    if look.rgba.len() != line * h as usize {
        return None;
    }
    let stride = across * cell_w * 4;
    let mut rgba = vec![0; stride * down * cell_h];
    // whether each cell has anything of it, and how many solid pixels
    let mut seen = vec![(false, 0); across * down];
    for (y, from) in look.rgba.chunks_exact(line).enumerate().map(|(y, from)| (y + top, from)) {
        let start = y * stride + left * 4;
        rgba[start..start + line].copy_from_slice(from);
        let seen = &mut seen[y / cell_h * across..][..across];
        for (x, pixel) in from.as_chunks::<4>().0.iter().enumerate() {
            let (any, solid) = &mut seen[(x + left) / cell_w];
            *any |= pixel[3] >= FAINT;
            *solid += usize::from(pixel[3] >= SOLID);
        }
    }
    let shows = seen.into_iter().map(|(any, solid)| match any {
        true if solid * CORNER >= cell_w * cell_h => Shows::Enough,
        true => Shows::Little,
        false => Shows::Nothing,
    });
    Some((Laid { area: Rect::new(x, y, columns, rows), shows: shows.collect() }, rgba))
}

#[cfg(test)]
mod tests;
