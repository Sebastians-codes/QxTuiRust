//! Something to press on one row, for a widget that has one among other things of its own.

use crate::Color;
use crate::Rect;
use crate::core::canvas::{Canvas, Part, PartState};
use crate::render::{TextStyle, text, width};

use super::segments::{Tones, caps};

/// The columns [`paint_button`] wants for `label`.
pub fn button_width(label: &str) -> i32 {
    width::of_text(label) + 4
}

/// Paints a button on a ground of `under`, its label cut where `area` is too narrow. It stands
/// out in the accent while `state.focus` is set.
pub fn paint_button(
    canvas: &mut Canvas<'_>,
    area: Rect,
    label: &str,
    state: PartState,
    under: Color,
) {
    let c = Tones::of(canvas);
    let back = match () {
        _ if state.focus => c.accent,
        _ if state.hover => c.lit,
        _ => c.track,
    };
    canvas.part(Part::Button { ground: back, main: false }, area, state);
    caps(canvas, area.x, area.y, area.w - 2, back, under);
    let fg = match () {
        _ if state.disabled => c.dim,
        _ if state.focus => canvas.button_ink(false, c.ink),
        _ => canvas.button_ink(false, c.title),
    };
    let style = TextStyle { fg, bg: back, bold: state.focus };
    let (kept, tail) = text::ellipsized(label, (area.w - 4).max(0));
    canvas.text(area.x + 2, area.y, kept, style);
    if !tail.is_empty() {
        canvas.text(area.x + 2 + width::of_text(kept), area.y, tail, style);
    }
}
