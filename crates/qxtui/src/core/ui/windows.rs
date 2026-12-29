//! What of the screen scrolls: each widget says while it paints which row of something longer
//! stands where ([`Canvas::scrolls`](crate::core::Canvas::scrolls)), and a frame gathers from
//! that what the terminal may let glide.

use super::shapes::Gathered;
use super::{App, MOUNTED, NONE, Slot};
use crate::render::Scrolled;
use crate::{Point, Rect};

/// One thing of a widget that scrolls, known again by its place among them.
pub(super) struct Window {
    key: u16,
    /// The row that was the first one there at the last paint that said so.
    offset: i32,
    /// What the last paint showed of it.
    shown: Option<Scrolled>,
}

impl Gathered {
    /// Gives a widget at `rect` what it said while it painted. Answers what of it went where, for
    /// a terminal that can only move whole rows: that is of use where nothing stands beside
    /// them but a scrollbar. `held` is where a button now held down was pressed, and `time` how
    /// long rows glide.
    pub fn keep_windows(
        &mut self,
        kept: &mut Vec<Window>,
        rect: Rect,
        held: Option<Point>,
        time: u16,
    ) -> Option<(Rect, i32)> {
        let mut moved = None;
        for (at, said) in self.said.iter().enumerate() {
            if at == kept.len() {
                self.window_key = self.window_key.wrapping_add(1).max(1);
                kept.push(Window { key: self.window_key, offset: 0, shown: None });
            }
            let window = &mut kept[at];
            let up = said.offset.saturating_sub(std::mem::replace(&mut window.offset, said.offset));
            let area = said.area;
            if up != 0 && area.x <= rect.x && area.right() >= rect.right() - 1 {
                moved = Some((Rect::new(rect.x, area.y, rect.w, area.h), up));
            }
            // who drags what lies beside the rows has them follow the hand
            let at_once = |shown: &Scrolled| held.is_some_and(|p| !shown.area.contains(p.x, p.y));
            let whole =
                Scrolled { area, key: window.key, offset: said.offset, time, at_once: false };
            let shown = whole.clipped(said.visible);
            let shown = shown.map(|shown| Scrolled { at_once: at_once(&shown), ..shown });
            self.changed |= self.glides && window.shown != shown;
            window.shown = shown;
        }
        for window in kept.iter_mut().skip(self.said.len()) {
            self.changed |= self.glides && window.shown.is_some();
            window.shown = None;
        }
        moved
    }

    /// Something was laid over `area`: rows that glide below it would take it along.
    pub fn cover(&mut self, area: Rect) {
        self.over_windows.retain(|window| window.area.intersect(area).is_empty());
    }
}

/// Adds to `list` what scrolls in the widgets that `order` holds, cut to `within`. Left out is
/// where another widget stands over it that is not its own, or another one scrolls.
pub(super) fn gather<A: App>(
    slots: &[Slot<A>],
    order: &[u32],
    within: Rect,
    list: &mut Vec<Scrolled>,
) {
    let there = |slot: &Slot<A>| slot.flags & MOUNTED != 0 && !slot.rect.is_empty();
    for (at, &index) in order.iter().enumerate() {
        let slot = &slots[index as usize];
        if !there(slot) {
            continue;
        }
        for window in &slot.windows {
            let Some(shown) = window.shown.and_then(|shown| shown.clipped(within)) else {
                continue;
            };
            let meets = |area: Rect| !shown.area.intersect(area).is_empty();
            let over = |&later: &u32| {
                let above = &slots[later as usize];
                there(above) && meets(above.painted.0) && !is_within(slots, later, index)
            };
            if !list.iter().any(|other| meets(other.area)) && !order[at + 1..].iter().any(over) {
                list.push(shown);
            }
        }
    }
}

/// Whether the widget `inner` is somewhere in `outer`.
fn is_within<A: App>(slots: &[Slot<A>], inner: u32, outer: u32) -> bool {
    let mut at = slots[inner as usize].parent;
    while at != NONE && at != outer {
        at = slots[at as usize].parent;
    }
    at == outer
}
