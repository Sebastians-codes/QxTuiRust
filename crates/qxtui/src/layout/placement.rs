//! Where a floating box goes: under or over a point, kept on screen. What a completion list, a
//! hover card or a tooltip next to the text cursor needs.

use crate::geom::{Point, Rect, Size};

/// A box of `size` next to `anchor` (a screen cell): below it, `gap` rows down, or above it when
/// it does not fit below and fits better above. Its left edge lines up with the anchor and moves
/// left only to stay on screen. The size is cut to the screen.
pub fn near(anchor: Point, size: Size, screen: Rect, gap: i32, prefer_above: bool) -> Rect {
    let w = size.w.min(screen.w).max(0);
    let mut h = size.h.min(screen.h).max(0);
    let right = screen.x.saturating_add(screen.w);
    let x = anchor.x.max(screen.x).min(screen.x.max(right.saturating_sub(w)));

    let below = anchor.y.saturating_add(gap); // the top row when placed below
    let room_below = screen.y.saturating_add(screen.h).saturating_sub(below);
    let room_above = anchor.y.saturating_sub(gap).saturating_add(1).saturating_sub(screen.y);
    let up = if prefer_above {
        room_above >= h || room_above > room_below
    } else {
        room_below < h && room_above > room_below
    };
    let y = if up {
        if room_above < h {
            h = room_above.max(0);
        }
        anchor.y.saturating_sub(gap).saturating_sub(h).saturating_add(1)
    } else {
        if room_below < h {
            h = room_below.max(0);
        }
        below
    };
    Rect::new(x, y.max(screen.y), w, h)
}
